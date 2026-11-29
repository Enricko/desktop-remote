use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemoteInputEvent {
    MouseMove { x_ratio: f64, y_ratio: f64 },
    MouseDown { x_ratio: f64, y_ratio: f64, button: String },
    MouseUp { x_ratio: f64, y_ratio: f64, button: String },
    MouseWheel { delta_y: i32 },
    KeyDown { key: String },
    KeyUp { key: String },
    TextInput { text: String },
    ForceKeyframe,
    /// Browser selesai menggambar frame `seq` (untuk kontrol aliran & adaptasi kualitas)
    Ack { seq: u32 },
    /// Keep-alive dari browser
    Ping,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScreenInfo {
    pub width: u32,
    pub height: u32,
    pub real_capture: bool,
}

/// Format paket binary frame tile v1:
/// - [0..4]  Magic: b"LFT1"
/// - [4..8]  seq: u32 LE
/// - [8..10] screen_w: u16 LE
/// - [10..12] screen_h: u16 LE
/// - [12..14] tile_count: u16 LE
/// - [14..16] flags: u16 LE (bit 0 = keyframe)
/// Lalu untuk tiap tile:
/// - x: u16 LE, y: u16 LE, w: u16 LE, h: u16 LE, jpeg_len: u32 LE, jpeg_bytes[jpeg_len]
pub const FRAME_MAGIC: &[u8; 4] = b"LFT1";

#[cfg(target_os = "windows")]
mod imp {
    use super::{RemoteInputEvent, ScreenInfo, FRAME_MAGIC};
    use anyhow::{anyhow, Result};
    use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
    use crate::dxgi::{DxgiCapturer, Grab};
    use rayon::prelude::*;
    use std::ffi::c_void;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
        SRCCOPY,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
        MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, VK_BACK, VK_CONTROL, VK_DELETE,
        VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_F12, VK_F2, VK_F3, VK_F4, VK_F5,
        VK_F6, VK_F7, VK_F8, VK_F9, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR,
        VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DrawIconEx, GetCursorInfo, GetIconInfo, GetSystemMetrics, CURSORINFO, CURSOR_SHOWING,
        DI_NORMAL, ICONINFO, SM_CXSCREEN, SM_CYSCREEN,
    };

    const TILE_SIZE: usize = 64;

    pub fn screen_info() -> ScreenInfo {
        unsafe {
            let w = GetSystemMetrics(SM_CXSCREEN).max(1) as u32;
            let h = GetSystemMetrics(SM_CYSCREEN).max(1) as u32;
            ScreenInfo {
                width: w,
                height: h,
                real_capture: true,
            }
        }
    }

    /// Capture layar + encoder delta.
    /// - Sumber gambar: GPU (DXGI Desktop Duplication), otomatis jatuh ke GDI BitBlt jika DXGI tidak tersedia.
    /// - Output bisa diperkecil (`set_output_width`) agar ringan di PC/jaringan lambat.
    /// - Hanya area yang berubah yang dikirim; jika sebagian besar berubah, frame dipecah
    ///   menjadi strip horizontal yang di-encode paralel di semua core CPU.
    pub struct FastCapturer {
        // Resolusi asli layar
        width: usize,
        height: usize,
        // GDI: DIBSection = frame tersusun (gambar layar + kursor)
        hdc_screen: HDC,
        hdc_mem: HDC,
        hbm: HBITMAP,
        old_obj: HGDIOBJ,
        bits_ptr: *mut u8,
        // DXGI
        dxgi: Option<DxgiCapturer>,
        dxgi_retry_at: Instant,
        /// Frame terakhir dari GPU tanpa kursor
        clean: Vec<u8>,
        has_clean: bool,
        last_cursor: (i32, i32, isize, bool),
        // Output (bisa lebih kecil dari layar)
        out_w: usize,
        out_h: usize,
        scaled: Vec<u8>,
        prev_frame: Vec<u8>,
        has_prev: bool,
        seq: u32,
        /// Lama menunggu frame baru dari GPU (ms) — diatur pemanggil sesuai target FPS
        pub wait_ms: u32,
    }

    // FastCapturer hanya digunakan dari 1 dedicated blocking thread per sesi
    unsafe impl Send for FastCapturer {}

    impl FastCapturer {
        pub fn new() -> Result<Self> {
            unsafe {
                let width = GetSystemMetrics(SM_CXSCREEN);
                let height = GetSystemMetrics(SM_CYSCREEN);
                if width <= 0 || height <= 0 {
                    return Err(anyhow!("Resolusi layar Windows tidak valid"));
                }

                let hdc_screen = GetDC(std::ptr::null_mut());
                if hdc_screen.is_null() {
                    return Err(anyhow!("GetDC gagal"));
                }

                let hdc_mem = CreateCompatibleDC(hdc_screen);
                if hdc_mem.is_null() {
                    ReleaseDC(std::ptr::null_mut(), hdc_screen);
                    return Err(anyhow!("CreateCompatibleDC gagal"));
                }

                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height, // top-down BGRA
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        biSizeImage: 0,
                        biXPelsPerMeter: 0,
                        biYPelsPerMeter: 0,
                        biClrUsed: 0,
                        biClrImportant: 0,
                    },
                    bmiColors: [std::mem::zeroed()],
                };

                let mut bits_void: *mut c_void = std::ptr::null_mut();
                let hbm = CreateDIBSection(
                    hdc_screen,
                    &bmi,
                    DIB_RGB_COLORS,
                    &mut bits_void,
                    std::ptr::null_mut(),
                    0,
                );
                if hbm.is_null() || bits_void.is_null() {
                    DeleteDC(hdc_mem);
                    ReleaseDC(std::ptr::null_mut(), hdc_screen);
                    return Err(anyhow!("CreateDIBSection gagal"));
                }

                let old_obj = SelectObject(hdc_mem, hbm as HGDIOBJ);
                let (w, h) = (width as usize, height as usize);

                let dxgi = DxgiCapturer::new()
                    .ok()
                    .filter(|d| d.width == w && d.height == h);

                Ok(Self {
                    width: w,
                    height: h,
                    hdc_screen,
                    hdc_mem,
                    hbm,
                    old_obj,
                    bits_ptr: bits_void as *mut u8,
                    clean: if dxgi.is_some() { vec![0u8; w * h * 4] } else { Vec::new() },
                    dxgi,
                    dxgi_retry_at: Instant::now() + Duration::from_secs(3),
                    has_clean: false,
                    last_cursor: (i32::MIN, i32::MIN, 0, false),
                    out_w: w,
                    out_h: h,
                    scaled: Vec::new(),
                    prev_frame: vec![0u8; w * h * 4],
                    has_prev: false,
                    seq: 0,
                    wait_ms: 0,
                })
            }
        }

        /// Resolusi asli layar
        pub fn dimensions(&self) -> (u32, u32) {
            (self.width as u32, self.height as u32)
        }

        /// Resolusi gambar yang dikirim ke browser
        pub fn output_dimensions(&self) -> (u32, u32) {
            (self.out_w as u32, self.out_h as u32)
        }

        /// "gpu" (DXGI) atau "gdi"
        pub fn backend(&self) -> &'static str {
            if self.dxgi.is_some() { "gpu" } else { "gdi" }
        }

        pub fn last_seq(&self) -> u32 {
            self.seq
        }

        /// Atur lebar gambar yang dikirim (tinggi menyesuaikan rasio). Tidak bisa melebihi layar asli.
        pub fn set_output_width(&mut self, w: usize) {
            let (w, h) = if w + 1 >= self.width {
                (self.width, self.height)
            } else {
                let w = w.max(320) & !1;
                let h = (((self.height * w + self.width / 2) / self.width) & !1).max(2);
                (w, h)
            };
            if w != self.out_w || h != self.out_h {
                self.out_w = w;
                self.out_h = h;
                self.prev_frame = vec![0u8; w * h * 4];
                self.scaled = if w == self.width { Vec::new() } else { vec![0u8; w * h * 4] };
                self.has_prev = false;
            }
        }

        fn recreate_if_resized(&mut self) -> Result<()> {
            unsafe {
                let w = GetSystemMetrics(SM_CXSCREEN).max(1) as usize;
                let h = GetSystemMetrics(SM_CYSCREEN).max(1) as usize;
                if w != self.width || h != self.height {
                    let out_ratio = self.out_w as f64 / self.width as f64;
                    let wait = self.wait_ms;
                    *self = Self::new()?;
                    self.wait_ms = wait;
                    self.set_output_width((w as f64 * out_ratio) as usize);
                }
            }
            Ok(())
        }

        fn cursor_state(&self) -> (i32, i32, isize, bool) {
            unsafe {
                let mut ci: CURSORINFO = std::mem::zeroed();
                ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
                if GetCursorInfo(&mut ci) != 0 {
                    let showing = (ci.flags & CURSOR_SHOWING) != 0 && !ci.hCursor.is_null();
                    (ci.ptScreenPos.x, ci.ptScreenPos.y, ci.hCursor as isize, showing)
                } else {
                    (0, 0, 0, false)
                }
            }
        }

        fn draw_cursor_overlay(&self, cur: (i32, i32, isize, bool)) {
            let (x, y, hcur, showing) = cur;
            if !showing {
                return;
            }
            unsafe {
                let mut ii: ICONINFO = std::mem::zeroed();
                let (hx, hy) = if GetIconInfo(hcur as _, &mut ii) != 0 {
                    if !ii.hbmMask.is_null() {
                        DeleteObject(ii.hbmMask as HGDIOBJ);
                    }
                    if !ii.hbmColor.is_null() {
                        DeleteObject(ii.hbmColor as HGDIOBJ);
                    }
                    (ii.xHotspot as i32, ii.yHotspot as i32)
                } else {
                    (0, 0)
                };
                DrawIconEx(
                    self.hdc_mem,
                    x - hx,
                    y - hy,
                    hcur as _,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    DI_NORMAL,
                );
            }
        }

        /// Ambil gambar layar ke DIBSection (+ kursor). Return false jika tidak ada perubahan sama sekali.
        fn grab(&mut self, force: bool) -> Result<bool> {
            let total = self.width * self.height * 4;

            // Coba aktifkan DXGI lagi secara berkala (misal setelah layar UAC / ganti resolusi)
            if self.dxgi.is_none() && Instant::now() >= self.dxgi_retry_at {
                self.dxgi_retry_at = Instant::now() + Duration::from_secs(3);
                match DxgiCapturer::new() {
                    Err(e) => tracing::debug!("DXGI belum bisa dipakai: {e:#}"),
                    Ok(d) if d.width == self.width && d.height == self.height => {
                        tracing::info!("DXGI capture aktif kembali");
                        self.clean = vec![0u8; total];
                        self.has_clean = false;
                        self.dxgi = Some(d);
                    }
                    Ok(_) => {}
                }
            }

            if let Some(d) = self.dxgi.as_mut() {
                let wait = if self.has_clean { self.wait_ms } else { 100 };
                match d.grab(wait, &mut self.clean) {
                    Ok(g) => {
                        let new_frame = matches!(g, Grab::NewFrame);
                        if new_frame {
                            self.has_clean = true;
                        }
                        if self.has_clean {
                            let cursor = self.cursor_state();
                            if !new_frame && !force && cursor == self.last_cursor {
                                return Ok(false);
                            }
                            // Salin frame bersih ke DIB lalu gambar kursor di atasnya
                            let dib = unsafe { std::slice::from_raw_parts_mut(self.bits_ptr, total) };
                            dib.copy_from_slice(&self.clean);
                            self.draw_cursor_overlay(cursor);
                            self.last_cursor = cursor;
                            return Ok(true);
                        }
                        // Belum pernah dapat frame dari GPU (layar diam sejak awal) -> pakai GDI sekali
                    }
                    Err(e) => {
                        tracing::warn!("DXGI capture berhenti, pakai GDI sementara: {e:#}");
                        // DXGI hilang (UAC, ganti resolusi, game fullscreen...) -> sementara pakai GDI
                        self.dxgi = None;
                        self.clean = Vec::new();
                        self.has_clean = false;
                        self.dxgi_retry_at = Instant::now() + Duration::from_millis(500);
                    }
                }
            }

            unsafe {
                let ok = BitBlt(
                    self.hdc_mem,
                    0,
                    0,
                    self.width as i32,
                    self.height as i32,
                    self.hdc_screen,
                    0,
                    0,
                    SRCCOPY,
                );
                if ok == 0 {
                    return Err(anyhow!("BitBlt gagal"));
                }
            }
            if self.dxgi.is_some() && !self.has_clean {
                // Jadikan hasil GDI sebagai frame bersih awal untuk DXGI
                let dib = unsafe { std::slice::from_raw_parts(self.bits_ptr as *const u8, total) };
                self.clean.copy_from_slice(dib);
                self.has_clean = true;
            }
            let cursor = self.cursor_state();
            self.draw_cursor_overlay(cursor);
            self.last_cursor = cursor;
            Ok(true)
        }

        /// Capture 1 frame dan kembalikan paket delta binary (None jika layar tidak berubah)
        pub fn capture_delta_packet(
            &mut self,
            quality: u8,
            force_keyframe: bool,
        ) -> Result<Option<Vec<u8>>> {
            self.recreate_if_resized()?;
            let keyframe = force_keyframe || !self.has_prev;
            if !self.grab(keyframe)? {
                return Ok(None);
            }

            let full = unsafe {
                std::slice::from_raw_parts(self.bits_ptr as *const u8, self.width * self.height * 4)
            };
            let (w, h) = (self.out_w, self.out_h);
            let cur: &[u8] = if w == self.width {
                full
            } else {
                downscale_box(full, self.width, self.height, &mut self.scaled, w, h);
                &self.scaled
            };
            let stride = w * 4;

            let cols = w.div_ceil(TILE_SIZE);
            let rows = h.div_ceil(TILE_SIZE);

            // Tandai tile yang berubah (diperiksa paralel per baris tile)
            let prev = &self.prev_frame;
            let dirty: Vec<Vec<bool>> = (0..rows)
                .into_par_iter()
                .map(|ty| {
                    let y0 = ty * TILE_SIZE;
                    let th = (h - y0).min(TILE_SIZE);
                    (0..cols)
                        .map(|tx| {
                            let x0 = tx * TILE_SIZE;
                            let tw = (w - x0).min(TILE_SIZE);
                            keyframe || tile_differs(cur, prev, stride, x0, y0, tw, th)
                        })
                        .collect()
                })
                .collect();
            let dirty_count: usize = dirty.iter().map(|r| r.iter().filter(|d| **d).count()).sum();
            if dirty_count == 0 {
                return Ok(None);
            }

            let q = quality.clamp(25, 92);
            let total_tiles = cols * rows;
            let mostly_dirty = keyframe || dirty_count * 2 >= total_tiles;

            // Daftar area (x, y, w, h) yang akan di-encode
            let rects: Vec<(usize, usize, usize, usize)> = if mostly_dirty {
                // Frame penuh dipecah jadi strip horizontal (tinggi kelipatan 16) -> encode paralel
                let threads = rayon::current_num_threads().clamp(1, 8);
                let strip_h = (h.div_ceil(threads).div_ceil(16) * 16).max(16);
                (0..h)
                    .step_by(strip_h)
                    .map(|y0| (0, y0, w, (h - y0).min(strip_h)))
                    .collect()
            } else {
                // Gabungkan tile berubah yang bersebelahan dalam 1 baris jadi 1 area
                let mut out = Vec::new();
                for (ty, row) in dirty.iter().enumerate() {
                    let y0 = ty * TILE_SIZE;
                    let th = (h - y0).min(TILE_SIZE);
                    let mut tx = 0;
                    while tx < cols {
                        if !row[tx] {
                            tx += 1;
                            continue;
                        }
                        let start = tx;
                        while tx < cols && row[tx] {
                            tx += 1;
                        }
                        let x0 = start * TILE_SIZE;
                        let x1 = (tx * TILE_SIZE).min(w);
                        out.push((x0, y0, x1 - x0, th));
                    }
                }
                out
            };

            let encoded: Vec<(usize, usize, usize, usize, Vec<u8>)> = rects
                .par_iter()
                .filter_map(|&(x0, y0, rw, rh)| {
                    let mut jpeg = Vec::with_capacity(rw * rh / 8 + 1024);
                    let mut enc = Encoder::new(&mut jpeg, q);
                    enc.set_sampling_factor(SamplingFactor::R_4_2_0);
                    if rw == w {
                        // Strip selebar layar = memori berurutan, encode tanpa salin
                        let data = &cur[y0 * stride..(y0 + rh) * stride];
                        enc.encode(data, rw as u16, rh as u16, ColorType::Bgra).ok()?;
                    } else {
                        let row_bytes = rw * 4;
                        let mut buf = vec![0u8; row_bytes * rh];
                        for dy in 0..rh {
                            let s = (y0 + dy) * stride + x0 * 4;
                            buf[dy * row_bytes..(dy + 1) * row_bytes]
                                .copy_from_slice(&cur[s..s + row_bytes]);
                        }
                        enc.encode(&buf, rw as u16, rh as u16, ColorType::Bgra).ok()?;
                    }
                    Some((x0, y0, rw, rh, jpeg))
                })
                .collect();

            if encoded.is_empty() {
                return Ok(None);
            }

            // Perbarui frame referensi
            if mostly_dirty {
                self.prev_frame.copy_from_slice(cur);
            } else {
                for &(x0, y0, rw, rh) in &rects {
                    let row_bytes = rw * 4;
                    for dy in 0..rh {
                        let off = (y0 + dy) * stride + x0 * 4;
                        self.prev_frame[off..off + row_bytes]
                            .copy_from_slice(&cur[off..off + row_bytes]);
                    }
                }
            }
            self.has_prev = true;

            self.seq = self.seq.wrapping_add(1);
            let payload_est: usize = 16 + encoded.iter().map(|t| 12 + t.4.len()).sum::<usize>();
            let mut packet = Vec::with_capacity(payload_est);
            packet.extend_from_slice(FRAME_MAGIC);
            packet.extend_from_slice(&self.seq.to_le_bytes());
            packet.extend_from_slice(&(w as u16).to_le_bytes());
            packet.extend_from_slice(&(h as u16).to_le_bytes());
            packet.extend_from_slice(&(encoded.len() as u16).to_le_bytes());
            let flags: u16 = if keyframe { 1 } else { 0 };
            packet.extend_from_slice(&flags.to_le_bytes());
            for (x, y, rw, rh, data) in encoded {
                packet.extend_from_slice(&(x as u16).to_le_bytes());
                packet.extend_from_slice(&(y as u16).to_le_bytes());
                packet.extend_from_slice(&(rw as u16).to_le_bytes());
                packet.extend_from_slice(&(rh as u16).to_le_bytes());
                packet.extend_from_slice(&(data.len() as u32).to_le_bytes());
                packet.extend_from_slice(&data);
            }
            Ok(Some(packet))
        }
    }

    impl Drop for FastCapturer {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.hdc_mem, self.old_obj);
                DeleteObject(self.hbm as HGDIOBJ);
                DeleteDC(self.hdc_mem);
                ReleaseDC(std::ptr::null_mut(), self.hdc_screen);
            }
        }
    }

    /// Perkecil gambar BGRA dengan rata-rata area (teks tetap terbaca), paralel per baris
    fn downscale_box(src: &[u8], sw: usize, sh: usize, dst: &mut Vec<u8>, dw: usize, dh: usize) {
        if dst.len() != dw * dh * 4 {
            *dst = vec![0u8; dw * dh * 4];
        }
        let xr: Vec<(usize, usize)> = (0..dw)
            .map(|x| {
                let a = x * sw / dw;
                let b = ((x + 1) * sw / dw).max(a + 1).min(sw);
                (a, b)
            })
            .collect();
        dst.par_chunks_mut(dw * 4).enumerate().for_each(|(y, row)| {
            let y0 = y * sh / dh;
            let y1 = ((y + 1) * sh / dh).max(y0 + 1).min(sh);
            for (x, &(x0, x1)) in xr.iter().enumerate() {
                let (mut b, mut g, mut r) = (0u32, 0u32, 0u32);
                for sy in y0..y1 {
                    let line = &src[sy * sw * 4..];
                    for sx in x0..x1 {
                        let p = sx * 4;
                        b += line[p] as u32;
                        g += line[p + 1] as u32;
                        r += line[p + 2] as u32;
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                let o = x * 4;
                row[o] = (b / n) as u8;
                row[o + 1] = (g / n) as u8;
                row[o + 2] = (r / n) as u8;
                row[o + 3] = 255;
            }
        });
    }

    #[inline]
    fn tile_differs(
        cur: &[u8],
        prev: &[u8],
        stride: usize,
        x0: usize,
        y0: usize,
        tw: usize,
        th: usize,
    ) -> bool {
        let row_bytes = tw * 4;
        for dy in 0..th {
            let off = (y0 + dy) * stride + x0 * 4;
            if cur[off..off + row_bytes] != prev[off..off + row_bytes] {
                return true;
            }
        }
        false
    }

    fn send_mouse(dx: i32, dy: i32, mouse_data: u32, flags: u32) {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: mouse_data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn send_vk(vk: u16, key_up: bool) {
        let flags = if key_up { KEYEVENTF_KEYUP } else { 0 };
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn send_unicode_char(ch: char) {
        let mut buf = [0u16; 2];
        for code_unit in ch.encode_utf16(&mut buf) {
            let down = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: *code_unit,
                        dwFlags: KEYEVENTF_UNICODE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let up = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: *code_unit,
                        dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let pair = [down, up];
            unsafe {
                SendInput(2, pair.as_ptr(), std::mem::size_of::<INPUT>() as i32);
            }
        }
    }

    fn map_key_to_vk(key: &str) -> Option<u16> {
        Some(match key {
            "Enter" => VK_RETURN,
            "Backspace" => VK_BACK,
            "Tab" => VK_TAB,
            "Escape" => VK_ESCAPE,
            "Delete" => VK_DELETE,
            " " | "Space" => VK_SPACE,
            "ArrowLeft" => VK_LEFT,
            "ArrowRight" => VK_RIGHT,
            "ArrowUp" => VK_UP,
            "ArrowDown" => VK_DOWN,
            "Home" => VK_HOME,
            "End" => VK_END,
            "PageUp" => VK_PRIOR,
            "PageDown" => VK_NEXT,
            "Shift" => VK_SHIFT,
            "Control" => VK_CONTROL,
            "Alt" => VK_MENU,
            "Meta" => VK_LWIN,
            "F1" => VK_F1,
            "F2" => VK_F2,
            "F3" => VK_F3,
            "F4" => VK_F4,
            "F5" => VK_F5,
            "F6" => VK_F6,
            "F7" => VK_F7,
            "F8" => VK_F8,
            "F9" => VK_F9,
            "F10" => VK_F10,
            "F11" => VK_F11,
            "F12" => VK_F12,
            s if s.len() == 1 => {
                let c = s.chars().next().unwrap().to_ascii_uppercase();
                if c.is_ascii_alphanumeric() {
                    c as u16
                } else {
                    return None;
                }
            }
            _ => return None,
        })
    }

    fn ratio_to_abs(ratio: f64) -> i32 {
        (ratio.clamp(0.0, 1.0) * 65535.0).round() as i32
    }

    pub fn inject_input(ev: &RemoteInputEvent) -> Result<()> {
        match ev {
            RemoteInputEvent::MouseMove { x_ratio, y_ratio } => {
                send_mouse(
                    ratio_to_abs(*x_ratio),
                    ratio_to_abs(*y_ratio),
                    0,
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
                );
            }
            RemoteInputEvent::MouseDown {
                x_ratio,
                y_ratio,
                button,
            } => {
                let btn_flag = match button.as_str() {
                    "right" => MOUSEEVENTF_RIGHTDOWN,
                    "middle" => MOUSEEVENTF_MIDDLEDOWN,
                    _ => MOUSEEVENTF_LEFTDOWN,
                };
                send_mouse(
                    ratio_to_abs(*x_ratio),
                    ratio_to_abs(*y_ratio),
                    0,
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | btn_flag,
                );
            }
            RemoteInputEvent::MouseUp {
                x_ratio,
                y_ratio,
                button,
            } => {
                let btn_flag = match button.as_str() {
                    "right" => MOUSEEVENTF_RIGHTUP,
                    "middle" => MOUSEEVENTF_MIDDLEUP,
                    _ => MOUSEEVENTF_LEFTUP,
                };
                send_mouse(
                    ratio_to_abs(*x_ratio),
                    ratio_to_abs(*y_ratio),
                    0,
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | btn_flag,
                );
            }
            RemoteInputEvent::MouseWheel { delta_y } => {
                let wheel = (-delta_y).clamp(-360, 360) as i32;
                send_mouse(0, 0, wheel as u32, MOUSEEVENTF_WHEEL);
            }
            RemoteInputEvent::KeyDown { key } => {
                if let Some(vk) = map_key_to_vk(key) {
                    send_vk(vk, false);
                } else if key.chars().count() == 1 {
                    if let Some(ch) = key.chars().next() {
                        send_unicode_char(ch);
                    }
                }
            }
            RemoteInputEvent::KeyUp { key } => {
                if let Some(vk) = map_key_to_vk(key) {
                    send_vk(vk, true);
                }
            }
            RemoteInputEvent::TextInput { text } => {
                for ch in text.chars() {
                    send_unicode_char(ch);
                }
            }
            RemoteInputEvent::ForceKeyframe | RemoteInputEvent::Ack { .. } | RemoteInputEvent::Ping => {}
        }
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::{RemoteInputEvent, ScreenInfo};
    use anyhow::Result;

    pub fn screen_info() -> ScreenInfo {
        ScreenInfo {
            width: 1280,
            height: 720,
            real_capture: false,
        }
    }

    pub struct FastCapturer;
    impl FastCapturer {
        pub fn new() -> Result<Self> {
            anyhow::bail!("FastCapturer hanya aktif di Windows")
        }
        pub fn dimensions(&self) -> (u32, u32) {
            (1280, 720)
        }
        pub fn output_dimensions(&self) -> (u32, u32) {
            (1280, 720)
        }
        pub fn backend(&self) -> &'static str {
            "none"
        }
        pub fn last_seq(&self) -> u32 {
            0
        }
        pub fn set_output_width(&mut self, _w: usize) {}
        pub fn capture_delta_packet(
            &mut self,
            _quality: u8,
            _force_keyframe: bool,
        ) -> Result<Option<Vec<u8>>> {
            Ok(None)
        }
    }

    pub fn inject_input(_ev: &RemoteInputEvent) -> Result<()> {
        Ok(())
    }
}

pub use imp::{inject_input, screen_info, FastCapturer};
