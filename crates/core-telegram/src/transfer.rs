use core_archive::crypto::{
    blinded_blob_name, encrypt_svef_stream, svef_encrypted_size, SVEF_DEFAULT_CHUNK_KIB,
};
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
    /// Checkpoint segment at `from_index` diverged from the current byte stream; stale
    /// segments at or after `from_index` were discarded and will be re-uploaded.
    SegmentInvalidated { from_index: u32 },
    /// Telegram returned `FLOOD_WAIT`; sleeping for `secs` seconds before retry.
    FloodWait { secs: u64 },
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
            | "FILE_PART_MISSING"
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
    invoke_with_retry_full(client, request, cancel, cancel_notify, &None).await
}

/// Full variant of [`invoke_with_retry_notified`] that also calls `on_flood(wait_secs)` whenever
/// a `FLOOD_WAIT` or `SLOWMODE_WAIT` is encountered, so callers can surface it in the UI.
pub async fn invoke_with_retry_full<R: tl::RemoteCall>(
    client: &Client,
    request: &R,
    cancel: &Option<Arc<AtomicBool>>,
    cancel_notify: &Option<Arc<Notify>>,
    on_flood: &Option<Arc<dyn Fn(u64) + Send + Sync>>,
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
                if let Some(cb) = on_flood.as_ref() {
                    cb(wait_secs);
                }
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

enum SendMediaError {
    PartMissing(u32),
    Other(TelegramError),
}

async fn send_message_attempt(
    client: &Client,
    peer: PeerRef,
    caption: &str,
    uploaded: &Uploaded,
    cancel: &Option<Arc<AtomicBool>>,
    cancel_notify: &Option<Arc<Notify>>,
    on_flood: &Option<Arc<dyn Fn(u64) + Send + Sync>>,
) -> std::result::Result<i32, SendMediaError> {
    let mut attempt = 0usize;
    loop {
        if is_cancelled(cancel) {
            return Err(SendMediaError::Other(TelegramError::Cancelled));
        }
        let msg_req = InputMessage::new()
            .text(caption.to_string())
            .document(uploaded.clone())
            .silent(true);
        let send_res = tokio::select! {
            biased;
            _ = wait_cancelled(cancel, cancel_notify) => {
                return Err(SendMediaError::Other(TelegramError::Cancelled));
            }
            res = client.send_message(peer, msg_req) => res,
        };
        match send_res {
            Ok(msg) => return Ok(msg.id()),
            Err(InvocationError::Rpc(rpc))
                if rpc.name == "FLOOD_WAIT" || rpc.name == "SLOWMODE_WAIT" =>
            {
                let wait_secs = u64::from(rpc.value.unwrap_or(5)) + 1;
                warn!(
                    "Telegram {} on send_message — sleeping {}s before retry",
                    rpc.name, wait_secs
                );
                if let Some(cb) = on_flood.as_ref() {
                    cb(wait_secs);
                }
                sleep_cancellable(Duration::from_secs(wait_secs), cancel, cancel_notify)
                    .await
                    .map_err(SendMediaError::Other)?;
            }
            Err(InvocationError::Rpc(rpc)) if rpc.name == "FILE_PART_MISSING" => {
                let missing = rpc.value.unwrap_or(0);
                warn!("Telegram FILE_PART_MISSING (value: {missing}) on send_message");
                return Err(SendMediaError::PartMissing(missing));
            }
            Err(InvocationError::Rpc(rpc)) if is_non_retryable_rpc(&rpc.name) => {
                return Err(SendMediaError::Other(TelegramError::Rpc(
                    InvocationError::Rpc(rpc).to_string(),
                )));
            }
            Err(err) => {
                attempt += 1;
                if attempt >= MAX_RPC_ATTEMPTS {
                    return Err(SendMediaError::Other(TelegramError::Rpc(err.to_string())));
                }
                sleep_cancellable(
                    Duration::from_secs(1u64 << attempt.min(4)),
                    cancel,
                    cancel_notify,
                )
                .await
                .map_err(SendMediaError::Other)?;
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
    on_flood: &Option<Arc<dyn Fn(u64) + Send + Sync>>,
) -> Result<i32> {
    send_message_attempt(
        client,
        peer,
        caption,
        uploaded,
        cancel,
        cancel_notify,
        on_flood,
    )
    .await
    .map_err(|e| match e {
        SendMediaError::Other(err) => err,
        SendMediaError::PartMissing(part) => TelegramError::Rpc(format!(
            "rpc error 400: FILE_PART_MISSING caused by messages.sendMedia (value: {part})"
        )),
    })
}

async fn reupload_single_part(
    client: &Client,
    uploaded: &Uploaded,
    data: &[u8],
    part_idx: usize,
    cancel: &Option<Arc<AtomicBool>>,
    cancel_notify: &Option<Arc<Notify>>,
    on_flood: &Option<Arc<dyn Fn(u64) + Send + Sync>>,
) -> Result<()> {
    let total_parts = data.len().div_ceil(MTPROTO_PART_SIZE).max(1);
    if part_idx >= total_parts {
        return Ok(());
    }
    let start = part_idx * MTPROTO_PART_SIZE;
    let end = (start + MTPROTO_PART_SIZE).min(data.len());
    let chunk = data[start..end].to_vec();

    match &uploaded.raw {
        tl::enums::InputFile::Big(big) => {
            let req = tl::functions::upload::SaveBigFilePart {
                file_id: big.id,
                file_part: part_idx as i32,
                file_total_parts: big.parts,
                bytes: chunk,
            };
            let ok = invoke_with_retry_full(client, &req, cancel, cancel_notify, on_flood).await?;
            if !ok {
                return Err(TelegramError::Rpc(format!(
                    "repair saveBigFilePart returned false on part {part_idx}/{}",
                    big.parts
                )));
            }
        }
        tl::enums::InputFile::File(small) => {
            let req = tl::functions::upload::SaveFilePart {
                file_id: small.id,
                file_part: part_idx as i32,
                bytes: chunk,
            };
            let ok = invoke_with_retry_full(client, &req, cancel, cancel_notify, on_flood).await?;
            if !ok {
                return Err(TelegramError::Rpc(format!(
                    "repair saveFilePart returned false on part {part_idx}/{}",
                    small.parts
                )));
            }
        }
        tl::enums::InputFile::StoryDocument(_) => {
            return Err(TelegramError::Rpc(
                "cannot repair part on InputFile::StoryDocument".into(),
            ));
        }
    }
    Ok(())
}

/// Send an uploaded RAM buffer to Telegram, automatically repairing `FILE_PART_MISSING`
/// by re-uploading the dropped 512 KiB part(s) (both 0-based and 1-based candidate indexes)
/// and falling back to one full fresh re-upload if Telegram expired the whole upload session.
#[allow(clippy::too_many_arguments)]
async fn upload_and_send_with_part_repair(
    client: &Client,
    peer: PeerRef,
    file_name: &str,
    caption: &str,
    data: &[u8],
    workers: usize,
    cancel: &Option<Arc<AtomicBool>>,
    cancel_notify: &Option<Arc<Notify>>,
    on_flood: &Option<Arc<dyn Fn(u64) + Send + Sync>>,
    on_progress: impl Fn(u64, u64) + Send + Sync,
) -> Result<i32> {
    let mut full_upload_attempt = 0usize;
    loop {
        let uploaded = upload_bytes_concurrent_notified(
            client,
            file_name.to_string(),
            data,
            workers,
            cancel.clone(),
            cancel_notify.clone(),
            on_flood.clone(),
            &on_progress,
        )
        .await?;

        let mut repair_round = 0usize;
        loop {
            match send_message_attempt(
                client,
                peer,
                caption,
                &uploaded,
                cancel,
                cancel_notify,
                on_flood,
            )
            .await
            {
                Ok(msg_id) => return Ok(msg_id),
                Err(SendMediaError::Other(err)) => return Err(err),
                Err(SendMediaError::PartMissing(raw_part)) => {
                    if repair_round >= 4 {
                        if full_upload_attempt == 0 {
                            warn!("FILE_PART_MISSING persisted after {repair_round} repairs; performing 1 fresh full segment upload");
                            break;
                        }
                        return Err(TelegramError::Rpc(format!(
                            "rpc error 400: FILE_PART_MISSING caused by messages.sendMedia (value: {raw_part})"
                        )));
                    }
                    repair_round += 1;
                    // Telegram reports part numbers either 1-based or 0-based depending on endpoint;
                    // re-uploading both candidates costs at most 1 MiB and guarantees the hole is filled.
                    let idx = raw_part as usize;
                    if idx > 0 {
                        reupload_single_part(
                            client,
                            &uploaded,
                            data,
                            idx - 1,
                            cancel,
                            cancel_notify,
                            on_flood,
                        )
                        .await?;
                    }
                    reupload_single_part(
                        client,
                        &uploaded,
                        data,
                        idx,
                        cancel,
                        cancel_notify,
                        on_flood,
                    )
                    .await?;
                }
            }
        }
        full_upload_attempt += 1;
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
    upload_bytes_concurrent_notified(
        client,
        file_name,
        data,
        workers,
        cancel,
        None,
        None,
        on_progress,
    )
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
    on_flood: Option<Arc<dyn Fn(u64) + Send + Sync>>,
    on_progress: F,
) -> Result<Uploaded>
where
    F: Fn(u64, u64) + Send + Sync,
{
    let total_bytes = data.len() as u64;
    let total_parts = data.len().div_ceil(MTPROTO_PART_SIZE).max(1) as i32;
    let file_id = random_i64()?;
    let is_big = data.len() > BIG_FILE_THRESHOLD;
    let worker_count = workers.clamp(1, 16);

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
            let on_flood = on_flood.clone();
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
                        invoke_with_retry_full(client, &req, &cancel, &cancel_notify, &on_flood)
                            .await?;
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
        // Compute MD5 once (sub-ms for <=10 MiB) then push parts concurrently across workers
        let md5_checksum = format!("{:x}", md5::compute(data));
        let eff_workers = worker_count.min(total_parts as usize).max(1);
        let next_part = Arc::new(AtomicU64::new(0));
        let sent_bytes = Arc::new(AtomicU64::new(0));
        let on_progress = &on_progress;
        let mut tasks = FuturesUnordered::new();

        for _ in 0..eff_workers {
            let next_part = Arc::clone(&next_part);
            let sent_bytes = Arc::clone(&sent_bytes);
            let cancel = cancel.clone();
            let cancel_notify = cancel_notify.clone();
            let on_flood = on_flood.clone();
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
                    let slice = if start < data.len() {
                        &data[start..end]
                    } else {
                        &[]
                    };
                    let chunk_len = slice.len() as u64;
                    let req = tl::functions::upload::SaveFilePart {
                        file_id,
                        file_part: part_idx as i32,
                        bytes: slice.to_vec(),
                    };
                    let ok =
                        invoke_with_retry_full(client, &req, &cancel, &cancel_notify, &on_flood)
                            .await?;
                    if !ok {
                        return Err(TelegramError::Rpc(format!(
                            "saveFilePart returned false on part {part_idx}/{total_parts}"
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
            tl::types::InputFile {
                id: file_id,
                parts: total_parts,
                name: file_name,
                md5_checksum,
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
    encryption_passphrase: Option<&str>,
    created_at_secs: i64,
    modified_at_secs: i64,
    cancel: Option<Arc<AtomicBool>>,
    cancel_notify: Option<Arc<Notify>>,
    on_progress: F,
    on_flood: Option<Arc<dyn Fn(u64) + Send + Sync>>,
) -> Result<(Vec<RemoteSegment>, String, u64)>
where
    F: Fn(u64, u64) + Send + Sync,
{
    let meta = fs::metadata(local_path)?;
    let total_size = meta.len();
    let worker_count = workers.clamp(1, 16);

    // Zero-Knowledge SVEF01 streaming encryption path (encrypts 4 MiB authenticated chunks
    // on the fly -> 512 KiB parallel MTProto upload -> blinded filename & zero metadata leak)
    if let Some(pass) = encryption_passphrase.filter(|s| !s.is_empty()) {
        let enc_total = svef_encrypted_size(total_size, SVEF_DEFAULT_CHUNK_KIB);
        if enc_total > SAFE_FREE_FILE_SEGMENT {
            return Err(TelegramError::Rpc(
                "Encrypted direct files larger than 1,900 MiB should use Zero-Disk ZIP64 E2EE Backup".into(),
            ));
        }
        let remote_name = blinded_blob_name(file_id, 1);
        let pass_owned = pass.to_string();
        let src_path = local_path.to_path_buf();

        let (uploaded, cipher_sha, stored_len) = if enc_total <= BIG_FILE_THRESHOLD as u64 {
            let enc_bytes =
                tokio::task::spawn_blocking(move || -> std::result::Result<Vec<u8>, String> {
                    let f = File::open(&src_path).map_err(|e| e.to_string())?;
                    let mut out = Vec::with_capacity(enc_total as usize);
                    encrypt_svef_stream(f, &mut out, &pass_owned).map_err(|e| e.to_string())?;
                    Ok(out)
                })
                .await
                .map_err(|e| TelegramError::Rpc(e.to_string()))?
                .map_err(TelegramError::Rpc)?;

            let sha = to_hex_lower(&Sha256::digest(&enc_bytes));
            let len = enc_bytes.len() as u64;
            let uploaded = upload_bytes_concurrent_notified(
                client,
                remote_name.clone(),
                &enc_bytes,
                worker_count,
                cancel.clone(),
                cancel_notify.clone(),
                on_flood.clone(),
                &on_progress,
            )
            .await?;
            (uploaded, sha, len)
        } else {
            // Bounded zero-disk streaming channel: encryptor thread feeds 512 KiB chunks to parallel workers
            struct ChunkPipeWriter {
                tx: tokio::sync::mpsc::Sender<(usize, Vec<u8>)>,
                buf: Vec<u8>,
                part_idx: usize,
                hasher: Sha256,
                written: u64,
                cancel: Option<Arc<AtomicBool>>,
            }
            impl Write for ChunkPipeWriter {
                fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                    if is_cancelled(&self.cancel) {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::Interrupted,
                            "cancelled",
                        ));
                    }
                    self.hasher.update(data);
                    self.written += data.len() as u64;
                    let mut slice = data;
                    while !slice.is_empty() {
                        let space = MTPROTO_PART_SIZE - self.buf.len();
                        let take = space.min(slice.len());
                        self.buf.extend_from_slice(&slice[..take]);
                        slice = &slice[take..];
                        if self.buf.len() == MTPROTO_PART_SIZE {
                            let chunk = std::mem::replace(
                                &mut self.buf,
                                Vec::with_capacity(MTPROTO_PART_SIZE),
                            );
                            let idx = self.part_idx;
                            self.part_idx += 1;
                            self.tx.blocking_send((idx, chunk)).map_err(|_| {
                                std::io::Error::new(
                                    std::io::ErrorKind::BrokenPipe,
                                    "upload receiver closed",
                                )
                            })?;
                        }
                    }
                    Ok(data.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    if !self.buf.is_empty() {
                        let chunk = std::mem::take(&mut self.buf);
                        let idx = self.part_idx;
                        self.part_idx += 1;
                        self.tx.blocking_send((idx, chunk)).map_err(|_| {
                            std::io::Error::new(
                                std::io::ErrorKind::BrokenPipe,
                                "upload receiver closed",
                            )
                        })?;
                    }
                    Ok(())
                }
            }

            let tg_file_id = random_i64()?;
            let total_parts = (enc_total as usize).div_ceil(MTPROTO_PART_SIZE).max(1) as i32;
            let (tx, rx) =
                tokio::sync::mpsc::channel::<(usize, Vec<u8>)>((worker_count * 2).max(4));
            let shared_rx = Arc::new(tokio::sync::Mutex::new(rx));
            let cancel_enc = cancel.clone();

            let producer = tokio::task::spawn_blocking(
                move || -> std::result::Result<(String, u64), String> {
                    let f = File::open(&src_path).map_err(|e| e.to_string())?;
                    let mut pipe = ChunkPipeWriter {
                        tx,
                        buf: Vec::with_capacity(MTPROTO_PART_SIZE),
                        part_idx: 0,
                        hasher: Sha256::new(),
                        written: 0,
                        cancel: cancel_enc,
                    };
                    encrypt_svef_stream(f, &mut pipe, &pass_owned).map_err(|e| e.to_string())?;
                    pipe.flush().map_err(|e| e.to_string())?;
                    Ok((to_hex_lower(&pipe.hasher.finalize()), pipe.written))
                },
            );

            let sent_bytes = Arc::new(AtomicU64::new(0));
            let on_progress = &on_progress;
            let mut tasks = FuturesUnordered::new();
            for _ in 0..worker_count {
                let rx_ref = Arc::clone(&shared_rx);
                let sent_ref = Arc::clone(&sent_bytes);
                let cancel_w = cancel.clone();
                let notify_w = cancel_notify.clone();
                let flood_w = on_flood.clone();
                tasks.push(async move {
                    loop {
                        if is_cancelled(&cancel_w) {
                            return Err(TelegramError::Cancelled);
                        }
                        let item = {
                            let mut guard = rx_ref.lock().await;
                            guard.recv().await
                        };
                        let Some((part_idx, chunk)) = item else {
                            return Ok(());
                        };
                        let chunk_len = chunk.len() as u64;
                        let req = tl::functions::upload::SaveBigFilePart {
                            file_id: tg_file_id,
                            file_part: part_idx as i32,
                            file_total_parts: total_parts,
                            bytes: chunk,
                        };
                        let ok = invoke_with_retry_full(client, &req, &cancel_w, &notify_w, &flood_w).await?;
                        if !ok {
                            return Err(TelegramError::Rpc(format!(
                                "saveBigFilePart returned false on encrypted part {part_idx}/{total_parts}"
                            )));
                        }
                        let done = sent_ref.fetch_add(chunk_len, Ordering::Relaxed) + chunk_len;
                        on_progress(done.min(enc_total), enc_total);
                    }
                });
            }

            let mut upload_err: Option<TelegramError> = None;
            while let Some(res) = tasks.next().await {
                if let Err(e) = res {
                    if upload_err.is_none() {
                        upload_err = Some(e);
                    }
                }
            }
            let prod_res = producer
                .await
                .map_err(|e| TelegramError::Rpc(e.to_string()))?;
            if let Some(e) = upload_err {
                return Err(e);
            }
            let (sha, written) = prod_res.map_err(TelegramError::Rpc)?;
            let uploaded = Uploaded::from_raw(
                tl::types::InputFileBig {
                    id: tg_file_id,
                    parts: total_parts,
                    name: remote_name.clone(),
                }
                .into(),
            );
            (uploaded, sha, written)
        };

        let caption = format!("[SV-E2EE-V1] file\nsha256:{cipher_sha}");
        let msg_id = send_message_with_retry(
            client,
            peer,
            &caption,
            &uploaded,
            &cancel,
            &cancel_notify,
            &on_flood,
        )
        .await?;

        return Ok((
            vec![RemoteSegment {
                index: 1,
                offset: 0,
                size: stored_len,
                sha256: cipher_sha.clone(),
                file_name: remote_name,
                telegram_msg_id: Some(msg_id),
                local_path: None,
            }],
            cipher_sha,
            stored_len,
        ));
    }

    let seg_cap = max_segment_bytes.max(10 * 1024 * 1024);

    // Compute whole-file SHA-256 in a single sequential pass while feeding parallel workers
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

        let (uploaded, seg_sha) = if is_big {
            // Single sequential disk read -> bounded channel -> parallel 512 KiB MTProto workers
            // (zero double-read, zero per-chunk File::open overhead!)
            let (tx, rx) =
                tokio::sync::mpsc::channel::<(usize, Vec<u8>)>((worker_count * 2).max(4));
            let shared_rx = Arc::new(tokio::sync::Mutex::new(rx));
            let seg_sent = Arc::new(AtomicU64::new(0));
            let base_uploaded = total_uploaded;
            let on_progress = &on_progress;
            let path_buf = local_path.to_path_buf();
            let cancel_reader = cancel.clone();

            let reader_handle = tokio::task::spawn_blocking(
                move || -> std::result::Result<(String, Vec<u8>), String> {
                    let mut f = File::open(&path_buf).map_err(|e| e.to_string())?;
                    f.seek(SeekFrom::Start(seg_offset))
                        .map_err(|e| e.to_string())?;
                    let mut seg_hasher = Sha256::new();
                    let mut left = seg_len;
                    let mut part_idx = 0usize;
                    while left > 0 {
                        if is_cancelled(&cancel_reader) {
                            return Err("operation cancelled".into());
                        }
                        let to_read = (left as usize).min(MTPROTO_PART_SIZE);
                        let mut buf = vec![0u8; to_read];
                        f.read_exact(&mut buf).map_err(|e| e.to_string())?;
                        seg_hasher.update(&buf);
                        left -= to_read as u64;
                        if tx.blocking_send((part_idx, buf)).is_err() {
                            break;
                        }
                        part_idx += 1;
                    }
                    let seg_digest = seg_hasher.finalize().to_vec();
                    Ok((to_hex_lower(&seg_digest), seg_digest))
                },
            );

            let mut tasks = FuturesUnordered::new();
            for _ in 0..worker_count {
                let rx_ref = Arc::clone(&shared_rx);
                let seg_sent = Arc::clone(&seg_sent);
                let cancel_w = cancel.clone();
                let cancel_notify_w = cancel_notify.clone();
                let flood_w = on_flood.clone();
                tasks.push(async move {
                    loop {
                        if is_cancelled(&cancel_w) {
                            return Err(TelegramError::Cancelled);
                        }
                        let item = {
                            let mut guard = rx_ref.lock().await;
                            guard.recv().await
                        };
                        let Some((part_idx, chunk)) = item else {
                            return Ok(());
                        };
                        let part_len = chunk.len() as u64;
                        let req = tl::functions::upload::SaveBigFilePart {
                            file_id: tg_file_id,
                            file_part: part_idx as i32,
                            file_total_parts: total_parts,
                            bytes: chunk,
                        };
                        let ok = invoke_with_retry_full(
                            client,
                            &req,
                            &cancel_w,
                            &cancel_notify_w,
                            &flood_w,
                        )
                        .await?;
                        if !ok {
                            return Err(TelegramError::Rpc(format!(
                                "saveBigFilePart returned false on part {part_idx}/{total_parts}"
                            )));
                        }
                        let done = seg_sent.fetch_add(part_len, Ordering::Relaxed) + part_len;
                        on_progress((base_uploaded + done).min(total_size), total_size);
                    }
                });
            }

            let mut upload_err: Option<TelegramError> = None;
            while let Some(res) = tasks.next().await {
                if let Err(e) = res {
                    if upload_err.is_none() {
                        upload_err = Some(e);
                    }
                }
            }
            let reader_res = reader_handle
                .await
                .map_err(|e| TelegramError::Rpc(e.to_string()))?;
            if let Some(e) = upload_err {
                return Err(e);
            }
            let (seg_sha, seg_digest_bytes) = reader_res.map_err(|e| {
                if e.contains("cancel") {
                    TelegramError::Cancelled
                } else {
                    TelegramError::Rpc(e)
                }
            })?;
            // For single-segment files, seg_sha IS the exact full file SHA-256!
            if part_count == 1 {
                full_hasher.update(&seg_digest_bytes);
            } else {
                full_hasher.update(&seg_digest_bytes);
            }
            let uploaded = Uploaded::from_raw(
                tl::types::InputFileBig {
                    id: tg_file_id,
                    parts: total_parts,
                    name: seg_file_name.clone(),
                }
                .into(),
            );
            (uploaded, seg_sha)
        } else {
            // <= 10 MiB: read once into RAM, hash, and push parts concurrently across workers
            let mut f = File::open(local_path)?;
            f.seek(SeekFrom::Start(seg_offset))?;
            let mut seg_bytes = vec![0u8; seg_len as usize];
            if seg_len > 0 {
                f.read_exact(&mut seg_bytes)?;
            }
            let seg_sha = to_hex_lower(&Sha256::digest(&seg_bytes));
            full_hasher.update(&seg_bytes);
            let base_uploaded = total_uploaded;
            let on_progress = &on_progress;
            let uploaded = upload_bytes_concurrent_notified(
                client,
                seg_file_name.clone(),
                &seg_bytes,
                worker_count,
                cancel.clone(),
                cancel_notify.clone(),
                on_flood.clone(),
                move |sent, _| {
                    on_progress((base_uploaded + sent).min(total_size), total_size);
                },
            )
            .await?;
            (uploaded, seg_sha)
        };

        total_uploaded += seg_len;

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
            &on_flood,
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

    let full_sha = if part_count == 1 {
        remote_segments
            .first()
            .map(|s| s.sha256.clone())
            .unwrap_or_else(|| to_hex_lower(&full_hasher.finalize()))
    } else {
        to_hex_lower(&full_hasher.finalize())
    };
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

        // Zero-Knowledge metadata blinding: when E2EE is enabled, never expose archive_name
        // or plaintext SHA-256 in Telegram filenames or message captions!
        let file_name = if self.cfg.encrypted {
            blinded_blob_name(&self.cfg.job_key, index)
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
                } else {
                    // The byte stream diverged from the saved checkpoint at `index`.
                    // Purge stale checkpoint records from `index` onward so totals stay exact.
                    warn!(
                        "Checkpoint segment #{index:03} SHA-256 mismatch (saved={}.., current={}..) — invalidating checkpoint from #{index:03}",
                        &cp_seg.sha256[..cp_seg.sha256.len().min(12)],
                        &plain_sha256[..plain_sha256.len().min(12)]
                    );
                    let _ = catalog.invalidate_checkpoint_from(&self.cfg.job_key, index);
                    if let Some(cb) = self.cfg.on_event.as_ref() {
                        cb(SegmentUploadEvent::SegmentInvalidated { from_index: index });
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
        // Build FLOOD_WAIT callback: emits FloodWait event so the UI can show a countdown.
        let on_flood_event = on_event.clone();
        let on_flood: Option<Arc<dyn Fn(u64) + Send + Sync>> =
            on_flood_event.map(|cb| -> Arc<dyn Fn(u64) + Send + Sync> {
                Arc::new(move |secs| cb(SegmentUploadEvent::FloodWait { secs }))
            });
        let caption = if self.cfg.encrypted {
            let cipher_sha = to_hex_lower(&Sha256::digest(data));
            format!("[SV-E2EE-V1] seg:{index}\nsha256:{cipher_sha}")
        } else {
            format!(
                "[StreamVault] {file_name}\nseg:{index}\noffset:{offset}\nsha256:{plain_sha256}"
            )
        };
        let fname_for_upload = file_name.clone();

        let msg_id: i32 = self
            .cfg
            .runtime
            .block_on(async move {
                upload_and_send_with_part_repair(
                    &client,
                    peer,
                    &fname_for_upload,
                    &caption,
                    data,
                    workers,
                    &cancel,
                    &cancel_notify,
                    &on_flood,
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

/// Download a Telegram message's attached document into memory with concurrent MTProto workers.
pub async fn download_message_bytes(
    client: &Client,
    peer: PeerRef,
    message_id: i32,
) -> Result<Vec<u8>> {
    download_message_bytes_concurrent(client, peer, message_id, 6).await
}

pub async fn download_message_bytes_concurrent(
    client: &Client,
    peer: PeerRef,
    message_id: i32,
    workers: usize,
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
    let expected_total = media.size().unwrap_or(0) as usize;
    let worker_count = workers.clamp(1, 16);

    if expected_total <= MTPROTO_PART_SIZE || worker_count <= 1 {
        let mut out = Vec::with_capacity(expected_total);
        let mut download = client
            .iter_download(&media)
            .chunk_size(MTPROTO_PART_SIZE as i32);
        while let Some(chunk) = download
            .next()
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?
        {
            out.extend_from_slice(&chunk);
        }
        return Ok(out);
    }

    let total_chunks = expected_total.div_ceil(MTPROTO_PART_SIZE);
    let eff_workers = worker_count.min(total_chunks);
    let next_chunk = Arc::new(AtomicU64::new(0));
    let out_buf = Arc::new(tokio::sync::Mutex::new(vec![0u8; expected_total]));
    let actual_end = Arc::new(AtomicU64::new(0));
    let media_ref = &media;
    let mut tasks = FuturesUnordered::new();

    for _ in 0..eff_workers {
        let next_chunk = Arc::clone(&next_chunk);
        let out_buf = Arc::clone(&out_buf);
        let actual_end = Arc::clone(&actual_end);
        tasks.push(async move {
            loop {
                let idx = next_chunk.fetch_add(1, Ordering::Relaxed) as usize;
                if idx >= total_chunks {
                    return Ok::<(), TelegramError>(());
                }
                let mut dl = client
                    .iter_download(media_ref)
                    .chunk_size(MTPROTO_PART_SIZE as i32)
                    .skip_chunks(idx as i32);
                let Some(chunk) = dl
                    .next()
                    .await
                    .map_err(|e| TelegramError::Rpc(e.to_string()))?
                else {
                    continue;
                };
                let start = idx * MTPROTO_PART_SIZE;
                let end = (start + chunk.len()).min(expected_total);
                if start < end {
                    let mut guard = out_buf.lock().await;
                    guard[start..end].copy_from_slice(&chunk[..(end - start)]);
                    actual_end.fetch_max(end as u64, Ordering::Relaxed);
                }
            }
        });
    }

    while let Some(res) = tasks.next().await {
        res?;
    }

    let final_len = actual_end.load(Ordering::Relaxed) as usize;
    let mut out = Arc::try_unwrap(out_buf)
        .map_err(|_| TelegramError::Rpc("download buffer still shared".into()))?
        .into_inner();
    if final_len > 0 && final_len < out.len() {
        out.truncate(final_len);
    }
    Ok(out)
}

/// Download a Telegram message's attached document to disk with concurrent 512 KiB workers,
/// live progress & instant cancellation.
pub async fn download_message_to_file<F>(
    client: &Client,
    peer: PeerRef,
    message_id: i32,
    dest_path: &Path,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: F,
) -> Result<u64>
where
    F: Fn(u64, u64) + Send + Sync,
{
    download_message_to_file_concurrent(client, peer, message_id, dest_path, 6, cancel, on_progress)
        .await
}

pub async fn download_message_to_file_concurrent<F>(
    client: &Client,
    peer: PeerRef,
    message_id: i32,
    dest_path: &Path,
    workers: usize,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: F,
) -> Result<u64>
where
    F: Fn(u64, u64) + Send + Sync,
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
    let worker_count = workers.clamp(1, 16);

    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    if expected_total <= MTPROTO_PART_SIZE as u64 || worker_count <= 1 {
        let mut file = File::create(dest_path)?;
        let mut written = 0u64;
        let mut download = client
            .iter_download(&media)
            .chunk_size(MTPROTO_PART_SIZE as i32);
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
        return Ok(written);
    }

    let file = File::create(dest_path)?;
    file.set_len(expected_total)?;
    let shared_file = Arc::new(std::sync::Mutex::new(file));
    let total_chunks = (expected_total as usize).div_ceil(MTPROTO_PART_SIZE);
    let eff_workers = worker_count.min(total_chunks);
    let next_chunk = Arc::new(AtomicU64::new(0));
    let written_bytes = Arc::new(AtomicU64::new(0));
    let media_ref = &media;
    let on_progress = &on_progress;
    let mut tasks = FuturesUnordered::new();

    for _ in 0..eff_workers {
        let next_chunk = Arc::clone(&next_chunk);
        let shared_file = Arc::clone(&shared_file);
        let written_bytes = Arc::clone(&written_bytes);
        let cancel_w = cancel.clone();
        tasks.push(async move {
            loop {
                if is_cancelled(&cancel_w) {
                    return Err(TelegramError::Cancelled);
                }
                let idx = next_chunk.fetch_add(1, Ordering::Relaxed) as usize;
                if idx >= total_chunks {
                    return Ok::<(), TelegramError>(());
                }
                let mut dl = client
                    .iter_download(media_ref)
                    .chunk_size(MTPROTO_PART_SIZE as i32)
                    .skip_chunks(idx as i32);
                let Some(chunk) = dl
                    .next()
                    .await
                    .map_err(|e| TelegramError::Rpc(e.to_string()))?
                else {
                    continue;
                };
                let offset = idx as u64 * MTPROTO_PART_SIZE as u64;
                let len = chunk.len() as u64;
                let file_clone = Arc::clone(&shared_file);
                tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                    let mut f = file_clone
                        .lock()
                        .map_err(|_| std::io::Error::other("file mutex poisoned"))?;
                    f.seek(SeekFrom::Start(offset))?;
                    f.write_all(&chunk)?;
                    Ok(())
                })
                .await
                .map_err(|e| TelegramError::Rpc(e.to_string()))??;

                let done = written_bytes.fetch_add(len, Ordering::Relaxed) + len;
                on_progress(done.min(expected_total), expected_total);
            }
        });
    }

    while let Some(res) = tasks.next().await {
        res?;
    }
    if let Ok(mut f) = shared_file.lock() {
        f.flush()?;
    }
    Ok(written_bytes.load(Ordering::Relaxed).min(expected_total))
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
    F: Fn(u32, usize, u64, u64) + Send + Sync,
{
    restore_zip64_from_telegram_with_workers(
        client,
        peer,
        manifest,
        output_dir,
        staging_dir,
        passphrase,
        6,
        cancel,
        on_progress,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn restore_zip64_from_telegram_with_workers<F>(
    client: &Client,
    peer: PeerRef,
    manifest: &ArchiveManifest,
    output_dir: &Path,
    staging_dir: &Path,
    passphrase: Option<&str>,
    download_workers: usize,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: F,
) -> Result<ExtractReport>
where
    F: Fn(u32, usize, u64, u64) + Send + Sync,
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

        download_message_to_file_concurrent(
            client,
            peer,
            msg_id,
            &dest_file,
            download_workers,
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

    let extract_res =
        tokio::task::spawn_blocking(move || -> core_archive::error::Result<ExtractReport> {
            let (mut reader, _) =
                SegmentedReader::from_manifest_with_passphrase(&mpath, true, pass.as_deref())?;
            extract_zip64_reader(&mut reader, &out_dir)
        })
        .await
        .map_err(|e| TelegramError::Rpc(format!("extract worker join error: {e}")))?;

    let _ = fs::remove_dir_all(staging_dir);
    Ok(extract_res?)
}
