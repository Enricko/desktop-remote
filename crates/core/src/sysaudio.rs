//! Suara PC ke browser: menangkap semua suara yang diputar Windows (WASAPI loopback),
//! mengubahnya ke 32 kHz stereo, lalu dikompres IMA-ADPCM (4 bit/sampel ≈ 32 KB/detik).
//!
//! Format paket (20 ms):
//!   [u8 channels][u8 0][u16 LE samples per channel]
//!   per channel: [i16 LE predictor][u8 step index][u8 0][ceil(n/2) byte nibble, nibble rendah dulu]
//! Setiap paket bisa didekode sendiri (state ADPCM ikut di header).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::broadcast;

pub const SAMPLE_RATE: u32 = 32_000;
pub const CHANNELS: usize = 2;
/// 20 ms per paket
pub const FRAMES_PER_PACKET: usize = (SAMPLE_RATE as usize) / 50;

pub type Packet = Arc<Vec<u8>>;

#[derive(Clone)]
pub struct SysAudio {
    tx: broadcast::Sender<Packet>,
    running: Arc<AtomicBool>,
}

impl Default for SysAudio {
    fn default() -> Self {
        Self::new()
    }
}

impl SysAudio {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(64);
        Self { tx, running: Arc::new(AtomicBool::new(false)) }
    }

    /// Mulai mendengarkan suara PC. Penangkapan berjalan selama masih ada pendengar.
    pub fn subscribe(&self) -> broadcast::Receiver<Packet> {
        let rx = self.tx.subscribe();
        if !self.running.swap(true, Ordering::AcqRel) {
            let tx = self.tx.clone();
            let running = Arc::clone(&self.running);
            std::thread::Builder::new()
                .name("sysaudio".into())
                .spawn(move || capture_thread(tx, running))
                .ok();
        }
        rx
    }
}

#[cfg(target_os = "windows")]
fn capture_thread(tx: broadcast::Sender<Packet>, running: Arc<AtomicBool>) {
    loop {
        if let Err(e) = wasapi::run(&tx) {
            tracing::warn!("suara PC: {e:#}");
        }
        if tx.receiver_count() == 0 {
            running.store(false, Ordering::Release);
            // Pendengar baru datang tepat saat thread berhenti -> lanjutkan
            if tx.receiver_count() > 0 && !running.swap(true, Ordering::AcqRel) {
                continue;
            }
            return;
        }
        // perangkat suara berubah / error: coba lagi sebentar lagi
        std::thread::sleep(std::time::Duration::from_millis(1000));
    }
}

#[cfg(not(target_os = "windows"))]
fn capture_thread(_tx: broadcast::Sender<Packet>, running: Arc<AtomicBool>) {
    running.store(false, Ordering::Release);
}

// ───────────────────────── Ubah sample rate & kompres ─────────────────────────

/// Resampler linear per kanal + pengumpul paket 20 ms
pub struct Packetizer {
    step: f64,
    pos: f64,
    last: [f32; CHANNELS],
    buf: Vec<[f32; CHANNELS]>,
}

impl Packetizer {
    pub fn new(in_rate: u32) -> Self {
        Self {
            step: in_rate as f64 / SAMPLE_RATE as f64,
            pos: 0.0,
            last: [0.0; CHANNELS],
            buf: Vec::with_capacity(FRAMES_PER_PACKET * 2),
        }
    }

    /// `input` = frame stereo pada sample rate asli. Paket yang sudah penuh dikirim ke `emit`.
    pub fn push(&mut self, input: &[[f32; CHANNELS]], mut emit: impl FnMut(Vec<u8>)) {
        let n = input.len() as isize;
        if n == 0 {
            return;
        }
        let get = |i: isize, last: &[f32; CHANNELS]| if i < 0 { *last } else { input[i as usize] };
        loop {
            let i0 = self.pos.floor() as isize;
            if i0 + 1 >= n {
                break;
            }
            let frac = (self.pos - i0 as f64) as f32;
            let a = get(i0, &self.last);
            let b = get(i0 + 1, &self.last);
            let mut f = [0f32; CHANNELS];
            for c in 0..CHANNELS {
                f[c] = a[c] + (b[c] - a[c]) * frac;
            }
            self.buf.push(f);
            if self.buf.len() == FRAMES_PER_PACKET {
                let silent = self.buf.iter().all(|f| f.iter().all(|s| s.abs() < 1e-4));
                if !silent {
                    emit(encode_packet(&self.buf));
                }
                self.buf.clear();
            }
            self.pos += self.step;
        }
        self.pos -= n as f64;
        self.last = input[(n - 1) as usize];
    }
}

const STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88,
    97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598,
    658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024,
    3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635,
    13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

fn adpcm_nibble(sample: i32, pred: &mut i32, index: &mut i32) -> u8 {
    let step = STEP_TABLE[*index as usize];
    let mut diff = sample - *pred;
    let mut code = 0u8;
    if diff < 0 {
        code = 8;
        diff = -diff;
    }
    let mut delta = step >> 3;
    if diff >= step {
        code |= 4;
        diff -= step;
        delta += step;
    }
    if diff >= step >> 1 {
        code |= 2;
        diff -= step >> 1;
        delta += step >> 1;
    }
    if diff >= step >> 2 {
        code |= 1;
        delta += step >> 2;
    }
    *pred = if code & 8 != 0 { *pred - delta } else { *pred + delta }.clamp(-32768, 32767);
    *index = (*index + INDEX_TABLE[code as usize]).clamp(0, 88);
    code
}

pub fn encode_packet(frames: &[[f32; CHANNELS]]) -> Vec<u8> {
    let n = frames.len();
    let mut out = Vec::with_capacity(4 + CHANNELS * (4 + n.div_ceil(2)));
    out.push(CHANNELS as u8);
    out.push(0);
    out.extend_from_slice(&(n as u16).to_le_bytes());
    for c in 0..CHANNELS {
        let to_i = |f: f32| (f.clamp(-1.0, 1.0) * 32767.0) as i32;
        let mut pred = to_i(frames[0][c]);
        // indeks awal kira-kira dari selisih 2 sampel pertama agar tidak "lambat panas"
        let d0 = if n > 1 { (to_i(frames[1][c]) - pred).abs() } else { 0 };
        let mut index = STEP_TABLE.iter().position(|s| *s >= d0).unwrap_or(88) as i32;
        out.extend_from_slice(&(pred as i16).to_le_bytes());
        out.push(index as u8);
        out.push(0);
        let mut byte = 0u8;
        for (i, f) in frames.iter().enumerate() {
            let code = adpcm_nibble(to_i(f[c]), &mut pred, &mut index);
            if i % 2 == 0 {
                byte = code;
            } else {
                out.push(byte | (code << 4));
            }
        }
        if n % 2 == 1 {
            out.push(byte);
        }
    }
    out
}

/// Dekoder (dipakai untuk pengujian; browser punya versi JavaScript yang sama)
pub fn decode_packet(p: &[u8]) -> Option<Vec<Vec<i16>>> {
    let ch = *p.first()? as usize;
    let n = u16::from_le_bytes([*p.get(2)?, *p.get(3)?]) as usize;
    let mut off = 4;
    let mut res = Vec::new();
    for _ in 0..ch {
        let mut pred = i16::from_le_bytes([*p.get(off)?, *p.get(off + 1)?]) as i32;
        let mut index = *p.get(off + 2)? as i32;
        off += 4;
        let mut s = Vec::with_capacity(n);
        for i in 0..n {
            let b = *p.get(off + i / 2)?;
            let code = if i % 2 == 0 { b & 15 } else { b >> 4 };
            let step = STEP_TABLE[index as usize];
            let mut delta = step >> 3;
            if code & 4 != 0 { delta += step; }
            if code & 2 != 0 { delta += step >> 1; }
            if code & 1 != 0 { delta += step >> 2; }
            pred = if code & 8 != 0 { pred - delta } else { pred + delta }.clamp(-32768, 32767);
            index = (index + INDEX_TABLE[code as usize]).clamp(0, 88);
            s.push(pred as i16);
        }
        off += n.div_ceil(2);
        res.push(s);
    }
    Some(res)
}

// ───────────────────────── WASAPI loopback ─────────────────────────

#[cfg(target_os = "windows")]
mod wasapi {
    use super::*;
    use anyhow::{anyhow, Result};
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
        WAVEFORMATEXTENSIBLE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    #[derive(Clone, Copy)]
    enum Sample {
        F32,
        I16,
        I24,
        I32,
    }

    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    /// Tangkap suara dari perangkat output default sampai tidak ada pendengar / perangkat berubah
    pub fn run(tx: &broadcast::Sender<Packet>) -> Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let _com = ComGuard;
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let dev_id = dev.GetId()?.to_string().unwrap_or_default();
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;

            let fmt = client.GetMixFormat()?;
            let wf: WAVEFORMATEX = std::ptr::read_unaligned(fmt);
            let channels = wf.nChannels as usize;
            let rate = wf.nSamplesPerSec;
            let bits = wf.wBitsPerSample;
            let is_float = match wf.wFormatTag {
                3 => true,
                0xFFFE => {
                    let ext = std::ptr::read_unaligned(fmt as *const WAVEFORMATEXTENSIBLE);
                    let sub = std::ptr::addr_of!(ext.SubFormat).read_unaligned();
                    sub.data1 == 3
                }
                _ => false,
            };
            let kind = match (is_float, bits) {
                (true, 32) => Sample::F32,
                (false, 16) => Sample::I16,
                (false, 24) => Sample::I24,
                (false, 32) => Sample::I32,
                _ => {
                    CoTaskMemFree(Some(fmt as *const _));
                    return Err(anyhow!("format audio tidak didukung ({bits} bit)"));
                }
            };
            let block = wf.nBlockAlign as usize;
            let init = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                2_000_000, // buffer 200 ms
                0,
                fmt,
                None,
            );
            CoTaskMemFree(Some(fmt as *const _));
            init?;
            let cap: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            tracing::info!("suara PC: mulai ({rate} Hz, {channels} kanal)");

            let mut pk = Packetizer::new(rate);
            let mut frames: Vec<[f32; CHANNELS]> = Vec::with_capacity(4096);
            let mut last_dev_check = Instant::now();
            let result = loop {
                if tx.receiver_count() == 0 {
                    break Ok(());
                }
                std::thread::sleep(Duration::from_millis(10));
                // Ganti speaker/headset -> buka ulang perangkat default
                if last_dev_check.elapsed() > Duration::from_secs(2) {
                    last_dev_check = Instant::now();
                    if let Ok(d) = en.GetDefaultAudioEndpoint(eRender, eConsole) {
                        if d.GetId().ok().and_then(|p| p.to_string().ok()).unwrap_or_default() != dev_id {
                            break Ok(());
                        }
                    }
                }
                loop {
                    let n = match cap.GetNextPacketSize() {
                        Ok(n) => n,
                        Err(e) => {
                            let _ = client.Stop();
                            return Err(e.into());
                        }
                    };
                    if n == 0 {
                        break;
                    }
                    let mut data: *mut u8 = std::ptr::null_mut();
                    let mut count = 0u32;
                    let mut flags = 0u32;
                    cap.GetBuffer(&mut data, &mut count, &mut flags, None, None)?;
                    frames.clear();
                    let count = count as usize;
                    if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                        frames.resize(count, [0.0; CHANNELS]);
                    } else {
                        let bytes = std::slice::from_raw_parts(data, count * block);
                        for f in 0..count {
                            let base = f * block;
                            let rd = |c: usize| -> f32 {
                                let c = c.min(channels - 1);
                                read_sample(&bytes[base..], c, kind)
                            };
                            frames.push([rd(0), rd(1)]);
                        }
                    }
                    cap.ReleaseBuffer(count as u32)?;
                    pk.push(&frames, |p| {
                        let _ = tx.send(Arc::new(p));
                    });
                }
            };
            let _ = client.Stop();
            tracing::info!("suara PC: berhenti");
            result
        }
    }

    fn read_sample(frame: &[u8], ch: usize, kind: Sample) -> f32 {
        match kind {
            Sample::F32 => {
                let o = ch * 4;
                f32::from_le_bytes([frame[o], frame[o + 1], frame[o + 2], frame[o + 3]])
            }
            Sample::I16 => {
                let o = ch * 2;
                i16::from_le_bytes([frame[o], frame[o + 1]]) as f32 / 32768.0
            }
            Sample::I24 => {
                let o = ch * 3;
                let v = i32::from_le_bytes([0, frame[o], frame[o + 1], frame[o + 2]]) >> 8;
                v as f32 / 8_388_608.0
            }
            Sample::I32 => {
                let o = ch * 4;
                i32::from_le_bytes([frame[o], frame[o + 1], frame[o + 2], frame[o + 3]]) as f32 / 2_147_483_648.0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adpcm_roundtrip_sine() {
        // Sinus 1 kHz pada 48 kHz -> resample 32 kHz -> ADPCM -> dekode
        let mut pk = Packetizer::new(48_000);
        let input: Vec<[f32; 2]> = (0..4800)
            .map(|i| {
                let v = (i as f32 * 2.0 * std::f32::consts::PI * 1000.0 / 48_000.0).sin() * 0.5;
                [v, -v]
            })
            .collect();
        let mut packets = Vec::new();
        pk.push(&input, |p| packets.push(p));
        assert_eq!(packets.len(), 5); // 100 ms pada 32 kHz = 3200 frame = 5 paket
        let p = &packets[1];
        assert_eq!(p.len(), 4 + 2 * (4 + FRAMES_PER_PACKET / 2));
        let dec = decode_packet(p).unwrap();
        assert_eq!(dec.len(), 2);
        assert_eq!(dec[0].len(), FRAMES_PER_PACKET);
        // bandingkan dengan sinus ideal (fase dari posisi paket)
        let mut err = 0f64;
        for (i, s) in dec[0].iter().enumerate() {
            let t = (FRAMES_PER_PACKET + i) as f32 / SAMPLE_RATE as f32;
            let ideal = (t * 2.0 * std::f32::consts::PI * 1000.0).sin() * 0.5 * 32767.0;
            err += ((*s as f32 - ideal) as f64).powi(2);
            assert!((dec[1][i] as i32 + *s as i32).abs() < 2500, "kanal kanan harus kebalikan kiri");
        }
        let rms = (err / FRAMES_PER_PACKET as f64).sqrt();
        assert!(rms < 600.0, "error ADPCM terlalu besar: {rms}");
    }

    #[test]
    fn silence_is_not_sent() {
        let mut pk = Packetizer::new(48_000);
        let mut n = 0;
        pk.push(&vec![[0.0; 2]; 4800], |_| n += 1);
        assert_eq!(n, 0);
    }
}
