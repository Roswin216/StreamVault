use base64::{engine::general_purpose::STANDARD as BASE64_STD, Engine as _};
use grammers_session::types::{
    ChannelState, DcOption, PeerId, PeerInfo, UpdateState, UpdatesState,
};
use grammers_session::{BoxFuture, Session, SessionData};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const DPAPI_PREFIX: &str = "SVDPAPI1:";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedSession {
    home_dc: i32,
    dc_options: HashMap<i32, DcOption>,
    peer_infos: Vec<PeerInfo>,
    updates_state: UpdatesState,
}

impl From<&SessionData> for PersistedSession {
    fn from(data: &SessionData) -> Self {
        Self {
            home_dc: data.home_dc,
            dc_options: data.dc_options.clone(),
            peer_infos: data.peer_infos.values().cloned().collect(),
            updates_state: data.updates_state.clone(),
        }
    }
}

impl From<PersistedSession> for SessionData {
    fn from(p: PersistedSession) -> Self {
        let mut base = SessionData {
            home_dc: p.home_dc,
            peer_infos: p.peer_infos.into_iter().map(|pi| (pi.id(), pi)).collect(),
            updates_state: p.updates_state,
            ..SessionData::default()
        };
        for (dc_id, opt) in p.dc_options {
            base.dc_options.insert(dc_id, opt);
        }
        base
    }
}

#[derive(Debug)]
pub enum JsonSessionError {
    Poisoned,
    Io(String),
}

impl std::error::Error for JsonSessionError {}

impl fmt::Display for JsonSessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Poisoned => write!(f, "session mutex poisoned"),
            Self::Io(e) => write!(f, "session persistence failed: {e}"),
        }
    }
}

/// 100% pure-Rust file-backed [`Session`] storage for `grammers-client 0.12`.
///
/// Atomically persists datacenter auth keys, peer caches, and update states to JSON
/// without requiring SQLite / C toolchains.
pub struct JsonFileSession {
    path: PathBuf,
    data: Mutex<SessionData>,
}

impl JsonFileSession {
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut migrate_legacy_plaintext = false;
        let session_data = if path.exists() {
            match fs::read_to_string(&path).ok() {
                Some(raw) => {
                    let trimmed = raw.trim();
                    let json_opt = if let Some(b64) = trimmed.strip_prefix(DPAPI_PREFIX) {
                        unprotect_session_bytes(b64).and_then(|bytes| String::from_utf8(bytes).ok())
                    } else {
                        migrate_legacy_plaintext = cfg!(windows);
                        Some(raw)
                    };
                    match json_opt.and_then(|s| serde_json::from_str::<PersistedSession>(&s).ok()) {
                        Some(persisted) => SessionData::from(persisted),
                        None => {
                            migrate_legacy_plaintext = false;
                            SessionData::default()
                        }
                    }
                }
                None => SessionData::default(),
            }
        } else {
            SessionData::default()
        };

        let store = Self {
            path,
            data: Mutex::new(session_data),
        };
        if migrate_legacy_plaintext {
            if let Ok(guard) = store.data.lock() {
                let _ = store.persist(&guard);
            }
        }
        Ok(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn clear(&self) -> std::io::Result<()> {
        if let Ok(mut guard) = self.data.lock() {
            *guard = SessionData::default();
        }
        if self.path.exists() {
            let _ = fs::remove_file(&self.path);
        }
        Ok(())
    }

    fn lock_data(&self) -> Result<MutexGuard<'_, SessionData>, JsonSessionError> {
        self.data.lock().map_err(|_| JsonSessionError::Poisoned)
    }

    fn persist(&self, data: &SessionData) -> Result<(), JsonSessionError> {
        let persisted = PersistedSession::from(data);
        let raw_json = serde_json::to_vec_pretty(&persisted)
            .map_err(|e| JsonSessionError::Io(e.to_string()))?;
        let bytes = protect_session_bytes(&raw_json).unwrap_or(raw_json);
        let tmp = self.path.with_extension("json.tmp");
        {
            let mut file = File::create(&tmp).map_err(|e| JsonSessionError::Io(e.to_string()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
            }
            file.write_all(&bytes)
                .map_err(|e| JsonSessionError::Io(e.to_string()))?;
            let _ = file.sync_all();
        }
        #[cfg(windows)]
        {
            if self.path.exists() {
                let _ = fs::remove_file(&self.path);
            }
        }
        fs::rename(&tmp, &self.path).map_err(|e| JsonSessionError::Io(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600));
            if let Some(parent) = self.path.parent() {
                if !parent.as_os_str().is_empty() {
                    if let Ok(dir) = File::open(parent) {
                        let _ = dir.sync_all();
                    }
                }
            }
        }
        Ok(())
    }
}

impl Session for JsonFileSession {
    type Error = JsonSessionError;

    fn home_dc_id(&self) -> Result<i32, Self::Error> {
        Ok(self.lock_data()?.home_dc)
    }

    fn set_home_dc_id(&self, dc_id: i32) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut data = self.lock_data()?;
            data.home_dc = dc_id;
            self.persist(&data)
        })
    }

    fn dc_option(&self, dc_id: i32) -> Result<Option<DcOption>, Self::Error> {
        Ok(self.lock_data()?.dc_options.get(&dc_id).cloned())
    }

    fn set_dc_option(&self, dc_option: &DcOption) -> BoxFuture<'_, Result<(), Self::Error>> {
        let dc_option = dc_option.clone();
        Box::pin(async move {
            let mut data = self.lock_data()?;
            data.dc_options.insert(dc_option.id, dc_option);
            self.persist(&data)
        })
    }

    fn peer(&self, peer: PeerId) -> BoxFuture<'_, Result<Option<PeerInfo>, Self::Error>> {
        Box::pin(async move { Ok(self.lock_data()?.peer_infos.get(&peer).cloned()) })
    }

    fn cache_peer(&self, peer: PeerInfo) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut data = self.lock_data()?;
            let entry = data
                .peer_infos
                .entry(peer.id())
                .or_insert_with(|| peer.clone());
            entry.extend_info(&peer);
            self.persist(&data)
        })
    }

    fn cache_peers(&self, peers: Vec<PeerInfo>) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut data = self.lock_data()?;
            for peer in peers {
                let entry = data
                    .peer_infos
                    .entry(peer.id())
                    .or_insert_with(|| peer.clone());
                entry.extend_info(&peer);
            }
            self.persist(&data)
        })
    }

    fn updates_state(&self) -> BoxFuture<'_, Result<UpdatesState, Self::Error>> {
        Box::pin(async move { Ok(self.lock_data()?.updates_state.clone()) })
    }

    fn set_update_state(&self, update: UpdateState) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut data = self.lock_data()?;
            match update {
                UpdateState::All(updates_state) => {
                    data.updates_state = updates_state;
                }
                UpdateState::Primary { pts, date, seq } => {
                    data.updates_state.pts = pts;
                    data.updates_state.date = date;
                    data.updates_state.seq = seq;
                }
                UpdateState::Secondary { qts } => {
                    data.updates_state.qts = qts;
                }
                UpdateState::Channel { id, pts } => {
                    data.updates_state.channels.retain(|c| c.id != id);
                    data.updates_state.channels.push(ChannelState { id, pts });
                }
            }
            self.persist(&data)
        })
    }
}

#[cfg(windows)]
fn protect_session_bytes(plaintext: &[u8]) -> Option<Vec<u8>> {
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32", kind = "raw-dylib")]
    extern "system" {
        fn CryptProtectData(
            data_in: *const DataBlob,
            data_descr: *const u16,
            optional_entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt_struct: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32", kind = "raw-dylib")]
    extern "system" {
        fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
    let input = DataBlob {
        cb_data: plaintext.len().try_into().ok()?,
        pb_data: plaintext.as_ptr() as *mut u8,
    };
    let mut output = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pb_data.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pb_data, output.cb_data as usize) };
    let mut envelope = String::with_capacity(DPAPI_PREFIX.len() + slice.len() * 2);
    envelope.push_str(DPAPI_PREFIX);
    envelope.push_str(&BASE64_STD.encode(slice));
    unsafe {
        LocalFree(output.pb_data.cast::<c_void>());
    }
    Some(envelope.into_bytes())
}

#[cfg(windows)]
fn unprotect_session_bytes(b64: &str) -> Option<Vec<u8>> {
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32", kind = "raw-dylib")]
    extern "system" {
        fn CryptUnprotectData(
            data_in: *const DataBlob,
            data_descr: *mut *mut u16,
            optional_entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt_struct: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32", kind = "raw-dylib")]
    extern "system" {
        fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
    let encrypted = BASE64_STD.decode(b64.trim()).ok()?;
    let input = DataBlob {
        cb_data: encrypted.len().try_into().ok()?,
        pb_data: encrypted.as_ptr() as *mut u8,
    };
    let mut output = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pb_data.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pb_data, output.cb_data as usize) };
    let plain = slice.to_vec();
    unsafe {
        LocalFree(output.pb_data.cast::<c_void>());
    }
    Some(plain)
}

#[cfg(not(windows))]
fn protect_session_bytes(_plaintext: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(not(windows))]
fn unprotect_session_bytes(_b64: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn dpapi_wraps_session_and_migrates_legacy_plaintext() {
        let dir =
            std::env::temp_dir().join(format!("streamvault_sess_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("telegram_session.json");

        let legacy = serde_json::json!({
            "home_dc": 5,
            "dc_options": {},
            "peer_infos": [],
            "updates_state": { "pts": 0, "qts": 0, "date": 0, "seq": 0, "channels": [] }
        });
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();

        let store = JsonFileSession::open(&path).unwrap();
        assert_eq!(store.home_dc_id().unwrap(), 5);
        let on_disk = fs::read_to_string(&path).unwrap();
        assert!(on_disk.starts_with(DPAPI_PREFIX));

        let reopened = JsonFileSession::open(&path).unwrap();
        assert_eq!(reopened.home_dc_id().unwrap(), 5);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn unix_session_file_uses_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("streamvault_unix_sess_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("telegram_session.json");

        let store = JsonFileSession::open(&path).unwrap();
        store.persist(&SessionData::default()).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }
}
