use flate2::read::DeflateDecoder;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::crypto::{SegmentCrypto, AES_GCM_TAG_LEN};
use crate::error::{ArchiveError, Result};
use crate::manifest::{to_hex_lower, ArchiveManifest};
use crate::ntfs::{
    decode_ntfs_extra_field, is_symlink_or_reparse_point, restore_entry_metadata, to_extended_path,
    EntryMetadata, NtfsTimestamps, WIN32_ATTR_DIRECTORY,
};
use crate::zip64::{
    normalize_archive_path, EXTRA_ID_ZIP64, SIG_CENTRAL_DIR_HEADER, SIG_EOCD,
    SIG_LOCAL_FILE_HEADER, SIG_ZIP64_EOCD, SIG_ZIP64_EOCD_LOCATOR,
};

const COPY_BUF_SIZE: usize = 64 * 1024;
const MAX_EOCD_SEARCH: u64 = 65_557; // 22-byte EOCD + 65,535-byte max comment

/// Metadata parsed from a ZIP64 Central Directory Header.
#[derive(Debug, Clone)]
pub struct ParsedEntry {
    pub name: String,
    pub is_dir: bool,
    pub compression_method: u16,
    pub crc32: u32,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub local_header_offset: u64,
    pub ntfs_timestamps: Option<NtfsTimestamps>,
    pub external_file_attributes: u32,
    pub version_made_by_host: u8,
}

impl ParsedEntry {
    pub fn to_entry_metadata(&self) -> EntryMetadata {
        let win32_attrs = self.external_file_attributes & 0xFFFF;
        let unix_mode = if self.version_made_by_host == 3 {
            Some(self.external_file_attributes >> 16)
        } else {
            None
        };
        EntryMetadata {
            timestamps: self.ntfs_timestamps.unwrap_or_default(),
            win32_attributes: if self.is_dir {
                win32_attrs | WIN32_ATTR_DIRECTORY
            } else {
                win32_attrs
            },
            unix_mode,
            is_dir: self.is_dir,
        }
    }
}

/// Verification report for a ZIP64 archive (single file or segmented).
#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub total_entries: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub ntfs_metadata_entries: u64,
    pub total_uncompressed_bytes: u64,
    pub total_compressed_bytes: u64,
    pub used_zip64_eocd: bool,
}

/// Extraction report returned by [`extract_zip64_reader`].
#[derive(Debug, Clone)]
pub struct ExtractReport {
    pub files_extracted: u64,
    pub dirs_created: u64,
    pub metadata_restored: u64,
    pub total_bytes_written: u64,
}

/// Summary returned by [`join_segments_from_manifest`].
#[derive(Debug, Clone)]
pub struct JoinReport {
    pub segments_joined: usize,
    pub total_bytes: u64,
    pub sha256: String,
}

/// Virtual contiguous `Read + Seek` view across segmented `.zip.001..N` files.
///
/// Allows verifying and extracting a multi-gigabyte segmented archive directly without
/// needing extra disk space to concatenate it into a monolithic `.zip` first.
pub struct SegmentedReader {
    segments: Vec<SegmentSlice>,
    total_len: u64,
    pos: u64,
    open_index: Option<usize>,
    open_file: Option<File>,
    crypto: Option<SegmentCrypto>,
    decrypted_cache_index: Option<usize>,
    decrypted_cache: Vec<u8>,
}

struct SegmentSlice {
    index: u32,
    path: PathBuf,
    offset: u64,
    size: u64,
}

impl SegmentedReader {
    pub fn from_manifest(
        manifest_path: &Path,
        verify_hashes: bool,
    ) -> Result<(Self, ArchiveManifest)> {
        Self::from_manifest_with_passphrase(manifest_path, verify_hashes, None)
    }

    pub fn from_manifest_with_passphrase(
        manifest_path: &Path,
        verify_hashes: bool,
        passphrase: Option<&str>,
    ) -> Result<(Self, ArchiveManifest)> {
        let manifest = ArchiveManifest::load_from_file(manifest_path)?;
        let base_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));

        let crypto = match (&manifest.encryption, passphrase) {
            (Some(enc_meta), Some(pass)) => Some(SegmentCrypto::from_meta(pass, enc_meta)?),
            (Some(_), None) => {
                return Err(ArchiveError::Crypto(
                    "archive is AES-256-GCM encrypted; a passphrase is required".into(),
                ));
            }
            (None, _) => None,
        };

        let mut slices = Vec::with_capacity(manifest.segments.len());
        let mut expected_offset = 0u64;
        let mut total_hasher = if verify_hashes {
            Some(Sha256::new())
        } else {
            None
        };
        let mut hash_buf = if verify_hashes && crypto.is_none() {
            vec![0u8; 256 * 1024]
        } else {
            Vec::new()
        };

        for seg in &manifest.segments {
            let filename = seg.target.as_deref().ok_or_else(|| {
                ArchiveError::CorruptArchive(format!(
                    "segment {} in manifest has no file target",
                    seg.index
                ))
            })?;
            let seg_path = base_dir.join(filename);
            let ext_path = to_extended_path(&seg_path)?;
            if !ext_path.exists() {
                return Err(ArchiveError::MissingSegment(seg_path));
            }
            let meta = fs::metadata(&ext_path)?;
            let expected_disk_len = if crypto.is_some() {
                seg.size + AES_GCM_TAG_LEN as u64
            } else {
                seg.size
            };
            if meta.len() != expected_disk_len {
                return Err(ArchiveError::CorruptArchive(format!(
                    "segment '{}' size mismatch: expected {}, actual {}",
                    filename,
                    expected_disk_len,
                    meta.len()
                )));
            }
            if seg.offset != expected_offset {
                return Err(ArchiveError::CorruptArchive(format!(
                    "segment {} offset mismatch: expected {}, manifest has {}",
                    seg.index, expected_offset, seg.offset
                )));
            }

            if let Some(total_h) = total_hasher.as_mut() {
                if let Some(c) = crypto.as_ref() {
                    let ct = fs::read(&ext_path)?;
                    let pt = c.decrypt_segment(seg.index, &ct)?;
                    let actual_seg_sha = to_hex_lower(&Sha256::digest(&pt));
                    if actual_seg_sha != seg.sha256 {
                        return Err(ArchiveError::Sha256Mismatch {
                            target: filename.to_string(),
                            expected: seg.sha256.clone(),
                            actual: actual_seg_sha,
                        });
                    }
                    total_h.update(&pt);
                } else {
                    let mut f = File::open(&ext_path)?;
                    let mut seg_h = Sha256::new();
                    loop {
                        let n = f.read(&mut hash_buf)?;
                        if n == 0 {
                            break;
                        }
                        seg_h.update(&hash_buf[..n]);
                        total_h.update(&hash_buf[..n]);
                    }
                    let actual_seg_sha = to_hex_lower(&seg_h.finalize());
                    if actual_seg_sha != seg.sha256 {
                        return Err(ArchiveError::Sha256Mismatch {
                            target: filename.to_string(),
                            expected: seg.sha256.clone(),
                            actual: actual_seg_sha,
                        });
                    }
                }
            }

            slices.push(SegmentSlice {
                index: seg.index,
                path: ext_path,
                offset: seg.offset,
                size: seg.size,
            });
            expected_offset += seg.size;
        }

        if expected_offset != manifest.total_archive_bytes {
            return Err(ArchiveError::CorruptArchive(format!(
                "manifest total_archive_bytes ({}) != sum of segments ({})",
                manifest.total_archive_bytes, expected_offset
            )));
        }

        if let Some(total_h) = total_hasher {
            let actual_total = to_hex_lower(&total_h.finalize());
            if actual_total != manifest.total_archive_sha256 {
                return Err(ArchiveError::Sha256Mismatch {
                    target: manifest.archive_name.clone(),
                    expected: manifest.total_archive_sha256.clone(),
                    actual: actual_total,
                });
            }
        }

        let reader = Self {
            segments: slices,
            total_len: expected_offset,
            pos: 0,
            open_index: None,
            open_file: None,
            crypto,
            decrypted_cache_index: None,
            decrypted_cache: Vec::new(),
        };
        Ok((reader, manifest))
    }

    fn locate_segment(&self, pos: u64) -> Option<usize> {
        if pos >= self.total_len || self.segments.is_empty() {
            return None;
        }
        let idx = self.segments.partition_point(|s| s.offset + s.size <= pos);
        if idx < self.segments.len() {
            Some(idx)
        } else {
            None
        }
    }
}

impl Read for SegmentedReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.total_len {
            return Ok(0);
        }

        let Some(seg_idx) = self.locate_segment(self.pos) else {
            return Ok(0);
        };

        let seg_offset = self.segments[seg_idx].offset;
        let seg_size = self.segments[seg_idx].size;
        let local_offset = (self.pos - seg_offset) as usize;
        let remaining_in_seg = (seg_size as usize).saturating_sub(local_offset);
        let to_read = buf.len().min(remaining_in_seg);

        if let Some(crypto) = self.crypto.as_ref() {
            if self.decrypted_cache_index != Some(seg_idx) {
                let ct = fs::read(&self.segments[seg_idx].path)?;
                let pt = crypto
                    .decrypt_segment(self.segments[seg_idx].index, &ct)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
                self.decrypted_cache = pt;
                self.decrypted_cache_index = Some(seg_idx);
            }
            buf[..to_read]
                .copy_from_slice(&self.decrypted_cache[local_offset..local_offset + to_read]);
            self.pos += to_read as u64;
            return Ok(to_read);
        }

        if self.open_index != Some(seg_idx) {
            self.open_file = Some(File::open(&self.segments[seg_idx].path)?);
            self.open_index = Some(seg_idx);
        }

        let file = self.open_file.as_mut().expect("segment file opened");
        file.seek(SeekFrom::Start(local_offset as u64))?;
        let n = file.read(&mut buf[..to_read])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for SegmentedReader {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        let new_pos: i128 = match style {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(delta) => (self.total_len as i128) + (delta as i128),
            SeekFrom::Current(delta) => (self.pos as i128) + (delta as i128),
        };
        if new_pos < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid seek to negative position",
            ));
        }
        self.pos = new_pos as u64;
        Ok(self.pos)
    }
}

/// Concatenate and SHA-256 verify all segments referenced by a manifest into a monolithic `.zip`.
pub fn join_segments_from_manifest(manifest_path: &Path, output_zip: &Path) -> Result<JoinReport> {
    join_segments_from_manifest_with_passphrase(manifest_path, output_zip, None)
}

/// Concatenate, optionally decrypt (AES-256-GCM), and SHA-256 verify all segments into a `.zip`.
pub fn join_segments_from_manifest_with_passphrase(
    manifest_path: &Path,
    output_zip: &Path,
    passphrase: Option<&str>,
) -> Result<JoinReport> {
    let manifest = ArchiveManifest::load_from_file(manifest_path)?;
    let base_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    let crypto = match (&manifest.encryption, passphrase) {
        (Some(enc), Some(pass)) => Some(SegmentCrypto::from_meta(pass, enc)?),
        (Some(_), None) => {
            return Err(ArchiveError::Crypto(
                "archive is AES-256-GCM encrypted; a passphrase is required".into(),
            ));
        }
        (None, _) => None,
    };

    if let Some(parent) = output_zip.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let out_ext = to_extended_path(output_zip)?;
    let mut out_file = File::create(&out_ext)?;
    let mut total_hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total_bytes = 0u64;

    for seg in &manifest.segments {
        let filename = seg.target.as_deref().ok_or_else(|| {
            ArchiveError::CorruptArchive(format!("segment {} missing filename target", seg.index))
        })?;
        let seg_path = base_dir.join(filename);
        let seg_ext = to_extended_path(&seg_path)?;
        if !seg_ext.exists() {
            return Err(ArchiveError::MissingSegment(seg_path));
        }

        if let Some(c) = crypto.as_ref() {
            let ct = fs::read(&seg_ext)?;
            let pt = c.decrypt_segment(seg.index, &ct)?;
            if pt.len() as u64 != seg.size {
                return Err(ArchiveError::CorruptArchive(format!(
                    "decrypted segment '{}' size mismatch: expected {}, actual {}",
                    filename,
                    seg.size,
                    pt.len()
                )));
            }
            let actual_seg_sha = to_hex_lower(&Sha256::digest(&pt));
            if actual_seg_sha != seg.sha256 {
                return Err(ArchiveError::Sha256Mismatch {
                    target: filename.to_string(),
                    expected: seg.sha256.clone(),
                    actual: actual_seg_sha,
                });
            }
            total_hasher.update(&pt);
            out_file.write_all(&pt)?;
            total_bytes += pt.len() as u64;
        } else {
            let mut in_file = File::open(&seg_ext)?;
            let mut seg_hasher = Sha256::new();
            let mut seg_bytes = 0u64;
            loop {
                let n = in_file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                seg_hasher.update(&buf[..n]);
                total_hasher.update(&buf[..n]);
                out_file.write_all(&buf[..n])?;
                seg_bytes += n as u64;
            }

            if seg_bytes != seg.size {
                return Err(ArchiveError::CorruptArchive(format!(
                    "segment '{}' size mismatch: expected {}, actual {}",
                    filename, seg.size, seg_bytes
                )));
            }

            let actual_seg_sha = to_hex_lower(&seg_hasher.finalize());
            if actual_seg_sha != seg.sha256 {
                return Err(ArchiveError::Sha256Mismatch {
                    target: filename.to_string(),
                    expected: seg.sha256.clone(),
                    actual: actual_seg_sha,
                });
            }
            total_bytes += seg_bytes;
        }
    }

    out_file.flush()?;
    let actual_total_sha = to_hex_lower(&total_hasher.finalize());
    if actual_total_sha != manifest.total_archive_sha256 {
        return Err(ArchiveError::Sha256Mismatch {
            target: output_zip.display().to_string(),
            expected: manifest.total_archive_sha256,
            actual: actual_total_sha,
        });
    }

    Ok(JoinReport {
        segments_joined: manifest.segments.len(),
        total_bytes,
        sha256: actual_total_sha,
    })
}

/// Parse the ZIP64 Central Directory from any `Read + Seek` source.
pub fn parse_central_directory<R: Read + Seek>(reader: &mut R) -> Result<(Vec<ParsedEntry>, bool)> {
    let total_len = reader.seek(SeekFrom::End(0))?;
    if total_len < 22 {
        return Err(ArchiveError::CorruptArchive(
            "archive is smaller than 22-byte EOCD".into(),
        ));
    }

    let search_len = total_len.min(MAX_EOCD_SEARCH) as usize;
    let search_start = total_len - search_len as u64;
    reader.seek(SeekFrom::Start(search_start))?;
    let mut tail = vec![0u8; search_len];
    reader.read_exact(&mut tail)?;

    // Scan backwards for EOCD signature PK\x05\x06 with matching comment length.
    let mut eocd_rel = None;
    for i in (0..=tail.len() - 22).rev() {
        let sig = u32::from_le_bytes(tail[i..i + 4].try_into().unwrap());
        if sig == SIG_EOCD {
            let comment_len = u16::from_le_bytes(tail[i + 20..i + 22].try_into().unwrap()) as usize;
            if i + 22 + comment_len == tail.len() {
                eocd_rel = Some(i);
                break;
            }
        }
    }

    let eocd_pos_rel = eocd_rel.ok_or_else(|| {
        ArchiveError::CorruptArchive("End of Central Directory record not found".into())
    })?;
    let eocd_offset = search_start + eocd_pos_rel as u64;
    let eocd = &tail[eocd_pos_rel..eocd_pos_rel + 22];

    let mut total_entries = u16::from_le_bytes(eocd[10..12].try_into().unwrap()) as u64;
    let mut cd_size = u32::from_le_bytes(eocd[12..16].try_into().unwrap()) as u64;
    let mut cd_offset = u32::from_le_bytes(eocd[16..20].try_into().unwrap()) as u64;
    let mut used_zip64_eocd = false;

    // Check for ZIP64 EOCD Locator immediately preceding EOCD (20 bytes before eocd_offset).
    if eocd_offset >= 20 {
        let locator_offset = eocd_offset - 20;
        reader.seek(SeekFrom::Start(locator_offset))?;
        let mut loc = [0u8; 20];
        reader.read_exact(&mut loc)?;
        if u32::from_le_bytes(loc[0..4].try_into().unwrap()) == SIG_ZIP64_EOCD_LOCATOR {
            let z64_eocd_offset = u64::from_le_bytes(loc[8..16].try_into().unwrap());
            reader.seek(SeekFrom::Start(z64_eocd_offset))?;
            let mut z64 = [0u8; 56];
            reader.read_exact(&mut z64)?;
            if u32::from_le_bytes(z64[0..4].try_into().unwrap()) != SIG_ZIP64_EOCD {
                return Err(ArchiveError::CorruptArchive(
                    "invalid ZIP64 EOCD signature".into(),
                ));
            }
            total_entries = u64::from_le_bytes(z64[32..40].try_into().unwrap());
            cd_size = u64::from_le_bytes(z64[40..48].try_into().unwrap());
            cd_offset = u64::from_le_bytes(z64[48..56].try_into().unwrap());
            used_zip64_eocd = true;
        }
    }

    if cd_offset + cd_size > total_len {
        return Err(ArchiveError::CorruptArchive(format!(
            "Central Directory ({cd_offset}..{}) exceeds archive length ({total_len})",
            cd_offset + cd_size
        )));
    }

    reader.seek(SeekFrom::Start(cd_offset))?;
    let mut cd_bytes = vec![0u8; cd_size as usize];
    reader.read_exact(&mut cd_bytes)?;

    let mut entries = Vec::with_capacity(total_entries.min(1_000_000) as usize);
    let mut pos = 0usize;

    for idx in 0..total_entries {
        if pos + 46 > cd_bytes.len() {
            return Err(ArchiveError::CorruptArchive(format!(
                "truncated Central Directory header at entry {idx}"
            )));
        }
        let h = &cd_bytes[pos..pos + 46];
        let sig = u32::from_le_bytes(h[0..4].try_into().unwrap());
        if sig != SIG_CENTRAL_DIR_HEADER {
            return Err(ArchiveError::CorruptArchive(format!(
                "unexpected CDH signature {sig:#010x} at entry {idx}"
            )));
        }

        let version_made_by = u16::from_le_bytes(h[4..6].try_into().unwrap());
        let version_made_by_host = (version_made_by >> 8) as u8;
        let method = u16::from_le_bytes(h[10..12].try_into().unwrap());
        let crc32 = u32::from_le_bytes(h[16..20].try_into().unwrap());
        let comp32 = u32::from_le_bytes(h[20..24].try_into().unwrap());
        let uncomp32 = u32::from_le_bytes(h[24..28].try_into().unwrap());
        let name_len = u16::from_le_bytes(h[28..30].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(h[30..32].try_into().unwrap()) as usize;
        let comment_len = u16::from_le_bytes(h[32..34].try_into().unwrap()) as usize;
        let ext_attrs = u32::from_le_bytes(h[38..42].try_into().unwrap());
        let offset32 = u32::from_le_bytes(h[42..46].try_into().unwrap());

        pos += 46;
        if pos + name_len + extra_len + comment_len > cd_bytes.len() {
            return Err(ArchiveError::CorruptArchive(format!(
                "truncated CDH variable fields at entry {idx}"
            )));
        }

        let name = String::from_utf8_lossy(&cd_bytes[pos..pos + name_len]).into_owned();
        pos += name_len;
        let extra = &cd_bytes[pos..pos + extra_len];
        pos += extra_len + comment_len;

        let mut uncompressed_size = uncomp32 as u64;
        let mut compressed_size = comp32 as u64;
        let mut local_header_offset = offset32 as u64;

        if uncomp32 == 0xFFFF_FFFF || comp32 == 0xFFFF_FFFF || offset32 == 0xFFFF_FFFF {
            parse_zip64_extra(
                extra,
                uncomp32 == 0xFFFF_FFFF,
                comp32 == 0xFFFF_FFFF,
                offset32 == 0xFFFF_FFFF,
                &mut uncompressed_size,
                &mut compressed_size,
                &mut local_header_offset,
            )?;
        }

        let ntfs_timestamps = decode_ntfs_extra_field(extra);
        let is_dir = name.ends_with('/');

        entries.push(ParsedEntry {
            name,
            is_dir,
            compression_method: method,
            crc32,
            compressed_size,
            uncompressed_size,
            local_header_offset,
            ntfs_timestamps,
            external_file_attributes: ext_attrs,
            version_made_by_host,
        });
    }

    Ok((entries, used_zip64_eocd))
}

fn parse_zip64_extra(
    extra: &[u8],
    need_uncomp: bool,
    need_comp: bool,
    need_offset: bool,
    uncomp: &mut u64,
    comp: &mut u64,
    offset: &mut u64,
) -> Result<()> {
    let mut pos = 0usize;
    while pos + 4 <= extra.len() {
        let id = u16::from_le_bytes([extra[pos], extra[pos + 1]]);
        let size = u16::from_le_bytes([extra[pos + 2], extra[pos + 3]]) as usize;
        pos += 4;
        if pos + size > extra.len() {
            break;
        }
        if id == EXTRA_ID_ZIP64 {
            let payload = &extra[pos..pos + size];
            let mut cur = 0usize;
            if need_uncomp {
                if cur + 8 > payload.len() {
                    return Err(ArchiveError::CorruptArchive(
                        "ZIP64 extra missing uncompressed_size".into(),
                    ));
                }
                *uncomp = u64::from_le_bytes(payload[cur..cur + 8].try_into().unwrap());
                cur += 8;
            }
            if need_comp {
                if cur + 8 > payload.len() {
                    return Err(ArchiveError::CorruptArchive(
                        "ZIP64 extra missing compressed_size".into(),
                    ));
                }
                *comp = u64::from_le_bytes(payload[cur..cur + 8].try_into().unwrap());
                cur += 8;
            }
            if need_offset {
                if cur + 8 > payload.len() {
                    return Err(ArchiveError::CorruptArchive(
                        "ZIP64 extra missing local_header_offset".into(),
                    ));
                }
                *offset = u64::from_le_bytes(payload[cur..cur + 8].try_into().unwrap());
            }
            return Ok(());
        }
        pos += size;
    }

    Err(ArchiveError::CorruptArchive(
        "CDH entry has 0xFFFFFFFF sentinel without ZIP64 extra field (0x0001)".into(),
    ))
}

fn seek_to_entry_data<R: Read + Seek>(reader: &mut R, entry: &ParsedEntry) -> Result<()> {
    reader.seek(SeekFrom::Start(entry.local_header_offset))?;
    let mut lfh = [0u8; 30];
    reader.read_exact(&mut lfh)?;
    let sig = u32::from_le_bytes(lfh[0..4].try_into().unwrap());
    if sig != SIG_LOCAL_FILE_HEADER {
        return Err(ArchiveError::CorruptArchive(format!(
            "bad Local File Header signature {sig:#010x} for '{}'",
            entry.name
        )));
    }
    let name_len = u16::from_le_bytes(lfh[26..28].try_into().unwrap()) as u64;
    let extra_len = u16::from_le_bytes(lfh[28..30].try_into().unwrap()) as u64;
    reader.seek(SeekFrom::Current((name_len + extra_len) as i64))?;
    Ok(())
}

/// Verify ZIP64 Central Directory structure, NTFS extra fields, and every entry's CRC-32.
pub fn verify_zip64_reader<R: Read + Seek>(reader: &mut R) -> Result<VerifyReport> {
    let (entries, used_zip64_eocd) = parse_central_directory(reader)?;
    let mut buf = vec![0u8; COPY_BUF_SIZE];

    let mut file_count = 0u64;
    let mut dir_count = 0u64;
    let mut ntfs_metadata_entries = 0u64;
    let mut total_uncompressed_bytes = 0u64;
    let mut total_compressed_bytes = 0u64;

    for entry in &entries {
        if entry.ntfs_timestamps.is_some() {
            ntfs_metadata_entries += 1;
        }
        seek_to_entry_data(reader, entry)?;

        if entry.is_dir {
            dir_count += 1;
            continue;
        }

        let (actual_crc, actual_len) = stream_decode_entry(reader, entry, &mut buf, io::sink())?;

        if actual_crc != entry.crc32 {
            return Err(ArchiveError::CrcMismatch {
                entry: entry.name.clone(),
                expected: entry.crc32,
                actual: actual_crc,
            });
        }
        if actual_len != entry.uncompressed_size {
            return Err(ArchiveError::CorruptArchive(format!(
                "size mismatch for '{}': expected {}, actual {}",
                entry.name, entry.uncompressed_size, actual_len
            )));
        }

        file_count += 1;
        total_uncompressed_bytes += actual_len;
        total_compressed_bytes += entry.compressed_size;
    }

    Ok(VerifyReport {
        total_entries: entries.len() as u64,
        file_count,
        dir_count,
        ntfs_metadata_entries,
        total_uncompressed_bytes,
        total_compressed_bytes,
        used_zip64_eocd,
    })
}

/// Extract a ZIP64 archive (monolithic or segmented) while verifying CRC-32 and restoring
/// full Windows NTFS `CreationTime`, `LastAccessTime`, `LastWriteTime`, Win32 attributes,
/// empty directories, and long paths (`\\?\`).
pub fn extract_zip64_reader<R: Read + Seek>(
    reader: &mut R,
    output_dir: &Path,
) -> Result<ExtractReport> {
    fs::create_dir_all(output_dir)?;
    let (entries, _) = parse_central_directory(reader)?;
    let mut buf = vec![0u8; COPY_BUF_SIZE];

    let mut files_extracted = 0u64;
    let mut dirs_created = 0u64;
    let mut metadata_restored = 0u64;
    let mut total_bytes_written = 0u64;

    // Defer directory metadata restoration until AFTER all files are extracted,
    // applied deepest-first so creating children never overwrites parent directory mtime.
    let mut dir_metadata_queue: Vec<(usize, PathBuf, EntryMetadata)> = Vec::new();
    let root_ext = to_extended_path(output_dir)?;

    for entry in &entries {
        if entry.name.starts_with('/') || entry.name.starts_with('\\') {
            return Err(ArchiveError::InvalidEntryPath(
                entry.name.clone(),
                "absolute or rooted path is forbidden during extraction".into(),
            ));
        }
        let safe_rel = normalize_archive_path(&entry.name, entry.is_dir)?;
        let rel_no_slash = safe_rel.trim_end_matches('/');
        let mut target_path = output_dir.to_path_buf();
        let mut depth = 0usize;
        for comp in rel_no_slash.split('/') {
            target_path.push(comp);
            depth += 1;
            let comp_ext = to_extended_path(&target_path)?;
            if !comp_ext.starts_with(&root_ext) {
                return Err(ArchiveError::InvalidEntryPath(
                    entry.name.clone(),
                    "extraction path escaped target directory".into(),
                ));
            }
            if let Ok(existing_meta) = fs::symlink_metadata(&comp_ext) {
                if is_symlink_or_reparse_point(&existing_meta) {
                    return Err(ArchiveError::InvalidEntryPath(
                        entry.name.clone(),
                        "refusing to traverse or overwrite symlink / NTFS reparse point".into(),
                    ));
                }
            }
        }
        let target_ext = to_extended_path(&target_path)?;

        if entry.is_dir {
            fs::create_dir_all(&target_ext)?;
            dirs_created += 1;
            if entry.ntfs_timestamps.is_some() {
                dir_metadata_queue.push((depth, target_path, entry.to_entry_metadata()));
            }
            continue;
        }

        if let Some(parent) = target_ext.parent() {
            fs::create_dir_all(parent)?;
        }

        seek_to_entry_data(reader, entry)?;
        {
            let out_file = File::create(&target_ext)?;
            let (actual_crc, actual_len) = stream_decode_entry(reader, entry, &mut buf, out_file)?;
            if actual_crc != entry.crc32 {
                return Err(ArchiveError::CrcMismatch {
                    entry: entry.name.clone(),
                    expected: entry.crc32,
                    actual: actual_crc,
                });
            }
            if actual_len != entry.uncompressed_size {
                return Err(ArchiveError::CorruptArchive(format!(
                    "size mismatch for '{}': expected {}, actual {}",
                    entry.name, entry.uncompressed_size, actual_len
                )));
            }
            total_bytes_written += actual_len;
        } // File handle closed before restoring timestamps & read-only attributes.

        if entry.ntfs_timestamps.is_some() {
            restore_entry_metadata(&target_path, &entry.to_entry_metadata())?;
            metadata_restored += 1;
        }
        files_extracted += 1;
    }

    // Restore directory timestamps & attributes bottom-up (deepest first).
    dir_metadata_queue.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, dir_path, meta) in dir_metadata_queue {
        restore_entry_metadata(&dir_path, &meta)?;
        metadata_restored += 1;
    }

    Ok(ExtractReport {
        files_extracted,
        dirs_created,
        metadata_restored,
        total_bytes_written,
    })
}

fn stream_decode_entry<R: Read, W: Write>(
    reader: &mut R,
    entry: &ParsedEntry,
    buf: &mut [u8],
    mut out: W,
) -> Result<(u32, u64)> {
    let mut crc_hasher = crc32fast::Hasher::new();
    let mut total_uncomp = 0u64;

    match entry.compression_method {
        0 => {
            let mut limited = reader.take(entry.compressed_size);
            loop {
                let n = limited.read(buf)?;
                if n == 0 {
                    break;
                }
                crc_hasher.update(&buf[..n]);
                out.write_all(&buf[..n])?;
                total_uncomp += n as u64;
            }
        }
        8 => {
            let limited = reader.take(entry.compressed_size);
            let mut decoder = DeflateDecoder::new(limited);
            loop {
                let n = decoder.read(buf)?;
                if n == 0 {
                    break;
                }
                crc_hasher.update(&buf[..n]);
                out.write_all(&buf[..n])?;
                total_uncomp += n as u64;
            }
        }
        other => {
            return Err(ArchiveError::UnsupportedCompression {
                entry: entry.name.clone(),
                method: other,
            });
        }
    }

    out.flush()?;
    Ok((crc_hasher.finalize(), total_uncomp))
}
