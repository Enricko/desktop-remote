//! WebSocket chat & panggilan suara.
//! - `/ws/chat`        : browser client (perlu login)
//! - `/ws/host-call`   : jendela panggilan di PC host (kunci rahasia + hanya dari PC ini)
//! - `/host/call`      : halaman panggilan untuk PC host
//! - `/assets/voice.js`: kode audio yang dipakai kedua sisi

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use axum_extra::extract::cookie::CookieJar;
use desktop_remote_core::{
    chat::{CallState, HubEvent},
    CoreState,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

const VOICE_JS: &str = include_str!("../assets/voice.js");
const HOST_CALL_HTML: &str = include_str!("../assets/host_call.html");
/// RNNoise (Xiph, dikompilasi oleh Jitsi — lisensi di assets/rnnoise-LICENSE.txt)
const RNNOISE_WASM: &[u8] = include_bytes!("../assets/rnnoise.wasm");

pub async fn rnnoise_wasm() -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/wasm"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        RNNOISE_WASM,
    )
        .into_response()
}

pub async fn voice_js() -> Response {
    ([(header::CONTENT_TYPE, "application/javascript; charset=utf-8")], VOICE_JS).into_response()
}

#[derive(Deserialize)]
pub struct HostQuery {
    k: Option<String>,
}

/// Permintaan dari PC host sendiri (bukan lewat tunnel / jaringan) dengan kunci yang benar
fn host_allowed(state: &CoreState, peer: SocketAddr, headers: &HeaderMap, key: Option<&str>) -> bool {
    let via_proxy = ["cf-connecting-ip", "x-forwarded-for", "x-real-ip", "forwarded"]
        .iter()
        .any(|h| headers.contains_key(*h));
    peer.ip().is_loopback() && !via_proxy && key == Some(state.chat.host_key())
}

pub async fn host_call_page(
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<HostQuery>,
) -> Response {
    if !host_allowed(&state, peer, &headers, q.k.as_deref()) {
        return (StatusCode::FORBIDDEN, "Halaman ini hanya bisa dibuka dari aplikasi Desktop Remote di PC host.")
            .into_response();
    }
    let device = state.get_config().device_name;
    let html = HOST_CALL_HTML.replace("{{DEVICE}}", &html_escape(&device));
    ([(header::CACHE_CONTROL, "no-store")], Html(html)).into_response()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub async fn ws_host_call(
    ws: WebSocketUpgrade,
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<HostQuery>,
) -> Response {
    if !host_allowed(&state, peer, &headers, q.k.as_deref()) {
        return (StatusCode::FORBIDDEN, "Forbidden").into_response();
    }
    let name = state.get_config().device_name;
    ws.on_upgrade(move |socket| run_socket(socket, state, true, name, "127.0.0.1".into()))
}

pub async fn ws_chat(
    ws: WebSocketUpgrade,
    State(state): State<Arc<CoreState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let Some(user) = crate::current_session(&state, &jar) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    let ip = crate::extract_client_ip(&headers, peer);
    ws.on_upgrade(move |socket| run_socket(socket, state, false, user.username, ip))
}

#[derive(Deserialize)]
struct Incoming {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    action: String,
}

fn call_json(from_host: bool, action: &str, name: &str, state: CallState) -> String {
    serde_json::json!({ "type": "call", "from_host": from_host, "action": action, "name": name, "state": state })
        .to_string()
}

/// Satu koneksi chat/panggilan. `from_host` = sisi PC host.
async fn run_socket(socket: WebSocket, state: Arc<CoreState>, from_host: bool, name: String, ip: String) {
    let (mut tx, mut rx) = socket.split();
    let mut hub_rx = state.chat.subscribe();
    let mut stop_rx = state.stop_signal.subscribe();
    let cfg = state.get_config();

    let init = serde_json::json!({
        "type": "init",
        "me": name,
        "host_name": cfg.device_name,
        "history": if from_host { Vec::new() } else { state.chat.history() },
        "call": state.chat.call_state(),
        "call_peer": state.chat.call_peer(),
    });
    if tx.send(Message::Text(init.to_string())).await.is_err() {
        return;
    }

    // Koneksi ini yang sedang ikut panggilan (yang memanggil / mengangkat)
    let mut in_call = false;
    // Cloudflare menutup WebSocket yang diam ±100 detik -> kirim ping berkala
    let mut ping = tokio::time::interval(Duration::from_secs(25));
    ping.tick().await;

    loop {
        tokio::select! {
            msg = rx.next() => {
                let Some(Ok(msg)) = msg else { break };
                match msg {
                    Message::Text(t) => {
                        let Ok(m) = serde_json::from_str::<Incoming>(&t) else { continue };
                        match m.kind.as_str() {
                            "chat" => {
                                state.chat.post(from_host, &name, &m.text);
                            }
                            "call" => {
                                let before = state.chat.call_state();
                                let after = state.chat.call_action(from_host, &m.action, &name);
                                match (m.action.as_str(), after) {
                                    ("ring", CallState::RingingFromClient | CallState::RingingFromHost)
                                        if before == CallState::Idle => in_call = true,
                                    ("accept", CallState::Active) if before != CallState::Active => {
                                        in_call = true;
                                        let _ = state.db.add_audit(&name, "voice_call", &ip, "Panggilan suara dimulai");
                                    }
                                    _ => {}
                                }
                                // Beri tahu status terbaru ke pengirim jika aksinya tidak berlaku
                                if after == before {
                                    let _ = tx.send(Message::Text(call_json(from_host, "state", &name, after))).await;
                                }
                            }
                            _ => {}
                        }
                    }
                    Message::Binary(b) => {
                        if in_call {
                            state.chat.audio(from_host, b);
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            ev = hub_rx.recv() => {
                let out = match ev {
                    Ok(HubEvent::Chat(m)) => Message::Text(serde_json::json!({ "type": "chat", "msg": m }).to_string()),
                    Ok(HubEvent::Call { from_host: fh, action, name: n, state: st }) => {
                        if st == CallState::Idle {
                            in_call = false;
                        }
                        Message::Text(call_json(fh, &action, &n, st))
                    }
                    Ok(HubEvent::Audio { from_host: fh, data }) => {
                        if !in_call || fh == from_host {
                            continue;
                        }
                        Message::Binary(data.as_ref().clone())
                    }
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                };
                if tx.send(out).await.is_err() {
                    break;
                }
            }
            _ = ping.tick() => {
                if tx.send(Message::Ping(Vec::new())).await.is_err() {
                    break;
                }
            }
            r = stop_rx.changed() => {
                if r.is_err() || *stop_rx.borrow() {
                    break;
                }
            }
        }
    }

    // Koneksi putus saat panggilan berjalan -> akhiri panggilan
    if in_call {
        state.chat.call_action(from_host, "end", &name);
    }
    let _ = tx.close().await;
}

// ───────────────────────── Suara PC ke browser ─────────────────────────

/// `/ws/audio`: semua suara yang diputar di PC (video, musik, dll.), perlu login
pub async fn ws_audio(
    ws: WebSocketUpgrade,
    State(state): State<Arc<CoreState>>,
    jar: CookieJar,
) -> Response {
    if crate::current_session(&state, &jar).is_none() {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    ws.on_upgrade(move |socket| audio_socket(socket, state))
}

async fn audio_socket(socket: WebSocket, state: Arc<CoreState>) {
    use desktop_remote_core::sysaudio;
    let (mut tx, mut rx_ws) = socket.split();
    let mut audio = state.sysaudio.subscribe();
    let mut stop_rx = state.stop_signal.subscribe();
    let hello = serde_json::json!({ "type": "hello", "rate": sysaudio::SAMPLE_RATE, "channels": sysaudio::CHANNELS });
    if tx.send(Message::Text(hello.to_string())).await.is_err() {
        return;
    }
    let mut ping = tokio::time::interval(Duration::from_secs(25));
    ping.tick().await;
    let mut paused = false;
    loop {
        tokio::select! {
            r = audio.recv() => match r {
                Ok(p) => {
                    // Saat panggilan suara aktif, suara PC (termasuk suara lawan bicara) tidak dikirim agar tidak bergema
                    let in_call = state.chat.call_state() == CallState::Active;
                    if in_call != paused {
                        paused = in_call;
                        let m = serde_json::json!({ "type": "paused", "paused": paused }).to_string();
                        if tx.send(Message::Text(m)).await.is_err() { break }
                    }
                    if paused { continue }
                    // Koneksi lambat: jangan menumpuk jeda, buang paket lama (lihat Lagged)
                    match tokio::time::timeout(Duration::from_secs(5), tx.send(Message::Binary((*p).clone()))).await {
                        Ok(Ok(())) => {}
                        _ => break,
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            m = rx_ws.next() => match m {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                _ => {}
            },
            _ = ping.tick() => {
                if tx.send(Message::Ping(Vec::new())).await.is_err() { break }
            }
            r = stop_rx.changed() => {
                if r.is_err() || *stop_rx.borrow() { break }
            }
        }
    }
    let _ = tx.close().await;
}
