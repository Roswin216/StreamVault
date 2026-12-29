pub mod error;
pub mod interop;
pub mod qr;
pub mod session;
pub mod transfer;

use core_archive::manifest::to_hex_lower;
use core_catalog::models::{opt_i64_str, DriveNode, NodeKind, RemoteSegment, Vault, VaultKind};
use core_catalog::{unix_now, CatalogStore};
use error::{Result, TelegramError};
use grammers_client::client::PasswordToken;
use grammers_client::media::Media;
use grammers_client::message::InputMessage;
use grammers_client::peer::{Peer, User};
use grammers_client::{Client, SignInError};
use grammers_mtsender::{ConnectionParams, InvocationError, SenderPool};
use grammers_session::types::{PeerAuth, PeerId, PeerInfo, PeerRef, UpdateState, UpdatesState};
use grammers_session::Session;
use grammers_tl_types as tl;
use interop::{
    build_senapati_index_payloads, decode_mahmud_caption, decode_senapati_index_message,
    encode_senapati_chunk, is_senapati_folder_mime, normalize_mahmud_folder_path, to_epoch_secs,
};
use qr::{build_qr_challenge, QrLoginChallenge};
use serde::{Deserialize, Serialize};
use session::JsonFileSession;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tracing::{info, warn};
use transfer::{download_message_bytes, upload_bytes_concurrent};

/// Persisted Telegram API credentials (`my.telegram.org`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramCredentials {
    pub api_id: i32,
    pub api_hash: String,
}

/// Public summary of the currently authenticated Telegram account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountSummary {
    pub user_id: i64,
    pub first_name: String,
    pub last_name: Option<String>,
    pub username: Option<String>,
    pub phone: Option<String>,
    pub is_premium: bool,
}

/// Summary of an accessible Telegram chat/channel that can be attached as a StreamVault storage vault.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramDialogInfo {
    pub peer_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "opt_i64_str")]
    pub access_hash: Option<i64>,
    pub title: String,
    pub kind: VaultKind,
    pub username: Option<String>,
}

/// Summary returned by [`TelegramService::scan_channel_interop`] after importing files & folders
/// from `Mahmud0808/TeleDrive`, `senapati484/teledrive`, `StreamVault`, and raw Telegram messages.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChannelScanReport {
    pub messages_scanned: usize,
    pub imported_senapati: usize,
    pub imported_mahmud: usize,
    pub imported_streamvault: usize,
    pub imported_raw_media: usize,
    pub total_added: usize,
}

/// A StreamVault segment/manifest message on Telegram that is not referenced by any catalog node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrphanSegmentItem {
    pub message_id: i32,
    pub file_name: String,
    pub size: u64,
    pub uploaded_at: i64,
    /// `"zip64_segment"` | `"e2ee_segment"` | `"e2ee_file"` | `"manifest"`
    pub kind: String,
    pub seg_index: Option<u32>,
    pub sha256: Option<String>,
    /// `true` if still referenced by a local resumable checkpoint (protected by default).
    pub in_checkpoint: bool,
    pub checkpoint_name: Option<String>,
}

/// Result returned by [`TelegramService::scan_orphan_segments`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OrphanScanReport {
    pub messages_scanned: usize,
    pub orphan_count: usize,
    pub orphan_bytes: u64,
    pub checkpoint_count: usize,
    pub checkpoint_bytes: u64,
    pub items: Vec<OrphanSegmentItem>,
}

/// Parse StreamVault-internal segment/manifest/E2EE captions.
/// Returns `(kind, seg_index, sha256)` or `None` for regular files, catalog snapshots, or TeleDrive items.
pub fn parse_sv_segment_caption(text: &str) -> Option<(&'static str, Option<u32>, Option<String>)> {
    let trimmed = text.trim();
    if trimmed.contains("[StreamVault Catalog Snapshot]") {
        return None;
    }
    let kind = if trimmed.starts_with("[StreamVault Manifest]") {
        "manifest"
    } else if trimmed.starts_with("[StreamVault]") {
        "zip64_segment"
    } else if trimmed.starts_with("[SV-E2EE-V1] seg:") {
        "e2ee_segment"
    } else if trimmed.starts_with("[SV-E2EE-V1] file") {
        "e2ee_file"
    } else {
        return None;
    };
    let mut seg_index = None;
    let mut sha256 = None;
    for line in trimmed.lines() {
        for part in line.split_whitespace() {
            if let Some(rest) = part.strip_prefix("seg:") {
                if let Ok(idx) = rest.parse::<u32>() {
                    seg_index = Some(idx);
                }
            } else if let Some(rest) = part.strip_prefix("sha256:") {
                if !rest.is_empty() {
                    sha256 = Some(rest.to_string());
                }
            }
        }
    }
    Some((kind, seg_index, sha256))
}

/// Result of Step 1 (`verify_and_save_credentials`), verifying `(api_id, api_hash)` live against
/// Telegram before advancing to Phone / QR login.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CredentialsVerifyStatus {
    Ready {
        api_id: i32,
        api_hash_hint: String,
        initial_qr: QrLoginChallenge,
    },
    Authorized {
        api_id: i32,
        account: AccountSummary,
    },
    PasswordRequired {
        api_id: i32,
        hint: Option<String>,
    },
}

/// Metadata describing a dispatched Telegram login verification code.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SentCodeInfo {
    pub phone: String,
    pub delivery: String,
    pub next_delivery: Option<String>,
    pub code_length: usize,
    pub timeout_seconds: u32,
    pub email_pattern: Option<String>,
}

/// Result of requesting a phone login code (normally `CodeSent`, or immediately `Authorized`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PhoneCodeStartResult {
    CodeSent { sent_code: SentCodeInfo },
    Authorized { account: AccountSummary },
    PasswordRequired { hint: Option<String> },
}

/// Current state returned by QR login polling.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum QrPollStatus {
    Pending { challenge: QrLoginChallenge },
    Authorized { account: AccountSummary },
    PasswordRequired { hint: Option<String> },
}

struct ActiveConnection {
    creds: TelegramCredentials,
    session: Arc<JsonFileSession>,
    client: Client,
    runner_task: JoinHandle<()>,
}

#[derive(Clone)]
struct PendingPhoneState {
    phone: String,
    phone_code_hash: String,
}

enum PendingAuth {
    None,
    PhoneCode(PendingPhoneState),
    Password { token: PasswordToken },
}

/// Validate `api_id` and `api_hash` formatting before contacting Telegram.
pub fn validate_credentials(api_id: i32, api_hash: &str) -> Result<TelegramCredentials> {
    if api_id <= 0 {
        return Err(TelegramError::Auth(
            "API_ID_FORMAT: API ID must be a positive integer from my.telegram.org".into(),
        ));
    }
    let clean_hash = api_hash.trim();
    if clean_hash.len() != 32 || !clean_hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(TelegramError::Auth(format!(
            "API_HASH_FORMAT: API Hash must be exactly 32 hex characters (got {})",
            clean_hash.len()
        )));
    }
    Ok(TelegramCredentials {
        api_id,
        api_hash: clean_hash.to_ascii_lowercase(),
    })
}

/// Produce a safe display hint like `"457f••••••••ab15"` without exposing the full `api_hash`.
pub fn mask_api_hash(hash: &str) -> String {
    let trimmed = hash.trim();
    if trimmed.len() <= 8 {
        return "••••••••".into();
    }
    let start = &trimmed[..4];
    let end = &trimmed[trimmed.len() - 4..];
    format!("{start}••••••••{end}")
}

/// Network transport preferences applied to Telegram MTProto connections.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramNetworkConfig {
    pub proxy_url: Option<String>,
    pub dns_mode: String,
    pub custom_dns: Option<String>,
    pub vpn_mode: String,
    pub vpn_endpoint: Option<String>,
}

impl TelegramNetworkConfig {
    /// Normalize effective SOCKS5 proxy URL accepted by `grammers-mtsender`.
    pub fn effective_socks5_proxy(&self) -> Option<String> {
        let candidate = self
            .proxy_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                if self.vpn_mode == "custom" {
                    self.vpn_endpoint
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| s.starts_with("socks5://") || s.starts_with("socks5h://"))
                } else {
                    None
                }
            })?;
        if let Some(rest) = candidate.strip_prefix("socks5h://") {
            Some(format!("socks5://{rest}"))
        } else if candidate.starts_with("socks5://") {
            Some(candidate.to_string())
        } else {
            None
        }
    }

    /// Resolve active DNS server address (`ip:53`) if a non-system DNS is configured.
    pub fn dns_server_addr(&self) -> Option<String> {
        match self.dns_mode.as_str() {
            "cloudflare" => Some("1.1.1.1:53".into()),
            "google" => Some("8.8.8.8:53".into()),
            "quad9" => Some("9.9.9.9:53".into()),
            "custom" => self
                .custom_dns
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let clean = s
                        .trim_start_matches("https://")
                        .trim_start_matches("http://")
                        .split('/')
                        .next()
                        .unwrap_or(s);
                    if clean.contains(':') {
                        clean.to_string()
                    } else {
                        format!("{clean}:53")
                    }
                }),
            _ => None,
        }
    }
}

/// Live result of testing Proxy / DNS / Telegram DC connectivity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkTestResult {
    pub ok: bool,
    pub target: String,
    pub latency_ms: u64,
    pub dns_ok: Option<bool>,
    pub message: String,
}

/// High-level async Telegram MTProto controller shared by both the CLI and Web/Desktop server.
#[derive(Clone)]
pub struct TelegramService {
    data_dir: PathBuf,
    conn: Arc<Mutex<Option<ActiveConnection>>>,
    pending_auth: Arc<Mutex<PendingAuth>>,
    network: Arc<std::sync::RwLock<TelegramNetworkConfig>>,
}

impl TelegramService {
    pub fn new(data_dir: impl AsRef<Path>) -> Self {
        Self {
            data_dir: data_dir.as_ref().to_path_buf(),
            conn: Arc::new(Mutex::new(None)),
            pending_auth: Arc::new(Mutex::new(PendingAuth::None)),
            network: Arc::new(std::sync::RwLock::new(TelegramNetworkConfig::default())),
        }
    }

    /// Set initial network configuration synchronously at startup (before any connection exists).
    pub fn init_network_config(&self, cfg: TelegramNetworkConfig) {
        let mut guard = self.network.write().expect("network lock");
        *guard = cfg;
    }

    /// Update network proxy / DNS / VPN settings; reconnects active MTProto session if proxy changed.
    pub async fn set_network_config(&self, cfg: TelegramNetworkConfig) {
        let proxy_changed = {
            let mut guard = self.network.write().expect("network lock");
            let old_proxy = guard.effective_socks5_proxy();
            let new_proxy = cfg.effective_socks5_proxy();
            *guard = cfg;
            old_proxy != new_proxy
        };
        if proxy_changed {
            self.disconnect_active(false).await;
        }
    }

    pub fn get_network_config(&self) -> TelegramNetworkConfig {
        self.network.read().expect("network lock").clone()
    }

    /// Probe TCP reachability of the configured Proxy/VPN endpoint (or Telegram DC5) and optional DNS.
    pub async fn test_network(&self, cfg: &TelegramNetworkConfig) -> NetworkTestResult {
        use std::time::{Duration, Instant};

        // Optional DNS check
        let dns_ok = if let Some(dns_addr) = cfg.dns_server_addr() {
            let ok = tokio::time::timeout(
                Duration::from_secs(3),
                tokio::net::TcpStream::connect(&dns_addr),
            )
            .await
            .map(|r| r.is_ok())
            .unwrap_or(false);
            Some(ok)
        } else {
            None
        };

        // Check proxy URL or direct Telegram DC5 (Singapore: 91.108.56.130:443)
        let (target, label) = if let Some(raw_proxy) = cfg
            .proxy_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                if cfg.vpn_mode == "custom" {
                    cfg.vpn_endpoint
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                } else {
                    None
                }
            }) {
            let stripped = raw_proxy
                .trim_start_matches("socks5h://")
                .trim_start_matches("socks5://")
                .trim_start_matches("http://")
                .trim_start_matches("https://");
            let host_port = stripped
                .rsplit('@')
                .next()
                .unwrap_or(stripped)
                .split('/')
                .next()
                .unwrap_or(stripped)
                .to_string();
            (host_port, format!("Proxy ({raw_proxy})"))
        } else {
            (
                "91.108.56.130:443".to_string(),
                "Telegram DC5 (91.108.56.130:443)".to_string(),
            )
        };

        let started = Instant::now();
        match tokio::time::timeout(
            Duration::from_secs(4),
            tokio::net::TcpStream::connect(&target),
        )
        .await
        {
            Ok(Ok(_)) => {
                let ms = started.elapsed().as_millis() as u64;
                let warn_note = if let Some(raw) = cfg
                    .proxy_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if !raw.starts_with("socks5://") && !raw.starts_with("socks5h://") {
                        " (Lưu ý: MTProto chỉ hỗ trợ socks5:// — vui lòng dùng cổng SOCKS5 của proxy/VPN)"
                    } else {
                        ""
                    }
                } else {
                    ""
                };
                NetworkTestResult {
                    ok: true,
                    target: label,
                    latency_ms: ms,
                    dns_ok,
                    message: format!("Kết nối thành công ({ms} ms){warn_note}"),
                }
            }
            Ok(Err(e)) => NetworkTestResult {
                ok: false,
                target: label,
                latency_ms: started.elapsed().as_millis() as u64,
                dns_ok,
                message: format!("Không thể kết nối: {e}"),
            },
            Err(_) => NetworkTestResult {
                ok: false,
                target: label,
                latency_ms: started.elapsed().as_millis() as u64,
                dns_ok,
                message: "Quá thời gian kết nối (timeout 4s)".into(),
            },
        }
    }

    fn config_path(&self) -> PathBuf {
        self.data_dir.join("telegram_config.json")
    }

    fn session_path(&self) -> PathBuf {
        self.data_dir.join("telegram_session.json")
    }

    pub fn load_saved_credentials(&self) -> Option<TelegramCredentials> {
        let content = fs::read_to_string(self.config_path()).ok()?;
        let creds: TelegramCredentials = serde_json::from_str(&content).ok()?;
        validate_credentials(creds.api_id, &creds.api_hash).ok()
    }

    pub fn saved_credentials_hint(&self) -> Option<(i32, String)> {
        let creds = self.load_saved_credentials()?;
        Some((creds.api_id, mask_api_hash(&creds.api_hash)))
    }

    pub fn save_credentials(&self, creds: &TelegramCredentials) -> Result<()> {
        fs::create_dir_all(&self.data_dir)?;
        let json = serde_json::to_vec_pretty(creds)?;
        let path = self.config_path();
        let tmp = path.with_extension("json.tmp");
        {
            use std::io::Write;
            let mut f = fs::File::create(&tmp)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
            }
            f.write_all(&json)?;
            let _ = f.sync_all();
        }
        #[cfg(windows)]
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
        fs::rename(&tmp, &path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    if let Ok(dir) = fs::File::open(parent) {
                        let _ = dir.sync_all();
                    }
                }
            }
        }
        Ok(())
    }

    pub fn clear_saved_credentials(&self) -> Result<()> {
        if self.config_path().exists() {
            let _ = fs::remove_file(self.config_path());
        }
        Ok(())
    }

    fn resolve_creds(
        &self,
        api_id: Option<i32>,
        api_hash: Option<String>,
    ) -> Result<TelegramCredentials> {
        match (api_id, api_hash) {
            (Some(id), Some(hash)) if !hash.trim().is_empty() => validate_credentials(id, &hash),
            (Some(id), _) => {
                if let Some(saved) = self.load_saved_credentials() {
                    if saved.api_id == id {
                        return Ok(saved);
                    }
                }
                Err(TelegramError::Auth(
                    "API_HASH_FORMAT: Please enter your 32-character API Hash".into(),
                ))
            }
            _ => self
                .load_saved_credentials()
                .ok_or(TelegramError::NotConfigured),
        }
    }

    async fn disconnect_active(&self, clear_session_file: bool) {
        let mut guard = self.conn.lock().await;
        if let Some(old) = guard.take() {
            old.client.disconnect();
            old.runner_task.abort();
            if clear_session_file {
                let _ = old.session.clear();
            }
        } else if clear_session_file && self.session_path().exists() {
            let _ = fs::remove_file(self.session_path());
        }
    }

    async fn connect_internal(
        &self,
        creds: TelegramCredentials,
        persist_config: bool,
        reset_session_on_api_change: bool,
    ) -> Result<(Client, Arc<JsonFileSession>)> {
        let saved_before = self.load_saved_credentials();
        let mut guard = self.conn.lock().await;

        if let Some(existing) = guard.as_ref() {
            if existing.creds.api_id == creds.api_id && existing.creds.api_hash == creds.api_hash {
                if persist_config {
                    self.save_credentials(&creds)?;
                }
                return Ok((existing.client.clone(), Arc::clone(&existing.session)));
            }
        }

        let api_id_changed = guard
            .as_ref()
            .map(|c| c.creds.api_id != creds.api_id)
            .or_else(|| saved_before.as_ref().map(|c| c.api_id != creds.api_id))
            .unwrap_or(false);

        if let Some(old) = guard.take() {
            old.client.disconnect();
            old.runner_task.abort();
            if reset_session_on_api_change && api_id_changed {
                let _ = old.session.clear();
            }
        } else if reset_session_on_api_change && api_id_changed && self.session_path().exists() {
            let _ = fs::remove_file(self.session_path());
        }

        if persist_config {
            self.save_credentials(&creds)?;
        }

        let session = Arc::new(JsonFileSession::open(self.session_path())?);
        let proxy_url = self
            .network
            .read()
            .expect("network lock")
            .effective_socks5_proxy();
        let params = ConnectionParams {
            device_model: "StreamVault Desktop".into(),
            system_version: "Windows".into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
            system_lang_code: "en".into(),
            lang_code: "en".into(),
            proxy_url,
            ..ConnectionParams::default()
        };
        let SenderPool { runner, handle, .. } =
            SenderPool::with_configuration(Arc::clone(&session), creds.api_id, params);
        let client = Client::new(handle);
        let runner_task = tokio::spawn(async move {
            runner.run().await;
        });

        let cloned_client = client.clone();
        let cloned_session = Arc::clone(&session);
        *guard = Some(ActiveConnection {
            creds,
            session,
            client,
            runner_task,
        });
        Ok((cloned_client, cloned_session))
    }

    /// Connect using provided `api_id` + `api_hash` and persist them.
    pub async fn connect(&self, creds: TelegramCredentials) -> Result<Client> {
        let valid = validate_credentials(creds.api_id, &creds.api_hash)?;
        let (client, _) = self.connect_internal(valid, true, true).await?;
        Ok(client)
    }

    /// Lazily connect using previously persisted credentials.
    pub async fn ensure_connected(
        &self,
    ) -> Result<(Client, TelegramCredentials, Arc<JsonFileSession>)> {
        {
            let guard = self.conn.lock().await;
            if let Some(active) = guard.as_ref() {
                return Ok((
                    active.client.clone(),
                    active.creds.clone(),
                    Arc::clone(&active.session),
                ));
            }
        }
        let creds = self
            .load_saved_credentials()
            .ok_or(TelegramError::NotConfigured)?;
        self.connect_internal(creds, false, false).await?;
        let guard = self.conn.lock().await;
        let active = guard.as_ref().ok_or(TelegramError::NotConfigured)?;
        Ok((
            active.client.clone(),
            active.creds.clone(),
            Arc::clone(&active.session),
        ))
    }

    pub async fn is_authorized(&self) -> bool {
        let Ok((client, _, _)) = self.ensure_connected().await else {
            return false;
        };
        client.is_authorized().await.unwrap_or(false)
    }

    pub async fn whoami(&self) -> Result<AccountSummary> {
        let (client, _, _) = self.ensure_connected().await?;
        if !client
            .is_authorized()
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?
        {
            return Err(TelegramError::NotAuthorized);
        }
        let me = client
            .get_me()
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?;
        Ok(user_to_summary(&me))
    }

    // ---------- Step 1: Verify & Save API Credentials ----------

    /// Verify `(api_id, api_hash)` live against Telegram via `auth.exportLoginToken` (zero SMS)
    /// before persisting them and advancing to the login method step.
    pub async fn verify_and_save_credentials(
        &self,
        api_id: Option<i32>,
        api_hash: Option<String>,
    ) -> Result<CredentialsVerifyStatus> {
        let creds = self.resolve_creds(api_id, api_hash)?;
        let (client, session) = self.connect_internal(creds.clone(), false, true).await?;

        // Fast check if an existing saved session is already logged in
        if session
            .peer(PeerId::self_user())
            .await
            .ok()
            .flatten()
            .is_some()
            && client.is_authorized().await.unwrap_or(false)
        {
            if let Ok(me) = client.get_me().await {
                self.save_credentials(&creds)?;
                return Ok(CredentialsVerifyStatus::Authorized {
                    api_id: creds.api_id,
                    account: user_to_summary(&me),
                });
            }
        }

        match self.export_qr_step(&client, &session, &creds).await {
            Ok(QrPollStatus::Pending { challenge }) => {
                self.save_credentials(&creds)?;
                Ok(CredentialsVerifyStatus::Ready {
                    api_id: creds.api_id,
                    api_hash_hint: mask_api_hash(&creds.api_hash),
                    initial_qr: challenge,
                })
            }
            Ok(QrPollStatus::Authorized { account }) => {
                self.save_credentials(&creds)?;
                Ok(CredentialsVerifyStatus::Authorized {
                    api_id: creds.api_id,
                    account,
                })
            }
            Ok(QrPollStatus::PasswordRequired { hint }) => {
                self.save_credentials(&creds)?;
                Ok(CredentialsVerifyStatus::PasswordRequired {
                    api_id: creds.api_id,
                    hint,
                })
            }
            Err(err) => {
                let msg = err.to_string();
                if msg.contains("API_ID_INVALID") || msg.contains("API_HASH_INVALID") {
                    // Wipe the unauthenticated auth_key bound to the invalid api_id so future retries start clean
                    self.disconnect_active(true).await;
                    if let Some(saved) = self.load_saved_credentials() {
                        if saved.api_id == creds.api_id && saved.api_hash == creds.api_hash {
                            let _ = self.clear_saved_credentials();
                        }
                    }
                }
                Err(err)
            }
        }
    }

    // ---------- Auth: Phone + OTP + Resend + 2FA ----------

    pub async fn request_phone_code(
        &self,
        api_id: i32,
        api_hash: String,
        phone: &str,
    ) -> Result<()> {
        let _ = self
            .request_phone_code_detailed(Some(api_id), Some(api_hash), phone)
            .await?;
        Ok(())
    }

    pub async fn request_phone_code_detailed(
        &self,
        api_id: Option<i32>,
        api_hash: Option<String>,
        phone: &str,
    ) -> Result<PhoneCodeStartResult> {
        let clean_phone = phone.trim().to_string();
        if clean_phone.is_empty() {
            return Err(TelegramError::Auth(
                "PHONE_NUMBER_INVALID: Phone number is required".into(),
            ));
        }

        let creds = self.resolve_creds(api_id, api_hash)?;
        let (client, session) = self.connect_internal(creds.clone(), false, true).await?;

        let request = tl::functions::auth::SendCode {
            phone_number: clean_phone.clone(),
            api_id: creds.api_id,
            api_hash: creds.api_hash.clone(),
            settings: tl::types::CodeSettings {
                allow_flashcall: false,
                current_number: false,
                allow_app_hash: false,
                allow_missed_call: true,
                allow_firebase: false,
                logout_tokens: None,
                token: None,
                app_sandbox: None,
                unknown_number: false,
            }
            .into(),
        };

        let response = match client.invoke(&request).await {
            Ok(res) => res,
            Err(InvocationError::Rpc(rpc)) if rpc.code == 303 => {
                let new_dc = rpc.value.unwrap_or(2) as i32;
                info!("Migrating Telegram home DC to DC {new_dc} for phone auth");
                let _ = session.set_home_dc_id(new_dc).await;
                client
                    .invoke(&request)
                    .await
                    .map_err(|e| TelegramError::Auth(format_invocation_error(&e)))?
            }
            Err(InvocationError::Rpc(rpc)) if rpc.name == "SESSION_PASSWORD_NEEDED" => {
                self.save_credentials(&creds)?;
                let hint = self.prepare_password_step(&client).await?;
                return Ok(PhoneCodeStartResult::PasswordRequired { hint });
            }
            Err(err) => {
                let formatted = format_invocation_error(&err);
                if formatted.contains("API_ID_INVALID") || formatted.contains("API_HASH_INVALID") {
                    self.disconnect_active(true).await;
                }
                return Err(TelegramError::Auth(formatted));
            }
        };

        self.save_credentials(&creds)?;

        match response {
            tl::enums::auth::SentCode::Code(sent) => {
                let info = parse_sent_code(&clean_phone, &sent);
                *self.pending_auth.lock().await = PendingAuth::PhoneCode(PendingPhoneState {
                    phone: clean_phone,
                    phone_code_hash: sent.phone_code_hash,
                });
                Ok(PhoneCodeStartResult::CodeSent { sent_code: info })
            }
            tl::enums::auth::SentCode::Success(succ) => {
                let account = self
                    .finalize_authorization(&client, &session, succ.authorization)
                    .await?;
                *self.pending_auth.lock().await = PendingAuth::None;
                Ok(PhoneCodeStartResult::Authorized { account })
            }
            tl::enums::auth::SentCode::PaymentRequired(_) => Err(TelegramError::Auth(
                "SMS_PAYMENT_REQUIRED: Telegram requires SMS fee or QR login for this number. Please sign in with QR Code instead.".into(),
            )),
        }
    }

    pub async fn resend_phone_code(&self) -> Result<PhoneCodeStartResult> {
        let (client, _, session) = self.ensure_connected().await?;
        let pending = {
            let guard = self.pending_auth.lock().await;
            match &*guard {
                PendingAuth::PhoneCode(p) => p.clone(),
                _ => {
                    return Err(TelegramError::Auth(
                        "no pending phone login code request".into(),
                    ))
                }
            }
        };

        let response = client
            .invoke(&tl::functions::auth::ResendCode {
                phone_number: pending.phone.clone(),
                phone_code_hash: pending.phone_code_hash.clone(),
                reason: None,
            })
            .await
            .map_err(|e| TelegramError::Auth(format_invocation_error(&e)))?;

        match response {
            tl::enums::auth::SentCode::Code(sent) => {
                let info = parse_sent_code(&pending.phone, &sent);
                *self.pending_auth.lock().await = PendingAuth::PhoneCode(PendingPhoneState {
                    phone: pending.phone,
                    phone_code_hash: sent.phone_code_hash,
                });
                Ok(PhoneCodeStartResult::CodeSent { sent_code: info })
            }
            tl::enums::auth::SentCode::Success(succ) => {
                let account = self
                    .finalize_authorization(&client, &session, succ.authorization)
                    .await?;
                *self.pending_auth.lock().await = PendingAuth::None;
                Ok(PhoneCodeStartResult::Authorized { account })
            }
            tl::enums::auth::SentCode::PaymentRequired(_) => Err(TelegramError::Auth(
                "SMS_PAYMENT_REQUIRED: Please sign in using QR Code instead.".into(),
            )),
        }
    }

    pub async fn submit_phone_code(&self, code: &str) -> Result<AccountSummary> {
        let (client, _, session) = self.ensure_connected().await?;
        let pending = {
            let guard = self.pending_auth.lock().await;
            match &*guard {
                PendingAuth::PhoneCode(p) => p.clone(),
                _ => {
                    return Err(TelegramError::Auth(
                        "no pending phone login code request".into(),
                    ))
                }
            }
        };

        let clean_code = code.trim();
        let res = client
            .invoke(&tl::functions::auth::SignIn {
                phone_number: pending.phone.clone(),
                phone_code_hash: pending.phone_code_hash.clone(),
                phone_code: Some(clean_code.to_string()),
                email_verification: None,
            })
            .await;

        match res {
            Ok(auth) => {
                let account = self.finalize_authorization(&client, &session, auth).await?;
                *self.pending_auth.lock().await = PendingAuth::None;
                Ok(account)
            }
            Err(InvocationError::Rpc(rpc)) if rpc.name == "SESSION_PASSWORD_NEEDED" => {
                let hint = self.prepare_password_step(&client).await?;
                Err(TelegramError::PasswordRequired { hint })
            }
            Err(InvocationError::Rpc(rpc))
                if rpc.name == "PHONE_CODE_INVALID" || rpc.name == "PHONE_CODE_EMPTY" =>
            {
                // Keep PendingAuth::PhoneCode intact so the user can re-enter the code immediately!
                Err(TelegramError::Auth(format!("{}: {}", rpc.name, rpc)))
            }
            Err(InvocationError::Rpc(rpc))
                if rpc.name == "PHONE_CODE_EXPIRED" || rpc.name == "PHONE_HASH_EXPIRED" =>
            {
                *self.pending_auth.lock().await = PendingAuth::None;
                Err(TelegramError::Auth(format!("{}: {}", rpc.name, rpc)))
            }
            Err(err) => Err(TelegramError::Auth(format_invocation_error(&err))),
        }
    }

    pub async fn submit_password(&self, password: &str) -> Result<AccountSummary> {
        let (client, _, _) = self.ensure_connected().await?;
        let pw_token = {
            let mut guard = self.pending_auth.lock().await;
            match std::mem::replace(&mut *guard, PendingAuth::None) {
                PendingAuth::Password { token } => token,
                other => {
                    *guard = other;
                    return Err(TelegramError::Auth("no pending 2FA password step".into()));
                }
            }
        };

        match client.check_password(pw_token, password).await {
            Ok(user) => Ok(user_to_summary(&user)),
            Err(SignInError::InvalidPassword(returned_token)) => {
                // Restore the token so the user can retry without restarting login!
                *self.pending_auth.lock().await = PendingAuth::Password {
                    token: returned_token,
                };
                Err(TelegramError::Auth("PASSWORD_HASH_INVALID".into()))
            }
            Err(SignInError::Other(err)) => Err(TelegramError::Auth(format_invocation_error(&err))),
            Err(err) => Err(TelegramError::Auth(err.to_string())),
        }
    }

    // ---------- Auth: QR Code Login ----------

    pub async fn poll_qr_login(
        &self,
        api_id: Option<i32>,
        api_hash: Option<String>,
    ) -> Result<QrPollStatus> {
        let creds = self.resolve_creds(api_id, api_hash)?;
        let (client, session) = self.connect_internal(creds.clone(), false, true).await?;

        let status = self.export_qr_step(&client, &session, &creds).await;
        match status {
            Ok(ok_status) => {
                let _ = self.save_credentials(&creds);
                Ok(ok_status)
            }
            Err(err) => {
                let msg = err.to_string();
                if msg.contains("API_ID_INVALID") || msg.contains("API_HASH_INVALID") {
                    self.disconnect_active(true).await;
                }
                Err(err)
            }
        }
    }

    async fn export_qr_step(
        &self,
        client: &Client,
        session: &Arc<JsonFileSession>,
        creds: &TelegramCredentials,
    ) -> Result<QrPollStatus> {
        let res = client
            .invoke(&tl::functions::auth::ExportLoginToken {
                api_id: creds.api_id,
                api_hash: creds.api_hash.clone(),
                except_ids: Vec::new(),
            })
            .await;

        match res {
            Ok(tl::enums::auth::LoginToken::Token(tok)) => {
                let challenge = build_qr_challenge(&tok.token, tok.expires)?;
                Ok(QrPollStatus::Pending { challenge })
            }
            Ok(tl::enums::auth::LoginToken::MigrateTo(mig)) => {
                // CRITICAL: Update home DC BEFORE ImportLoginToken so both authorization
                // AND any subsequent 2FA GetPassword/CheckPassword hit the user's real DC (e.g. DC5 Asia)!
                info!("QR login migrating to DC {}", mig.dc_id);
                let _ = session.set_home_dc_id(mig.dc_id).await;
                let imported = client
                    .invoke_in_dc(
                        mig.dc_id,
                        &tl::functions::auth::ImportLoginToken { token: mig.token },
                    )
                    .await;
                match imported {
                    Ok(tl::enums::auth::LoginToken::Success(succ)) => {
                        let account = self
                            .finalize_authorization(client, session, succ.authorization)
                            .await?;
                        Ok(QrPollStatus::Authorized { account })
                    }
                    Ok(tl::enums::auth::LoginToken::Token(tok)) => {
                        let challenge = build_qr_challenge(&tok.token, tok.expires)?;
                        Ok(QrPollStatus::Pending { challenge })
                    }
                    Err(InvocationError::Rpc(rpc)) if rpc.name == "SESSION_PASSWORD_NEEDED" => {
                        let hint = self.prepare_password_step(client).await?;
                        Ok(QrPollStatus::PasswordRequired { hint })
                    }
                    Ok(_) => Err(TelegramError::Auth("unexpected QR migrate response".into())),
                    Err(e) => Err(TelegramError::Auth(format_invocation_error(&e))),
                }
            }
            Ok(tl::enums::auth::LoginToken::Success(succ)) => {
                let account = self
                    .finalize_authorization(client, session, succ.authorization)
                    .await?;
                Ok(QrPollStatus::Authorized { account })
            }
            Err(InvocationError::Rpc(rpc)) if rpc.name == "SESSION_PASSWORD_NEEDED" => {
                let hint = self.prepare_password_step(client).await?;
                Ok(QrPollStatus::PasswordRequired { hint })
            }
            Err(InvocationError::Rpc(rpc)) if rpc.name == "AUTH_TOKEN_ALREADY_ACCEPTED" => {
                if let Ok(me) = client.get_me().await {
                    return Ok(QrPollStatus::Authorized {
                        account: user_to_summary(&me),
                    });
                }
                Err(TelegramError::Auth(format!("{}: {}", rpc.name, rpc)))
            }
            Err(err) => Err(TelegramError::Auth(format_invocation_error(&err))),
        }
    }

    async fn finalize_authorization(
        &self,
        client: &Client,
        session: &Arc<JsonFileSession>,
        auth: tl::enums::auth::Authorization,
    ) -> Result<AccountSummary> {
        let tl::enums::auth::Authorization::Authorization(auth_data) = auth else {
            return Err(TelegramError::Auth(
                "SIGN_UP_REQUIRED: This phone number has no Telegram account yet. Please register in the official Telegram app first.".into(),
            ));
        };

        let update_state = client
            .invoke(&tl::functions::updates::GetState {})
            .await
            .ok();
        let user = User::from_raw(client, auth_data.user);
        let auth_ref = user
            .to_ref()
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?
            .map(|r| r.auth);
        let _ = session
            .cache_peer(PeerInfo::User {
                id: user.id().bare_id_unchecked(),
                auth: auth_ref,
                bot: Some(user.is_bot()),
                is_self: Some(true),
            })
            .await;

        if let Some(tl::enums::updates::State::State(state)) = update_state {
            let _ = session
                .set_update_state(UpdateState::All(UpdatesState {
                    pts: state.pts,
                    qts: state.qts,
                    date: state.date,
                    seq: state.seq,
                    channels: Vec::new(),
                }))
                .await;
        }
        Ok(user_to_summary(&user))
    }

    async fn prepare_password_step(&self, client: &Client) -> Result<Option<String>> {
        let tl::enums::account::Password::Password(pw) = client
            .invoke(&tl::functions::account::GetPassword {})
            .await
            .map_err(|e| TelegramError::Auth(format_invocation_error(&e)))?;
        let token = PasswordToken::new(pw);
        let hint = token.hint().map(ToString::to_string);
        *self.pending_auth.lock().await = PendingAuth::Password { token };
        Ok(hint)
    }

    pub async fn logout(&self) -> Result<()> {
        let mut guard = self.conn.lock().await;
        if let Some(active) = guard.take() {
            let _ = active.client.sign_out().await;
            active.client.disconnect();
            active.runner_task.abort();
            let _ = active.session.clear();
        } else if self.session_path().exists() {
            let _ = fs::remove_file(self.session_path());
        }
        *self.pending_auth.lock().await = PendingAuth::None;
        Ok(())
    }

    // ---------- Dialogs & Storage Vaults ----------

    pub async fn list_dialogs(&self, limit: usize) -> Result<Vec<TelegramDialogInfo>> {
        let (client, _, _) = self.ensure_connected().await?;
        let me = client
            .get_me()
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?;

        let mut results = vec![TelegramDialogInfo {
            peer_id: PeerId::self_user().bot_api_dialog_id_unchecked(),
            access_hash: None,
            title: format!("Saved Messages ({})", me.first_name().unwrap_or("Me")),
            kind: VaultKind::TelegramSavedMessages,
            username: me.username().map(ToString::to_string),
        }];

        let mut dialogs = client.iter_dialogs();
        while let Some(dialog) = dialogs
            .next()
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?
        {
            if results.len() >= limit {
                break;
            }
            let peer = dialog.peer();
            let Some(pref) = peer.to_ref().await.ok().flatten() else {
                continue;
            };
            let (kind, access_hash) = match peer {
                Peer::Channel(_) | Peer::Community(_) => {
                    (VaultKind::TelegramChannel, Some(pref.auth.hash()))
                }
                Peer::Group(_) => (VaultKind::TelegramGroup, Some(pref.auth.hash())),
                Peer::User(_) => continue,
            };
            let title = peer.name().unwrap_or("Unnamed").to_string();
            results.push(TelegramDialogInfo {
                peer_id: peer.id().bot_api_dialog_id_unchecked(),
                access_hash,
                title,
                kind,
                username: peer.username().map(ToString::to_string),
            });
        }
        Ok(results)
    }

    /// Create a dedicated private Telegram Channel for StreamVault storage.
    pub async fn create_storage_channel(
        &self,
        title: &str,
        about: &str,
    ) -> Result<TelegramDialogInfo> {
        let (client, _, _) = self.ensure_connected().await?;
        let updates = client
            .invoke(&tl::functions::channels::CreateChannel {
                broadcast: true,
                megagroup: false,
                for_import: false,
                forum: false,
                title: title.to_string(),
                about: about.to_string(),
                geo_point: None,
                address: None,
                ttl_period: None,
            })
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?;

        let chats = match updates {
            tl::enums::Updates::Updates(u) => u.chats,
            tl::enums::Updates::Combined(u) => u.chats,
            _ => Vec::new(),
        };

        for chat in chats {
            if let tl::enums::Chat::Channel(ch) = chat {
                let peer_id = PeerId::channel_unchecked(ch.id);
                let access_hash = ch.access_hash;
                info!(
                    "Created private Telegram storage channel '{}' (id={})",
                    ch.title, ch.id
                );
                return Ok(TelegramDialogInfo {
                    peer_id: peer_id.bot_api_dialog_id_unchecked(),
                    access_hash,
                    title: ch.title,
                    kind: VaultKind::TelegramChannel,
                    username: ch.username,
                });
            }
        }
        Err(TelegramError::Rpc(
            "Telegram did not return created channel metadata".into(),
        ))
    }

    /// Resolve a stored [`Vault`] into a `grammers_session::types::PeerRef` ready for RPC calls.
    ///
    /// Prefers `grammers`'s own native `JsonFileSession` cache first so a corrupted JS-rounded
    /// `access_hash` from an older `catalog.json` never causes `CHANNEL_INVALID`.
    pub async fn resolve_vault_peer(&self, vault: &Vault) -> Result<PeerRef> {
        match vault.kind {
            VaultKind::TelegramSavedMessages => Ok(PeerRef {
                id: PeerId::self_user(),
                auth: PeerAuth::default(),
            }),
            VaultKind::TelegramChannel | VaultKind::TelegramGroup => {
                let raw_bot_id = vault.peer_id.ok_or_else(|| {
                    TelegramError::PeerNotFound(format!("vault '{}' missing peer_id", vault.name))
                })?;
                let peer_id = PeerId::from_bot_api_dialog_id(raw_bot_id).ok_or_else(|| {
                    TelegramError::PeerNotFound(format!("invalid dialog peer_id {raw_bot_id}"))
                })?;
                let (client, _, session) = self.ensure_connected().await?;
                if let Ok(Some(pref)) = session.peer_ref(peer_id).await {
                    if pref.auth.hash() != 0 {
                        return Ok(pref);
                    }
                }
                // Refresh from live Telegram dialogs to recover exact uncorrupted i64 access_hash
                let mut dialogs = client.iter_dialogs();
                let mut checked = 0usize;
                while let Ok(Some(dialog)) = dialogs.next().await {
                    checked += 1;
                    if dialog.peer().id() == peer_id {
                        if let Ok(Some(pref)) = dialog.peer().to_ref().await {
                            return Ok(pref);
                        }
                    }
                    if checked >= 300 {
                        break;
                    }
                }
                if let Some(hash) = vault.access_hash {
                    return Ok(PeerRef {
                        id: peer_id,
                        auth: PeerAuth::from_hash(hash),
                    });
                }
                Ok(peer_id.to_ambient_ref())
            }
            VaultKind::LocalSegments => Err(TelegramError::PeerNotFound(
                "local segment vault has no Telegram peer".into(),
            )),
        }
    }

    /// Resolve a vault peer AND automatically repair `vault.access_hash` in `CatalogStore`
    /// whenever the live Telegram `PeerRef` has a newer/exact 64-bit `access_hash`.
    pub async fn resolve_and_heal_vault_peer(
        &self,
        catalog: &CatalogStore,
        vault: &Vault,
    ) -> Result<PeerRef> {
        let pref = self.resolve_vault_peer(vault).await?;
        if matches!(
            vault.kind,
            VaultKind::TelegramChannel | VaultKind::TelegramGroup
        ) {
            let live_hash = pref.auth.hash();
            if live_hash != 0 && vault.access_hash != Some(live_hash) {
                let mut healed = vault.clone();
                healed.access_hash = Some(live_hash);
                let _ = catalog.upsert_vault(healed);
                info!("Healed exact 64-bit access_hash for vault '{}'", vault.name);
            }
        }
        Ok(pref)
    }

    /// Upload raw bytes as a single document to a Telegram vault (used for direct file uploads & manifests).
    #[allow(clippy::too_many_arguments)]
    pub async fn upload_document_bytes<F>(
        &self,
        vault: &Vault,
        file_name: String,
        caption: String,
        bytes: &[u8],
        workers: usize,
        cancel: Option<Arc<AtomicBool>>,
        on_progress: F,
    ) -> Result<(i32, String)>
    where
        F: Fn(u64, u64) + Send + Sync,
    {
        let (client, _, _) = self.ensure_connected().await?;
        let peer = self.resolve_vault_peer(vault).await?;
        let sha = to_hex_lower(&Sha256::digest(bytes));
        let uploaded =
            upload_bytes_concurrent(&client, file_name, bytes, workers, cancel, on_progress)
                .await?;
        let msg = client
            .send_message(
                peer,
                InputMessage::new()
                    .text(caption)
                    .document(uploaded)
                    .silent(true),
            )
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?;
        Ok((msg.id(), sha))
    }

    pub async fn delete_messages(
        &self,
        catalog: &CatalogStore,
        vault: &Vault,
        msg_ids: &[i32],
    ) -> Result<usize> {
        if msg_ids.is_empty() {
            return Ok(0);
        }
        let (client, _, _) = self.ensure_connected().await?;
        let peer = self.resolve_and_heal_vault_peer(catalog, vault).await?;
        let mut deleted = 0usize;
        for chunk in msg_ids.chunks(100) {
            client
                .delete_messages(peer, chunk)
                .await
                .map_err(|e| TelegramError::Rpc(format!("delete_messages: {e}")))?;
            deleted += chunk.len();
        }
        Ok(deleted)
    }

    /// Scan a Telegram vault for leftover StreamVault segment/manifest/E2EE messages that are NOT
    /// referenced by any Drive node (active or trashed) or pinned catalog snapshot.
    /// Messages referenced by a saved local checkpoint are reported separately with `in_checkpoint = true`.
    pub async fn scan_orphan_segments(
        &self,
        catalog: &CatalogStore,
        vault: &Vault,
        limit: usize,
    ) -> Result<OrphanScanReport> {
        let (client, _, _) = self.ensure_connected().await?;
        let peer = self.resolve_and_heal_vault_peer(catalog, vault).await?;
        let cap = limit.clamp(50, 5000);

        let mut live_msg_ids: HashSet<i32> = HashSet::new();
        if let Some(pinned_id) = vault.pinned_catalog_msg_id {
            live_msg_ids.insert(pinned_id);
        }
        for node in catalog.list_all_nodes_in_vault(&vault.id) {
            for seg in &node.segments {
                if let Some(mid) = seg.telegram_msg_id {
                    live_msg_ids.insert(mid);
                }
            }
        }

        let mut cp_msg_map: HashMap<i32, String> = HashMap::new();
        for cp in catalog.list_checkpoints() {
            if cp.vault_id != vault.id {
                continue;
            }
            for seg in cp.uploaded_segments.values() {
                if let Some(mid) = seg.telegram_msg_id {
                    cp_msg_map.insert(mid, cp.archive_name.clone());
                }
            }
        }

        let mut report = OrphanScanReport::default();
        let mut iter = client.iter_messages(peer).limit(cap);
        while let Some(msg) = iter
            .next()
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?
        {
            report.messages_scanned += 1;
            let mid = msg.id();
            if live_msg_ids.contains(&mid) {
                continue;
            }
            let Some((kind, seg_index, sha256)) = parse_sv_segment_caption(msg.text()) else {
                continue;
            };
            let Some(media) = msg.media() else {
                continue;
            };
            let (file_name, size) = match media {
                Media::Document(doc) => {
                    let n = doc
                        .name()
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("segment_{mid}.bin"));
                    (n, doc.size().unwrap_or(0) as u64)
                }
                _ => continue,
            };
            let cp_name = cp_msg_map.get(&mid).cloned();
            let in_checkpoint = cp_name.is_some();
            if in_checkpoint {
                report.checkpoint_count += 1;
                report.checkpoint_bytes = report.checkpoint_bytes.saturating_add(size);
            } else {
                report.orphan_count += 1;
                report.orphan_bytes = report.orphan_bytes.saturating_add(size);
            }
            report.items.push(OrphanSegmentItem {
                message_id: mid,
                file_name,
                size,
                uploaded_at: msg.date().as_second(),
                kind: kind.to_string(),
                seg_index,
                sha256,
                in_checkpoint,
                checkpoint_name: cp_name,
            });
        }

        report.items.sort_by(|a, b| {
            b.uploaded_at
                .cmp(&a.uploaded_at)
                .then_with(|| b.message_id.cmp(&a.message_id))
        });
        Ok(report)
    }

    // ---------- Cross-App TeleDrive Interop (Mahmud0808 + senapati484 + StreamVault) ----------

    /// Scan a Telegram channel/Saved Messages and import files & folders uploaded by:
    /// - `senapati484/teledrive` (`teledrive_index gz:...` or JSON index messages)
    /// - `Mahmud0808/TeleDrive` (`td1:{...}` per-file captions, including multi-part v2 files)
    /// - `StreamVault` (`streamvault_catalog.json` snapshots)
    /// - Raw Telegram document / photo / video / audio messages
    pub async fn scan_channel_interop(
        &self,
        catalog: &CatalogStore,
        vault: &Vault,
        limit: usize,
    ) -> Result<ChannelScanReport> {
        let (client, _, _) = self.ensure_connected().await?;
        let peer = self.resolve_and_heal_vault_peer(catalog, vault).await?;
        let cap = limit.clamp(50, 5000);

        let existing_nodes = catalog.list_all_nodes_in_vault(&vault.id);
        let mut known_msg_ids: HashSet<i32> = HashSet::new();
        for n in &existing_nodes {
            for seg in &n.segments {
                if let Some(mid) = seg.telegram_msg_id {
                    known_msg_ids.insert(mid);
                }
            }
        }

        let mut report = ChannelScanReport::default();
        let mut senapati_chunks: HashMap<usize, interop::SenapatiIndexChunk> = HashMap::new();
        let mut mahmud_parts: HashMap<String, Vec<(interop::MahmudFileManifest, i32, u64)>> =
            HashMap::new();
        let mut raw_media_candidates: Vec<(i32, String, String, u64, i64)> = Vec::new();
        let mut catalog_snap_msg_id: Option<i32> = None;

        // 1. Check pinned message first (senapati484/teledrive & StreamVault pin their index)
        if let Ok(Some(pinned)) = client.get_pinned_message(peer).await {
            let ptext = pinned.text();
            if let Some(chunk) = decode_senapati_index_message(ptext) {
                let extra_ids = chunk.chunk_msg_ids.clone().unwrap_or_default();
                senapati_chunks.insert(chunk.chunk_index, chunk);
                if !extra_ids.is_empty() {
                    if let Ok(extra_msgs) = client.get_messages_by_id(peer, &extra_ids).await {
                        for m in extra_msgs.into_iter().flatten() {
                            if let Some(c) = decode_senapati_index_message(m.text()) {
                                senapati_chunks.insert(c.chunk_index, c);
                            }
                        }
                    }
                }
            } else if ptext.contains("[StreamVault Catalog Snapshot]") {
                catalog_snap_msg_id = Some(pinned.id());
            }
        }

        // 2. Iterate channel message history
        let mut iter = client.iter_messages(peer).limit(cap);
        while let Some(msg) = iter
            .next()
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?
        {
            report.messages_scanned += 1;
            let mid = msg.id();
            let text = msg.text();
            let msg_ts = msg.date().as_second();

            if let Some(chunk) = decode_senapati_index_message(text) {
                senapati_chunks.entry(chunk.chunk_index).or_insert(chunk);
                continue;
            }

            if text.contains("[StreamVault Catalog Snapshot]") {
                if catalog_snap_msg_id.is_none() {
                    catalog_snap_msg_id = Some(mid);
                }
                continue;
            }

            // Skip internal StreamVault segment/manifest/E2EE messages (imported via catalog snapshot)
            if text.starts_with("[StreamVault]")
                || text.starts_with("[StreamVault Manifest]")
                || text.starts_with("[SV-E2EE-V1]")
            {
                continue;
            }

            // Never re-import messages explicitly purged permanently by the user
            if catalog.is_msg_purged(mid) {
                continue;
            }

            let Some(media) = msg.media() else {
                continue;
            };

            // Skip Mahmud's internal gzip index / folder-state helper files
            if text.contains("#teledrive-index") || text.contains("#teledrive-folders") {
                continue;
            }

            if let Some(manifest) = decode_mahmud_caption(text) {
                let fallback_size = media.size().unwrap_or(0) as u64;
                mahmud_parts
                    .entry(manifest.file_id.clone())
                    .or_default()
                    .push((manifest, mid, fallback_size));
                continue;
            }

            if known_msg_ids.contains(&mid) {
                continue;
            }

            let (fname, mime, size) = match media {
                Media::Document(doc) => {
                    let n = doc
                        .name()
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("telegram_file_{mid}.bin"));
                    if n == "streamvault_catalog.json" || n == "teledrive.index.json.gz" {
                        continue;
                    }
                    let m = doc
                        .mime_type()
                        .unwrap_or("application/octet-stream")
                        .to_string();
                    let sz = doc.size().unwrap_or(0) as u64;
                    (n, m, sz)
                }
                Media::Photo(photo) => (
                    format!("photo_{mid}.jpg"),
                    "image/jpeg".to_string(),
                    photo.size().unwrap_or(0) as u64,
                ),
                _ => continue,
            };
            raw_media_candidates.push((mid, fname, mime, size, msg_ts));
        }

        // 3. Merge StreamVault catalog snapshot if found
        if let Some(snap_mid) = catalog_snap_msg_id {
            if let Ok(bytes) = download_message_bytes(&client, peer, snap_mid).await {
                if let Ok((_, nodes_merged)) = catalog.merge_snapshot_json(&bytes) {
                    report.imported_streamvault += nodes_merged;
                    report.total_added += nodes_merged;
                    for n in catalog.list_all_nodes_in_vault(&vault.id) {
                        for seg in n.segments {
                            if let Some(mid) = seg.telegram_msg_id {
                                known_msg_ids.insert(mid);
                            }
                        }
                    }
                }
            }
        }

        // 4. Import senapati484/teledrive index entries (folders + files)
        if !senapati_chunks.is_empty() {
            let mut all_senapati = Vec::new();
            let mut keys: Vec<usize> = senapati_chunks.keys().copied().collect();
            keys.sort_unstable();
            for k in keys {
                if let Some(c) = senapati_chunks.remove(&k) {
                    all_senapati.extend(c.files);
                }
            }

            // First ensure folders
            for f in &all_senapati {
                if is_senapati_folder_mime(&f.mime) {
                    let full = format!(
                        "{}/{}",
                        normalize_mahmud_folder_path(&f.folder_path),
                        f.name.trim()
                    );
                    let _ = catalog.ensure_folder_path(&vault.id, None, &full);
                }
            }
            // Then import files
            for f in all_senapati {
                if is_senapati_folder_mime(&f.mime) || f.message_id <= 0 {
                    continue;
                }
                if known_msg_ids.contains(&f.message_id) || catalog.is_msg_purged(f.message_id) {
                    continue;
                }
                if f.segments
                    .as_ref()
                    .is_some_and(|segs| segs.iter().any(|s| catalog.is_msg_purged(s.message_id)))
                {
                    continue;
                }
                let rel_folder = normalize_mahmud_folder_path(&f.folder_path);
                let parent_id = if rel_folder.is_empty() {
                    None
                } else {
                    catalog
                        .ensure_folder_path(&vault.id, None, &rel_folder)
                        .ok()
                        .flatten()
                };
                let segments: Vec<RemoteSegment> = if let Some(segs) = f.segments {
                    let mut off = 0u64;
                    segs.into_iter()
                        .enumerate()
                        .map(|(i, s)| {
                            known_msg_ids.insert(s.message_id);
                            let seg = RemoteSegment {
                                index: (i + 1) as u32,
                                offset: off,
                                size: s.size,
                                sha256: f.hash.clone().unwrap_or_default(),
                                file_name: f.name.clone(),
                                telegram_msg_id: Some(s.message_id),
                                local_path: None,
                            };
                            off += s.size;
                            seg
                        })
                        .collect()
                } else {
                    known_msg_ids.insert(f.message_id);
                    vec![RemoteSegment {
                        index: 1,
                        offset: 0,
                        size: f.size,
                        sha256: f.hash.clone().unwrap_or_default(),
                        file_name: f.name.clone(),
                        telegram_msg_id: Some(f.message_id),
                        local_path: None,
                    }]
                };

                let ts = to_epoch_secs(f.uploaded_at).max(1);
                let node = DriveNode {
                    id: format!("sd-{}", f.id),
                    vault_id: vault.id.clone(),
                    parent_id,
                    name: f.name,
                    kind: NodeKind::File,
                    size: f.size,
                    stored_size: f.size,
                    mime_type: if f.mime.is_empty() {
                        "application/octet-stream".into()
                    } else {
                        f.mime
                    },
                    sha256: f.hash,
                    encrypted: false,
                    starred: f.starred,
                    created_at: ts,
                    modified_at: ts,
                    trashed_at: if f.trashed { Some(unix_now()) } else { None },
                    segments,
                    archive_manifest: None,
                    source_path: None,
                };
                if catalog.upsert_node(node).is_ok() {
                    report.imported_senapati += 1;
                    report.total_added += 1;
                }
            }
        }

        // 5. Import Mahmud0808/TeleDrive `td1:` media entries (single & multi-part)
        for (_file_id, mut parts) in mahmud_parts {
            parts.sort_by_key(|(m, _, _)| m.part_index);
            let first = &parts[0].0;
            if parts
                .iter()
                .any(|(_, mid, _)| known_msg_ids.contains(mid) || catalog.is_msg_purged(*mid))
            {
                continue;
            }
            let parent_id = if first.folder_path.is_empty() {
                None
            } else {
                catalog
                    .ensure_folder_path(&vault.id, None, &first.folder_path)
                    .ok()
                    .flatten()
            };
            let mut segments = Vec::with_capacity(parts.len());
            for (idx, (m, mid, fallback_sz)) in parts.iter().enumerate() {
                known_msg_ids.insert(*mid);
                let sz = if m.part_size > 0 {
                    m.part_size as u64
                } else if m.size_bytes > 0 && parts.len() == 1 {
                    m.size_bytes as u64
                } else {
                    *fallback_sz
                };
                segments.push(RemoteSegment {
                    index: (idx + 1) as u32,
                    offset: m.part_offset.max(0) as u64,
                    size: sz,
                    sha256: m.content_hash.clone().unwrap_or_default(),
                    file_name: m.name.clone(),
                    telegram_msg_id: Some(*mid),
                    local_path: None,
                });
            }
            let total_size = if first.size_bytes > 0 {
                first.size_bytes as u64
            } else {
                segments.iter().map(|s| s.size).sum()
            };
            let node = DriveNode {
                id: format!("md-{}", first.file_id),
                vault_id: vault.id.clone(),
                parent_id,
                name: first.name.clone(),
                kind: NodeKind::File,
                size: total_size,
                stored_size: total_size,
                mime_type: first.mime_type.clone(),
                sha256: first.content_hash.clone(),
                encrypted: first.encrypted,
                starred: first.favorite,
                created_at: to_epoch_secs(first.created_at).max(1),
                modified_at: to_epoch_secs(first.modified_at).max(1),
                trashed_at: first.trashed_at.map(to_epoch_secs),
                segments,
                archive_manifest: None,
                source_path: None,
            };
            if catalog.upsert_node(node).is_ok() {
                report.imported_mahmud += 1;
                report.total_added += 1;
            }
        }

        // 6. Import any remaining raw Telegram media messages
        for (mid, fname, mime, size, msg_ts) in raw_media_candidates {
            if known_msg_ids.contains(&mid) {
                continue;
            }
            known_msg_ids.insert(mid);
            let node = DriveNode {
                id: format!("tg-raw-{mid}"),
                vault_id: vault.id.clone(),
                parent_id: None,
                name: fname.clone(),
                kind: NodeKind::File,
                size,
                stored_size: size,
                mime_type: mime,
                sha256: None,
                encrypted: false,
                starred: false,
                created_at: msg_ts,
                modified_at: msg_ts,
                trashed_at: None,
                segments: vec![RemoteSegment {
                    index: 1,
                    offset: 0,
                    size,
                    sha256: String::new(),
                    file_name: fname,
                    telegram_msg_id: Some(mid),
                    local_path: None,
                }],
                archive_manifest: None,
                source_path: None,
            };
            if catalog.upsert_node(node).is_ok() {
                report.imported_raw_media += 1;
                report.total_added += 1;
            }
        }

        Ok(report)
    }

    /// Publish a `senapati484/teledrive`-compatible `teledrive_index gz:<base64>` index into
    /// the Telegram vault so files & folders uploaded by StreamVault immediately appear inside
    /// `senapati484/teledrive` as well.
    pub async fn push_senapati_interop_index(
        &self,
        catalog: &CatalogStore,
        vault: &Vault,
    ) -> Result<Vec<i32>> {
        if vault.kind == VaultKind::LocalSegments {
            return Ok(Vec::new());
        }
        let (client, _, _) = self.ensure_connected().await?;
        let peer = self.resolve_and_heal_vault_peer(catalog, vault).await?;
        let channel_id = vault
            .peer_id
            .unwrap_or_else(|| PeerId::self_user().bot_api_dialog_id_unchecked());
        let nodes = catalog.list_all_nodes_in_vault(&vault.id);
        let saved_at_ms = unix_now() * 1000;
        let mut chunks = build_senapati_index_payloads(channel_id, &nodes, saved_at_ms)?;

        // Check if an existing `teledrive_index` chunk 0 message is pinned so we can edit in-place
        let mut existing_root_id: Option<i32> = None;
        if let Ok(Some(pinned)) = client.get_pinned_message(peer).await {
            if let Some(parsed) = decode_senapati_index_message(pinned.text()) {
                if parsed.chunk_index == 0 && parsed.total_chunks == 1 && chunks.len() == 1 {
                    existing_root_id = Some(pinned.id());
                }
            }
        }

        if let (Some(root_id), 1) = (existing_root_id, chunks.len()) {
            let text = encode_senapati_chunk(&chunks[0])?;
            if client
                .edit_message(peer, root_id, InputMessage::new().text(text))
                .await
                .is_ok()
            {
                return Ok(vec![root_id]);
            }
        }

        // Send continuation chunks (1..N) first so chunk 0 can carry exact `chunkMsgIds`
        let mut extra_ids = Vec::new();
        for chunk in chunks.iter().skip(1) {
            let text = encode_senapati_chunk(chunk)?;
            let sent = client
                .send_message(peer, InputMessage::new().text(text).silent(true))
                .await
                .map_err(|e| TelegramError::Rpc(e.to_string()))?;
            extra_ids.push(sent.id());
        }

        if let Some(first) = chunks.first_mut() {
            first.chunk_msg_ids = Some(extra_ids.clone());
            let text = encode_senapati_chunk(first)?;
            let root_msg = client
                .send_message(peer, InputMessage::new().text(text).silent(true))
                .await
                .map_err(|e| TelegramError::Rpc(e.to_string()))?;
            let _ = client.pin_message(peer, root_msg.id()).await;
            let mut all_ids = vec![root_msg.id()];
            all_ids.extend(extra_ids);
            Ok(all_ids)
        } else {
            Ok(Vec::new())
        }
    }

    // ---------- Catalog Sync (Pinned Message in Telegram Vault) ----------

    /// Push the full local catalog snapshot AND (optionally) `senapati484/teledrive` interop index.
    pub async fn push_catalog_snapshot(
        &self,
        catalog: &CatalogStore,
        vault: &Vault,
    ) -> Result<i32> {
        self.push_catalog_snapshot_with_interop(catalog, vault, true)
            .await
    }

    pub async fn push_catalog_snapshot_with_interop(
        &self,
        catalog: &CatalogStore,
        vault: &Vault,
        also_push_senapati_index: bool,
    ) -> Result<i32> {
        let (client, _, _) = self.ensure_connected().await?;
        let peer = self.resolve_and_heal_vault_peer(catalog, vault).await?;
        let snap_bytes = catalog.export_snapshot_json()?;
        let snap_sha = to_hex_lower(&Sha256::digest(&snap_bytes));
        let (msg_id, _) = self
            .upload_document_bytes(
                vault,
                "streamvault_catalog.json".into(),
                format!(
                    "[StreamVault Catalog Snapshot]\nupdated:{}\nsha256:{snap_sha}",
                    unix_now()
                ),
                &snap_bytes,
                2,
                None,
                |_, _| {},
            )
            .await?;
        let _ = client.pin_message(peer, msg_id).await;
        let mut updated_vault = vault.clone();
        updated_vault.pinned_catalog_msg_id = Some(msg_id);
        catalog.upsert_vault(updated_vault.clone())?;

        if also_push_senapati_index {
            if let Err(e) = self
                .push_senapati_interop_index(catalog, &updated_vault)
                .await
            {
                warn!("Senapati interop index sync skipped: {e}");
            }
        }
        Ok(msg_id)
    }

    /// Pull the pinned catalog snapshot from a Telegram vault and merge it into the local catalog.
    pub async fn pull_catalog_snapshot(
        &self,
        catalog: &CatalogStore,
        vault: &Vault,
    ) -> Result<(usize, usize)> {
        let (client, _, _) = self.ensure_connected().await?;
        let peer = self.resolve_and_heal_vault_peer(catalog, vault).await?;
        let msg_id = if let Some(mid) = vault.pinned_catalog_msg_id {
            mid
        } else if let Some(pinned) = client
            .get_pinned_message(peer)
            .await
            .map_err(|e| TelegramError::Rpc(e.to_string()))?
        {
            if pinned.text().contains("[StreamVault Catalog Snapshot]") {
                pinned.id()
            } else {
                // Fall back to scanning channel messages (handles TeleDrive-pinned channels!)
                let report = self.scan_channel_interop(catalog, vault, 500).await?;
                return Ok((0, report.total_added));
            }
        } else {
            let report = self.scan_channel_interop(catalog, vault, 500).await?;
            return Ok((0, report.total_added));
        };

        let bytes = download_message_bytes(&client, peer, msg_id).await?;
        let merged = catalog.merge_snapshot_json(&bytes)?;
        Ok(merged)
    }
}

fn parse_sent_code(phone: &str, sent: &tl::types::auth::SentCode) -> SentCodeInfo {
    let (delivery, code_length, email_pattern) = match &sent.r#type {
        tl::enums::auth::SentCodeType::App(x) => ("app", x.length as usize, None),
        tl::enums::auth::SentCodeType::Sms(x) => ("sms", x.length as usize, None),
        tl::enums::auth::SentCodeType::FirebaseSms(x) => ("sms", x.length as usize, None),
        tl::enums::auth::SentCodeType::Call(x) => ("call", x.length as usize, None),
        tl::enums::auth::SentCodeType::FlashCall(_) => ("call", 5, None),
        tl::enums::auth::SentCodeType::MissedCall(x) => ("call", x.length as usize, None),
        tl::enums::auth::SentCodeType::EmailCode(x) => {
            ("email", x.length as usize, Some(x.email_pattern.clone()))
        }
        tl::enums::auth::SentCodeType::SetUpEmailRequired(_) => ("email_setup", 5, None),
        tl::enums::auth::SentCodeType::FragmentSms(x) => ("fragment", x.length as usize, None),
        tl::enums::auth::SentCodeType::SmsWord(_) | tl::enums::auth::SentCodeType::SmsPhrase(_) => {
            ("sms", 5, None)
        }
    };

    let next_delivery = sent.next_type.as_ref().map(|nt| {
        match nt {
            tl::enums::auth::CodeType::Sms => "sms",
            tl::enums::auth::CodeType::Call
            | tl::enums::auth::CodeType::FlashCall
            | tl::enums::auth::CodeType::MissedCall => "call",
            tl::enums::auth::CodeType::FragmentSms => "fragment",
        }
        .to_string()
    });

    SentCodeInfo {
        phone: phone.to_string(),
        delivery: delivery.to_string(),
        next_delivery,
        code_length: if code_length > 0 { code_length } else { 5 },
        timeout_seconds: sent.timeout.unwrap_or(60).max(15) as u32,
        email_pattern,
    }
}

fn format_invocation_error(err: &InvocationError) -> String {
    match err {
        InvocationError::Rpc(rpc) => {
            if let Some(val) = rpc.value {
                format!("{}_{} (rpc error {})", rpc.name, val, rpc.code)
            } else {
                format!("{} (rpc error {})", rpc.name, rpc.code)
            }
        }
        InvocationError::Io(io_err) => format!("NETWORK_ERROR: {io_err}"),
        other => other.to_string(),
    }
}

fn user_to_summary(user: &User) -> AccountSummary {
    AccountSummary {
        user_id: user.id().bare_id_unchecked(),
        first_name: user.first_name().unwrap_or("User").to_string(),
        last_name: user.last_name().map(ToString::to_string),
        username: user.username().map(ToString::to_string),
        phone: user.phone().map(ToString::to_string),
        is_premium: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_masks_telegram_credentials() {
        assert!(validate_credentials(0, "0123456789abcdef0123456789abcdef").is_err());
        assert!(validate_credentials(-5, "0123456789abcdef0123456789abcdef").is_err());
        assert!(validate_credentials(12345678, "too_short").is_err());
        assert!(validate_credentials(12345678, "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_err());

        let valid = validate_credentials(28471920, "  0123456789ABCDEF0123456789abcdef \n")
            .expect("valid credentials");
        assert_eq!(valid.api_id, 28471920);
        assert_eq!(valid.api_hash, "0123456789abcdef0123456789abcdef");
        assert_eq!(mask_api_hash(&valid.api_hash), "0123••••••••cdef");
    }

    #[test]
    fn parses_streamvault_orphan_segment_captions() {
        assert_eq!(
            parse_sv_segment_caption(
                "[StreamVault] backup.zip.003\nseg:3\noffset:2147483648\nsha256:abcdef"
            ),
            Some(("zip64_segment", Some(3), Some("abcdef".into())))
        );
        assert_eq!(
            parse_sv_segment_caption("[SV-E2EE-V1] seg:12\nsha256:deadbeef"),
            Some(("e2ee_segment", Some(12), Some("deadbeef".into())))
        );
        assert_eq!(
            parse_sv_segment_caption("[SV-E2EE-V1] file\nsha256:001122"),
            Some(("e2ee_file", None, Some("001122".into())))
        );
        assert_eq!(
            parse_sv_segment_caption("[StreamVault Manifest] backup.manifest.json"),
            Some(("manifest", None, None))
        );
        assert_eq!(
            parse_sv_segment_caption("[StreamVault Catalog Snapshot]\nupdated_at:123"),
            None
        );
        assert_eq!(parse_sv_segment_caption("td1:{\"id\":\"1\"}"), None);
        assert_eq!(parse_sv_segment_caption("teledrive_index gz:..."), None);
        assert_eq!(parse_sv_segment_caption("normal photo caption"), None);
    }
}
