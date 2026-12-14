use grammers_session::types::{ChannelState, DcOption, PeerId, PeerInfo, UpdateState, UpdatesState};
use grammers_session::{BoxFuture, Session, SessionData};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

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
        let session_data = if path.exists() {
            match fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str::<PersistedSession>(&s).ok())
            {
                Some(persisted) => SessionData::from(persisted),
                None => SessionData::default(),
            }
        } else {
            SessionData::default()
        };

        Ok(Self {
            path,
            data: Mutex::new(session_data),
        })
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
        let bytes =
            serde_json::to_vec_pretty(&persisted).map_err(|e| JsonSessionError::Io(e.to_string()))?;
        let tmp = self.path.with_extension("json.tmp");
        {
            let mut file =
                File::create(&tmp).map_err(|e| JsonSessionError::Io(e.to_string()))?;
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
