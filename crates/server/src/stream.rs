//! Streaming layar adaptif untuk Web Remote.
//!
//! - **Kontrol aliran berbasis ACK**: browser mengirim `ack` setelah selesai menggambar frame.
//!   Server hanya boleh punya beberapa frame "di jalan". Jika internet lambat, frame lama
//!   tidak menumpuk (tidak ada delay yang makin lama) — yang dikirim selalu gambar terbaru.
//! - **Kualitas & resolusi adaptif**: tiap detik server menilai jeda ACK & lamanya menunggu.
//!   Jika jaringan/PC kewalahan, kualitas JPEG lalu resolusi diturunkan; jika lancar, dinaikkan lagi.
//! - **Keep-alive**: statistik dikirim tiap detik; sesi ditutup jika browser diam > 30 detik.

use axum::extract::ws::{Message, WebSocket};
use desktop_remote_core::{access, platform};
use desktop_remote_core::capture::{self, RemoteInputEvent};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamMode {
    /// Otomatis menyesuaikan kualitas & resolusi dengan kondisi jaringan
    Auto,
    /// Hemat data untuk internet lambat / kuota terbatas
    Low,
    /// Kualitas tetap menengah
    Balanced,
    /// Resolusi asli, kualitas tinggi (untuk LAN cepat)
    Sharp,
}

struct Profile {
    adaptive: bool,
    q_min: u8,
    q_max: u8,
    q_start: u8,
    min_w: usize,
    max_w: usize,
    max_fps: u64,
    max_inflight: u32,
}

impl StreamMode {
    fn profile(self) -> Profile {
        match self {
            StreamMode::Auto => Profile {
                adaptive: true,
                q_min: 30,
                q_max: 75,
                q_start: 60,
                min_w: 854,
                max_w: 1920,
                max_fps: 60,
                max_inflight: 3,
            },
            StreamMode::Low => Profile {
                adaptive: true,
                q_min: 25,
                q_max: 50,
                q_start: 40,
                min_w: 640,
                max_w: 1280,
                max_fps: 20,
                max_inflight: 2,
            },
            StreamMode::Balanced => Profile {
                adaptive: false,
                q_min: 65,
                q_max: 65,
                q_start: 65,
                min_w: 1920,
                max_w: 1920,
                max_fps: 60,
                max_inflight: 3,
            },
            StreamMode::Sharp => Profile {
                adaptive: false,
                q_min: 85,
                q_max: 85,
                q_start: 85,
                min_w: usize::MAX,
                max_w: usize::MAX,
                max_fps: 60,
                max_inflight: 4,
            },
        }
    }

    fn name(self) -> &'static str {
        match self {
            StreamMode::Auto => "auto",
            StreamMode::Low => "low",
            StreamMode::Balanced => "balanced",
            StreamMode::Sharp => "sharp",
        }
    }
}

/// Status bersama antara thread capture & loop WebSocket
#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    force_kf: AtomicBool,
    acked: AtomicU32,
    /// Rata-rata jeda dari frame dikirim sampai browser selesai menggambar (ms)
    ack_delay_ms: AtomicU32,
    sent: Mutex<VecDeque<(u32, Instant)>>,
}

impl Shared {
    fn on_ack(&self, seq: u32) {
        self.acked.store(seq, Ordering::Release);
        let mut sent = self.sent.lock().unwrap();
        while let Some(&(s, t)) = sent.front() {
            if s.wrapping_sub(seq) as i32 > 0 {
                break;
            }
            sent.pop_front();
            if s == seq {
                let sample = t.elapsed().as_millis().min(10_000) as u32;
                let old = self.ack_delay_ms.load(Ordering::Relaxed);
                let ewma = if old == 0 { sample } else { (old * 3 + sample) / 4 };
                self.ack_delay_ms.store(ewma.max(1), Ordering::Relaxed);
            }
        }
    }
}

enum Out {
    Frame(Vec<u8>),
    Text(String),
}

/// Daftar lebar output yang dicoba (besar -> kecil), dibatasi profil & layar asli
fn width_levels(native: usize, p: &Profile) -> Vec<usize> {
    // Tangga kualitas ala YouTube (lebar untuk 16:9): 1440p, 1080p, 900p, 720p, 540p, 480p, 360p.
    // Yang turun hanya ketajaman gambar; browser tetap menampilkannya memenuhi layar.
    let mut v: Vec<usize> = [native, 2560, 1920, 1600, 1280, 960, 854, 640]
        .into_iter()
        .filter(|w| *w <= native && *w <= p.max_w.max(640))
        .collect();
    if v.is_empty() {
        v.push(native);
    }
    v.sort_unstable_by(|a, b| b.cmp(a));
    v.dedup();
    let min_w = p.min_w.min(native);
    let keep: Vec<usize> = v.iter().copied().filter(|w| *w >= min_w).collect();
    if keep.is_empty() { vec![v[0]] } else { keep }
}

/// Mengembalikan (username, role) sesi saat ini, atau None jika sesi sudah tidak berlaku
pub type AccessCheck = Arc<dyn Fn() -> Option<(String, String)> + Send + Sync>;

pub async fn run(
    socket_tx: SplitSink<WebSocket, Message>,
    mut ws_rx: SplitStream<WebSocket>,
    mut stop_rx: tokio::sync::watch::Receiver<bool>,
    fps: u64,
    mode: StreamMode,
    access_check: AccessCheck,
) {
    let mut who = access_check();
    let mut who_checked = Instant::now();
    let profile = mode.profile();
    let fps = fps.clamp(5, profile.max_fps);
    let shared = Arc::new(Shared::default());
    shared.force_kf.store(true, Ordering::Relaxed);

    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<Out>(4);

    // ── Thread capture & encode ──
    let sh = Arc::clone(&shared);
    let cap_thread = std::thread::spawn(move || capture_loop(sh, out_tx, fps, mode, profile));

    // ── Task pengirim ──
    let mut ws_tx = socket_tx;
    let mut send_task = tokio::spawn(async move {
        while let Some(out) = out_rx.recv().await {
            let msg = match out {
                Out::Frame(b) => Message::Binary(b),
                Out::Text(t) => Message::Text(t),
            };
            // Koneksi macet total > 20 detik = anggap putus
            match tokio::time::timeout(Duration::from_secs(20), ws_tx.send(msg)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => { tracing::info!("remote: gagal kirim: {e}"); break }
                Err(_) => { tracing::warn!("remote: kirim macet > 20 detik"); break }
            }
        }
        let _ = ws_tx.close().await;
    });

    // ── Loop penerima input dari browser ──
    let mut last_msg = Instant::now();
    loop {
        if *stop_rx.borrow_and_update() {
            break;
        }
        let idle_deadline = tokio::time::Instant::from_std(last_msg + Duration::from_secs(30));
        tokio::select! {
            msg = ws_rx.next() => match msg {
                Some(Ok(Message::Text(txt))) => {
                    last_msg = Instant::now();
                    if let Ok(ev) = serde_json::from_str::<RemoteInputEvent>(&txt) {
                        match ev {
                            RemoteInputEvent::Ack { seq } => shared.on_ack(seq),
                            RemoteInputEvent::ForceKeyframe => shared.force_kf.store(true, Ordering::Release),
                            RemoteInputEvent::Ping => {}
                            other => {
                                if who_checked.elapsed() > Duration::from_secs(3) {
                                    who = access_check();
                                    who_checked = Instant::now();
                                }
                                // Akun "Hanya lihat" (atau sesi yang sudah dicabut): input ditolak
                                match &who {
                                    Some((name, role)) if access::can_control(role) => {
                                        access::note_remote_input(name, role);
                                        let _ = capture::inject_input(&other);
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                Some(Ok(Message::Close(_))) | None => { tracing::info!("remote: browser menutup koneksi"); break }
                Some(Err(e)) => { tracing::info!("remote: koneksi error: {e}"); break }
                Some(Ok(_)) => last_msg = Instant::now(),
            },
            _ = &mut send_task => { tracing::warn!("remote: pengiriman berhenti (macet/thread capture selesai)"); break }
            _ = tokio::time::sleep_until(idle_deadline) => { tracing::info!("remote: browser diam 30 detik, sesi ditutup"); break }
            changed = stop_rx.changed() => {
                if changed.is_err() {
                    break;
                }
            }
        }
    }

    shared.stop.store(true, Ordering::Relaxed);
    send_task.abort();
    let _ = tokio::task::spawn_blocking(move || cap_thread.join()).await;
}

fn capture_loop(
    sh: Arc<Shared>,
    out_tx: tokio::sync::mpsc::Sender<Out>,
    fps: u64,
    mode: StreamMode,
    p: Profile,
) {
    let mut cap = match capture::FastCapturer::new() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("remote: capture gagal dibuka: {e:#}");
            let _ = out_tx.blocking_send(Out::Text(
                serde_json::json!({ "type": "status", "message": format!("Capture layar gagal: {e}") })
                    .to_string(),
            ));
            return;
        }
    };
    let (native_w, _) = cap.dimensions();
    let levels = width_levels(native_w as usize, &p);
    let mut level = 0usize;
    let mut q = p.q_start;
    cap.set_output_width(levels[level]);

    let interval = Duration::from_micros(1_000_000 / fps);
    cap.wait_ms = (interval.as_millis() as u32).clamp(1, 50);

    let mut window_start = Instant::now();
    let mut eval_start = Instant::now();
    let mut frames = 0u32;
    let mut bytes = 0usize;
    let mut stall = Duration::ZERO;
    let mut eval_stall = Duration::ZERO;
    let mut eval_frames = 0u32;
    let mut good_streak = 0u32;
    // Jumlah frame yang boleh "di jalan" juga adaptif: makin lambat jaringan, makin sedikit (jeda lebih kecil)
    let mut inflight_limit = p.max_inflight;

    while !sh.stop.load(Ordering::Relaxed) {
        let t0 = Instant::now();

        // Kontrol aliran: tunggu jika terlalu banyak frame belum di-ACK browser
        let inflight = cap.last_seq().wrapping_sub(sh.acked.load(Ordering::Acquire));
        if inflight >= inflight_limit {
            std::thread::sleep(Duration::from_millis(2));
            let w = t0.elapsed();
            stall += w;
            eval_stall += w;
        } else {
            let kf = sh.force_kf.swap(false, Ordering::AcqRel);
            match cap.capture_delta_packet(q, kf) {
                Ok(Some(pkt)) => {
                    sh.sent.lock().unwrap().push_back((cap.last_seq(), Instant::now()));
                    frames += 1;
                    eval_frames += 1;
                    bytes += pkt.len();
                    if out_tx.blocking_send(Out::Frame(pkt)).is_err() {
                        break;
                    }
                }
                Ok(None) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
            let el = t0.elapsed();
            if el < interval {
                std::thread::sleep(interval - el);
            }
        }

        // ── Evaluasi kondisi tiap 0,5 detik ──
        if eval_start.elapsed() >= Duration::from_millis(500) {
            let delay = sh.ack_delay_ms.load(Ordering::Relaxed);
            let stall_ms = eval_stall.as_millis() as u32;
            let busy = eval_frames > 0 || stall_ms > 0;
            if p.adaptive && busy {
                let severe = delay > 900;
                let bad = delay > 300 || stall_ms > 225;
                let good = delay < 150 && stall_ms < 60;
                if bad {
                    good_streak = 0;
                    // Kurangi antrean dulu (jeda turun), lalu kualitas, lalu resolusi
                    if delay > 300 && inflight_limit > 1 {
                        inflight_limit -= 1;
                    }
                    let steps = if severe { 2 } else { 1 };
                    for _ in 0..steps {
                        if q > 50 {
                            q = q.saturating_sub(10).max(p.q_min);
                        } else if level + 1 < levels.len() {
                            level += 1;
                        } else if q > p.q_min {
                            q = q.saturating_sub(5).max(p.q_min);
                        }
                    }
                    cap.set_output_width(levels[level]);
                } else if good {
                    good_streak += 1;
                    // Naik perlahan (tiap 3 detik lancar) agar tidak naik-turun terus
                    if good_streak >= 6 {
                        good_streak = 0;
                        if inflight_limit < p.max_inflight {
                            inflight_limit += 1;
                        } else if q < 50.min(p.q_max) {
                            q = (q + 5).min(p.q_max);
                        } else if level > 0 {
                            level -= 1;
                            cap.set_output_width(levels[level]);
                        } else if q < p.q_max {
                            q = (q + 5).min(p.q_max);
                        }
                    }
                } else {
                    good_streak = 0;
                }
            }
            eval_start = Instant::now();
            eval_stall = Duration::ZERO;
            eval_frames = 0;
        }

        // ── Statistik ke browser tiap 1 detik (sekaligus keep-alive) ──
        if window_start.elapsed() >= Duration::from_secs(1) {
            let delay = sh.ack_delay_ms.load(Ordering::Relaxed);
            let stall_ms = stall.as_millis() as u32;
            let (ow, oh) = cap.output_dimensions();
            let stats = serde_json::json!({
                "type": "stats",
                "fps": frames,
                "kbps": bytes / 1024,
                "delay_ms": delay,
                "quality": q,
                "width": ow,
                "height": oh,
                "backend": cap.backend(),
                "mode": mode.name(),
                "limited": stall_ms > 300,
                // Kondisi yang dikunci Windows (gambar/kontrol tampak berhenti)
                "secure_desktop": platform::secure_desktop_active(),
                "admin_window": platform::blocked_admin_window(),
            });
            if out_tx.blocking_send(Out::Text(stats.to_string())).is_err() {
                break;
            }
            window_start = Instant::now();
            frames = 0;
            bytes = 0;
            stall = Duration::ZERO;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_levels_respect_profile() {
        assert_eq!(
            width_levels(2560, &StreamMode::Auto.profile()),
            vec![1920, 1600, 1280, 960, 854]
        );
        assert_eq!(width_levels(1366, &StreamMode::Low.profile()), vec![1280, 960, 854, 640]);
        assert_eq!(width_levels(2560, &StreamMode::Sharp.profile()), vec![2560]);
        assert_eq!(width_levels(1280, &StreamMode::Balanced.profile()), vec![1280]);
    }

    #[test]
    fn ack_updates_delay() {
        let s = Shared::default();
        s.sent.lock().unwrap().push_back((1, Instant::now()));
        s.sent.lock().unwrap().push_back((2, Instant::now()));
        s.on_ack(2);
        assert_eq!(s.acked.load(Ordering::Relaxed), 2);
        assert!(s.sent.lock().unwrap().is_empty());
        assert!(s.ack_delay_ms.load(Ordering::Relaxed) >= 1);
    }
}
