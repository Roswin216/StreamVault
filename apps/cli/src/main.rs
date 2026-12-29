use clap::{Parser, Subcommand, ValueEnum};
use core_archive::codec::{CodecPolicy, SmartCodec};
use core_archive::extract::{
    extract_zip64_reader, join_segments_from_manifest_with_passphrase, verify_zip64_reader,
    SegmentedReader,
};
use core_archive::manifest::to_hex_lower;
use core_archive::pingpong::{DiscardSegmentSink, DiskSegmentSink};
use core_archive::{pack_directory_to_sink, PackOptions, PackProgress};
use core_catalog::models::{DriveNode, NodeKind, RemoteSegment, Vault, VaultKind};
use core_catalog::{unix_now, CatalogStore};
use core_telegram::error::TelegramError;
use core_telegram::qr::render_qr_terminal;
use core_telegram::transfer::{
    restore_zip64_from_telegram, SegmentUploadEvent, TelegramSegmentSink, TelegramSinkConfig,
};
use core_telegram::{QrPollStatus, TelegramService};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    name = "streamvault",
    version,
    about = "StreamVault — Zero-disk streaming ZIP64 Telegram Cloud Drive & NTFS-preserving backup engine"
)]
struct Cli {
    /// Custom data directory for catalog, checkpoints, and Telegram session.
    /// Defaults to `%APPDATA%\StreamVault` on Windows or `~/.streamvault` on Unix.
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Copy, Clone, ValueEnum)]
enum CliCodec {
    Auto,
    Store,
    Deflate,
}

impl From<CliCodec> for CodecPolicy {
    fn from(value: CliCodec) -> Self {
        match value {
            CliCodec::Auto => CodecPolicy::Auto,
            CliCodec::Store => CodecPolicy::Store,
            CliCodec::Deflate => CodecPolicy::Deflate,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Launch the StreamVault Desktop / Web UI (default when run with no subcommand).
    Ui {
        /// Local bind host.
        #[arg(long, default_value = "127.0.0.1")]
        host: String,

        /// Local port (0 picks a random free port).
        #[arg(long, default_value_t = 7878)]
        port: u16,

        /// Do not auto-open the native app window / browser.
        #[arg(long, default_value_t = false)]
        no_browser: bool,
    },

    /// Sign in to Telegram using QR code (`--qr`) or Phone + OTP (+ 2FA password).
    Login {
        /// Telegram api_id from https://my.telegram.org
        #[arg(long)]
        api_id: Option<i32>,

        /// Telegram api_hash from https://my.telegram.org
        #[arg(long)]
        api_hash: Option<String>,

        /// Sign in by scanning a QR code in the terminal (no SMS needed).
        #[arg(long, default_value_t = false)]
        qr: bool,

        /// International phone number (e.g. +84912345678) for OTP login.
        #[arg(long)]
        phone: Option<String>,
    },

    /// Display currently authenticated Telegram account and attached vaults.
    Whoami,

    /// Sign out and clear local Telegram session.
    Logout,

    /// List vaults, list Telegram dialogs, or create a new private Telegram storage channel.
    Vaults {
        /// Also list accessible Telegram channels/groups to attach.
        #[arg(long, default_value_t = false)]
        dialogs: bool,

        /// Create a brand-new private Telegram storage channel and attach it as a vault.
        #[arg(long)]
        create_channel: Option<String>,
    },

    /// Zero-disk streaming ZIP64 backup directly from a local folder to a Telegram vault!
    Backup {
        /// Source directory to stream-backup.
        #[arg(short, long)]
        source: PathBuf,

        /// Target vault ID (defaults to first Telegram vault, or Saved Messages).
        #[arg(long)]
        vault: Option<String>,

        /// Archive name (defaults to source folder name).
        #[arg(short, long)]
        name: Option<String>,

        /// Fixed RAM size per segment in MiB (peak RAM = 2x this value; max 1950 MiB).
        #[arg(long, default_value_t = 256)]
        segment_mb: usize,

        /// Compression strategy: auto, store, or deflate.
        #[arg(long, value_enum, default_value_t = CliCodec::Auto)]
        codec: CliCodec,

        /// Deflate compression level (1..=9).
        #[arg(long, default_value_t = 4)]
        level: u32,

        /// Optional AES-256-GCM end-to-end encryption passphrase.
        #[arg(long)]
        encrypt: Option<String>,

        /// Ignore prior checkpoints and upload all segments fresh.
        #[arg(long, default_value_t = false)]
        no_resume: bool,
    },

    /// Restore a ZIP64 backup node from Telegram (or Local Vault) with full NTFS timestamps.
    Restore {
        /// Drive node ID or archive name prefix.
        #[arg(long)]
        node: String,

        /// Output directory to extract restored files into.
        #[arg(short, long)]
        output: PathBuf,

        /// AES-256-GCM passphrase if archive is encrypted.
        #[arg(long)]
        passphrase: Option<String>,
    },

    /// Push or pull the StreamVault catalog snapshot via a pinned Telegram vault message.
    Sync {
        /// Direction: `push` or `pull`.
        direction: String,

        /// Target Telegram vault ID.
        #[arg(long)]
        vault: String,
    },

    /// Stream-pack a directory into local ZIP64 segments using Ping-Pong RAM buffers (0 temp disk).
    Pack {
        #[arg(short, long)]
        source: PathBuf,

        #[arg(short, long)]
        output_dir: Option<PathBuf>,

        #[arg(short, long)]
        name: Option<String>,

        #[arg(long, default_value_t = 512)]
        segment_mb: usize,

        #[arg(long)]
        segment_bytes: Option<usize>,

        #[arg(long, value_enum, default_value_t = CliCodec::Auto)]
        codec: CliCodec,

        #[arg(long, default_value_t = 4)]
        level: u32,

        #[arg(long, default_value_t = false)]
        discard: bool,

        #[arg(long, default_value_t = false)]
        no_root_dir: bool,

        #[arg(long, default_value_t = false)]
        strict: bool,

        #[arg(long, default_value_t = false)]
        force_zip64: bool,

        /// Optional AES-256-GCM passphrase to encrypt every segment.
        #[arg(long)]
        encrypt: Option<String>,
    },

    /// Verify SHA-256 segment hashes (if manifest) and CRC-32 + NTFS metadata of every ZIP64 entry.
    Verify {
        #[arg(short, long)]
        input: PathBuf,

        #[arg(long, default_value_t = false)]
        skip_sha256: bool,

        #[arg(long)]
        passphrase: Option<String>,
    },

    /// Reassemble `.zip.001..N` segments from a manifest into a standard `.zip` with SHA-256 verification.
    Join {
        #[arg(short, long)]
        manifest: PathBuf,

        #[arg(short, long)]
        output: PathBuf,

        #[arg(long)]
        passphrase: Option<String>,
    },

    /// Extract a `.manifest.json` (directly from segments without joining!) or `.zip` restoring full NTFS timestamps.
    Unpack {
        #[arg(short, long)]
        input: PathBuf,

        #[arg(short, long)]
        output: PathBuf,

        #[arg(long, default_value_t = false)]
        skip_sha256: bool,

        #[arg(long)]
        passphrase: Option<String>,
    },
}

fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("StreamVault");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".streamvault");
    }
    PathBuf::from(".streamvault")
}

fn prompt_line(label: &str) -> io::Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

fn launch_desktop_window(url: &str) {
    #[cfg(windows)]
    {
        let candidates = [
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        ];
        for bin in candidates {
            if Path::new(bin).exists()
                && Command::new(bin)
                    .arg(format!("--app={url}"))
                    .arg("--window-size=1320,860")
                    .spawn()
                    .is_ok()
            {
                return;
            }
        }
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let data_dir = cli.data_dir.unwrap_or_else(default_data_dir);
    let command = cli.command.unwrap_or(Commands::Ui {
        host: "127.0.0.1".into(),
        port: 7878,
        no_browser: false,
    });

    match run(data_dir, command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run(data_dir: PathBuf, command: Commands) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Commands::Ui {
            host,
            port,
            no_browser,
        } => {
            let (addr, token, server_handle) =
                streamvault_server::bind_server_with_token(data_dir.clone(), &host, port).await?;
            let url = format!("http://{addr}/?sv_token={token}");
            println!("StreamVault Desktop/Web UI running at {url}");
            println!("Data directory: {}", data_dir.display());
            println!("Press Ctrl+C to stop.");
            if !no_browser {
                launch_desktop_window(&url);
            }
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    println!("\nShutting down StreamVault...");
                }
                res = server_handle => {
                    res??;
                }
            }
            Ok(())
        }

        Commands::Login {
            api_id,
            api_hash,
            qr,
            phone,
        } => {
            let tg = TelegramService::new(&data_dir);
            let saved = tg.load_saved_credentials();
            let api_id = match api_id.or_else(|| saved.as_ref().map(|c| c.api_id)) {
                Some(id) => id,
                None => prompt_line("Telegram api_id (from my.telegram.org): ")?.parse()?,
            };
            let api_hash = match api_hash.or_else(|| saved.as_ref().map(|c| c.api_hash.clone())) {
                Some(h) => h,
                None => prompt_line("Telegram api_hash: ")?,
            };

            let account = if qr {
                println!("Requesting Telegram QR login token...");
                loop {
                    match tg
                        .poll_qr_login(Some(api_id), Some(api_hash.clone()))
                        .await?
                    {
                        QrPollStatus::Pending { challenge } => {
                            let art = render_qr_terminal(&challenge.login_url)?;
                            println!("\n{art}\n");
                            println!(
                                "Scan with Telegram Mobile -> Settings -> Devices -> Link Desktop Device"
                            );
                            tokio::time::sleep(Duration::from_secs(3)).await;
                        }
                        QrPollStatus::Authorized { account } => break account,
                        QrPollStatus::PasswordRequired { hint } => {
                            let pw = prompt_line(&format!(
                                "2FA Cloud Password (hint: {}): ",
                                hint.as_deref().unwrap_or("none")
                            ))?;
                            break tg.submit_password(&pw).await?;
                        }
                    }
                }
            } else {
                let phone = match phone {
                    Some(p) => p,
                    None => prompt_line("Phone number (+84...): ")?,
                };
                tg.request_phone_code(api_id, api_hash, &phone).await?;
                let code = prompt_line("Enter OTP code received in Telegram: ")?;
                match tg.submit_phone_code(&code).await {
                    Ok(acc) => acc,
                    Err(TelegramError::PasswordRequired { hint }) => {
                        let pw = prompt_line(&format!(
                            "2FA Cloud Password (hint: {}): ",
                            hint.as_deref().unwrap_or("none")
                        ))?;
                        tg.submit_password(&pw).await?
                    }
                    Err(e) => return Err(Box::new(e)),
                }
            };

            let catalog = CatalogStore::open(&data_dir)?;
            if !catalog
                .list_vaults()
                .iter()
                .any(|v| v.kind == VaultKind::TelegramSavedMessages)
            {
                catalog.upsert_vault(Vault {
                    id: "tg-saved-messages".into(),
                    name: "Telegram Saved Messages".into(),
                    kind: VaultKind::TelegramSavedMessages,
                    peer_id: None,
                    access_hash: None,
                    local_dir: None,
                    pinned_catalog_msg_id: None,
                    created_at: unix_now(),
                })?;
            }

            println!(
                "Signed in as {} ({}) [id={}]",
                account.first_name,
                account.username.as_deref().unwrap_or("no-username"),
                account.user_id
            );
            Ok(())
        }

        Commands::Whoami => {
            let tg = TelegramService::new(&data_dir);
            let catalog = CatalogStore::open(&data_dir)?;
            match tg.whoami().await {
                Ok(acc) => println!(
                    "Telegram: {} ({}) [id={}]",
                    acc.first_name,
                    acc.username.as_deref().unwrap_or("no-username"),
                    acc.user_id
                ),
                Err(e) => println!("Telegram: not signed in ({e})"),
            }
            println!("Vaults ({}):", catalog.list_vaults().len());
            for v in catalog.list_vaults() {
                println!("  - [{}] {} ({:?})", v.id, v.name, v.kind);
            }
            Ok(())
        }

        Commands::Logout => {
            let tg = TelegramService::new(&data_dir);
            tg.logout().await?;
            println!("Signed out from Telegram.");
            Ok(())
        }

        Commands::Vaults {
            dialogs,
            create_channel,
        } => {
            let tg = TelegramService::new(&data_dir);
            let catalog = CatalogStore::open(&data_dir)?;
            if let Some(title) = create_channel {
                let info = tg
                    .create_storage_channel(&title, "Private StreamVault backup storage")
                    .await?;
                let v = catalog.upsert_vault(Vault {
                    id: format!("tg-ch-{}", info.peer_id.abs()),
                    name: info.title,
                    kind: info.kind,
                    peer_id: Some(info.peer_id),
                    access_hash: info.access_hash,
                    local_dir: None,
                    pinned_catalog_msg_id: None,
                    created_at: unix_now(),
                })?;
                println!("Created & attached vault: [{}] {}", v.id, v.name);
            }
            println!("Configured vaults:");
            for v in catalog.list_vaults() {
                println!("  - [{}] {} ({:?})", v.id, v.name, v.kind);
            }
            if dialogs {
                println!("\nAccessible Telegram dialogs:");
                for d in tg.list_dialogs(50).await? {
                    println!("  - peer_id={} | {:?} | {}", d.peer_id, d.kind, d.title);
                }
            }
            Ok(())
        }

        Commands::Backup {
            source,
            vault,
            name,
            segment_mb,
            codec,
            level,
            encrypt,
            no_resume,
        } => {
            let tg = TelegramService::new(&data_dir);
            let catalog = CatalogStore::open(&data_dir)?;
            let target_vault = if let Some(vid) = vault {
                catalog.get_vault(&vid)?
            } else {
                catalog
                    .list_vaults()
                    .into_iter()
                    .find(|v| v.kind != VaultKind::LocalSegments)
                    .ok_or("No Telegram vault configured. Run `streamvault login` first.")?
            };

            let (client, _, _) = tg.ensure_connected().await?;
            let peer = tg.resolve_vault_peer(&target_vault).await?;
            let archive_name = name.unwrap_or_else(|| {
                source
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("streamvault_backup")
                    .to_string()
            });
            let segment_size = segment_mb.clamp(1, 1950) * 1024 * 1024;
            let encrypted = encrypt.as_deref().is_some_and(|p| !p.is_empty());
            let source_str = source.to_string_lossy().into_owned();
            let job_key = to_hex_lower(&Sha256::digest(
                format!(
                    "{}|{}|{}|{}|{}",
                    target_vault.id, source_str, archive_name, segment_size, encrypted
                )
                .as_bytes(),
            ));
            if no_resume {
                let _ = catalog.clear_checkpoint(&job_key);
            }

            println!(
                "Zero-Disk Telegram Backup | source={} | vault={} | segment={} (peak RAM ~{}) | E2EE={}",
                source.display(),
                target_vault.name,
                fmt_bytes(segment_size as u64),
                fmt_bytes((segment_size as u64) * 2),
                encrypted
            );

            let rt_handle = tokio::runtime::Handle::current();
            let start = Instant::now();
            let sink = TelegramSegmentSink::new(TelegramSinkConfig {
                runtime: rt_handle,
                client,
                peer,
                vault_id: target_vault.id.clone(),
                archive_name: archive_name.clone(),
                source_path: source_str.clone(),
                segment_size,
                job_key: job_key.clone(),
                encrypted,
                workers: 4,
                catalog: Some(catalog.clone()),
                cancel: None,
                cancel_notify: None,
                on_event: Some(Arc::new(|ev| match ev {
                    SegmentUploadEvent::PartProgress {
                        segment_index,
                        segment_bytes_sent,
                        segment_total_bytes,
                    } => {
                        eprint!(
                            "\r  [seg #{segment_index:03}] uploading {} / {}   ",
                            fmt_bytes(segment_bytes_sent),
                            fmt_bytes(segment_total_bytes)
                        );
                    }
                    SegmentUploadEvent::SegmentResumed {
                        segment_index,
                        telegram_msg_id,
                        bytes,
                    } => {
                        eprintln!(
                            "\r[seg #{segment_index:03}] RESUMED from checkpoint ({}, tg:{telegram_msg_id})",
                            fmt_bytes(bytes)
                        );
                    }
                    SegmentUploadEvent::SegmentCompleted {
                        segment_index,
                        telegram_msg_id,
                        bytes,
                        sha256,
                    } => {
                        eprintln!(
                            "\r[seg #{segment_index:03}] uploaded {} | tg:{telegram_msg_id} | sha256={}..",
                            fmt_bytes(bytes),
                            &sha256[..16]
                        );
                    }
                    SegmentUploadEvent::SegmentInvalidated { from_index } => {
                        eprintln!(
                            "\r[seg #{from_index:03}] checkpoint mismatch — re-uploading from segment #{from_index:03}"
                        );
                    }
                    SegmentUploadEvent::FloodWait { secs } => {
                        eprintln!(
                            "\r[FLOOD_WAIT] Telegram rate-limit — sleeping {secs}s before retry..."
                        );
                    }
                })),
            });

            let opts = PackOptions {
                segment_size,
                codec: SmartCodec {
                    policy: codec.into(),
                    deflate_level: level.clamp(1, 9),
                },
                encryption_passphrase: encrypt,
                ..PackOptions::default()
            };

            let src_clone = source.clone();
            let aname_clone = archive_name.clone();
            let pack = tokio::task::spawn_blocking(move || {
                pack_directory_to_sink::<_, fn(PackProgress<'_>)>(
                    &src_clone,
                    &aname_clone,
                    opts,
                    sink,
                    None,
                )
            })
            .await??;

            if let Ok(manifest_json) = serde_json::to_vec_pretty(&pack.manifest) {
                let _ = tg
                    .upload_document_bytes(
                        &target_vault,
                        format!("{archive_name}.manifest.json"),
                        format!(
                            "[StreamVault Manifest] {archive_name}\nsha256:{}",
                            pack.manifest.total_archive_sha256
                        ),
                        &manifest_json,
                        2,
                        None,
                        |_, _| {},
                    )
                    .await;
            }

            let node_id = Uuid::new_v4().to_string();
            let segments: Vec<RemoteSegment> = pack
                .manifest
                .segments
                .iter()
                .map(|s| RemoteSegment {
                    index: s.index,
                    offset: s.offset,
                    size: s.size,
                    sha256: s.sha256.clone(),
                    file_name: s
                        .target
                        .as_deref()
                        .and_then(|t| t.rsplit(':').next())
                        .unwrap_or("segment.zip")
                        .to_string(),
                    telegram_msg_id: s.telegram_msg_id,
                    local_path: None,
                })
                .collect();

            let now = unix_now();
            catalog.upsert_node(DriveNode {
                id: node_id.clone(),
                vault_id: target_vault.id.clone(),
                parent_id: None,
                name: format!("{archive_name}.zip"),
                kind: NodeKind::Zip64Backup,
                size: pack.manifest.original_bytes,
                stored_size: pack.manifest.total_archive_bytes,
                mime_type: "application/zip".into(),
                sha256: Some(pack.manifest.total_archive_sha256.clone()),
                encrypted,
                starred: false,
                created_at: now,
                modified_at: now,
                trashed_at: None,
                segments,
                archive_manifest: Some(pack.manifest.clone()),
                source_path: Some(source_str),
            })?;
            catalog.save_archive_entries(&node_id, &pack.entries)?;
            let _ = catalog.clear_checkpoint(&job_key);

            println!(
                "\nBackup complete in {:.2}s! Node ID: {node_id}\n  {} -> {} across {} segment(s) | SHA-256: {}",
                start.elapsed().as_secs_f64(),
                fmt_bytes(pack.manifest.original_bytes),
                fmt_bytes(pack.manifest.total_archive_bytes),
                pack.manifest.segments.len(),
                pack.manifest.total_archive_sha256
            );
            Ok(())
        }

        Commands::Restore {
            node,
            output,
            passphrase,
        } => {
            let tg = TelegramService::new(&data_dir);
            let catalog = CatalogStore::open(&data_dir)?;
            let found = catalog.get_node(&node).or_else(|_| {
                for v in catalog.list_vaults() {
                    for b in catalog.list_backups(&v.id) {
                        if b.id.starts_with(&node)
                            || b.name.to_lowercase().contains(&node.to_lowercase())
                        {
                            return Ok(b);
                        }
                    }
                }
                Err(core_catalog::CatalogError::NodeNotFound(node.clone()))
            })?;
            let vault = catalog.get_vault(&found.vault_id)?;
            let manifest = found
                .archive_manifest
                .as_ref()
                .ok_or("Node has no archive manifest")?;

            let (client, _, _) = tg.ensure_connected().await?;
            let peer = tg.resolve_vault_peer(&vault).await?;
            let staging = data_dir.join("restore_staging").join(&found.id);
            let rep = restore_zip64_from_telegram(
                &client,
                peer,
                manifest,
                &output,
                &staging,
                passphrase.as_deref(),
                None,
                |seg_idx, total, got, seg_total| {
                    eprint!(
                        "\r  downloading seg #{seg_idx:03}/{total}: {} / {}   ",
                        fmt_bytes(got),
                        fmt_bytes(seg_total)
                    );
                },
            )
            .await?;
            println!(
                "\nRestored to {} | files={} dirs={} ntfs_restored={} written={}",
                output.display(),
                rep.files_extracted,
                rep.dirs_created,
                rep.metadata_restored,
                fmt_bytes(rep.total_bytes_written)
            );
            Ok(())
        }

        Commands::Sync { direction, vault } => {
            let tg = TelegramService::new(&data_dir);
            let catalog = CatalogStore::open(&data_dir)?;
            let v = catalog.get_vault(&vault)?;
            match direction.to_lowercase().as_str() {
                "push" => {
                    let msg_id = tg.push_catalog_snapshot(&catalog, &v).await?;
                    println!(
                        "Catalog pushed & pinned to Telegram vault '{}' (msg_id={msg_id})",
                        v.name
                    );
                }
                "pull" => {
                    let (vm, nm) = tg.pull_catalog_snapshot(&catalog, &v).await?;
                    println!(
                        "Catalog pulled from '{}' (merged {vm} vaults, {nm} nodes)",
                        v.name
                    );
                }
                _ => return Err("direction must be 'push' or 'pull'".into()),
            }
            Ok(())
        }

        Commands::Pack {
            source,
            output_dir,
            name,
            segment_mb,
            segment_bytes,
            codec,
            level,
            discard,
            no_root_dir,
            strict,
            force_zip64,
            encrypt,
        } => {
            let archive_name = name.unwrap_or_else(|| {
                source
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("streamvault_backup")
                    .to_string()
            });

            let segment_size =
                segment_bytes.unwrap_or_else(|| segment_mb.saturating_mul(1024 * 1024));
            let options = PackOptions {
                segment_size,
                codec: SmartCodec {
                    policy: codec.into(),
                    deflate_level: level.clamp(1, 9),
                },
                include_root_dir: !no_root_dir,
                follow_symlinks: false,
                skip_unreadable: !strict,
                force_zip64_dd: force_zip64,
                force_zip64_eocd: force_zip64,
                encryption_passphrase: encrypt,
                encryption_meta_override: None,
                cancel: None,
                max_indexed_entries: 100_000,
            };

            println!(
                "StreamVault Pack | source={} | segment={} (peak RAM ~{}) | mode={}",
                source.display(),
                fmt_bytes(segment_size as u64),
                fmt_bytes((segment_size as u64).saturating_mul(2)),
                if discard {
                    "DISCARD (0-disk benchmark)"
                } else {
                    "DISK SEGMENTS"
                }
            );

            let start = Instant::now();
            let mut last_report = Instant::now();
            let mut progress_cb = |p: PackProgress<'_>| {
                if last_report.elapsed().as_millis() >= 250 {
                    eprint!(
                        "\r  packing: {} files, {} dirs | read {} -> stream {}   ",
                        p.files_packed,
                        p.dirs_packed,
                        fmt_bytes(p.original_bytes_read),
                        fmt_bytes(p.archive_bytes_emitted),
                    );
                    last_report = Instant::now();
                }
            };

            let pack_res = if discard {
                let sink = DiscardSegmentSink::new().with_callback(|idx, len, sha| {
                    eprintln!(
                        "\r[segment #{idx:03}] {} | sha256={}.. (discarded)",
                        fmt_bytes(len),
                        &sha[..16]
                    );
                });
                pack_directory_to_sink(
                    &source,
                    &archive_name,
                    options,
                    sink,
                    Some(&mut progress_cb),
                )?
            } else {
                let out_dir =
                    output_dir.ok_or("--output-dir is required unless --discard is set")?;
                let sink = DiskSegmentSink::new(out_dir.clone(), archive_name.clone())?
                    .with_callback(|idx, len, sha| {
                        eprintln!(
                            "\r[segment #{idx:03}] {} | sha256={}..",
                            fmt_bytes(len),
                            &sha[..16]
                        );
                    });
                let res = pack_directory_to_sink(
                    &source,
                    &archive_name,
                    options,
                    sink,
                    Some(&mut progress_cb),
                )?;
                let manifest_path = out_dir.join(format!("{archive_name}.manifest.json"));
                res.manifest.save_to_file(&manifest_path)?;
                println!("\nManifest saved: {}", manifest_path.display());
                res
            };

            let elapsed = start.elapsed().as_secs_f64().max(0.001);
            let m = &pack_res.manifest;
            let throughput_mbps = (m.original_bytes as f64 / (1024.0 * 1024.0)) / elapsed;
            let ratio = if m.original_bytes > 0 {
                (m.total_archive_bytes as f64 / m.original_bytes as f64) * 100.0
            } else {
                100.0
            };

            println!("Done in {elapsed:.2}s ({throughput_mbps:.2} MiB/s input):");
            println!(
                "  Entries: {} files, {} dirs, {} skipped | E2EE: {}",
                m.file_count,
                m.dir_count,
                m.skipped_count,
                m.encryption.is_some()
            );
            println!(
                "  Size:    {} -> {} ({ratio:.1}% of original) across {} segment(s)",
                fmt_bytes(m.original_bytes),
                fmt_bytes(m.total_archive_bytes),
                m.segments.len()
            );
            println!("  SHA-256: {}", m.total_archive_sha256);
            Ok(())
        }

        Commands::Verify {
            input,
            skip_sha256,
            passphrase,
        } => {
            let start = Instant::now();
            let report = if is_manifest_path(&input) {
                let (mut reader, manifest) = SegmentedReader::from_manifest_with_passphrase(
                    &input,
                    !skip_sha256,
                    passphrase.as_deref(),
                )?;
                if !skip_sha256 {
                    println!(
                        "SHA-256 verified OK across {} segment(s) ({})",
                        manifest.segments.len(),
                        fmt_bytes(manifest.total_archive_bytes)
                    );
                }
                verify_zip64_reader(&mut reader)?
            } else {
                let mut file = File::open(&input)?;
                verify_zip64_reader(&mut file)?
            };

            let elapsed = start.elapsed().as_secs_f64();
            println!(
                "ZIP64 verify OK in {elapsed:.2}s | files={} dirs={} ntfs_entries={}/{} | raw={} compressed={} | zip64_eocd={}",
                report.file_count,
                report.dir_count,
                report.ntfs_metadata_entries,
                report.total_entries,
                fmt_bytes(report.total_uncompressed_bytes),
                fmt_bytes(report.total_compressed_bytes),
                report.used_zip64_eocd,
            );
            Ok(())
        }

        Commands::Join {
            manifest,
            output,
            passphrase,
        } => {
            let start = Instant::now();
            let rep = join_segments_from_manifest_with_passphrase(
                &manifest,
                &output,
                passphrase.as_deref(),
            )?;
            let elapsed = start.elapsed().as_secs_f64();
            println!(
                "Joined {} segment(s) into {} ({}) in {elapsed:.2}s | SHA-256={}",
                rep.segments_joined,
                output.display(),
                fmt_bytes(rep.total_bytes),
                rep.sha256
            );
            Ok(())
        }

        Commands::Unpack {
            input,
            output,
            skip_sha256,
            passphrase,
        } => {
            let start = Instant::now();
            let rep = if is_manifest_path(&input) {
                let (mut reader, _) = SegmentedReader::from_manifest_with_passphrase(
                    &input,
                    !skip_sha256,
                    passphrase.as_deref(),
                )?;
                extract_zip64_reader(&mut reader, &output)?
            } else {
                let mut file = File::open(&input)?;
                extract_zip64_reader(&mut file, &output)?
            };

            let elapsed = start.elapsed().as_secs_f64();
            println!(
                "Extracted to {} in {elapsed:.2}s | files={} dirs={} ntfs_restored={} | written={}",
                output.display(),
                rep.files_extracted,
                rep.dirs_created,
                rep.metadata_restored,
                fmt_bytes(rep.total_bytes_written),
            );
            Ok(())
        }
    }
}

fn is_manifest_path(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
}

fn fmt_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.2} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}
