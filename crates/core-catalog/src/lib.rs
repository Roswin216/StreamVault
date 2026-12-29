pub mod models;
pub mod search;

use core_archive::manifest::ArchiveEntrySummary;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use models::{
    BreadcrumbItem, CatalogSnapshot, DriveNode, DriveStats, NodeKind, RemoteSegment, SearchHit,
    StorageCategorySlice, StorageOverview, UploadCheckpoint, Vault, VaultKind, VaultStorageSummary,
    CATALOG_FORMAT_VERSION,
};
use search::{matches_all_tokens, tokenize_query};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, CatalogError>;

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("vault not found: {0}")]
    VaultNotFound(String),

    #[error("node not found: {0}")]
    NodeNotFound(String),

    #[error("invalid operation: {0}")]
    InvalidOperation(String),
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedCatalog {
    format_version: u32,
    updated_at: i64,
    vaults: Vec<Vault>,
    nodes: Vec<DriveNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    purged_node_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    purged_msg_ids: Vec<i32>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedCheckpoints {
    checkpoints: HashMap<String, UploadCheckpoint>,
}

struct CatalogState {
    vaults: HashMap<String, Vault>,
    nodes: HashMap<String, DriveNode>,
    checkpoints: HashMap<String, UploadCheckpoint>,
    purged_node_ids: HashSet<String>,
    purged_msg_ids: HashSet<i32>,
    updated_at: i64,
}

/// Thread-safe persistent catalog for StreamVault virtual drives, ZIP64 archive indexes,
/// and crash-proof resumable upload checkpoints.
#[derive(Clone)]
pub struct CatalogStore {
    data_dir: PathBuf,
    state: Arc<RwLock<CatalogState>>,
}

impl CatalogStore {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self> {
        let data_dir = data_dir.as_ref().to_path_buf();
        fs::create_dir_all(&data_dir)?;
        fs::create_dir_all(data_dir.join("entries"))?;

        let catalog_path = data_dir.join("catalog.json");
        let checkpoint_path = data_dir.join("checkpoints.json");

        let persisted: PersistedCatalog = if catalog_path.exists() {
            let text = fs::read_to_string(&catalog_path)?;
            serde_json::from_str(&text)?
        } else {
            PersistedCatalog {
                format_version: CATALOG_FORMAT_VERSION,
                updated_at: unix_now(),
                vaults: Vec::new(),
                nodes: Vec::new(),
                purged_node_ids: Vec::new(),
                purged_msg_ids: Vec::new(),
            }
        };

        let cp: PersistedCheckpoints = if checkpoint_path.exists() {
            let text = fs::read_to_string(&checkpoint_path)?;
            serde_json::from_str(&text).unwrap_or_default()
        } else {
            PersistedCheckpoints::default()
        };

        let mut vaults: HashMap<String, Vault> = persisted
            .vaults
            .into_iter()
            .map(|v| (v.id.clone(), v))
            .collect();
        let nodes: HashMap<String, DriveNode> = persisted
            .nodes
            .into_iter()
            .map(|n| (n.id.clone(), n))
            .collect();

        let mut needs_initial_save = false;
        if vaults.is_empty() {
            let default_local = data_dir.join("local_vault");
            fs::create_dir_all(&default_local)?;
            let v = Vault {
                id: "local-default".into(),
                name: "Local Vault (Offline)".into(),
                kind: VaultKind::LocalSegments,
                peer_id: None,
                access_hash: None,
                local_dir: Some(default_local.to_string_lossy().into_owned()),
                pinned_catalog_msg_id: None,
                created_at: unix_now(),
            };
            vaults.insert(v.id.clone(), v);
            needs_initial_save = true;
        }

        let purged_node_ids: HashSet<String> = persisted.purged_node_ids.into_iter().collect();
        let purged_msg_ids: HashSet<i32> = persisted.purged_msg_ids.into_iter().collect();

        let store = Self {
            data_dir,
            state: Arc::new(RwLock::new(CatalogState {
                vaults,
                nodes,
                checkpoints: cp.checkpoints,
                purged_node_ids,
                purged_msg_ids,
                updated_at: persisted.updated_at,
            })),
        };
        if needs_initial_save {
            store.flush_catalog()?;
        }
        Ok(store)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn flush_catalog(&self) -> Result<()> {
        let guard = self.state.read().expect("catalog lock");
        let persisted = PersistedCatalog {
            format_version: CATALOG_FORMAT_VERSION,
            updated_at: guard.updated_at,
            vaults: guard.vaults.values().cloned().collect(),
            nodes: guard.nodes.values().cloned().collect(),
            purged_node_ids: guard.purged_node_ids.iter().cloned().collect(),
            purged_msg_ids: guard.purged_msg_ids.iter().copied().collect(),
        };
        drop(guard);
        atomic_write_json(&self.data_dir.join("catalog.json"), &persisted)
    }

    fn flush_checkpoints(&self) -> Result<()> {
        let guard = self.state.read().expect("catalog lock");
        let cp = PersistedCheckpoints {
            checkpoints: guard.checkpoints.clone(),
        };
        drop(guard);
        atomic_write_json(&self.data_dir.join("checkpoints.json"), &cp)
    }

    // ---------- Vault operations ----------

    pub fn list_vaults(&self) -> Vec<Vault> {
        let guard = self.state.read().expect("catalog lock");
        let mut list: Vec<Vault> = guard.vaults.values().cloned().collect();
        list.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.name.cmp(&b.name)));
        list
    }

    pub fn get_vault(&self, vault_id: &str) -> Result<Vault> {
        let guard = self.state.read().expect("catalog lock");
        guard
            .vaults
            .get(vault_id)
            .cloned()
            .ok_or_else(|| CatalogError::VaultNotFound(vault_id.to_string()))
    }

    pub fn upsert_vault(&self, vault: Vault) -> Result<Vault> {
        {
            let mut guard = self.state.write().expect("catalog lock");
            guard.vaults.insert(vault.id.clone(), vault.clone());
            guard.updated_at = unix_now();
        }
        self.flush_catalog()?;
        Ok(vault)
    }

    pub fn delete_vault(&self, vault_id: &str) -> Result<()> {
        {
            let mut guard = self.state.write().expect("catalog lock");
            if guard.vaults.remove(vault_id).is_none() {
                return Err(CatalogError::VaultNotFound(vault_id.to_string()));
            }
            guard.nodes.retain(|_, n| n.vault_id != vault_id);
            guard.updated_at = unix_now();
        }
        self.flush_catalog()?;
        Ok(())
    }

    // ---------- Drive Node operations ----------

    pub fn create_folder(
        &self,
        vault_id: &str,
        parent_id: Option<String>,
        name: impl Into<String>,
    ) -> Result<DriveNode> {
        let name = name.into().trim().to_string();
        if name.is_empty() {
            return Err(CatalogError::InvalidOperation(
                "folder name cannot be empty".into(),
            ));
        }

        let now = unix_now();
        let node = DriveNode {
            id: Uuid::new_v4().to_string(),
            vault_id: vault_id.to_string(),
            parent_id,
            name,
            kind: NodeKind::Folder,
            size: 0,
            stored_size: 0,
            mime_type: "inode/directory".into(),
            sha256: None,
            encrypted: false,
            starred: false,
            created_at: now,
            modified_at: now,
            trashed_at: None,
            segments: Vec::new(),
            archive_manifest: None,
            source_path: None,
        };

        {
            let mut guard = self.state.write().expect("catalog lock");
            if !guard.vaults.contains_key(vault_id) {
                return Err(CatalogError::VaultNotFound(vault_id.to_string()));
            }
            if let Some(pid) = node.parent_id.as_deref() {
                let parent = guard
                    .nodes
                    .get(pid)
                    .ok_or_else(|| CatalogError::NodeNotFound(pid.to_string()))?;
                if parent.kind != NodeKind::Folder || parent.vault_id != vault_id {
                    return Err(CatalogError::InvalidOperation(
                        "parent must be a folder in the same vault".into(),
                    ));
                }
            }
            guard.nodes.insert(node.id.clone(), node.clone());
            guard.updated_at = now;
        }
        self.flush_catalog()?;
        Ok(node)
    }

    pub fn list_all_nodes_in_vault(&self, vault_id: &str) -> Vec<DriveNode> {
        let guard = self.state.read().expect("catalog lock");
        guard
            .nodes
            .values()
            .filter(|n| n.vault_id == vault_id)
            .cloned()
            .collect()
    }

    /// Return the relative folder path (e.g. `"Photos/2025"`, or `""` for root) of `parent_id`.
    pub fn folder_path_of(&self, parent_id: Option<&str>) -> String {
        let Some(pid) = parent_id else {
            return String::new();
        };
        let crumbs = self.breadcrumbs(pid);
        crumbs
            .into_iter()
            .map(|c| c.name)
            .collect::<Vec<_>>()
            .join("/")
    }

    /// Idempotently ensure every folder component in `rel_path` (e.g. `"Photos/2025/Trips"`)
    /// exists under `base_parent_id` inside `vault_id`, returning the deepest folder's node ID.
    pub fn ensure_folder_path(
        &self,
        vault_id: &str,
        base_parent_id: Option<&str>,
        rel_path: &str,
    ) -> Result<Option<String>> {
        let mut current_parent: Option<String> = base_parent_id.map(ToString::to_string);
        let normalized = rel_path.replace('\\', "/");
        let parts: Vec<&str> = normalized
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .collect();

        for part in parts {
            let existing = {
                let guard = self.state.read().expect("catalog lock");
                guard
                    .nodes
                    .values()
                    .find(|n| {
                        n.vault_id == vault_id
                            && n.kind == NodeKind::Folder
                            && n.trashed_at.is_none()
                            && n.parent_id == current_parent
                            && n.name.eq_ignore_ascii_case(part)
                    })
                    .map(|n| n.id.clone())
            };
            if let Some(id) = existing {
                current_parent = Some(id);
            } else {
                let created = self.create_folder(vault_id, current_parent.clone(), part)?;
                current_parent = Some(created.id);
            }
        }
        Ok(current_parent)
    }

    /// Permanently delete all trashed nodes inside `vault_id`, returning any remote Telegram
    /// message IDs belonging to deleted files/backups.
    pub fn empty_trash(&self, vault_id: &str) -> Result<Vec<i32>> {
        let trashed_ids: Vec<String> = {
            let guard = self.state.read().expect("catalog lock");
            guard
                .nodes
                .values()
                .filter(|n| n.vault_id == vault_id && n.trashed_at.is_some())
                .map(|n| n.id.clone())
                .collect()
        };
        let mut msg_ids = Vec::new();
        for id in trashed_ids {
            if let Ok(mut ids) = self.delete_node_permanently(&id) {
                msg_ids.append(&mut ids);
            }
        }
        Ok(msg_ids)
    }

    pub fn upsert_node(&self, node: DriveNode) -> Result<DriveNode> {
        {
            let mut guard = self.state.write().expect("catalog lock");
            if !guard.vaults.contains_key(&node.vault_id) {
                return Err(CatalogError::VaultNotFound(node.vault_id.clone()));
            }
            guard.nodes.insert(node.id.clone(), node.clone());
            guard.updated_at = unix_now();
        }
        self.flush_catalog()?;
        Ok(node)
    }

    pub fn get_node(&self, node_id: &str) -> Result<DriveNode> {
        let guard = self.state.read().expect("catalog lock");
        guard
            .nodes
            .get(node_id)
            .cloned()
            .ok_or_else(|| CatalogError::NodeNotFound(node_id.to_string()))
    }

    pub fn rename_node(&self, node_id: &str, new_name: &str) -> Result<DriveNode> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(CatalogError::InvalidOperation(
                "name cannot be empty".into(),
            ));
        }
        let updated = {
            let mut guard = self.state.write().expect("catalog lock");
            let now = unix_now();
            let node = guard
                .nodes
                .get_mut(node_id)
                .ok_or_else(|| CatalogError::NodeNotFound(node_id.to_string()))?;
            node.name = trimmed.to_string();
            node.modified_at = now;
            let cloned = node.clone();
            guard.updated_at = now;
            cloned
        };
        self.flush_catalog()?;
        Ok(updated)
    }

    /// Move a file, backup, or folder into `new_parent_id` (Google Drive drag-and-drop).
    /// Prevents moving a folder into itself or any of its own descendants.
    pub fn move_node(&self, node_id: &str, new_parent_id: Option<String>) -> Result<DriveNode> {
        let updated = {
            let mut guard = self.state.write().expect("catalog lock");
            let target = guard
                .nodes
                .get(node_id)
                .cloned()
                .ok_or_else(|| CatalogError::NodeNotFound(node_id.to_string()))?;

            if let Some(pid) = new_parent_id.as_deref() {
                if pid == node_id {
                    return Err(CatalogError::InvalidOperation(
                        "cannot move a folder into itself".into(),
                    ));
                }
                let parent = guard
                    .nodes
                    .get(pid)
                    .ok_or_else(|| CatalogError::NodeNotFound(pid.to_string()))?;
                if parent.kind != NodeKind::Folder {
                    return Err(CatalogError::InvalidOperation(
                        "destination must be a folder".into(),
                    ));
                }
                if parent.vault_id != target.vault_id {
                    return Err(CatalogError::InvalidOperation(
                        "cannot move nodes across different vaults".into(),
                    ));
                }

                // Cycle check: walk ancestors of new_parent_id up to root.
                let mut cursor = parent.parent_id.as_deref();
                let mut visited = HashSet::new();
                while let Some(anc_id) = cursor {
                    if anc_id == node_id || !visited.insert(anc_id.to_string()) {
                        return Err(CatalogError::InvalidOperation(
                            "cannot move a folder inside its own descendant".into(),
                        ));
                    }
                    cursor = guard.nodes.get(anc_id).and_then(|n| n.parent_id.as_deref());
                }
            }

            let now = unix_now();
            let node = guard.nodes.get_mut(node_id).unwrap();
            node.parent_id = new_parent_id;
            node.modified_at = now;
            let cloned = node.clone();
            guard.updated_at = now;
            cloned
        };
        self.flush_catalog()?;
        Ok(updated)
    }

    pub fn set_starred(&self, node_id: &str, starred: bool) -> Result<DriveNode> {
        let updated = {
            let mut guard = self.state.write().expect("catalog lock");
            let now = unix_now();
            let node = guard
                .nodes
                .get_mut(node_id)
                .ok_or_else(|| CatalogError::NodeNotFound(node_id.to_string()))?;
            node.starred = starred;
            node.modified_at = now;
            let cloned = node.clone();
            guard.updated_at = now;
            cloned
        };
        self.flush_catalog()?;
        Ok(updated)
    }

    pub fn trash_node(&self, node_id: &str) -> Result<DriveNode> {
        let updated = {
            let mut guard = self.state.write().expect("catalog lock");
            let now = unix_now();
            let node = guard
                .nodes
                .get_mut(node_id)
                .ok_or_else(|| CatalogError::NodeNotFound(node_id.to_string()))?;
            node.trashed_at = Some(now);
            node.modified_at = now;
            let cloned = node.clone();
            guard.updated_at = now;
            cloned
        };
        self.flush_catalog()?;
        Ok(updated)
    }

    pub fn restore_node(&self, node_id: &str) -> Result<DriveNode> {
        let updated = {
            let mut guard = self.state.write().expect("catalog lock");
            let now = unix_now();
            let parent_trashed_or_missing = {
                let node = guard
                    .nodes
                    .get(node_id)
                    .ok_or_else(|| CatalogError::NodeNotFound(node_id.to_string()))?;
                node.parent_id
                    .as_deref()
                    .is_some_and(|pid| guard.nodes.get(pid).is_none_or(|p| p.trashed_at.is_some()))
            };
            let node = guard.nodes.get_mut(node_id).unwrap();
            node.trashed_at = None;
            if parent_trashed_or_missing {
                node.parent_id = None;
            }
            node.modified_at = now;
            let cloned = node.clone();
            guard.updated_at = now;
            cloned
        };
        self.flush_catalog()?;
        Ok(updated)
    }

    /// Permanently delete a node (and its subtree if folder).
    /// Returns all Telegram message IDs belonging to removed nodes so callers can purge them remotely.
    pub fn delete_node_permanently(&self, node_id: &str) -> Result<Vec<i32>> {
        let (removed_ids, tg_msg_ids) = {
            let mut guard = self.state.write().expect("catalog lock");
            if !guard.nodes.contains_key(node_id) {
                return Err(CatalogError::NodeNotFound(node_id.to_string()));
            }
            let mut to_remove = vec![node_id.to_string()];
            let mut idx = 0;
            while idx < to_remove.len() {
                let current = to_remove[idx].clone();
                for (id, n) in &guard.nodes {
                    if n.parent_id.as_deref() == Some(current.as_str()) {
                        to_remove.push(id.clone());
                    }
                }
                idx += 1;
            }

            let mut msg_ids = Vec::new();
            for id in &to_remove {
                guard.purged_node_ids.insert(id.clone());
                if let Some(removed) = guard.nodes.remove(id) {
                    for seg in removed.segments {
                        if let Some(mid) = seg.telegram_msg_id {
                            msg_ids.push(mid);
                            guard.purged_msg_ids.insert(mid);
                        }
                    }
                }
            }
            guard.updated_at = unix_now();
            (to_remove, msg_ids)
        };

        for id in removed_ids {
            let _ = fs::remove_file(self.entries_path(&id));
        }
        self.flush_catalog()?;
        Ok(tg_msg_ids)
    }

    pub fn is_node_purged(&self, node_id: &str) -> bool {
        let guard = self.state.read().expect("catalog lock");
        guard.purged_node_ids.contains(node_id)
    }

    pub fn is_msg_purged(&self, msg_id: i32) -> bool {
        let guard = self.state.read().expect("catalog lock");
        guard.purged_msg_ids.contains(&msg_id)
    }

    // ---------- Queries & Views ----------

    pub fn list_children(&self, vault_id: &str, parent_id: Option<&str>) -> Vec<DriveNode> {
        let guard = self.state.read().expect("catalog lock");
        let mut list: Vec<DriveNode> = guard
            .nodes
            .values()
            .filter(|n| {
                n.vault_id == vault_id
                    && n.trashed_at.is_none()
                    && n.parent_id.as_deref() == parent_id
            })
            .cloned()
            .collect();
        sort_drive_nodes(&mut list);
        list
    }

    pub fn list_backups(&self, vault_id: &str) -> Vec<DriveNode> {
        let guard = self.state.read().expect("catalog lock");
        let mut list: Vec<DriveNode> = guard
            .nodes
            .values()
            .filter(|n| {
                n.vault_id == vault_id && n.trashed_at.is_none() && n.kind == NodeKind::Zip64Backup
            })
            .cloned()
            .collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.modified_at));
        list
    }

    pub fn list_starred(&self, vault_id: &str) -> Vec<DriveNode> {
        let guard = self.state.read().expect("catalog lock");
        let mut list: Vec<DriveNode> = guard
            .nodes
            .values()
            .filter(|n| n.vault_id == vault_id && n.trashed_at.is_none() && n.starred)
            .cloned()
            .collect();
        sort_drive_nodes(&mut list);
        list
    }

    pub fn list_recent(&self, vault_id: &str, limit: usize) -> Vec<DriveNode> {
        let guard = self.state.read().expect("catalog lock");
        let mut list: Vec<DriveNode> = guard
            .nodes
            .values()
            .filter(|n| {
                n.vault_id == vault_id && n.trashed_at.is_none() && n.kind != NodeKind::Folder
            })
            .cloned()
            .collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.modified_at));
        list.truncate(limit);
        list
    }

    pub fn list_trashed(&self, vault_id: &str) -> Vec<DriveNode> {
        let guard = self.state.read().expect("catalog lock");
        let mut list: Vec<DriveNode> = guard
            .nodes
            .values()
            .filter(|n| n.vault_id == vault_id && n.trashed_at.is_some())
            .cloned()
            .collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.trashed_at));
        list
    }

    pub fn breadcrumbs(&self, node_id: &str) -> Vec<BreadcrumbItem> {
        let guard = self.state.read().expect("catalog lock");
        let mut trail = Vec::new();
        let mut cursor = Some(node_id);
        let mut seen = HashSet::new();
        while let Some(id) = cursor {
            if !seen.insert(id.to_string()) {
                break;
            }
            let Some(n) = guard.nodes.get(id) else {
                break;
            };
            trail.push(BreadcrumbItem {
                id: n.id.clone(),
                name: n.name.clone(),
            });
            cursor = n.parent_id.as_deref();
        }
        trail.reverse();
        trail
    }

    /// Full-text search across virtual drive nodes AND inside indexed ZIP64 backup entry trees
    /// (Vietnamese diacritic-insensitive).
    pub fn search(&self, vault_id: &str, query: &str, limit: usize) -> Vec<SearchHit> {
        let tokens = tokenize_query(query);
        if tokens.is_empty() {
            return Vec::new();
        }

        let nodes: Vec<DriveNode> = {
            let guard = self.state.read().expect("catalog lock");
            guard
                .nodes
                .values()
                .filter(|n| n.vault_id == vault_id && n.trashed_at.is_none())
                .cloned()
                .collect()
        };

        let mut hits = Vec::new();
        for node in nodes {
            let name_matched = matches_all_tokens(&node.name, &tokens);
            let mut matched_entries = Vec::new();

            if node.kind == NodeKind::Zip64Backup {
                if let Ok(entries) = self.load_archive_entries(&node.id) {
                    for entry in entries {
                        if matches_all_tokens(&entry.path, &tokens) {
                            matched_entries.push(entry.path);
                            if matched_entries.len() >= 10 {
                                break;
                            }
                        }
                    }
                }
            }

            if name_matched || !matched_entries.is_empty() {
                hits.push(SearchHit {
                    node,
                    matched_entries,
                });
                if hits.len() >= limit {
                    break;
                }
            }
        }
        hits.sort_by_key(|a| std::cmp::Reverse(a.node.modified_at));
        hits
    }

    pub fn stats(&self, vault_id: &str) -> DriveStats {
        let guard = self.state.read().expect("catalog lock");
        let mut s = DriveStats::default();
        for n in guard.nodes.values().filter(|n| n.vault_id == vault_id) {
            if n.trashed_at.is_some() {
                s.trashed_count += 1;
                continue;
            }
            s.total_nodes += 1;
            match n.kind {
                NodeKind::Folder => s.folder_count += 1,
                NodeKind::File => {
                    s.file_count += 1;
                    s.original_bytes += n.size;
                    s.stored_bytes += n.stored_size;
                }
                NodeKind::Zip64Backup => {
                    s.backup_count += 1;
                    s.original_bytes += n.size;
                    s.stored_bytes += n.stored_size;
                }
            }
        }
        s.saved_bytes = s.original_bytes.saturating_sub(s.stored_bytes);
        s
    }

    /// Comprehensive multi-vault + category breakdown storage overview (combines
    /// `Mahmud0808/TeleDrive` StorageCard/StorageBar/StorageLegend + `senapati484/teledrive` StorageSection
    /// + StreamVault in-progress checkpoint segments).
    pub fn storage_overview(&self, active_vault_id: Option<&str>) -> StorageOverview {
        let guard = self.state.read().expect("catalog lock");

        let mut vault_map: HashMap<String, VaultStorageSummary> = HashMap::new();
        for v in guard.vaults.values() {
            vault_map.insert(
                v.id.clone(),
                VaultStorageSummary {
                    vault_id: v.id.clone(),
                    name: v.name.clone(),
                    kind: v.kind.clone(),
                    original_bytes: 0,
                    stored_bytes: 0,
                    file_count: 0,
                    folder_count: 0,
                    backup_count: 0,
                    segment_count: 0,
                    encrypted_count: 0,
                    trashed_count: 0,
                    trashed_bytes: 0,
                    in_progress_bytes: 0,
                    in_progress_segments: 0,
                    in_progress_count: 0,
                },
            );
        }

        let mut cat_stats: HashMap<&'static str, (u64, u64)> = HashMap::new();
        let mut largest_candidates: Vec<DriveNode> = Vec::new();

        for n in guard.nodes.values() {
            let matches_scope = active_vault_id.is_none_or(|vid| n.vault_id == vid);
            let segs = n.segments.len() as u64;
            let effective_bytes = if n.stored_size > 0 {
                n.stored_size
            } else {
                n.size
            };

            if let Some(vs) = vault_map.get_mut(&n.vault_id) {
                if n.trashed_at.is_some() {
                    vs.trashed_count += 1;
                    vs.trashed_bytes += effective_bytes;
                } else {
                    match n.kind {
                        NodeKind::Folder => vs.folder_count += 1,
                        NodeKind::File => {
                            vs.file_count += 1;
                            vs.original_bytes += n.size;
                            vs.stored_bytes += effective_bytes;
                            vs.segment_count += segs.max(1);
                            if n.encrypted {
                                vs.encrypted_count += 1;
                            }
                        }
                        NodeKind::Zip64Backup => {
                            vs.backup_count += 1;
                            vs.original_bytes += n.size;
                            vs.stored_bytes += effective_bytes;
                            vs.segment_count += segs;
                            if n.encrypted {
                                vs.encrypted_count += 1;
                            }
                        }
                    }
                }
            }

            if matches_scope && n.trashed_at.is_none() && n.kind != NodeKind::Folder {
                let cat = classify_storage_category(n);
                let entry = cat_stats.entry(cat).or_insert((0, 0));
                entry.0 += 1;
                entry.1 += effective_bytes;
                largest_candidates.push(n.clone());
            }
        }

        // Include in-progress / paused upload checkpoints so active 20+ GiB backups show up accurately!
        let mut total_in_progress_bytes = 0u64;
        let mut total_in_progress_segments = 0u64;
        let mut scoped_in_progress_bytes = 0u64;
        let mut scoped_in_progress_count = 0u64;
        for cp in guard.checkpoints.values() {
            let cp_bytes = cp.uploaded_bytes();
            let cp_segs = cp.uploaded_segments.len() as u64;
            if cp_segs == 0 && cp_bytes == 0 {
                continue;
            }
            total_in_progress_bytes += cp_bytes;
            total_in_progress_segments += cp_segs;
            if let Some(vs) = vault_map.get_mut(&cp.vault_id) {
                vs.in_progress_bytes += cp_bytes;
                vs.in_progress_segments += cp_segs;
                vs.in_progress_count += 1;
            }
            if active_vault_id.is_none_or(|vid| cp.vault_id == vid) {
                scoped_in_progress_bytes += cp_bytes;
                scoped_in_progress_count += 1;
            }
        }

        if scoped_in_progress_bytes > 0 {
            let entry = cat_stats.entry("archives").or_insert((0, 0));
            entry.0 += scoped_in_progress_count;
            entry.1 += scoped_in_progress_bytes;
        }

        let total_cat_bytes: u64 = cat_stats.values().map(|(_, b)| *b).sum();
        let category_order = [
            "photos",
            "videos",
            "audio",
            "documents",
            "archives",
            "other",
        ];
        let mut categories: Vec<StorageCategorySlice> = category_order
            .iter()
            .filter_map(|&id| {
                let &(count, bytes) = cat_stats.get(id)?;
                if count == 0 && bytes == 0 {
                    return None;
                }
                let percentage = if total_cat_bytes > 0 {
                    (bytes as f64 / total_cat_bytes as f64) * 100.0
                } else {
                    0.0
                };
                Some(StorageCategorySlice {
                    id: id.to_string(),
                    count,
                    bytes,
                    percentage,
                })
            })
            .collect();
        categories.sort_by(|a, b| b.bytes.cmp(&a.bytes));

        largest_candidates.sort_by(|a, b| {
            let ab = if a.stored_size > 0 {
                a.stored_size
            } else {
                a.size
            };
            let bb = if b.stored_size > 0 {
                b.stored_size
            } else {
                b.size
            };
            bb.cmp(&ab)
        });
        largest_candidates.truncate(6);

        let mut vaults: Vec<VaultStorageSummary> = vault_map.into_values().collect();
        vaults.sort_by(|a, b| {
            let a_local = a.kind == VaultKind::LocalSegments;
            let b_local = b.kind == VaultKind::LocalSegments;
            a_local
                .cmp(&b_local)
                .then_with(|| {
                    (b.stored_bytes + b.in_progress_bytes)
                        .cmp(&(a.stored_bytes + a.in_progress_bytes))
                })
                .then_with(|| a.name.cmp(&b.name))
        });

        let mut total_cloud_original_bytes = 0u64;
        let mut total_cloud_stored_bytes = 0u64;
        let mut total_files = 0u64;
        let mut total_folders = 0u64;
        let mut total_backups = 0u64;
        let mut total_segments = 0u64;
        let mut total_encrypted = 0u64;
        let mut total_trashed_count = 0u64;
        let mut total_trashed_bytes = 0u64;

        for v in &vaults {
            if v.kind != VaultKind::LocalSegments {
                total_cloud_original_bytes += v.original_bytes;
                total_cloud_stored_bytes += v.stored_bytes;
            }
            if active_vault_id.is_none_or(|vid| v.vault_id == vid) {
                total_files += v.file_count;
                total_folders += v.folder_count;
                total_backups += v.backup_count;
                total_segments += v.segment_count;
                total_encrypted += v.encrypted_count;
                total_trashed_count += v.trashed_count;
                total_trashed_bytes += v.trashed_bytes;
            }
        }

        StorageOverview {
            active_vault_id: active_vault_id.map(ToString::to_string),
            total_cloud_original_bytes,
            total_cloud_stored_bytes,
            total_in_progress_bytes,
            total_in_progress_segments,
            total_files,
            total_folders,
            total_backups,
            total_segments,
            total_encrypted,
            total_trashed_count,
            total_trashed_bytes,
            categories,
            vaults,
            largest_items: largest_candidates,
        }
    }

    // ---------- Compressed Archive Entry Index ----------

    fn entries_path(&self, node_id: &str) -> PathBuf {
        self.data_dir
            .join("entries")
            .join(format!("{node_id}.json.gz"))
    }

    pub fn save_archive_entries(
        &self,
        node_id: &str,
        entries: &[ArchiveEntrySummary],
    ) -> Result<()> {
        let path = self.entries_path(node_id);
        let tmp = path.with_extension("gz.tmp");
        let file = File::create(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        }
        let mut enc = GzEncoder::new(file, Compression::fast());
        serde_json::to_writer(&mut enc, entries)?;
        let file = enc.finish()?;
        let _ = file.sync_all();
        replace_file(&tmp, &path)?;
        sync_parent_dir(&path);
        Ok(())
    }

    pub fn load_archive_entries(&self, node_id: &str) -> Result<Vec<ArchiveEntrySummary>> {
        let path = self.entries_path(node_id);
        if !path.exists() {
            return Ok(Vec::new());
        }
        let file = File::open(path)?;
        let mut dec = GzDecoder::new(file);
        let mut json = String::new();
        dec.read_to_string(&mut json)?;
        let entries: Vec<ArchiveEntrySummary> = serde_json::from_str(&json)?;
        Ok(entries)
    }

    // ---------- Crash-Proof Resumable Upload Checkpoints ----------

    pub fn get_checkpoint(&self, job_key: &str) -> Option<UploadCheckpoint> {
        let guard = self.state.read().expect("catalog lock");
        guard.checkpoints.get(job_key).cloned()
    }

    pub fn get_checkpoint_segment(
        &self,
        job_key: &str,
        segment_index: u32,
    ) -> Option<RemoteSegment> {
        let guard = self.state.read().expect("catalog lock");
        guard
            .checkpoints
            .get(job_key)
            .and_then(|cp| cp.uploaded_segments.get(&segment_index).cloned())
    }

    /// Initialize or update a checkpoint's metadata (including E2EE salt/nonce prefix and
    /// total source size/files) while preserving any already-uploaded segments.
    pub fn prepare_checkpoint(&self, cp: UploadCheckpoint) -> Result<()> {
        {
            let mut guard = self.state.write().expect("catalog lock");
            let now = unix_now();
            match guard.checkpoints.get_mut(&cp.job_key) {
                Some(existing) => {
                    existing.updated_at = now;
                    existing.parent_id = cp.parent_id;
                    existing.codec = cp.codec;
                    existing.level = cp.level;
                    existing.encrypted = cp.encrypted;
                    if existing.encryption_meta.is_none() {
                        existing.encryption_meta = cp.encryption_meta;
                    }
                    if existing.passphrase_verifier.is_none() {
                        existing.passphrase_verifier = cp.passphrase_verifier;
                    }
                    if cp.total_source_bytes > 0 {
                        existing.total_source_bytes = cp.total_source_bytes;
                    }
                    if cp.total_source_files > 0 {
                        existing.total_source_files = cp.total_source_files;
                    }
                }
                None => {
                    let mut created = cp;
                    created.updated_at = now;
                    guard.checkpoints.insert(created.job_key.clone(), created);
                }
            }
        }
        self.flush_checkpoints()
    }

    pub fn record_checkpoint_segment(
        &self,
        job_key: &str,
        vault_id: &str,
        archive_name: &str,
        source_path: &str,
        segment_size: usize,
        segment: RemoteSegment,
    ) -> Result<()> {
        {
            let mut guard = self.state.write().expect("catalog lock");
            let now = unix_now();
            let seg_encrypted = segment.file_name.ends_with(".enc");
            let entry = guard
                .checkpoints
                .entry(job_key.to_string())
                .or_insert_with(|| UploadCheckpoint {
                    job_key: job_key.to_string(),
                    vault_id: vault_id.to_string(),
                    archive_name: archive_name.to_string(),
                    source_path: source_path.to_string(),
                    segment_size,
                    updated_at: now,
                    uploaded_segments: HashMap::new(),
                    parent_id: None,
                    codec: "auto".into(),
                    level: 4,
                    encrypted: seg_encrypted,
                    encryption_meta: None,
                    passphrase_verifier: None,
                    total_source_bytes: 0,
                    total_source_files: 0,
                });
            entry.updated_at = now;
            if seg_encrypted {
                entry.encrypted = true;
            }
            entry.uploaded_segments.insert(segment.index, segment);
        }
        self.flush_checkpoints()
    }

    pub fn clear_checkpoint(&self, job_key: &str) -> Result<()> {
        {
            let mut guard = self.state.write().expect("catalog lock");
            guard.checkpoints.remove(job_key);
        }
        self.flush_checkpoints()
    }

    /// Remove checkpointed segments at or after `from_index` when a resumed stream diverges
    /// from the previously uploaded byte stream, preventing stale segments from inflating totals.
    pub fn invalidate_checkpoint_from(&self, job_key: &str, from_index: u32) -> Result<usize> {
        let removed = {
            let mut guard = self.state.write().expect("catalog lock");
            let Some(cp) = guard.checkpoints.get_mut(job_key) else {
                return Ok(0);
            };
            let before = cp.uploaded_segments.len();
            cp.uploaded_segments.retain(|&idx, _| idx < from_index);
            cp.updated_at = unix_now();
            before - cp.uploaded_segments.len()
        };
        if removed > 0 {
            self.flush_checkpoints()?;
        }
        Ok(removed)
    }

    pub fn list_checkpoints(&self) -> Vec<UploadCheckpoint> {
        let guard = self.state.read().expect("catalog lock");
        let mut list: Vec<UploadCheckpoint> = guard.checkpoints.values().cloned().collect();
        list.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
        list
    }

    // ---------- Remote Sync Snapshot (Telegram Pinned Catalog) ----------

    pub fn export_snapshot_json(&self) -> Result<Vec<u8>> {
        let guard = self.state.read().expect("catalog lock");
        let snap = CatalogSnapshot {
            format_version: CATALOG_FORMAT_VERSION,
            updated_at: guard.updated_at,
            vaults: guard.vaults.values().cloned().collect(),
            nodes: guard.nodes.values().cloned().collect(),
            purged_node_ids: guard.purged_node_ids.iter().cloned().collect(),
            purged_msg_ids: guard.purged_msg_ids.iter().copied().collect(),
        };
        Ok(serde_json::to_vec_pretty(&snap)?)
    }

    /// Merge a downloaded remote catalog snapshot (last-write-wins per node `modified_at`),
    /// strictly honoring local and remote deletion tombstones so permanently deleted files
    /// are never resurrected by stale Telegram snapshots.
    pub fn merge_snapshot_json(&self, bytes: &[u8]) -> Result<(usize, usize)> {
        let snap: CatalogSnapshot = serde_json::from_slice(bytes)?;
        let (mut vaults_merged, mut nodes_merged) = (0usize, 0usize);
        {
            let mut guard = self.state.write().expect("catalog lock");
            for pid in snap.purged_node_ids {
                guard.purged_node_ids.insert(pid);
            }
            for pmid in snap.purged_msg_ids {
                guard.purged_msg_ids.insert(pmid);
            }
            // Apply any remote tombstones to existing local nodes too
            let purged_nodes_snapshot = guard.purged_node_ids.clone();
            let purged_msgs_snapshot = guard.purged_msg_ids.clone();
            guard.nodes.retain(|id, node| {
                !purged_nodes_snapshot.contains(id)
                    && !node.segments.iter().any(|s| {
                        s.telegram_msg_id
                            .is_some_and(|m| purged_msgs_snapshot.contains(&m))
                    })
            });

            for v in snap.vaults {
                if !guard.vaults.contains_key(&v.id) {
                    guard.vaults.insert(v.id.clone(), v);
                    vaults_merged += 1;
                }
            }
            for n in snap.nodes {
                let is_purged = guard.purged_node_ids.contains(&n.id)
                    || n.segments.iter().any(|s| {
                        s.telegram_msg_id
                            .is_some_and(|m| guard.purged_msg_ids.contains(&m))
                    });
                if is_purged {
                    continue;
                }
                let replace = match guard.nodes.get(&n.id) {
                    Some(existing) => n.modified_at > existing.modified_at,
                    None => true,
                };
                if replace {
                    guard.nodes.insert(n.id.clone(), n);
                    nodes_merged += 1;
                }
            }
            guard.updated_at = unix_now();
        }
        self.flush_catalog()?;
        Ok((vaults_merged, nodes_merged))
    }
}

fn classify_storage_category(node: &DriveNode) -> &'static str {
    if node.kind == NodeKind::Zip64Backup {
        return "archives";
    }
    let mime = node.mime_type.to_ascii_lowercase();
    if mime.starts_with("image/") {
        return "photos";
    }
    if mime.starts_with("video/") {
        return "videos";
    }
    if mime.starts_with("audio/") {
        return "audio";
    }
    let ext = node
        .name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "bmp" | "svg" | "raw"
        | "dng" => "photos",
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "flv" | "wmv" | "3gp" => "videos",
        "mp3" | "flac" | "wav" | "aac" | "ogg" | "m4a" | "opus" | "wma" => "audio",
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" | "iso" | "img" => "archives",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "csv"
        | "json" | "xml" | "html" | "epub" | "rtf" => "documents",
        _ if mime.starts_with("text/")
            || mime.contains("pdf")
            || mime.contains("document")
            || mime.contains("sheet")
            || mime.contains("presentation")
            || mime.contains("json") =>
        {
            "documents"
        }
        _ if mime.contains("zip") || mime.contains("compressed") || mime.contains("archive") => {
            "archives"
        }
        _ => "other",
    }
}

fn sort_drive_nodes(list: &mut [DriveNode]) {
    list.sort_by(|a, b| {
        let a_folder = a.kind == NodeKind::Folder;
        let b_folder = b.kind == NodeKind::Folder;
        b_folder
            .cmp(&a_folder)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(value)?;
    {
        let mut f = File::create(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
        }
        f.write_all(&data)?;
        f.sync_all()?;
    }
    replace_file(&tmp, path)?;
    sync_parent_dir(path);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[cfg(unix)]
fn sync_parent_dir(path: &Path) {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            if let Ok(dir) = File::open(parent) {
                let _ = dir.sync_all();
            }
        }
    }
}

#[cfg(not(unix))]
fn sync_parent_dir(_path: &Path) {}

fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        if to.exists() {
            let _ = fs::remove_file(to);
        }
        fs::rename(from, to)
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to)
    }
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "streamvault_cat_{label}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn drag_drop_move_cycle_protection_and_vietnamese_search() {
        let dir = temp_dir("ops");
        let store = CatalogStore::open(&dir).unwrap();
        let vaults = store.list_vaults();
        let vid = vaults[0].id.clone();

        let f1 = store.create_folder(&vid, None, "Tài liệu dự án").unwrap();
        let f2 = store
            .create_folder(&vid, Some(f1.id.clone()), "Năm 2026")
            .unwrap();

        // Moving parent into child must fail (cycle protection!)
        assert!(store.move_node(&f1.id, Some(f2.id.clone())).is_err());

        // Add a ZIP64 backup node with indexed inner entries
        let backup = DriveNode {
            id: Uuid::new_v4().to_string(),
            vault_id: vid.clone(),
            parent_id: Some(f2.id.clone()),
            name: "sample_archive.zip".into(),
            kind: NodeKind::Zip64Backup,
            size: 50_000_000_000,
            stored_size: 42_000_000_000,
            mime_type: "application/zip".into(),
            sha256: Some("abc".into()),
            encrypted: false,
            starred: true,
            created_at: unix_now(),
            modified_at: unix_now(),
            trashed_at: None,
            segments: vec![RemoteSegment {
                index: 1,
                offset: 0,
                size: 512,
                sha256: "seg1".into(),
                file_name: "sample_archive.zip.001".into(),
                telegram_msg_id: Some(999),
                local_path: None,
            }],
            archive_manifest: None,
            source_path: Some(r"C:\Users\Public\Documents\Archive".into()),
        };
        store.upsert_node(backup.clone()).unwrap();
        store
            .save_archive_entries(
                &backup.id,
                &[ArchiveEntrySummary {
                    path: "Archive/Photos/Ảnh chụp Đà Lạt.jpg".into(),
                    is_dir: false,
                    size: 4_000_000,
                    compressed_size: 4_000_000,
                    mtime: 0,
                    ctime: 0,
                }],
            )
            .unwrap();

        // Search inside archived ZIP64 entries without Vietnamese accents!
        let hits = store.search(&vid, "da lat", 20);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].node.id, backup.id);
        assert_eq!(hits[0].matched_entries.len(), 1);

        // Snapshot export + merge into fresh store
        let snap = store.export_snapshot_json().unwrap();
        let dir2 = temp_dir("merge");
        let store2 = CatalogStore::open(&dir2).unwrap();
        let (_, merged_nodes) = store2.merge_snapshot_json(&snap).unwrap();
        assert_eq!(merged_nodes, 3);

        // Permanently delete the backup -> stale snapshot MUST NOT resurrect it!
        let purged_ids = store2.delete_node_permanently(&backup.id).unwrap();
        assert_eq!(purged_ids, vec![999]);
        assert!(store2.is_node_purged(&backup.id));
        assert!(store2.is_msg_purged(999));

        let (_, resurrected) = store2.merge_snapshot_json(&snap).unwrap();
        assert_eq!(resurrected, 0);
        assert!(store2.get_node(&backup.id).is_err());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn legacy_snapshot_and_checkpoint_invalidation_work() {
        let dir = temp_dir("legacy_snap");
        let store = CatalogStore::open(&dir).unwrap();

        // Simulate legacy v0.1.0 CatalogSnapshot without purged_* fields and integer access_hash.
        let legacy_snap = serde_json::json!({
            "format_version": 1,
            "updated_at": 1700000000,
            "vaults": [{
                "id": "tg-legacy",
                "name": "Legacy Channel",
                "kind": "telegram_channel",
                "peer_id": -1001234567890i64,
                "access_hash": 987654321i64,
                "created_at": 1700000000
            }],
            "nodes": []
        });
        let (vm, _) = store
            .merge_snapshot_json(&serde_json::to_vec(&legacy_snap).unwrap())
            .unwrap();
        assert_eq!(vm, 1);
        assert_eq!(
            store.get_vault("tg-legacy").unwrap().access_hash,
            Some(987654321)
        );

        // Verify invalidate_checkpoint_from drops stale segments >= from_index only.
        for idx in 1..=5u32 {
            store
                .record_checkpoint_segment(
                    "job1",
                    "tg-legacy",
                    "arch",
                    "src",
                    1024,
                    RemoteSegment {
                        index: idx,
                        offset: (idx as u64 - 1) * 1024,
                        size: 1024,
                        sha256: format!("sha-{idx}"),
                        file_name: format!("arch.zip.{idx:03}"),
                        telegram_msg_id: Some(idx as i32),
                        local_path: None,
                    },
                )
                .unwrap();
        }
        assert_eq!(store.invalidate_checkpoint_from("job1", 3).unwrap(), 3);
        let cp = store.get_checkpoint("job1").unwrap();
        assert_eq!(cp.uploaded_segments.len(), 2);
        assert!(cp.uploaded_segments.contains_key(&1));
        assert!(cp.uploaded_segments.contains_key(&2));
        assert!(!cp.uploaded_segments.contains_key(&3));

        let _ = fs::remove_dir_all(&dir);
    }
}
