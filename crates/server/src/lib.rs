use anyhow::Result;
use askama::Template;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
    Form, Json, Router,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use futures_util::{SinkExt, StreamExt};
use desktop_remote_core::access;
use desktop_remote_core::{
    capture,
    config::{AppConfig, NetworkMode},
    db::{AuditLogRecord, SessionRecord, UserRecord},
    platform::{self, HostDiagnostics},
    preview::{self, AccessPreview},
    tunnel::TunnelStatus,
    CoreState,
};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::Arc;
use tower_http::trace::TraceLayer;
use tracing::info;

mod chat;
mod stream;

const SESSION_COOKIE: &str = "dr_session";

#[derive(Template)]
#[template(path = "login.html")]
struct LoginTemplate {
    device_name: String,
    public_domain: String,
    error: String,
    default_password: bool,
}

#[derive(Template)]
#[template(path = "dashboard.html")]
struct DashboardTemplate {
    config: AppConfig,
    network_mode_str: String,
    current_user: SessionRecord,
    diag: HostDiagnostics,
    tunnel: TunnelStatus,
    preview: AccessPreview,
    users: Vec<UserRecord>,
    sessions: Vec<SessionRecord>,
    logs: Vec<AuditLogRecord>,
    flash: String,
}

#[derive(Template)]
#[template(path = "remote.html")]
struct RemoteTemplate {
    device_name: String,
    username: String,
    is_admin: bool,
    can_control: bool,
    default_password: bool,
}

fn render_template<T: Template>(tpl: T) -> Response {
    match tpl.render() {
        Ok(html) => Html(html).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Template render error: {e}"),
        )
            .into_response(),
    }
}

fn extract_client_ip(headers: &HeaderMap, peer: SocketAddr) -> String {
    if let Some(cf) = headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok()) {
        return cf.trim().to_string();
    }
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first) = xff.split(',').next() {
            return first.trim().to_string();
        }
    }
    peer.ip().to_string()
}

fn extract_ua(headers: &HeaderMap) -> String {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("Unknown")
        .to_string()
}

fn current_session(state: &CoreState, jar: &CookieJar) -> Option<SessionRecord> {
    let token = jar.get(SESSION_COOKIE)?.value();
    state.db.validate_session(token).ok().flatten()
}

fn redirect_with_flash(msg: &str) -> Redirect {
    let encoded: String = msg
        .chars()
        .map(|c| match c {
            ' ' => "+".to_string(),
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' | '~' => c.to_string(),
            other => {
                let mut buf = [0u8; 4];
                other
                    .encode_utf8(&mut buf)
                    .as_bytes()
                    .iter()
                    .map(|b| format!("%{:02X}", b))
                    .collect()
            }
        })
        .collect();
    Redirect::to(&format!("/dashboard?msg={encoded}"))
}

#[derive(Deserialize, Default)]
struct FlashQuery {
    msg: Option<String>,
}

async fn login_page(
    State(state): State<Arc<CoreState>>,
    jar: CookieJar,
    Query(q): Query<FlashQuery>,
) -> Response {
    if current_session(&state, &jar).is_some() {
        return Redirect::to("/").into_response();
    }
    let cfg = state.get_config();
    render_template(LoginTemplate {
        device_name: cfg.device_name,
        public_domain: cfg.public_domain,
            default_password: state.db.admin_uses_default_password(),
        error: q.msg.unwrap_or_default(),
    })
}

#[derive(Deserialize)]
struct LoginForm {
    username: String,
    password: String,
}

async fn login_submit(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
    Form(form): Form<LoginForm>,
) -> Response {
    let ip = extract_client_ip(&headers, peer);
    let ua = extract_ua(&headers);

    if let Some(wait_secs) = state.rate_limiter.check_blocked(&ip) {
        let cfg = state.get_config();
        return render_template(LoginTemplate {
            device_name: cfg.device_name,
            public_domain: cfg.public_domain,
            default_password: state.db.admin_uses_default_password(),
            error: format!(
                "Terlalu banyak percobaan gagal dari IP ini. Coba lagi dalam {wait_secs} detik."
            ),
        });
    }

    match state
        .db
        .authenticate(&form.username, &form.password, &ip, &ua)
    {
        Ok(Some(session)) => {
            state.rate_limiter.record_success(&ip);
            let cookie = Cookie::build((SESSION_COOKIE, session.token))
                .path("/")
                .http_only(true)
                .same_site(SameSite::Lax)
                .build();
            (jar.add(cookie), Redirect::to("/")).into_response()
        }
        _ => {
            state.rate_limiter.record_failure(&ip);
            let cfg = state.get_config();
            render_template(LoginTemplate {
                device_name: cfg.device_name,
                public_domain: cfg.public_domain,
            default_password: state.db.admin_uses_default_password(),
                error: "Username atau password salah (atau akun nonaktif).".to_string(),
            })
        }
    }
}

async fn logout_submit(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Some(sess) = current_session(&state, &jar) {
        let ip = extract_client_ip(&headers, peer);
        let _ = state.db.revoke_session(&sess.token);
        let _ = state
            .db
            .add_audit(&sess.username, "logout", &ip, "Keluar dari sesi");
    }
    let removed = Cookie::build((SESSION_COOKIE, "")).path("/").build();
    (jar.remove(removed), Redirect::to("/login")).into_response()
}

async fn dashboard_page(
    State(state): State<Arc<CoreState>>,
    jar: CookieJar,
    Query(q): Query<FlashQuery>,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };

    let config = state.get_config();
    let diag = platform::collect_diagnostics(config.rdp_port);
    let tunnel = state.tunnel.status().await;
    let preview = preview::build_access_preview(&config, &diag);
    let users = state.db.list_users().unwrap_or_default();
    let sessions = state.db.list_active_sessions().unwrap_or_default();
    let logs = state.db.list_audit_logs(50).unwrap_or_default();

    let network_mode_str = match config.network_mode {
        NetworkMode::CloudflareTunnel => "cloudflare_tunnel",
        NetworkMode::PublicDomain => "public_domain",
        NetworkMode::PrivateVpn => "private_vpn",
    }
    .to_string();

    render_template(DashboardTemplate {
        config,
        network_mode_str,
        current_user: user,
        diag,
        tunnel,
        preview,
        users,
        sessions,
        logs,
        flash: q.msg.unwrap_or_default(),
    })
}

async fn remote_page(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    let ip = extract_client_ip(&headers, peer);
    let _ = state
        .db
        .add_audit(&user.username, "open_web_remote", &ip, "Membuka halaman Web Remote");

    let cfg = state.get_config();
    render_template(RemoteTemplate {
        device_name: cfg.device_name,
        is_admin: user.role == "admin",
        can_control: access::can_control(&user.role),
        default_password: user.role == "admin" && state.db.admin_uses_default_password(),
        username: user.username,
    })
}

#[derive(Deserialize, Default)]
struct WsRemoteQuery {
    fps: Option<u64>,
    /// auto | low | balanced | sharp
    mode: Option<stream::StreamMode>,
}

async fn ws_rdp_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
    Query(q): Query<WsRemoteQuery>,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    let ip = extract_client_ip(&headers, peer);
    let fps = q.fps.unwrap_or(30).clamp(5, 60);
    let mode = q.mode.unwrap_or(stream::StreamMode::Auto);
    ws.on_upgrade(move |socket| handle_remote_socket(socket, state, user, ip, fps, mode))
}

async fn handle_remote_socket(
    socket: WebSocket,
    state: Arc<CoreState>,
    user: SessionRecord,
    ip: String,
    fps: u64,
    mode: stream::StreamMode,
) {
    let screen = capture::screen_info();
    let _ = state.db.add_audit(
        &user.username,
        "remote_connected",
        &ip,
        &format!(
            "Sesi Web Remote aktif ({}x{}, {} FPS, mode={:?}, real_capture={})",
            screen.width, screen.height, fps, mode, screen.real_capture
        ),
    );

    let (mut ws_tx, mut ws_rx) = socket.split();

    let meta = serde_json::json!({
        "type": "screen_info",
        "width": screen.width,
        "height": screen.height,
        "real_capture": screen.real_capture,
        "fps": fps,
        "protocol": "LFT1"
    });
    if ws_tx.send(Message::Text(meta.to_string())).await.is_err() {
        return;
    }

    if screen.real_capture {
        // Streaming adaptif + kontrol aliran ACK (lihat stream.rs)
        // Hak kontrol dicek ulang berkala: jika admin mengubah peran / memutus akun, langsung berlaku
        let st = Arc::clone(&state);
        let token = user.token.clone();
        let check: stream::AccessCheck = Arc::new(move || {
            st.db.validate_session(&token).ok().flatten().map(|s| (s.username, s.role))
        });
        stream::run(ws_tx, ws_rx, state.stop_signal.subscribe(), fps, mode, check).await;
    } else {
        // MODE SIMULASI LINUX: echo event input agar bisa tes WebSocket
        let cfg = state.get_config();
        let _ = ws_tx
            .send(Message::Text(
                serde_json::json!({
                    "type": "status",
                    "message": format!("[Simulasi Linux] Terhubung sebagai {} ke {}. Jalankan binary Windows (.exe) di PC/VM Windows untuk streaming layar asli.", user.username, cfg.public_domain)
                })
                .to_string(),
            ))
            .await;

        while let Some(Ok(msg)) = ws_rx.next().await {
            match msg {
                Message::Text(txt) => {
                    let reply = serde_json::json!({
                        "type": "status",
                        "message": format!("Input diterima: {txt}")
                    });
                    if ws_tx.send(Message::Text(reply.to_string())).await.is_err() {
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
    }

    let _ = state.db.add_audit(
        &user.username,
        "remote_disconnected",
        &ip,
        "Sesi Web Remote ditutup",
    );
}

#[derive(Deserialize)]
struct ConfigForm {
    device_name: String,
    network_mode: String,
    public_domain: String,
    rdp_host_hint: String,
    #[allow(dead_code)] rdp_port: u16,
    cloudflare_token: String,
    use_https: Option<String>,
    auto_start: Option<String>,
    prevent_sleep: Option<String>,
}

async fn save_config(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
    Form(form): Form<ConfigForm>,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    if user.role != "admin" {
        return redirect_with_flash("Hanya admin yang dapat mengubah konfigurasi.").into_response();
    }

    let mut cfg = state.get_config();
    cfg.device_name = form.device_name.trim().to_string();
    cfg.network_mode = match form.network_mode.as_str() {
        "public_domain" => NetworkMode::PublicDomain,
        "private_vpn" => NetworkMode::PrivateVpn,
        _ => NetworkMode::CloudflareTunnel,
    };
    cfg.public_domain = form.public_domain.trim().to_string();
    cfg.rdp_host_hint = form.rdp_host_hint.trim().to_string();
    cfg.rdp_port = form.rdp_port;
    let new_token = form.cloudflare_token.trim().to_string();
    if new_token != cfg.cloudflare_token {
        // Token ditempel manual -> tunnel dari dashboard Cloudflare
        cfg.cloudflare_login = false;
    }
    cfg.cloudflare_token = new_token;
    cfg.use_https = form.use_https.is_some();
    cfg.auto_start = form.auto_start.is_some();
    cfg.prevent_sleep = form.prevent_sleep.is_some();

    let ip = extract_client_ip(&headers, peer);
    match state.update_config(cfg.clone()) {
        Ok(()) => {
            let startup_msg = platform::apply_windows_autostart(cfg.auto_start)
                .unwrap_or_else(|e| e.to_string());
            let _ = state.db.add_audit(
                &user.username,
                "config_updated",
                &ip,
                &format!("Domain: {}, Mode: {:?}", cfg.public_domain, cfg.network_mode),
            );
            redirect_with_flash(&format!("Konfigurasi disimpan. {startup_msg}")).into_response()
        }
        Err(e) => redirect_with_flash(&format!("Gagal menyimpan konfigurasi: {e}")).into_response(),
    }
}

async fn start_tunnel(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    if user.role != "admin" {
        return redirect_with_flash("Hanya admin yang bisa mengelola tunnel.").into_response();
    }
    let cfg = state.get_config();
    let ip = extract_client_ip(&headers, peer);
    match state.tunnel.start_from_config(&cfg).await {
        Ok(st) => {
            let _ = state
                .db
                .add_audit(&user.username, "tunnel_started", &ip, &st.message);
            redirect_with_flash(&st.message).into_response()
        }
        Err(e) => redirect_with_flash(&format!("Gagal start tunnel: {e}")).into_response(),
    }
}

async fn stop_tunnel(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    if user.role != "admin" {
        return redirect_with_flash("Hanya admin yang bisa mengelola tunnel.").into_response();
    }
    let ip = extract_client_ip(&headers, peer);
    match state.tunnel.stop().await {
        Ok(st) => {
            let _ = state
                .db
                .add_audit(&user.username, "tunnel_stopped", &ip, &st.message);
            redirect_with_flash(&st.message).into_response()
        }
        Err(e) => redirect_with_flash(&format!("Gagal stop tunnel: {e}")).into_response(),
    }
}

async fn enable_rdp_action(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    if user.role != "admin" {
        return redirect_with_flash("Hanya admin yang bisa mengubah pengaturan RDP.").into_response();
    }
    let ip = extract_client_ip(&headers, peer);
    match platform::enable_windows_rdp() {
        Ok(msg) => {
            let _ = state
                .db
                .add_audit(&user.username, "windows_rdp_enable", &ip, &msg);
            redirect_with_flash(&msg).into_response()
        }
        Err(e) => redirect_with_flash(&format!("{e}")).into_response(),
    }
}

#[derive(Deserialize)]
struct CreateUserForm {
    username: String,
    display_name: String,
    password: String,
    role: String,
}

async fn create_user_action(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
    Form(form): Form<CreateUserForm>,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    if user.role != "admin" {
        return redirect_with_flash("Akses ditolak.").into_response();
    }
    let ip = extract_client_ip(&headers, peer);
    match state
        .db
        .create_user(&form.username, &form.display_name, &form.password, &form.role)
    {
        Ok(()) => {
            let _ = state.db.add_audit(
                &user.username,
                "user_created",
                &ip,
                &format!("Membuat user {} ({})", form.username, form.role),
            );
            redirect_with_flash(&format!("User '{}' berhasil dibuat.", form.username)).into_response()
        }
        Err(e) => redirect_with_flash(&format!("Gagal membuat user: {e}")).into_response(),
    }
}

#[derive(Deserialize)]
struct UpdatePasswordForm {
    user_id: i64,
    new_password: String,
}

async fn update_password_action(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
    Form(form): Form<UpdatePasswordForm>,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    if user.role != "admin" {
        return redirect_with_flash("Akses ditolak.").into_response();
    }
    let ip = extract_client_ip(&headers, peer);
    match state.db.update_password(form.user_id, &form.new_password) {
        Ok(()) => {
            let _ = state.db.add_audit(
                &user.username,
                "password_changed",
                &ip,
                &format!("Mengubah password user_id={}", form.user_id),
            );
            redirect_with_flash("Password berhasil diperbarui.").into_response()
        }
        Err(e) => redirect_with_flash(&format!("Gagal update password: {e}")).into_response(),
    }
}

#[derive(Deserialize)]
struct ToggleUserForm {
    user_id: i64,
    enabled: u8,
}

async fn toggle_user_action(
    State(state): State<Arc<CoreState>>,
    jar: CookieJar,
    Form(form): Form<ToggleUserForm>,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    if user.role != "admin" {
        return redirect_with_flash("Akses ditolak.").into_response();
    }
    let enabled = form.enabled != 0;
    if let Err(e) = state.db.toggle_user_enabled(form.user_id, enabled) {
        return redirect_with_flash(&format!("Gagal: {e}")).into_response();
    }
    redirect_with_flash(if enabled {
        "User diaktifkan."
    } else {
        "User dinonaktifkan & sesinya diputus."
    })
    .into_response()
}

#[derive(Deserialize)]
struct RoleUserForm {
    user_id: i64,
    role: String,
}

async fn role_user_action(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
    Form(form): Form<RoleUserForm>,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    if user.role != "admin" {
        return redirect_with_flash("Akses ditolak.").into_response();
    }
    match state.db.set_user_role(form.user_id, &form.role) {
        Ok(name) => {
            let label = access::role_label(access::normalize_role(&form.role));
            let _ = state.db.add_audit(
                &user.username,
                "user_role",
                &extract_client_ip(&headers, peer),
                &format!("Hak akses {name} diubah menjadi {label}"),
            );
            redirect_with_flash(&format!("Hak akses '{name}' sekarang: {label}.")).into_response()
        }
        Err(e) => redirect_with_flash(&format!("Gagal mengubah hak akses: {e}")).into_response(),
    }
}

#[derive(Deserialize)]
struct DeleteUserForm {
    user_id: i64,
}

async fn delete_user_action(
    State(state): State<Arc<CoreState>>,
    jar: CookieJar,
    Form(form): Form<DeleteUserForm>,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    if user.role != "admin" {
        return redirect_with_flash("Akses ditolak.").into_response();
    }
    if let Err(e) = state.db.delete_user(form.user_id) {
        return redirect_with_flash(&format!("Gagal menghapus: {e}")).into_response();
    }
    redirect_with_flash("User dihapus.").into_response()
}

#[derive(Deserialize)]
struct KickSessionForm {
    token: String,
}

async fn kick_session_action(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
    Form(form): Form<KickSessionForm>,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    if user.role != "admin" {
        return redirect_with_flash("Akses ditolak.").into_response();
    }
    let ip = extract_client_ip(&headers, peer);
    let _ = state.db.revoke_session(&form.token);
    let _ = state
        .db
        .add_audit(&user.username, "session_kicked", &ip, "Memutus sesi perangkat aktif");
    redirect_with_flash("Sesi perangkat berhasil diputus.").into_response()
}

async fn download_rdp_file(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let Some(user) = current_session(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    let cfg = state.get_config();
    let diag = platform::collect_diagnostics(cfg.rdp_port);
    let rdp_content = preview::generate_rdp_file(&cfg, &diag, &user.username);
    let ip = extract_client_ip(&headers, peer);
    let _ = state.db.add_audit(
        &user.username,
        "download_rdp_file",
        &ip,
        "Mengunduh file koneksi .rdp",
    );

    (
        [
            (header::CONTENT_TYPE, "application/x-rdp; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"desktop-remote.rdp\"",
            ),
        ],
        rdp_content,
    )
        .into_response()
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    device_name: String,
    public_domain: String,
    #[allow(dead_code)] simulation_mode: bool,
    real_capture: bool,
}

/// 200 jika cookie login masih berlaku, 401 jika tidak (dipakai halaman remote saat koneksi putus)
async fn session_api(State(state): State<Arc<CoreState>>, jar: CookieJar) -> StatusCode {
    if current_session(&state, &jar).is_some() {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::UNAUTHORIZED
    }
}

async fn health_api(State(state): State<Arc<CoreState>>) -> Json<HealthResponse> {
    let cfg = state.get_config();
    let sc = capture::screen_info();
    Json(HealthResponse {
        status: "ok",
        device_name: cfg.device_name,
        public_domain: cfg.public_domain,
        simulation_mode: !cfg!(target_os = "windows"),
        real_capture: sc.real_capture,
    })
}

pub fn build_router(state: Arc<CoreState>) -> Router {
    Router::new()
        .route("/", get(remote_page))
        .route("/dashboard", get(dashboard_page))
        .route("/login", get(login_page).post(login_submit))
        .route("/logout", post(logout_submit))
        .route("/remote", get(|| async { Redirect::permanent("/") }))
        .route("/ws/rdp", get(ws_rdp_handler))
        .route("/ws/chat", get(chat::ws_chat))
        .route("/ws/audio", get(chat::ws_audio))
        .route("/ws/host-call", get(chat::ws_host_call))
        .route("/host/call", get(chat::host_call_page))
        .route("/assets/voice.js", get(chat::voice_js))
        .route("/assets/rnnoise.wasm", get(chat::rnnoise_wasm))
        .route("/api/download-rdp", get(download_rdp_file))
        .route("/api/health", get(health_api))
        .route("/api/session", get(session_api))
        .route("/admin/config", post(save_config))
        .route("/admin/tunnel/start", post(start_tunnel))
        .route("/admin/tunnel/stop", post(stop_tunnel))
        .route("/admin/windows/enable-rdp", post(enable_rdp_action))
        .route("/admin/users/create", post(create_user_action))
        .route("/admin/users/password", post(update_password_action))
        .route("/admin/users/toggle", post(toggle_user_action))
        .route("/admin/users/role", post(role_user_action))
        .route("/admin/users/delete", post(delete_user_action))
        .route("/admin/sessions/kick", post(kick_session_action))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

pub async fn serve(state: Arc<CoreState>, bind_addr: &str) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    serve_listener(state, listener).await
}

/// Jalankan server pada listener yang sudah di-bind. Berhenti dengan rapi saat
/// `state.stop_signal` bernilai `true` (sesi remote aktif ikut ditutup).
pub async fn serve_listener(state: Arc<CoreState>, listener: tokio::net::TcpListener) -> Result<()> {
    let mut stop_rx = state.stop_signal.subscribe();
    let app = build_router(state);
    if let Ok(addr) = listener.local_addr() {
        info!("Desktop Remote listening on http://{addr}");
    }
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    // Matikan algoritma Nagle: paket kecil (suara 20 ms, input mouse) langsung dikirim,
    // tidak ditahan menunggu ACK -> suara panggilan tidak datang bergerombol.
    .tcp_nodelay(true)
    .with_graceful_shutdown(async move {
        while !*stop_rx.borrow_and_update() {
            if stop_rx.changed().await.is_err() {
                break;
            }
        }
    })
    .await?;
    info!("Desktop Remote server dihentikan");
    Ok(())
}
