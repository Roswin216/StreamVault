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
        None => std::env::current_dir().or_else(|_| {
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

    let rd = fs::read_dir(&current).map_err(|err| {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "Permission denied accessing '{}'. On Linux, mount external/protected drives in your file manager (or udisksctl) and verify folder permissions.",
                    current.display()
                ),
            )
        } else {
            err
        }
    })?;
    let mut entries = Vec::new();
    for entry_res in rd {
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
                GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_avail, &mut total, &mut total_free)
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
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    if let Ok(output) = std::process::Command::new("df")
        .args([
            "-B1", "-P", "-x", "tmpfs", "-x", "devtmpfs", "-x", "squashfs", "-x", "overlay",
        ])
        .output()
    {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines().skip(1) {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() < 6 {
                    continue;
                }
                let fs_name = cols[0];
                if !fs_name.starts_with('/') {
                    continue;
                }
                let total = cols[1].parse::<u64>().unwrap_or(0);
                let free = cols[3].parse::<u64>().unwrap_or(0);
                let mount = cols[5..].join(" ");
                if mount.starts_with("/boot")
                    || mount.starts_with("/snap")
                    || mount.starts_with("/proc")
                    || mount.starts_with("/sys")
                    || mount.starts_with("/dev")
                    || mount.starts_with("/run/lock")
                    || mount.starts_with("/run/user")
                {
                    continue;
                }
                if total == 0 || !seen.insert(mount.clone()) {
                    continue;
                }
                let name = if mount == "/" {
                    "/".to_string()
                } else {
                    Path::new(&mount)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(ToString::to_string)
                        .unwrap_or_else(|| mount.clone())
                };
                out.push(FsDriveInfo {
                    name,
                    path: mount,
                    free_bytes: free,
                    total_bytes: total,
                });
            }
        }
    }

    if let Ok(home) = std::env::var("HOME") {
        let hp = Path::new(&home);
        if !home.is_empty() && hp.is_dir() && !seen.contains(&home) {
            out.push(FsDriveInfo {
                name: "Home".into(),
                path: home,
                free_bytes: out
                    .iter()
                    .find(|d| d.path == "/")
                    .map(|d| d.free_bytes)
                    .unwrap_or(0),
                total_bytes: out
                    .iter()
                    .find(|d| d.path == "/")
                    .map(|d| d.total_bytes)
                    .unwrap_or(0),
            });
        }
    }

    if out.is_empty() {
        out.push(FsDriveInfo {
            name: "/".into(),
            path: "/".into(),
            free_bytes: 0,
            total_bytes: 0,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}
