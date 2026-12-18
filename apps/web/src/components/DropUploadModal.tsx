import { useEffect, useMemo, useRef, useState } from 'react'
import {
  Archive,
  Copy,
  File as FileIcon,
  Folder,
  FolderUp,
  KeyRound,
  Loader2,
  Lock,
  ShieldCheck,
  Trash2,
  Upload,
  X,
} from 'lucide-react'
import { api } from '../api'
import type { Lang } from '../i18n'
import { fmtBytes } from '../i18n'
import type { AppSettings, DroppedPathInfo, JobInfo, Vault } from '../types'

function generatePassphrase(): string {
  const alphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*'
  const bytes = new Uint8Array(24)
  crypto.getRandomValues(bytes)
  return Array.from(bytes, (b) => alphabet[b % alphabet.length]).join('')
}

const SEGMENT_PRESETS = [16, 32, 64, 128, 256, 512, 1024]

interface Props {
  open: boolean
  lang: Lang
  items: DroppedPathInfo[]
  vaults: Vault[]
  targetVaultId: string
  targetParentId: string | null
  targetFolderName: string
  settings: AppSettings
  onJobsStarted: (jobs: JobInfo[]) => void
  onClose: () => void
}

export function DropUploadModal({
  open,
  lang,
  items: initialItems,
  vaults,
  targetVaultId,
  targetParentId,
  targetFolderName,
  settings,
  onJobsStarted,
  onClose,
}: Props) {
  const isVi = lang === 'vi'
  const [items, setItems] = useState<DroppedPathInfo[]>(initialItems)
  const [vaultId, setVaultId] = useState(targetVaultId)
  const [mode, setMode] = useState<'zip64' | 'direct'>('zip64')
  const [bundleMode, setBundleMode] = useState<'separate' | 'combined'>('separate')
  const [combinedName, setCombinedName] = useState('dropped_backup')
  const [segmentMb, setSegmentMb] = useState(settings.default_segment_mb)
  const [codec, setCodec] = useState<'auto' | 'store' | 'deflate'>(settings.default_codec)
  const [includeRootFolder, setIncludeRootFolder] = useState(true)
  const [interopMahmud, setInteropMahmud] = useState(settings.interop_mahmud_captions)
  const [interopSenapati, setInteropSenapati] = useState(settings.interop_senapati_index)
  const [passphrase, setPassphrase] = useState('')
  const [confirmPass, setConfirmPass] = useState('')
  const [showPass, setShowPass] = useState(false)
  const [copiedKey, setCopiedKey] = useState(false)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const settingsRef = useRef(settings)
  settingsRef.current = settings

  useEffect(() => {
    if (!open) return
    const s = settingsRef.current
    setItems(initialItems)
    setVaultId(targetVaultId)
    setMode(initialItems.some((i) => i.is_dir) ? 'zip64' : 'direct')
    setBundleMode('separate')
    setCombinedName(
      initialItems.length === 1
        ? initialItems[0].name
        : initialItems[0]?.name
          ? `${initialItems[0].name}_va_${initialItems.length - 1}_muc`
          : 'streamvault_backup'
    )
    setSegmentMb(s.default_segment_mb)
    setCodec(s.default_codec)
    setInteropMahmud(s.interop_mahmud_captions)
    setInteropSenapati(s.interop_senapati_index)
    setPassphrase('')
    setConfirmPass('')
    setShowPass(false)
    setCopiedKey(false)
    setError(null)
  }, [open, initialItems, targetVaultId])

  const counts = useMemo(() => {
    const dirs = items.filter((i) => i.is_dir).length
    const files = items.length - dirs
    const separateJobs = dirs + (files > 0 ? 1 : 0)
    return { dirs, files, separateJobs }
  }, [items])

  if (!open) return null

  const submit = async () => {
    setError(null)
    if (items.length === 0) {
      setError(isVi ? 'Không còn mục nào để tải lên.' : 'No items selected.')
      return
    }
    const cleanPass = passphrase.trim()
    if (cleanPass && cleanPass !== confirmPass.trim()) {
      setError(
        isVi
          ? 'Mật khẩu mã hóa đầu cuối xác nhận chưa khớp!'
          : 'Confirmation passphrase does not match!'
      )
      return
    }

    const effectiveVault = vaultId || targetVaultId
    const effectiveParent = effectiveVault === targetVaultId ? targetParentId : null

    setLoading(true)
    const started: JobInfo[] = []
    try {
      if (mode === 'direct') {
        const job = await api.startDirectUpload({
          vault_id: effectiveVault,
          parent_id: effectiveParent,
          paths: items.map((i) => i.path),
          include_root_folder: includeRootFolder,
          interop_mahmud: cleanPass ? false : interopMahmud,
          interop_senapati: cleanPass ? false : interopSenapati,
          encryption_passphrase: cleanPass || undefined,
        })
        started.push(job)
      } else if (bundleMode === 'combined' || items.length === 1) {
        const name = combinedName.trim() || items[0].name || 'streamvault_backup'
        const job = await api.startBackup({
          vault_id: effectiveVault,
          parent_id: effectiveParent,
          source_path: items[0].path,
          source_paths: items.length > 1 ? items.map((i) => i.path) : undefined,
          archive_name: name,
          segment_mb: segmentMb,
          codec,
          level: settings.default_deflate_level,
          encryption_passphrase: cleanPass || undefined,
          resume: settings.auto_resume_checkpoints,
        })
        started.push(job)
      } else {
        const dirItems = items.filter((i) => i.is_dir)
        const fileItems = items.filter((i) => !i.is_dir)
        for (const dir of dirItems) {
          const job = await api.startBackup({
            vault_id: effectiveVault,
            parent_id: effectiveParent,
            source_path: dir.path,
            archive_name: dir.name || 'folder_backup',
            segment_mb: segmentMb,
            codec,
            level: settings.default_deflate_level,
            encryption_passphrase: cleanPass || undefined,
            resume: settings.auto_resume_checkpoints,
          })
          started.push(job)
        }
        if (fileItems.length > 0) {
          const looseName =
            fileItems.length === 1
              ? fileItems[0].name
              : `dropped_files_${fileItems.length}`
          const job = await api.startBackup({
            vault_id: effectiveVault,
            parent_id: effectiveParent,
            source_path: fileItems[0].path,
            source_paths: fileItems.map((i) => i.path),
            archive_name: looseName,
            segment_mb: segmentMb,
            codec,
            level: settings.default_deflate_level,
            encryption_passphrase: cleanPass || undefined,
            resume: settings.auto_resume_checkpoints,
          })
          started.push(job)
        }
      }

      onClose()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      if (started.length > 0) onJobsStarted(started)
      setLoading(false)
    }
  }

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60 p-4">
      <div className="flex max-h-[90vh] w-full max-w-xl flex-col overflow-hidden rounded-3xl border border-border bg-surface shadow-2xl">
        <div className="flex items-center justify-between border-b border-border px-6 py-4">
          <div>
            <h3 className="text-[17px] font-medium text-foreground">
              {isVi
                ? `Đã nhận ${items.length} mục từ Windows (${counts.dirs} thư mục${counts.files > 0 ? `, ${counts.files} tệp` : ''})`
                : `Dropped ${items.length} items from Explorer`}
            </h3>
            <p className="mt-0.5 text-xs text-muted-foreground">
              {isVi ? 'Đích:' : 'Destination:'}{' '}
              <span className="font-medium text-foreground">{targetFolderName}</span>
            </p>
          </div>
          <button
            onClick={onClose}
            className="rounded-full p-2 text-muted-foreground hover:bg-hover hover:text-foreground"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex-1 space-y-4 overflow-y-auto px-6 py-4">
          {error && (
            <div className="rounded-xl bg-destructive/10 px-3.5 py-2 text-xs text-destructive">
              {error}
            </div>
          )}

          {/* Dropped items preview */}
          <div className="max-h-36 divide-y divide-border overflow-y-auto rounded-2xl border border-border bg-card">
            {items.map((it) => (
              <div
                key={it.path}
                className="flex items-center justify-between gap-2.5 px-3.5 py-2 text-xs"
              >
                <div className="flex min-w-0 items-center gap-2.5">
                  {it.is_dir ? (
                    <Folder className="h-4 w-4 shrink-0 text-primary" />
                  ) : (
                    <FileIcon className="h-4 w-4 shrink-0 text-muted-foreground" />
                  )}
                  <div className="min-w-0">
                    <div className="truncate font-medium text-foreground">{it.name}</div>
                    <div className="truncate font-mono text-[10.5px] text-muted-foreground">
                      {it.path}
                      {!it.is_dir && it.size > 0 ? ` · ${fmtBytes(it.size)}` : ''}
                    </div>
                  </div>
                </div>
                {items.length > 1 && (
                  <button
                    type="button"
                    onClick={() => setItems((prev) => prev.filter((x) => x.path !== it.path))}
                    className="rounded-full p-1 text-muted-foreground hover:bg-hover hover:text-destructive"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>
            ))}
          </div>

          {/* Destination vault selector */}
          <div>
            <label className="mb-1.5 block text-xs font-medium text-muted-foreground">
              {isVi ? 'Kho lưu trữ đích' : 'Destination Vault'}
            </label>
            <select
              value={vaultId || targetVaultId}
              onChange={(e) => setVaultId(e.target.value)}
              className="w-full rounded-xl border border-border bg-card px-3 py-2 text-xs focus:border-primary focus:outline-none"
            >
              {vaults.map((v) => (
                <option key={v.id} value={v.id}>
                  {v.name}
                </option>
              ))}
            </select>
          </div>

          {/* Upload strategy picker */}
          <div className="grid grid-cols-2 gap-2.5">
            <button
              type="button"
              onClick={() => setMode('zip64')}
              className={`flex flex-col items-start gap-1 rounded-2xl border p-3 text-left transition ${
                mode === 'zip64'
                  ? 'border-primary bg-accent/60 ring-1 ring-primary'
                  : 'border-border bg-card hover:bg-hover'
              }`}
            >
              <div className="flex items-center gap-2 text-xs font-medium text-foreground">
                <Archive className="h-4 w-4 text-primary" />
                {isVi ? 'Backup ZIP64 (Nén RAM)' : 'Zero-Disk ZIP64 Backup'}
              </div>
              <div className="text-[11px] text-muted-foreground">
                {isVi
                  ? '0 MB ổ tạm · giữ NTFS 100 ns · cắt mảnh tránh flood'
                  : '0 MB temp disk · full NTFS timestamps'}
              </div>
            </button>

            <button
              type="button"
              onClick={() => setMode('direct')}
              className={`flex flex-col items-start gap-1 rounded-2xl border p-3 text-left transition ${
                mode === 'direct'
                  ? 'border-primary bg-accent/60 ring-1 ring-primary'
                  : 'border-border bg-card hover:bg-hover'
              }`}
            >
              <div className="flex items-center gap-2 text-xs font-medium text-foreground">
                <FolderUp className="h-4 w-4 text-primary" />
                {isVi ? 'Tải trực tiếp (Không nén)' : 'Direct Uncompressed'}
              </div>
              <div className="text-[11px] text-muted-foreground">
                {isVi
                  ? 'Giữ nguyên từng tệp & cây thư mục trên Telegram'
                  : 'Upload individual files & folder tree'}
              </div>
            </button>
          </div>

          {mode === 'zip64' ? (
            <div className="space-y-3 rounded-2xl border border-border bg-muted/45 p-3.5 text-xs">
              {items.length > 1 && (
                <div className="grid grid-cols-2 gap-1.5 rounded-full bg-secondary p-1">
                  <button
                    type="button"
                    onClick={() => setBundleMode('separate')}
                    className={`rounded-full py-1.5 text-[11px] font-medium transition ${
                      bundleMode === 'separate'
                        ? 'bg-surface text-foreground shadow-sm'
                        : 'text-muted-foreground hover:text-foreground'
                    }`}
                  >
                    {isVi
                      ? `Tạo ${counts.separateJobs} bản ZIP64 riêng (xếp hàng RAM)`
                      : `Separate (${counts.separateJobs} ZIP64 jobs)`}
                  </button>
                  <button
                    type="button"
                    onClick={() => setBundleMode('combined')}
                    className={`rounded-full py-1.5 text-[11px] font-medium transition ${
                      bundleMode === 'combined'
                        ? 'bg-surface text-foreground shadow-sm'
                        : 'text-muted-foreground hover:text-foreground'
                    }`}
                  >
                    {isVi ? 'Gộp chung thành 1 bản ZIP64' : 'Combine into 1 ZIP64'}
                  </button>
                </div>
              )}

              {(bundleMode === 'combined' || items.length === 1) && (
                <div>
                  <label className="mb-1 block text-[11px] text-muted-foreground">
                    {isVi ? 'Tên bản ZIP64' : 'Archive name'}
                  </label>
                  <input
                    value={combinedName}
                    onChange={(e) => setCombinedName(e.target.value)}
                    className="w-full rounded-xl border border-border bg-card px-3 py-1.5 text-xs focus:border-primary focus:outline-none"
                  />
                </div>
              )}

              <div>
                <div className="mb-1.5 flex items-center justify-between text-[11px]">
                  <span className="font-medium text-foreground">
                    {isVi ? 'RAM đệm Ping-Pong (×2)' : 'Ping-Pong RAM Buffer (×2)'}
                  </span>
                  <span className="font-mono text-muted-foreground">
                    {isVi ? 'RAM tối đa:' : 'Peak:'} ~{fmtBytes(segmentMb * 2 * 1024 * 1024)}
                  </span>
                </div>
                <div className="grid grid-cols-7 gap-1">
                  {SEGMENT_PRESETS.map((mb) => (
                    <button
                      key={mb}
                      type="button"
                      onClick={() => setSegmentMb(mb)}
                      className={`rounded-full py-1 font-mono text-[11px] font-medium transition ${
                        segmentMb === mb
                          ? 'bg-accent text-accent-foreground'
                          : 'bg-card text-muted-foreground hover:bg-hover hover:text-foreground'
                      }`}
                    >
                      {mb >= 1024 ? `${(mb / 1024).toFixed(0)}G` : `${mb}M`}
                    </button>
                  ))}
                </div>
              </div>

              <div>
                <label className="mb-1 block text-[11px] text-muted-foreground">
                  {isVi ? 'Chế độ nén thông minh' : 'Codec strategy'}
                </label>
                <select
                  value={codec}
                  onChange={(e) => setCodec(e.target.value as 'auto' | 'store' | 'deflate')}
                  className="w-full rounded-xl border border-border bg-card px-3 py-1.5 text-xs focus:border-primary focus:outline-none"
                >
                  <option value="auto">
                    {isVi
                      ? 'Tự động (Store ảnh/video/zip, Deflate text/code)'
                      : 'Auto (Store media, Deflate text)'}
                  </option>
                  <option value="store">
                    {isVi ? 'Store 0% nén (nhanh nhất, nhẹ CPU)' : 'Store only (fastest)'}
                  </option>
                  <option value="deflate">
                    {isVi ? 'Deflate toàn bộ (tiết kiệm dung lượng)' : 'Deflate all'}
                  </option>
                </select>
              </div>
            </div>
          ) : (
            <div className="space-y-2 rounded-2xl border border-border bg-muted/45 p-3.5 text-xs">
              <label className="flex cursor-pointer items-center gap-2.5 text-foreground">
                <input
                  type="checkbox"
                  checked={includeRootFolder}
                  onChange={(e) => setIncludeRootFolder(e.target.checked)}
                  className="h-4 w-4 rounded accent-[var(--primary)]"
                />
                <span>
                  {isVi
                    ? 'Giữ tên thư mục gốc cho mỗi thư mục kéo thả'
                    : 'Keep root folder name for each dropped folder'}
                </span>
              </label>
              {!passphrase.trim() && (
                <>
                  <label className="flex cursor-pointer items-center gap-2.5 text-muted-foreground">
                    <input
                      type="checkbox"
                      checked={interopMahmud}
                      onChange={(e) => setInteropMahmud(e.target.checked)}
                      className="h-4 w-4 rounded accent-[var(--primary)]"
                    />
                    <span>
                      {isVi
                        ? 'Ghi caption chuẩn td1: (tương thích Mahmud0808/TeleDrive)'
                        : 'Write td1: captions (Mahmud0808 interop)'}
                    </span>
                  </label>
                  <label className="flex cursor-pointer items-center gap-2.5 text-muted-foreground">
                    <input
                      type="checkbox"
                      checked={interopSenapati}
                      onChange={(e) => setInteropSenapati(e.target.checked)}
                      className="h-4 w-4 rounded accent-[var(--primary)]"
                    />
                    <span>
                      {isVi
                        ? 'Đồng bộ teledrive_index gz: (tương thích senapati484)'
                        : 'Sync teledrive_index gz: (senapati484 interop)'}
                    </span>
                  </label>
                </>
              )}
            </div>
          )}

          {/* Optional Zero-Knowledge E2EE */}
          <div className="space-y-2 rounded-2xl border border-border bg-muted/40 p-3.5 text-xs">
            <div className="flex items-center justify-between gap-2">
              <span className="flex items-center gap-1.5 font-medium text-foreground">
                <Lock className="h-3.5 w-3.5 text-primary" />
                {isVi
                  ? 'Mã hóa đầu cuối Zero-Knowledge (Tùy chọn)'
                  : 'Zero-Knowledge E2EE (Optional)'}
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    const k = generatePassphrase()
                    setPassphrase(k)
                    setConfirmPass(k)
                    setShowPass(true)
                    setCopiedKey(false)
                  }}
                  className="flex items-center gap-1 rounded-full bg-secondary px-2.5 py-1 text-[11px] font-medium text-foreground hover:bg-hover"
                >
                  <KeyRound className="h-3 w-3" />
                  {isVi ? 'Tạo khóa mạnh' : 'Generate'}
                </button>
                {passphrase && (
                  <button
                    type="button"
                    onClick={() => {
                      void navigator.clipboard.writeText(passphrase)
                      setCopiedKey(true)
                    }}
                    className="flex items-center gap-1 rounded-full bg-secondary px-2.5 py-1 text-[11px] text-muted-foreground hover:bg-hover hover:text-foreground"
                  >
                    <Copy className="h-3 w-3" />
                    {copiedKey ? (isVi ? 'Đã chép' : 'Copied') : isVi ? 'Chép' : 'Copy'}
                  </button>
                )}
              </div>
            </div>
            <div className="grid grid-cols-2 gap-2">
              <input
                type={showPass ? 'text' : 'password'}
                value={passphrase}
                onChange={(e) => setPassphrase(e.target.value)}
                placeholder={isVi ? 'Để trống nếu không mã hóa' : 'Leave blank for plain'}
                className="w-full rounded-xl border border-border bg-card px-3 py-1.5 font-mono text-xs focus:border-primary focus:outline-none"
              />
              <input
                type={showPass ? 'text' : 'password'}
                value={confirmPass}
                onChange={(e) => setConfirmPass(e.target.value)}
                placeholder={isVi ? 'Nhập lại xác nhận' : 'Confirm passphrase'}
                className="w-full rounded-xl border border-border bg-card px-3 py-1.5 font-mono text-xs focus:border-primary focus:outline-none"
              />
            </div>
            <div className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
              <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-emerald-500" />
              <span>
                {isVi
                  ? 'AES-256-GCM (600k PBKDF2) · Ẩn tên tệp thành sv_*.bin và không lộ metadata lên kênh Telegram.'
                  : 'AES-256-GCM (600k PBKDF2) · Blinds filenames & hides metadata from Telegram.'}
              </span>
            </div>
          </div>
        </div>

        <div className="flex items-center justify-end gap-2 border-t border-border px-6 py-3.5">
          <button
            onClick={onClose}
            className="rounded-full px-4 py-2 text-xs font-medium text-primary hover:bg-hover"
          >
            {isVi ? 'Hủy' : 'Cancel'}
          </button>
          <button
            disabled={loading || items.length === 0}
            onClick={() => void submit()}
            className="flex items-center gap-2 rounded-full bg-primary px-5 py-2 text-xs font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-40"
          >
            {loading ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Upload className="h-3.5 w-3.5" />
            )}
            <span>
              {mode === 'zip64'
                ? isVi
                  ? bundleMode === 'separate' && items.length > 1
                    ? `Bắt đầu ${counts.separateJobs} bản Backup ZIP64`
                    : 'Bắt đầu Backup ZIP64'
                  : bundleMode === 'separate' && items.length > 1
                    ? `Start ${counts.separateJobs} ZIP64 Backups`
                    : 'Start ZIP64 Backup'
                : isVi
                  ? `Tải trực tiếp ${items.length} mục`
                  : `Upload ${items.length} items`}
            </span>
          </button>
        </div>
      </div>
    </div>
  )
}
