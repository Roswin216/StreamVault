pub mod codec;
pub mod crypto;
pub mod error;
pub mod extract;
pub mod manifest;
pub mod ntfs;
pub mod pingpong;
pub mod zip64;

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use codec::SmartCodec;
use crypto::SegmentCrypto;
use error::{ArchiveError, Result};
use manifest::{ArchiveEntrySummary, ArchiveManifest, MANIFEST_FORMAT_VERSION};
use ntfs::{is_symlink_or_reparse_point, read_entry_metadata, to_extended_path};
use pingpong::{EncryptingSegmentSink, PingPongWriter, SegmentSink};
use zip64::{StreamingZip64Writer, Zip64Config};

/// Default segment buffer size: 512 MiB (2x RAM = 1 GiB peak; safely below Telegram 2 GiB cap).
pub const DEFAULT_SEGMENT_SIZE: usize = 512 * 1024 * 1024;

/// Options controlling [`pack_directory_to_sink`].
#[derive(Debug, Clone)]
pub struct PackOptions {
    /// Fixed RAM segment size in bytes (Ping-Pong allocates exactly `2 * segment_size`).
    pub segment_size: usize,
    /// Smart codec policy and Deflate compression level.
    pub codec: SmartCodec,
    /// Prefix all archive entries with the source directory's own folder name (recommended).
    pub include_root_dir: bool,
    /// Follow symlinks / NTFS junctions (default `false` to avoid infinite loops).
    pub follow_symlinks: bool,
    /// Skip locked/unreadable files instead of aborting the entire backup stream.
    pub skip_unreadable: bool,
    /// Force ZIP64 64-bit Data Descriptors even for small files (useful for testing).
    pub force_zip64_dd: bool,
    /// Force ZIP64 EOCD even for small archives (useful for testing).
    pub force_zip64_eocd: bool,
    /// Optional passphrase to enable AES-256-GCM end-to-end encryption per segment.
    pub encryption_passphrase: Option<String>,
    /// Optional pre-generated encryption salt & nonce prefix (used when resuming an encrypted
    /// backup checkpoint so newly uploaded segments share the exact same key & nonce stream).
    pub encryption_meta_override: Option<crypto::ArchiveEncryptionMeta>,
    /// Optional cancellation flag checked continuously during traversal.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Collect per-entry summaries for catalog search indexing (capped at `max_indexed_entries`).
    pub max_indexed_entries: usize,
}

impl Default for PackOptions {
    fn default() -> Self {
        Self {
            segment_size: DEFAULT_SEGMENT_SIZE,
            codec: SmartCodec::default(),
            include_root_dir: true,
            follow_symlinks: false,
            skip_unreadable: true,
            force_zip64_dd: false,
            force_zip64_eocd: false,
            encryption_passphrase: None,
            encryption_meta_override: None,
            cancel: None,
            max_indexed_entries: 100_000,
        }
    }
}

/// Real-time progress snapshot emitted during [`pack_directory_to_sink`].
#[derive(Debug, Clone)]
pub struct PackProgress<'a> {
    pub current_entry: &'a str,
    pub files_packed: u64,
    pub dirs_packed: u64,
    pub original_bytes_read: u64,
    pub archive_bytes_emitted: u64,
}

/// Final result returned by [`pack_directory_to_sink`].
#[derive(Debug, Clone)]
pub struct PackResult {
    pub manifest: ArchiveManifest,
    pub skipped: Vec<(PathBuf, String)>,
    pub entries: Vec<ArchiveEntrySummary>,
}

/// Stream-pack a local directory (supporting Windows `\\?\` long paths, empty directories,
/// Unicode filenames, full NTFS `CreationTime`/`LastAccessTime`/`LastWriteTime` metadata,
/// and optional AES-256-GCM segment E2EE) through a zero-disk Ping-Pong RAM buffer into any [`SegmentSink`].
pub fn pack_directory_to_sink<S, F>(
    source_dir: &Path,
    archive_name: &str,
    options: PackOptions,
    sink: S,
    on_progress: Option<F>,
) -> Result<PackResult>
where
    S: SegmentSink,
    F: FnMut(PackProgress<'_>),
{
    let src_ext = to_extended_path(source_dir)?;
    let root_meta = fs::symlink_metadata(&src_ext)?;
    if !root_meta.is_dir() {
        return Err(ArchiveError::InvalidConfig(format!(
            "source '{}' is not a directory",
            source_dir.display()
        )));
    }
    pack_sources_to_sink(&[source_dir], archive_name, options, sink, on_progress)
}

/// Stream-pack one or more local directories and/or files into a single segmented ZIP64 archive
/// through the zero-disk Ping-Pong RAM buffer into any [`SegmentSink`].
pub fn pack_sources_to_sink<S, F>(
    sources: &[&Path],
    archive_name: &str,
    options: PackOptions,
    sink: S,
    mut on_progress: Option<F>,
) -> Result<PackResult>
where
    S: SegmentSink,
    F: FnMut(PackProgress<'_>),
{
    if sources.is_empty() {
        return Err(ArchiveError::InvalidConfig(
            "at least one source path is required".into(),
        ));
    }

    let (ping_pong, encryption_meta) = if let Some(pass) = options.encryption_passphrase.as_deref()
    {
        if !pass.is_empty() {
            let crypto = if let Some(ref saved_meta) = options.encryption_meta_override {
                SegmentCrypto::from_meta(pass, saved_meta)?
            } else {
                SegmentCrypto::generate(pass)?
            };
            let meta = crypto.meta().clone();
            let enc_sink = EncryptingSegmentSink::new(sink, crypto);
            (
                PingPongWriter::new(options.segment_size, enc_sink)?,
                Some(meta),
            )
        } else {
            (PingPongWriter::new(options.segment_size, sink)?, None)
        }
    } else {
        (PingPongWriter::new(options.segment_size, sink)?, None)
    };

    let zip_config = Zip64Config {
        codec: options.codec,
        force_zip64_dd: options.force_zip64_dd,
        force_zip64_eocd: options.force_zip64_eocd,
    };
    let mut zip_writer = StreamingZip64Writer::new(ping_pong, zip_config);

    let mut state = WalkState {
        files_packed: 0,
        dirs_packed: 0,
        original_bytes_read: 0,
        skipped: Vec::new(),
        entries: Vec::new(),
        max_indexed_entries: options.max_indexed_entries,
        follow_symlinks: options.follow_symlinks,
        skip_unreadable: options.skip_unreadable,
        cancel: options.cancel,
    };

    let pack_cancel = state.cancel.clone();
    let multi_source = sources.len() > 1;
    let mut used_root_names: HashSet<String> = HashSet::new();

    let walk_res: Result<()> = (|| {
        for source_path in sources {
            if state.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            let source_ext = to_extended_path(source_path)?;
            let root_meta = fs::symlink_metadata(&source_ext)?;

            if root_meta.is_dir() {
                let root_prefix = if options.include_root_dir || multi_source {
                    let raw_name = source_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(archive_name);
                    let folder_name = deduplicate_entry_name(raw_name, &mut used_root_names);
                    let root_entry_meta = read_entry_metadata(&root_meta);
                    zip_writer.add_directory(&folder_name, root_entry_meta)?;
                    state.dirs_packed += 1;
                    state.record_entry(ArchiveEntrySummary {
                        path: format!("{folder_name}/"),
                        is_dir: true,
                        size: 0,
                        compressed_size: 0,
                        mtime: root_entry_meta.timestamps.mtime,
                        ctime: root_entry_meta.timestamps.ctime,
                    });
                    folder_name
                } else {
                    String::new()
                };

                walk_and_pack(
                    &source_ext,
                    &root_prefix,
                    &mut zip_writer,
                    &mut state,
                    &mut on_progress,
                )?;
            } else if root_meta.is_file() {
                let raw_name = source_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("file.bin");
                let file_name = deduplicate_entry_name(raw_name, &mut used_root_names);
                pack_single_file(
                    &source_ext,
                    &file_name,
                    &root_meta,
                    &mut zip_writer,
                    &mut state,
                    &mut on_progress,
                )?;
            }
        }
        Ok(())
    })();
    if let Err(err) = walk_res {
        return Err(normalize_cancel_error(err, &pack_cancel));
    }

    let (ping_pong_writer, zip_summary) = zip_writer
        .finish()
        .map_err(|err| normalize_cancel_error(err, &pack_cancel))?;
    let pp_summary = ping_pong_writer
        .finish()
        .map_err(|err| normalize_cancel_error(err, &pack_cancel))?;

    debug_assert_eq!(zip_summary.total_archive_bytes, pp_summary.total_bytes);

    let manifest = ArchiveManifest {
        format_version: MANIFEST_FORMAT_VERSION,
        archive_name: archive_name.to_string(),
        segment_size_limit: options.segment_size,
        total_archive_bytes: pp_summary.total_bytes,
        total_archive_sha256: pp_summary.total_sha256,
        file_count: zip_summary.file_count,
        dir_count: zip_summary.dir_count,
        skipped_count: state.skipped.len() as u64,
        original_bytes: zip_summary.original_bytes,
        compressed_payload_bytes: zip_summary.compressed_payload_bytes,
        encryption: encryption_meta,
        segments: pp_summary.segments,
    };

    Ok(PackResult {
        manifest,
        skipped: state.skipped,
        entries: state.entries,
    })
}

fn normalize_cancel_error(err: ArchiveError, cancel: &Option<Arc<AtomicBool>>) -> ArchiveError {
    if matches!(err, ArchiveError::Cancelled)
        || cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    {
        return ArchiveError::Cancelled;
    }
    if let ArchiveError::Io(ref io_err) = err {
        if io_err.kind() == std::io::ErrorKind::Interrupted
            && io_err
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<ArchiveError>())
                .is_some_and(|e| matches!(e, ArchiveError::Cancelled))
        {
            return ArchiveError::Cancelled;
        }
    }
    err
}

fn deduplicate_entry_name(raw: &str, used: &mut HashSet<String>) -> String {
    if used.insert(raw.to_string()) {
        return raw.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{raw} ({n})");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

struct WalkState {
    files_packed: u64,
    dirs_packed: u64,
    original_bytes_read: u64,
    skipped: Vec<(PathBuf, String)>,
    entries: Vec<ArchiveEntrySummary>,
    max_indexed_entries: usize,
    follow_symlinks: bool,
    skip_unreadable: bool,
    cancel: Option<Arc<AtomicBool>>,
}

impl WalkState {
    fn is_cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
    }

    fn record_entry(&mut self, entry: ArchiveEntrySummary) {
        if self.entries.len() < self.max_indexed_entries {
            self.entries.push(entry);
        }
    }
}

fn walk_and_pack<W, F>(
    dir_path: &Path,
    archive_prefix: &str,
    zip_writer: &mut StreamingZip64Writer<W>,
    state: &mut WalkState,
    on_progress: &mut Option<F>,
) -> Result<()>
where
    W: Write,
    F: FnMut(PackProgress<'_>),
{
    if state.is_cancelled() {
        return Err(ArchiveError::Cancelled);
    }

    let read_dir = match fs::read_dir(dir_path) {
        Ok(rd) => rd,
        Err(err) if state.skip_unreadable => {
            state
                .skipped
                .push((dir_path.to_path_buf(), format!("read_dir failed: {err}")));
            return Ok(());
        }
        Err(err) => return Err(ArchiveError::Io(err)),
    };

    // Collect and sort entries deterministically (directories & files sorted by name).
    let mut children: Vec<(String, PathBuf)> = Vec::new();
    for entry_res in read_dir {
        let entry = match entry_res {
            Ok(e) => e,
            Err(err) if state.skip_unreadable => {
                state
                    .skipped
                    .push((dir_path.to_path_buf(), format!("dir entry error: {err}")));
                continue;
            }
            Err(err) => return Err(ArchiveError::Io(err)),
        };
        let file_name = entry.file_name().to_string_lossy().into_owned();
        children.push((file_name, entry.path()));
    }
    children.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, child_path) in children {
        if state.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }

        let sym_meta = match fs::symlink_metadata(&child_path) {
            Ok(m) => m,
            Err(err) if state.skip_unreadable => {
                state
                    .skipped
                    .push((child_path, format!("metadata failed: {err}")));
                continue;
            }
            Err(err) => return Err(ArchiveError::Io(err)),
        };

        if !state.follow_symlinks && is_symlink_or_reparse_point(&sym_meta) {
            state.skipped.push((
                child_path,
                "skipped symlink / NTFS reparse point".to_string(),
            ));
            continue;
        }

        let meta = if state.follow_symlinks {
            match fs::metadata(&child_path) {
                Ok(m) => m,
                Err(err) if state.skip_unreadable => {
                    state
                        .skipped
                        .push((child_path, format!("follow metadata failed: {err}")));
                    continue;
                }
                Err(err) => return Err(ArchiveError::Io(err)),
            }
        } else {
            sym_meta
        };

        let archive_path = if archive_prefix.is_empty() {
            name.clone()
        } else {
            format!("{archive_prefix}/{name}")
        };

        if meta.is_dir() {
            let entry_meta = read_entry_metadata(&meta);
            zip_writer.add_directory(&archive_path, entry_meta)?;
            state.dirs_packed += 1;
            state.record_entry(ArchiveEntrySummary {
                path: format!("{archive_path}/"),
                is_dir: true,
                size: 0,
                compressed_size: 0,
                mtime: entry_meta.timestamps.mtime,
                ctime: entry_meta.timestamps.ctime,
            });

            if let Some(cb) = on_progress.as_mut() {
                cb(PackProgress {
                    current_entry: &archive_path,
                    files_packed: state.files_packed,
                    dirs_packed: state.dirs_packed,
                    original_bytes_read: state.original_bytes_read,
                    archive_bytes_emitted: zip_writer.bytes_written(),
                });
            }

            walk_and_pack(&child_path, &archive_path, zip_writer, state, on_progress)?;
        } else if meta.is_file() {
            pack_single_file(
                &child_path,
                &archive_path,
                &meta,
                zip_writer,
                state,
                on_progress,
            )?;
        }
    }

    Ok(())
}

fn pack_single_file<W, F>(
    file_path: &Path,
    archive_path: &str,
    meta: &fs::Metadata,
    zip_writer: &mut StreamingZip64Writer<W>,
    state: &mut WalkState,
    on_progress: &mut Option<F>,
) -> Result<()>
where
    W: Write,
    F: FnMut(PackProgress<'_>),
{
    let file = match File::open(file_path) {
        Ok(f) => f,
        Err(err) if state.skip_unreadable => {
            state
                .skipped
                .push((file_path.to_path_buf(), format!("open failed: {err}")));
            return Ok(());
        }
        Err(err) => return Err(ArchiveError::Io(err)),
    };

    let entry_meta = read_entry_metadata(meta);
    let stats = zip_writer.add_file(archive_path, entry_meta, Some(meta.len()), file)?;
    state.files_packed += 1;
    state.original_bytes_read += stats.uncompressed_size;
    state.record_entry(ArchiveEntrySummary {
        path: archive_path.to_string(),
        is_dir: false,
        size: stats.uncompressed_size,
        compressed_size: stats.compressed_size,
        mtime: entry_meta.timestamps.mtime,
        ctime: entry_meta.timestamps.ctime,
    });

    if let Some(cb) = on_progress.as_mut() {
        cb(PackProgress {
            current_entry: archive_path,
            files_packed: state.files_packed,
            dirs_packed: state.dirs_packed,
            original_bytes_read: state.original_bytes_read,
            archive_bytes_emitted: zip_writer.bytes_written(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::CodecPolicy;
    use crate::extract::{
        extract_zip64_reader, join_segments_from_manifest, verify_zip64_reader, SegmentedReader,
    };
    use crate::ntfs::{restore_entry_metadata, EntryMetadata, NtfsTimestamps};
    use crate::pingpong::DiskSegmentSink;

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "streamvault_test_{label}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn full_roundtrip_pack_segmented_verify_unpack_and_ntfs_metadata() {
        let root = unique_temp_dir("roundtrip");
        let src = root.join("Tài liệu dự án");
        let empty_dir = src.join("thư_mục_rỗng").join("cấp_sâu_rỗng");
        let media_dir = src.join("DCIM").join("Camera");
        let docs_dir = src.join("Logs");
        fs::create_dir_all(&empty_dir).unwrap();
        fs::create_dir_all(&media_dir).unwrap();
        fs::create_dir_all(&docs_dir).unwrap();

        // Compressible text file (Deflate)
        let log_path = docs_dir.join("sample_log_tiếng_việt.txt");
        let log_content = "StreamVault NTFS Metadata Test Line\n".repeat(4000);
        fs::write(&log_path, log_content.as_bytes()).unwrap();

        // Pre-compressed binary file (Smart Codec -> Store)
        let jpg_path = media_dir.join("IMG_20220510.jpg");
        let jpg_bytes: Vec<u8> = (0..180_000u32)
            .map(|i| ((i.wrapping_mul(31) ^ (i >> 3)) & 0xFF) as u8)
            .collect();
        fs::write(&jpg_path, &jpg_bytes).unwrap();

        // Tiny file (< 64 bytes -> Store)
        let tiny_path = src.join("README.txt");
        fs::write(&tiny_path, b"hello").unwrap();

        // Assign distinct custom historical Windows NTFS timestamps (ctime != mtime != atime!)
        let custom_file_ts = NtfsTimestamps {
            // 2021-07-15 08:20:10.1234567 UTC
            mtime: 132_708_108_101_234_567,
            // 2023-01-02 11:22:33.7654321 UTC
            atime: 133_171_321_537_654_321,
            // 2020-03-04 05:06:07.5555555 UTC
            ctime: 132_277_719_675_555_555,
        };
        let custom_dir_ts = NtfsTimestamps {
            mtime: 132_500_000_000_111_111,
            atime: 132_600_000_000_222_222,
            ctime: 132_400_000_000_333_333,
        };

        restore_entry_metadata(&log_path, &EntryMetadata::synthetic(custom_file_ts, false))
            .unwrap();
        restore_entry_metadata(&empty_dir, &EntryMetadata::synthetic(custom_dir_ts, true)).unwrap();

        let seg_out = root.join("segments");
        let sink = DiskSegmentSink::new(seg_out.clone(), "backup_test".into()).unwrap();

        // Use a small 64 KiB segment size + forced ZIP64 DD/EOCD to exercise multi-segment ZIP64 paths!
        let options = PackOptions {
            segment_size: 64 * 1024,
            codec: SmartCodec {
                policy: CodecPolicy::Auto,
                deflate_level: 4,
            },
            include_root_dir: true,
            follow_symlinks: false,
            skip_unreadable: false,
            force_zip64_dd: true,
            force_zip64_eocd: true,
            ..PackOptions::default()
        };

        let pack_res = pack_directory_to_sink::<_, fn(PackProgress<'_>)>(
            &src,
            "backup_test",
            options,
            sink,
            None,
        )
        .unwrap();

        assert!(
            pack_res.manifest.segments.len() >= 3,
            "expected multiple segments, got {}",
            pack_res.manifest.segments.len()
        );
        assert_eq!(pack_res.manifest.file_count, 3);
        assert_eq!(pack_res.manifest.dir_count, 6); // root + 5 subdirs incl. empty dirs

        let manifest_path = seg_out.join("backup_test.manifest.json");
        pack_res.manifest.save_to_file(&manifest_path).unwrap();

        // 1) Verify directly from segments (zero joined zip needed!)
        let (mut seg_reader, _) = SegmentedReader::from_manifest(&manifest_path, true).unwrap();
        let verify_report = verify_zip64_reader(&mut seg_reader).unwrap();
        assert_eq!(verify_report.file_count, 3);
        assert_eq!(verify_report.dir_count, 6);
        assert_eq!(verify_report.ntfs_metadata_entries, 9);
        assert!(verify_report.used_zip64_eocd);

        // 2) Extract directly from segments and verify byte integrity + NTFS timestamps + empty dirs
        let extracted_dir = root.join("extracted");
        let extract_report = extract_zip64_reader(&mut seg_reader, &extracted_dir).unwrap();
        assert_eq!(extract_report.files_extracted, 3);
        assert_eq!(extract_report.dirs_created, 6);

        let ext_log = extracted_dir
            .join("Tài liệu dự án")
            .join("Logs")
            .join("sample_log_tiếng_việt.txt");
        let ext_jpg = extracted_dir
            .join("Tài liệu dự án")
            .join("DCIM")
            .join("Camera")
            .join("IMG_20220510.jpg");
        let ext_empty = extracted_dir
            .join("Tài liệu dự án")
            .join("thư_mục_rỗng")
            .join("cấp_sâu_rỗng");

        assert!(ext_empty.is_dir());

        // Inspect restored NTFS timestamps BEFORE calling fs::read (reading a file updates NTFS atime on Windows).
        #[cfg(windows)]
        {
            let restored_file_meta = read_entry_metadata(&fs::metadata(&ext_log).unwrap());
            assert_eq!(restored_file_meta.timestamps.ctime, custom_file_ts.ctime);
            assert_eq!(restored_file_meta.timestamps.mtime, custom_file_ts.mtime);
            assert_eq!(restored_file_meta.timestamps.atime, custom_file_ts.atime);

            let restored_dir_meta = read_entry_metadata(&fs::metadata(&ext_empty).unwrap());
            assert_eq!(restored_dir_meta.timestamps.ctime, custom_dir_ts.ctime);
            assert_eq!(restored_dir_meta.timestamps.mtime, custom_dir_ts.mtime);
        }

        assert_eq!(fs::read(&ext_log).unwrap(), log_content.as_bytes());
        assert_eq!(fs::read(&ext_jpg).unwrap(), jpg_bytes);

        // 3) Join segments into a monolithic .zip and verify again
        let joined_zip = root.join("joined.zip");
        let join_report = join_segments_from_manifest(&manifest_path, &joined_zip).unwrap();
        assert_eq!(
            join_report.total_bytes,
            pack_res.manifest.total_archive_bytes
        );
        let mut zip_file = File::open(&joined_zip).unwrap();
        let verify_joined = verify_zip64_reader(&mut zip_file).unwrap();
        assert_eq!(verify_joined.file_count, 3);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn multi_source_pack_folders_and_files_roundtrip() {
        let root = unique_temp_dir("multi_src");
        let f1 = root.join("Backup game 3");
        let f2 = root.join("Backup game 4");
        let nested_dup = root.join("sub").join("Backup game 3");
        fs::create_dir_all(&f1).unwrap();
        fs::create_dir_all(&f2).unwrap();
        fs::create_dir_all(&nested_dup).unwrap();
        fs::write(f1.join("save1.dat"), b"game-3-data").unwrap();
        fs::write(f2.join("save2.dat"), b"game-4-data").unwrap();
        fs::write(nested_dup.join("dup.dat"), b"dup-folder-data").unwrap();
        let loose = root.join("readme.txt");
        fs::write(&loose, b"loose-file").unwrap();

        let seg_out = root.join("segments");
        let sink = DiskSegmentSink::new(seg_out.clone(), "multi_backup".into()).unwrap();
        let res = pack_sources_to_sink::<_, fn(PackProgress<'_>)>(
            &[
                f1.as_path(),
                f2.as_path(),
                nested_dup.as_path(),
                loose.as_path(),
            ],
            "multi_backup",
            PackOptions::default(),
            sink,
            None,
        )
        .unwrap();

        assert_eq!(res.manifest.file_count, 4);
        assert_eq!(res.manifest.dir_count, 3);
        let manifest_path = seg_out.join("multi_backup.manifest.json");
        res.manifest.save_to_file(&manifest_path).unwrap();

        let extracted = root.join("out");
        let (mut reader, _) = SegmentedReader::from_manifest(&manifest_path, true).unwrap();
        let rep = extract_zip64_reader(&mut reader, &extracted).unwrap();
        assert_eq!(rep.files_extracted, 4);
        assert_eq!(
            fs::read(extracted.join("Backup game 3").join("save1.dat")).unwrap(),
            b"game-3-data"
        );
        assert_eq!(
            fs::read(extracted.join("Backup game 4").join("save2.dat")).unwrap(),
            b"game-4-data"
        );
        assert_eq!(
            fs::read(extracted.join("Backup game 3 (2)").join("dup.dat")).unwrap(),
            b"dup-folder-data"
        );
        assert_eq!(
            fs::read(extracted.join("readme.txt")).unwrap(),
            b"loose-file"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
