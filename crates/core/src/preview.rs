use crate::config::{AppConfig, NetworkMode};
use crate::platform::HostDiagnostics;
use qrcode::render::svg;
use qrcode::QrCode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccessPreview {
    pub web_portal_url: String,
    pub web_remote_url: String,
    pub lan_web_url: String,
    pub lan_rdp_address: String,
    pub tailscale_web_url: Option<String>,
    pub tailscale_rdp_address: Option<String>,
    pub rdp_address: String,
    pub qr_svg: String,
    pub security_badge: String,
    pub security_note: String,
    pub steps_browser: Vec<String>,
    pub steps_rdp_native: Vec<String>,
}

fn web_port_from_bind(bind_addr: &str) -> &str {
    bind_addr.rsplit(':').next().unwrap_or("8787")
}

pub fn build_access_preview(cfg: &AppConfig, diag: &HostDiagnostics) -> AccessPreview {
    let port = web_port_from_bind(&cfg.bind_addr);
    let lan_ip = diag.local_ip.as_str();
    let lan_web_url = format!("http://{lan_ip}:{port}");
    let lan_rdp_address = format!("{lan_ip}:{}", cfg.rdp_port);

    let tailscale_web_url = diag
        .tailscale_ip
        .as_ref()
        .map(|ts| format!("http://{ts}:{port}"));
    let tailscale_rdp_address = diag
        .tailscale_ip
        .as_ref()
        .map(|ts| format!("{ts}:{}", cfg.rdp_port));

    let web_base = match cfg.network_mode {
        NetworkMode::PrivateVpn => tailscale_web_url
            .clone()
            .unwrap_or_else(|| lan_web_url.clone()),
        _ => cfg.web_base_url(),
    };
    let web_remote = format!("{}/remote", web_base.trim_end_matches('/'));

    let rdp_host = if !cfg.rdp_host_hint.trim().is_empty() && cfg.rdp_host_hint.trim() != "100.64.0.10" {
        cfg.rdp_host_hint.trim().to_string()
    } else if let Some(ref ts) = diag.tailscale_ip {
        ts.clone()
    } else {
        lan_ip.to_string()
    };
    let rdp_address = format!("{rdp_host}:{}", cfg.rdp_port);

    let qr_svg = QrCode::new(web_base.as_bytes())
        .map(|code| {
            code.render::<svg::Color>()
                .min_dimensions(180, 180)
                .dark_color(svg::Color("#0f172a"))
                .light_color(svg::Color("#ffffff"))
                .build()
        })
        .unwrap_or_default();

    let (security_badge, security_note) = match cfg.network_mode {
        NetworkMode::CloudflareTunnel => (
            "Aman (Cloudflare Tunnel + HTTPS)".to_string(),
            "Port RDP 3389 tidak terekspos ke publik. Web Portal dienkripsi otomatis oleh Cloudflare.".to_string(),
        ),
        NetworkMode::PrivateVpn => (
            "Sangat Aman (IP Private LAN & Tailscale VPN)".to_string(),
            "Hanya bisa diakses dari perangkat di WiFi/LAN yang sama atau lewat jaringan Tailscale pribadi.".to_string(),
        ),
        NetworkMode::PublicDomain => (
            "Perhatian (IP Public / Reverse Proxy)".to_string(),
            "Pastikan Web Portal memakai HTTPS (TLS) dan jangan port-forward 3389 langsung ke publik tanpa VPN.".to_string(),
        ),
    };

    let mut steps_browser = vec![
        format!("Buka browser di HP/Laptop dan kunjungi: {web_base}"),
        format!("Jika satu WiFi/LAN yang sama, bisa langsung buka: {lan_web_url}"),
    ];
    if let Some(ref ts_web) = tailscale_web_url {
        steps_browser.push(format!("Jika lewat Tailscale VPN, buka: {ts_web}"));
    }
    steps_browser.push(
        "Login dengan username & password di menu Users, lalu klik 'Buka Web Remote'.".to_string(),
    );

    let mut steps_rdp_native = vec![
        format!("Jaringan LAN sama (WiFi/Kabel): konek RDP ke {lan_rdp_address}"),
    ];
    if let Some(ref ts_rdp) = tailscale_rdp_address {
        steps_rdp_native.push(format!("Lewat Tailscale (dari mana saja): konek RDP ke {ts_rdp}"));
    } else {
        steps_rdp_native.push("Install & login Tailscale di laptop ini dan HP/PC client untuk dapat IP private 100.x.y.z.".to_string());
    }
    steps_rdp_native.push("Atau klik tombol 'Download File .rdp' lalu klik 2x filenya.".to_string());

    AccessPreview {
        web_portal_url: web_base,
        web_remote_url: web_remote,
        lan_web_url,
        lan_rdp_address,
        tailscale_web_url,
        tailscale_rdp_address,
        rdp_address,
        qr_svg,
        security_badge,
        security_note,
        steps_browser,
        steps_rdp_native,
    }
}

/// Menghasilkan isi file `.rdp` resmi Windows yang bisa langsung dibuka 2x klik
pub fn generate_rdp_file(cfg: &AppConfig, diag: &HostDiagnostics, username_hint: &str) -> String {
    let host = if !cfg.rdp_host_hint.trim().is_empty() && cfg.rdp_host_hint.trim() != "100.64.0.10" {
        cfg.rdp_host_hint.trim()
    } else if let Some(ref ts) = diag.tailscale_ip {
        ts.as_str()
    } else {
        diag.local_ip.as_str()
    };
    format!(
        "full address:s:{host}:{port}\r\n\
         username:s:{user}\r\n\
         prompt for credentials:i:1\r\n\
         administrative session:i:0\r\n\
         screen mode id:i:2\r\n\
         use multimon:i:0\r\n\
         desktopwidth:i:1920\r\n\
         desktopheight:i:1080\r\n\
         session bpp:i:32\r\n\
         compression:i:1\r\n\
         audiomode:i:0\r\n\
         redirectclipboard:i:1\r\n\
         autoreconnection enabled:i:1\r\n\
         authentication level:i:2\r\n",
        host = host,
        port = cfg.rdp_port,
        user = username_hint,
    )
}
