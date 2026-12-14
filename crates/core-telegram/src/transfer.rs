use core_archive::error::{ArchiveError, Result as ArchiveResult};
use core_archive::extract::{extract_zip64_reader, ExtractReport, SegmentedReader};
use core_archive::manifest::{to_hex_lower, ArchiveManifest};
use core_archive::pingpong::SegmentSink;
use core_catalog::models::RemoteSegment;
use core_catalog::CatalogStore;
use futures_util::stream::FuturesUnordered;
use futures_util::StreamExt;
use grammers_client::media::Uploaded;
use grammers_client::message::InputMessage;
use grammers_client::Client;
use grammers_mtsender::InvocationError;
use grammers_session::types::PeerRef;
use grammers_tl_types as tl;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tracing::{info, warn};

use crate::error::{Result, TelegramError};
use crate::interop::{encode_mahmud_caption, to_epoch_ms, MahmudFileManifest};

/// Maximum Telegram MTProto file upload/download part size (512 KiB).
pub const MTPROTO_PART_SIZE: usize = 512 * 1024;
/// Telegram threshold above which `upload.saveBigFilePart` must be used (10 MiB).
pub const BIG_FILE_THRESHOLD: usize = 10 * 1024 * 1024;
/// Safe single-message uncompressed file cap for non-Premium accounts (1,900 MiB).
pub const SAFE_FREE_FILE_SEGMENT: u64 = 1_900 * 1024 * 1024;
const MAX_RPC_ATTEMPTS: usize = 6;

/// Live telemetry event emitted while [`TelegramSegmentSink`] streams segments to Telegram.
#[derive(Debug, Clone)]
pub enum SegmentUploadEvent {
    PartProgress {
        segment_index: u32,
        segment_bytes_sent: u64,
        segment_total_bytes: u64,
    },
    SegmentResumed {
        segment_index: u32,
        telegram_msg_id: i32,
        bytes: u64,
    },
    SegmentCompleted {
        segment_index: u32,
        telegram_msg_id: i32,
        bytes: u64,
        sha256: String,
    },
}

fn is_cancelled(cancel: &Option<Arc<AtomicBool>>) -> bool {
    cancel
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
}

fn is_non_retryable_rpc(name: &str) -> bool {
    matches!(
        name,
        "CHANNEL_INVALID"
            | "CHANNEL_PRIVATE"
            | "CHAT_WRITE_FORBIDDEN"
            | "PEER_ID_INVALID"
            | "USER_BANNED_IN_CHANNEL"
            | "FILE_PARTS_INVALID"
            | "FILE_PART_SIZE_INVALID"
            | "FILE_PART_EMPTY"
            | "MESSAGE_TOO_LONG"
            | "MEDIA_CAPTION_TOO_LONG"
            | "AUTH_KEY_UNREGISTERED"
            | "SESSION_REVOKED"
    )
}

async fn wait_cancelled(cancel: &Option<Arc<AtomicBool>>, notify: &Option<Arc<Notify>>) {
    if is_cancelled(cancel) {
        return;
    }
    if let Some(n) = notify {
        loop {
            let notified = n.notified();
            if is_cancelled(cancel) {
                return;
            }
            notified.await;
            if is_cancelled(cancel) {
                return;
            }
        }
    } else if cancel.is_some() {
        loop {
            tokio::time::sleep(Duration::from_millis(120)).await;
            if is_cancelled(cancel) {
                return;
            }
        }
    } else {
        std::future::pending::<()>().await;
    }
}

async fn sleep_cancellable(
    duration: Duration,
    cancel: &Option<Arc<AtomicBool>>,
    notify: &Option<Arc<Notify>>,
) -> Result<()> {
    if is_cancelled(cancel) {
        return Err(TelegramError::Cancelled);
    }
    tokio::select! {
        _ = wait_cancelled(cancel, notify) => Err(TelegramError::Cancelled),
        _ = tokio::time::sleep(duration) => Ok(()),
    }
}

/// Invoke an MTProto RPC with instant cancellation, automatic `FLOOD_WAIT` sleeping,
/// fast-fail on permanent 400 errors, and exponential retry backoff on transient errors.
pub async fn invoke_with_retry<R: tl::RemoteCall>(
    client: &Client,
    request: &R,
    cancel: &Option<Arc<AtomicBool>>,
) -> Result<R::Return> {
    invoke_with_retry_notified(client, request, cancel, &None).await
}

pub async fn invoke_with_retry_notified<R: tl::RemoteCall>(
    client: &Client,
    request: &R,
    cancel: &Option<Arc<AtomicBool>>,
    cancel_notify: &Option<Arc<Notify>>,
) -> Result<R::Return> {
    let mut attempt = 0usize;
    loop {
        if is_cancelled(cancel) {
            return Err(TelegramError::Cancelled);
        }
        let call_res = tokio::select! {
            biased;
            _ = wait_cancelled(cancel, cancel_notify) => return Err(TelegramError::Cancelled),
            res = client.invoke(request) => res,
        };
        match call_res {
            Ok(resp) => return Ok(resp),
            Err(InvocationError::Rpc(rpc))
                if rpc.name == "FLOOD_WAIT" || rpc.name == "SLOWMODE_WAIT" =>
            {
                let wait_secs = u64::from(rpc.value.unwrap_or(5)) + 1;
                warn!(
                    "Telegram {} — sleeping {}s before retry",
                    rpc.name, wait_secs
                );
                sleep_cancellable(Duration::from_secs(wait_secs), cancel, cancel_notify).await?;
            }
            Err(InvocationError::Rpc(rpc)) if is_non_retryable_rpc(&rpc.name) => {
                return Err(TelegramError::Rpc(InvocationError::Rpc(rpc).to_string()));
            }
            Err(err) => {
                attempt += 1;
                if attempt >= MAX_RPC_ATTEMPTS {
                    return Err(TelegramError::Rpc(err.to_string()));
                }
                let backoff = Duration::from_secs(1u64 << attempt.min(4));
                warn!(
                    "Telegram RPC transient error (attempt {attempt}/{MAX_RPC_ATTEMPTS}): {err}; retrying in {:?}",
                    backoff
                );
                sleep_cancellable(backoff, cancel, cancel_notify).await?;
            }
        }
    }
}

async fn send_message_with_retry(
    client: &Client,
    peer: PeerRef,
    caption: &str,
    uploaded: &Uploaded,
    cancel: &Option<Arc<AtomicBool>>,
    cancel_notify: &Option<Arc<Notify>>,
) -> Result<i32> {
    let mut attempt = 0usize;
    loop {
        if is_cancelled(cancel) {
            return Err(TelegramError::Cancelled);
        }
        let msg_req = InputMessage::new()
            .text(caption.to_string())
            .document(uploaded.clone())
            .silent(true);
        let send_res = tokio::select! {
            biased;
            _ = wait_cancelled(cancel, cancel_notify) => return Err(TelegramError::Cancelled),
            res = client.send_message(peer, msg_req) => res,
        };
        match send_res {
            Ok(msg) => return Ok(msg.id()),
            Err(InvocationError::Rpc(rpc))
                if rpc.name == "FLOOD_WAIT" || rpc.name == "SLOWMODE_WAIT" =>
            {
                let wait_secs = u64::from(rpc.value.unwrap_or(5)) + 1;
                sleep_cancellable(Duration::from_secs(wait_secs), cancel, cancel_notify).await?;
            }
            Err(InvocationError::Rpc(rpc)) if is_non_retryable_rpc(&rpc.name) => {
                return Err(TelegramError::Rpc(InvocationError::Rpc(rpc).to_string()));
            }
            Err(err) => {
                attempt += 1;
                if attempt >= MAX_RPC_ATTEMPTS {
                    return Err(TelegramError::Rpc(err.to_string()));
                }
                sleep_cancellable(
                    Duration::from_secs(1u64 << attempt.min(4)),
                    cancel,
                    cancel_notify,
                )
                .await?;
            }
        }
    }
}

fn random_i64() -> Result<i64> {
    let mut bytes = [0u8; 8];
    getrandom::getrandom(&mut bytes).map_err(|e| TelegramError::Rpc(format!("RNG failed: {e}")))?;
    Ok(i64::from_le_bytes(bytes))
}

/// Upload raw RAM bytes straight to Telegram via concurrent 512 KiB `upload.saveBigFilePart`
/// (or `upload.saveFilePart` with MD5 for files <= 10 MiB), with per-part FloodWait recovery,
/// instant cancellation, real-time progress callback, and zero full-buffer cloning.
pub async fn upload_bytes_concurrent<F>(
    client: &Client,
    file_name: String,
    data: &[u8],
    workers: usize,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: F,
) -> Result<Uploaded>
where
    F: Fn(u64, u64) + Send + Sync,
{
    upload_bytes_concurrent_notified(client, file_name, data, workers, cancel, None, on_progress)
        .await
}

#[allow(clippy::too_many_arguments)]
pub async fn upload_bytes_concurrent_notified<F>(
    client: &Client,
    file_name: String,
    data: &[u8],
    workers: usize,
    cancel: Option<Arc<AtomicBool>>,
    cancel_notify: Option<Arc<Notify>>,
    on_progress: F,
) -> Result<Uploaded>
where
    F: Fn(u64, u64) + Send + Sync,
{
    let total_bytes = data.len() as u64;
    let total_parts = data.len().div_ceil(MTPROTO_PART_SIZE).max(1) as i32;
    let file_id = random_i64()?;
    let is_big = data.len() > BIG_FILE_THRESHOLD;
    let worker_count = workers.clamp(1, 8);

    if is_big {
        let next_part = Arc::new(AtomicU64::new(0));
        let sent_bytes = Arc::new(AtomicU64::new(0));
        let on_progress = &on_progress;
        let mut tasks = FuturesUnordered::new();

        for _ in 0..worker_count {
            let next_part = Arc::clone(&next_part);
            let sent_bytes = Arc::clone(&sent_bytes);
            let cancel = cancel.clone();
            let cancel_notify = cancel_notify.clone();
            tasks.push(async move {
                loop {
                    if is_cancelled(&cancel) {
                        return Err(TelegramError::Cancelled);
                    }
                    let part_idx = next_part.fetch_add(1, Ordering::Relaxed) as usize;
                    if part_idx >= total_parts as usize {
                        return Ok(());
                    }
                    let start = part_idx * MTPROTO_PART_SIZE;
                    let end = (start + MTPROTO_PART_SIZE).min(data.len());
                    let chunk = data[start..end].to_vec();
                    let chunk_len = chunk.len() as u64;

                    let req = tl::functions::upload::SaveBigFilePart {
                        file_id,
                        file_part: part_idx as i32,
                        file_total_parts: total_parts,
                        bytes: chunk,
                    };
                    let ok =
                        invoke_with_retry_notified(client, &req, &cancel, &cancel_notify).await?;
                    if !ok {
                        return Err(TelegramError::Rpc(format!(
                            "saveBigFilePart returned false on part {part_idx}/{total_parts}"
                        )));
                    }
                    let done = sent_bytes.fetch_add(chunk_len, Ordering::Relaxed) + chunk_len;
                    on_progress(done.min(total_bytes), total_bytes);
                }
            });
        }

        while let Some(res) = tasks.next().await {
            res?;
        }

        Ok(Uploaded::from_raw(
            tl::types::InputFileBig {
                id: file_id,
                parts: total_parts,
                name: file_name,
            }
            .into(),
        ))
    } else {
        let mut md5_ctx = md5::Context::new();
        let mut sent = 0u64;
        for part_idx in 0..(total_parts as usize) {
            if is_cancelled(&cancel) {
                return Err(TelegramError::Cancelled);
            }
            let start = part_idx * MTPROTO_PART_SIZE;
            let end = (start + MTPROTO_PART_SIZE).min(data.len());
            let slice = if start < data.len() {
                &data[start..end]
            } else {
                &[]
            };
            md5_ctx.consume(slice);

            let req = tl::functions::upload::SaveFilePart {
                file_id,
                file_part: part_idx as i32,
                bytes: slice.to_vec(),
            };
            let ok = invoke_with_retry_notified(client, &req, &cancel, &cancel_notify).await?;
            if !ok {
                return Err(TelegramError::Rpc(format!(
                    "saveFilePart returned false on part {part_idx}/{total_parts}"
                )));
            }
            sent += slice.len() as u64;
            on_progress(sent.min(total_bytes), total_bytes);
        }

        Ok(Uploaded::from_raw(
            tl::types::InputFile {
                id: file_id,
                parts: total_parts,
                name: file_name,
                md5_checksum: format!("{:x}", md5_ctx.finalize()),
            }
            .into(),
        ))
    }
}

/// Stream an uncompressed local file from disk directly into Telegram in 512 KiB chunks
/// (zero full-file RAM allocation!). Automatically splits files larger than `max_segment_bytes`
/// (1,900 MiB default) into sequential parts, computes SHA-256 on the fly, and attaches
/// `Mahmud0808/TeleDrive`-compatible `td1:{...}` captions when `write_mahmud_caption` is true.
#[allow(clippy::too_many_arguments)]
pub async fn upload_file_streaming_to_telegram<F>(
    client: &Client,
    peer: PeerRef,
    local_path: &Path,
    file_id: &str,
    file_name: &str,
    folder_path: &str,
    mime_type: &str,
    workers: usize,
    max_segment_bytes: u64,
    write_mahmud_caption: bool,
    created_at_secs: i64,
    modified_at_secs: i64,
    cancel: Option<Arc<AtomicBool>>,
    cancel_notify: Option<Arc<Notify>>,
    on_progress: F,
) -> Result<(Vec<RemoteSegment>, String, u64)>
where
    F: Fn(u64, u64) + Send + Sync,
{
    let meta = fs::metadata(local_path)?;
    let total_size = meta.len();
    let seg_cap = max_segment_bytes.max(10 * 1024 * 1024);

    // Compute whole-file SHA-256 while streaming slices from disk
    let mut full_hasher = Sha256::new();
    let part_count = if total_size == 0 {
        1usize
    } else {
        total_size.div_ceil(seg_cap) as usize
    };
    let mut remote_segments = Vec::with_capacity(part_count);
    let mut total_uploaded = 0u64;

    for seg_idx in 0..part_count {
        if is_cancelled(&cancel) {
            return Err(TelegramError::Cancelled);
        }
        let seg_offset = seg_idx as u64 * seg_cap;
        let seg_len = if total_size == 0 {
            0
        } else {
            (total_size - seg_offset).min(seg_cap)
        };
        let seg_file_name = if part_count > 1 {
            format!("{file_name}.part{:03}", seg_idx + 1)
        } else {
            file_name.to_string()
        };

        let tg_file_id = random_i64()?;
        let total_parts = (seg_len as usize).div_ceil(MTPROTO_PART_SIZE).max(1) as i32;
        let is_big = seg_len > BIG_FILE_THRESHOLD as u64;
        let mut seg_hasher = Sha256::new();

        let uploaded = if is_big {
            // Pre-hash this segment & stream in parallel 512 KiB workers reading exact file offsets
            let worker_count = workers.clamp(1, 8);
            let next_part = Arc::new(AtomicU64::new(0));
            let seg_sent = Arc::new(AtomicU64::new(0));
            let base_uploaded = total_uploaded;
            let on_progress = &on_progress;
            let path_buf = local_path.to_path_buf();

            // Sequential streaming pass into hasher first (fast OS page-cache read, ~1-2 GB/s)
            {
                let mut f = File::open(&path_buf)?;
                f.seek(SeekFrom::Start(seg_offset))?;
                let mut left = seg_len;
                let mut buf = vec![0u8; MTPROTO_PART_SIZE];
                while left > 0 {
                    if is_cancelled(&cancel) {
                        return Err(TelegramError::Cancelled);
                    }
                    let to_read = (left as usize).min(buf.len());
                    f.read_exact(&mut buf[..to_read])?;
                    seg_hasher.update(&buf[..to_read]);
                    full_hasher.update(&buf[..to_read]);
                    left -= to_read as u64;
                }
            }

            let mut tasks = FuturesUnordered::new();
            for _ in 0..worker_count {
                let next_part = Arc::clone(&next_part);
                let seg_sent = Arc::clone(&seg_sent);
                let cancel = cancel.clone();
                let cancel_notify = cancel_notify.clone();
                let path_clone = path_buf.clone();
                tasks.push(async move {
                    loop {
                        if is_cancelled(&cancel) {
                            return Err(TelegramError::Cancelled);
                        }
                        let part_idx = next_part.fetch_add(1, Ordering::Relaxed) as usize;
                        if part_idx >= total_parts as usize {
                            return Ok(());
                        }
                        let rel_off = part_idx as u64 * MTPROTO_PART_SIZE as u64;
                        let part_len = (seg_len.saturating_sub(rel_off)).min(MTPROTO_PART_SIZE as u64) as usize;
                        let abs_off = seg_offset + rel_off;

                        let chunk = tokio::task::spawn_blocking({
                            let p = path_clone.clone();
                            move || -> std::io::Result<Vec<u8>> {
                                let mut f = File::open(p)?;
                                f.seek(SeekFrom::Start(abs_off))?;
                                let mut buf = vec![0u8; part_len];
                                f.read_exact(&mut buf)?;
                                Ok(buf)
                            }
                        })
                        .await
                        .map_err(|e| TelegramError::Rpc(e.to_string()))??;

                        let req = tl::functions::upload::SaveBigFilePart {
                            file_id: tg_file_id,
                            file_part: part_idx as i32,
                            file_total_parts: total_parts,
                            bytes: chunk,
                        };
                        let ok =
                            invoke_with_retry_notified(client, &req, &cancel, &cancel_notify)
                                .await?;
                        if !ok {
                            return Err(TelegramError::Rpc(format!(
                                "saveBigFilePart returned false on part {part_idx}/{total_parts}"
                            )));
                        }
                        let done =
                            seg_sent.fetch_add(part_len as u64, Ordering::Relaxed) + part_len as u64;
                        on_progress((base_uploaded + done).min(total_size), total_size);
                    }
                });
            }
            while let Some(res) = tasks.next().await {
                res?;
            }
            Uploaded::from_raw(
                tl::types::InputFileBig {
                    id: tg_file_id,
                    parts: total_parts,
                    name: seg_file_name.clone(),
                }
                .into(),
            )
        } else {
            // <= 10 MiB: single sequential read + MD5 + SHA-256 + upload.saveFilePart
            let mut f = File::open(local_path)?;
            f.seek(SeekFrom::Start(seg_offset))?;
            let mut md5_ctx = md5::Context::new();
            let mut left = seg_len;

            for part_idx in 0..(total_parts as usize) {
                if is_cancelled(&cancel) {
                    return Err(TelegramError::Cancelled);
                }
                let to_read = (left as usize).min(MTPROTO_PART_SIZE);
                let mut buf = vec![0u8; to_read];
                if to_read > 0 {
                    f.read_exact(&mut buf)?;
                }
                md5_ctx.consume(&buf);
                seg_hasher.update(&buf);
                full_hasher.update(&buf);
                left = left.saturating_sub(to_read as u64);

                let req = tl::functions::upload::SaveFilePart {
                    file_id: tg_file_id,
                    file_part: part_idx as i32,
                    bytes: buf,
                };
                let ok =
                    invoke_with_retry_notified(client, &req, &cancel, &cancel_notify).await?;
                if !ok {
                    return Err(TelegramError::Rpc(format!(
                        "saveFilePart returned false on part {part_idx}/{total_parts}"
                    )));
                }
                total_uploaded += to_read as u64;
                on_progress(total_uploaded.min(total_size), total_size);
            }

            Uploaded::from_raw(
                tl::types::InputFile {
                    id: tg_file_id,
                    parts: total_parts,
                    name: seg_file_name.clone(),
                    md5_checksum: format!("{:x}", md5_ctx.finalize()),
                }
                .into(),
            )
        };

        if is_big {
            total_uploaded += seg_len;
        }
        let seg_sha = to_hex_lower(&seg_hasher.finalize());

        let caption = if write_mahmud_caption {
            let manifest = MahmudFileManifest {
                version: if part_count > 1 { 2 } else { 1 },
                file_id: file_id.to_string(),
                name: file_name.to_string(),
                folder_path: folder_path.to_string(),
                folder_id: None,
                mime_type: mime_type.to_string(),
                size_bytes: total_size as i64,
                content_hash: if part_count == 1 {
                    Some(seg_sha.clone())
                } else {
                    None
                },
                hidden: false,
                archived: false,
                favorite: false,
                trashed_at: None,
                encrypted: false,
                created_at: to_epoch_ms(created_at_secs),
                modified_at: to_epoch_ms(modified_at_secs),
                part_count: if part_count > 1 { part_count as u32 } else { 0 },
                part_index: if part_count > 1 { seg_idx as u32 } else { 0 },
                part_offset: if part_count > 1 { seg_offset as i64 } else { 0 },
                part_size: if part_count > 1 { seg_len as i64 } else { 0 },
            };
            encode_mahmud_caption(&manifest)
        } else {
            format!("[StreamVault File] {seg_file_name}\nsha256:{seg_sha}")
        };

        let msg_id = send_message_with_retry(
            client,
            peer,
            &caption,
            &uploaded,
            &cancel,
            &cancel_notify,
        )
        .await?;

        remote_segments.push(RemoteSegment {
            index: (seg_idx + 1) as u32,
            offset: seg_offset,
            size: seg_len,
            sha256: seg_sha,
            file_name: seg_file_name,
            telegram_msg_id: Some(msg_id),
            local_path: None,
        });
    }

    let full_sha = to_hex_lower(&full_hasher.finalize());
    Ok((remote_segments, full_sha, total_size))
}

/// Configuration for [`TelegramSegmentSink`].
pub struct TelegramSinkConfig {
    pub runtime: Handle,
    pub client: Client,
    pub peer: PeerRef,
    pub vault_id: String,
    pub archive_name: String,
    pub source_path: String,
    pub segment_size: usize,
    pub job_key: String,
    pub encrypted: bool,
    pub workers: usize,
    pub catalog: Option<CatalogStore>,
    pub cancel: Option<Arc<AtomicBool>>,
    pub cancel_notify: Option<Arc<Notify>>,
    pub on_event: Option<Arc<dyn Fn(SegmentUploadEvent) + Send + Sync>>,
}

/// Zero-disk [`SegmentSink`] streaming completed Ping-Pong RAM segments directly into a
/// Telegram channel / Saved Messages chat with FloodWait resilience, instant cancel, and checkpoint resume.
pub struct TelegramSegmentSink {
    cfg: TelegramSinkConfig,
}

impl TelegramSegmentSink {
    pub fn new(cfg: TelegramSinkConfig) -> Self {
        Self { cfg }
    }
}

impl SegmentSink for TelegramSegmentSink {
    fn on_segment(
        &mut self,
        index: u32,
        offset: u64,
        data: &[u8],
        plain_sha256: &str,
    ) -> ArchiveResult<Option<String>> {
        if is_cancelled(&self.cfg.cancel) {
            return Err(ArchiveError::Cancelled);
        }

        let file_name = if self.cfg.encrypted {
            format!("{}.zip.{index:03}.enc", self.cfg.archive_name)
        } else {
            format!("{}.zip.{index:03}", self.cfg.archive_name)
        };

        // Crash-proof resume: skip re-uploading segments already confirmed in checkpoint store!
        if let Some(catalog) = self.cfg.catalog.as_ref() {
            if let Some(cp_seg) = catalog.get_checkpoint_segment(&self.cfg.job_key, index) {
                if cp_seg.sha256 == plain_sha256 {
                    if let Some(msg_id) = cp_seg.telegram_msg_id {
                        info!(
                            "Skipping already-uploaded segment #{index:03} (checkpoint msg_id={msg_id})"
                        );
                        if let Some(cb) = self.cfg.on_event.as_ref() {
                            cb(SegmentUploadEvent::SegmentResumed {
                                segment_index: index,
                                telegram_msg_id: msg_id,
                                bytes: data.len() as u64,
                            });
                        }
                        return Ok(Some(format!("tg:{msg_id}:{file_name}")));
                    }
                }
            }
        }

        let client = self.cfg.client.clone();
        let peer = self.cfg.peer;
        let workers = self.cfg.workers;
        let cancel = self.cfg.cancel.clone();
        let cancel_notify = self.cfg.cancel_notify.clone();
        let on_event = self.cfg.on_event.clone();
        let caption = format!(
            "[StreamVault] {file_name}\nseg:{index}\noffset:{offset}\nsha256:{plain_sha256}"
        );
        let fname_for_upload = file_name.clone();

        let msg_id: i32 = self
            .cfg
            .runtime
            .block_on(async move {
                let uploaded = upload_bytes_concurrent_notified(
                    &client,
                    fname_for_upload,
                    data,
                    workers,
                    cancel.clone(),
                    cancel_notify.clone(),
                    move |sent, total| {
                        if let Some(cb) = on_event.as_ref() {
                            cb(SegmentUploadEvent::PartProgress {
                                segment_index: index,
                                segment_bytes_sent: sent,
                                segment_total_bytes: total,
                            });
                        }
                    },
                )
                .await?;

                send_message_with_retry(
                    &client,
                    peer,
                    &caption,
                    &uploaded,
                    &cancel,
                    &cancel_notify,
                )
                .await
            })
            .map_err(|e| match e {
                TelegramError::Cancelled => ArchiveError::Cancelled,
                other => ArchiveError::SinkFailed(other.to_string()),
            })?;

        if let Some(catalog) = self.cfg.catalog.as_ref() {
            let _ = catalog.record_checkpoint_segment(
                &self.cfg.job_key,
                &self.cfg.vault_id,
                &self.cfg.archive_name,
                &self.cfg.source_path,
                self.cfg.segment_size,
                RemoteSegment {
                    index,
                    offset,
                    size: data.len() as u64,
                    sha256: plain_sha256.to_string(),
                    file_name: file_name.clone(),
                    telegram_msg_id: Some(msg_id),
                    local_path: None,
                },
            );
        }

        if let Some(cb) = self.cfg.on_event.as_ref() {
            cb(SegmentUploadEvent::SegmentCompleted {
                segment_index: index,
                telegram_msg_id: msg_id,
                bytes: data.len() as u64,
                sha256: plain_sha256.to_string(),
            });
        }

        Ok(Some(format!("tg:{msg_id}:{file_name}")))
    }
}

/// Download a Telegram message's attached document into memory (ideal for manifests & catalogs).
pub async fn download_message_bytes(
    client: &Client,
    peer: PeerRef,
    message_id: i32,
) -> Result<Vec<u8>> {
    let msgs = client
        .get_messages_by_id(peer, &[message_id])
        .await
        .map_err(|e| TelegramError::Rpc(e.to_string()))?;
    let msg = msgs
        .into_iter()
        .flatten()
        .next()
        .ok_or(TelegramError::MediaNotFound(message_id))?;
    let media = msg
        .media()
        .ok_or(TelegramError::MediaNotFound(message_id))?;

    let mut out = Vec::new();
    let mut download = client.iter_download(&media).chunk_size(MTPROTO_PART_SIZE as i32);
    while let Some(chunk) = download
        .next()
        .await
        .map_err(|e| TelegramError::Rpc(e.to_string()))?
    {
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Download a Telegram message's attached document to disk with live progress & instant cancellation.
pub async fn download_message_to_file<F>(
    client: &Client,
    peer: PeerRef,
    message_id: i32,
    dest_path: &Path,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: F,
) -> Result<u64>
where
    F: Fn(u64, u64),
{
    let msgs = client
        .get_messages_by_id(peer, &[message_id])
        .await
        .map_err(|e| TelegramError::Rpc(e.to_string()))?;
    let msg = msgs
        .into_iter()
        .flatten()
        .next()
        .ok_or(TelegramError::MediaNotFound(message_id))?;
    let media = msg
        .media()
        .ok_or(TelegramError::MediaNotFound(message_id))?;
    let expected_total = media.size().unwrap_or(0) as u64;

    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let mut file = File::create(dest_path)?;
    let mut written = 0u64;
    let mut download = client.iter_download(&media).chunk_size(MTPROTO_PART_SIZE as i32);
    while let Some(chunk) = download
        .next()
        .await
        .map_err(|e| TelegramError::Rpc(e.to_string()))?
    {
        if is_cancelled(&cancel) {
            return Err(TelegramError::Cancelled);
        }
        file.write_all(&chunk)?;
        written += chunk.len() as u64;
        on_progress(written, expected_total.max(written));
    }
    file.flush()?;
    Ok(written)
}

/// Stream an exact byte range `[start..=end]` directly from a Telegram media message
/// (enables instant HTTP `206 Partial Content` video scrubbing & media preview).
pub async fn download_message_range(
    client: &Client,
    peer: PeerRef,
    message_id: i32,
    start: u64,
    end_inclusive: u64,
) -> Result<(Vec<u8>, u64)> {
    let msgs = client
        .get_messages_by_id(peer, &[message_id])
        .await
        .map_err(|e| TelegramError::Rpc(e.to_string()))?;
    let msg = msgs
        .into_iter()
        .flatten()
        .next()
        .ok_or(TelegramError::MediaNotFound(message_id))?;
    let media = msg
        .media()
        .ok_or(TelegramError::MediaNotFound(message_id))?;
    let total_size = media.size().unwrap_or(0) as u64;
    if total_size == 0 || start >= total_size {
        return Ok((Vec::new(), total_size));
    }
    let clamped_end = end_inclusive.min(total_size - 1);
    let wanted_len = (clamped_end - start + 1) as usize;

    let chunk_sz = MTPROTO_PART_SIZE as u64;
    let skip_chunks = (start / chunk_sz) as i32;
    let mut trim_leading = (start % chunk_sz) as usize;

    let mut out = Vec::with_capacity(wanted_len);
    let mut download = client
        .iter_download(&media)
        .chunk_size(MTPROTO_PART_SIZE as i32)
        .skip_chunks(skip_chunks);

    while out.len() < wanted_len {
        let Some(chunk) = download
            .next()
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?
        else {
            break;
        };
        let slice = if trim_leading > 0 {
            let skip = trim_leading.min(chunk.len());
            trim_leading = 0;
            &chunk[skip..]
        } else {
            &chunk[..]
        };
        let take = (wanted_len - out.len()).min(slice.len());
        out.extend_from_slice(&slice[..take]);
    }
    Ok((out, total_size))
}

/// Download a segmented ZIP64 backup from Telegram, verify every segment's SHA-256 (and optional
/// AES-256-GCM decryption), extract directly via `SegmentedReader` with 100% NTFS timestamp
/// restoration, and remove temporary downloaded segments afterwards.
#[allow(clippy::too_many_arguments)]
pub async fn restore_zip64_from_telegram<F>(
    client: &Client,
    peer: PeerRef,
    manifest: &ArchiveManifest,
    output_dir: &Path,
    staging_dir: &Path,
    passphrase: Option<&str>,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: F,
) -> Result<ExtractReport>
where
    F: Fn(u32, usize, u64, u64),
{
    fs::create_dir_all(staging_dir)?;
    let mut local_manifest = manifest.clone();
    let total_segments = local_manifest.segments.len();

    for seg in &mut local_manifest.segments {
        if is_cancelled(&cancel) {
            return Err(TelegramError::Cancelled);
        }
        let msg_id = seg.telegram_msg_id.ok_or_else(|| {
            TelegramError::PeerNotFound(format!("segment #{} missing telegram_msg_id", seg.index))
        })?;
        let local_name = format!("{}.zip.{:03}", local_manifest.archive_name, seg.index);
        let dest_file = staging_dir.join(&local_name);
        let seg_idx = seg.index;

        download_message_to_file(
            client,
            peer,
            msg_id,
            &dest_file,
            cancel.clone(),
            |got, total| on_progress(seg_idx, total_segments, got, total),
        )
        .await?;

        seg.target = Some(local_name);
    }

    let manifest_path = staging_dir.join(format!("{}.manifest.json", local_manifest.archive_name));
    local_manifest.save_to_file(&manifest_path)?;

    let out_dir = output_dir.to_path_buf();
    let pass = passphrase.map(ToString::to_string);
    let mpath = manifest_path.clone();

    let extract_res = tokio::task::spawn_blocking(move || -> core_archive::error::Result<ExtractReport> {
        let (mut reader, _) =
            SegmentedReader::from_manifest_with_passphrase(&mpath, true, pass.as_deref())?;
        extract_zip64_reader(&mut reader, &out_dir)
    })
    .await
    .map_err(|e| TelegramError::Rpc(format!("extract worker join error: {e}")))?;

    let _ = fs::remove_dir_all(staging_dir);
    Ok(extract_res?)
}
