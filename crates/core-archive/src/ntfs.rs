use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// ZIP extra field Header ID for NTFS timestamps (PKWARE APPNOTE 4.5.5).
pub const NTFS_EXTRA_HEADER_ID: u16 = 0x000A;
/// NTFS extra field attribute tag #1 (Mtime, Atime, Ctime).
pub const NTFS_TIME_TAG: u16 = 0x0001;
/// Fixed byte length of the encoded NTFS extra field block (4-byte header + 32-byte payload).
pub const NTFS_EXTRA_FIELD_LEN: usize = 36;

/// Windows FILETIME ticks (100-nanosecond intervals) between 1601-01-01 and 1970-01-01 UTC.
pub const WINDOWS_TO_UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: u64 = 10_000_000;
const SECONDS_PER_DAY: i64 = 86_400;

/// Win32 file attributes preserved inside ZIP external attributes and restored on Windows.
pub const WIN32_ATTR_READONLY: u32 = 0x0001;
pub const WIN32_ATTR_HIDDEN: u32 = 0x0002;
pub const WIN32_ATTR_SYSTEM: u32 = 0x0004;
pub const WIN32_ATTR_DIRECTORY: u32 = 0x0010;
pub const WIN32_ATTR_ARCHIVE: u32 = 0x0020;

/// Safe user-restorable Win32 file attributes mask (excludes reparse/offline/encrypted flags).
const RESTORABLE_WIN32_ATTR_MASK: u32 =
    WIN32_ATTR_READONLY | WIN32_ATTR_HIDDEN | WIN32_ATTR_SYSTEM | WIN32_ATTR_ARCHIVE;

/// High-precision Windows NTFS timestamps stored as FILETIME values
/// (100-nanosecond intervals since 1601-01-01 00:00:00 UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NtfsTimestamps {
    /// Last modification time (`LastWriteTime`).
    pub mtime: u64,
    /// Last access time (`LastAccessTime`).
    pub atime: u64,
    /// Creation time (`CreationTime`).
    pub ctime: u64,
}

/// Complete filesystem metadata captured for a file or directory entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryMetadata {
    pub timestamps: NtfsTimestamps,
    pub win32_attributes: u32,
    pub unix_mode: Option<u32>,
    pub is_dir: bool,
}

impl EntryMetadata {
    /// Construct metadata with explicit NTFS timestamps (useful for tests or virtual entries).
    pub fn synthetic(timestamps: NtfsTimestamps, is_dir: bool) -> Self {
        Self {
            timestamps,
            win32_attributes: if is_dir {
                WIN32_ATTR_DIRECTORY
            } else {
                WIN32_ATTR_ARCHIVE
            },
            unix_mode: Some(if is_dir { 0o040755 } else { 0o100644 }),
            is_dir,
        }
    }

    /// Encode ZIP Central Directory `external_file_attributes` field.
    pub fn to_zip_external_attributes(&self) -> u32 {
        let dos_bits = if self.is_dir {
            (self.win32_attributes & (RESTORABLE_WIN32_ATTR_MASK | WIN32_ATTR_DIRECTORY))
                | WIN32_ATTR_DIRECTORY
        } else {
            self.win32_attributes & RESTORABLE_WIN32_ATTR_MASK
        };

        #[cfg(windows)]
        {
            dos_bits & 0xFFFF
        }
        #[cfg(not(windows))]
        {
            let mode = self
                .unix_mode
                .unwrap_or(if self.is_dir { 0o040755 } else { 0o100644 });
            (mode << 16) | (dos_bits & 0xFFFF)
        }
    }
}

/// Encode NTFS timestamps into the 36-byte ZIP Extra Field `0x000A` (APPNOTE 4.5.5).
///
/// Layout (little-endian):
/// - `0..2`:  Header ID = `0x000A`
/// - `2..4`:  Data size = `32` (`0x0020`)
/// - `4..8`:  Reserved = `0`
/// - `8..10`: Tag1 = `0x0001`
/// - `10..12`: Size1 = `24` (`0x0018`)
/// - `12..20`: Mtime (`u64` FILETIME)
/// - `20..28`: Atime (`u64` FILETIME)
/// - `28..36`: Ctime (`u64` FILETIME)
pub fn encode_ntfs_extra_field(ts: &NtfsTimestamps) -> [u8; NTFS_EXTRA_FIELD_LEN] {
    let mut out = [0u8; NTFS_EXTRA_FIELD_LEN];
    out[0..2].copy_from_slice(&NTFS_EXTRA_HEADER_ID.to_le_bytes());
    out[2..4].copy_from_slice(&32u16.to_le_bytes());
    // out[4..8] reserved = 0
    out[8..10].copy_from_slice(&NTFS_TIME_TAG.to_le_bytes());
    out[10..12].copy_from_slice(&24u16.to_le_bytes());
    out[12..20].copy_from_slice(&ts.mtime.to_le_bytes());
    out[20..28].copy_from_slice(&ts.atime.to_le_bytes());
    out[28..36].copy_from_slice(&ts.ctime.to_le_bytes());
    out
}

/// Scan a ZIP extra-field buffer and decode the NTFS `0x000A` timestamp record if present.
pub fn decode_ntfs_extra_field(extra: &[u8]) -> Option<NtfsTimestamps> {
    let mut offset = 0;
    while offset + 4 <= extra.len() {
        let header_id = u16::from_le_bytes([extra[offset], extra[offset + 1]]);
        let data_size = u16::from_le_bytes([extra[offset + 2], extra[offset + 3]]) as usize;
        offset += 4;
        if offset + data_size > extra.len() {
            break;
        }
        let payload = &extra[offset..offset + data_size];
        offset += data_size;

        if header_id == NTFS_EXTRA_HEADER_ID && payload.len() >= 8 {
            // Skip 4-byte reserved field, then scan sub-tags.
            let mut sub = 4;
            while sub + 4 <= payload.len() {
                let tag = u16::from_le_bytes([payload[sub], payload[sub + 1]]);
                let tag_size = u16::from_le_bytes([payload[sub + 2], payload[sub + 3]]) as usize;
                sub += 4;
                if sub + tag_size > payload.len() {
                    break;
                }
                if tag == NTFS_TIME_TAG && tag_size >= 24 {
                    let mtime = u64::from_le_bytes(payload[sub..sub + 8].try_into().ok()?);
                    let atime = u64::from_le_bytes(payload[sub + 8..sub + 16].try_into().ok()?);
                    let ctime = u64::from_le_bytes(payload[sub + 16..sub + 24].try_into().ok()?);
                    return Some(NtfsTimestamps {
                        mtime,
                        atime,
                        ctime,
                    });
                }
                sub += tag_size;
            }
        }
    }
    None
}

/// Convert a Windows FILETIME (UTC) into legacy MS-DOS `(time, date)` fields for ZIP headers.
///
/// MS-DOS timestamps have 2-second granularity and represent years 1980..=2107.
/// Exact 100-ns timestamps remain preserved in the NTFS `0x000A` extra field.
pub fn filetime_to_dos_datetime(filetime: u64) -> (u16, u16) {
    if filetime < WINDOWS_TO_UNIX_EPOCH_TICKS {
        // Clamp to 1980-01-01 00:00:00
        return (0, (1 << 5) | 1);
    }

    let unix_secs = ((filetime - WINDOWS_TO_UNIX_EPOCH_TICKS) / TICKS_PER_SECOND) as i64;
    let days = unix_secs.div_euclid(SECONDS_PER_DAY);
    let secs_of_day = unix_secs.rem_euclid(SECONDS_PER_DAY) as u32;

    let (year, month, day) = civil_from_days(days);
    if year < 1980 {
        return (0, (1 << 5) | 1);
    }
    if year > 2107 {
        let max_time = (23u16 << 11) | (59u16 << 5) | 29u16;
        let max_date = (127u16 << 9) | (12u16 << 5) | 31u16;
        return (max_time, max_date);
    }

    let hour = (secs_of_day / 3600) as u16;
    let minute = ((secs_of_day % 3600) / 60) as u16;
    let second_div2 = ((secs_of_day % 60) / 2) as u16;

    let dos_time = (hour << 11) | (minute << 5) | second_div2;
    let dos_date = (((year - 1980) as u16) << 9) | ((month as u16) << 5) | (day as u16);
    (dos_time, dos_date)
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01 -> (year, month, day)).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

/// Convert a standard `SystemTime` into Windows FILETIME (100-ns ticks since 1601-01-01 UTC).
pub fn system_time_to_filetime(t: std::time::SystemTime) -> u64 {
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => WINDOWS_TO_UNIX_EPOCH_TICKS
            .saturating_add(d.as_secs().saturating_mul(TICKS_PER_SECOND))
            .saturating_add((d.subsec_nanos() / 100) as u64),
        Err(e) => {
            let d = e.duration();
            let sub = d
                .as_secs()
                .saturating_mul(TICKS_PER_SECOND)
                .saturating_add((d.subsec_nanos() / 100) as u64);
            WINDOWS_TO_UNIX_EPOCH_TICKS.saturating_sub(sub)
        }
    }
}

/// Convert a Windows FILETIME (100-ns ticks since 1601-01-01 UTC) back to `SystemTime`.
pub fn filetime_to_system_time(ft: u64) -> Option<std::time::SystemTime> {
    if ft == 0 {
        return None;
    }
    if ft >= WINDOWS_TO_UNIX_EPOCH_TICKS {
        let delta = ft - WINDOWS_TO_UNIX_EPOCH_TICKS;
        let secs = delta / TICKS_PER_SECOND;
        let nanos = ((delta % TICKS_PER_SECOND) * 100) as u32;
        std::time::UNIX_EPOCH.checked_add(std::time::Duration::new(secs, nanos))
    } else {
        let delta = WINDOWS_TO_UNIX_EPOCH_TICKS - ft;
        let secs = delta / TICKS_PER_SECOND;
        let nanos = ((delta % TICKS_PER_SECOND) * 100) as u32;
        std::time::UNIX_EPOCH.checked_sub(std::time::Duration::new(secs, nanos))
    }
}

/// Convert a filesystem path to a Windows extended-length path (`\\?\...` or `\\?\UNC\...`)
/// so paths exceeding `MAX_PATH` (260 chars) work reliably on Windows NTFS.
#[cfg(windows)]
pub fn to_extended_path(path: &Path) -> io::Result<PathBuf> {
    let raw = path.to_string_lossy();
    if raw.starts_with(r"\\?\") || raw.starts_with(r"\\.\") {
        return Ok(path.to_path_buf());
    }

    let abs = std::path::absolute(path)?;
    let normalized = abs.to_string_lossy().replace('/', r"\");
    if let Some(unc_tail) = normalized.strip_prefix(r"\\") {
        Ok(PathBuf::from(format!(r"\\?\UNC\{unc_tail}")))
    } else {
        Ok(PathBuf::from(format!(r"\\?\{normalized}")))
    }
}

/// No-op on non-Windows platforms.
#[cfg(not(windows))]
pub fn to_extended_path(path: &Path) -> io::Result<PathBuf> {
    Ok(path.to_path_buf())
}

/// Capture exact NTFS timestamps and attributes from an OS `fs::Metadata`.
pub fn read_entry_metadata(meta: &fs::Metadata) -> EntryMetadata {
    let is_dir = meta.is_dir();

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        EntryMetadata {
            timestamps: NtfsTimestamps {
                mtime: meta.last_write_time(),
                atime: meta.last_access_time(),
                ctime: meta.creation_time(),
            },
            win32_attributes: meta.file_attributes(),
            unix_mode: None,
            is_dir,
        }
    }

    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let mtime = meta.modified().map(system_time_to_filetime).unwrap_or(0);
        let atime = meta
            .accessed()
            .map(system_time_to_filetime)
            .unwrap_or(mtime);
        let ctime = meta.created().map(system_time_to_filetime).unwrap_or(mtime);
        let mode = meta.permissions().mode();
        EntryMetadata {
            timestamps: NtfsTimestamps {
                mtime,
                atime,
                ctime,
            },
            win32_attributes: if is_dir {
                WIN32_ATTR_DIRECTORY
            } else {
                WIN32_ATTR_ARCHIVE
            },
            unix_mode: Some(mode),
            is_dir,
        }
    }
}

/// Restore exact NTFS timestamps (`CreationTime`, `LastAccessTime`, `LastWriteTime`)
/// and safe Win32 file attributes onto an extracted file or directory on Windows.
#[cfg(windows)]
pub fn restore_entry_metadata(path: &Path, meta: &EntryMetadata) -> io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    impl FileTime {
        fn from_u64(v: u64) -> Self {
            Self {
                dw_low_date_time: (v & 0xFFFF_FFFF) as u32,
                dw_high_date_time: (v >> 32) as u32,
            }
        }
    }

    const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
    const FILE_SHARE_ALL: u32 = 0x01 | 0x02 | 0x04;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *const c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: *mut c_void,
        ) -> *mut c_void;

        fn SetFileTime(
            h_file: *mut c_void,
            lp_creation_time: *const FileTime,
            lp_last_access_time: *const FileTime,
            lp_last_write_time: *const FileTime,
        ) -> i32;

        fn SetFileAttributesW(lp_file_name: *const u16, dw_file_attributes: u32) -> i32;

        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    let ext_path = to_extended_path(path)?;
    let wide: Vec<u16> = ext_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // Open with FILE_FLAG_BACKUP_SEMANTICS so both regular files and directories work.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_WRITE_ATTRIBUTES,
            FILE_SHARE_ALL,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }

    let ctime_ft = FileTime::from_u64(meta.timestamps.ctime);
    let atime_ft = FileTime::from_u64(meta.timestamps.atime);
    let mtime_ft = FileTime::from_u64(meta.timestamps.mtime);

    let c_ptr = if meta.timestamps.ctime != 0 {
        &ctime_ft as *const FileTime
    } else {
        std::ptr::null()
    };
    let a_ptr = if meta.timestamps.atime != 0 {
        &atime_ft as *const FileTime
    } else {
        std::ptr::null()
    };
    let m_ptr = if meta.timestamps.mtime != 0 {
        &mtime_ft as *const FileTime
    } else {
        std::ptr::null()
    };

    let ok = unsafe { SetFileTime(handle, c_ptr, a_ptr, m_ptr) };
    let set_time_err = if ok == 0 {
        Some(io::Error::last_os_error())
    } else {
        None
    };
    unsafe {
        CloseHandle(handle);
    }
    if let Some(err) = set_time_err {
        return Err(err);
    }

    // Apply Win32 attributes AFTER setting timestamps (e.g., READONLY would block subsequent edits).
    let safe_attrs = meta.win32_attributes & RESTORABLE_WIN32_ATTR_MASK;
    if safe_attrs != 0 {
        let attr_ok = unsafe { SetFileAttributesW(wide.as_ptr(), safe_attrs) };
        if attr_ok == 0 {
            return Err(io::Error::last_os_error());
        }
    }

    Ok(())
}

/// Restore permissions and modification timestamp on Unix platforms (best-effort).
#[cfg(not(windows))]
pub fn restore_entry_metadata(path: &Path, meta: &EntryMetadata) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if !meta.is_dir {
        if let Some(mtime) = filetime_to_system_time(meta.timestamps.mtime) {
            if let Ok(file) = fs::OpenOptions::new().write(true).open(path) {
                let _ = file.set_modified(mtime);
            }
        }
    }
    if let Some(mode) = meta.unix_mode {
        // Strip setuid/setgid bits (0o6000) for extraction safety and skip corrupt 0000 modes.
        let safe_mode = mode & 0o1777;
        if (safe_mode & 0o0777) != 0 {
            let perm = fs::Permissions::from_mode(safe_mode);
            fs::set_permissions(path, perm)?;
        }
    }
    Ok(())
}

/// Detect whether a filesystem entry is a symlink or Windows reparse point (junction)
/// so recursive directory walks never enter infinite loops.
pub fn is_symlink_or_reparse_point(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntfs_extra_field_round_trip() {
        let ts = NtfsTimestamps {
            mtime: 133_500_000_001_234_567,
            atime: 133_500_000_009_876_543,
            ctime: 133_400_000_005_555_555,
        };
        let encoded = encode_ntfs_extra_field(&ts);
        assert_eq!(encoded.len(), NTFS_EXTRA_FIELD_LEN);
        assert_eq!(u16::from_le_bytes([encoded[0], encoded[1]]), 0x000A);
        assert_eq!(u16::from_le_bytes([encoded[2], encoded[3]]), 32);
        assert_eq!(decode_ntfs_extra_field(&encoded), Some(ts));
    }

    #[cfg(unix)]
    #[test]
    fn unix_restore_entry_metadata_preserves_mode_and_mtime() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("streamvault_unix_meta_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("sample.sh");
        fs::write(&file_path, b"#!/bin/sh\necho ok\n").unwrap();

        let target_ft = WINDOWS_TO_UNIX_EPOCH_TICKS + 1_710_513_022 * TICKS_PER_SECOND;
        let meta = EntryMetadata {
            timestamps: NtfsTimestamps {
                mtime: target_ft,
                atime: target_ft,
                ctime: target_ft,
            },
            win32_attributes: WIN32_ATTR_ARCHIVE,
            unix_mode: Some(0o100750),
            is_dir: false,
        };
        restore_entry_metadata(&file_path, &meta).unwrap();

        let after = fs::metadata(&file_path).unwrap();
        assert_eq!(after.permissions().mode() & 0o777, 0o750);
        let mtime_secs = after
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(mtime_secs, 1_710_513_022);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn filetime_to_dos_known_date() {
        // 2024-03-15 14:30:22 UTC
        // Unix timestamp = 1710513022
        let ft = WINDOWS_TO_UNIX_EPOCH_TICKS + 1_710_513_022 * TICKS_PER_SECOND;
        let (dos_time, dos_date) = filetime_to_dos_datetime(ft);
        let year = ((dos_date >> 9) & 0x7F) + 1980;
        let month = (dos_date >> 5) & 0x0F;
        let day = dos_date & 0x1F;
        let hour = (dos_time >> 11) & 0x1F;
        let minute = (dos_time >> 5) & 0x3F;
        let second = (dos_time & 0x1F) * 2;
        assert_eq!((year, month, day), (2024, 3, 15));
        assert_eq!((hour, minute, second), (14, 30, 22));
    }
}
