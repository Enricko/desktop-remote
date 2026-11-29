//! Chat teks & panggilan suara dua arah antara host (aplikasi PC) dan client (browser).
//!
//! Semua pesan lewat satu "hub" di memori: aplikasi desktop, halaman remote di browser, dan
//! jendela panggilan di PC host sama-sama berlangganan ke hub ini. Suara dikirim sebagai audio
//! μ-law 16 kHz mono (±16 KB/detik) lewat WebSocket, jadi tetap jalan lewat Cloudflare Tunnel
//! tanpa perlu server TURN.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

/// Jumlah pesan yang disimpan untuk ditampilkan ke perangkat yang baru tersambung
const HISTORY_LIMIT: usize = 200;
/// Batas panjang satu pesan
pub const MAX_TEXT: usize = 2000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatMessage {
    pub id: u64,
    /// true = dikirim dari aplikasi PC (host)
    pub from_host: bool,
    pub name: String,
    pub text: String,
    /// Waktu kirim (unix detik)
    pub ts: i64,
}

/// Status panggilan suara
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    Idle,
    /// Client (browser) sedang memanggil host
    RingingFromClient,
    /// Host sedang memanggil client
    RingingFromHost,
    Active,
}

#[derive(Debug, Clone)]
pub enum HubEvent {
    Chat(ChatMessage),
    /// Perubahan panggilan. `action`: ring | accept | decline | end | busy
    Call { from_host: bool, action: String, name: String, state: CallState },
    /// Potongan audio μ-law 16 kHz dari salah satu sisi
    Audio { from_host: bool, data: Arc<Vec<u8>> },
}

pub struct ChatHub {
    tx: broadcast::Sender<HubEvent>,
    history: Mutex<VecDeque<ChatMessage>>,
    next_id: AtomicU64,
    call: Mutex<CallState>,
    /// Nama pihak yang sedang memanggil
    call_peer: Mutex<String>,
    /// Kunci rahasia halaman panggilan host (hanya bisa dibuka dari PC ini)
    host_key: String,
}

impl Default for ChatHub {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatHub {
    pub fn new() -> Self {
        Self {
            tx: broadcast::channel(512).0,
            history: Mutex::new(VecDeque::new()),
            next_id: AtomicU64::new(1),
            call: Mutex::new(CallState::Idle),
            call_peer: Mutex::new(String::new()),
            host_key: uuid::Uuid::new_v4().simple().to_string(),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<HubEvent> {
        self.tx.subscribe()
    }

    pub fn host_key(&self) -> &str {
        &self.host_key
    }

    pub fn history(&self) -> Vec<ChatMessage> {
        self.history.lock().unwrap().iter().cloned().collect()
    }

    pub fn call_state(&self) -> CallState {
        *self.call.lock().unwrap()
    }

    /// Nama yang memulai panggilan saat ini
    pub fn call_peer(&self) -> String {
        self.call_peer.lock().unwrap().clone()
    }

    /// Kirim pesan chat. Mengembalikan None jika teks kosong.
    pub fn post(&self, from_host: bool, name: &str, text: &str) -> Option<ChatMessage> {
        let text: String = text.trim().chars().take(MAX_TEXT).collect();
        if text.is_empty() {
            return None;
        }
        let msg = ChatMessage {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            from_host,
            name: name.trim().chars().take(60).collect(),
            text,
            ts: chrono::Utc::now().timestamp(),
        };
        {
            let mut h = self.history.lock().unwrap();
            h.push_back(msg.clone());
            while h.len() > HISTORY_LIMIT {
                h.pop_front();
            }
        }
        let _ = self.tx.send(HubEvent::Chat(msg.clone()));
        Some(msg)
    }

    /// Proses aksi panggilan dari salah satu sisi. Mengembalikan status baru.
    pub fn call_action(&self, from_host: bool, action: &str, name: &str) -> CallState {
        let mut st = self.call.lock().unwrap();
        let (next, action) = match (action, *st) {
            ("ring", CallState::Idle) => {
                (if from_host { CallState::RingingFromHost } else { CallState::RingingFromClient }, "ring")
            }
            // Sudah ada panggilan lain
            ("ring", s) => {
                let _ = self.tx.send(HubEvent::Call { from_host: !from_host, action: "busy".into(), name: name.into(), state: s });
                return s;
            }
            // Hanya pihak yang dipanggil yang bisa mengangkat / menolak
            ("accept", CallState::RingingFromClient) if from_host => (CallState::Active, "accept"),
            ("accept", CallState::RingingFromHost) if !from_host => (CallState::Active, "accept"),
            ("decline", CallState::RingingFromClient) if from_host => (CallState::Idle, "decline"),
            ("decline", CallState::RingingFromHost) if !from_host => (CallState::Idle, "decline"),
            ("end", s) if s != CallState::Idle => (CallState::Idle, "end"),
            (_, s) => return s,
        };
        *st = next;
        drop(st);
        if action == "ring" {
            *self.call_peer.lock().unwrap() = name.to_string();
        }
        let _ = self.tx.send(HubEvent::Call { from_host, action: action.into(), name: name.into(), state: next });
        next
    }

    /// Teruskan audio hanya saat panggilan aktif
    pub fn audio(&self, from_host: bool, data: Vec<u8>) {
        if data.is_empty() || data.len() > 16_000 || self.call_state() != CallState::Active {
            return;
        }
        let _ = self.tx.send(HubEvent::Audio { from_host, data: Arc::new(data) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_history_and_limits() {
        let hub = ChatHub::new();
        let mut rx = hub.subscribe();
        assert!(hub.post(false, "budi", "   ").is_none());
        let m = hub.post(true, "PC", " halo ").unwrap();
        assert_eq!(m.text, "halo");
        assert!(matches!(rx.try_recv(), Ok(HubEvent::Chat(_))));
        for i in 0..250 {
            hub.post(false, "budi", &format!("pesan {i}"));
        }
        assert_eq!(hub.history().len(), HISTORY_LIMIT);
        assert_eq!(hub.history().last().unwrap().text, "pesan 249");
    }

    #[test]
    fn call_flow() {
        let hub = ChatHub::new();
        // Audio diabaikan saat tidak ada panggilan
        let mut rx = hub.subscribe();
        hub.audio(false, vec![1, 2, 3]);
        assert!(rx.try_recv().is_err());

        assert_eq!(hub.call_action(false, "ring", "budi"), CallState::RingingFromClient);
        // Yang memanggil tidak bisa mengangkat panggilannya sendiri
        assert_eq!(hub.call_action(false, "accept", "budi"), CallState::RingingFromClient);
        // Panggilan kedua -> sibuk
        assert_eq!(hub.call_action(true, "ring", "PC"), CallState::RingingFromClient);
        assert_eq!(hub.call_action(true, "accept", "PC"), CallState::Active);
        hub.audio(true, vec![0xff; 320]);
        assert_eq!(hub.call_action(false, "end", "budi"), CallState::Idle);

        assert_eq!(hub.call_action(true, "ring", "PC"), CallState::RingingFromHost);
        assert_eq!(hub.call_action(false, "decline", "budi"), CallState::Idle);

        let events: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(events.iter().any(|e| matches!(e, HubEvent::Audio { from_host: true, .. })));
        assert!(events.iter().any(|e| matches!(e, HubEvent::Call { action, .. } if action == "busy")));
    }
}
