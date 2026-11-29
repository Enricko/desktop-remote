use anyhow::Result;
use desktop_remote_core::CoreState;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let state = CoreState::init()?;
    let cfg = state.get_config();
    let bind_addr = std::env::var("DESKTOP_REMOTE_BIND").unwrap_or(cfg.bind_addr.clone());

    if !cfg.cloudflare_token.trim().is_empty() {
        let _ = state.tunnel.start_cloudflare(&cfg.cloudflare_token).await;
    }

    desktop_remote_server::serve(state, &bind_addr).await
}
