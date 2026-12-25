//! Bidirectional storage & index interoperability codecs for:
//! 1. **Mahmud0808/TeleDrive** (`td1:` JSON per-message captions — `RemoteFileManifest`)
//! 2. **senapati484/teledrive** (`teledrive_index gz:<base64>` gzipped JSON index messages)
//!
//! Because Mahmud's TeleDrive stores metadata inside *media message captions* while
//! Senapati's TeleDrive stores the file tree inside *pinned/channel text messages*,
//! both protocols coexist peacefully inside the same Telegram channel with zero conflicts.

use base64::engine::general_purpose::STANDARD as BASE64_STD;
use base64::Engine;
use core_catalog::models::{DriveNode, NodeKind};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};

pub const MAHMUD_CAPTION_PREFIX: &str = "td1:";
pub const SENAPATI_INDEX_GZ_PREFIX: &str = "teledrive_index gz:";
pub const SENAPATI_INDEX_VERSION: u32 = 3;
pub const SENAPATI_CHUNK_TEXT_TARGET: usize = 3850;
pub const SENAPATI_CHUNK_FILE_CAP: usize = 55;

// ============================================================================
// 1. Mahmud0808/TeleDrive `td1:` RemoteFileManifest Codec
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MahmudFileManifest {
    #[serde(rename = "v", default = "default_mahmud_ver")]
    pub version: u32,
    #[serde(rename = "id")]
    pub file_id: String,
    #[serde(rename = "n")]
    pub name: String,
    #[serde(rename = "p", default)]
    pub folder_path: String,
    #[serde(rename = "fid", default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    #[serde(rename = "m", default = "default_mime")]
    pub mime_type: String,
    #[serde(rename = "s", default)]
    pub size_bytes: i64,
    #[serde(rename = "h", default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    #[serde(rename = "hd", default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(rename = "ar", default, skip_serializing_if = "is_false")]
    pub archived: bool,
    #[serde(rename = "fv", default, skip_serializing_if = "is_false")]
    pub favorite: bool,
    #[serde(rename = "tr", default, skip_serializing_if = "Option::is_none")]
    pub trashed_at: Option<i64>,
    #[serde(rename = "e", default, skip_serializing_if = "is_false")]
    pub encrypted: bool,
    #[serde(rename = "ct", default)]
    pub created_at: i64,
    #[serde(rename = "mt", default)]
    pub modified_at: i64,
    #[serde(rename = "pc", default, skip_serializing_if = "is_zero_u32")]
    pub part_count: u32,
    #[serde(rename = "pi", default, skip_serializing_if = "is_zero_u32")]
    pub part_index: u32,
    #[serde(rename = "po", default, skip_serializing_if = "is_zero_i64")]
    pub part_offset: i64,
    #[serde(rename = "ps", default, skip_serializing_if = "is_zero_i64")]
    pub part_size: i64,
}

fn default_mahmud_ver() -> u32 {
    1
}
fn default_mime() -> String {
    "application/octet-stream".into()
}
fn is_false(v: &bool) -> bool {
    !*v
}
fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}
fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

/// Encode a `Mahmud0808/TeleDrive`-compatible `td1:{...}` Telegram caption (<= 1024 chars).
pub fn encode_mahmud_caption(manifest: &MahmudFileManifest) -> String {
    let mut m = manifest.clone();
    m.folder_path = normalize_mahmud_folder_path(&m.folder_path);
    let json = serde_json::to_string(&m).unwrap_or_default();
    let caption = format!("{MAHMUD_CAPTION_PREFIX}{json}");
    if caption.len() <= 1024 {
        return caption;
    }
    // Trim optional hash if needed to guarantee compliance with Telegram's 1024-char caption limit
    m.content_hash = None;
    let compact = serde_json::to_string(&m).unwrap_or_default();
    let fallback = format!("{MAHMUD_CAPTION_PREFIX}{compact}");
    if fallback.len() <= 1024 {
        fallback
    } else {
        m.folder_path.clear();
        format!(
            "{MAHMUD_CAPTION_PREFIX}{}",
            serde_json::to_string(&m).unwrap_or_default()
        )
    }
}

/// Parse a `Mahmud0808/TeleDrive` `td1:{...}` caption back into structured metadata.
pub fn decode_mahmud_caption(caption: &str) -> Option<MahmudFileManifest> {
    let trimmed = caption.trim();
    let payload = trimmed.strip_prefix(MAHMUD_CAPTION_PREFIX)?;
    let mut parsed: MahmudFileManifest = serde_json::from_str(payload).ok()?;
    parsed.folder_path = normalize_mahmud_folder_path(&parsed.folder_path);
    Some(parsed)
}

/// Mahmud0808/TeleDrive stores folder paths without leading/trailing slashes (`""` or `"Photos/2025"`).
pub fn normalize_mahmud_folder_path(raw: &str) -> String {
    raw.replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect::<Vec<_>>()
        .join("/")
}

/// Convert Unix seconds to milliseconds (or preserve if already milliseconds).
pub fn to_epoch_ms(ts: i64) -> i64 {
    if ts > 1_000_000_000_000 {
        ts
    } else {
        ts.saturating_mul(1000)
    }
}

/// Convert epoch milliseconds (or seconds) into Unix seconds.
pub fn to_epoch_secs(ts: i64) -> i64 {
    if ts > 1_000_000_000_000 {
        ts / 1000
    } else {
        ts
    }
}

// ============================================================================
// 2. senapati484/teledrive `teledrive_index gz:` Index Codec
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SenapatiSegment {
    pub message_id: i32,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SenapatiTeleFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub folder_path: String,
    pub message_id: i32,
    pub channel_id: String,
    pub uploaded_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<Vec<SenapatiSegment>>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub starred: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub trashed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SenapatiIndexChunk {
    #[serde(rename = "teledrive_index")]
    pub teledrive_index: bool,
    #[serde(default = "default_senapati_ver")]
    pub version: u32,
    pub chunk_index: usize,
    pub total_chunks: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunk_msg_ids: Option<Vec<i32>>,
    #[serde(default)]
    pub files: Vec<SenapatiTeleFile>,
}

fn default_senapati_ver() -> u32 {
    SENAPATI_INDEX_VERSION
}

/// Senapati TeleDrive uses `"/"` for root and `"/Folder/Sub"` for nested folders.
pub fn normalize_senapati_folder_path(raw: &str) -> String {
    let joined = normalize_mahmud_folder_path(raw);
    if joined.is_empty() {
        "/".into()
    } else {
        format!("/{joined}")
    }
}

pub fn is_senapati_folder_mime(mime: &str) -> bool {
    mime == "inode/directory" || mime == "application/x-directory"
}

/// Compress a `SenapatiIndexChunk` into the exact `"teledrive_index gz:<base64>"` wire format
/// readable directly by `senapati484/teledrive`.
pub fn encode_senapati_chunk(chunk: &SenapatiIndexChunk) -> std::io::Result<String> {
    let json = serde_json::to_vec(chunk).map_err(std::io::Error::other)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&json)?;
    let compressed = encoder.finish()?;
    Ok(format!(
        "{SENAPATI_INDEX_GZ_PREFIX}{}",
        BASE64_STD.encode(compressed)
    ))
}

/// Decode either `"teledrive_index gz:<base64>"` or plain JSON `{"teledrive_index": true, ...}`.
pub fn decode_senapati_index_message(text: &str) -> Option<SenapatiIndexChunk> {
    let trimmed = text.trim();
    if !trimmed.contains("teledrive_index") {
        return None;
    }
    let parsed: SenapatiIndexChunk =
        if let Some(b64) = trimmed.strip_prefix(SENAPATI_INDEX_GZ_PREFIX) {
            let compressed = BASE64_STD.decode(b64.trim()).ok()?;
            let mut decoder = GzDecoder::new(&compressed[..]);
            let mut json_str = String::new();
            decoder.read_to_string(&mut json_str).ok()?;
            serde_json::from_str(&json_str).ok()?
        } else {
            serde_json::from_str(trimmed).ok()?
        };

    if !parsed.teledrive_index
        || parsed.total_chunks == 0
        || parsed.chunk_index >= parsed.total_chunks
    {
        return None;
    }
    Some(parsed)
}

/// Build the parent folder path string for every DriveNode inside a vault.
pub fn resolve_node_folder_paths(nodes: &[DriveNode]) -> HashMap<String, String> {
    let by_id: HashMap<&str, &DriveNode> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut out = HashMap::with_capacity(nodes.len());

    for node in nodes {
        let mut parts = Vec::new();
        let mut cur = node.parent_id.as_deref();
        let mut depth = 0usize;
        while let Some(pid) = cur {
            if depth > 64 {
                break;
            }
            depth += 1;
            let Some(parent) = by_id.get(pid) else {
                break;
            };
            parts.push(parent.name.as_str());
            cur = parent.parent_id.as_deref();
        }
        parts.reverse();
        out.insert(node.id.clone(), parts.join("/"));
    }
    out
}

/// Convert a vault's `DriveNode` list into `senapati484/teledrive`-compatible `SenapatiTeleFile`
/// records, then pack them into gzipped message payloads that fit safely under Telegram's
/// 4096-character limit.
pub fn build_senapati_index_payloads(
    channel_peer_id: i64,
    nodes: &[DriveNode],
    saved_at_ms: i64,
) -> std::io::Result<Vec<SenapatiIndexChunk>> {
    let channel_id = channel_peer_id.to_string();
    let folder_paths = resolve_node_folder_paths(nodes);

    let mut entries = Vec::new();
    for node in nodes {
        // Never leak Zero-Knowledge E2EE filenames or trashed items into plaintext Telegram indexes
        if node.encrypted || node.trashed_at.is_some() {
            continue;
        }
        let parent_rel = folder_paths.get(&node.id).map(String::as_str).unwrap_or("");
        let senapati_parent = normalize_senapati_folder_path(parent_rel);

        match node.kind {
            NodeKind::Folder => {
                entries.push(SenapatiTeleFile {
                    id: node.id.clone(),
                    name: node.name.clone(),
                    size: 0,
                    mime: "inode/directory".into(),
                    folder_path: senapati_parent,
                    message_id: 0,
                    channel_id: channel_id.clone(),
                    uploaded_at: to_epoch_ms(node.created_at),
                    hash: None,
                    segments: None,
                    starred: node.starred,
                    trashed: node.trashed_at.is_some(),
                    archived: false,
                });
            }
            NodeKind::File | NodeKind::Zip64Backup => {
                let tg_segs: Vec<SenapatiSegment> = node
                    .segments
                    .iter()
                    .filter_map(|s| {
                        s.telegram_msg_id.map(|mid| SenapatiSegment {
                            message_id: mid,
                            size: s.size,
                        })
                    })
                    .collect();
                let Some(first_msg) = tg_segs.first().map(|s| s.message_id) else {
                    continue;
                };
                let segments = if tg_segs.len() > 1 {
                    Some(tg_segs)
                } else {
                    None
                };
                entries.push(SenapatiTeleFile {
                    id: node.id.clone(),
                    name: node.name.clone(),
                    size: node.stored_size.max(node.size),
                    mime: node.mime_type.clone(),
                    folder_path: senapati_parent,
                    message_id: first_msg,
                    channel_id: channel_id.clone(),
                    uploaded_at: to_epoch_ms(node.modified_at),
                    hash: node.sha256.clone(),
                    segments,
                    starred: node.starred,
                    trashed: node.trashed_at.is_some(),
                    archived: false,
                });
            }
        }
    }

    if entries.is_empty() {
        return Ok(vec![SenapatiIndexChunk {
            teledrive_index: true,
            version: SENAPATI_INDEX_VERSION,
            chunk_index: 0,
            total_chunks: 1,
            saved_at: Some(saved_at_ms),
            chunk_msg_ids: Some(Vec::new()),
            files: Vec::new(),
        }]);
    }

    // Dynamically pack entries so every gzipped Telegram message stays strictly <= 3850 chars.
    let mut batches: Vec<Vec<SenapatiTeleFile>> = Vec::new();
    let mut current: Vec<SenapatiTeleFile> = Vec::new();

    for file in entries {
        current.push(file);
        if current.len() >= SENAPATI_CHUNK_FILE_CAP {
            batches.push(std::mem::take(&mut current));
            continue;
        }
        let probe = SenapatiIndexChunk {
            teledrive_index: true,
            version: SENAPATI_INDEX_VERSION,
            chunk_index: 0,
            total_chunks: 1,
            saved_at: Some(saved_at_ms),
            chunk_msg_ids: None,
            files: current.clone(),
        };
        if encode_senapati_chunk(&probe)?.len() > SENAPATI_CHUNK_TEXT_TARGET && current.len() > 1 {
            let overflow = current.pop().unwrap();
            batches.push(std::mem::take(&mut current));
            current.push(overflow);
        }
    }
    if !current.is_empty() {
        batches.push(current);
    }

    let total = batches.len();
    let chunks = batches
        .into_iter()
        .enumerate()
        .map(|(idx, files)| SenapatiIndexChunk {
            teledrive_index: true,
            version: SENAPATI_INDEX_VERSION,
            chunk_index: idx,
            total_chunks: total,
            saved_at: Some(saved_at_ms),
            chunk_msg_ids: if idx == 0 { Some(Vec::new()) } else { None },
            files,
        })
        .collect();
    Ok(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_catalog::models::RemoteSegment;

    #[test]
    fn mahmud_td1_caption_roundtrip() {
        let m = MahmudFileManifest {
            version: 1,
            file_id: "file-uuid-123".into(),
            name: "Ảnh Đà Lạt.jpg".into(),
            folder_path: "/Photos/2025/".into(),
            folder_id: None,
            mime_type: "image/jpeg".into(),
            size_bytes: 1_234_567,
            content_hash: Some("deadbeef".into()),
            hidden: false,
            archived: false,
            favorite: true,
            trashed_at: None,
            encrypted: false,
            created_at: 1_734_000_000_000,
            modified_at: 1_734_000_123_000,
            part_count: 0,
            part_index: 0,
            part_offset: 0,
            part_size: 0,
        };
        let encoded = encode_mahmud_caption(&m);
        assert!(encoded.starts_with("td1:{"));
        assert!(encoded.len() <= 1024);

        let decoded = decode_mahmud_caption(&encoded).expect("decode td1");
        assert_eq!(decoded.file_id, "file-uuid-123");
        assert_eq!(decoded.name, "Ảnh Đà Lạt.jpg");
        assert_eq!(decoded.folder_path, "Photos/2025");
        assert!(decoded.favorite);
        assert_eq!(decoded.size_bytes, 1_234_567);
    }

    #[test]
    fn senapati_gz_index_roundtrip() {
        let folder = DriveNode {
            id: "fld-1".into(),
            vault_id: "v1".into(),
            parent_id: None,
            name: "Documents".into(),
            kind: NodeKind::Folder,
            size: 0,
            stored_size: 0,
            mime_type: "inode/directory".into(),
            sha256: None,
            encrypted: false,
            starred: false,
            created_at: 1_734_000_000,
            modified_at: 1_734_000_000,
            trashed_at: None,
            segments: Vec::new(),
            archive_manifest: None,
            source_path: None,
        };
        let file = DriveNode {
            id: "f-1".into(),
            vault_id: "v1".into(),
            parent_id: Some("fld-1".into()),
            name: "report.pdf".into(),
            kind: NodeKind::File,
            size: 98765,
            stored_size: 98765,
            mime_type: "application/pdf".into(),
            sha256: Some("abc123".into()),
            encrypted: false,
            starred: true,
            created_at: 1_734_000_100,
            modified_at: 1_734_000_200,
            trashed_at: None,
            segments: vec![RemoteSegment {
                index: 1,
                offset: 0,
                size: 98765,
                sha256: "abc123".into(),
                file_name: "report.pdf".into(),
                telegram_msg_id: Some(77),
                local_path: None,
            }],
            archive_manifest: None,
            source_path: None,
        };

        let chunks =
            build_senapati_index_payloads(-1001234567890, &[folder, file], 1_734_000_500_000)
                .expect("build chunks");
        assert_eq!(chunks.len(), 1);

        let encoded = encode_senapati_chunk(&chunks[0]).expect("encode gz");
        assert!(encoded.starts_with(SENAPATI_INDEX_GZ_PREFIX));
        assert!(encoded.len() < 4096);

        let decoded = decode_senapati_index_message(&encoded).expect("decode gz");
        assert!(decoded.teledrive_index);
        assert_eq!(decoded.files.len(), 2);
        let pdf = decoded
            .files
            .iter()
            .find(|f| f.name == "report.pdf")
            .unwrap();
        assert_eq!(pdf.folder_path, "/Documents");
        assert_eq!(pdf.message_id, 77);
        assert!(pdf.starred);
    }
}
