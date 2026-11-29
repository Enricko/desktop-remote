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
use lufria_core::{
    capture::{self, RemoteInputEvent},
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
use std::time::Duration;
use tower_http::trace::TraceLayer;
use tracing::info;

const SESSION_COOKIE: &str = "lufria_session";

#[derive(Template)]
#[template(path = "login.html")]
struct LoginTemplate {
    device_name: String,
    public_domain: String,
    error: String,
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
    #[allow(dead_code)] simulation_mode: bool,
    #[allow(dead_code)] rdp_port: u16,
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
    Redirect::to(&format!("/?msg={encoded}"))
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
        username: user.username,
        simulation_mode: !cfg!(target_os = "windows"),
        rdp_port: cfg.rdp_port,
    })
}

#[derive(Deserialize, Default)]
struct WsRemoteQuery {
    fps: Option<u64>,
    quality: Option<u8>,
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
    let fps = q.fps.unwrap_or(45).clamp(10, 60);
    let quality = q.quality.unwrap_or(68).clamp(35, 92);
    ws.on_upgrade(move |socket| handle_remote_socket(socket, state, user, ip, fps, quality))
}

async fn handle_remote_socket(
    socket: WebSocket,
    state: Arc<CoreState>,
    user: SessionRecord,
    ip: String,
    fps: u64,
    quality: u8,
) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let screen = capture::screen_info();
    let _ = state.db.add_audit(
        &user.username,
        "remote_connected",
        &ip,
        &format!(
            "Sesi Web Remote aktif ({}x{}, {} FPS, real_capture={})",
            screen.width, screen.height, fps, screen.real_capture
        ),
    );

    let (mut ws_tx, mut ws_rx) = socket.split();

    let meta = serde_json::json!({
        "type": "screen_info",
        "width": screen.width,
        "height": screen.height,
        "real_capture": screen.real_capture,
        "fps": fps,
        "quality": quality,
        "protocol": "LFT1"
    });
    if ws_tx.send(Message::Text(meta.to_string())).await.is_err() {
        return;
    }

    if screen.real_capture {
        // Dedicated OS thread dengan persistent DIBSection + dirty-tile delta + backpressure ACK
        let stop_flag = Arc::new(AtomicBool::new(false));
        let force_kf = Arc::new(AtomicBool::new(true));
        let stop_cap = Arc::clone(&stop_flag);
        let kf_cap = Arc::clone(&force_kf);

        // Channel kecil (kapasitas 2) = natural backpressure, frame tidak pernah menumpuk/lag!
        let (frame_tx, mut frame_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(2);
        let frame_interval = Duration::from_micros((1_000_000 / fps).max(15_500));

        let cap_thread = std::thread::spawn(move || {
            let Ok(mut cap) = capture::FastCapturer::new() else {
                return;
            };
            while !stop_cap.load(Ordering::Relaxed) {
                let t0 = std::time::Instant::now();
                let kf = kf_cap.swap(false, Ordering::AcqRel);
                match cap.capture_delta_packet(quality, kf) {
                    Ok(Some(packet)) => {
                        if frame_tx.blocking_send(packet).is_err() {
                            break;
                        }
                    }
                    Ok(None) => {}
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
                let elapsed = t0.elapsed();
                if elapsed < frame_interval {
                    std::thread::sleep(frame_interval - elapsed);
                }
            }
        });

        let send_task = tokio::spawn(async move {
            while let Some(pkt) = frame_rx.recv().await {
                if ws_tx.send(Message::Binary(pkt)).await.is_err() {
                    break;
                }
            }
        });

        while let Some(Ok(msg)) = ws_rx.next().await {
            match msg {
                Message::Text(txt) => {
                    if let Ok(ev) = serde_json::from_str::<RemoteInputEvent>(&txt) {
                        if matches!(ev, RemoteInputEvent::ForceKeyframe) {
                            force_kf.store(true, Ordering::Release);
                        } else {
                            let _ = capture::inject_input(&ev);
                        }
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }

        stop_flag.store(true, Ordering::Relaxed);
        send_task.abort();
        let _ = cap_thread.join();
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
    cfg.cloudflare_token = form.cloudflare_token.trim().to_string();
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
    match state.tunnel.start_cloudflare(&cfg.cloudflare_token).await {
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
    let _ = state.db.toggle_user_enabled(form.user_id, enabled);
    redirect_with_flash(if enabled {
        "User diaktifkan."
    } else {
        "User dinonaktifkan & sesinya diputus."
    })
    .into_response()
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
    let _ = state.db.delete_user(form.user_id);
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
                "attachment; filename=\"lufria-windows-remote.rdp\"",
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
        .route("/", get(dashboard_page))
        .route("/login", get(login_page).post(login_submit))
        .route("/logout", post(logout_submit))
        .route("/remote", get(remote_page))
        .route("/ws/rdp", get(ws_rdp_handler))
        .route("/api/download-rdp", get(download_rdp_file))
        .route("/api/health", get(health_api))
        .route("/admin/config", post(save_config))
        .route("/admin/tunnel/start", post(start_tunnel))
        .route("/admin/tunnel/stop", post(stop_tunnel))
        .route("/admin/windows/enable-rdp", post(enable_rdp_action))
        .route("/admin/users/create", post(create_user_action))
        .route("/admin/users/password", post(update_password_action))
        .route("/admin/users/toggle", post(toggle_user_action))
        .route("/admin/users/delete", post(delete_user_action))
        .route("/admin/sessions/kick", post(kick_session_action))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

pub async fn serve(state: Arc<CoreState>, bind_addr: &str) -> Result<()> {
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    info!("Lufria Desktop Remote listening on http://{bind_addr}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
