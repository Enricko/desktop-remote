pub mod capture;
pub mod config;
pub mod db;
#[cfg(target_os = "windows")]
mod dxgi;
pub mod platform;
pub mod preview;
pub mod tunnel;
pub mod access;
pub mod chat;
pub mod sysaudio;

use anyhow::Result;
use config::AppConfig;
use db::Database;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tunnel::TunnelManager;

/// Pelindung brute-force sederhana per IP (5x gagal dalam 5 menit -> blokir 10 menit)
#[derive(Default)]
pub struct RateLimiter {
    attempts: std::sync::Mutex<HashMap<String, (u32, Instant)>>,
}

impl RateLimiter {
    pub fn check_blocked(&self, ip: &str) -> Option<u64> {
        let mut map = self.attempts.lock().unwrap();
        if let Some((count, ts)) = map.get(ip) {
            let elapsed = ts.elapsed();
            if *count >= 5 {
                let ban_duration = Duration::from_secs(600);
                if elapsed < ban_duration {
                    return Some((ban_duration - elapsed).as_secs());
                } else {
                    map.remove(ip);
                }
            } else if elapsed > Duration::from_secs(300) {
                map.remove(ip);
            }
        }
        None
    }

    pub fn record_failure(&self, ip: &str) {
        let mut map = self.attempts.lock().unwrap();
        let entry = map.entry(ip.to_string()).or_insert((0, Instant::now()));
        if entry.1.elapsed() > Duration::from_secs(300) {
            *entry = (1, Instant::now());
        } else {
            entry.0 += 1;
            entry.1 = Instant::now();
        }
    }

    pub fn record_success(&self, ip: &str) {
        let mut map = self.attempts.lock().unwrap();
        map.remove(ip);
    }
}

pub struct CoreState {
    pub data_dir: PathBuf,
    pub config: RwLock<AppConfig>,
    pub db: Database,
    pub tunnel: TunnelManager,
    pub rate_limiter: RateLimiter,
    /// Sinyal berhenti layanan remote: `true` = server & semua sesi remote harus ditutup
    pub stop_signal: tokio::sync::watch::Sender<bool>,
    /// Chat & panggilan suara host <-> client
    pub chat: chat::ChatHub,
    /// Suara PC ke browser
    pub sysaudio: sysaudio::SysAudio,
}

impl CoreState {
    pub fn init() -> Result<Arc<Self>> {
        let data_dir = AppConfig::data_dir();
        let config = AppConfig::load_or_create(&data_dir)?;
        let db = Database::open(&data_dir)?;
        let _ = platform::apply_prevent_sleep(config.prevent_sleep);

        Ok(Arc::new(Self {
            tunnel: TunnelManager::new(data_dir.clone()),
            data_dir,
            config: RwLock::new(config),
            db,
            rate_limiter: RateLimiter::default(),
            stop_signal: tokio::sync::watch::channel(false).0,
            chat: chat::ChatHub::new(),
            sysaudio: sysaudio::SysAudio::new(),
        }))
    }

    pub fn get_config(&self) -> AppConfig {
        self.config.read().unwrap().clone()
    }

    pub fn update_config(&self, new_cfg: AppConfig) -> Result<()> {
        new_cfg.save(&self.data_dir)?;
        let _ = platform::apply_prevent_sleep(new_cfg.prevent_sleep);
        *self.config.write().unwrap() = new_cfg;
        Ok(())
    }
}
