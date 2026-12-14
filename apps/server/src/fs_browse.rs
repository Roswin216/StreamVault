use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct FsDriveInfo {
    pub name: String,
    pub path: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FsEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FsBrowseResponse {
    pub current_path: String,
    pub parent_path: Option<String>,
    pub drives: Vec<FsDriveInfo>,
    pub entries: Vec<FsEntry>,
}

pub fn browse_local_fs(requested: Option<&str>) -> std::io::Result<FsBrowseResponse> {
    let drives = list_drives();
    let current = match requested.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => std::env::current_dir()
            .or_else(|_| {
                drives
                    .first()
                    .map(|d| PathBuf::from(&d.path))
                    .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no cwd"))
            })?,
    };

    let parent_path = current
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty());

    let mut entries = Vec::new();
    for entry_res in fs::read_dir(&current)? {
        let Ok(entry) = entry_res else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        entries.push(FsEntry {
            name,
            path: entry.path().to_string_lossy().into_owned(),
            is_dir: meta.is_dir(),
            size: if meta.is_file() { meta.len() } else { 0 },
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok(FsBrowseResponse {
        current_path: current.to_string_lossy().into_owned(),
        parent_path,
        drives,
        entries,
    })
}

#[cfg(windows)]
fn list_drives() -> Vec<FsDriveInfo> {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    let mut out = Vec::new();
    for letter in b'A'..=b'Z' {
        let root = format!("{}:\\", letter as char);
        let path = Path::new(&root);
        if path.exists() {
            let wide: Vec<u16> = std::ffi::OsStr::new(&root)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut free_avail = 0u64;
            let mut total = 0u64;
            let mut total_free = 0u64;
            let ok = unsafe {
                GetDiskFreeSpaceExW(
                    wide.as_ptr(),
                    &mut free_avail,
                    &mut total,
                    &mut total_free,
                )
            };
            out.push(FsDriveInfo {
                name: format!("{}:", letter as char),
                path: root,
                free_bytes: if ok != 0 { free_avail } else { 0 },
                total_bytes: if ok != 0 { total } else { 0 },
            });
        }
    }
    out
}

#[cfg(not(windows))]
fn list_drives() -> Vec<FsDriveInfo> {
    vec![FsDriveInfo {
        name: "/".into(),
        path: "/".into(),
        free_bytes: 0,
        total_bytes: 0,
    }]
}
