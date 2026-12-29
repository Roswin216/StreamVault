use flate2::write::DeflateEncoder;
use std::io::{self, Read, Write};
use std::path::Path;

use crate::codec::{CompressionMethod, SmartCodec};
use crate::error::{ArchiveError, Result};
use crate::ntfs::{encode_ntfs_extra_field, filetime_to_dos_datetime, EntryMetadata};

pub const SIG_LOCAL_FILE_HEADER: u32 = 0x0403_4b50;
pub const SIG_DATA_DESCRIPTOR: u32 = 0x0807_4b50;
pub const SIG_CENTRAL_DIR_HEADER: u32 = 0x0201_4b50;
pub const SIG_ZIP64_EOCD: u32 = 0x0606_4b50;
pub const SIG_ZIP64_EOCD_LOCATOR: u32 = 0x0706_4b50;
pub const SIG_EOCD: u32 = 0x0605_4b50;

pub const EXTRA_ID_ZIP64: u16 = 0x0001;

pub const FLAG_DATA_DESCRIPTOR: u16 = 0x0008;
pub const FLAG_UTF8: u16 = 0x0800;

pub const VERSION_ZIP20: u16 = 20;
pub const VERSION_ZIP64: u16 = 45;

/// Switch to 64-bit Data Descriptor when a file's known size is near or above 4 GiB
/// (leaves margin for worst-case Deflate expansion so zip32 fields never overflow).
pub const ZIP64_DD_THRESHOLD: u64 = 0xFFFF_0000;

/// Streaming read buffer size per file (512 KiB reused across all entries for high throughput).
const IO_BUF_SIZE: usize = 512 * 1024;

#[cfg(windows)]
const VERSION_MADE_BY_HOST: u16 = 0; // MS-DOS / Windows compatible (matches 7-Zip on Windows)
#[cfg(not(windows))]
const VERSION_MADE_BY_HOST: u16 = 3; // Unix

/// Configuration for [`StreamingZip64Writer`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Zip64Config {
    pub codec: SmartCodec,
    /// Force 64-bit Data Descriptor + LFH ZIP64 extra field even on small files (for tests).
    pub force_zip64_dd: bool,
    /// Force ZIP64 EOCD + Locator even on small archives (for tests).
    pub force_zip64_eocd: bool,
}

/// Statistics for a single written file entry.
#[derive(Debug, Clone, Copy)]
pub struct EntryWriteStats {
    pub method: CompressionMethod,
    pub uncompressed_size: u64,
    pub compressed_size: u64,
    pub crc32: u32,
}

/// Aggregate statistics returned when finishing a [`StreamingZip64Writer`].
#[derive(Debug, Clone, Copy)]
pub struct Zip64Summary {
    pub file_count: u64,
    pub dir_count: u64,
    pub original_bytes: u64,
    pub compressed_payload_bytes: u64,
    pub total_archive_bytes: u64,
    pub used_zip64_eocd: bool,
}

struct CountingWriter<W: Write> {
    inner: W,
    bytes_written: u64,
}

impl<W: Write> CountingWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            bytes_written: 0,
        }
    }

    fn bytes_written(&self) -> u64 {
        self.bytes_written
    }

    fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.bytes_written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct CentralDirEntry {
    name: String,
    flags: u16,
    method: CompressionMethod,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    local_header_offset: u64,
    metadata: EntryMetadata,
    use_zip64_dd: bool,
}

/// Strictly forward-only (non-seeking) ZIP64 streaming writer.
///
/// Emits PKWARE APPNOTE 6.3.10 compliant archives with:
/// - UTF-8 filename encoding (`FLAG_UTF8`, bit 11)
/// - Streaming Data Descriptors (`FLAG_DATA_DESCRIPTOR`, bit 3)
/// - Full ZIP64 support (>4 GiB files, >4 GiB archive offsets, >65,535 entries)
/// - Windows NTFS Extra Field (`0x000A`) carrying 100-ns `Mtime`, `Atime`, and `Ctime`
pub struct StreamingZip64Writer<W: Write> {
    writer: CountingWriter<W>,
    config: Zip64Config,
    entries: Vec<CentralDirEntry>,
    io_buf: Vec<u8>,
    file_count: u64,
    dir_count: u64,
    original_bytes: u64,
    compressed_payload_bytes: u64,
}

impl<W: Write> StreamingZip64Writer<W> {
    pub fn new(writer: W, config: Zip64Config) -> Self {
        Self {
            writer: CountingWriter::new(writer),
            config,
            entries: Vec::new(),
            io_buf: vec![0u8; IO_BUF_SIZE],
            file_count: 0,
            dir_count: 0,
            original_bytes: 0,
            compressed_payload_bytes: 0,
        }
    }

    /// Current total bytes emitted into the underlying stream.
    pub fn bytes_written(&self) -> u64 {
        self.writer.bytes_written()
    }

    /// Add a directory entry (preserves empty directories and their NTFS timestamps).
    pub fn add_directory(&mut self, archive_path: &str, mut metadata: EntryMetadata) -> Result<()> {
        let normalized = normalize_archive_path(archive_path, true)?;
        metadata.is_dir = true;

        let local_header_offset = self.writer.bytes_written();
        let (dos_time, dos_date) = filetime_to_dos_datetime(metadata.timestamps.mtime);
        let ntfs_extra = encode_ntfs_extra_field(&metadata.timestamps);

        let name_bytes = normalized.as_bytes();
        let flags = FLAG_UTF8;

        write_local_file_header(
            &mut self.writer,
            VERSION_ZIP20,
            flags,
            CompressionMethod::Store,
            dos_time,
            dos_date,
            0,
            0,
            0,
            name_bytes,
            &ntfs_extra,
        )?;

        self.entries.push(CentralDirEntry {
            name: normalized,
            flags,
            method: CompressionMethod::Store,
            dos_time,
            dos_date,
            crc32: 0,
            compressed_size: 0,
            uncompressed_size: 0,
            local_header_offset,
            metadata,
            use_zip64_dd: false,
        });
        self.dir_count += 1;
        Ok(())
    }

    /// Stream a file entry forward without seeking.
    pub fn add_file<R: Read>(
        &mut self,
        archive_path: &str,
        mut metadata: EntryMetadata,
        size_hint: Option<u64>,
        mut reader: R,
    ) -> Result<EntryWriteStats> {
        let normalized = normalize_archive_path(archive_path, false)?;
        metadata.is_dir = false;

        let local_header_offset = self.writer.bytes_written();
        let method = self.config.codec.choose(Path::new(&normalized), size_hint);
        let use_zip64_dd =
            self.config.force_zip64_dd || size_hint.is_none_or(|sz| sz >= ZIP64_DD_THRESHOLD);

        let (dos_time, dos_date) = filetime_to_dos_datetime(metadata.timestamps.mtime);
        let ntfs_extra = encode_ntfs_extra_field(&metadata.timestamps);

        let mut lfh_extra = Vec::with_capacity(if use_zip64_dd { 56 } else { 36 });
        if use_zip64_dd {
            // APPNOTE 4.5.3: LFH ZIP64 extra field contains both original and compressed sizes.
            lfh_extra.extend_from_slice(&EXTRA_ID_ZIP64.to_le_bytes());
            lfh_extra.extend_from_slice(&16u16.to_le_bytes());
            lfh_extra.extend_from_slice(&0u64.to_le_bytes());
            lfh_extra.extend_from_slice(&0u64.to_le_bytes());
        }
        lfh_extra.extend_from_slice(&ntfs_extra);

        let version_needed = if use_zip64_dd {
            VERSION_ZIP64
        } else {
            VERSION_ZIP20
        };
        let flags = FLAG_UTF8 | FLAG_DATA_DESCRIPTOR;
        let lfh_size_field = if use_zip64_dd { 0xFFFF_FFFF } else { 0 };

        write_local_file_header(
            &mut self.writer,
            version_needed,
            flags,
            method,
            dos_time,
            dos_date,
            0,
            lfh_size_field,
            lfh_size_field,
            normalized.as_bytes(),
            &lfh_extra,
        )?;

        let data_start = self.writer.bytes_written();
        let mut crc_hasher = crc32fast::Hasher::new();
        let mut uncompressed_size: u64 = 0;

        match method {
            CompressionMethod::Store => loop {
                let n = reader.read(&mut self.io_buf)?;
                if n == 0 {
                    break;
                }
                let chunk = &self.io_buf[..n];
                crc_hasher.update(chunk);
                uncompressed_size += n as u64;
                self.writer.write_all(chunk)?;
            },
            CompressionMethod::Deflate => {
                let mut encoder =
                    DeflateEncoder::new(&mut self.writer, self.config.codec.flate2_compression());
                loop {
                    let n = reader.read(&mut self.io_buf)?;
                    if n == 0 {
                        break;
                    }
                    let chunk = &self.io_buf[..n];
                    crc_hasher.update(chunk);
                    uncompressed_size += n as u64;
                    encoder.write_all(chunk)?;
                }
                encoder.finish()?;
            }
        }

        let compressed_size = self.writer.bytes_written() - data_start;
        let crc32 = crc_hasher.finalize();

        // Emit Data Descriptor immediately after compressed payload.
        if use_zip64_dd {
            let mut dd = [0u8; 24];
            dd[0..4].copy_from_slice(&SIG_DATA_DESCRIPTOR.to_le_bytes());
            dd[4..8].copy_from_slice(&crc32.to_le_bytes());
            dd[8..16].copy_from_slice(&compressed_size.to_le_bytes());
            dd[16..24].copy_from_slice(&uncompressed_size.to_le_bytes());
            self.writer.write_all(&dd)?;
        } else {
            if compressed_size >= u32::MAX as u64 || uncompressed_size >= u32::MAX as u64 {
                return Err(ArchiveError::FileGrewBeyondZip32Limit {
                    path: normalized.into(),
                });
            }
            let mut dd = [0u8; 16];
            dd[0..4].copy_from_slice(&SIG_DATA_DESCRIPTOR.to_le_bytes());
            dd[4..8].copy_from_slice(&crc32.to_le_bytes());
            dd[8..12].copy_from_slice(&(compressed_size as u32).to_le_bytes());
            dd[12..16].copy_from_slice(&(uncompressed_size as u32).to_le_bytes());
            self.writer.write_all(&dd)?;
        }

        self.entries.push(CentralDirEntry {
            name: normalized,
            flags,
            method,
            dos_time,
            dos_date,
            crc32,
            compressed_size,
            uncompressed_size,
            local_header_offset,
            metadata,
            use_zip64_dd,
        });
        self.file_count += 1;
        self.original_bytes += uncompressed_size;
        self.compressed_payload_bytes += compressed_size;

        Ok(EntryWriteStats {
            method,
            uncompressed_size,
            compressed_size,
            crc32,
        })
    }

    /// Emit Central Directory, ZIP64 EOCD/Locator (when needed), and Standard EOCD,
    /// flush the stream, and return the inner writer along with archive summary metrics.
    pub fn finish(mut self) -> Result<(W, Zip64Summary)> {
        let cd_offset = self.writer.bytes_written();
        let mut any_entry_zip64 = false;

        for entry in &self.entries {
            let need_z64_uncomp = entry.use_zip64_dd || entry.uncompressed_size >= 0xFFFF_FFFF;
            let need_z64_comp = entry.use_zip64_dd || entry.compressed_size >= 0xFFFF_FFFF;
            let need_z64_offset = entry.local_header_offset >= 0xFFFF_FFFF;
            let entry_uses_zip64 = need_z64_uncomp || need_z64_comp || need_z64_offset;
            any_entry_zip64 |= entry_uses_zip64;

            let mut cd_extra = Vec::with_capacity(64);
            if entry_uses_zip64 {
                let mut z64_payload = Vec::with_capacity(24);
                // Strict APPNOTE 4.5.3 order: uncompressed, compressed, local header offset.
                if need_z64_uncomp {
                    z64_payload.extend_from_slice(&entry.uncompressed_size.to_le_bytes());
                }
                if need_z64_comp {
                    z64_payload.extend_from_slice(&entry.compressed_size.to_le_bytes());
                }
                if need_z64_offset {
                    z64_payload.extend_from_slice(&entry.local_header_offset.to_le_bytes());
                }
                cd_extra.extend_from_slice(&EXTRA_ID_ZIP64.to_le_bytes());
                cd_extra.extend_from_slice(&(z64_payload.len() as u16).to_le_bytes());
                cd_extra.extend_from_slice(&z64_payload);
            }

            let ntfs_extra = encode_ntfs_extra_field(&entry.metadata.timestamps);
            cd_extra.extend_from_slice(&ntfs_extra);

            let version_needed = if entry_uses_zip64 {
                VERSION_ZIP64
            } else {
                VERSION_ZIP20
            };
            let version_made_by = (VERSION_MADE_BY_HOST << 8) | VERSION_ZIP64;
            let name_bytes = entry.name.as_bytes();

            let cd_comp_32 = if need_z64_comp {
                0xFFFF_FFFF
            } else {
                entry.compressed_size as u32
            };
            let cd_uncomp_32 = if need_z64_uncomp {
                0xFFFF_FFFF
            } else {
                entry.uncompressed_size as u32
            };
            let cd_offset_32 = if need_z64_offset {
                0xFFFF_FFFF
            } else {
                entry.local_header_offset as u32
            };

            let mut hdr = [0u8; 46];
            hdr[0..4].copy_from_slice(&SIG_CENTRAL_DIR_HEADER.to_le_bytes());
            hdr[4..6].copy_from_slice(&version_made_by.to_le_bytes());
            hdr[6..8].copy_from_slice(&version_needed.to_le_bytes());
            hdr[8..10].copy_from_slice(&entry.flags.to_le_bytes());
            hdr[10..12].copy_from_slice(&entry.method.as_u16().to_le_bytes());
            hdr[12..14].copy_from_slice(&entry.dos_time.to_le_bytes());
            hdr[14..16].copy_from_slice(&entry.dos_date.to_le_bytes());
            hdr[16..20].copy_from_slice(&entry.crc32.to_le_bytes());
            hdr[20..24].copy_from_slice(&cd_comp_32.to_le_bytes());
            hdr[24..28].copy_from_slice(&cd_uncomp_32.to_le_bytes());
            hdr[28..30].copy_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            hdr[30..32].copy_from_slice(&(cd_extra.len() as u16).to_le_bytes());
            // 32..34 file comment length = 0
            // 34..36 disk number start = 0
            // 36..38 internal file attributes = 0
            hdr[38..42].copy_from_slice(&entry.metadata.to_zip_external_attributes().to_le_bytes());
            hdr[42..46].copy_from_slice(&cd_offset_32.to_le_bytes());

            self.writer.write_all(&hdr)?;
            self.writer.write_all(name_bytes)?;
            self.writer.write_all(&cd_extra)?;
        }

        let cd_size = self.writer.bytes_written() - cd_offset;
        let entry_count = self.entries.len() as u64;

        let need_zip64_eocd = self.config.force_zip64_eocd
            || any_entry_zip64
            || entry_count >= 0xFFFF
            || cd_size >= 0xFFFF_FFFF
            || cd_offset >= 0xFFFF_FFFF;

        if need_zip64_eocd {
            let zip64_eocd_offset = self.writer.bytes_written();
            let version_made_by = (VERSION_MADE_BY_HOST << 8) | VERSION_ZIP64;

            // ZIP64 End of Central Directory Record (56 bytes)
            let mut z64_eocd = [0u8; 56];
            z64_eocd[0..4].copy_from_slice(&SIG_ZIP64_EOCD.to_le_bytes());
            z64_eocd[4..12].copy_from_slice(&44u64.to_le_bytes());
            z64_eocd[12..14].copy_from_slice(&version_made_by.to_le_bytes());
            z64_eocd[14..16].copy_from_slice(&VERSION_ZIP64.to_le_bytes());
            // 16..20 disk number = 0
            // 20..24 disk with CD = 0
            z64_eocd[24..32].copy_from_slice(&entry_count.to_le_bytes());
            z64_eocd[32..40].copy_from_slice(&entry_count.to_le_bytes());
            z64_eocd[40..48].copy_from_slice(&cd_size.to_le_bytes());
            z64_eocd[48..56].copy_from_slice(&cd_offset.to_le_bytes());
            self.writer.write_all(&z64_eocd)?;

            // ZIP64 End of Central Directory Locator (20 bytes)
            let mut locator = [0u8; 20];
            locator[0..4].copy_from_slice(&SIG_ZIP64_EOCD_LOCATOR.to_le_bytes());
            // 4..8 disk with zip64 EOCD = 0
            locator[8..16].copy_from_slice(&zip64_eocd_offset.to_le_bytes());
            locator[16..20].copy_from_slice(&1u32.to_le_bytes());
            self.writer.write_all(&locator)?;
        }

        // Standard End of Central Directory Record (22 bytes)
        let eocd_entries = entry_count.min(0xFFFF) as u16;
        let eocd_cd_size = cd_size.min(0xFFFF_FFFF) as u32;
        let eocd_cd_offset = cd_offset.min(0xFFFF_FFFF) as u32;

        let mut eocd = [0u8; 22];
        eocd[0..4].copy_from_slice(&SIG_EOCD.to_le_bytes());
        // 4..8 disk numbers = 0
        eocd[8..10].copy_from_slice(&eocd_entries.to_le_bytes());
        eocd[10..12].copy_from_slice(&eocd_entries.to_le_bytes());
        eocd[12..16].copy_from_slice(&eocd_cd_size.to_le_bytes());
        eocd[16..20].copy_from_slice(&eocd_cd_offset.to_le_bytes());
        // 20..22 comment len = 0
        self.writer.write_all(&eocd)?;
        self.writer.flush()?;

        let summary = Zip64Summary {
            file_count: self.file_count,
            dir_count: self.dir_count,
            original_bytes: self.original_bytes,
            compressed_payload_bytes: self.compressed_payload_bytes,
            total_archive_bytes: self.writer.bytes_written(),
            used_zip64_eocd: need_zip64_eocd,
        };

        Ok((self.writer.into_inner(), summary))
    }
}

#[allow(clippy::too_many_arguments)]
fn write_local_file_header<W: Write>(
    writer: &mut W,
    version_needed: u16,
    flags: u16,
    method: CompressionMethod,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    compressed_size: u32,
    uncompressed_size: u32,
    name_bytes: &[u8],
    extra: &[u8],
) -> io::Result<()> {
    let mut hdr = [0u8; 30];
    hdr[0..4].copy_from_slice(&SIG_LOCAL_FILE_HEADER.to_le_bytes());
    hdr[4..6].copy_from_slice(&version_needed.to_le_bytes());
    hdr[6..8].copy_from_slice(&flags.to_le_bytes());
    hdr[8..10].copy_from_slice(&method.as_u16().to_le_bytes());
    hdr[10..12].copy_from_slice(&dos_time.to_le_bytes());
    hdr[12..14].copy_from_slice(&dos_date.to_le_bytes());
    hdr[14..18].copy_from_slice(&crc32.to_le_bytes());
    hdr[18..22].copy_from_slice(&compressed_size.to_le_bytes());
    hdr[22..26].copy_from_slice(&uncompressed_size.to_le_bytes());
    hdr[26..28].copy_from_slice(&(name_bytes.len() as u16).to_le_bytes());
    hdr[28..30].copy_from_slice(&(extra.len() as u16).to_le_bytes());

    writer.write_all(&hdr)?;
    writer.write_all(name_bytes)?;
    writer.write_all(extra)?;
    Ok(())
}

/// Normalize and validate an archive entry path (forward slashes only, no Zip Slip segments,
/// no Windows drive letters/UNC prefixes/ADS streams, and no reserved Windows device names).
pub fn normalize_archive_path(raw: &str, is_dir: bool) -> Result<String> {
    if raw.contains('\0') {
        return Err(ArchiveError::InvalidEntryPath(
            raw.to_string(),
            "NUL byte is forbidden".into(),
        ));
    }
    if raw.starts_with(r"\\") || raw.starts_with("//") {
        return Err(ArchiveError::InvalidEntryPath(
            raw.to_string(),
            "UNC/network paths are forbidden".into(),
        ));
    }
    let replaced = raw.replace('\\', "/");
    let trimmed = replaced.trim_start_matches('/').trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(ArchiveError::InvalidEntryPath(
            raw.to_string(),
            "entry path is empty".into(),
        ));
    }

    let mut clean_parts = Vec::new();
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(ArchiveError::InvalidEntryPath(
                raw.to_string(),
                "parent traversal ('..') is forbidden".into(),
            ));
        }
        if part.contains(':') {
            return Err(ArchiveError::InvalidEntryPath(
                raw.to_string(),
                "colon (drive letter or alternate data stream) is forbidden".into(),
            ));
        }
        if is_windows_reserved_device_name(part) {
            return Err(ArchiveError::InvalidEntryPath(
                raw.to_string(),
                format!("Windows reserved device name '{part}' is forbidden"),
            ));
        }
        clean_parts.push(part);
    }

    if clean_parts.is_empty() {
        return Err(ArchiveError::InvalidEntryPath(
            raw.to_string(),
            "entry path has no valid components".into(),
        ));
    }

    let mut result = clean_parts.join("/");
    if is_dir {
        result.push('/');
    }
    if result.len() > u16::MAX as usize {
        return Err(ArchiveError::InvalidEntryPath(
            result,
            "path exceeds ZIP 65535-byte name limit".into(),
        ));
    }
    Ok(result)
}

fn is_windows_reserved_device_name(component: &str) -> bool {
    let trimmed = component.trim_end_matches([' ', '.']);
    let stem = trimmed
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_archive_path_blocks_zip_slip_and_windows_hazards() {
        assert_eq!(
            normalize_archive_path(r"Tài liệu\năm 2026\report.pdf", false).unwrap(),
            "Tài liệu/năm 2026/report.pdf"
        );
        assert_eq!(
            normalize_archive_path("folder/.gitignore", false).unwrap(),
            "folder/.gitignore"
        );
        for bad in [
            "../evil.txt",
            "a/../../evil.txt",
            r"a\..\evil.txt",
            r"C:\Windows\System32\cmd.exe",
            "C:relative.txt",
            r"\\server\share\file.txt",
            "//server/share/file.txt",
            "notes.txt:Zone.Identifier",
            "CON",
            "nul.txt",
            "dir/COM1.log",
            "dir/LPT9",
            "dir/aux .txt",
            "bad\0name.txt",
        ] {
            assert!(
                normalize_archive_path(bad, false).is_err(),
                "expected '{bad}' to be rejected"
            );
        }
    }
}
