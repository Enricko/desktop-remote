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
            netsh advfirewall firewall delete rule name="Desktop Remote Web" 2>$null;
            netsh advfirewall firewall add rule name="Desktop Remote Web" dir=in action=allow protocol=TCP localport=8787;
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
                "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'DesktopRemote' -Value '\"{exe_str}\"'"
            )
        } else {
            "Remove-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'DesktopRemote' -ErrorAction SilentlyContinue".to_string()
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

// ───────────────────────── Hak Administrator & desktop aman ─────────────────────────

#[cfg(target_os = "windows")]
mod elevation {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    };

    /// None = token tidak bisa dibaca (biasanya karena prosesnya berjalan sebagai Administrator)
    unsafe fn token_elevated(process: HANDLE) -> Option<bool> {
        unsafe { token_elevated_inner(process) }
    }


    unsafe fn token_elevated_inner(process: HANDLE) -> Option<bool> {
        unsafe {
        let mut tok: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut tok) == 0 {
            return None;
        }
        let mut el = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            tok,
            TokenElevation,
            &mut el as *mut _ as *mut c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(tok);
        (ok != 0).then_some(el.TokenIsElevated != 0)
        }
    }

    pub fn is_elevated() -> bool {
        unsafe { token_elevated(GetCurrentProcess()).unwrap_or(false) }
    }

    /// Judul jendela paling depan jika jendela itu milik program Administrator
    pub fn foreground_admin_window() -> Option<String> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == std::process::id() {
                return None;
            }
            let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if proc.is_null() {
                return None;
            }
            let elevated = token_elevated(proc).unwrap_or(true);
            CloseHandle(proc);
            if !elevated {
                return None;
            }
            let len = GetWindowTextLengthW(hwnd).max(0) as usize;
            let mut buf = vec![0u16; len + 1];
            let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
            Some(String::from_utf16_lossy(&buf[..n]))
        }
    }

    /// true saat Windows menampilkan "desktop aman": konfirmasi UAC atau layar kunci
    pub fn secure_desktop_active() -> bool {
        unsafe {
            let desk = OpenInputDesktop(0, 0, 0x0001 /* DESKTOP_READOBJECTS */);
            if desk.is_null() {
                // Aplikasi biasa tidak boleh membuka desktop Winlogon
                return true;
            }
            let mut buf = [0u16; 64];
            let mut need = 0u32;
            let ok = GetUserObjectInformationW(
                desk,
                UOI_NAME,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * 2) as u32,
                &mut need,
            );
            CloseDesktop(desk);
            if ok == 0 {
                return false;
            }
            let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
            !String::from_utf16_lossy(&buf[..end]).eq_ignore_ascii_case("Default")
        }
    }
}

/// Aplikasi berjalan dengan hak Administrator
pub fn is_elevated() -> bool {
    #[cfg(target_os = "windows")]
    {
        elevation::is_elevated()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Judul jendela Administrator yang sedang di depan (hanya jika aplikasi ini TIDAK berjalan
/// sebagai Administrator — Windows memblokir mouse/keyboard kiriman ke jendela itu)
pub fn blocked_admin_window() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        if elevation::is_elevated() {
            return None;
        }
        elevation::foreground_admin_window()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Konfirmasi UAC / layar kunci sedang tampil (tidak bisa dilihat & dikontrol dari jauh)
pub fn secure_desktop_active() -> bool {
    #[cfg(target_os = "windows")]
    {
        elevation::secure_desktop_active()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Jalan otomatis saat login dengan hak Administrator lewat Task Scheduler
/// (tanpa konfirmasi UAC setiap kali Windows menyala). Butuh aplikasi berjalan sebagai Administrator.
pub fn apply_admin_autostart(enable: bool) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let exe = std::env::current_exe()?;
        let mut cmd = std::process::Command::new("schtasks");
        cmd.creation_flags(CREATE_NO_WINDOW);
        if enable {
            cmd.args(["/Create", "/F", "/TN", "DesktopRemote", "/SC", "ONLOGON", "/RL", "HIGHEST", "/TR"])
                .arg(format!("\"{}\"", exe.display()));
        } else {
            cmd.args(["/Delete", "/F", "/TN", "DesktopRemote"]);
        }
        let out = cmd.output()?;
        if enable && !out.status.success() {
            anyhow::bail!("Gagal membuat jadwal startup: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = enable;
        Ok(())
    }
}

// ───────────────────────── UAC: selalu izinkan Administrator ─────────────────────────

const UAC_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";

/// Nilai ConsentPromptBehaviorAdmin saat ini (0 = langsung izinkan tanpa bertanya, 5 = bawaan Windows)
pub fn uac_consent_value() -> Option<u32> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("reg")
            .creation_flags(0x0800_0000)
            .args(["query", UAC_KEY, "/v", "ConsentPromptBehaviorAdmin"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let hex = text.split_whitespace().find_map(|w| w.strip_prefix("0x"))?;
        u32::from_str_radix(hex, 16).ok()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// true jika konfirmasi UAC untuk Administrator dilewati otomatis
pub fn uac_auto_approve() -> bool {
    uac_consent_value() == Some(0)
}

/// Ubah ConsentPromptBehaviorAdmin. Jika aplikasi belum Administrator, Windows meminta konfirmasi UAC sekali.
pub fn set_uac_consent(value: u32) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let reg_args = format!(
            "add \"{UAC_KEY}\" /v ConsentPromptBehaviorAdmin /t REG_DWORD /d {value} /f"
        );
        if is_elevated() {
            std::process::Command::new("reg")
                .creation_flags(CREATE_NO_WINDOW)
                .raw_arg(&reg_args)
                .output()?;
        } else {
            let ps = format!(
                "Start-Process reg.exe -Verb RunAs -WindowStyle Hidden -Wait -ArgumentList '{}'",
                reg_args.replace('\'', "''")
            );
            std::process::Command::new("powershell")
                .creation_flags(CREATE_NO_WINDOW)
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
                .output()?;
        }
        if uac_consent_value() != Some(value) {
            anyhow::bail!("Setelan UAC tidak berubah (konfirmasi Administrator dibatalkan atau akun ini bukan Administrator).");
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = value;
        Ok(())
    }
}
