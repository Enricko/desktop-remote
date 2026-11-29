use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, TcpStream};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostDiagnostics {
    pub os_name: String,
    pub is_windows: bool,
    pub simulation_mode: bool,
    pub rdp_port_open: bool,
    pub cloudflared_available: bool,
    pub local_ip: String,
    pub lan_ips: Vec<String>,
    pub tailscale_ip: Option<String>,
    pub notes: Vec<String>,
}

pub fn check_rdp_port(port: u16) -> bool {
    let addr = format!("127.0.0.1:{port}");
    addr.parse()
        .ok()
        .and_then(|sa| TcpStream::connect_timeout(&sa, Duration::from_millis(250)).ok())
        .is_some()
}

pub fn is_cloudflared_installed() -> bool {
    if cfg!(target_os = "windows") {
        return true;
    }
    std::process::Command::new("cloudflared")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Cek apakah IPv4 termasuk rentang CGNAT Tailscale (100.64.0.0/10)
pub fn is_tailscale_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

/// Cek apakah IPv4 termasuk jaringan lokal/private RFC1918 (10/8, 172.16/12, 192.168/16)
pub fn is_private_lan_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
}

pub fn detect_local_ip() -> String {
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("1.1.1.1:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                return addr.ip().to_string();
            }
        }
    }
    "127.0.0.1".to_string()
}

fn extract_ipv4s_from_text(text: &str) -> Vec<Ipv4Addr> {
    let mut found = Vec::new();
    for token in text.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        if token.matches('.').count() == 3 {
            if let Ok(ip) = token.parse::<Ipv4Addr>() {
                if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() && !found.contains(&ip) {
                    found.push(ip);
                }
            }
        }
    }
    found
}

/// Mendeteksi seluruh IP LAN (jaringan sama) dan IP Tailscale yang aktif di perangkat ini
pub fn detect_network_addresses() -> (Vec<String>, Option<String>) {
    let mut all_ips: Vec<Ipv4Addr> = Vec::new();
    let mut ts_ip: Option<Ipv4Addr> = None;

    if let Ok(primary) = detect_local_ip().parse::<Ipv4Addr>() {
        if !primary.is_loopback() {
            all_ips.push(primary);
        }
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        // 1. Cek langsung lewat CLI `tailscale ip -4` jika terpasang
        if let Ok(out) = std::process::Command::new("tailscale")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["ip", "-4"])
            .output()
        {
            if out.status.success() {
                let txt = String::from_utf8_lossy(&out.stdout);
                for ip in extract_ipv4s_from_text(&txt) {
                    if is_tailscale_ipv4(ip) {
                        ts_ip = Some(ip);
                        break;
                    }
                }
            }
        }

        // 2. Baca seluruh IPv4 dari `ipconfig`
        if let Ok(out) = std::process::Command::new("ipconfig")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let txt = String::from_utf8_lossy(&out.stdout);
            for line in txt.lines() {
                if line.contains("IPv4") || line.contains("IP Address") {
                    for ip in extract_ipv4s_from_text(line) {
                        if !all_ips.contains(&ip) {
                            all_ips.push(ip);
                        }
                    }
                }
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(out) = std::process::Command::new("tailscale")
            .args(["ip", "-4"])
            .output()
        {
            if out.status.success() {
                let txt = String::from_utf8_lossy(&out.stdout);
                for ip in extract_ipv4s_from_text(&txt) {
                    if is_tailscale_ipv4(ip) {
                        ts_ip = Some(ip);
                        break;
                    }
                }
            }
        }
        if let Ok(out) = std::process::Command::new("hostname").arg("-I").output() {
            let txt = String::from_utf8_lossy(&out.stdout);
            for ip in extract_ipv4s_from_text(&txt) {
                if !all_ips.contains(&ip) {
                    all_ips.push(ip);
                }
            }
        }
    }

    let mut lan_ips = Vec::new();
    for ip in all_ips {
        if is_tailscale_ipv4(ip) {
            if ts_ip.is_none() {
                ts_ip = Some(ip);
            }
        } else if is_private_lan_ipv4(ip) {
            lan_ips.push(ip.to_string());
        }
    }

    if lan_ips.is_empty() {
        let fallback = detect_local_ip();
        if fallback != "127.0.0.1" {
            lan_ips.push(fallback);
        }
    }

    (lan_ips, ts_ip.map(|ip| ip.to_string()))
}

pub fn collect_diagnostics(rdp_port: u16) -> HostDiagnostics {
    let is_windows = cfg!(target_os = "windows");
    let rdp_open = check_rdp_port(rdp_port);
    let cf_ok = is_cloudflared_installed();
    let (lan_ips, tailscale_ip) = detect_network_addresses();
    let local_ip = lan_ips
        .first()
        .cloned()
        .unwrap_or_else(detect_local_ip);

    let mut notes = Vec::new();
    if is_windows {
        if !rdp_open {
            notes.push("Port RDP 3389 belum aktif. Klik 'Aktifkan Windows RDP' (Run as Administrator).".into());
        } else {
            notes.push("Windows RDP aktif dan siap menerima koneksi.".into());
        }
        if let Some(ref ts) = tailscale_ip {
            notes.push(format!("Tailscale VPN terdeteksi aktif pada IP {ts}."));
        } else {
            notes.push("Tailscale belum terdeteksi (install & login Tailscale untuk akses IP private dari luar jaringan).".into());
        }
        notes.push("Cloudflare Tunnel (cloudflared) tertanam otomatis di dalam aplikasi ini.".into());
    } else {
        notes.push("Berjalan dalam Mode Simulasi Linux.".into());
    }

    HostDiagnostics {
        os_name: std::env::consts::OS.to_string(),
        is_windows,
        simulation_mode: !is_windows,
        rdp_port_open: rdp_open,
        cloudflared_available: cf_ok,
        local_ip,
        lan_ips,
        tailscale_ip,
        notes,
    }
}

/// Mengaktifkan Windows RDP & aturan Firewall (hanya dijalankan di Windows dengan hak Admin)
pub fn enable_windows_rdp() -> Result<String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = r#"
            Set-ItemProperty -Path 'HKLM:\System\CurrentControlSet\Control\Terminal Server' -name 'fDenyTSConnections' -Value 0;
            Enable-NetFirewallRule -DisplayGroup 'Remote Desktop' -ErrorAction SilentlyContinue;
            netsh advfirewall firewall set rule group="remote desktop" new enable=Yes;
            netsh advfirewall firewall delete rule name="Lufria Remote Host Web" 2>$null;
            netsh advfirewall firewall add rule name="Lufria Remote Host Web" dir=in action=allow protocol=TCP localport=8787;
            Start-Service TermService -ErrorAction SilentlyContinue;
        "#;
        let out = std::process::Command::new("powershell")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
            .output()?;
        if out.status.success() {
            Ok("Windows RDP (3389) & Firewall Web Remote (8787) berhasil diaktifkan.".to_string())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            anyhow::bail!("Gagal mengaktifkan RDP (klik kanan aplikasi -> Run as Administrator): {err}")
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok("[Simulasi Linux] Perintah aktifkan Windows RDP dicatat.".to_string())
    }
}

/// Menjaga agar laptop Windows tidak masuk mode Sleep saat remote host aktif
pub fn apply_prevent_sleep(enable: bool) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Power::{
            SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
        };
        unsafe {
            if enable {
                SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
            } else {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = enable;
    }
    Ok(())
}

/// Mengatur autostart Windows (Registry HKCU\Software\Microsoft\Windows\CurrentVersion\Run)
pub fn apply_windows_autostart(enable: bool) -> Result<String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let exe = std::env::current_exe()?;
        let exe_str = exe.to_string_lossy();
        let script = if enable {
            format!(
                "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'LufriaDesktopRemote' -Value '\"{exe_str}\"'"
            )
        } else {
            "Remove-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'LufriaDesktopRemote' -ErrorAction SilentlyContinue".to_string()
        };
        let out = std::process::Command::new("powershell")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
            .output()?;
        if out.status.success() {
            Ok(if enable {
                "Autostart Windows diaktifkan.".into()
            } else {
                "Autostart Windows dinonaktifkan.".into()
            })
        } else {
            anyhow::bail!(
                "Gagal mengatur Autostart: {}",
                String::from_utf8_lossy(&out.stderr)
            )
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(if enable {
            "[Simulasi Linux] Autostart ditandai aktif.".into()
        } else {
            "[Simulasi Linux] Autostart ditandai nonaktif.".into()
        })
    }
}
