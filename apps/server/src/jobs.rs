use core_archive::codec::{CodecPolicy, SmartCodec};
use core_archive::crypto::{encrypt_svef_stream, SegmentCrypto};
use core_archive::extract::{extract_zip64_reader, SegmentedReader};
use core_archive::manifest::to_hex_lower;
use core_archive::pingpong::DiskSegmentSink;
use core_archive::{pack_sources_to_sink, PackOptions, PackProgress};
use core_catalog::models::{DriveNode, NodeKind, RemoteSegment, UploadCheckpoint, VaultKind};
use core_catalog::{unix_now, CatalogStore};
use core_telegram::transfer::{
    restore_zip64_from_telegram_with_workers, upload_file_streaming_to_telegram,
    SegmentUploadEvent, TelegramSegmentSink, TelegramSinkConfig, SAFE_FREE_FILE_SEGMENT,
};
use core_telegram::TelegramService;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Instant, UNIX_EPOCH};
use tokio::sync::{broadcast, Notify, Semaphore};
use tokio::task::AbortHandle;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    ZeroDiskBackup,
    RestoreBackup,
    FileUpload,
    DirectUpload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobInfo {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_key: Option<String>,
    pub kind: JobKind,
    pub title: String,
    pub vault_id: String,
    pub state: JobState,
    /// Structured pipeline stage: `scanning`, `packing`, `uploading`, `resuming`, `finalizing`,
    /// `downloading`, `completed`, `failed`, `cancelled`.
    #[serde(default)]
    pub stage: String,
    pub phase: String,
    pub current_entry: String,
    pub files_processed: u64,
    #[serde(default)]
    pub files_total: u64,
    pub dirs_processed: u64,
    #[serde(default)]
    pub dirs_total: u64,
    pub bytes_processed: u64,
    pub bytes_total: u64,
    /// Actual bytes confirmed uploaded (plus active segment bytes in flight) to Telegram.
    #[serde(default)]
    pub bytes_uploaded: u64,
    pub archive_bytes: u64,
    pub current_segment: u32,
    #[serde(default)]
    pub segments_completed: u32,
    pub total_segments: usize,
    pub resumed_segments: u32,
    #[serde(default)]
    pub active_segment_index: u32,
    #[serde(default)]
    pub active_segment_sent: u64,
    #[serde(default)]
    pub active_segment_total: u64,
    pub speed_bps: u64,
    #[serde(default)]
    pub upload_speed_bps: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta_seconds: Option<u64>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub error: Option<String>,
    pub result_node_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StartBackupRequest {
    pub vault_id: String,
    pub parent_id: Option<String>,
    #[serde(default)]
    pub source_path: String,
    #[serde(default)]
    pub source_paths: Vec<String>,
    pub archive_name: String,
    #[serde(default = "default_seg_mb")]
    pub segment_mb: usize,
    #[serde(default = "default_codec")]
    pub codec: String,
    #[serde(default = "default_level")]
    pub level: u32,
    pub encryption_passphrase: Option<String>,
    #[serde(default = "default_true")]
    pub resume: bool,
}

/// Request for **Direct Uncompressed File / Folder Upload** (zero ZIP archiving; preserves
/// folder structure and writes `Mahmud0808/TeleDrive` + `senapati484/teledrive` compatible metadata).
#[derive(Debug, Deserialize)]
pub struct StartDirectUploadRequest {
    pub vault_id: String,
    pub parent_id: Option<String>,
    pub paths: Vec<String>,
    #[serde(default = "default_true")]
    pub include_root_folder: bool,
    #[serde(default = "default_true")]
    pub interop_mahmud: bool,
    #[serde(default = "default_true")]
    pub interop_senapati: bool,
    #[serde(default)]
    pub encryption_passphrase: Option<String>,
}

fn default_seg_mb() -> usize {
    256
}
fn default_codec() -> String {
    "auto".into()
}
fn default_level() -> u32 {
    4
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct StartRestoreRequest {
    pub node_id: String,
    pub output_dir: String,
    pub passphrase: Option<String>,
}

struct JobEntry {
    info: JobInfo,
    cancel: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
    abort_handle: Option<AbortHandle>,
}

#[derive(Clone)]
pub struct JobManager {
    jobs: Arc<RwLock<HashMap<String, JobEntry>>>,
    tx: broadcast::Sender<JobInfo>,
    backup_semaphore: Arc<Semaphore>,
}

impl Default for JobManager {
    fn default() -> Self {
        Self::new()
    }
}

impl JobManager {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(256);
        Self {
            jobs: Arc::new(RwLock::new(HashMap::new())),
            tx,
            backup_semaphore: Arc::new(Semaphore::new(1)),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<JobInfo> {
        self.tx.subscribe()
    }

    pub fn list(&self) -> Vec<JobInfo> {
        let guard = self.jobs.read().expect("jobs lock");
        let mut list: Vec<JobInfo> = guard.values().map(|e| e.info.clone()).collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.started_at));
        list.truncate(25);
        list
    }

    pub fn cancel(&self, job_id: &str) -> bool {
        let maybe_broadcast = {
            let mut guard = self.jobs.write().expect("jobs lock");
            let Some(entry) = guard.get_mut(job_id) else {
                return false;
            };
            entry.cancel.store(true, Ordering::SeqCst);
            entry.cancel_notify.notify_waiters();

            if entry.info.state == JobState::Running {
                let worker_alive = entry
                    .abort_handle
                    .as_ref()
                    .is_some_and(|h| !h.is_finished());
                if !worker_alive {
                    // Self-heal any orphaned/zombie running entry immediately
                    entry.info.state = JobState::Cancelled;
                    entry.info.phase = "Cancelled".into();
                    entry.info.finished_at = Some(unix_now());
                } else {
                    entry.info.phase = "Cancelling...".into();
                }
                Some(entry.info.clone())
            } else {
                None
            }
        };
        if let Some(info) = maybe_broadcast {
            let _ = self.tx.send(info);
        }
        true
    }

    /// Clear all finished (`Completed`, `Failed`, `Cancelled`) jobs from the active drawer list.
    pub fn clear_finished(&self) -> usize {
        let mut guard = self.jobs.write().expect("jobs lock");
        let before = guard.len();
        guard.retain(|_, entry| entry.info.state == JobState::Running);
        before.saturating_sub(guard.len())
    }

    pub fn is_job_key_running(&self, job_key: &str) -> bool {
        let guard = self.jobs.read().expect("jobs lock");
        guard.values().any(|entry| {
            entry.info.state == JobState::Running && entry.info.job_key.as_deref() == Some(job_key)
        })
    }

    pub fn has_running_job_for_vault(&self, vault_id: &str) -> bool {
        let guard = self.jobs.read().expect("jobs lock");
        guard
            .values()
            .any(|entry| entry.info.state == JobState::Running && entry.info.vault_id == vault_id)
    }

    fn insert(&self, info: JobInfo, cancel: Arc<AtomicBool>, cancel_notify: Arc<Notify>) {
        {
            let mut guard = self.jobs.write().expect("jobs lock");
            guard.insert(
                info.id.clone(),
                JobEntry {
                    info: info.clone(),
                    cancel,
                    cancel_notify,
                    abort_handle: None,
                },
            );
        }
        let _ = self.tx.send(info);
    }

    fn attach_handle(&self, job_id: &str, handle: AbortHandle) {
        let mut guard = self.jobs.write().expect("jobs lock");
        if let Some(entry) = guard.get_mut(job_id) {
            entry.abort_handle = Some(handle);
        }
    }

    fn update<F: FnOnce(&mut JobInfo)>(&self, job_id: &str, f: F) {
        let updated = {
            let mut guard = self.jobs.write().expect("jobs lock");
            let Some(entry) = guard.get_mut(job_id) else {
                return;
            };
            f(&mut entry.info);
            entry.info.clone()
        };
        let _ = self.tx.send(updated);
    }

    // ---------- 1. Direct Uncompressed File & Folder Upload ----------

    pub async fn start_direct_upload(
        &self,
        catalog: CatalogStore,
        telegram: TelegramService,
        workers: usize,
        req: StartDirectUploadRequest,
    ) -> std::result::Result<JobInfo, String> {
        let vault = catalog
            .get_vault(&req.vault_id)
            .map_err(|e| e.to_string())?;
        if req.paths.is_empty() {
            return Err("Please select at least one file or folder to upload".into());
        }

        // Validate all selected paths exist and are readable BEFORE inserting the job!
        let mut input_paths = Vec::with_capacity(req.paths.len());
        for raw in &req.paths {
            let p = PathBuf::from(raw.trim());
            if !p.exists() {
                return Err(format!("Path does not exist: {raw}"));
            }
            probe_source_path_readable(&p)?;
            input_paths.push(p);
        }

        // Pre-connect & self-heal Telegram peer BEFORE inserting the job (zero zombie jobs!)
        let tg_target = if vault.kind != VaultKind::LocalSegments {
            let (client, _, _) = telegram
                .ensure_connected()
                .await
                .map_err(|e| e.to_string())?;
            let peer = telegram
                .resolve_and_heal_vault_peer(&catalog, &vault)
                .await
                .map_err(|e| e.to_string())?;
            Some((client, peer))
        } else {
            None
        };

        let title = if input_paths.len() == 1 {
            let name = input_paths[0]
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("files");
            format!("Upload {name}")
        } else {
            format!("Upload {} items", input_paths.len())
        };

        let job_id = Uuid::new_v4().to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_notify = Arc::new(Notify::new());
        let info = JobInfo {
            id: job_id.clone(),
            job_key: None,
            kind: JobKind::DirectUpload,
            title,
            vault_id: vault.id.clone(),
            state: JobState::Running,
            stage: "scanning".into(),
            phase: "Đang quét danh sách tệp & thư mục...".into(),
            current_entry: String::new(),
            files_processed: 0,
            files_total: 0,
            dirs_processed: 0,
            dirs_total: 0,
            bytes_processed: 0,
            bytes_total: 0,
            bytes_uploaded: 0,
            archive_bytes: 0,
            current_segment: 0,
            segments_completed: 0,
            total_segments: 0,
            resumed_segments: 0,
            active_segment_index: 0,
            active_segment_sent: 0,
            active_segment_total: 0,
            speed_bps: 0,
            upload_speed_bps: 0,
            eta_seconds: None,
            started_at: unix_now(),
            finished_at: None,
            error: None,
            result_node_id: None,
        };
        self.insert(
            info.clone(),
            Arc::clone(&cancel),
            Arc::clone(&cancel_notify),
        );

        let manager = self.clone();
        let job_id_task = job_id.clone();
        let handle = tokio::spawn(async move {
            let start = Instant::now();
            let base_parent_id = req.parent_id.clone();
            let include_root = req.include_root_folder;

            // Step 1: Collect all files & empty dirs on a blocking thread (cancellable)
            let scan_cancel = Arc::clone(&cancel);
            let scan_res = tokio::task::spawn_blocking(move || {
                let mut files: Vec<(PathBuf, String, u64, i64, i64)> = Vec::new();
                let mut empty_dirs: Vec<String> = Vec::new();
                let mut total_bytes: u64 = 0;

                for root_item in input_paths {
                    if scan_cancel.load(Ordering::Relaxed) {
                        return Err("Cancelled".to_string());
                    }
                    let Ok(root_meta) = fs::symlink_metadata(&root_item) else {
                        continue;
                    };
                    if root_meta.file_type().is_symlink() {
                        continue;
                    }
                    if root_meta.is_file() {
                        let size = root_meta.len();
                        let (ct, mt) = file_timestamps_secs(&root_meta);
                        total_bytes += size;
                        files.push((root_item, String::new(), size, ct, mt));
                    } else if root_meta.is_dir() {
                        let root_name = root_item
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("Folder")
                            .to_string();
                        if include_root {
                            empty_dirs.push(root_name.clone());
                        }
                        let mut dir_stack = vec![root_item.clone()];
                        while let Some(dir) = dir_stack.pop() {
                            if scan_cancel.load(Ordering::Relaxed) {
                                return Err("Cancelled".to_string());
                            }
                            let Ok(entries) = fs::read_dir(&dir) else {
                                continue;
                            };
                            let mut children: Vec<PathBuf> =
                                entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
                            children.sort();
                            for path in children {
                                if scan_cancel.load(Ordering::Relaxed) {
                                    return Err("Cancelled".to_string());
                                }
                                let Ok(meta) = fs::symlink_metadata(&path) else {
                                    continue;
                                };
                                if meta.file_type().is_symlink() {
                                    continue;
                                }
                                let Ok(rel) = path.strip_prefix(&root_item) else {
                                    continue;
                                };
                                let rel_str = rel.to_string_lossy().replace('\\', "/");
                                if meta.is_dir() {
                                    let folder_rel = if include_root {
                                        format!("{root_name}/{rel_str}")
                                    } else {
                                        rel_str
                                    };
                                    empty_dirs.push(folder_rel);
                                    dir_stack.push(path);
                                } else if meta.is_file() {
                                    let size = meta.len();
                                    let (ct, mt) = file_timestamps_secs(&meta);
                                    let parent_rel = rel
                                        .parent()
                                        .map(|p| p.to_string_lossy().replace('\\', "/"))
                                        .unwrap_or_default();
                                    let folder_rel = match (include_root, parent_rel.is_empty()) {
                                        (true, true) => root_name.clone(),
                                        (true, false) => format!("{root_name}/{parent_rel}"),
                                        (false, true) => String::new(),
                                        (false, false) => parent_rel,
                                    };
                                    total_bytes += size;
                                    files.push((path, folder_rel, size, ct, mt));
                                }
                            }
                        }
                    }
                }
                Ok((files, empty_dirs, total_bytes))
            })
            .await;

            let (files, empty_dirs, total_bytes) = match scan_res {
                Ok(Ok(data)) => data,
                Ok(Err(msg)) => {
                    let is_cancel = msg == "Cancelled" || cancel.load(Ordering::Relaxed);
                    manager.update(&job_id_task, |j| {
                        j.state = if is_cancel {
                            JobState::Cancelled
                        } else {
                            JobState::Failed
                        };
                        j.phase = if is_cancel {
                            "Cancelled".into()
                        } else {
                            "Failed".into()
                        };
                        if !is_cancel {
                            j.error = Some(msg);
                        }
                        j.finished_at = Some(unix_now());
                    });
                    return;
                }
                Err(e) => {
                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Failed;
                        j.phase = "Scan panicked".into();
                        j.error = Some(e.to_string());
                        j.finished_at = Some(unix_now());
                    });
                    return;
                }
            };

            let total_files = files.len();
            let total_dirs = empty_dirs.len() as u64;
            manager.update(&job_id_task, |j| {
                j.stage = "uploading".into();
                j.bytes_total = total_bytes;
                j.files_total = total_files as u64;
                j.dirs_total = total_dirs;
                j.total_segments = total_files;
                j.phase = format!("Đang tải trực tiếp {total_files} tệp (không nén)...");
            });

            // Step 2: Create directory hierarchy first
            let mut dirs_created = 0u64;
            for dir_rel in &empty_dirs {
                if cancel.load(Ordering::Relaxed) {
                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Cancelled;
                        j.phase = "Cancelled".into();
                        j.finished_at = Some(unix_now());
                    });
                    return;
                }
                if catalog
                    .ensure_folder_path(&vault.id, base_parent_id.as_deref(), dir_rel)
                    .is_ok()
                {
                    dirs_created += 1;
                }
            }

            let mut bytes_done_before: u64 = 0;
            let mut newly_sent_before: u64 = 0;
            let mut files_done: u64 = 0;
            let mut skipped_existing: u32 = 0;
            let mut last_node_id: Option<String> = None;

            // Step 3: Stream each file directly without ZIP compression (auto-skips identical files on re-run!)
            for (idx, (local_path, folder_rel, file_size, created_ts, modified_ts)) in
                files.into_iter().enumerate()
            {
                if cancel.load(Ordering::Relaxed) {
                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Cancelled;
                        j.stage = "cancelled".into();
                        j.phase =
                            format!("Đã tạm dừng ({files_done}/{total_files} tệp đã tải lên)");
                        j.finished_at = Some(unix_now());
                    });
                    return;
                }

                let file_name = local_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file.bin")
                    .to_string();
                let mime = mime_guess::from_path(&file_name)
                    .first_or_octet_stream()
                    .to_string();

                let target_parent_id = if folder_rel.is_empty() {
                    base_parent_id.clone()
                } else {
                    catalog
                        .ensure_folder_path(&vault.id, base_parent_id.as_deref(), &folder_rel)
                        .ok()
                        .flatten()
                };

                // Skip file if already uploaded in this exact folder with identical name & byte size (resumable!)
                let already_exists = catalog
                    .list_children(&vault.id, target_parent_id.as_deref())
                    .into_iter()
                    .find(|n| {
                        n.kind == NodeKind::File
                            && n.name == file_name
                            && n.size == file_size
                            && !n.segments.is_empty()
                    });
                if let Some(existing_node) = already_exists {
                    last_node_id = Some(existing_node.id);
                    files_done += 1;
                    skipped_existing += 1;
                    bytes_done_before += file_size;
                    manager.update(&job_id_task, |j| {
                        j.stage = "resuming".into();
                        j.current_entry = file_name.clone();
                        j.files_processed = files_done;
                        j.segments_completed = files_done as u32;
                        j.resumed_segments = skipped_existing;
                        j.bytes_processed = bytes_done_before;
                        j.bytes_uploaded = bytes_done_before;
                        j.archive_bytes = bytes_done_before;
                        j.phase = format!("Đã có sẵn ({}/{}) {}", idx + 1, total_files, file_name);
                    });
                    continue;
                }

                let full_folder_path = catalog.folder_path_of(target_parent_id.as_deref());
                let node_id = Uuid::new_v4().to_string();

                manager.update(&job_id_task, |j| {
                    j.stage = "uploading".into();
                    j.current_entry = file_name.clone();
                    j.current_segment = (idx + 1) as u32;
                    j.active_segment_index = (idx + 1) as u32;
                    j.active_segment_sent = 0;
                    j.active_segment_total = file_size;
                    j.dirs_processed = dirs_created;
                    j.phase = format!("Đang tải ({}/{}) {}", idx + 1, total_files, file_name);
                });

                let e2ee_pass = req
                    .encryption_passphrase
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let is_encrypted = e2ee_pass.is_some();

                let upload_res: std::result::Result<(Vec<RemoteSegment>, String, u64), String> =
                    if let Some((ref client, peer)) = tg_target {
                        let mgr = manager.clone();
                        let jid = job_id_task.clone();
                        let mgr_flood = manager.clone();
                        let jid_flood = job_id_task.clone();
                        let fname_cb = file_name.clone();
                        let last_emit = Arc::new(std::sync::Mutex::new(Instant::now()));

                        upload_file_streaming_to_telegram(
                            client,
                            peer,
                            &local_path,
                            &node_id,
                            &file_name,
                            &full_folder_path,
                            &mime,
                            workers,
                            SAFE_FREE_FILE_SEGMENT,
                            req.interop_mahmud && !is_encrypted,
                            e2ee_pass,
                            created_ts,
                            modified_ts,
                            Some(Arc::clone(&cancel)),
                            Some(Arc::clone(&cancel_notify)),
                            move |sent_in_file, total_in_file| {
                                let mut guard = last_emit.lock().unwrap();
                                if guard.elapsed().as_millis() >= 200 || sent_in_file >= total_in_file
                                {
                                    *guard = Instant::now();
                                    let done_total = bytes_done_before + sent_in_file;
                                    let net_sent = newly_sent_before + sent_in_file;
                                    let elapsed = start.elapsed().as_secs_f64().max(0.05);
                                    let spd = (net_sent as f64 / elapsed) as u64;
                                    let eta = if spd > 0 && total_bytes > done_total {
                                        Some((total_bytes - done_total) / spd)
                                    } else {
                                        None
                                    };
                                    mgr.update(&jid, |j| {
                                        j.stage = "uploading".into();
                                        j.bytes_processed = done_total;
                                        j.bytes_uploaded = done_total;
                                        j.archive_bytes = done_total;
                                        j.active_segment_sent = sent_in_file;
                                        j.active_segment_total = total_in_file;
                                        j.speed_bps = spd;
                                        j.upload_speed_bps = spd;
                                        j.eta_seconds = eta;
                                        j.current_entry = fname_cb.clone();
                                    });
                                }
                            },
                            Some(Arc::new(move |secs| {
                                mgr_flood.update(&jid_flood, |j| {
                                    j.stage = "uploading".into();
                                    j.phase = format!(
                                        "⏳ Telegram FLOOD_WAIT — tạm dừng {secs}s (rate limit), tự động tiếp tục..."
                                    );
                                    j.upload_speed_bps = 0;
                                });
                            })),
                        )
                        .await
                        .map_err(|e| e.to_string())
                    } else {
                        // Local Vault: stream-copy (or SVEF01-encrypt) without full RAM buffering
                        let local_root = vault
                            .local_dir
                            .as_deref()
                            .map(PathBuf::from)
                            .unwrap_or_else(|| catalog.data_dir().join("local_vault"));
                        let files_dir = local_root.join("files");
                        let dest_name = if is_encrypted {
                            format!("{node_id}.enc")
                        } else {
                            format!("{node_id}_{file_name}")
                        };
                        let dest = files_dir.join(dest_name);
                        let src_clone = local_path.clone();
                        let fname_clone = file_name.clone();
                        let cancel_copy = Arc::clone(&cancel);
                        let pass_owned = e2ee_pass.map(ToString::to_string);

                        tokio::task::spawn_blocking(move || {
                            fs::create_dir_all(&files_dir).map_err(|e| e.to_string())?;
                            let src_f = File::open(&src_clone).map_err(|e| e.to_string())?;
                            let mut dst_f = File::create(&dest).map_err(|e| e.to_string())?;
                            let (sha, copied) = if let Some(pass) = pass_owned {
                                let written = encrypt_svef_stream(src_f, &mut dst_f, &pass)
                                    .map_err(|e| e.to_string())?;
                                drop(dst_f);
                                // Hash encrypted file on disk
                                let mut rf = File::open(&dest).map_err(|e| e.to_string())?;
                                let mut hasher = Sha256::new();
                                let mut buf = vec![0u8; 256 * 1024];
                                loop {
                                    let n = rf.read(&mut buf).map_err(|e| e.to_string())?;
                                    if n == 0 {
                                        break;
                                    }
                                    hasher.update(&buf[..n]);
                                }
                                (to_hex_lower(&hasher.finalize()), written)
                            } else {
                                let mut src_f = src_f;
                                let mut hasher = Sha256::new();
                                let mut buf = vec![0u8; 512 * 1024];
                                let mut copied = 0u64;
                                loop {
                                    if cancel_copy.load(Ordering::Relaxed) {
                                        drop(dst_f);
                                        let _ = fs::remove_file(&dest);
                                        return Err("operation cancelled".to_string());
                                    }
                                    let n = src_f.read(&mut buf).map_err(|e| e.to_string())?;
                                    if n == 0 {
                                        break;
                                    }
                                    hasher.update(&buf[..n]);
                                    dst_f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                                    copied += n as u64;
                                }
                                (to_hex_lower(&hasher.finalize()), copied)
                            };
                            Ok((
                                vec![RemoteSegment {
                                    index: 1,
                                    offset: 0,
                                    size: copied,
                                    sha256: sha.clone(),
                                    file_name: fname_clone,
                                    telegram_msg_id: None,
                                    local_path: Some(dest.to_string_lossy().into_owned()),
                                }],
                                sha,
                                copied,
                            ))
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r)
                    };

                match upload_res {
                    Ok((segments, sha, stored_size)) => {
                        let node = DriveNode {
                            id: node_id.clone(),
                            vault_id: vault.id.clone(),
                            parent_id: target_parent_id,
                            name: file_name,
                            kind: NodeKind::File,
                            size: file_size,
                            stored_size,
                            mime_type: mime,
                            sha256: Some(sha),
                            encrypted: is_encrypted,
                            starred: false,
                            created_at: created_ts,
                            modified_at: modified_ts,
                            trashed_at: None,
                            segments,
                            archive_manifest: None,
                            source_path: Some(local_path.to_string_lossy().into_owned()),
                        };
                        let _ = catalog.upsert_node(node);
                        last_node_id = Some(node_id);
                        files_done += 1;
                        bytes_done_before += file_size;
                        newly_sent_before += file_size;
                        let elapsed = start.elapsed().as_secs_f64().max(0.05);
                        let spd = (newly_sent_before as f64 / elapsed) as u64;
                        let eta = if spd > 0 && total_bytes > bytes_done_before {
                            Some((total_bytes - bytes_done_before) / spd)
                        } else {
                            None
                        };
                        manager.update(&job_id_task, |j| {
                            j.files_processed = files_done;
                            j.segments_completed = files_done as u32;
                            j.dirs_processed = dirs_created;
                            j.bytes_processed = bytes_done_before;
                            j.bytes_uploaded = bytes_done_before;
                            j.archive_bytes = bytes_done_before;
                            j.active_segment_sent = file_size;
                            j.active_segment_total = file_size;
                            j.speed_bps = spd;
                            j.upload_speed_bps = spd;
                            j.eta_seconds = eta;
                        });
                    }
                    Err(err) => {
                        let is_cancel =
                            cancel.load(Ordering::Relaxed) || err.to_lowercase().contains("cancel");
                        manager.update(&job_id_task, |j| {
                            j.state = if is_cancel {
                                JobState::Cancelled
                            } else {
                                JobState::Failed
                            };
                            j.stage = if is_cancel {
                                "cancelled".into()
                            } else {
                                "failed".into()
                            };
                            j.phase = if is_cancel {
                                format!("Đã tạm dừng ({files_done}/{total_files} tệp đã tải lên)")
                            } else {
                                "Failed".into()
                            };
                            if !is_cancel {
                                j.error = Some(err);
                            }
                            j.eta_seconds = None;
                            j.finished_at = Some(unix_now());
                        });
                        return;
                    }
                }
            }

            // Step 4: Sync Senapati TeleDrive index in the channel if enabled (skip if encrypted)
            let direct_encrypted = req
                .encryption_passphrase
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
            if tg_target.is_some() && req.interop_senapati && !direct_encrypted && files_done > 0 {
                manager.update(&job_id_task, |j| {
                    j.stage = "finalizing".into();
                    j.phase = "Đang đồng bộ chỉ mục TeleDrive...".into();
                });
                let _ = telegram.push_senapati_interop_index(&catalog, &vault).await;
            }

            manager.update(&job_id_task, |j| {
                j.state = JobState::Completed;
                j.stage = "completed".into();
                j.phase = if skipped_existing > 0 {
                    format!(
                        "Hoàn tất {files_done} tệp không nén (bỏ qua {skipped_existing} tệp đã có sẵn)"
                    )
                } else {
                    format!("Hoàn tất tải {files_done} tệp không nén")
                };
                j.files_processed = files_done;
                j.files_total = total_files as u64;
                j.segments_completed = files_done as u32;
                j.dirs_processed = dirs_created;
                j.bytes_processed = total_bytes;
                j.bytes_uploaded = total_bytes;
                j.bytes_total = total_bytes;
                j.active_segment_sent = 0;
                j.active_segment_total = 0;
                j.eta_seconds = Some(0);
                j.finished_at = Some(unix_now());
                j.result_node_id = last_node_id;
            });
        });

        self.attach_handle(&job_id, handle.abort_handle());
        Ok(info)
    }

    // ---------- 2. Zero-Disk Streaming ZIP64 Backup ----------

    pub async fn start_zero_disk_backup(
        &self,
        catalog: CatalogStore,
        telegram: TelegramService,
        workers: usize,
        interop_senapati: bool,
        req: StartBackupRequest,
    ) -> std::result::Result<JobInfo, String> {
        let vault = catalog
            .get_vault(&req.vault_id)
            .map_err(|e| e.to_string())?;
        let raw_sources: Vec<String> = if !req.source_paths.is_empty() {
            req.source_paths.clone()
        } else if !req.source_path.trim().is_empty() {
            vec![req.source_path.clone()]
        } else {
            return Err("Please select at least one source file or folder".into());
        };
        let mut source_paths = Vec::with_capacity(raw_sources.len());
        for raw in &raw_sources {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let p = PathBuf::from(trimmed);
            if !p.exists() {
                return Err(format!("Source path does not exist: {trimmed}"));
            }
            probe_source_path_readable(&p)?;
            source_paths.push(p);
        }
        if source_paths.is_empty() {
            return Err("Please select at least one source file or folder".into());
        }
        let primary_source_str = source_paths
            .iter()
            .map(|p| normalize_source_key_path(p))
            .collect::<Vec<_>>()
            .join(" | ");

        let policy = match req.codec.to_lowercase().as_str() {
            "store" => CodecPolicy::Store,
            "deflate" => CodecPolicy::Deflate,
            _ => CodecPolicy::Auto,
        };
        let segment_size = req.segment_mb.clamp(1, 1950) * 1024 * 1024;
        let encrypted = req
            .encryption_passphrase
            .as_deref()
            .is_some_and(|p| !p.is_empty());

        let job_key = to_hex_lower(&Sha256::digest(
            format!(
                "{}|{}|{}|{}|{}",
                vault.id, primary_source_str, req.archive_name, segment_size, encrypted
            )
            .as_bytes(),
        ));

        // Guard against accidentally launching two identical 143 GB backups at once!
        if self.is_job_key_running(&job_key) {
            return Err(
                "Bản sao lưu cho thư mục & cấu hình này đang chạy rồi. Vui lòng theo dõi ở tab Truyền tải."
                    .into(),
            );
        }

        if !req.resume {
            let _ = catalog.clear_checkpoint(&job_key);
        }

        // Deterministic E2EE checkpoint preparation & immediate passphrase verification on resume!
        let mut encryption_meta_override = None;
        let mut prepared_verifier = None;
        if let Some(pass) = req
            .encryption_passphrase
            .as_deref()
            .filter(|p| !p.is_empty())
        {
            let existing_cp = if req.resume {
                catalog.get_checkpoint(&job_key)
            } else {
                None
            };
            if let Some(cp) = existing_cp {
                if let Some(saved_meta) = cp.encryption_meta.clone() {
                    let crypto = SegmentCrypto::from_meta(pass, &saved_meta).map_err(|e| {
                        format!("Không thể khởi tạo khóa giải/mã hóa từ checkpoint: {e}")
                    })?;
                    if let Some(expected_verifier) = cp.passphrase_verifier.as_deref() {
                        if crypto.passphrase_verifier() != expected_verifier {
                            return Err(
                                "Mật khẩu mã hóa đầu cuối không khớp với checkpoint đang tạm dừng! Vui lòng nhập đúng mật khẩu cũ."
                                    .into(),
                            );
                        }
                    }
                    prepared_verifier = Some(crypto.passphrase_verifier());
                    encryption_meta_override = Some(saved_meta);
                } else if !cp.uploaded_segments.is_empty() {
                    return Err(
                        "Checkpoint mã hóa cũ (tạo từ phiên bản trước) chưa lưu salt/nonce nên không thể nối tiếp an toàn. Hãy tắt 'Tự nối tiếp' hoặc xóa checkpoint cũ để chạy bản mới có hỗ trợ tạm dừng/tiếp tục."
                            .into(),
                    );
                }
            }
            if encryption_meta_override.is_none() {
                let crypto = SegmentCrypto::generate(pass)
                    .map_err(|e| format!("Không thể tạo khóa AES-256-GCM: {e}"))?;
                prepared_verifier = Some(crypto.passphrase_verifier());
                encryption_meta_override = Some(crypto.meta().clone());
            }
        }

        // Pre-connect & self-heal Telegram peer BEFORE inserting job (prevents zombie jobs!)
        let tg_target = if vault.kind != VaultKind::LocalSegments {
            let (client, _, _) = telegram
                .ensure_connected()
                .await
                .map_err(|e| e.to_string())?;
            let peer = telegram
                .resolve_and_heal_vault_peer(&catalog, &vault)
                .await
                .map_err(|e| e.to_string())?;
            Some((client, peer))
        } else {
            None
        };

        let existing_cp_snap = catalog.get_checkpoint(&job_key);
        let pre_total_bytes = existing_cp_snap
            .as_ref()
            .map(|c| c.total_source_bytes)
            .unwrap_or(0);
        let pre_total_files = existing_cp_snap
            .as_ref()
            .map(|c| c.total_source_files)
            .unwrap_or(0);

        // Persist checkpoint metadata immediately (including E2EE salt/nonce) before packing begins
        if vault.kind != VaultKind::LocalSegments {
            let _ = catalog.prepare_checkpoint(UploadCheckpoint {
                job_key: job_key.clone(),
                vault_id: vault.id.clone(),
                archive_name: req.archive_name.clone(),
                source_path: primary_source_str.clone(),
                segment_size,
                updated_at: unix_now(),
                uploaded_segments: HashMap::new(),
                parent_id: req.parent_id.clone(),
                codec: req.codec.clone(),
                level: req.level.clamp(1, 9),
                encrypted,
                encryption_meta: encryption_meta_override.clone(),
                passphrase_verifier: prepared_verifier.clone(),
                total_source_bytes: pre_total_bytes,
                total_source_files: pre_total_files,
            });
        }

        let cp_uploaded_bytes = existing_cp_snap
            .as_ref()
            .map(|c| c.uploaded_bytes())
            .unwrap_or(0);
        let cp_segments_completed = existing_cp_snap
            .as_ref()
            .map(|c| c.uploaded_segments.len() as u32)
            .unwrap_or(0);
        let job_id = Uuid::new_v4().to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_notify = Arc::new(Notify::new());
        let info = JobInfo {
            id: job_id.clone(),
            job_key: Some(job_key.clone()),
            kind: JobKind::ZeroDiskBackup,
            title: format!("Backup {}", req.archive_name),
            vault_id: vault.id.clone(),
            state: JobState::Running,
            stage: "queued".into(),
            phase: "Đang chuẩn bị hàng đợi nén RAM...".into(),
            current_entry: String::new(),
            files_processed: 0,
            files_total: pre_total_files,
            dirs_processed: 0,
            dirs_total: 0,
            bytes_processed: 0,
            bytes_total: pre_total_bytes,
            bytes_uploaded: cp_uploaded_bytes,
            archive_bytes: 0,
            current_segment: 0,
            segments_completed: cp_segments_completed,
            total_segments: if pre_total_bytes > 0 {
                (pre_total_bytes.div_ceil(segment_size as u64)).max(1) as usize
            } else {
                0
            },
            resumed_segments: 0,
            active_segment_index: 0,
            active_segment_sent: 0,
            active_segment_total: 0,
            speed_bps: 0,
            upload_speed_bps: 0,
            eta_seconds: None,
            started_at: unix_now(),
            finished_at: None,
            error: None,
            result_node_id: None,
        };
        self.insert(
            info.clone(),
            Arc::clone(&cancel),
            Arc::clone(&cancel_notify),
        );

        let manager = self.clone();
        let rt_handle = tokio::runtime::Handle::current();
        let backup_sem = Arc::clone(&self.backup_semaphore);

        let job_id_task = job_id.clone();
        let handle = tokio::spawn(async move {
            // Serialize Ping-Pong RAM ZIP64 backups so queueing multiple dropped folders never OOMs.
            let _backup_permit = match Arc::clone(&backup_sem).try_acquire_owned() {
                Ok(p) => p,
                Err(_) => {
                    manager.update(&job_id_task, |j| {
                        j.stage = "queued".into();
                        j.phase = "Đang xếp hàng chờ lượt nén RAM (Ping-Pong)...".into();
                    });
                    tokio::select! {
                        biased;
                        _ = cancel_notify.notified() => {
                            manager.update(&job_id_task, |j| {
                                j.state = JobState::Cancelled;
                                j.stage = "cancelled".into();
                                j.phase = "Đã hủy trong hàng đợi".into();
                                j.finished_at = Some(unix_now());
                            });
                            return;
                        }
                        res = Arc::clone(&backup_sem).acquire_owned() => match res {
                            Ok(p) => p,
                            Err(_) => return,
                        }
                    }
                }
            };

            if cancel.load(Ordering::Relaxed) {
                manager.update(&job_id_task, |j| {
                    j.state = JobState::Cancelled;
                    j.stage = "cancelled".into();
                    j.phase = "Đã hủy".into();
                    j.finished_at = Some(unix_now());
                });
                return;
            }

            manager.update(&job_id_task, |j| {
                j.stage = "scanning".into();
                j.phase = "Đang quét tổng dung lượng thư mục nguồn...".into();
            });

            // Step 1: Fast cancellable metadata pre-scan so progress %, total bytes, files, and ETA are 100% accurate!
            let scan_paths = source_paths.clone();
            let scan_cancel = Arc::clone(&cancel);
            let scan_mgr = manager.clone();
            let scan_jid = job_id_task.clone();
            let scan_res = tokio::task::spawn_blocking(move || {
                let mut total_bytes = 0u64;
                let mut total_files = 0u64;
                let mut total_dirs = 0u64;
                let mut stack: Vec<PathBuf> = Vec::new();
                for sp in scan_paths {
                    if let Ok(meta) = fs::symlink_metadata(&sp) {
                        if meta.file_type().is_symlink() {
                            continue;
                        }
                        if meta.is_dir() {
                            total_dirs += 1;
                            stack.push(sp);
                        } else if meta.is_file() {
                            total_files += 1;
                            total_bytes = total_bytes.saturating_add(meta.len());
                        }
                    }
                }
                let mut unreadable_dirs = 0u64;
                let mut last_tick = Instant::now();
                while let Some(dir) = stack.pop() {
                    if scan_cancel.load(Ordering::Relaxed) {
                        return Err(core_archive::error::ArchiveError::Cancelled);
                    }
                    let Ok(rd) = fs::read_dir(&dir) else {
                        unreadable_dirs += 1;
                        continue;
                    };
                    for entry in rd.flatten() {
                        if scan_cancel.load(Ordering::Relaxed) {
                            return Err(core_archive::error::ArchiveError::Cancelled);
                        }
                        let p = entry.path();
                        let Ok(meta) = fs::symlink_metadata(&p) else {
                            continue;
                        };
                        if meta.file_type().is_symlink() {
                            continue;
                        }
                        if meta.is_dir() {
                            total_dirs += 1;
                            stack.push(p);
                        } else if meta.is_file() {
                            total_files += 1;
                            total_bytes = total_bytes.saturating_add(meta.len());
                        }
                        if last_tick.elapsed().as_millis() >= 200 {
                            last_tick = Instant::now();
                            scan_mgr.update(&scan_jid, |j| {
                                j.stage = "scanning".into();
                                j.files_total = total_files;
                                j.dirs_total = total_dirs;
                                j.bytes_total = total_bytes;
                                j.phase = if unreadable_dirs > 0 {
                                    format!(
                                        "Đang quét thư mục nguồn: {total_files} tệp ({:.2} GiB) · bỏ qua {unreadable_dirs} thư mục thiếu quyền...",
                                        total_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
                                    )
                                } else {
                                    format!(
                                        "Đang quét thư mục nguồn: {total_files} tệp ({:.2} GiB)...",
                                        total_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
                                    )
                                };
                            });
                        }
                    }
                }
                Ok((total_bytes, total_files, total_dirs))
            })
            .await;

            let (scanned_bytes, scanned_files, scanned_dirs) = match scan_res {
                Ok(Ok(v)) => v,
                Ok(Err(core_archive::error::ArchiveError::Cancelled)) => {
                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Cancelled;
                        j.stage = "cancelled".into();
                        j.phase = "Đã dừng trong lúc quét thư mục".into();
                        j.finished_at = Some(unix_now());
                    });
                    return;
                }
                Ok(Err(e)) => {
                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Failed;
                        j.stage = "failed".into();
                        j.phase = "Failed".into();
                        j.error = Some(e.to_string());
                        j.finished_at = Some(unix_now());
                    });
                    return;
                }
                Err(e) => {
                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Failed;
                        j.stage = "failed".into();
                        j.phase = "Scan panicked".into();
                        j.error = Some(e.to_string());
                        j.finished_at = Some(unix_now());
                    });
                    return;
                }
            };

            let est_segments = (scanned_bytes.div_ceil(segment_size as u64)).max(1) as usize;
            if vault.kind != VaultKind::LocalSegments {
                let _ = catalog.prepare_checkpoint(UploadCheckpoint {
                    job_key: job_key.clone(),
                    vault_id: vault.id.clone(),
                    archive_name: req.archive_name.clone(),
                    source_path: primary_source_str.clone(),
                    segment_size,
                    updated_at: unix_now(),
                    uploaded_segments: HashMap::new(),
                    parent_id: req.parent_id.clone(),
                    codec: req.codec.clone(),
                    level: req.level.clamp(1, 9),
                    encrypted,
                    encryption_meta: encryption_meta_override.clone(),
                    passphrase_verifier: prepared_verifier,
                    total_source_bytes: scanned_bytes,
                    total_source_files: scanned_files,
                });
            }

            manager.update(&job_id_task, |j| {
                j.stage = "packing".into();
                j.bytes_total = scanned_bytes;
                j.files_total = scanned_files;
                j.dirs_total = scanned_dirs;
                j.total_segments = est_segments;
                j.phase = format!(
                    "Đang khởi tạo Ping-Pong RAM ({} MiB × 2) · ~{est_segments} mảnh...",
                    segment_size / (1024 * 1024)
                );
            });

            // Step 2: Zero-disk Ping-Pong RAM ZIP64 streaming + concurrent Telegram upload
            let start = Instant::now();
            let job_id_blocking = job_id_task.clone();
            let manager_blocking = manager.clone();
            let catalog_blocking = catalog.clone();
            let vault_clone = vault.clone();
            let archive_name = req.archive_name.clone();
            let source_str = primary_source_str.clone();
            let pass = req.encryption_passphrase.clone();
            let cancel_blocking = Arc::clone(&cancel);
            let cancel_notify_blocking = Arc::clone(&cancel_notify);
            let job_key_blocking = job_key.clone();
            let is_telegram = tg_target.is_some();

            let initial_uploaded_map: BTreeMap<u32, u64> = existing_cp_snap
                .as_ref()
                .map(|c| {
                    c.uploaded_segments
                        .iter()
                        .map(|(&idx, seg)| (idx, seg.size))
                        .collect()
                })
                .unwrap_or_default();
            let uploaded_by_seg = Arc::new(std::sync::Mutex::new(initial_uploaded_map));
            let newly_uploaded_bytes = Arc::new(AtomicU64::new(0));
            let upload_started_at: Arc<std::sync::Mutex<Option<Instant>>> =
                Arc::new(std::sync::Mutex::new(None));

            let pack_sources = source_paths.clone();
            let pack_res = tokio::task::spawn_blocking(move || {
                let source_refs: Vec<&std::path::Path> =
                    pack_sources.iter().map(PathBuf::as_path).collect();
                let options = PackOptions {
                    segment_size,
                    codec: SmartCodec {
                        policy,
                        deflate_level: req.level.clamp(1, 9),
                    },
                    include_root_dir: true,
                    follow_symlinks: false,
                    skip_unreadable: true,
                    force_zip64_dd: false,
                    force_zip64_eocd: false,
                    encryption_passphrase: pass,
                    encryption_meta_override,
                    cancel: Some(Arc::clone(&cancel_blocking)),
                    max_indexed_entries: 100_000,
                };

                let mut last_emit = Instant::now();
                let mut progress_cb = |p: PackProgress<'_>| {
                    if last_emit.elapsed().as_millis() >= 250 {
                        let elapsed = start.elapsed().as_secs_f64().max(0.05);
                        let pack_speed = (p.original_bytes_read as f64 / elapsed) as u64;
                        manager_blocking.update(&job_id_blocking, |j| {
                            // NEVER overwrite an active Telegram segment upload status!
                            if j.active_segment_total == 0 {
                                j.stage = "packing".into();
                                j.phase = format!(
                                    "Đang nén ZIP64 vào RAM ({}/{} tệp)",
                                    p.files_packed, scanned_files
                                );
                            }
                            j.current_entry = p.current_entry.to_string();
                            j.files_processed = p.files_packed;
                            j.dirs_processed = p.dirs_packed;
                            j.bytes_processed = p.original_bytes_read;
                            j.archive_bytes = p.archive_bytes_emitted;
                            j.speed_bps = pack_speed;
                            if !is_telegram && pack_speed > 0 && scanned_bytes > p.original_bytes_read {
                                j.eta_seconds = Some((scanned_bytes - p.original_bytes_read) / pack_speed);
                            }
                        });
                        last_emit = Instant::now();
                    }
                };

                if let Some((client, peer)) = tg_target {
                    let mgr_ev = manager_blocking.clone();
                    let jid_ev = job_id_blocking.clone();
                    let seg_map_ev = Arc::clone(&uploaded_by_seg);
                    let net_bytes_ev = Arc::clone(&newly_uploaded_bytes);
                    let net_start_ev = Arc::clone(&upload_started_at);
                    let last_part_emit = Arc::new(std::sync::Mutex::new(Instant::now()));

                    let sink = TelegramSegmentSink::new(TelegramSinkConfig {
                        runtime: rt_handle,
                        client,
                        peer,
                        vault_id: vault_clone.id.clone(),
                        archive_name: archive_name.clone(),
                        source_path: source_str.clone(),
                        segment_size,
                        job_key: job_key_blocking,
                        encrypted,
                        workers: workers.clamp(1, 16),
                        catalog: Some(catalog_blocking.clone()),
                        cancel: Some(cancel_blocking.clone()),
                        cancel_notify: Some(cancel_notify_blocking),
                        on_event: Some(Arc::new(move |ev| match ev {
                            SegmentUploadEvent::PartProgress {
                                segment_index,
                                segment_bytes_sent,
                                segment_total_bytes,
                            } => {
                                let mut tick = last_part_emit.lock().unwrap();
                                if tick.elapsed().as_millis() < 200
                                    && segment_bytes_sent < segment_total_bytes
                                {
                                    return;
                                }
                                *tick = Instant::now();

                                let net_start = {
                                    let mut g = net_start_ev.lock().unwrap();
                                    *g.get_or_insert_with(Instant::now)
                                };
                                let (completed_count, done_other_bytes) = {
                                    let m = seg_map_ev.lock().unwrap();
                                    let others: u64 = m
                                        .iter()
                                        .filter(|(&k, _)| k != segment_index)
                                        .map(|(_, &v)| v)
                                        .sum();
                                    (m.len() as u32, others)
                                };
                                let total_uploaded = done_other_bytes + segment_bytes_sent;
                                let net_sent =
                                    net_bytes_ev.load(Ordering::Relaxed) + segment_bytes_sent;
                                let net_elapsed = net_start.elapsed().as_secs_f64().max(0.1);
                                let net_speed = (net_sent as f64 / net_elapsed) as u64;
                                let eta = if net_speed > 0 && scanned_bytes > total_uploaded {
                                    Some((scanned_bytes - total_uploaded) / net_speed)
                                } else {
                                    None
                                };
                                let seg_pct = if segment_total_bytes > 0 {
                                    (segment_bytes_sent.saturating_mul(100)) / segment_total_bytes
                                } else {
                                    0
                                };
                                mgr_ev.update(&jid_ev, |j| {
                                    j.stage = "uploading".into();
                                    j.phase = format!(
                                        "Đang tải mảnh #{segment_index:03} lên Telegram ({}/{} MiB · {seg_pct}%)",
                                        segment_bytes_sent / (1024 * 1024),
                                        (segment_total_bytes / (1024 * 1024)).max(1)
                                    );
                                    j.current_segment = segment_index;
                                    j.segments_completed = completed_count;
                                    j.active_segment_index = segment_index;
                                    j.active_segment_sent = segment_bytes_sent;
                                    j.active_segment_total = segment_total_bytes;
                                    j.bytes_uploaded = total_uploaded;
                                    j.upload_speed_bps = net_speed;
                                    j.eta_seconds = eta;
                                    if segment_index as usize > j.total_segments {
                                        j.total_segments = segment_index as usize;
                                    }
                                    if completed_count as usize > j.total_segments {
                                        j.total_segments = completed_count as usize;
                                    }
                                });
                            }
                            SegmentUploadEvent::SegmentResumed {
                                segment_index,
                                bytes,
                                ..
                            } => {
                                let (completed_count, total_uploaded) = {
                                    let mut m = seg_map_ev.lock().unwrap();
                                    m.entry(segment_index).or_insert(bytes);
                                    (m.len() as u32, m.values().sum::<u64>())
                                };
                                mgr_ev.update(&jid_ev, |j| {
                                    j.stage = "resuming".into();
                                    j.current_segment = segment_index;
                                    j.segments_completed = completed_count;
                                    j.bytes_uploaded = total_uploaded;
                                    j.resumed_segments += 1;
                                    j.active_segment_index = segment_index;
                                    j.active_segment_sent = 0;
                                    j.active_segment_total = 0;
                                    j.phase = format!(
                                        "Đã nối tiếp mảnh #{segment_index:03} từ checkpoint (bỏ qua upload)"
                                    );
                                    if completed_count as usize > j.total_segments {
                                        j.total_segments = completed_count as usize;
                                    }
                                });
                            }
                            SegmentUploadEvent::SegmentInvalidated { from_index } => {
                                let (completed_count, total_uploaded) = {
                                    let mut m = seg_map_ev.lock().unwrap();
                                    m.retain(|&k, _| k < from_index);
                                    (m.len() as u32, m.values().sum::<u64>())
                                };
                                mgr_ev.update(&jid_ev, |j| {
                                    j.segments_completed = completed_count;
                                    j.bytes_uploaded = total_uploaded;
                                    j.phase = format!(
                                        "Mảnh #{from_index:03} đã thay đổi so với checkpoint — đang tải lại từ mảnh này..."
                                    );
                                });
                            }
                            SegmentUploadEvent::SegmentCompleted {
                                segment_index,
                                bytes,
                                ..
                            } => {
                                let (completed_count, total_uploaded) = {
                                    let mut m = seg_map_ev.lock().unwrap();
                                    m.insert(segment_index, bytes);
                                    (m.len() as u32, m.values().sum::<u64>())
                                };
                                let net_sent =
                                    net_bytes_ev.fetch_add(bytes, Ordering::Relaxed) + bytes;
                                let net_speed = {
                                    let g = net_start_ev.lock().unwrap();
                                    g.map(|t| (net_sent as f64 / t.elapsed().as_secs_f64().max(0.1)) as u64)
                                        .unwrap_or(0)
                                };
                                let eta = if net_speed > 0 && scanned_bytes > total_uploaded {
                                    Some((scanned_bytes - total_uploaded) / net_speed)
                                } else {
                                    None
                                };
                                mgr_ev.update(&jid_ev, |j| {
                                    j.stage = "packing".into();
                                    j.current_segment = segment_index;
                                    j.segments_completed = completed_count;
                                    j.bytes_uploaded = total_uploaded;
                                    j.active_segment_index = segment_index;
                                    j.active_segment_sent = 0;
                                    j.active_segment_total = 0;
                                    j.upload_speed_bps = net_speed;
                                    j.eta_seconds = eta;
                                    j.phase = format!(
                                        "Đã lưu xong mảnh #{segment_index:03} · đang chuẩn bị mảnh tiếp theo..."
                                    );
                                    if completed_count as usize > j.total_segments {
                                        j.total_segments = completed_count as usize;
                                    }
                                });
                            }
                            SegmentUploadEvent::FloodWait { secs } => {
                                mgr_ev.update(&jid_ev, |j| {
                                    j.stage = "uploading".into();
                                    j.phase = format!(
                                        "⏳ Telegram FLOOD_WAIT — tạm dừng {secs}s (rate limit), tự động tiếp tục..."
                                    );
                                    // Reset upload speed display during wait so user sees 0 not stale value
                                    j.upload_speed_bps = 0;
                                });
                            }
                        })),
                    });

                    pack_sources_to_sink(
                        &source_refs,
                        &archive_name,
                        options,
                        sink,
                        Some(&mut progress_cb),
                    )
                    .map(|res| (res, None::<PathBuf>))
                } else {
                    let local_root = vault_clone
                        .local_dir
                        .as_deref()
                        .map(PathBuf::from)
                        .unwrap_or_else(|| catalog_blocking.data_dir().join("local_vault"));
                    let dest_dir = local_root.join(format!("{}_{}", archive_name, unix_now()));
                    let mgr_ev = manager_blocking.clone();
                    let jid_ev = job_id_blocking.clone();
                    let seg_map_ev = Arc::clone(&uploaded_by_seg);
                    let sink = DiskSegmentSink::new(dest_dir.clone(), archive_name.clone())?
                        .with_callback(move |idx, bytes, _| {
                            let (completed_count, total_written) = {
                                let mut m = seg_map_ev.lock().unwrap();
                                m.insert(idx, bytes);
                                (m.len() as u32, m.values().sum::<u64>())
                            };
                            mgr_ev.update(&jid_ev, |j| {
                                j.current_segment = idx;
                                j.segments_completed = completed_count;
                                j.bytes_uploaded = total_written;
                                j.phase = format!("Đã ghi mảnh #{idx:03} xuống ổ cục bộ");
                            });
                        });
                    let res = pack_sources_to_sink(
                        &source_refs,
                        &archive_name,
                        options,
                        sink,
                        Some(&mut progress_cb),
                    )?;
                    let manifest_path = dest_dir.join(format!("{archive_name}.manifest.json"));
                    res.manifest.save_to_file(&manifest_path)?;
                    Ok((res, Some(dest_dir)))
                }
            })
            .await;

            match pack_res {
                Ok(Ok((pack, local_seg_dir))) => {
                    if vault.kind != VaultKind::LocalSegments {
                        if let Ok(manifest_json) = serde_json::to_vec_pretty(&pack.manifest) {
                            let _ = telegram
                                .upload_document_bytes(
                                    &vault,
                                    format!("{}.manifest.json", req.archive_name),
                                    format!(
                                        "[StreamVault Manifest] {}\nfiles:{} dirs:{} sha256:{}",
                                        req.archive_name,
                                        pack.manifest.file_count,
                                        pack.manifest.dir_count,
                                        pack.manifest.total_archive_sha256
                                    ),
                                    &manifest_json,
                                    2,
                                    None,
                                    |_, _| {},
                                )
                                .await;
                        }
                    }

                    let node_id = Uuid::new_v4().to_string();
                    let segments: Vec<RemoteSegment> = pack
                        .manifest
                        .segments
                        .iter()
                        .map(|s| {
                            let fname = s
                                .target
                                .as_deref()
                                .and_then(|t| t.rsplit(':').next())
                                .unwrap_or("segment.zip")
                                .to_string();
                            let local_path = local_seg_dir
                                .as_ref()
                                .map(|d| d.join(&fname).to_string_lossy().into_owned());
                            RemoteSegment {
                                index: s.index,
                                offset: s.offset,
                                size: s.size,
                                sha256: s.sha256.clone(),
                                file_name: fname,
                                telegram_msg_id: s.telegram_msg_id,
                                local_path,
                            }
                        })
                        .collect();

                    let now = unix_now();
                    let node = DriveNode {
                        id: node_id.clone(),
                        vault_id: vault.id.clone(),
                        parent_id: req.parent_id,
                        name: format!("{}.zip", req.archive_name),
                        kind: NodeKind::Zip64Backup,
                        size: pack.manifest.original_bytes,
                        stored_size: pack.manifest.total_archive_bytes,
                        mime_type: "application/zip".into(),
                        sha256: Some(pack.manifest.total_archive_sha256.clone()),
                        encrypted,
                        starred: false,
                        created_at: now,
                        modified_at: now,
                        trashed_at: None,
                        segments,
                        archive_manifest: Some(pack.manifest.clone()),
                        source_path: Some(primary_source_str),
                    };
                    let _ = catalog.upsert_node(node);
                    let _ = catalog.save_archive_entries(&node_id, &pack.entries);
                    let _ = catalog.clear_checkpoint(&job_key);

                    if vault.kind != VaultKind::LocalSegments && interop_senapati {
                        let _ = telegram.push_senapati_interop_index(&catalog, &vault).await;
                    }

                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Completed;
                        j.stage = "completed".into();
                        j.phase = "Hoàn tất (Đã xác thực SHA-256 + NTFS 100 ns)".into();
                        j.files_processed = pack.manifest.file_count;
                        j.files_total = pack.manifest.file_count;
                        j.dirs_processed = pack.manifest.dir_count;
                        j.bytes_processed = pack.manifest.original_bytes;
                        j.bytes_uploaded = pack.manifest.total_archive_bytes;
                        j.bytes_total = pack.manifest.original_bytes;
                        j.archive_bytes = pack.manifest.total_archive_bytes;
                        j.segments_completed = pack.manifest.segments.len() as u32;
                        j.total_segments = pack.manifest.segments.len();
                        j.active_segment_sent = 0;
                        j.active_segment_total = 0;
                        j.eta_seconds = Some(0);
                        j.finished_at = Some(unix_now());
                        j.result_node_id = Some(node_id);
                    });
                }
                Ok(Err(err))
                    if cancel.load(Ordering::Relaxed)
                        || matches!(err, core_archive::error::ArchiveError::Cancelled) =>
                {
                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Cancelled;
                        j.stage = "cancelled".into();
                        j.phase = "Đã tạm dừng (các mảnh đã tải lên được lưu trong checkpoint — có thể tiếp tục bất cứ lúc nào)".into();
                        j.active_segment_sent = 0;
                        j.active_segment_total = 0;
                        j.eta_seconds = None;
                        j.finished_at = Some(unix_now());
                    });
                }
                Ok(Err(err)) => {
                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Failed;
                        j.stage = "failed".into();
                        j.phase = "Lỗi (các mảnh đã lên trước đó vẫn giữ trong checkpoint)".into();
                        j.error = Some(err.to_string());
                        j.eta_seconds = None;
                        j.finished_at = Some(unix_now());
                    });
                }
                Err(join_err) => {
                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Failed;
                        j.stage = "failed".into();
                        j.phase = "Worker panicked".into();
                        j.error = Some(join_err.to_string());
                        j.eta_seconds = None;
                        j.finished_at = Some(unix_now());
                    });
                }
            }
        });

        self.attach_handle(&job_id, handle.abort_handle());
        Ok(info)
    }

    // ---------- 3. Restore ZIP64 Backup with Full NTFS ----------

    pub async fn start_restore(
        &self,
        catalog: CatalogStore,
        telegram: TelegramService,
        download_workers: usize,
        req: StartRestoreRequest,
    ) -> std::result::Result<JobInfo, String> {
        let node = catalog.get_node(&req.node_id).map_err(|e| e.to_string())?;
        let vault = catalog
            .get_vault(&node.vault_id)
            .map_err(|e| e.to_string())?;
        let manifest = node
            .archive_manifest
            .clone()
            .ok_or_else(|| "Selected node has no ZIP64 archive manifest".to_string())?;

        let out_dir = PathBuf::from(&req.output_dir);
        probe_output_dir_writable(&out_dir)?;

        let job_id = Uuid::new_v4().to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_notify = Arc::new(Notify::new());
        let info = JobInfo {
            id: job_id.clone(),
            job_key: None,
            kind: JobKind::RestoreBackup,
            title: format!("Restore {}", node.name),
            vault_id: vault.id.clone(),
            state: JobState::Running,
            stage: "downloading".into(),
            phase: "Đang chuẩn bị khôi phục...".into(),
            current_entry: req.output_dir.clone(),
            files_processed: 0,
            files_total: manifest.file_count,
            dirs_processed: 0,
            dirs_total: manifest.dir_count,
            bytes_processed: 0,
            bytes_total: manifest.total_archive_bytes,
            bytes_uploaded: 0,
            archive_bytes: manifest.total_archive_bytes,
            current_segment: 0,
            segments_completed: 0,
            total_segments: manifest.segments.len(),
            resumed_segments: 0,
            active_segment_index: 0,
            active_segment_sent: 0,
            active_segment_total: 0,
            speed_bps: 0,
            upload_speed_bps: 0,
            eta_seconds: None,
            started_at: unix_now(),
            finished_at: None,
            error: None,
            result_node_id: Some(node.id.clone()),
        };
        self.insert(
            info.clone(),
            Arc::clone(&cancel),
            Arc::clone(&cancel_notify),
        );

        let manager = self.clone();
        let pass = req.passphrase.clone();
        let job_id_task = job_id.clone();

        let handle = tokio::spawn(async move {
            let start = Instant::now();
            let res: std::result::Result<(u64, u64, u64), String> = if vault.kind
                == VaultKind::LocalSegments
            {
                let first_seg = node
                    .segments
                    .first()
                    .and_then(|s| s.local_path.as_deref())
                    .map(PathBuf::from);
                let manifest_path = first_seg
                    .as_deref()
                    .and_then(|p| p.parent())
                    .map(|d| d.join(format!("{}.manifest.json", manifest.archive_name)));

                match manifest_path {
                    Some(mpath) if mpath.exists() => {
                        let out_clone = out_dir.clone();
                        let pass_clone = pass.clone();
                        tokio::task::spawn_blocking(move || {
                            let (mut reader, _) = SegmentedReader::from_manifest_with_passphrase(
                                &mpath,
                                true,
                                pass_clone.as_deref(),
                            )?;
                            let rep = extract_zip64_reader(&mut reader, &out_clone)?;
                            Ok::<_, core_archive::error::ArchiveError>((
                                rep.files_extracted,
                                rep.dirs_created,
                                rep.total_bytes_written,
                            ))
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| e.to_string()))
                    }
                    _ => Err("Local segment manifest file not found on disk".into()),
                }
            } else {
                let staging_dir = catalog
                    .data_dir()
                    .join("restore_staging")
                    .join(&job_id_task);
                match telegram.ensure_connected().await {
                    Ok((client, _, _)) => {
                        match telegram.resolve_and_heal_vault_peer(&catalog, &vault).await {
                            Ok(peer) => {
                                let mgr = manager.clone();
                                let jid = job_id_task.clone();
                                restore_zip64_from_telegram_with_workers(
                                    &client,
                                    peer,
                                    &manifest,
                                    &out_dir,
                                    &staging_dir,
                                    pass.as_deref(),
                                    download_workers,
                                    Some(cancel),
                                    move |seg_idx, total_segs, got, _seg_total| {
                                        let elapsed = start.elapsed().as_secs_f64().max(0.05);
                                        mgr.update(&jid, |j| {
                                            j.phase = format!(
                                                "Downloading segment #{seg_idx:03}/{total_segs}"
                                            );
                                            j.current_segment = seg_idx;
                                            j.bytes_processed = got;
                                            j.speed_bps = (got as f64 / elapsed) as u64;
                                        });
                                    },
                                )
                                .await
                                .map(|rep| {
                                    (
                                        rep.files_extracted,
                                        rep.dirs_created,
                                        rep.total_bytes_written,
                                    )
                                })
                                .map_err(|e| e.to_string())
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    }
                    Err(e) => Err(e.to_string()),
                }
            };

            match res {
                Ok((files, dirs, written)) => {
                    manager.update(&job_id_task, |j| {
                        j.state = JobState::Completed;
                        j.phase = format!(
                            "Restored {files} files, {dirs} dirs with full NTFS timestamps"
                        );
                        j.files_processed = files;
                        j.dirs_processed = dirs;
                        j.bytes_processed = written;
                        j.bytes_total = written;
                        j.finished_at = Some(unix_now());
                    });
                }
                Err(err) => {
                    let is_cancel = err.to_lowercase().contains("cancel");
                    manager.update(&job_id_task, |j| {
                        j.state = if is_cancel {
                            JobState::Cancelled
                        } else {
                            JobState::Failed
                        };
                        j.phase = if is_cancel {
                            "Cancelled".into()
                        } else {
                            "Failed".into()
                        };
                        if !is_cancel {
                            j.error = Some(err);
                        }
                        j.finished_at = Some(unix_now());
                    });
                }
            }
        });

        self.attach_handle(&job_id, handle.abort_handle());
        Ok(info)
    }
}

fn normalize_source_key_path(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        let trimmed = raw.trim_end_matches(['/', '\\']);
        if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
            return format!("{trimmed}\\");
        }
        if trimmed.is_empty() {
            raw
        } else {
            trimmed.to_string()
        }
    } else {
        let trimmed = raw.trim_end_matches('/');
        if trimmed.is_empty() {
            "/".to_string()
        } else {
            trimmed.to_string()
        }
    }
}

fn probe_source_path_readable(path: &std::path::Path) -> std::result::Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            format!(
                "Không có quyền truy cập '{}' (Permission denied). Trên Linux, hãy mount ổ đĩa kèm quyền đọc/ghi trước.",
                path.display()
            )
        } else {
            format!("Không thể đọc '{}': {e}", path.display())
        }
    })?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "Đường dẫn nguồn '{}' là symlink; hãy chọn trực tiếp thư mục hoặc tệp đích.",
            path.display()
        ));
    }
    if meta.is_dir() {
        fs::read_dir(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                format!(
                    "Không có quyền đọc thư mục '{}' (Permission denied). Trên Linux, hãy kiểm tra quyền truy cập hoặc mount ổ đĩa trước khi sao lưu.",
                    path.display()
                )
            } else {
                format!("Không thể mở thư mục '{}': {e}", path.display())
            }
        })?;
    } else if meta.is_file() {
        fs::File::open(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                format!(
                    "Không có quyền đọc tệp '{}' (Permission denied).",
                    path.display()
                )
            } else {
                format!("Không thể mở tệp '{}': {e}", path.display())
            }
        })?;
    } else {
        return Err(format!(
            "Tệp đặc biệt '{}' (FIFO/socket/device) không được hỗ trợ để sao lưu.",
            path.display()
        ));
    }
    Ok(())
}

fn probe_output_dir_writable(dir: &std::path::Path) -> std::result::Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            format!(
                "Không có quyền ghi vào '{}' (Permission denied). Trên Linux, hãy mount phân vùng với quyền ghi hoặc chọn thư mục khác (vd trong ~/ ).",
                dir.display()
            )
        } else {
            format!("Không thể tạo thư mục khôi phục '{}': {e}", dir.display())
        }
    })?;
    let probe = dir.join(format!(".streamvault_write_probe_{}", Uuid::new_v4()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe);
            Ok(())
        }
        Err(e) => {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                Err(format!(
                    "Không có quyền ghi vào '{}' (ổ đĩa chỉ đọc hoặc cần quyền mount). Trên Linux, kiểm tra quyền/udisks trước khi khôi phục.",
                    dir.display()
                ))
            } else {
                Err(format!(
                    "Thư mục khôi phục '{}' không thể ghi: {e}",
                    dir.display()
                ))
            }
        }
    }
}

fn file_timestamps_secs(meta: &fs::Metadata) -> (i64, i64) {
    let now = unix_now();
    let created = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(now);
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(now);
    (created, modified)
}
