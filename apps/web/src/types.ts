export type VaultKind =
  | 'telegram_saved_messages'
  | 'telegram_channel'
  | 'telegram_group'
  | 'local_segments'

export interface Vault {
  id: string
  name: string
  kind: VaultKind
  peer_id?: number
  access_hash?: string | number | null
  local_dir?: string
  pinned_catalog_msg_id?: number
  created_at: number
}

export type NodeKind = 'folder' | 'file' | 'zip64_backup'

export interface RemoteSegment {
  index: number
  offset: number
  size: number
  sha256: string
  file_name: string
  telegram_msg_id?: number
  local_path?: string
}

export interface ArchiveEncryptionMeta {
  algorithm: string
  kdf: string
  iterations: number
  salt_hex: string
  nonce_prefix_hex: string
}

export interface ArchiveManifest {
  format_version: number
  archive_name: string
  segment_size_limit: number
  total_archive_bytes: number
  total_archive_sha256: string
  file_count: number
  dir_count: number
  skipped_count: number
  original_bytes: number
  compressed_payload_bytes: number
  encryption?: ArchiveEncryptionMeta
  segments: Array<{
    index: number
    offset: number
    size: number
    sha256: string
    target?: string
    telegram_msg_id?: number
  }>
}

export interface DriveNode {
  id: string
  vault_id: string
  parent_id?: string | null
  name: string
  kind: NodeKind
  size: number
  stored_size: number
  mime_type: string
  sha256?: string | null
  encrypted: boolean
  starred: boolean
  created_at: number
  modified_at: number
  trashed_at?: number | null
  segments: RemoteSegment[]
  archive_manifest?: ArchiveManifest | null
  source_path?: string | null
}

export interface BreadcrumbItem {
  id: string
  name: string
}

export interface SearchHit {
  node: DriveNode
  matched_entries: string[]
}

export interface DriveStats {
  total_nodes: number
  folder_count: number
  file_count: number
  backup_count: number
  trashed_count: number
  original_bytes: number
  stored_bytes: number
  saved_bytes: number
}

export interface ArchiveEntrySummary {
  path: string
  is_dir: boolean
  size: number
  compressed_size: number
  mtime: number
  ctime: number
}

export interface AccountSummary {
  user_id: number
  first_name: string
  last_name?: string | null
  username?: string | null
  phone?: string | null
  is_premium: boolean
}

export interface TelegramDialogInfo {
  peer_id: number
  access_hash?: string | number | null
  title: string
  kind: VaultKind
  username?: string | null
}

export interface CheckpointSummary {
  job_key: string
  vault_id: string
  archive_name: string
  source_path: string
  segment_mb: number
  codec: string
  level: number
  encrypted: boolean
  can_resume: boolean
  uploaded_segments: number
  uploaded_bytes: number
  total_source_bytes: number
  total_source_files: number
  updated_at: number
  running: boolean
}

export interface StorageCategorySlice {
  id: 'photos' | 'videos' | 'audio' | 'documents' | 'archives' | 'other' | string
  count: number
  bytes: number
  percentage: number
}

export interface VaultStorageSummary {
  vault_id: string
  name: string
  kind: VaultKind
  original_bytes: number
  stored_bytes: number
  file_count: number
  folder_count: number
  backup_count: number
  segment_count: number
  encrypted_count: number
  trashed_count: number
  trashed_bytes: number
  in_progress_bytes: number
  in_progress_segments: number
  in_progress_count: number
}

export interface StorageOverview {
  active_vault_id?: string | null
  total_cloud_original_bytes: number
  total_cloud_stored_bytes: number
  total_in_progress_bytes: number
  total_in_progress_segments: number
  total_files: number
  total_folders: number
  total_backups: number
  total_segments: number
  total_encrypted: number
  total_trashed_count: number
  total_trashed_bytes: number
  categories: StorageCategorySlice[]
  vaults: VaultStorageSummary[]
  largest_items: DriveNode[]
}

export interface StorageOverviewResponse {
  overview: StorageOverview
  local_disk: {
    data_dir: string
    staging_bytes: number
    local_vault_bytes: number
    webview_bytes: number
    catalog_bytes: number
    drives: FsDriveInfo[]
  }
  checkpoints: CheckpointSummary[]
}

export interface StatusResponse {
  version: string
  telegram_configured: boolean
  telegram_authorized: boolean
  saved_api_id?: number | null
  saved_api_hash_hint?: string | null
  account?: AccountSummary | null
  vaults: Vault[]
  active_jobs: JobInfo[]
  checkpoints_count: number
  checkpoints?: CheckpointSummary[]
}

export type JobKind = 'zero_disk_backup' | 'restore_backup' | 'file_upload' | 'direct_upload'
export type JobState = 'running' | 'completed' | 'failed' | 'cancelled'

export interface JobInfo {
  id: string
  job_key?: string | null
  kind: JobKind
  title: string
  vault_id: string
  state: JobState
  stage?: string
  phase: string
  current_entry: string
  files_processed: number
  files_total?: number
  dirs_processed: number
  dirs_total?: number
  bytes_processed: number
  bytes_total: number
  bytes_uploaded?: number
  archive_bytes: number
  current_segment: number
  segments_completed?: number
  total_segments: number
  resumed_segments: number
  active_segment_index?: number
  active_segment_sent?: number
  active_segment_total?: number
  speed_bps: number
  upload_speed_bps?: number
  eta_seconds?: number | null
  started_at: number
  finished_at?: number | null
  error?: string | null
  result_node_id?: string | null
}

export interface FsDriveInfo {
  name: string
  path: string
  free_bytes: number
  total_bytes: number
}

export interface FsEntry {
  name: string
  path: string
  is_dir: boolean
  size: number
}

export interface DroppedPathInfo {
  path: string
  name: string
  is_dir: boolean
  size: number
}

export interface FsBrowseResponse {
  current_path: string
  parent_path?: string | null
  drives: FsDriveInfo[]
  entries: FsEntry[]
}

export interface QrChallenge {
  login_url: string
  svg: string
  expires_at: number
}

export type QrPollResponse =
  | { status: 'pending'; challenge: QrChallenge }
  | { status: 'authorized'; account: AccountSummary }
  | { status: 'password_required'; hint?: string | null }

export type CredentialsVerifyResponse =
  | { status: 'ready'; api_id: number; api_hash_hint: string; initial_qr: QrChallenge }
  | { status: 'authorized'; api_id: number; account: AccountSummary }
  | { status: 'password_required'; api_id: number; hint?: string | null }

export interface SentCodeInfo {
  phone: string
  delivery: 'app' | 'sms' | 'call' | 'email' | 'email_setup' | 'fragment' | 'unknown'
  next_delivery?: string | null
  code_length: number
  timeout_seconds: number
  email_pattern?: string | null
}

export type PhoneCodeStartResponse =
  | { status: 'code_sent'; sent_code: SentCodeInfo }
  | { status: 'authorized'; account: AccountSummary }
  | { status: 'password_required'; hint?: string | null }

export interface ChannelScanReport {
  messages_scanned: number
  imported_senapati: number
  imported_mahmud: number
  imported_streamvault: number
  imported_raw_media: number
  total_added: number
}

export interface OrphanSegmentItem {
  message_id: number
  file_name: string
  size: number
  uploaded_at: number
  kind: 'zip64_segment' | 'e2ee_segment' | 'e2ee_file' | 'manifest' | string
  seg_index?: number | null
  sha256?: string | null
  in_checkpoint: boolean
  checkpoint_name?: string | null
}

export interface OrphanScanReport {
  messages_scanned: number
  orphan_count: number
  orphan_bytes: number
  checkpoint_count: number
  checkpoint_bytes: number
  items: OrphanSegmentItem[]
}

export type AppIconId =
  | 'classic'
  | 'light'
  | 'midnight'
  | 'glass'
  | 'clay'
  | 'neon'
  | 'blueprint'
  | 'paper'
  | 'pixel'
  | 'sunset'
  | 'aurora'
  | 'gold'

export type ThemeColorId =
  | 'blue'
  | 'teal'
  | 'green'
  | 'yellow'
  | 'orange'
  | 'red'
  | 'pink'
  | 'purple'
  | 'indigo'
  | 'brown'

export type ColorStyleId = 'vibrant' | 'tonal' | 'expressive' | 'monochrome'
export type ThemeModeId = 'system' | 'light' | 'dark' | 'amoled'

export interface AppSettings {
  app_icon: AppIconId
  theme_color: ThemeColorId
  color_style: ColorStyleId
  theme_mode: ThemeModeId
  language: 'vi' | 'en'
  liquid_glass: boolean
  mica_background: boolean
  compact_layout: boolean
  default_view: 'list' | 'grid'
  grid_columns: number

  default_upload_mode: 'direct' | 'zip64'
  default_segment_mb: number
  default_codec: 'auto' | 'store' | 'deflate'
  default_deflate_level: number
  auto_resume_checkpoints: boolean
  default_encrypt_backups: boolean

  interop_mahmud_captions: boolean
  interop_senapati_index: boolean
  channel_scan_limit: number

  stream_chunk_mb: number
  autoplay_preview: boolean
  background_audio: boolean
  trash_auto_clear_days: number

  notify_on_complete: boolean
  notify_on_error: boolean

  app_lock_enabled: boolean

  upload_workers: number
  download_workers?: number
  max_retries: number
  proxy_url?: string | null
  dns_mode?: 'system' | 'cloudflare' | 'google' | 'quad9' | 'custom'
  custom_dns?: string | null
  vpn_mode?: 'none' | 'system' | 'custom'
  vpn_endpoint?: string | null
}

export type SettingsPatch = Partial<AppSettings> & { new_pin?: string }

export interface StorageUsageResponse {
  data_dir: string
  staging_bytes: number
  local_vault_bytes: number
  webview_bytes: number
  catalog_bytes: number
  checkpoints_count: number
}
