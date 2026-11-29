use anyhow::{anyhow, Context, Result};
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserRecord {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub role: String, // "admin" | "user"
    pub enabled: bool,
    pub created_at: String,
    pub last_login_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub token: String,
    pub user_id: i64,
    pub username: String,
    pub role: String,
    pub ip_address: String,
    pub user_agent: String,
    pub created_at: String,
    pub last_seen_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLogRecord {
    pub id: i64,
    pub username: String,
    pub action: String,
    pub ip_address: String,
    pub detail: String,
    pub created_at: String,
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let db_path = data_dir.join("desktop_remote.db");
        let conn = Connection::open(db_path).context("gagal membuka SQLite database")?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        db.ensure_default_admin()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS users (
                id            INTEGER PRIMARY KEY AUTOINCREMENT,
                username      TEXT NOT NULL UNIQUE,
                display_name  TEXT NOT NULL,
                password_hash TEXT NOT NULL,
                role          TEXT NOT NULL DEFAULT 'user',
                enabled       INTEGER NOT NULL DEFAULT 1,
                created_at    TEXT NOT NULL,
                last_login_at TEXT
            );

            CREATE TABLE IF NOT EXISTS sessions (
                token        TEXT PRIMARY KEY,
                user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                ip_address   TEXT NOT NULL,
                user_agent   TEXT NOT NULL,
                created_at   TEXT NOT NULL,
                last_seen_at TEXT NOT NULL,
                expires_at   TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS audit_logs (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                username   TEXT NOT NULL,
                action     TEXT NOT NULL,
                ip_address TEXT NOT NULL,
                detail     TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            ",
        )?;
        Ok(())
    }

    fn ensure_default_admin(&self) -> Result<()> {
        let count: i64 = {
            let conn = self.conn.lock().unwrap();
            conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?
        };
        if count == 0 {
            self.create_user("admin", "Administrator", "admin123", "admin")?;
            self.add_audit(
                "system",
                "init_default_admin",
                "127.0.0.1",
                "Akun admin awal dibuat (segera ganti password di Dashboard)",
            )?;
        }
        Ok(())
    }

    fn hash_password(password: &str) -> Result<String> {
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map_err(|e| anyhow!("gagal hash password: {e}"))?
            .to_string();
        Ok(hash)
    }

    fn verify_password(password: &str, hash: &str) -> bool {
        let Ok(parsed) = PasswordHash::new(hash) else {
            return false;
        };
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    }

    pub fn create_user(
        &self,
        username: &str,
        display_name: &str,
        password: &str,
        role: &str,
    ) -> Result<()> {
        let username = username.trim().to_lowercase();
        if username.is_empty() || password.len() < 4 {
            return Err(anyhow!("Username tidak boleh kosong & password minimal 4 karakter"));
        }
        let role = crate::access::normalize_role(role);
        let hash = Self::hash_password(password)?;
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO users (username, display_name, password_hash, role, enabled, created_at)
             VALUES (?1, ?2, ?3, ?4, 1, ?5)",
            params![username, display_name.trim(), hash, role, now],
        )
        .context("username mungkin sudah dipakai")?;
        Ok(())
    }

    /// true jika akun `admin` masih memakai password bawaan `admin123` (untuk peringatan di UI)
    pub fn admin_uses_default_password(&self) -> bool {
        let hash: Option<String> = {
            let conn = self.conn.lock().unwrap();
            conn.query_row(
                "SELECT password_hash FROM users WHERE username = 'admin'",
                [],
                |r| r.get(0),
            )
            .ok()
        };
        hash.map(|h| Self::verify_password("admin123", &h))
            .unwrap_or(false)
    }

    /// Ganti password berdasarkan username (dipakai oleh aplikasi desktop)
    pub fn update_password_by_username(&self, username: &str, new_password: &str) -> Result<()> {
        let username = username.trim().to_lowercase();
        let user_id: i64 = {
            let conn = self.conn.lock().unwrap();
            conn.query_row(
                "SELECT id FROM users WHERE username = ?1",
                params![username],
                |r| r.get(0),
            )
            .map_err(|_| anyhow!("User '{username}' tidak ditemukan"))?
        };
        self.update_password(user_id, new_password)
    }

    pub fn update_password(&self, user_id: i64, new_password: &str) -> Result<()> {
        if new_password.len() < 4 {
            return Err(anyhow!("Password minimal 4 karakter"));
        }
        let hash = Self::hash_password(new_password)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE users SET password_hash = ?1 WHERE id = ?2",
            params![hash, user_id],
        )?;
        Ok(())
    }

    /// Ubah hak akses akun. Admin terakhir tidak boleh diturunkan.
    pub fn set_user_role(&self, user_id: i64, role: &str) -> Result<String> {
        let role = crate::access::normalize_role(role);
        let conn = self.conn.lock().unwrap();
        let (username, current): (String, String) = conn
            .query_row("SELECT username, role FROM users WHERE id = ?1", params![user_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .context("akun tidak ditemukan")?;
        if current == "admin" && role != "admin" {
            let admins: i64 =
                conn.query_row("SELECT COUNT(*) FROM users WHERE role = 'admin' AND enabled = 1", [], |r| r.get(0))?;
            if admins <= 1 {
                return Err(anyhow!("Minimal harus ada satu admin aktif"));
            }
        }
        conn.execute("UPDATE users SET role = ?1 WHERE id = ?2", params![role, user_id])?;
        Ok(username)
    }

    /// Tolak jika `user_id` adalah satu-satunya admin aktif
    fn guard_last_admin(conn: &Connection, user_id: i64) -> Result<()> {
        let role: Option<String> = conn
            .query_row("SELECT role FROM users WHERE id = ?1 AND enabled = 1", params![user_id], |r| r.get(0))
            .ok();
        if role.as_deref() == Some("admin") {
            let admins: i64 =
                conn.query_row("SELECT COUNT(*) FROM users WHERE role = 'admin' AND enabled = 1", [], |r| r.get(0))?;
            if admins <= 1 {
                return Err(anyhow!("Minimal harus ada satu admin aktif"));
            }
        }
        Ok(())
    }

    pub fn toggle_user_enabled(&self, user_id: i64, enabled: bool) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        if !enabled {
            Self::guard_last_admin(&conn, user_id)?;
        }
        conn.execute(
            "UPDATE users SET enabled = ?1 WHERE id = ?2",
            params![if enabled { 1 } else { 0 }, user_id],
        )?;
        if !enabled {
            conn.execute("DELETE FROM sessions WHERE user_id = ?1", params![user_id])?;
        }
        Ok(())
    }

    pub fn delete_user(&self, user_id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        Self::guard_last_admin(&conn, user_id)?;
        conn.execute("DELETE FROM users WHERE id = ?1", params![user_id])?;
        Ok(())
    }

    pub fn list_users(&self) -> Result<Vec<UserRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, username, display_name, role, enabled, created_at, last_login_at
             FROM users ORDER BY id ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(UserRecord {
                    id: r.get(0)?,
                    username: r.get(1)?,
                    display_name: r.get(2)?,
                    role: r.get(3)?,
                    enabled: r.get::<_, i64>(4)? != 0,
                    created_at: r.get(5)?,
                    last_login_at: r.get(6)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn authenticate(
        &self,
        username: &str,
        password: &str,
        ip_address: &str,
        user_agent: &str,
    ) -> Result<Option<SessionRecord>> {
        let username_clean = username.trim().to_lowercase();
        let user_row: Option<(i64, String, String, String, bool)> = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn.prepare(
                "SELECT id, username, password_hash, role, enabled FROM users WHERE username = ?1",
            )?;
            let mut rows = stmt.query(params![username_clean])?;
            if let Some(row) = rows.next()? {
                Some((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get::<_, i64>(4)? != 0,
                ))
            } else {
                None
            }
        };

        let Some((user_id, db_username, hash, role, enabled)) = user_row else {
            self.add_audit(&username_clean, "login_failed", ip_address, "User tidak ditemukan")?;
            return Ok(None);
        };

        if !enabled {
            self.add_audit(&db_username, "login_blocked", ip_address, "Akun dinonaktifkan")?;
            return Ok(None);
        }

        if !Self::verify_password(password, &hash) {
            self.add_audit(&db_username, "login_failed", ip_address, "Password salah")?;
            return Ok(None);
        }

        let token = Uuid::new_v4().to_string();
        let now = Utc::now();
        let expires = now + Duration::hours(12);
        let now_str = now.to_rfc3339();
        let exp_str = expires.to_rfc3339();

        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO sessions (token, user_id, ip_address, user_agent, created_at, last_seen_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
                params![token, user_id, ip_address, user_agent, now_str, exp_str],
            )?;
            conn.execute(
                "UPDATE users SET last_login_at = ?1 WHERE id = ?2",
                params![now_str, user_id],
            )?;
        }

        self.add_audit(
            &db_username,
            "login_success",
            ip_address,
            &format!("Login berhasil ({})", user_agent.chars().take(60).collect::<String>()),
        )?;

        Ok(Some(SessionRecord {
            token,
            user_id,
            username: db_username,
            role,
            ip_address: ip_address.to_string(),
            user_agent: user_agent.to_string(),
            created_at: now_str.clone(),
            last_seen_at: now_str,
            expires_at: exp_str,
        }))
    }

    pub fn validate_session(&self, token: &str) -> Result<Option<SessionRecord>> {
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT s.token, s.user_id, u.username, u.role, s.ip_address, s.user_agent,
                    s.created_at, s.last_seen_at, s.expires_at, u.enabled
             FROM sessions s
             JOIN users u ON u.id = s.user_id
             WHERE s.token = ?1",
        )?;
        let mut rows = stmt.query(params![token])?;
        if let Some(r) = rows.next()? {
            let enabled = r.get::<_, i64>(9)? != 0;
            let expires_at: String = r.get(8)?;
            let expired = DateTime::parse_from_rfc3339(&expires_at)
                .map(|dt| dt.with_timezone(&Utc) < now)
                .unwrap_or(true);

            if !enabled || expired {
                drop(rows);
                drop(stmt);
                conn.execute("DELETE FROM sessions WHERE token = ?1", params![token])?;
                return Ok(None);
            }

            let session = SessionRecord {
                token: r.get(0)?,
                user_id: r.get(1)?,
                username: r.get(2)?,
                role: r.get(3)?,
                ip_address: r.get(4)?,
                user_agent: r.get(5)?,
                created_at: r.get(6)?,
                last_seen_at: now_str.clone(),
                expires_at,
            };
            drop(rows);
            drop(stmt);
            conn.execute(
                "UPDATE sessions SET last_seen_at = ?1 WHERE token = ?2",
                params![now_str, token],
            )?;
            return Ok(Some(session));
        }
        Ok(None)
    }

    pub fn revoke_session(&self, token: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM sessions WHERE token = ?1", params![token])?;
        Ok(())
    }

    pub fn list_active_sessions(&self) -> Result<Vec<SessionRecord>> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM sessions WHERE expires_at < ?1", params![now])?;
        let mut stmt = conn.prepare(
            "SELECT s.token, s.user_id, u.username, u.role, s.ip_address, s.user_agent,
                    s.created_at, s.last_seen_at, s.expires_at
             FROM sessions s
             JOIN users u ON u.id = s.user_id
             ORDER BY s.last_seen_at DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SessionRecord {
                    token: r.get(0)?,
                    user_id: r.get(1)?,
                    username: r.get(2)?,
                    role: r.get(3)?,
                    ip_address: r.get(4)?,
                    user_agent: r.get(5)?,
                    created_at: r.get(6)?,
                    last_seen_at: r.get(7)?,
                    expires_at: r.get(8)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn add_audit(
        &self,
        username: &str,
        action: &str,
        ip_address: &str,
        detail: &str,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO audit_logs (username, action, ip_address, detail, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![username, action, ip_address, detail, now],
        )?;
        Ok(())
    }

    pub fn list_audit_logs(&self, limit: i64) -> Result<Vec<AuditLogRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, username, action, ip_address, detail, created_at
             FROM audit_logs ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit], |r| {
                Ok(AuditLogRecord {
                    id: r.get(0)?,
                    username: r.get(1)?,
                    action: r.get(2)?,
                    ip_address: r.get(3)?,
                    detail: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}
