use core_archive::crypto::ArchiveEncryptionMeta;
use core_archive::manifest::ArchiveManifest;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;

pub const CATALOG_FORMAT_VERSION: u32 = 1;

/// Serialize `Option<i64>` as a decimal string so JavaScript clients never truncate 64-bit
/// Telegram `access_hash` values beyond IEEE-754 `Number.MAX_SAFE_INTEGER` (2^53 - 1),
/// while still accepting legacy JSON integers when deserializing existing `catalog.json` files.
pub mod opt_i64_str {
    use super::*;

    pub fn serialize<S: Serializer>(val: &Option<i64>, s: S) -> Result<S::Ok, S::Error> {
        match val {
            Some(v) => s.serialize_str(&v.to_string()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum IntOrStr {
            Int(i64),
            Str(String),
        }
        let opt = Option::<IntOrStr>::deserialize(d)?;
        match opt {
            None => Ok(None),
            Some(IntOrStr::Int(v)) => Ok(Some(v)),
            Some(IntOrStr::Str(s)) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    Ok(None)
                } else {
                    trimmed
                        .parse::<i64>()
                        .map(Some)
                        .map_err(serde::de::Error::custom)
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultKind {
    TelegramSavedMessages,
    TelegramChannel,
    TelegramGroup,
    LocalSegments,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vault {
    pub id: String,
    pub name: String,
    pub kind: VaultKind,
    /// Telegram bot-API-compatible or raw peer ID when backed by Telegram.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "opt_i64_str")]
    pub access_hash: Option<i64>,
    /// Local storage directory for `LocalSegments` vaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_dir: Option<String>,
    /// Pinned message ID in Telegram holding the synced catalog snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_catalog_msg_id: Option<i32>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Folder,
    File,
    Zip64Backup,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSegment {
    pub index: u32,
    pub offset: u64,
    pub size: u64,
    pub sha256: String,
    pub file_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telegram_msg_id: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveNode {
    pub id: String,
    pub vault_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub name: String,
    pub kind: NodeKind,
    /// Original logical byte size (for backups: uncompressed total original files).
    pub size: u64,
    /// Stored byte size on Telegram/disk (compressed archive size or file size).
    pub stored_size: u64,
    pub mime_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default)]
    pub starred: bool,
    pub created_at: i64,
    pub modified_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed_at: Option<i64>,
    #[serde(default)]
    pub segments: Vec<RemoteSegment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_manifest: Option<ArchiveManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
}

fn default_codec_name() -> String {
    "auto".into()
}

fn default_deflate_level() -> u32 {
    4
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadCheckpoint {
    pub job_key: String,
    pub vault_id: String,
    pub archive_name: String,
    pub source_path: String,
    pub segment_size: usize,
    pub updated_at: i64,
    pub uploaded_segments: HashMap<u32, RemoteSegment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(default = "default_codec_name")]
    pub codec: String,
    #[serde(default = "default_deflate_level")]
    pub level: u32,
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encryption_meta: Option<ArchiveEncryptionMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase_verifier: Option<String>,
    #[serde(default)]
    pub total_source_bytes: u64,
    #[serde(default)]
    pub total_source_files: u64,
}

impl UploadCheckpoint {
    /// Whether this checkpoint is safely resumable (plain checkpoints always are; encrypted
    /// checkpoints require the original salt & nonce prefix stored in `encryption_meta`).
    pub fn is_encrypted_checkpoint(&self) -> bool {
        self.encrypted
            || self.encryption_meta.is_some()
            || self
                .uploaded_segments
                .values()
                .any(|s| s.file_name.ends_with(".enc"))
    }

    pub fn can_resume(&self) -> bool {
        !self.is_encrypted_checkpoint() || self.encryption_meta.is_some()
    }

    pub fn uploaded_bytes(&self) -> u64 {
        self.uploaded_segments.values().map(|s| s.size).sum()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StorageCategorySlice {
    /// One of: `photos`, `videos`, `audio`, `documents`, `archives`, `other`.
    pub id: String,
    pub count: u64,
    pub bytes: u64,
    pub percentage: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultStorageSummary {
    pub vault_id: String,
    pub name: String,
    pub kind: VaultKind,
    pub original_bytes: u64,
    pub stored_bytes: u64,
    pub file_count: u64,
    pub folder_count: u64,
    pub backup_count: u64,
    pub segment_count: u64,
    pub encrypted_count: u64,
    pub trashed_count: u64,
    pub trashed_bytes: u64,
    pub in_progress_bytes: u64,
    pub in_progress_segments: u64,
    pub in_progress_count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StorageOverview {
    pub active_vault_id: Option<String>,
    pub total_cloud_original_bytes: u64,
    pub total_cloud_stored_bytes: u64,
    pub total_in_progress_bytes: u64,
    pub total_in_progress_segments: u64,
    pub total_files: u64,
    pub total_folders: u64,
    pub total_backups: u64,
    pub total_segments: u64,
    pub total_encrypted: u64,
    pub total_trashed_count: u64,
    pub total_trashed_bytes: u64,
    pub categories: Vec<StorageCategorySlice>,
    pub vaults: Vec<VaultStorageSummary>,
    pub largest_items: Vec<DriveNode>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveStats {
    pub total_nodes: u64,
    pub folder_count: u64,
    pub file_count: u64,
    pub backup_count: u64,
    pub trashed_count: u64,
    pub original_bytes: u64,
    pub stored_bytes: u64,
    pub saved_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BreadcrumbItem {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub node: DriveNode,
    #[serde(default)]
    pub matched_entries: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogSnapshot {
    pub format_version: u32,
    pub updated_at: i64,
    pub vaults: Vec<Vault>,
    pub nodes: Vec<DriveNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub purged_node_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub purged_msg_ids: Vec<i32>,
}
