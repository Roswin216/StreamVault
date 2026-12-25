use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// Full persistent StreamVault user preferences — inspired by `Mahmud0808/TeleDrive`
/// & `senapati484/teledrive`, persisted atomically in `%APPDATA%\StreamVault\settings.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    // --- Appearance ---
    pub app_icon: String,
    pub theme_color: String,
    pub color_style: String,
    pub theme_mode: String,
    pub language: String,
    pub liquid_glass: bool,
    pub mica_background: bool,
    pub compact_layout: bool,
    pub default_view: String,
    pub grid_columns: u8,

    // --- Backup & Direct Upload ---
    pub default_upload_mode: String,
    pub default_segment_mb: usize,
    pub default_codec: String,
    pub default_deflate_level: u32,
    pub auto_resume_checkpoints: bool,
    pub default_encrypt_backups: bool,

    // --- Cross-App TeleDrive Interoperability ---
    pub interop_mahmud_captions: bool,
    pub interop_senapati_index: bool,
    pub channel_scan_limit: usize,

    // --- Storage & Playback ---
    pub stream_chunk_mb: usize,
    pub autoplay_preview: bool,
    pub background_audio: bool,
    pub trash_auto_clear_days: u32,

    // --- Notifications ---
    pub notify_on_complete: bool,
    pub notify_on_error: bool,

    // --- Security ---
    pub app_lock_enabled: bool,
    #[serde(skip_serializing)]
    pub app_lock_pin_hash: Option<String>,

    // --- Advanced ---
    pub upload_workers: usize,
    pub download_workers: usize,
    pub max_retries: usize,
    pub proxy_url: Option<String>,
    pub dns_mode: String,
    pub custom_dns: Option<String>,
    pub vpn_mode: String,
    pub vpn_endpoint: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            app_icon: "classic".into(),
            theme_color: "blue".into(),
            color_style: "vibrant".into(),
            theme_mode: "dark".into(),
            language: "vi".into(),
            liquid_glass: false,
            mica_background: false,
            compact_layout: false,
            default_view: "list".into(),
            grid_columns: 4,

            default_upload_mode: "direct".into(),
            default_segment_mb: 256,
            default_codec: "auto".into(),
            default_deflate_level: 3,
            auto_resume_checkpoints: true,
            default_encrypt_backups: false,

            interop_mahmud_captions: true,
            interop_senapati_index: true,
            channel_scan_limit: 500,

            stream_chunk_mb: 4,
            autoplay_preview: true,
            background_audio: true,
            trash_auto_clear_days: 30,

            notify_on_complete: true,
            notify_on_error: true,

            app_lock_enabled: false,
            app_lock_pin_hash: None,

            upload_workers: 6,
            download_workers: 6,
            max_retries: 6,
            proxy_url: None,
            dns_mode: "system".into(),
            custom_dns: None,
            vpn_mode: "system".into(),
            vpn_endpoint: None,
        }
    }
}

/// Partial patch body accepted by `PATCH /api/settings`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SettingsPatch {
    pub app_icon: Option<String>,
    pub theme_color: Option<String>,
    pub color_style: Option<String>,
    pub theme_mode: Option<String>,
    pub language: Option<String>,
    pub liquid_glass: Option<bool>,
    pub mica_background: Option<bool>,
    pub compact_layout: Option<bool>,
    pub default_view: Option<String>,
    pub grid_columns: Option<u8>,

    pub default_upload_mode: Option<String>,
    pub default_segment_mb: Option<usize>,
    pub default_codec: Option<String>,
    pub default_deflate_level: Option<u32>,
    pub auto_resume_checkpoints: Option<bool>,
    pub default_encrypt_backups: Option<bool>,

    pub interop_mahmud_captions: Option<bool>,
    pub interop_senapati_index: Option<bool>,
    pub channel_scan_limit: Option<usize>,

    pub stream_chunk_mb: Option<usize>,
    pub autoplay_preview: Option<bool>,
    pub background_audio: Option<bool>,
    pub trash_auto_clear_days: Option<u32>,

    pub notify_on_complete: Option<bool>,
    pub notify_on_error: Option<bool>,

    pub app_lock_enabled: Option<bool>,
    pub new_pin: Option<String>,

    pub upload_workers: Option<usize>,
    pub download_workers: Option<usize>,
    pub max_retries: Option<usize>,
    pub proxy_url: Option<String>,
    pub dns_mode: Option<String>,
    pub custom_dns: Option<String>,
    pub vpn_mode: Option<String>,
    pub vpn_endpoint: Option<String>,
}

#[derive(Clone)]
pub struct SettingsStore {
    path: PathBuf,
    inner: Arc<RwLock<AppSettings>>,
}

impl SettingsStore {
    pub fn open(data_dir: impl AsRef<Path>) -> Self {
        let path = data_dir.as_ref().join("settings.json");
        let loaded = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            inner: Arc::new(RwLock::new(loaded)),
        }
    }

    pub fn get(&self) -> AppSettings {
        self.inner.read().expect("settings lock").clone()
    }

    pub fn verify_pin(&self, pin: &str) -> bool {
        let guard = self.inner.read().expect("settings lock");
        match guard.app_lock_pin_hash.as_deref() {
            Some(expected) => hash_pin(pin) == expected,
            None => true,
        }
    }

    pub fn update(&self, patch: SettingsPatch) -> std::io::Result<AppSettings> {
        let updated = {
            let mut s = self.inner.write().expect("settings lock");
            if let Some(v) = patch.app_icon {
                s.app_icon = v;
            }
            if let Some(v) = patch.theme_color {
                s.theme_color = v;
            }
            if let Some(v) = patch.color_style {
                s.color_style = v;
            }
            if let Some(v) = patch.theme_mode {
                s.theme_mode = v;
            }
            if let Some(v) = patch.language {
                s.language = v;
            }
            if let Some(v) = patch.liquid_glass {
                s.liquid_glass = v;
            }
            if let Some(v) = patch.mica_background {
                s.mica_background = v;
            }
            if let Some(v) = patch.compact_layout {
                s.compact_layout = v;
            }
            if let Some(v) = patch.default_view {
                s.default_view = v;
            }
            if let Some(v) = patch.grid_columns {
                s.grid_columns = v.clamp(2, 6);
            }
            if let Some(v) = patch.default_upload_mode {
                s.default_upload_mode = v;
            }
            if let Some(v) = patch.default_segment_mb {
                s.default_segment_mb = v.clamp(16, 1950);
            }
            if let Some(v) = patch.default_codec {
                s.default_codec = v;
            }
            if let Some(v) = patch.default_deflate_level {
                s.default_deflate_level = v.clamp(1, 9);
            }
            if let Some(v) = patch.auto_resume_checkpoints {
                s.auto_resume_checkpoints = v;
            }
            if let Some(v) = patch.default_encrypt_backups {
                s.default_encrypt_backups = v;
            }
            if let Some(v) = patch.interop_mahmud_captions {
                s.interop_mahmud_captions = v;
            }
            if let Some(v) = patch.interop_senapati_index {
                s.interop_senapati_index = v;
            }
            if let Some(v) = patch.channel_scan_limit {
                s.channel_scan_limit = v.clamp(50, 5000);
            }
            if let Some(v) = patch.stream_chunk_mb {
                s.stream_chunk_mb = v.clamp(1, 16);
            }
            if let Some(v) = patch.autoplay_preview {
                s.autoplay_preview = v;
            }
            if let Some(v) = patch.background_audio {
                s.background_audio = v;
            }
            if let Some(v) = patch.trash_auto_clear_days {
                s.trash_auto_clear_days = v;
            }
            if let Some(v) = patch.notify_on_complete {
                s.notify_on_complete = v;
            }
            if let Some(v) = patch.notify_on_error {
                s.notify_on_error = v;
            }
            if let Some(pin) = patch.new_pin {
                let clean = pin.trim();
                if clean.is_empty() {
                    s.app_lock_pin_hash = None;
                    s.app_lock_enabled = false;
                } else {
                    s.app_lock_pin_hash = Some(hash_pin(clean));
                    s.app_lock_enabled = true;
                }
            }
            if let Some(v) = patch.app_lock_enabled {
                if !v {
                    s.app_lock_enabled = false;
                } else if s.app_lock_pin_hash.is_some() {
                    s.app_lock_enabled = true;
                }
            }
            if let Some(v) = patch.upload_workers {
                s.upload_workers = v.clamp(1, 16);
            }
            if let Some(v) = patch.download_workers {
                s.download_workers = v.clamp(1, 16);
            }
            if let Some(v) = patch.max_retries {
                s.max_retries = v.clamp(1, 12);
            }
            if let Some(v) = patch.proxy_url {
                let trimmed = v.trim().to_string();
                s.proxy_url = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
            }
            if let Some(v) = patch.dns_mode {
                s.dns_mode = v;
            }
            if let Some(v) = patch.custom_dns {
                let trimmed = v.trim().to_string();
                s.custom_dns = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
            }
            if let Some(v) = patch.vpn_mode {
                s.vpn_mode = v;
            }
            if let Some(v) = patch.vpn_endpoint {
                let trimmed = v.trim().to_string();
                s.vpn_endpoint = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
            }
            s.clone()
        };

        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Serialize manually so `app_lock_pin_hash` is persisted on disk while hidden from API JSON
        #[derive(Serialize)]
        struct DiskSettings<'a> {
            #[serde(flatten)]
            pub public: &'a AppSettings,
            #[serde(skip_serializing_if = "Option::is_none")]
            pub app_lock_pin_hash: &'a Option<String>,
        }
        let disk = DiskSettings {
            public: &updated,
            app_lock_pin_hash: &updated.app_lock_pin_hash,
        };
        let bytes = serde_json::to_vec_pretty(&disk).map_err(std::io::Error::other)?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, bytes)?;
        #[cfg(windows)]
        if self.path.exists() {
            let _ = fs::remove_file(&self.path);
        }
        fs::rename(&tmp, &self.path)?;
        Ok(updated)
    }
}

fn hash_pin(pin: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"streamvault-pin-v1:");
    h.update(pin.as_bytes());
    format!("{:x}", h.finalize())
}
