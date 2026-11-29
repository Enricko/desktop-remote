//! Pemeriksa & pemasang update otomatis dari GitHub Releases.
//! Memakai WinHTTP bawaan Windows (tanpa library TLS tambahan / tanpa .dll ekstra).

use anyhow::{anyhow, bail, Context, Result};
use std::path::PathBuf;
use std::ptr::{null, null_mut};

/// Repository GitHub sumber rilis
pub const GITHUB_REPO: &str = "Enricko/desktop-remote";
/// Versi aplikasi yang sedang berjalan (dari Cargo.toml workspace)
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const USER_AGENT: &str = "DesktopRemote-Updater";

/// Catatan perubahan semua versi, ditanam ke dalam .exe
const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

/// Daftar perubahan (bahasa Indonesia) untuk `version` dari CHANGELOG.md
pub fn release_notes(version: &str) -> Option<Vec<String>> {
    release_notes_from(CHANGELOG, version)
}

fn release_notes_from(changelog: &str, version: &str) -> Option<Vec<String>> {
    let header = format!("## v{}", version.trim_start_matches(['v', 'V']));
    let mut lines = changelog.lines().skip_while(|l| l.trim() != header).skip(1);
    let mut items = Vec::new();
    let mut lang: Option<String> = None;
    for l in lines.by_ref() {
        let t = l.trim();
        if t.starts_with("## ") {
            break;
        }
        if let Some(h) = t.strip_prefix("### ") {
            lang = Some(h.trim().to_ascii_lowercase());
            continue;
        }
        let wanted = lang.as_deref().is_none_or(|h| h.starts_with("indonesia"));
        if let (true, Some(item)) = (wanted, t.strip_prefix("- ")) {
            items.push(item.trim().to_string());
        }
    }
    (!items.is_empty()).then_some(items)
}

/// Halaman rilis GitHub untuk versi tertentu
pub fn release_page(version: &str) -> String {
    format!("https://github.com/{GITHUB_REPO}/releases/tag/v{}", version.trim_start_matches(['v', 'V']))
}

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    /// Versi terbaru tanpa awalan "v", misal "0.3.0"
    pub version: String,
    /// Halaman rilis di GitHub (untuk unduh manual)
    pub page_url: String,
    /// URL file .exe di rilis (jika ada)
    pub asset_url: Option<String>,
}

/// Ubah "v1.2.3" / "1.2.3-beta" menjadi (1, 2, 3)
fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let core = v.split(['-', '+', ' ']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>());
    let major = parts.next()?.ok()?;
    let minor = parts.next().unwrap_or(Ok(0)).ok()?;
    let patch = parts.next().unwrap_or(Ok(0)).ok()?;
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Cek rilis terbaru di GitHub. `Ok(Some(..))` jika ada versi yang lebih baru.
pub fn check_latest() -> Result<Option<UpdateInfo>> {
    check_latest_against(CURRENT_VERSION)
}

fn check_latest_against(current: &str) -> Result<Option<UpdateInfo>> {
    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let body = http_get(&url, "Accept: application/vnd.github+json", |_, _| {})?;
    let json: serde_json::Value =
        serde_json::from_slice(&body).context("respons GitHub tidak valid")?;

    let tag = json["tag_name"]
        .as_str()
        .ok_or_else(|| anyhow!("rilis GitHub tidak punya tag versi"))?;
    if !is_newer(tag, current) {
        return Ok(None);
    }

    let page_url = json["html_url"]
        .as_str()
        .unwrap_or("https://github.com")
        .to_string();

    // Pilih file .exe: utamakan DesktopRemote.exe, selain itu .exe pertama
    let assets = json["assets"].as_array().cloned().unwrap_or_default();
    let exe_assets: Vec<&serde_json::Value> = assets
        .iter()
        .filter(|a| {
            a["name"]
                .as_str()
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".exe"))
        })
        .collect();
    let asset_url = exe_assets
        .iter()
        .find(|a| a["name"].as_str() == Some("DesktopRemote.exe"))
        .or_else(|| exe_assets.first())
        .and_then(|a| a["browser_download_url"].as_str())
        .map(str::to_string);

    Ok(Some(UpdateInfo {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        page_url,
        asset_url,
    }))
}

fn old_exe_path(exe: &std::path::Path) -> PathBuf {
    exe.with_extension("exe.old")
}

/// Unduh versi baru lalu tukar file .exe yang sedang berjalan.
/// Windows mengizinkan file .exe yang sedang berjalan di-rename, jadi:
/// app.exe -> app.exe.old, app.exe.new -> app.exe. Setelah itu tinggal restart.
pub fn download_and_install(info: &UpdateInfo, progress: impl FnMut(u64, Option<u64>)) -> Result<()> {
    let url = info
        .asset_url
        .as_deref()
        .ok_or_else(|| anyhow!("Rilis ini tidak menyertakan file .exe"))?;
    let exe = std::env::current_exe().context("lokasi aplikasi tidak diketahui")?;

    let data = http_get(url, "Accept: application/octet-stream", progress)?;
    if data.len() < 1_000_000 || !data.starts_with(b"MZ") {
        bail!("File yang diunduh bukan aplikasi Windows yang valid");
    }

    let new_path = exe.with_extension("exe.new");
    let old_path = old_exe_path(&exe);
    std::fs::write(&new_path, &data).with_context(|| {
        format!(
            "Tidak bisa menulis ke folder {} (coba jalankan sebagai Administrator)",
            exe.parent().map(|p| p.display().to_string()).unwrap_or_default()
        )
    })?;

    let _ = std::fs::remove_file(&old_path);
    if let Err(e) = std::fs::rename(&exe, &old_path) {
        let _ = std::fs::remove_file(&new_path);
        return Err(anyhow!("Gagal menyiapkan update: {e}"));
    }
    if let Err(e) = std::fs::rename(&new_path, &exe) {
        // Kembalikan seperti semula
        let _ = std::fs::rename(&old_path, &exe);
        let _ = std::fs::remove_file(&new_path);
        return Err(anyhow!("Gagal memasang update: {e}"));
    }
    Ok(())
}

/// Hapus file .exe.old sisa update sebelumnya (dicoba beberapa kali sampai proses lama selesai)
pub fn cleanup_old_exe() {
    std::thread::spawn(|| {
        let Ok(exe) = std::env::current_exe() else { return };
        let old = old_exe_path(&exe);
        for _ in 0..30 {
            if !old.exists() || std::fs::remove_file(&old).is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}

// ───────────────────────── HTTP GET via WinHTTP ─────────────────────────

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Networking::WinHttp::WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// GET sebuah URL https (redirect diikuti otomatis). `progress(diterima, total)`.
pub fn http_get(url: &str, extra_header: &str, mut progress: impl FnMut(u64, Option<u64>)) -> Result<Vec<u8>> {
    use windows_sys::Win32::Networking::WinHttp::*;

    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| anyhow!("hanya URL https yang didukung"))?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };

    unsafe {
        let ua = wide(USER_AGENT);
        let mut session = Handle(WinHttpOpen(ua.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0));
        if session.0.is_null() {
            // Windows lama tidak mendukung AUTOMATIC_PROXY
            session = Handle(WinHttpOpen(ua.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, null(), null(), 0));
        }
        if session.0.is_null() {
            bail!("WinHTTP tidak tersedia");
        }
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);

        let host_w = wide(host);
        let conn = Handle(WinHttpConnect(session.0, host_w.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0));
        if conn.0.is_null() {
            bail!("Tidak bisa terhubung ke {host}");
        }

        let verb = wide("GET");
        let path_w = wide(path);
        let req = Handle(WinHttpOpenRequest(
            conn.0,
            verb.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            bail!("Gagal membuat permintaan HTTP");
        }

        let headers = wide(extra_header);
        if WinHttpSendRequest(req.0, headers.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(req.0, null_mut()) == 0
        {
            bail!("Tidak ada koneksi internet atau GitHub tidak bisa dihubungi");
        }

        let mut status: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut _,
            &mut size,
            null_mut(),
        );
        if status == 404 {
            bail!("Belum ada rilis di GitHub");
        }
        if status != 200 {
            bail!("GitHub membalas dengan status HTTP {status}");
        }

        let mut total: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let total = if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut total as *mut u32 as *mut _,
            &mut size,
            null_mut(),
        ) != 0
        {
            Some(total as u64)
        } else {
            None
        };

        let mut out: Vec<u8> = Vec::with_capacity(total.unwrap_or(64 * 1024) as usize);
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read: u32 = 0;
            if WinHttpReadData(req.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut read) == 0 {
                bail!("Unduhan terputus");
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
            progress(out.len() as u64, total);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v0.3.0", "0.2.0"));
        assert!(is_newer("v1.0", "0.9.9"));
        assert!(is_newer("0.2.1", "0.2.0"));
        assert!(!is_newer("v0.2.0", "0.2.0"));
        assert!(!is_newer("v0.1.9", "0.2.0"));
        assert!(!is_newer("latest", "0.2.0"));
    }

    #[test]
    fn reads_release_notes() {
        let log = "# Changelog

## v1.1.0

### Indonesia
- Fitur A
- Fitur B

### English
- Feature A

## v1.0.0
- Lama
";
        assert_eq!(release_notes_from(log, "1.1.0").unwrap(), vec!["Fitur A", "Fitur B"]);
        assert_eq!(release_notes_from(log, "v1.0.0").unwrap(), vec!["Lama"]);
        assert!(release_notes_from(log, "2.0.0").is_none());
        // Changelog asli wajib punya catatan untuk versi yang sedang dibuild
        assert!(release_notes(CURRENT_VERSION).is_some(), "CHANGELOG.md belum punya bagian v{CURRENT_VERSION}");
    }

    /// Butuh internet: `cargo test -p desktop-remote -- --ignored`
    #[test]
    #[ignore]
    fn github_release_check_and_download() {
        assert!(check_latest_against("999.0.0").unwrap().is_none());
        let info = check_latest_against("0.0.1").unwrap().expect("harus ada rilis lebih baru");
        println!("latest = {} / {:?}", info.version, info.asset_url);
        let url = info.asset_url.expect("rilis harus punya .exe");
        let mut last = 0;
        let data = http_get(&url, "Accept: application/octet-stream", |got, total| {
            last = got;
            assert!(total.is_none_or(|t| got <= t));
        })
        .unwrap();
        println!("downloaded {} bytes", data.len());
        assert_eq!(last as usize, data.len());
        assert!(data.starts_with(b"MZ") && data.len() > 1_000_000);
    }
}
