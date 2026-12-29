pub mod fs_browse;
pub mod jobs;
pub mod routes;
pub mod settings;

use core_catalog::CatalogStore;
use core_telegram::{TelegramNetworkConfig, TelegramService};
use jobs::JobManager;
use settings::SettingsStore;
use std::net::SocketAddr;
use std::path::PathBuf;
use tokio::net::TcpListener;

#[derive(Clone)]
pub struct AppState {
    pub catalog: CatalogStore,
    pub telegram: TelegramService,
    pub jobs: JobManager,
    pub settings: SettingsStore,
    pub session_token: String,
}

fn generate_session_token() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|e| std::io::Error::other(format!("RNG failed: {e}")))?;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    Ok(out)
}

impl AppState {
    pub fn open(data_dir: impl Into<PathBuf>) -> core_catalog::Result<Self> {
        let dir = data_dir.into();
        let catalog = CatalogStore::open(&dir)?;
        let settings = SettingsStore::open(&dir);
        let telegram = TelegramService::new(&dir);
        let s = settings.get();
        telegram.init_network_config(TelegramNetworkConfig {
            proxy_url: s.proxy_url,
            dns_mode: s.dns_mode,
            custom_dns: s.custom_dns,
            vpn_mode: s.vpn_mode,
            vpn_endpoint: s.vpn_endpoint,
        });
        let jobs = JobManager::new();
        let session_token = generate_session_token()?;
        Ok(Self {
            catalog,
            telegram,
            jobs,
            settings,
            session_token,
        })
    }
}

/// Bind and serve StreamVault HTTP/SSE API + embedded React UI with a per-launch random
/// session token (`?sv_token=<token>` sets an `HttpOnly; SameSite=Strict` cookie).
pub async fn bind_server_with_token(
    data_dir: PathBuf,
    host: &str,
    port: u16,
) -> std::io::Result<(
    SocketAddr,
    String,
    tokio::task::JoinHandle<std::io::Result<()>>,
)> {
    let state = AppState::open(data_dir)
        .map_err(|e| std::io::Error::other(format!("failed to open StreamVault state: {e}")))?;
    let token = state.session_token.clone();
    let app = routes::build_router(state);
    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;

    let listener = TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;

    let handle = tokio::spawn(async move { axum::serve(listener, app).await });
    Ok((local_addr, token, handle))
}

/// Backwards-compatible wrapper around [`bind_server_with_token`].
pub async fn bind_server(
    data_dir: PathBuf,
    host: &str,
    port: u16,
) -> std::io::Result<(SocketAddr, tokio::task::JoinHandle<std::io::Result<()>>)> {
    let (addr, _token, handle) = bind_server_with_token(data_dir, host, port).await?;
    Ok((addr, handle))
}
