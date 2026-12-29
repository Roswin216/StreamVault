use core_archive::codec::{CodecPolicy, SmartCodec};
use core_archive::extract::{extract_zip64_reader, verify_zip64_reader, SegmentedReader};
use core_archive::ntfs::{
    read_entry_metadata, restore_entry_metadata, to_extended_path, EntryMetadata, NtfsTimestamps,
    WIN32_ATTR_ARCHIVE, WIN32_ATTR_HIDDEN, WIN32_ATTR_READONLY,
};
use core_archive::pingpong::DiskSegmentSink;
use core_archive::{pack_directory_to_sink, PackOptions, PackProgress};
use std::fs;
use std::path::PathBuf;

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "streamvault_it_{label}_{}_{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly_recursive(path: &std::path::Path) {
    if let Ok(ext) = to_extended_path(path) {
        if let Ok(meta) = fs::symlink_metadata(&ext) {
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(&ext, perms);
            }
            if meta.is_dir() {
                if let Ok(rd) = fs::read_dir(&ext) {
                    for entry in rd.flatten() {
                        clear_readonly_recursive(&entry.path());
                    }
                }
            }
        }
    }
}

#[test]
fn windows_long_path_and_attributes_roundtrip() {
    let root = unique_temp_dir("longpath");
    let src = root.join("src_root");

    // Build a path well beyond Windows MAX_PATH (260 chars).
    let seg_a = "thu_muc_rat_dai_0123456789_abcdefghij_klmnopqrst";
    let seg_b = "sample_archive_windows_data_com_example_very_long_segment";
    let deep_dir = src
        .join(seg_a)
        .join(seg_b)
        .join(seg_a)
        .join(seg_b)
        .join("nested_leaf");
    let deep_dir_ext = to_extended_path(&deep_dir).unwrap();
    fs::create_dir_all(&deep_dir_ext).unwrap();

    let deep_file = deep_dir.join("deep_metadata_file.json");
    let deep_file_ext = to_extended_path(&deep_file).unwrap();
    assert!(
        deep_file.to_string_lossy().len() > 260,
        "expected path > 260 chars, got {}",
        deep_file.to_string_lossy().len()
    );

    let payload =
        br#"{"app":"StreamVault","status":"ok","note":"long path NTFS test"}"#.repeat(200);
    fs::write(&deep_file_ext, &payload).unwrap();

    let custom_ts = NtfsTimestamps {
        mtime: 132_800_123_456_789_012,
        atime: 133_100_987_654_321_098,
        ctime: 132_100_111_222_333_444,
    };
    let custom_meta = EntryMetadata {
        timestamps: custom_ts,
        win32_attributes: WIN32_ATTR_READONLY | WIN32_ATTR_HIDDEN | WIN32_ATTR_ARCHIVE,
        unix_mode: Some(0o100444),
        is_dir: false,
    };
    restore_entry_metadata(&deep_file, &custom_meta).unwrap();

    let seg_dir = root.join("segs");
    let sink = DiskSegmentSink::new(seg_dir.clone(), "longpath_archive".into()).unwrap();
    let opts = PackOptions {
        segment_size: 4096,
        codec: SmartCodec {
            policy: CodecPolicy::Auto,
            deflate_level: 4,
        },
        include_root_dir: true,
        follow_symlinks: false,
        skip_unreadable: false,
        force_zip64_dd: false,
        force_zip64_eocd: false,
        ..PackOptions::default()
    };

    let pack_res = pack_directory_to_sink::<_, fn(PackProgress<'_>)>(
        &src,
        "longpath_archive",
        opts,
        sink,
        None,
    )
    .unwrap();
    let manifest_path = seg_dir.join("longpath_archive.manifest.json");
    pack_res.manifest.save_to_file(&manifest_path).unwrap();

    let (mut reader, _) = SegmentedReader::from_manifest(&manifest_path, true).unwrap();
    let vrep = verify_zip64_reader(&mut reader).unwrap();
    assert_eq!(vrep.file_count, 1);

    let extract_dir = root.join("out");
    let erep = extract_zip64_reader(&mut reader, &extract_dir).unwrap();
    assert_eq!(erep.files_extracted, 1);

    let restored_file = extract_dir
        .join("src_root")
        .join(seg_a)
        .join(seg_b)
        .join(seg_a)
        .join(seg_b)
        .join("nested_leaf")
        .join("deep_metadata_file.json");
    let restored_ext = to_extended_path(&restored_file).unwrap();

    // Check timestamps & attributes BEFORE fs::read (reading updates NTFS atime).
    #[cfg(windows)]
    {
        let meta = read_entry_metadata(&fs::metadata(&restored_ext).unwrap());
        assert_eq!(meta.timestamps.ctime, custom_ts.ctime);
        assert_eq!(meta.timestamps.mtime, custom_ts.mtime);
        assert_eq!(meta.timestamps.atime, custom_ts.atime);
        assert_ne!(meta.win32_attributes & WIN32_ATTR_READONLY, 0);
        assert_ne!(meta.win32_attributes & WIN32_ATTR_HIDDEN, 0);
    }

    assert_eq!(fs::read(&restored_ext).unwrap(), payload);

    #[cfg(windows)]
    clear_readonly_recursive(&root);

    let _ = fs::remove_dir_all(to_extended_path(&root).unwrap());
}

#[test]
fn encrypted_aes256_gcm_segmented_roundtrip() {
    let root = unique_temp_dir("e2ee");
    let src = root.join("secret_vault");
    fs::create_dir_all(&src).unwrap();
    let payload = b"Top secret StreamVault backup payload with AES-256-GCM E2EE!\n".repeat(1000);
    fs::write(src.join("keys.txt"), &payload).unwrap();

    let seg_dir = root.join("enc_segs");
    let sink = DiskSegmentSink::new(seg_dir.clone(), "secret_archive".into()).unwrap();
    let opts = PackOptions {
        segment_size: 8192,
        encryption_passphrase: Some("my-strong-vault-pass".into()),
        skip_unreadable: false,
        ..PackOptions::default()
    };

    let pack_res =
        pack_directory_to_sink::<_, fn(PackProgress<'_>)>(&src, "secret_archive", opts, sink, None)
            .unwrap();
    assert!(pack_res.manifest.encryption.is_some());
    assert_eq!(pack_res.entries.len(), 2); // root dir + keys.txt

    let manifest_path = seg_dir.join("secret_archive.manifest.json");
    pack_res.manifest.save_to_file(&manifest_path).unwrap();

    // Opening without passphrase or with wrong passphrase must fail
    assert!(SegmentedReader::from_manifest(&manifest_path, true).is_err());
    assert!(SegmentedReader::from_manifest_with_passphrase(
        &manifest_path,
        true,
        Some("wrong-pass")
    )
    .is_err());

    // Correct passphrase verifies & extracts cleanly
    let (mut reader, _) = SegmentedReader::from_manifest_with_passphrase(
        &manifest_path,
        true,
        Some("my-strong-vault-pass"),
    )
    .unwrap();
    let vrep = verify_zip64_reader(&mut reader).unwrap();
    assert_eq!(vrep.file_count, 1);

    let out_dir = root.join("decrypted_out");
    let erep = extract_zip64_reader(&mut reader, &out_dir).unwrap();
    assert_eq!(erep.files_extracted, 1);
    assert_eq!(
        fs::read(out_dir.join("secret_vault").join("keys.txt")).unwrap(),
        payload
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn legacy_100k_iterations_manifest_and_zip64_still_decrypt_and_extract() {
    use core_archive::crypto::{ArchiveEncryptionMeta, SegmentCrypto};
    use core_archive::extract::extract_zip64_reader;
    use core_archive::manifest::{ArchiveManifest, SegmentRecord, MANIFEST_FORMAT_VERSION};

    let root = unique_temp_dir("legacy100k");
    let src = root.join("old_v010_data");
    fs::create_dir_all(&src).unwrap();
    let payload =
        b"Archive created by StreamVault v0.1.0 with 100k PBKDF2 iterations!\n".repeat(400);
    fs::write(src.join("notes.txt"), &payload).unwrap();

    // Simulate a legacy v0.1.0-v0.2.1 manifest with 100,000 PBKDF2 iterations.
    let legacy_meta = ArchiveEncryptionMeta {
        algorithm: "aes-256-gcm".into(),
        kdf: "pbkdf2-hmac-sha256".into(),
        iterations: 100_000,
        salt_hex: "00112233445566778899aabbccddeeff".into(),
        nonce_prefix_hex: "aabbccddeeff0011".into(),
    };
    let legacy_crypto = SegmentCrypto::from_meta("legacy-pass", &legacy_meta).unwrap();
    let seg_dir = root.join("legacy_segs");
    let sink = DiskSegmentSink::new(seg_dir.clone(), "legacy_backup".into()).unwrap();
    let opts = PackOptions {
        segment_size: 4096,
        encryption_passphrase: Some("legacy-pass".into()),
        encryption_meta_override: Some(legacy_meta.clone()),
        skip_unreadable: false,
        ..PackOptions::default()
    };
    let pack_res =
        pack_directory_to_sink::<_, fn(PackProgress<'_>)>(&src, "legacy_backup", opts, sink, None)
            .unwrap();

    // Verify manifest JSON omits optional newer fields cleanly.
    let v1_manifest = ArchiveManifest {
        format_version: MANIFEST_FORMAT_VERSION,
        archive_name: pack_res.manifest.archive_name.clone(),
        segment_size_limit: pack_res.manifest.segment_size_limit,
        total_archive_bytes: pack_res.manifest.total_archive_bytes,
        total_archive_sha256: pack_res.manifest.total_archive_sha256.clone(),
        file_count: pack_res.manifest.file_count,
        dir_count: pack_res.manifest.dir_count,
        skipped_count: pack_res.manifest.skipped_count,
        original_bytes: pack_res.manifest.original_bytes,
        compressed_payload_bytes: pack_res.manifest.compressed_payload_bytes,
        encryption: Some(legacy_meta),
        segments: pack_res
            .manifest
            .segments
            .iter()
            .map(|s| SegmentRecord {
                index: s.index,
                offset: s.offset,
                size: s.size,
                sha256: s.sha256.clone(),
                target: s.target.clone(),
                telegram_msg_id: None,
            })
            .collect(),
    };
    let manifest_path = seg_dir.join("legacy_backup.manifest.json");
    v1_manifest.save_to_file(&manifest_path).unwrap();

    let (mut reader, loaded) =
        SegmentedReader::from_manifest_with_passphrase(&manifest_path, true, Some("legacy-pass"))
            .unwrap();
    assert_eq!(loaded.encryption.unwrap().iterations, 100_000);
    assert_eq!(legacy_crypto.meta().iterations, 100_000);

    let out_dir = root.join("legacy_out");
    let erep = extract_zip64_reader(&mut reader, &out_dir).unwrap();
    assert_eq!(erep.files_extracted, 1);
    assert_eq!(
        fs::read(out_dir.join("old_v010_data").join("notes.txt")).unwrap(),
        payload
    );
    let _ = fs::remove_dir_all(&root);
}
