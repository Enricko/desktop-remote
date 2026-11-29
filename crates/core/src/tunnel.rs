use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

#[cfg(target_os = "windows")]
const EMBEDDED_CLOUDFLARED_GZ: &[u8] = include_bytes!("../assets/cloudflared.exe.gz");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelStatus {
    pub running: bool,
    pub pid: Option<u32>,
    pub message: String,
}

#[derive(Default)]
pub struct TunnelManager {
    child: Arc<Mutex<Option<Child>>>,
    last_message: Arc<Mutex<String>>,
    data_dir: PathBuf,
}

impl TunnelManager {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            child: Arc::new(Mutex::new(None)),
            last_message: Arc::new(Mutex::new("Tunnel belum dijalankan.".to_string())),
            data_dir,
        }
    }

    /// Menemukan atau mengekstrak `cloudflared` bawaan yang sudah di-embed di dalam .exe tunggal
    pub fn resolve_cloudflared_bin(data_dir: &Path) -> Result<PathBuf> {
        #[cfg(target_os = "windows")]
        {
            let target = data_dir.join("bin").join("cloudflared.exe");
            if target.exists() && std::fs::metadata(&target).map(|m| m.len() > 1_000_000).unwrap_or(false) {
                return Ok(target);
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut decoder = flate2::read::GzDecoder::new(EMBEDDED_CLOUDFLARED_GZ);
            let tmp = target.with_extension("exe.tmp");
            let mut out = std::fs::File::create(&tmp)?;
            std::io::copy(&mut decoder, &mut out)?;
            drop(out);
            std::fs::rename(&tmp, &target)?;
            Ok(target)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = data_dir;
            Ok(PathBuf::from("cloudflared"))
        }
    }

    pub async fn start_cloudflare(&self, token: &str) -> Result<TunnelStatus> {
        let token = token.trim();
        if token.is_empty() {
            return Err(anyhow!("Cloudflare Tunnel Token masih kosong."));
        }

        // Hentikan instance lama jika masih aktif
        self.stop().await?;

        let bin_path = {
            let dir = self.data_dir.clone();
            tokio::task::spawn_blocking(move || Self::resolve_cloudflared_bin(&dir)).await??
        };

        let mut cmd = Command::new(&bin_path);
        cmd.args(["tunnel", "--no-autoupdate", "run", "--token", token])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        // Jangan munculkan jendela console hitam di Windows
        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd
            .spawn()
            .map_err(|e| anyhow!("Gagal menjalankan cloudflared ({}): {e}", bin_path.display()))?;

        let pid = child.id();
        *self.child.lock().await = Some(child);
        *self.last_message.lock().await =
            format!("Cloudflare Tunnel aktif (PID: {}).", pid.unwrap_or(0));

        Ok(self.status().await)
    }

    pub async fn stop(&self) -> Result<TunnelStatus> {
        let mut guard = self.child.lock().await;
        if let Some(mut child) = guard.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
            *self.last_message.lock().await = "Cloudflare Tunnel dihentikan.".to_string();
        }
        drop(guard);
        Ok(self.status().await)
    }

    pub async fn status(&self) -> TunnelStatus {
        let mut guard = self.child.lock().await;
        if let Some(child) = guard.as_mut() {
            match child.try_wait() {
                Ok(None) => {
                    return TunnelStatus {
                        running: true,
                        pid: child.id(),
                        message: self.last_message.lock().await.clone(),
                    };
                }
                Ok(Some(code)) => {
                    *guard = None;
                    let msg = format!("Cloudflare Tunnel berhenti (exit code: {code}).");
                    *self.last_message.lock().await = msg.clone();
                    return TunnelStatus {
                        running: false,
                        pid: None,
                        message: msg,
                    };
                }
                Err(e) => {
                    *guard = None;
                    let msg = format!("Error memeriksa tunnel: {e}");
                    *self.last_message.lock().await = msg.clone();
                    return TunnelStatus {
                        running: false,
                        pid: None,
                        message: msg,
                    };
                }
            }
        }
        TunnelStatus {
            running: false,
            pid: None,
            message: self.last_message.lock().await.clone(),
        }
    }
}
