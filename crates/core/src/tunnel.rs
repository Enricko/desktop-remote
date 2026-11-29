use crate::config::AppConfig;
use anyhow::{anyhow, bail, Context, Result};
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

    /// Jalankan tunnel sesuai konfigurasi (token manual atau hasil "Login dengan Cloudflare")
    pub async fn start_from_config(&self, cfg: &AppConfig) -> Result<TunnelStatus> {
        let origin = cfg.cloudflare_login.then(|| local_origin_url(&cfg.bind_addr));
        self.start_cloudflare(&cfg.cloudflare_token, origin.as_deref()).await
    }

    /// `origin`: alamat web lokal untuk tunnel yang dibuat lewat login (tunnel dari dashboard
    /// Cloudflare sudah menyimpan alamat ini sendiri, jadi cukup `None`).
    pub async fn start_cloudflare(&self, token: &str, origin: Option<&str>) -> Result<TunnelStatus> {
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
        cmd.args(["tunnel", "--no-autoupdate", "run", "--token", token]);
        if let Some(url) = origin {
            cmd.args(["--url", url]);
        }
        cmd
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

        #[cfg(target_os = "windows")]
        if let Some(h) = child.raw_handle() {
            tie_to_app_lifetime(h);
        }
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

// ───────────────────────── Login dengan Cloudflare ─────────────────────────

/// Alamat web lokal untuk cloudflared, dari `bind_addr` (misal "0.0.0.0:8787" -> "http://127.0.0.1:8787")
pub fn local_origin_url(bind_addr: &str) -> String {
    let port = bind_addr.rsplit(':').next().unwrap_or("8787");
    format!("http://127.0.0.1:{port}")
}

/// Nama tunnel yang aman dari nama perangkat, misal "PC Kantor" -> "desktop-remote-pc-kantor"
pub fn tunnel_name_for(device: &str) -> String {
    let mut slug = String::new();
    for c in device.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "desktop-remote".to_string()
    } else {
        format!("desktop-remote-{slug}")
    }
}

/// Validasi sederhana alamat seperti "pc.domainanda.com" (nama depan bebas)
pub fn normalize_hostname(input: &str) -> Result<String> {
    let h = input
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let ok = h.contains('.')
        && !h.starts_with('.')
        && !h.ends_with('.')
        && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if !ok {
        bail!("Alamat domain tidak valid. Contoh yang benar: pc.domainanda.com");
    }
    Ok(h)
}

/// Kabar proses "Login dengan Cloudflare"
pub enum LoginProgress {
    /// Menunggu pengguna login di browser (berisi link login)
    WaitingBrowser(String),
    Step(String),
}

/// File login Cloudflare (cert.pem) milik aplikasi
pub fn cloudflare_cert_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cloudflare").join("cert.pem")
}

/// Hapus login Cloudflare yang tersimpan (untuk ganti akun / domain lain)
pub fn forget_cloudflare_login(data_dir: &Path) {
    let _ = std::fs::remove_file(cloudflare_cert_path(data_dir));
}

fn cf_command(bin: &Path) -> std::process::Command {
    let mut c = std::process::Command::new(bin);
    c.stdin(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

fn run_cf(bin: &Path, args: &[&str]) -> Result<(bool, String, String)> {
    let out = cf_command(bin)
        .args(args)
        .output()
        .with_context(|| format!("gagal menjalankan cloudflared {}", args.join(" ")))?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    ))
}

/// Baris pesan cloudflared yang paling berguna untuk ditampilkan
fn cf_error(stdout: &str, stderr: &str) -> String {
    let all = format!("{stderr}\n{stdout}");
    all.lines()
        .rev()
        .find(|l| {
            let l = l.to_ascii_lowercase();
            l.contains("error") || l.contains("failed") || l.contains(" err ")
        })
        .or_else(|| all.lines().rev().find(|l| !l.trim().is_empty()))
        .unwrap_or("tidak ada keterangan")
        .trim()
        .to_string()
}

/// Pastikan sudah login Cloudflare (cert.pem). Membuka browser jika belum.
fn ensure_cert(bin: &Path, data_dir: &Path, progress: &dyn Fn(LoginProgress)) -> Result<PathBuf> {
    use std::io::{BufRead, BufReader, Read};
    let cert = cloudflare_cert_path(data_dir);
    if cert.exists() {
        return Ok(cert);
    }
    if let Some(dir) = cert.parent() {
        std::fs::create_dir_all(dir)?;
    }

    // cloudflared menyimpan hasil login di %USERPROFILE%\.cloudflared\cert.pem
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("folder pengguna tidak ditemukan"))?;
    let home_cert = home.join(".cloudflared").join("cert.pem");
    if home_cert.exists() {
        // Sudah pernah login cloudflared di PC ini -> pakai saja
        std::fs::copy(&home_cert, &cert)?;
        return Ok(cert);
    }

    progress(LoginProgress::Step("Membuka halaman login Cloudflare...".into()));
    let mut child = cf_command(bin)
        .args(["tunnel", "login"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("gagal menjalankan cloudflared login")?;
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::io::AsRawHandle;
        tie_to_app_lifetime(child.as_raw_handle());
    }

    // Baca output untuk mengambil link login (cloudflared juga membuka browser sendiri)
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let streams: Vec<Box<dyn Read + Send>> = [
        child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
        child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .collect();
    for stream in streams {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().map_while(|l| l.ok()) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
    let mut shown_url = false;
    let mut log = String::new();
    loop {
        while let Ok(line) = rx.try_recv() {
            if !shown_url {
                if let Some(i) = line.find("https://") {
                    let url = line[i..].split_whitespace().next().unwrap_or("").to_string();
                    if url.contains("cloudflare") {
                        shown_url = true;
                        progress(LoginProgress::WaitingBrowser(url));
                    }
                }
            }
            log.push_str(&line);
            log.push('\n');
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() || !home_cert.exists() {
                bail!("Login Cloudflare gagal atau dibatalkan. {}", cf_error(&log, ""));
            }
            break;
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            bail!("Waktu login Cloudflare habis (10 menit). Silakan coba lagi.");
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }

    // Pindahkan ke folder aplikasi agar folder pengguna tetap bersih
    std::fs::copy(&home_cert, &cert)?;
    let _ = std::fs::remove_file(&home_cert);
    Ok(cert)
}

/// Hasil "Login dengan Cloudflare"
pub struct LoginResult {
    pub token: String,
    /// Alamat yang dipakai (misal "remote.domainanda.com")
    pub hostname: String,
    /// Catatan untuk pengguna (misal alamat lama yang gagal dihapus otomatis)
    pub note: Option<String>,
}

/// Akses API Cloudflare dari file login (cert.pem berisi zoneID & apiToken milik akun pengguna)
struct CfApi {
    zone_id: String,
    token: String,
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

fn cf_api_from_cert(cert: &Path) -> Option<CfApi> {
    let pem = std::fs::read_to_string(cert).ok()?;
    let start = pem.find("-----BEGIN ARGO TUNNEL TOKEN-----")? + "-----BEGIN ARGO TUNNEL TOKEN-----".len();
    let end = start + pem[start..].find("-----END")?;
    let json: serde_json::Value = serde_json::from_slice(&b64_decode(&pem[start..end])?).ok()?;
    Some(CfApi {
        zone_id: json.get("zoneID")?.as_str()?.to_string(),
        token: json.get("apiToken")?.as_str()?.to_string(),
    })
}

/// Panggil API Cloudflare lewat curl bawaan Windows. Token dikirim lewat stdin (tidak terlihat
/// di daftar proses).
fn cf_api_call(api: &CfApi, method: &str, path: &str) -> Result<serde_json::Value> {
    use std::io::Write;
    let curl = std::env::var_os("SystemRoot")
        .map(|r| PathBuf::from(r).join("System32").join("curl.exe"))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("curl"));
    let url = format!("https://api.cloudflare.com/client/v4{path}");
    let mut child = cf_command(&curl)
        .args(["-s", "-S", "--max-time", "30", "-X", method, "--config", "-", &url])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("curl tidak ditemukan")?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(stdin, "header = \"Authorization: Bearer {}\"", api.token);
    }
    let out = child.wait_with_output()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| anyhow!("API Cloudflare tidak bisa dihubungi: {}", String::from_utf8_lossy(&out.stderr).trim()))?;
    if v.get("success").and_then(|s| s.as_bool()) != Some(true) {
        let msg = v
            .get("errors")
            .and_then(|e| e.as_array())
            .and_then(|e| e.first())
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("permintaan ditolak");
        bail!("API Cloudflare: {msg}");
    }
    Ok(v)
}

/// Nama domain yang dipilih saat login (misal "domainanda.com")
fn cf_zone_name(api: &CfApi) -> Option<String> {
    let v = cf_api_call(api, "GET", &format!("/zones/{}", api.zone_id)).ok()?;
    Some(v.get("result")?.get("name")?.as_str()?.to_ascii_lowercase())
}

/// Hapus alamat lain yang mengarah ke tunnel ini, supaya hanya 1 alamat yang aktif.
/// Hanya menyentuh record yang menunjuk ke tunnel milik PC ini.
fn cf_prune_other_routes(api: &CfApi, tunnel_id: &str, keep: &str) -> Result<Vec<String>> {
    let target = format!("{tunnel_id}.cfargotunnel.com");
    let v = cf_api_call(
        api,
        "GET",
        &format!("/zones/{}/dns_records?type=CNAME&content={target}&per_page=100", api.zone_id),
    )?;
    let mut removed = Vec::new();
    for rec in v.get("result").and_then(|r| r.as_array()).into_iter().flatten() {
        let name = rec.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let content = rec.get("content").and_then(|n| n.as_str()).unwrap_or("");
        let id = rec.get("id").and_then(|n| n.as_str()).unwrap_or("");
        if id.is_empty() || !content.eq_ignore_ascii_case(&target) || name.eq_ignore_ascii_case(keep) {
            continue;
        }
        cf_api_call(api, "DELETE", &format!("/zones/{}/dns_records/{id}", api.zone_id))?;
        removed.push(name.to_string());
    }
    Ok(removed)
}

/// ID tunnel: dari file kredensial, atau tanyakan ke cloudflared
fn cf_tunnel_id(bin: &Path, cert_s: &str, cred: &Path, tunnel_name: &str) -> Option<String> {
    if let Ok(s) = std::fs::read_to_string(cred) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            if let Some(id) = v.get("TunnelID").and_then(|i| i.as_str()) {
                return Some(id.to_string());
            }
        }
    }
    let (ok, out, _) = run_cf(bin, &["tunnel", "--origincert", cert_s, "list", "-o", "json", "-n", tunnel_name]).ok()?;
    if !ok {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&out).ok()?;
    v.as_array()?.first()?.get("id")?.as_str().map(str::to_string)
}

/// Tentukan alamat akhir. Kosong / domain utama -> "remote.<domain>" (default).
fn resolve_hostname(input: &str, zone: Option<&str>) -> Result<String> {
    let input = input.trim();
    let Some(zone) = zone else {
        if input.is_empty() {
            bail!("Isi kolom Alamat domain, misalnya remote.domainanda.com");
        }
        let h = normalize_hostname(input)?;
        // Tanpa info domain: anggap 2 bagian (domainanda.com) sebagai domain utama
        return Ok(if h.split('.').count() == 2 { format!("remote.{h}") } else { h });
    };
    if input.is_empty() {
        return Ok(format!("remote.{zone}"));
    }
    let h = normalize_hostname(input)?;
    if h == zone {
        return Ok(format!("remote.{zone}"));
    }
    if !h.ends_with(&format!(".{zone}")) {
        bail!(
            "Alamat {h} bukan bagian dari domain {zone} (domain yang dipilih saat login Cloudflare).\n\n\
             Gunakan alamat yang berakhiran .{zone}, misalnya remote.{zone}."
        );
    }
    Ok(h)
}

/// "Login dengan Cloudflare": login di browser -> buat tunnel -> pasang alamat -> hapus alamat lama
/// -> ambil token. Blocking — panggil dari thread terpisah.
/// `hostname` boleh kosong: otomatis memakai "remote.<domain yang dipilih saat login>".
pub fn login_and_create_tunnel(
    data_dir: &Path,
    hostname: &str,
    tunnel_name: &str,
    progress: &dyn Fn(LoginProgress),
) -> Result<LoginResult> {
    if !hostname.trim().is_empty() {
        normalize_hostname(hostname)?;
    }
    let bin = TunnelManager::resolve_cloudflared_bin(data_dir)?;
    let cert = ensure_cert(&bin, data_dir, progress)?;
    let cert_s = cert.to_string_lossy().to_string();
    let cred = data_dir.join("cloudflare").join(format!("{tunnel_name}.json"));
    let cred_s = cred.to_string_lossy().to_string();

    let api = cf_api_from_cert(&cert);
    let zone = api.as_ref().and_then(cf_zone_name);
    let hostname = resolve_hostname(hostname, zone.as_deref())?;

    progress(LoginProgress::Step(format!("Membuat tunnel \"{tunnel_name}\"...")));
    let (ok, out, err) = run_cf(
        &bin,
        &["tunnel", "--origincert", &cert_s, "create", "--credentials-file", &cred_s, tunnel_name],
    )?;
    if !ok && !format!("{out}{err}").to_ascii_lowercase().contains("already exist") {
        bail!("Gagal membuat tunnel: {}", cf_error(&out, &err));
    }

    progress(LoginProgress::Step(format!("Memasang alamat {hostname}...")));
    let (ok, out, err) = run_cf(
        &bin,
        // Tanpa --overwrite-dns: alamat yang sudah dipakai (misal website) tidak akan pernah ditimpa
        &["tunnel", "--origincert", &cert_s, "route", "dns", tunnel_name, &hostname],
    )?;
    if !ok {
        let detail = cf_error(&out, &err);
        if detail.to_ascii_lowercase().contains("already exist") {
            bail!(
                "Alamat {hostname} sudah dipakai untuk hal lain di Cloudflare (misalnya website), jadi tidak ditimpa.\n\n\
                 Ganti nama depannya (bebas), lalu coba lagi."
            );
        }
        bail!(
            "Gagal memasang alamat {hostname}: {detail}\n\nPastikan alamat memakai domain yang Anda pilih saat login Cloudflare."
        );
    }

    // Hanya 1 alamat aktif: hapus alamat lama yang masih mengarah ke tunnel ini
    progress(LoginProgress::Step("Merapikan alamat lama...".into()));
    let note = match (&api, cf_tunnel_id(&bin, &cert_s, &cred, tunnel_name)) {
        (Some(api), Some(tid)) => match cf_prune_other_routes(api, &tid, &hostname) {
            Ok(removed) if removed.is_empty() => None,
            Ok(removed) => Some(format!("Alamat lama dihapus: {}", removed.join(", "))),
            Err(e) => Some(format!(
                "Alamat lama tidak bisa dihapus otomatis ({e}). Jika masih ada, hapus manual di \
                 dash.cloudflare.com → domain Anda → DNS."
            )),
        },
        _ => None,
    };

    progress(LoginProgress::Step("Mengambil token tunnel...".into()));
    let (ok, out, err) = run_cf(&bin, &["tunnel", "--origincert", &cert_s, "token", tunnel_name])?;
    let token = out
        .lines()
        .map(str::trim)
        .filter(|l| l.len() > 40 && !l.contains(' '))
        .last()
        .unwrap_or("");
    if !ok || token.is_empty() {
        bail!("Gagal mengambil token tunnel: {}", cf_error(&out, &err));
    }
    Ok(LoginResult { token: token.to_string(), hostname, note })
}

/// Windows: ikat proses anak ke umur aplikasi, supaya ikut berhenti jika aplikasi ditutup paksa
/// (tanpa ini cloudflared lama bisa tertinggal berjalan sendiri).
#[cfg(target_os = "windows")]
pub fn tie_to_app_lifetime(process: *mut std::ffi::c_void) {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    static JOB: OnceLock<isize> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const std::ffi::c_void,
            std::mem::size_of_val(&info) as u32,
        );
        job as isize
    });
    if job != 0 && !process.is_null() {
        unsafe {
            AssignProcessToJobObject(job as _, process as _);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_helpers() {
        assert_eq!(tunnel_name_for("PC Kantor #2"), "desktop-remote-pc-kantor-2");
        assert_eq!(tunnel_name_for("  "), "desktop-remote");
        assert_eq!(normalize_hostname(" https://Remote.Example.com/ ").unwrap(), "remote.example.com");
        assert!(normalize_hostname("bukan domain").is_err());
        assert!(normalize_hostname("example").is_err());
        assert_eq!(local_origin_url("0.0.0.0:8787"), "http://127.0.0.1:8787");
    }

    #[test]
    fn default_hostname_is_remote() {
        let z = Some("example.co.id");
        assert_eq!(resolve_hostname("", z).unwrap(), "remote.example.co.id");
        assert_eq!(resolve_hostname("example.co.id", z).unwrap(), "remote.example.co.id");
        assert_eq!(resolve_hostname("pc.example.co.id", z).unwrap(), "pc.example.co.id");
        assert!(resolve_hostname("pc.lain.com", z).is_err());
        assert_eq!(resolve_hostname("example.com", None).unwrap(), "remote.example.com");
        assert!(resolve_hostname("", None).is_err());
    }

    #[test]
    fn base64_token() {
        assert_eq!(b64_decode("eyJhIjoxfQ==").unwrap(), br#"{"a":1}"#);
    }
}
