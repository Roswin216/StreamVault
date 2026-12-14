use thiserror::Error;

pub type Result<T> = std::result::Result<T, TelegramError>;

#[derive(Debug, Error)]
pub enum TelegramError {
    #[error("not configured: Telegram api_id and api_hash must be set first")]
    NotConfigured,

    #[error("not authorized: please sign in to Telegram first")]
    NotAuthorized,

    #[error("authentication error: {0}")]
    Auth(String),

    #[error("2FA cloud password required (hint: {hint:?})")]
    PasswordRequired { hint: Option<String> },

    #[error("Telegram RPC / network error: {0}")]
    Rpc(String),

    #[error("peer not found or inaccessible: {0}")]
    PeerNotFound(String),

    #[error("message {0} not found or contains no downloadable media")]
    MediaNotFound(i32),

    #[error("operation cancelled")]
    Cancelled,

    #[error("archive error: {0}")]
    Archive(#[from] core_archive::error::ArchiveError),

    #[error("catalog error: {0}")]
    Catalog(#[from] core_catalog::CatalogError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}
