use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

use crate::crypto::ArchiveEncryptionMeta;
use crate::error::Result;

pub const MANIFEST_FORMAT_VERSION: u32 = 1;

/// Lightweight summary of a single entry inside a ZIP64 archive (for catalog search & preview).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveEntrySummary {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub compressed_size: u64,
    pub mtime: u64,
    pub ctime: u64,
}

/// Metadata for a single streamed archive segment (e.g., `.zip.001` or a Telegram document chunk).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentRecord {
    /// 1-based segment sequence number (`1`, `2`, `3`, ...).
    pub index: u32,
    /// Byte offset of this segment within the logical plaintext ZIP64 stream.
    pub offset: u64,
    /// Exact plaintext byte length of this segment.
    pub size: u64,
    /// Lowercase hex SHA-256 digest of this segment's plaintext bytes.
    pub sha256: String,
    /// Optional storage target (e.g., relative filename `"backup.zip.001"` or Telegram message/file ID).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Optional Telegram message ID when uploaded to a Telegram vault.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telegram_msg_id: Option<i32>,
}

/// Persistent JSON manifest describing a segmented StreamVault ZIP64 archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveManifest {
    pub format_version: u32,
    pub archive_name: String,
    pub segment_size_limit: usize,
    pub total_archive_bytes: u64,
    pub total_archive_sha256: String,
    pub file_count: u64,
    pub dir_count: u64,
    pub skipped_count: u64,
    pub original_bytes: u64,
    pub compressed_payload_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encryption: Option<ArchiveEncryptionMeta>,
    pub segments: Vec<SegmentRecord>,
}

impl ArchiveManifest {
    pub fn save_to_file(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)?;
        Ok(())
    }

    pub fn load_from_file(path: &Path) -> Result<Self> {
        let content = fs::read_to_string(path)?;
        let manifest: Self = serde_json::from_str(&content)?;
        Ok(manifest)
    }
}

/// Encode raw bytes as lowercase hexadecimal string without extra crate dependencies.
pub fn to_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}
