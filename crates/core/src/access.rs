//! Hak akses pengguna & jejak input remote.
//!
//! Peran (kolom `users.role`):
//! - `admin`  : kontrol penuh + kelola pengaturan & pengguna di Dashboard Web
//! - `user`   : kontrol penuh (mouse & keyboard)
//! - `viewer` : hanya melihat layar (input mouse/keyboard ditolak server)
//!
//! Aplikasi PC memakai `recent_remote_actor` untuk menolak perubahan di tab Pengguna jika
//! klik/ketikan itu datang dari remote oleh pengguna non-admin.

use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const ROLE_ADMIN: &str = "admin";
pub const ROLE_USER: &str = "user";
pub const ROLE_VIEWER: &str = "viewer";

/// Normalisasi teks peran (nilai tak dikenal → `user`)
pub fn normalize_role(role: &str) -> &'static str {
    match role.trim() {
        ROLE_ADMIN => ROLE_ADMIN,
        ROLE_VIEWER => ROLE_VIEWER,
        _ => ROLE_USER,
    }
}

/// Boleh menggerakkan mouse & mengetik dari jauh
pub fn can_control(role: &str) -> bool {
    role != ROLE_VIEWER
}

/// Nama peran untuk ditampilkan
pub fn role_label(role: &str) -> &'static str {
    match role {
        ROLE_ADMIN => "Admin",
        ROLE_VIEWER => "Hanya lihat",
        _ => "Kontrol penuh",
    }
}

struct LastInput {
    at: Instant,
    username: String,
    role: String,
}

static LAST_REMOTE_INPUT: Mutex<Option<LastInput>> = Mutex::new(None);

/// Dicatat setiap kali input dari browser disuntikkan ke PC
pub fn note_remote_input(username: &str, role: &str) {
    if let Ok(mut g) = LAST_REMOTE_INPUT.lock() {
        match g.as_mut() {
            Some(l) if l.username == username => l.at = Instant::now(),
            _ => {
                *g = Some(LastInput { at: Instant::now(), username: username.to_string(), role: role.to_string() })
            }
        }
    }
}

/// Pengguna (username, role) yang mengirim input remote dalam `within` terakhir
pub fn recent_remote_actor(within: Duration) -> Option<(String, String)> {
    let g = LAST_REMOTE_INPUT.lock().ok()?;
    let l = g.as_ref()?;
    (l.at.elapsed() <= within).then(|| (l.username.clone(), l.role.clone()))
}

/// Pengguna remote yang baru saja (≤ 60 detik) mengirim input, siapa pun perannya
pub fn active_remote_actor() -> Option<String> {
    recent_remote_actor(Duration::from_secs(60)).map(|(name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles() {
        assert_eq!(normalize_role("viewer"), "viewer");
        assert_eq!(normalize_role("hacker"), "user");
        assert!(can_control("user") && can_control("admin") && !can_control("viewer"));
        note_remote_input("budi", "user");
        assert_eq!(active_remote_actor().as_deref(), Some("budi"));
        note_remote_input("admin", "admin");
        assert_eq!(active_remote_actor().as_deref(), Some("admin"));
    }
}
