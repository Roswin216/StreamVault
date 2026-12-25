use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, ArchiveError>;

#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("invalid archive path '{0}': {1}")]
    InvalidEntryPath(String, String),

    #[error("invalid ZIP64 archive: {0}")]
    CorruptArchive(String),

    #[error(
        "CRC-32 mismatch for entry '{entry}': expected {expected:#010x}, actual {actual:#010x}"
    )]
    CrcMismatch {
        entry: String,
        expected: u32,
        actual: u32,
    },

    #[error("SHA-256 mismatch for {target}: expected {expected}, actual {actual}")]
    Sha256Mismatch {
        target: String,
        expected: String,
        actual: String,
    },

    #[error("file '{path}' grew past 4 GiB zip32 descriptor limit while streaming")]
    FileGrewBeyondZip32Limit { path: PathBuf },

    #[error("segment sink failed: {0}")]
    SinkFailed(String),

    #[error("unsupported ZIP compression method {method} for entry '{entry}'")]
    UnsupportedCompression { entry: String, method: u16 },

    #[error("segment file missing: {0}")]
    MissingSegment(PathBuf),

    #[error("encryption/decryption error: {0}")]
    Crypto(String),

    #[error("operation cancelled by user")]
    Cancelled,
}
