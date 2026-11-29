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
    use rayon::prelude::*;
    use std::ffi::c_void;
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

    const TILE_SIZE: usize = 128;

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

    /// Persistent GDI DIBSection capturer + dirty-tile delta encoder (30-60 FPS)
    pub struct FastCapturer {
        width: usize,
        height: usize,
        hdc_screen: HDC,
        hdc_mem: HDC,
        hbm: HBITMAP,
        old_obj: HGDIOBJ,
        bits_ptr: *const u8,
        prev_frame: Vec<u8>,
        seq: u32,
        has_prev: bool,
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
                let byte_len = (width as usize) * (height as usize) * 4;

                Ok(Self {
                    width: width as usize,
                    height: height as usize,
                    hdc_screen,
                    hdc_mem,
                    hbm,
                    old_obj,
                    bits_ptr: bits_void as *const u8,
                    prev_frame: vec![0u8; byte_len],
                    seq: 0,
                    has_prev: false,
                })
            }
        }

        pub fn dimensions(&self) -> (u32, u32) {
            (self.width as u32, self.height as u32)
        }

        fn recreate_if_resized(&mut self) -> Result<()> {
            unsafe {
                let w = GetSystemMetrics(SM_CXSCREEN).max(1) as usize;
                let h = GetSystemMetrics(SM_CYSCREEN).max(1) as usize;
                if w != self.width || h != self.height {
                    *self = Self::new()?;
                }
            }
            Ok(())
        }

        fn draw_cursor_overlay(&self) {
            unsafe {
                let mut ci: CURSORINFO = std::mem::zeroed();
                ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
                if GetCursorInfo(&mut ci) != 0 && (ci.flags & CURSOR_SHOWING) != 0 && !ci.hCursor.is_null() {
                    let mut ii: ICONINFO = std::mem::zeroed();
                    let (hx, hy) = if GetIconInfo(ci.hCursor as _, &mut ii) != 0 {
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
                        ci.ptScreenPos.x - hx,
                        ci.ptScreenPos.y - hy,
                        ci.hCursor as _,
                        0,
                        0,
                        0,
                        std::ptr::null_mut(),
                        DI_NORMAL,
                    );
                }
            }
        }

        /// Capture 1 frame dan kembalikan paket delta-tile binary (None jika layar tidak berubah sama sekali)
        pub fn capture_delta_packet(
            &mut self,
            quality: u8,
            force_keyframe: bool,
        ) -> Result<Option<Vec<u8>>> {
            self.recreate_if_resized()?;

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

            self.draw_cursor_overlay();

            let stride = self.width * 4;
            let total_bytes = stride * self.height;
            let cur = unsafe { std::slice::from_raw_parts(self.bits_ptr, total_bytes) };

            let keyframe = force_keyframe || !self.has_prev;
            let cols = self.width.div_ceil(TILE_SIZE);
            let rows = self.height.div_ceil(TILE_SIZE);

            // Deteksi tile mana saja yang berubah
            let mut dirty_tiles: Vec<(usize, usize, usize, usize)> = Vec::with_capacity(cols * rows);
            for ty in 0..rows {
                let y0 = ty * TILE_SIZE;
                let th = (self.height - y0).min(TILE_SIZE);
                for tx in 0..cols {
                    let x0 = tx * TILE_SIZE;
                    let tw = (self.width - x0).min(TILE_SIZE);

                    let changed = if keyframe {
                        true
                    } else {
                        tile_differs(cur, &self.prev_frame, stride, x0, y0, tw, th)
                    };
                    if changed {
                        dirty_tiles.push((x0, y0, tw, th));
                    }
                }
            }

            if dirty_tiles.is_empty() {
                return Ok(None);
            }

            // Update buffer referensi untuk dirty tiles saja
            if keyframe {
                self.prev_frame.copy_from_slice(cur);
                self.has_prev = true;
            } else {
                for &(x0, y0, tw, th) in &dirty_tiles {
                    let row_bytes = tw * 4;
                    for dy in 0..th {
                        let off = (y0 + dy) * stride + x0 * 4;
                        self.prev_frame[off..off + row_bytes]
                            .copy_from_slice(&cur[off..off + row_bytes]);
                    }
                }
            }

            let q = quality.clamp(35, 92);
            let w_full = self.width;
            let h_full = self.height;

            // Jika >70% layar berubah sekaligus (misal nonton video / scroll halaman penuh),
            // encode 1 frame penuh jauh lebih hemat overhead header JPEG & lebih kencang
            let total_tiles = cols * rows;
            let encoded_tiles: Vec<(u16, u16, u16, u16, Vec<u8>)> =
                if dirty_tiles.len() * 10 >= total_tiles * 7 {
                    let mut buf = Vec::with_capacity(96 * 1024);
                    let mut enc = Encoder::new(&mut buf, q);
                    enc.set_sampling_factor(SamplingFactor::R_4_2_0);
                    enc.encode(cur, w_full as u16, h_full as u16, ColorType::Bgra)?;
                    vec![(0, 0, w_full as u16, h_full as u16, buf)]
                } else {
                    // Encode semua dirty tile secara paralel dengan Rayon di semua core CPU!
                    dirty_tiles
                        .par_iter()
                        .filter_map(|&(x0, y0, tw, th)| {
                            let row_bytes = tw * 4;
                            let mut tile_bgra = vec![0u8; row_bytes * th];
                            for dy in 0..th {
                                let src_off = (y0 + dy) * stride + x0 * 4;
                                let dst_off = dy * row_bytes;
                                tile_bgra[dst_off..dst_off + row_bytes]
                                    .copy_from_slice(&cur[src_off..src_off + row_bytes]);
                            }
                            let mut jpeg_buf = Vec::with_capacity(4096);
                            let mut enc = Encoder::new(&mut jpeg_buf, q);
                            enc.set_sampling_factor(SamplingFactor::R_4_2_0);
                            enc.encode(&tile_bgra, tw as u16, th as u16, ColorType::Bgra)
                                .ok()?;
                            Some((x0 as u16, y0 as u16, tw as u16, th as u16, jpeg_buf))
                        })
                        .collect()
                };

            if encoded_tiles.is_empty() {
                return Ok(None);
            }

            self.seq = self.seq.wrapping_add(1);
            let payload_est: usize =
                16 + encoded_tiles.iter().map(|t| 12 + t.4.len()).sum::<usize>();
            let mut packet = Vec::with_capacity(payload_est);
            packet.extend_from_slice(FRAME_MAGIC);
            packet.extend_from_slice(&self.seq.to_le_bytes());
            packet.extend_from_slice(&(w_full as u16).to_le_bytes());
            packet.extend_from_slice(&(h_full as u16).to_le_bytes());
            packet.extend_from_slice(&(encoded_tiles.len() as u16).to_le_bytes());
            let flags: u16 = if keyframe { 1 } else { 0 };
            packet.extend_from_slice(&flags.to_le_bytes());

            for (x, y, w, h, data) in encoded_tiles {
                packet.extend_from_slice(&x.to_le_bytes());
                packet.extend_from_slice(&y.to_le_bytes());
                packet.extend_from_slice(&w.to_le_bytes());
                packet.extend_from_slice(&h.to_le_bytes());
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
        // Cek cepat step 2 baris dulu, lalu baris ganjil (super cepat di L1/L2 cache)
        for dy in (0..th).step_by(2) {
            let off = (y0 + dy) * stride + x0 * 4;
            if cur[off..off + row_bytes] != prev[off..off + row_bytes] {
                return true;
            }
        }
        for dy in (1..th).step_by(2) {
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
            RemoteInputEvent::ForceKeyframe => {}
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
