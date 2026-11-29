use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NetworkMode {
    /// Cloudflare Tunnel (HTTPS otomatis, tanpa port forwarding)
    CloudflareTunnel,
    /// Domain / IP Public langsung (reverse proxy / TLS)
    PublicDomain,
    /// Jaringan lokal (LAN) atau VPN Private (Tailscale / ZeroTier)
    PrivateVpn,
}

impl Default for NetworkMode {
    fn default() -> Self {
        Self::PrivateVpn
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// Nama perangkat yang tampil di Web Portal
    pub device_name: String,
    /// Alamat bind server Axum lokal (misal 127.0.0.1:8787 atau 0.0.0.0:8787)
    pub bind_addr: String,
    /// Mode jaringan untuk akses eksternal
    pub network_mode: NetworkMode,
    /// Domain publik untuk Web Portal (kosong = belum diatur)
    pub public_domain: String,
    /// IP Public / IP Tailscale / IP LAN untuk akses RDP native
    pub rdp_host_hint: String,
    /// Port RDP Windows lokal (default 3389)
    pub rdp_port: u16,
    /// Token Cloudflare Tunnel (opsional jika tunnel dijalankan oleh aplikasi ini)
    pub cloudflare_token: String,
    /// Jalankan otomatis saat Windows boot / login
    pub auto_start: bool,
    /// Cegah laptop masuk mode Sleep saat service aktif
    pub prevent_sleep: bool,
    /// Paksa HTTPS di URL pratinjau
    pub use_https: bool,
    /// Langsung aktifkan layanan remote saat aplikasi dibuka
    #[serde(default = "default_true")]
    pub start_service_on_launch: bool,
    /// Tema aplikasi desktop: "system" (ikut Windows), "light", atau "dark"
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Tunnel dibuat lewat "Login dengan Cloudflare" (cloudflared perlu diberi tahu alamat web lokal)
    #[serde(default)]
    pub cloudflare_login: bool,
    /// Jalankan aplikasi sebagai Administrator (agar jendela Administrator bisa dikontrol dari jauh)
    #[serde(default)]
    pub run_as_admin: bool,
    /// Nilai UAC (ConsentPromptBehaviorAdmin) sebelum "Selalu izinkan Administrator" dinyalakan
    #[serde(default = "default_uac_restore")]
    pub uac_restore: u32,
    /// Alamat yang sudah didaftarkan ke tunnel lewat login (untuk mendeteksi alamat yang diganti)
    #[serde(default)]
    pub cloudflare_route: String,
    /// Versi aplikasi desktop yang terakhir dibuka (untuk menampilkan "Yang baru" setelah update)
    #[serde(default)]
    pub last_version: String,
}

fn default_uac_restore() -> u32 {
    5 // bawaan Windows: tanya persetujuan untuk program non-Windows
}

fn default_theme() -> String {
    "system".to_string()
}

fn default_true() -> bool {
    true
}

/// Nama default perangkat = nama komputer Windows (COMPUTERNAME), fallback "Desktop Remote"
fn default_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Desktop Remote".to_string())
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            device_name: default_device_name(),
            bind_addr: "0.0.0.0:8787".to_string(),
            network_mode: NetworkMode::PrivateVpn,
            public_domain: String::new(),
            rdp_host_hint: String::new(),
            rdp_port: 3389,
            cloudflare_token: String::new(),
            auto_start: false,
            prevent_sleep: true,
            use_https: true,
            start_service_on_launch: true,
            theme: default_theme(),
            cloudflare_login: false,
            run_as_admin: false,
            uac_restore: default_uac_restore(),
            cloudflare_route: String::new(),
            last_version: String::new(),
        }
    }
}

impl AppConfig {
    pub fn data_dir() -> PathBuf {
        if let Ok(custom) = std::env::var("DESKTOP_REMOTE_DATA_DIR") {
            return PathBuf::from(custom);
        }
        if let Some(proj) = directories::ProjectDirs::from("", "", "DesktopRemote") {
            return proj.data_local_dir().to_path_buf();
        }
        PathBuf::from("./data")
    }

    pub fn config_path(data_dir: &Path) -> PathBuf {
        data_dir.join("config.json")
    }

    pub fn load_or_create(data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let path = Self::config_path(data_dir);
        if path.exists() {
            let raw = std::fs::read_to_string(&path)?;
            let cfg: Self = serde_json::from_str(&raw)?;
            Ok(cfg)
        } else {
            let cfg = Self::default();
            cfg.save(data_dir)?;
            Ok(cfg)
        }
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        std::fs::create_dir_all(data_dir)?;
        let path = Self::config_path(data_dir);
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    pub fn web_base_url(&self) -> String {
        let scheme = if self.use_https { "https" } else { "http" };
        let host = self.public_domain.trim().trim_end_matches('/');
        if host.is_empty() {
            format!("http://{}", self.bind_addr)
        } else if host.starts_with("http://") || host.starts_with("https://") {
            host.to_string()
        } else {
            format!("{scheme}://{host}")
        }
    }
}
