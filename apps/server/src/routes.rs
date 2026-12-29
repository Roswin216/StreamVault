use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use core_archive::crypto::{decrypt_svef_bytes, is_svef_encrypted};
use core_archive::manifest::to_hex_lower;
use core_catalog::models::{opt_i64_str, DriveNode, NodeKind, RemoteSegment, Vault, VaultKind};
use core_catalog::search::{matches_all_tokens, tokenize_query};
use core_catalog::unix_now;
use core_telegram::error::TelegramError;
use core_telegram::interop::{encode_mahmud_caption, to_epoch_ms, MahmudFileManifest};
use core_telegram::transfer::{download_message_bytes_concurrent, download_message_range};
use core_telegram::TelegramNetworkConfig;
use futures_util::Stream;
use rust_embed::Embed;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::convert::Infallible;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::Duration;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use uuid::Uuid;

use crate::fs_browse::browse_local_fs;
use crate::jobs::{StartBackupRequest, StartDirectUploadRequest, StartRestoreRequest};
use crate::settings::SettingsPatch;
use crate::AppState;

#[derive(Embed)]
#[folder = "../web/dist"]
struct WebAssets;

type ApiResult<T> = std::result::Result<T, (StatusCode, Json<serde_json::Value>)>;

fn err_resp(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<serde_json::Value>) {
    (status, Json(json!({ "error": msg.into() })))
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/api/status", get(get_status))
        .route("/api/events", get(sse_events))
        // Auth
        .route("/api/auth/credentials", post(auth_verify_credentials))
        .route("/api/auth/phone", post(auth_send_phone))
        .route("/api/auth/resend", post(auth_resend_phone))
        .route("/api/auth/code", post(auth_verify_code))
        .route("/api/auth/password", post(auth_verify_password))
        .route("/api/auth/qr", post(auth_qr_poll))
        .route("/api/auth/logout", post(auth_logout))
        .route("/api/open-url", post(open_external_url))
        // Telegram dialogs & Vaults
        .route("/api/telegram/dialogs", get(list_telegram_dialogs))
        .route("/api/vaults", post(attach_vault))
        .route("/api/vaults/create-channel", post(create_channel_vault))
        .route("/api/vaults/{vault_id}", delete(delete_vault))
        .route("/api/vaults/{vault_id}/sync/push", post(sync_push))
        .route("/api/vaults/{vault_id}/sync/pull", post(sync_pull))
        .route("/api/vaults/{vault_id}/sync/scan", post(sync_scan_interop))
        .route(
            "/api/vaults/{vault_id}/orphans/scan",
            post(scan_vault_orphans),
        )
        .route(
            "/api/vaults/{vault_id}/orphans/delete",
            post(delete_vault_orphans),
        )
        .route(
            "/api/vaults/{vault_id}/empty-trash",
            post(empty_vault_trash),
        )
        // Settings & Storage Maintenance
        .route("/api/settings", get(get_settings).patch(update_settings))
        .route("/api/settings/verify-pin", post(verify_app_pin))
        .route("/api/network/test", post(test_network_connection))
        .route("/api/storage/usage", get(get_storage_usage))
        .route("/api/storage/overview", get(get_storage_overview))
        .route("/api/storage/clear-cache", post(clear_local_cache))
        // Resumable Backup Checkpoints
        .route("/api/checkpoints", get(list_checkpoints))
        .route("/api/checkpoints/{job_key}/resume", post(resume_checkpoint))
        .route("/api/checkpoints/{job_key}", delete(delete_checkpoint))
        // Drive Nodes
        .route("/api/nodes", get(list_nodes))
        .route("/api/search", get(search_nodes))
        .route("/api/nodes/folder", post(create_folder))
        .route(
            "/api/nodes/upload",
            post(upload_file).layer(DefaultBodyLimit::max(2 * 1024 * 1024 * 1024)),
        )
        .route(
            "/api/nodes/{node_id}",
            patch(update_node).delete(delete_node),
        )
        .route("/api/nodes/{node_id}/entries", get(get_archive_entries))
        .route("/api/nodes/{node_id}/stream", get(stream_node_file))
        // Local FS Browser
        .route("/api/fs/browse", get(fs_browse))
        // Jobs
        .route("/api/jobs/backup", post(start_backup_job))
        .route("/api/jobs/upload-direct", post(start_direct_upload_job))
        .route("/api/jobs/restore", post(start_restore_job))
        .route("/api/jobs/clear", post(clear_finished_jobs))
        .route("/api/jobs/{job_id}/cancel", post(cancel_job))
        // Embedded React SPA
        .fallback(serve_spa)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            enforce_local_security,
        ))
        .with_state(state)
}

fn ct_eq_str(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h == "127.0.0.1" || h == "localhost" || h == "[::1]" {
        return true;
    }
    if let Some(rest) = h.strip_prefix("127.0.0.1:") {
        return rest.parse::<u16>().is_ok();
    }
    if let Some(rest) = h.strip_prefix("localhost:") {
        return rest.parse::<u16>().is_ok();
    }
    if let Some(rest) = h.strip_prefix("[::1]:") {
        return rest.parse::<u16>().is_ok();
    }
    false
}

fn is_loopback_origin(origin: &str) -> bool {
    let lower = origin.trim().to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("http://") {
        is_loopback_host(rest)
    } else if let Some(rest) = lower.strip_prefix("https://") {
        is_loopback_host(rest)
    } else {
        false
    }
}

fn extract_query_param(query: Option<&str>, key: &str) -> Option<String> {
    let q = query?;
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for val in headers.get_all(header::COOKIE) {
        let Ok(s) = val.to_str() else { continue };
        for part in s.split(';') {
            if let Some((k, v)) = part.trim().split_once('=') {
                if k.trim() == name {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

async fn enforce_local_security(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let headers = req.headers();
    if let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
        if !is_loopback_host(host) {
            return (StatusCode::FORBIDDEN, "Forbidden host header").into_response();
        }
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !is_loopback_origin(origin) {
            return (StatusCode::FORBIDDEN, "Cross-origin request blocked").into_response();
        }
    }
    if let Some(site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        if site.eq_ignore_ascii_case("cross-site") {
            return (StatusCode::FORBIDDEN, "Cross-site request blocked").into_response();
        }
    }

    let path = req.uri().path();
    let expected = &state.session_token;
    let query_token = extract_query_param(req.uri().query(), "sv_token");
    let query_valid = query_token
        .as_deref()
        .is_some_and(|t| ct_eq_str(t, expected));

    if path.starts_with("/api/") {
        let header_valid = headers
            .get("x-streamvault-token")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| ct_eq_str(t, expected));
        let cookie_valid = extract_cookie(headers, "sv_session")
            .as_deref()
            .is_some_and(|t| ct_eq_str(t, expected));
        if !(query_valid || header_valid || cookie_valid) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Unauthorized local session" })),
            )
                .into_response();
        }
        return next.run(req).await;
    }

    let mut resp = next.run(req).await;
    if query_valid {
        if let Ok(cookie) =
            format!("sv_session={expected}; HttpOnly; SameSite=Strict; Path=/").parse()
        {
            resp.headers_mut().append(header::SET_COOKIE, cookie);
        }
    }
    resp
}

async fn serve_spa(uri: axum::http::Uri) -> Response {
    let raw_path = uri.path().trim_start_matches('/');
    let path = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    if let Some(file) = WebAssets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime.as_ref())
            .body(Body::from(file.data.into_owned()))
            .unwrap();
    }

    if let Some(index) = WebAssets::get("index.html") {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .body(Body::from(index.data.into_owned()))
            .unwrap();
    }

    (StatusCode::NOT_FOUND, "Frontend bundle not built").into_response()
}

// ---------- Status & SSE ----------

#[derive(Serialize)]
struct CheckpointSummary {
    job_key: String,
    vault_id: String,
    archive_name: String,
    source_path: String,
    segment_mb: usize,
    codec: String,
    level: u32,
    encrypted: bool,
    can_resume: bool,
    uploaded_segments: usize,
    uploaded_bytes: u64,
    total_source_bytes: u64,
    total_source_files: u64,
    updated_at: i64,
    running: bool,
}

fn build_checkpoint_summaries(state: &AppState) -> Vec<CheckpointSummary> {
    state
        .catalog
        .list_checkpoints()
        .into_iter()
        .filter(|cp| !cp.uploaded_segments.is_empty() || state.jobs.is_job_key_running(&cp.job_key))
        .map(|cp| {
            let running = state.jobs.is_job_key_running(&cp.job_key);
            let encrypted = cp.is_encrypted_checkpoint();
            let can_resume = cp.can_resume();
            let uploaded_bytes = cp.uploaded_bytes();
            let uploaded_segments = cp.uploaded_segments.len();
            CheckpointSummary {
                job_key: cp.job_key,
                vault_id: cp.vault_id,
                archive_name: cp.archive_name,
                source_path: cp.source_path,
                segment_mb: (cp.segment_size / (1024 * 1024)).max(1),
                codec: cp.codec,
                level: cp.level,
                encrypted,
                can_resume,
                uploaded_segments,
                uploaded_bytes,
                total_source_bytes: cp.total_source_bytes,
                total_source_files: cp.total_source_files,
                updated_at: cp.updated_at,
                running,
            }
        })
        .collect()
}

#[derive(Serialize)]
struct StatusResp {
    version: &'static str,
    telegram_configured: bool,
    telegram_authorized: bool,
    saved_api_id: Option<i32>,
    saved_api_hash_hint: Option<String>,
    account: Option<core_telegram::AccountSummary>,
    vaults: Vec<Vault>,
    active_jobs: Vec<crate::jobs::JobInfo>,
    checkpoints_count: usize,
    checkpoints: Vec<CheckpointSummary>,
}

async fn get_status(State(state): State<AppState>) -> Json<StatusResp> {
    let hint = state.telegram.saved_credentials_hint();
    let account = state.telegram.whoami().await.ok();
    let checkpoints = build_checkpoint_summaries(&state);
    Json(StatusResp {
        version: env!("CARGO_PKG_VERSION"),
        telegram_configured: hint.is_some(),
        telegram_authorized: account.is_some(),
        saved_api_id: hint.as_ref().map(|(id, _)| *id),
        saved_api_hash_hint: hint.map(|(_, h)| h),
        account,
        vaults: state.catalog.list_vaults(),
        active_jobs: state.jobs.list(),
        checkpoints_count: checkpoints.len(),
        checkpoints,
    })
}

async fn sse_events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.jobs.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(job) => serde_json::to_string(&job)
            .ok()
            .map(|data| Ok(Event::default().data(data))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    )
}

// ---------- Telegram Auth ----------

#[derive(Deserialize)]
struct CredentialsReq {
    api_id: Option<i32>,
    api_hash: Option<String>,
}

async fn auth_verify_credentials(
    State(state): State<AppState>,
    Json(req): Json<CredentialsReq>,
) -> ApiResult<Json<core_telegram::CredentialsVerifyStatus>> {
    let res = state
        .telegram
        .verify_and_save_credentials(req.api_id, req.api_hash)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    if matches!(
        res,
        core_telegram::CredentialsVerifyStatus::Authorized { .. }
    ) {
        ensure_saved_messages_vault(&state).await;
    }
    Ok(Json(res))
}

#[derive(Deserialize)]
struct PhoneReq {
    api_id: Option<i32>,
    api_hash: Option<String>,
    phone: String,
}

async fn auth_send_phone(
    State(state): State<AppState>,
    Json(req): Json<PhoneReq>,
) -> ApiResult<Json<core_telegram::PhoneCodeStartResult>> {
    let res = state
        .telegram
        .request_phone_code_detailed(req.api_id, req.api_hash, &req.phone)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    if matches!(res, core_telegram::PhoneCodeStartResult::Authorized { .. }) {
        ensure_saved_messages_vault(&state).await;
    }
    Ok(Json(res))
}

async fn auth_resend_phone(
    State(state): State<AppState>,
) -> ApiResult<Json<core_telegram::PhoneCodeStartResult>> {
    let res = state
        .telegram
        .resend_phone_code()
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    if matches!(res, core_telegram::PhoneCodeStartResult::Authorized { .. }) {
        ensure_saved_messages_vault(&state).await;
    }
    Ok(Json(res))
}

#[derive(Deserialize)]
struct CodeReq {
    code: String,
}

async fn auth_verify_code(
    State(state): State<AppState>,
    Json(req): Json<CodeReq>,
) -> ApiResult<Json<serde_json::Value>> {
    match state.telegram.submit_phone_code(&req.code).await {
        Ok(account) => {
            ensure_saved_messages_vault(&state).await;
            Ok(Json(json!({ "status": "authorized", "account": account })))
        }
        Err(TelegramError::PasswordRequired { hint }) => {
            Ok(Json(json!({ "status": "password_required", "hint": hint })))
        }
        Err(e) => Err(err_resp(StatusCode::BAD_REQUEST, e.to_string())),
    }
}

#[derive(Deserialize)]
struct PasswordReq {
    password: String,
}

async fn auth_verify_password(
    State(state): State<AppState>,
    Json(req): Json<PasswordReq>,
) -> ApiResult<Json<serde_json::Value>> {
    let account = state
        .telegram
        .submit_password(&req.password)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    ensure_saved_messages_vault(&state).await;
    Ok(Json(json!({ "account": account })))
}

#[derive(Deserialize)]
struct QrReq {
    api_id: Option<i32>,
    api_hash: Option<String>,
}

async fn auth_qr_poll(
    State(state): State<AppState>,
    Json(req): Json<QrReq>,
) -> ApiResult<Json<core_telegram::QrPollStatus>> {
    let res = state
        .telegram
        .poll_qr_login(req.api_id, req.api_hash)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    if matches!(res, core_telegram::QrPollStatus::Authorized { .. }) {
        ensure_saved_messages_vault(&state).await;
    }
    Ok(Json(res))
}

async fn auth_logout(State(state): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    state
        .telegram
        .logout()
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct OpenUrlReq {
    url: String,
}

async fn open_external_url(Json(req): Json<OpenUrlReq>) -> ApiResult<Json<serde_json::Value>> {
    let url = req.url.trim();
    let allowed = url == "https://my.telegram.org"
        || url == "https://my.telegram.org/apps"
        || url.starts_with("tg://login?token=")
        || url == "tg://resolve?domain=telegram"
        || url == "https://github.com/senapati484/teledrive"
        || url == "https://github.com/Mahmud0808/TeleDrive"
        || url == "https://github.com/Roswin216/StreamVault/releases/latest";
    if !allowed {
        return Err(err_resp(StatusCode::BAD_REQUEST, "URL not allowed"));
    }

    open_uri_in_os(url).map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(windows)]
fn open_uri_in_os(url: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "shell32", kind = "raw-dylib")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: isize,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }

    let op: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
    let file: Vec<u16> = OsStr::new(url).encode_wide().chain(Some(0)).collect();
    let rc = unsafe {
        ShellExecuteW(
            0,
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            5, // SW_SHOW
        )
    };
    if rc <= 32 {
        return Err(format!("ShellExecuteW failed with code {rc}"));
    }
    Ok(())
}

#[cfg(not(windows))]
fn open_uri_in_os(url: &str) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    match std::process::Command::new("xdg-open").arg(url).spawn() {
        Ok(_) => Ok(()),
        Err(xdg_err) => std::process::Command::new("gio")
            .args(["open", url])
            .spawn()
            .map(|_| ())
            .map_err(|gio_err| format!("xdg-open failed ({xdg_err}); gio open failed ({gio_err})")),
    }
}

async fn ensure_saved_messages_vault(state: &AppState) {
    let vaults = state.catalog.list_vaults();
    if vaults
        .iter()
        .any(|v| v.kind == VaultKind::TelegramSavedMessages)
    {
        return;
    }
    let _ = state.catalog.upsert_vault(Vault {
        id: "tg-saved-messages".into(),
        name: "Telegram Saved Messages".into(),
        kind: VaultKind::TelegramSavedMessages,
        peer_id: None,
        access_hash: None,
        local_dir: None,
        pinned_catalog_msg_id: None,
        created_at: unix_now(),
    });
}

// ---------- Vaults & Telegram Dialogs ----------

async fn list_telegram_dialogs(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<core_telegram::TelegramDialogInfo>>> {
    let dialogs = state
        .telegram
        .list_dialogs(100)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(dialogs))
}

#[derive(Deserialize)]
struct CreateChannelReq {
    title: String,
    about: String,
}

async fn create_channel_vault(
    State(state): State<AppState>,
    Json(req): Json<CreateChannelReq>,
) -> ApiResult<Json<Vault>> {
    let info = state
        .telegram
        .create_storage_channel(&req.title, &req.about)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    let vault = Vault {
        id: format!("tg-ch-{}", info.peer_id.abs()),
        name: info.title,
        kind: info.kind,
        peer_id: Some(info.peer_id),
        access_hash: info.access_hash,
        local_dir: None,
        pinned_catalog_msg_id: None,
        created_at: unix_now(),
    };
    let saved = state
        .catalog
        .upsert_vault(vault)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(saved))
}

#[derive(Deserialize)]
struct AttachVaultReq {
    name: String,
    kind: VaultKind,
    peer_id: Option<i64>,
    #[serde(default, with = "opt_i64_str")]
    access_hash: Option<i64>,
    local_dir: Option<String>,
}

async fn attach_vault(
    State(state): State<AppState>,
    Json(req): Json<AttachVaultReq>,
) -> ApiResult<Json<Vault>> {
    let id = match req.kind {
        VaultKind::TelegramSavedMessages => "tg-saved-messages".into(),
        VaultKind::LocalSegments => format!("local-{}", Uuid::new_v4()),
        _ => format!("tg-{}", req.peer_id.unwrap_or(0).abs()),
    };
    let vault = Vault {
        id,
        name: req.name,
        kind: req.kind,
        peer_id: req.peer_id,
        access_hash: req.access_hash,
        local_dir: req.local_dir,
        pinned_catalog_msg_id: None,
        created_at: unix_now(),
    };
    let saved = state
        .catalog
        .upsert_vault(vault)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(saved))
}

async fn delete_vault(
    State(state): State<AppState>,
    Path(vault_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    state
        .catalog
        .delete_vault(&vault_id)
        .map_err(|e| err_resp(StatusCode::NOT_FOUND, e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

async fn sync_push(
    State(state): State<AppState>,
    Path(vault_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let vault = state
        .catalog
        .get_vault(&vault_id)
        .map_err(|e| err_resp(StatusCode::NOT_FOUND, e.to_string()))?;
    let interop_senapati = state.settings.get().interop_senapati_index;
    let msg_id = state
        .telegram
        .push_catalog_snapshot_with_interop(&state.catalog, &vault, interop_senapati)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "message_id": msg_id })))
}

async fn sync_pull(
    State(state): State<AppState>,
    Path(vault_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let vault = state
        .catalog
        .get_vault(&vault_id)
        .map_err(|e| err_resp(StatusCode::NOT_FOUND, e.to_string()))?;
    let (vaults_merged, nodes_merged) = state
        .telegram
        .pull_catalog_snapshot(&state.catalog, &vault)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({
        "vaults_merged": vaults_merged,
        "nodes_merged": nodes_merged
    })))
}

async fn sync_scan_interop(
    State(state): State<AppState>,
    Path(vault_id): Path<String>,
) -> ApiResult<Json<core_telegram::ChannelScanReport>> {
    let vault = state
        .catalog
        .get_vault(&vault_id)
        .map_err(|e| err_resp(StatusCode::NOT_FOUND, e.to_string()))?;
    let limit = state.settings.get().channel_scan_limit;
    let report = state
        .telegram
        .scan_channel_interop(&state.catalog, &vault, limit)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(report))
}

#[derive(Deserialize, Default)]
struct ScanOrphansReq {
    limit: Option<usize>,
}

async fn scan_vault_orphans(
    State(state): State<AppState>,
    Path(vault_id): Path<String>,
    body: Option<Json<ScanOrphansReq>>,
) -> ApiResult<Json<core_telegram::OrphanScanReport>> {
    let vault = state
        .catalog
        .get_vault(&vault_id)
        .map_err(|e| err_resp(StatusCode::NOT_FOUND, e.to_string()))?;
    if vault.kind == VaultKind::LocalSegments {
        return Ok(Json(core_telegram::OrphanScanReport::default()));
    }
    let configured = state.settings.get().channel_scan_limit;
    let limit = body
        .and_then(|b| b.limit)
        .unwrap_or_else(|| configured.max(2000))
        .clamp(50, 5000);
    let report = state
        .telegram
        .scan_orphan_segments(&state.catalog, &vault, limit)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(report))
}

#[derive(Deserialize)]
struct DeleteOrphansReq {
    message_ids: Vec<i32>,
}

async fn delete_vault_orphans(
    State(state): State<AppState>,
    Path(vault_id): Path<String>,
    Json(req): Json<DeleteOrphansReq>,
) -> ApiResult<Json<serde_json::Value>> {
    let vault = state
        .catalog
        .get_vault(&vault_id)
        .map_err(|e| err_resp(StatusCode::NOT_FOUND, e.to_string()))?;
    if vault.kind == VaultKind::LocalSegments {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "Local vault does not have remote Telegram segments",
        ));
    }
    if state.jobs.has_running_job_for_vault(&vault.id) {
        return Err(err_resp(
            StatusCode::CONFLICT,
            "Không thể xóa mảnh rác khi kho này đang có tác vụ sao lưu/tải lên đang chạy — hãy tạm dừng hoặc đợi hoàn tất trước.",
        ));
    }
    // Safety guard: never allow deleting any message still referenced by a catalog node,
    // pinned catalog snapshot, or saved checkpoint (active or paused).
    let mut protected = std::collections::HashSet::<i32>::new();
    if let Some(pinned) = vault.pinned_catalog_msg_id {
        protected.insert(pinned);
    }
    for node in state.catalog.list_all_nodes_in_vault(&vault.id) {
        for seg in &node.segments {
            if let Some(mid) = seg.telegram_msg_id {
                protected.insert(mid);
            }
        }
    }
    for cp in state.catalog.list_checkpoints() {
        if cp.vault_id != vault.id {
            continue;
        }
        for seg in cp.uploaded_segments.values() {
            if let Some(mid) = seg.telegram_msg_id {
                protected.insert(mid);
            }
        }
    }
    let mut allowed = Vec::new();
    let mut skipped_protected = 0usize;
    let mut seen = std::collections::HashSet::<i32>::new();
    for mid in req.message_ids {
        if mid <= 0 || !seen.insert(mid) {
            continue;
        }
        if protected.contains(&mid) {
            skipped_protected += 1;
        } else {
            allowed.push(mid);
        }
    }
    let deleted_count = if allowed.is_empty() {
        0
    } else {
        state
            .telegram
            .delete_messages(&state.catalog, &vault, &allowed)
            .await
            .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?
    };
    Ok(Json(json!({
        "ok": true,
        "deleted_count": deleted_count,
        "skipped_protected": skipped_protected
    })))
}

async fn empty_vault_trash(
    State(state): State<AppState>,
    Path(vault_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let vault = state
        .catalog
        .get_vault(&vault_id)
        .map_err(|e| err_resp(StatusCode::NOT_FOUND, e.to_string()))?;
    let msg_ids = state
        .catalog
        .empty_trash(&vault_id)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut deleted_remote = 0usize;
    if !msg_ids.is_empty() && vault.kind != VaultKind::LocalSegments {
        if let Ok(n) = state
            .telegram
            .delete_messages(&state.catalog, &vault, &msg_ids)
            .await
        {
            deleted_remote = n;
        }
        sync_remote_after_purge(&state, &vault).await;
    }
    Ok(Json(
        json!({ "ok": true, "deleted_messages": deleted_remote }),
    ))
}

async fn sync_remote_after_purge(state: &AppState, vault: &Vault) {
    let interop_senapati = state.settings.get().interop_senapati_index;
    if let Some(old_snap_id) = vault.pinned_catalog_msg_id {
        let _ = state
            .telegram
            .push_catalog_snapshot_with_interop(&state.catalog, vault, interop_senapati)
            .await;
        let _ = state
            .telegram
            .delete_messages(&state.catalog, vault, &[old_snap_id])
            .await;
    } else if interop_senapati {
        let _ = state
            .telegram
            .push_senapati_interop_index(&state.catalog, vault)
            .await;
    }
}

// ---------- Settings & Storage Maintenance ----------

async fn get_settings(State(state): State<AppState>) -> Json<crate::settings::AppSettings> {
    Json(state.settings.get())
}

async fn update_settings(
    State(state): State<AppState>,
    Json(patch): Json<SettingsPatch>,
) -> ApiResult<Json<crate::settings::AppSettings>> {
    let updated = state
        .settings
        .update(patch)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state
        .telegram
        .set_network_config(TelegramNetworkConfig {
            proxy_url: updated.proxy_url.clone(),
            dns_mode: updated.dns_mode.clone(),
            custom_dns: updated.custom_dns.clone(),
            vpn_mode: updated.vpn_mode.clone(),
            vpn_endpoint: updated.vpn_endpoint.clone(),
        })
        .await;
    Ok(Json(updated))
}

#[derive(Deserialize, Default)]
struct TestNetworkReq {
    proxy_url: Option<String>,
    dns_mode: Option<String>,
    custom_dns: Option<String>,
    vpn_mode: Option<String>,
    vpn_endpoint: Option<String>,
}

async fn test_network_connection(
    State(state): State<AppState>,
    Json(req): Json<TestNetworkReq>,
) -> Json<core_telegram::NetworkTestResult> {
    let cur = state.settings.get();
    let cfg = TelegramNetworkConfig {
        proxy_url: req.proxy_url.or(cur.proxy_url),
        dns_mode: req.dns_mode.unwrap_or(cur.dns_mode),
        custom_dns: req.custom_dns.or(cur.custom_dns),
        vpn_mode: req.vpn_mode.unwrap_or(cur.vpn_mode),
        vpn_endpoint: req.vpn_endpoint.or(cur.vpn_endpoint),
    };
    Json(state.telegram.test_network(&cfg).await)
}

#[derive(Deserialize)]
struct VerifyPinReq {
    pin: String,
}

async fn verify_app_pin(State(state): State<AppState>, Json(req): Json<VerifyPinReq>) -> Response {
    match state.settings.verify_pin(&req.pin) {
        crate::settings::PinVerifyResult::Ok => {
            (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
        }
        crate::settings::PinVerifyResult::Invalid => {
            (StatusCode::OK, Json(json!({ "ok": false }))).into_response()
        }
        crate::settings::PinVerifyResult::LockedOut { retry_after_secs } => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "ok": false, "retry_after_secs": retry_after_secs })),
        )
            .into_response(),
    }
}

fn dir_size_bytes(path: &std::path::Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

async fn get_storage_usage(State(state): State<AppState>) -> Json<serde_json::Value> {
    let data_dir = state.catalog.data_dir().to_path_buf();
    let staging_bytes = dir_size_bytes(&data_dir.join("restore_staging"));
    let local_vault_bytes = dir_size_bytes(&data_dir.join("local_vault"));
    let webview_bytes = dir_size_bytes(&data_dir.join("webview2"));
    let catalog_bytes = dir_size_bytes(&data_dir.join("entries"))
        + fs::metadata(data_dir.join("catalog.json"))
            .map(|m| m.len())
            .unwrap_or(0);
    Json(json!({
        "data_dir": data_dir.to_string_lossy(),
        "staging_bytes": staging_bytes,
        "local_vault_bytes": local_vault_bytes,
        "webview_bytes": webview_bytes,
        "catalog_bytes": catalog_bytes,
        "checkpoints_count": state.catalog.list_checkpoints().len(),
    }))
}

#[derive(Deserialize)]
struct StorageOverviewQuery {
    vault_id: Option<String>,
}

async fn get_storage_overview(
    State(state): State<AppState>,
    Query(q): Query<StorageOverviewQuery>,
) -> Json<serde_json::Value> {
    let scope = q
        .vault_id
        .as_deref()
        .filter(|s| !s.is_empty() && *s != "all");
    let overview = state.catalog.storage_overview(scope);
    let data_dir = state.catalog.data_dir().to_path_buf();
    let staging_bytes = dir_size_bytes(&data_dir.join("restore_staging"));
    let local_vault_bytes = dir_size_bytes(&data_dir.join("local_vault"));
    let webview_bytes = dir_size_bytes(&data_dir.join("webview2"));
    let catalog_bytes = dir_size_bytes(&data_dir.join("entries"))
        + fs::metadata(data_dir.join("catalog.json"))
            .map(|m| m.len())
            .unwrap_or(0);
    let local_drives = browse_local_fs(None).map(|r| r.drives).unwrap_or_default();

    Json(json!({
        "overview": overview,
        "local_disk": {
            "data_dir": data_dir.to_string_lossy(),
            "staging_bytes": staging_bytes,
            "local_vault_bytes": local_vault_bytes,
            "webview_bytes": webview_bytes,
            "catalog_bytes": catalog_bytes,
            "drives": local_drives,
        },
        "checkpoints": build_checkpoint_summaries(&state),
    }))
}

async fn list_checkpoints(State(state): State<AppState>) -> Json<Vec<CheckpointSummary>> {
    Json(build_checkpoint_summaries(&state))
}

#[derive(Deserialize, Default)]
struct ResumeCheckpointReq {
    passphrase: Option<String>,
}

async fn resume_checkpoint(
    State(state): State<AppState>,
    Path(job_key): Path<String>,
    Json(req): Json<ResumeCheckpointReq>,
) -> ApiResult<Json<crate::jobs::JobInfo>> {
    let cp = state
        .catalog
        .get_checkpoint(&job_key)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Checkpoint not found"))?;
    if cp.is_encrypted_checkpoint() && req.passphrase.as_deref().unwrap_or("").is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "Bản sao lưu này có mã hóa đầu cuối — vui lòng nhập đúng mật khẩu cũ để tiếp tục.",
        ));
    }
    let cfg = state.settings.get();
    let split_sources: Vec<String> = cp
        .source_path
        .split(" | ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    let start_req = StartBackupRequest {
        vault_id: cp.vault_id,
        parent_id: cp.parent_id,
        source_path: cp.source_path,
        source_paths: if split_sources.len() > 1 {
            split_sources
        } else {
            Vec::new()
        },
        archive_name: cp.archive_name,
        segment_mb: (cp.segment_size / (1024 * 1024)).max(1),
        codec: cp.codec,
        level: cp.level,
        encryption_passphrase: req.passphrase.filter(|p| !p.is_empty()),
        resume: true,
    };
    let info = state
        .jobs
        .start_zero_disk_backup(
            state.catalog.clone(),
            state.telegram.clone(),
            cfg.upload_workers,
            cfg.interop_senapati_index,
            start_req,
        )
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e))?;
    Ok(Json(info))
}

#[derive(Deserialize, Default)]
struct DeleteCheckpointQuery {
    #[serde(default)]
    delete_remote: bool,
}

async fn delete_checkpoint(
    State(state): State<AppState>,
    Path(job_key): Path<String>,
    Query(query): Query<DeleteCheckpointQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    if state.jobs.is_job_key_running(&job_key) {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "Không thể xóa checkpoint của tác vụ đang chạy — hãy tạm dừng trước.",
        ));
    }
    let mut deleted_remote = 0usize;
    if query.delete_remote {
        if let Some(cp) = state.catalog.get_checkpoint(&job_key) {
            if let Ok(vault) = state.catalog.get_vault(&cp.vault_id) {
                if vault.kind != VaultKind::LocalSegments {
                    let mut live_ids = std::collections::HashSet::<i32>::new();
                    if let Some(pinned) = vault.pinned_catalog_msg_id {
                        live_ids.insert(pinned);
                    }
                    for node in state.catalog.list_all_nodes_in_vault(&vault.id) {
                        for seg in &node.segments {
                            if let Some(mid) = seg.telegram_msg_id {
                                live_ids.insert(mid);
                            }
                        }
                    }
                    let remote_ids: Vec<i32> = cp
                        .uploaded_segments
                        .values()
                        .filter_map(|s| s.telegram_msg_id)
                        .filter(|mid| !live_ids.contains(mid))
                        .collect();
                    if !remote_ids.is_empty() {
                        deleted_remote = state
                            .telegram
                            .delete_messages(&state.catalog, &vault, &remote_ids)
                            .await
                            .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
                    }
                }
            }
        }
    }
    state
        .catalog
        .clear_checkpoint(&job_key)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(
        json!({ "ok": true, "deleted_remote": deleted_remote }),
    ))
}

async fn clear_local_cache(State(state): State<AppState>) -> Json<serde_json::Value> {
    let staging = state.catalog.data_dir().join("restore_staging");
    let freed = dir_size_bytes(&staging);
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    Json(json!({ "ok": true, "freed_bytes": freed }))
}

// ---------- Drive Nodes ----------

#[derive(Deserialize)]
struct ListNodesQuery {
    vault_id: String,
    #[serde(default = "default_browse")]
    view: String,
    parent_id: Option<String>,
}

fn default_browse() -> String {
    "browse".into()
}

async fn list_nodes(
    State(state): State<AppState>,
    Query(q): Query<ListNodesQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let nodes = match q.view.as_str() {
        "backups" => state.catalog.list_backups(&q.vault_id),
        "starred" => state.catalog.list_starred(&q.vault_id),
        "recent" => state.catalog.list_recent(&q.vault_id, 50),
        "trash" => state.catalog.list_trashed(&q.vault_id),
        _ => state
            .catalog
            .list_children(&q.vault_id, q.parent_id.as_deref()),
    };
    let breadcrumbs = q
        .parent_id
        .as_deref()
        .map(|pid| state.catalog.breadcrumbs(pid))
        .unwrap_or_default();
    let stats = state.catalog.stats(&q.vault_id);
    Ok(Json(json!({
        "nodes": nodes,
        "breadcrumbs": breadcrumbs,
        "stats": stats
    })))
}

#[derive(Deserialize)]
struct SearchQuery {
    vault_id: String,
    q: String,
}

async fn search_nodes(
    State(state): State<AppState>,
    Query(q): Query<SearchQuery>,
) -> Json<Vec<core_catalog::models::SearchHit>> {
    Json(state.catalog.search(&q.vault_id, &q.q, 60))
}

#[derive(Deserialize)]
struct CreateFolderReq {
    vault_id: String,
    parent_id: Option<String>,
    name: String,
}

async fn create_folder(
    State(state): State<AppState>,
    Json(req): Json<CreateFolderReq>,
) -> ApiResult<Json<DriveNode>> {
    let node = state
        .catalog
        .create_folder(&req.vault_id, req.parent_id, req.name)
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(node))
}

#[derive(Deserialize)]
struct UpdateNodeReq {
    name: Option<String>,
    parent_id: Option<String>,
    #[serde(default)]
    move_to_root: bool,
    starred: Option<bool>,
    trashed: Option<bool>,
}

async fn update_node(
    State(state): State<AppState>,
    Path(node_id): Path<String>,
    Json(req): Json<UpdateNodeReq>,
) -> ApiResult<Json<DriveNode>> {
    let mut node = state
        .catalog
        .get_node(&node_id)
        .map_err(|e| err_resp(StatusCode::NOT_FOUND, e.to_string()))?;

    if let Some(name) = req.name {
        node = state
            .catalog
            .rename_node(&node_id, &name)
            .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    }
    if req.move_to_root {
        node = state
            .catalog
            .move_node(&node_id, None)
            .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    } else if let Some(pid) = req.parent_id {
        node = state
            .catalog
            .move_node(&node_id, Some(pid))
            .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    }
    if let Some(starred) = req.starred {
        node = state
            .catalog
            .set_starred(&node_id, starred)
            .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    }
    if let Some(trashed) = req.trashed {
        node = if trashed {
            state.catalog.trash_node(&node_id)
        } else {
            state.catalog.restore_node(&node_id)
        }
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    }
    Ok(Json(node))
}

#[derive(Deserialize)]
struct DeleteQuery {
    #[serde(default = "default_true")]
    purge_remote: bool,
}

fn default_true() -> bool {
    true
}

async fn delete_node(
    State(state): State<AppState>,
    Path(node_id): Path<String>,
    Query(q): Query<DeleteQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let node = state
        .catalog
        .get_node(&node_id)
        .map_err(|e| err_resp(StatusCode::NOT_FOUND, e.to_string()))?;
    let vault = state.catalog.get_vault(&node.vault_id).ok();

    let msg_ids = state
        .catalog
        .delete_node_permanently(&node_id)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut deleted_remote = 0usize;
    if q.purge_remote && !msg_ids.is_empty() {
        if let Some(v) = vault {
            if v.kind != VaultKind::LocalSegments {
                if let Ok(n) = state
                    .telegram
                    .delete_messages(&state.catalog, &v, &msg_ids)
                    .await
                {
                    deleted_remote = n;
                }
                sync_remote_after_purge(&state, &v).await;
            }
        }
    }
    Ok(Json(json!({
        "ok": true,
        "deleted_remote_messages": deleted_remote
    })))
}

#[derive(Deserialize)]
struct EntriesQuery {
    q: Option<String>,
}

async fn get_archive_entries(
    State(state): State<AppState>,
    Path(node_id): Path<String>,
    Query(q): Query<EntriesQuery>,
) -> ApiResult<Json<Vec<core_archive::manifest::ArchiveEntrySummary>>> {
    let entries = state
        .catalog
        .load_archive_entries(&node_id)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let tokens = q.q.as_deref().map(tokenize_query).unwrap_or_default();
    let filtered: Vec<_> = entries
        .into_iter()
        .filter(|e| matches_all_tokens(&e.path, &tokens))
        .take(500)
        .collect();
    Ok(Json(filtered))
}

async fn upload_file(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> ApiResult<Json<DriveNode>> {
    let mut vault_id = String::new();
    let mut parent_id: Option<String> = None;
    let mut file_name = String::new();
    let mut file_bytes: Vec<u8> = Vec::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?
    {
        match field.name() {
            Some("vault_id") => {
                vault_id = field.text().await.unwrap_or_default();
            }
            Some("parent_id") => {
                let s = field.text().await.unwrap_or_default();
                if !s.is_empty() {
                    parent_id = Some(s);
                }
            }
            Some("file") => {
                file_name = field
                    .file_name()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "uploaded.bin".into());
                file_bytes = field
                    .bytes()
                    .await
                    .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?
                    .to_vec();
            }
            _ => {}
        }
    }

    if vault_id.is_empty() || file_name.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "vault_id and file are required",
        ));
    }

    let vault = state
        .catalog
        .get_vault(&vault_id)
        .map_err(|e| err_resp(StatusCode::NOT_FOUND, e.to_string()))?;
    let size = file_bytes.len() as u64;
    let sha = to_hex_lower(&Sha256::digest(&file_bytes));
    let mime = mime_guess::from_path(&file_name)
        .first_or_octet_stream()
        .to_string();
    let node_id = Uuid::new_v4().to_string();

    let segment = if vault.kind == VaultKind::LocalSegments {
        let local_root = vault
            .local_dir
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| state.catalog.data_dir().join("local_vault"));
        let files_dir = local_root.join("files");
        fs::create_dir_all(&files_dir)
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let dest = files_dir.join(format!("{node_id}_{file_name}"));
        let mut f = File::create(&dest)
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        f.write_all(&file_bytes)
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        RemoteSegment {
            index: 1,
            offset: 0,
            size,
            sha256: sha.clone(),
            file_name: file_name.clone(),
            telegram_msg_id: None,
            local_path: Some(dest.to_string_lossy().into_owned()),
        }
    } else {
        let cfg = state.settings.get();
        let now_ts = unix_now();
        let folder_path = state.catalog.folder_path_of(parent_id.as_deref());
        let caption = if cfg.interop_mahmud_captions {
            encode_mahmud_caption(&MahmudFileManifest {
                version: 1,
                file_id: node_id.clone(),
                name: file_name.clone(),
                folder_path,
                folder_id: None,
                mime_type: mime.clone(),
                size_bytes: size as i64,
                content_hash: Some(sha.clone()),
                hidden: false,
                archived: false,
                favorite: false,
                trashed_at: None,
                encrypted: false,
                created_at: to_epoch_ms(now_ts),
                modified_at: to_epoch_ms(now_ts),
                part_count: 0,
                part_index: 0,
                part_offset: 0,
                part_size: 0,
            })
        } else {
            format!("[StreamVault File] {file_name}\nsha256:{sha}")
        };
        let _ = state
            .telegram
            .resolve_and_heal_vault_peer(&state.catalog, &vault)
            .await;
        let (msg_id, _) = state
            .telegram
            .upload_document_bytes(
                &vault,
                file_name.clone(),
                caption,
                &file_bytes,
                cfg.upload_workers,
                None,
                |_, _| {},
            )
            .await
            .map_err(|e| err_resp(StatusCode::BAD_GATEWAY, e.to_string()))?;
        RemoteSegment {
            index: 1,
            offset: 0,
            size,
            sha256: sha.clone(),
            file_name: file_name.clone(),
            telegram_msg_id: Some(msg_id),
            local_path: None,
        }
    };

    let now = unix_now();
    let node = DriveNode {
        id: node_id,
        vault_id,
        parent_id,
        name: file_name,
        kind: NodeKind::File,
        size,
        stored_size: size,
        mime_type: mime,
        sha256: Some(sha),
        encrypted: false,
        starred: false,
        created_at: now,
        modified_at: now,
        trashed_at: None,
        segments: vec![segment],
        archive_manifest: None,
        source_path: None,
    };
    let saved = state
        .catalog
        .upsert_node(node)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if vault.kind != VaultKind::LocalSegments && state.settings.get().interop_senapati_index {
        let tg = state.telegram.clone();
        let cat = state.catalog.clone();
        let v = vault.clone();
        tokio::spawn(async move {
            let _ = tg.push_senapati_interop_index(&cat, &v).await;
        });
    }
    Ok(Json(saved))
}

#[derive(Deserialize)]
struct StreamQuery {
    #[serde(default)]
    download: Option<u8>,
    #[serde(default)]
    passphrase: Option<String>,
}

/// Zero-copy HTTP file streaming with `Range` (`206 Partial Content`) support, concurrent
/// MTProto download workers, and transparent on-the-fly `SVEF01` E2EE decryption!
async fn stream_node_file(
    State(state): State<AppState>,
    Path(node_id): Path<String>,
    Query(q): Query<StreamQuery>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let node = state
        .catalog
        .get_node(&node_id)
        .map_err(|e| (StatusCode::NOT_FOUND, e.to_string()))?;
    let seg = node
        .segments
        .first()
        .ok_or_else(|| (StatusCode::NOT_FOUND, "node has no file payload".into()))?;
    let vault = state
        .catalog
        .get_vault(&node.vault_id)
        .map_err(|e| (StatusCode::NOT_FOUND, e.to_string()))?;

    let settings = state.settings.get();
    let dl_workers = settings.download_workers.clamp(1, 16);
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| parse_single_range(s, if node.encrypted { node.size } else { seg.size }));

    let (bytes, status, content_range) = if let Some(local_p) = seg.local_path.as_deref() {
        let mut f = File::open(local_p)
            .map_err(|e| (StatusCode::NOT_FOUND, format!("local file missing: {e}")))?;
        let total = f.metadata().map(|m| m.len()).unwrap_or(seg.size);
        if node.encrypted {
            let mut raw = Vec::new();
            f.read_to_end(&mut raw)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            let pass = q
                .passphrase
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (StatusCode::UNAUTHORIZED, "E2EE_PASSPHRASE_REQUIRED".into()))?;
            let plain = decrypt_svef_bytes(&raw, pass)
                .map_err(|e| (StatusCode::FORBIDDEN, e.to_string()))?;
            if let Some((start, end)) = range {
                let ptotal = plain.len() as u64;
                let s = (start as usize).min(plain.len());
                let e = ((end + 1) as usize).min(plain.len());
                (
                    plain[s..e].to_vec(),
                    StatusCode::PARTIAL_CONTENT,
                    Some(format!("bytes {s}-{}/{ptotal}", e.saturating_sub(1))),
                )
            } else {
                (plain, StatusCode::OK, None)
            }
        } else if let Some((start, end)) = range {
            let len = (end.min(total.saturating_sub(1)) - start + 1) as usize;
            let mut buf = vec![0u8; len];
            f.seek(SeekFrom::Start(start))
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            f.read_exact(&mut buf)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            (
                buf,
                StatusCode::PARTIAL_CONTENT,
                Some(format!("bytes {start}-{}/{total}", start + len as u64 - 1)),
            )
        } else {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            (buf, StatusCode::OK, None)
        }
    } else {
        let msg_id = seg.telegram_msg_id.ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                "segment missing telegram_msg_id".into(),
            )
        })?;
        let (client, _, _) = state
            .telegram
            .ensure_connected()
            .await
            .map_err(|e| (StatusCode::UNAUTHORIZED, e.to_string()))?;
        let peer = state
            .telegram
            .resolve_and_heal_vault_peer(&state.catalog, &vault)
            .await
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

        let chunk_cap = (settings.stream_chunk_mb.clamp(1, 16) as u64) * 1024 * 1024;
        if node.encrypted {
            let pass = q
                .passphrase
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (StatusCode::UNAUTHORIZED, "E2EE_PASSPHRASE_REQUIRED".into()))?;
            let raw = download_message_bytes_concurrent(&client, peer, msg_id, dl_workers)
                .await
                .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
            let plain = if is_svef_encrypted(&raw) {
                decrypt_svef_bytes(&raw, pass)
                    .map_err(|e| (StatusCode::FORBIDDEN, e.to_string()))?
            } else {
                raw
            };
            if let Some((start, end)) = range {
                let ptotal = plain.len() as u64;
                let s = (start as usize).min(plain.len());
                let e = ((end + 1) as usize).min(plain.len());
                (
                    plain[s..e].to_vec(),
                    StatusCode::PARTIAL_CONTENT,
                    Some(format!("bytes {s}-{}/{ptotal}", e.saturating_sub(1))),
                )
            } else {
                (plain, StatusCode::OK, None)
            }
        } else if let Some((start, end)) = range {
            let capped_end = end.min(start + chunk_cap - 1);
            let (buf, total) = download_message_range(&client, peer, msg_id, start, capped_end)
                .await
                .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
            let actual_end = start + buf.len().saturating_sub(1) as u64;
            (
                buf,
                StatusCode::PARTIAL_CONTENT,
                Some(format!("bytes {start}-{actual_end}/{total}")),
            )
        } else if node.segments.len() > 1 {
            // Reassemble multi-part direct file (>2 GB split) seamlessly with concurrent workers
            let mut full = Vec::new();
            for s in &node.segments {
                if let Some(mid) = s.telegram_msg_id {
                    let part = download_message_bytes_concurrent(&client, peer, mid, dl_workers)
                        .await
                        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
                    full.extend_from_slice(&part);
                }
            }
            (full, StatusCode::OK, None)
        } else {
            let buf = download_message_bytes_concurrent(&client, peer, msg_id, dl_workers)
                .await
                .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
            (buf, StatusCode::OK, None)
        }
    };

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, &node.mime_type)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, bytes.len());

    if let Some(cr) = content_range {
        builder = builder.header(header::CONTENT_RANGE, cr);
    }
    if q.download == Some(1) {
        let safe_name = node.name.replace('"', "_");
        builder = builder.header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{safe_name}\""),
        );
    }

    builder
        .body(Body::from(bytes))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

fn parse_single_range(header_val: &str, total: u64) -> Option<(u64, u64)> {
    let spec = header_val.strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;
    let start: u64 = start_s.parse().ok()?;
    let end: u64 = if end_s.is_empty() {
        total.saturating_sub(1)
    } else {
        end_s.parse().ok()?
    };
    if start > end || total == 0 {
        return None;
    }
    Some((start, end.min(total - 1)))
}

// ---------- Local FS Browser ----------

#[derive(Deserialize)]
struct FsQuery {
    path: Option<String>,
}

async fn fs_browse(
    Query(q): Query<FsQuery>,
) -> ApiResult<Json<crate::fs_browse::FsBrowseResponse>> {
    let res = browse_local_fs(q.path.as_deref())
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(res))
}

// ---------- Jobs ----------

async fn start_backup_job(
    State(state): State<AppState>,
    Json(req): Json<StartBackupRequest>,
) -> ApiResult<Json<crate::jobs::JobInfo>> {
    let cfg = state.settings.get();
    let info = state
        .jobs
        .start_zero_disk_backup(
            state.catalog.clone(),
            state.telegram.clone(),
            cfg.upload_workers,
            cfg.interop_senapati_index,
            req,
        )
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e))?;
    Ok(Json(info))
}

async fn start_direct_upload_job(
    State(state): State<AppState>,
    Json(req): Json<StartDirectUploadRequest>,
) -> ApiResult<Json<crate::jobs::JobInfo>> {
    let cfg = state.settings.get();
    let info = state
        .jobs
        .start_direct_upload(
            state.catalog.clone(),
            state.telegram.clone(),
            cfg.upload_workers,
            req,
        )
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e))?;
    Ok(Json(info))
}

async fn start_restore_job(
    State(state): State<AppState>,
    Json(req): Json<StartRestoreRequest>,
) -> ApiResult<Json<crate::jobs::JobInfo>> {
    let cfg = state.settings.get();
    let info = state
        .jobs
        .start_restore(
            state.catalog.clone(),
            state.telegram.clone(),
            cfg.download_workers,
            req,
        )
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e))?;
    Ok(Json(info))
}

async fn clear_finished_jobs(State(state): State<AppState>) -> Json<serde_json::Value> {
    let cleared = state.jobs.clear_finished();
    Json(json!({ "ok": true, "cleared": cleared }))
}

async fn cancel_job(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
) -> Json<serde_json::Value> {
    let cancelled = state.jobs.cancel(&job_id);
    Json(json!({ "ok": cancelled }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_and_token_helpers_block_cross_origin_requests() {
        assert!(is_loopback_host("127.0.0.1:7878"));
        assert!(is_loopback_host("localhost:5173"));
        assert!(is_loopback_host("[::1]:7878"));
        assert!(!is_loopback_host("evil.com"));
        assert!(!is_loopback_host("127.0.0.1.evil.com:7878"));

        assert!(is_loopback_origin("http://127.0.0.1:7878"));
        assert!(is_loopback_origin("http://localhost:5173"));
        assert!(!is_loopback_origin("https://evil.example"));

        assert!(ct_eq_str("secret123", "secret123"));
        assert!(!ct_eq_str("secret123", "secret124"));
        assert!(!ct_eq_str("short", "longer"));

        assert_eq!(
            extract_query_param(Some("a=1&sv_token=deadbeef&b=2"), "sv_token").as_deref(),
            Some("deadbeef")
        );
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            "other=1; sv_session=cafe1234; foo=bar".parse().unwrap(),
        );
        assert_eq!(
            extract_cookie(&headers, "sv_session").as_deref(),
            Some("cafe1234")
        );
    }
}
