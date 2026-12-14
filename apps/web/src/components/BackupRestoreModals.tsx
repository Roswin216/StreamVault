import { useEffect, useState } from 'react'
import { FolderOpen, Loader2, Lock, X } from 'lucide-react'
import { api } from '../api'
import type { Lang } from '../i18n'
import { dict, fmtBytes } from '../i18n'
import type { DriveNode, JobInfo, Vault } from '../types'
import { FolderBrowserModal } from './FolderBrowserModal'

interface BackupProps {
  open: boolean
  lang: Lang
  vaults: Vault[]
  activeVaultId: string
  currentParentId: string | null
  defaultSegmentMb?: number
  defaultCodec?: 'auto' | 'store' | 'deflate'
  defaultResume?: boolean
  onStarted: (job: JobInfo) => void
  onClose: () => void
}

const SEGMENT_PRESETS = [16, 64, 128, 256, 512, 1900]

export function BackupModal({
  open,
  lang,
  vaults,
  activeVaultId,
  currentParentId,
  defaultSegmentMb = 256,
  defaultCodec = 'auto',
  defaultResume = true,
  onStarted,
  onClose,
}: BackupProps) {
  const t = dict[lang]
  const [sourcePath, setSourcePath] = useState('')
  const [archiveName, setArchiveName] = useState('')
  const [vaultId, setVaultId] = useState(activeVaultId)
  const [segmentMb, setSegmentMb] = useState(defaultSegmentMb)
  const [codec, setCodec] = useState<'auto' | 'store' | 'deflate'>(defaultCodec)
  const [passphrase, setPassphrase] = useState('')
  const [resume, setResume] = useState(defaultResume)
  const [browseOpen, setBrowseOpen] = useState(false)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (open) {
      setVaultId(activeVaultId)
      setSegmentMb(defaultSegmentMb)
      setCodec(defaultCodec)
      setResume(defaultResume)
    }
  }, [open, activeVaultId, defaultSegmentMb, defaultCodec, defaultResume])

  if (!open) return null

  const handleSelectFolder = (p: string) => {
    setSourcePath(p)
    const parts = p.replace(/[\\/]+$/, '').split(/[\\/]/)
    const base = parts[parts.length - 1]
    if (base && !archiveName) setArchiveName(base)
  }

  const submit = async () => {
    setError(null)
    if (!sourcePath.trim()) {
      setError('Vui lòng chọn thư mục nguồn')
      return
    }
    const name =
      archiveName.trim() ||
      sourcePath.replace(/[\\/]+$/, '').split(/[\\/]/).pop() ||
      'streamvault_backup'

    setLoading(true)
    try {
      const job = await api.startBackup({
        vault_id: vaultId || activeVaultId,
        parent_id: (vaultId || activeVaultId) === activeVaultId ? currentParentId : null,
        source_path: sourcePath.trim(),
        archive_name: name,
        segment_mb: segmentMb,
        codec,
        level: 4,
        encryption_passphrase: passphrase.trim() || undefined,
        resume,
      })
      onStarted(job)
      onClose()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setLoading(false)
    }
  }

  return (
    <>
      <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/55 p-4">
        <div className="w-full max-w-xl overflow-hidden rounded-3xl border border-border bg-surface shadow-2xl">
          <div className="flex items-center justify-between px-6 py-4">
            <div>
              <h3 className="text-[17px] font-medium text-foreground">{t.zeroDiskBackup}</h3>
              <p className="mt-0.5 text-xs text-muted-foreground">{t.zeroDiskSub}</p>
            </div>
            <button
              onClick={onClose}
              className="rounded-full p-2 text-muted-foreground hover:bg-hover hover:text-foreground"
            >
              <X className="h-4 w-4" />
            </button>
          </div>

          <div className="space-y-4 px-6 pb-5">
            {error && (
              <div className="rounded-xl bg-destructive/10 px-3.5 py-2 text-xs text-destructive">
                {error}
              </div>
            )}

            <div>
              <label className="mb-1.5 block text-xs font-medium text-muted-foreground">
                {t.sourceFolder}
              </label>
              <div className="flex gap-2">
                <input
                  value={sourcePath}
                  onChange={(e) => setSourcePath(e.target.value)}
                  placeholder="C:\Users\Public\Documents\MyBackup"
                  className="flex-1 rounded-xl border border-border bg-card px-3.5 py-2 font-mono text-xs focus:border-primary focus:outline-none"
                />
                <button
                  type="button"
                  onClick={() => setBrowseOpen(true)}
                  className="flex items-center gap-1.5 rounded-xl border border-border bg-card px-3.5 py-2 text-xs font-medium hover:bg-hover"
                >
                  <FolderOpen className="h-4 w-4 text-muted-foreground" />
                  {t.browseFolder}
                </button>
              </div>
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className="mb-1.5 block text-xs font-medium text-muted-foreground">
                  {t.archiveName}
                </label>
                <input
                  value={archiveName}
                  onChange={(e) => setArchiveName(e.target.value)}
                  placeholder="my_documents_backup"
                  className="w-full rounded-xl border border-border bg-card px-3.5 py-2 text-xs focus:border-primary focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1.5 block text-xs font-medium text-muted-foreground">
                  {t.targetVault}
                </label>
                <select
                  value={vaultId || activeVaultId}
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
            </div>

            <div className="rounded-2xl border border-border bg-muted/50 p-3.5">
              <div className="mb-2 flex items-center justify-between text-xs">
                <span className="font-medium text-foreground">{t.segmentRam}</span>
                <span className="font-mono text-[11px] text-muted-foreground tabular-nums">
                  {t.peakRam}: ~{fmtBytes(segmentMb * 2 * 1024 * 1024)}
                </span>
              </div>
              <div className="grid grid-cols-6 gap-1.5">
                {SEGMENT_PRESETS.map((mb) => (
                  <button
                    key={mb}
                    type="button"
                    onClick={() => setSegmentMb(mb)}
                    className={`rounded-full py-1.5 font-mono text-xs font-medium transition ${
                      segmentMb === mb
                        ? 'bg-accent text-accent-foreground'
                        : 'bg-card text-muted-foreground hover:bg-hover hover:text-foreground'
                    }`}
                  >
                    {mb >= 1024 ? `${(mb / 1024).toFixed(1)}G` : `${mb}M`}
                  </button>
                ))}
              </div>
            </div>

            <div>
              <label className="mb-1.5 block text-xs font-medium text-muted-foreground">
                {t.codecLabel}
              </label>
              <select
                value={codec}
                onChange={(e) => setCodec(e.target.value as 'auto' | 'store' | 'deflate')}
                className="w-full rounded-xl border border-border bg-card px-3 py-2 text-xs focus:border-primary focus:outline-none"
              >
                <option value="auto">{t.codecAuto}</option>
                <option value="store">{t.codecStore}</option>
                <option value="deflate">{t.codecDeflate}</option>
              </select>
            </div>

            <div>
              <label className="mb-1.5 flex items-center gap-1.5 text-xs font-medium text-muted-foreground">
                <Lock className="h-3.5 w-3.5" />
                {t.e2eeLabel}
              </label>
              <input
                type="password"
                value={passphrase}
                onChange={(e) => setPassphrase(e.target.value)}
                placeholder={t.e2eePlaceholder}
                className="w-full rounded-xl border border-border bg-card px-3.5 py-2 text-xs focus:border-primary focus:outline-none"
              />
            </div>

            <label className="flex cursor-pointer items-center gap-2.5 text-xs text-muted-foreground">
              <input
                type="checkbox"
                checked={resume}
                onChange={(e) => setResume(e.target.checked)}
                className="h-4 w-4 rounded accent-[#0b57d0]"
              />
              Tự nối tiếp từ checkpoint (bỏ qua các mảnh đã đẩy lên Telegram)
            </label>
          </div>

          <div className="flex items-center justify-end gap-2 border-t border-border px-6 py-3.5">
            <button
              onClick={onClose}
              className="rounded-full px-4 py-2 text-xs font-medium text-primary hover:bg-hover"
            >
              {t.cancel}
            </button>
            <button
              disabled={loading || !sourcePath.trim()}
              onClick={() => void submit()}
              className="flex items-center gap-2 rounded-full bg-primary px-5 py-2 text-xs font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-40"
            >
              {loading && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {t.startBackup}
            </button>
          </div>
        </div>
      </div>

      <FolderBrowserModal
        open={browseOpen}
        title={t.sourceFolder}
        initialPath={sourcePath}
        onSelect={handleSelectFolder}
        onClose={() => setBrowseOpen(false)}
      />
    </>
  )
}

interface RestoreProps {
  node: DriveNode | null
  lang: Lang
  onStarted: (job: JobInfo) => void
  onClose: () => void
}

export function RestoreModal({ node, lang, onStarted, onClose }: RestoreProps) {
  const t = dict[lang]
  const [outputDir, setOutputDir] = useState('')
  const [passphrase, setPassphrase] = useState('')
  const [browseOpen, setBrowseOpen] = useState(false)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)

  if (!node) return null

  const submit = async () => {
    setError(null)
    if (!outputDir.trim()) {
      setError('Vui lòng chọn thư mục giải nén đích')
      return
    }
    setLoading(true)
    try {
      const job = await api.startRestore({
        node_id: node.id,
        output_dir: outputDir.trim(),
        passphrase: passphrase.trim() || undefined,
      })
      onStarted(job)
      onClose()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setLoading(false)
    }
  }

  return (
    <>
      <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/55 p-4">
        <div className="w-full max-w-lg overflow-hidden rounded-3xl border border-border bg-surface shadow-2xl">
          <div className="flex items-center justify-between px-6 py-4">
            <div>
              <h3 className="text-[17px] font-medium text-foreground">{t.restoreNtfs}</h3>
              <p className="mt-0.5 text-xs text-muted-foreground">{node.name}</p>
            </div>
            <button
              onClick={onClose}
              className="rounded-full p-2 text-muted-foreground hover:bg-hover hover:text-foreground"
            >
              <X className="h-4 w-4" />
            </button>
          </div>

          <div className="space-y-4 px-6 pb-5">
            {error && (
              <div className="rounded-xl bg-destructive/10 px-3.5 py-2 text-xs text-destructive">
                {error}
              </div>
            )}

            <p className="text-xs leading-relaxed text-muted-foreground">
              Giải nén trực tiếp từ {node.segments.length} mảnh đã xác thực SHA-256 &amp; CRC-32, giữ
              nguyên cây thư mục (kể cả thư mục rỗng) và toàn bộ CreationTime / LastWriteTime /
              LastAccessTime NTFS (100 ns).
            </p>

            <div>
              <label className="mb-1.5 block text-xs font-medium text-muted-foreground">
                {t.restoreDest}
              </label>
              <div className="flex gap-2">
                <input
                  value={outputDir}
                  onChange={(e) => setOutputDir(e.target.value)}
                  placeholder="C:\Users\Public\Downloads\Restored"
                  className="flex-1 rounded-xl border border-border bg-card px-3.5 py-2 font-mono text-xs focus:border-primary focus:outline-none"
                />
                <button
                  type="button"
                  onClick={() => setBrowseOpen(true)}
                  className="flex items-center gap-1.5 rounded-xl border border-border bg-card px-3.5 py-2 text-xs font-medium hover:bg-hover"
                >
                  <FolderOpen className="h-4 w-4 text-muted-foreground" />
                  {t.browseFolder}
                </button>
              </div>
            </div>

            {node.encrypted && (
              <div>
                <label className="mb-1.5 flex items-center gap-1.5 text-xs font-medium text-foreground">
                  <Lock className="h-3.5 w-3.5 text-primary" />
                  Mật khẩu giải mã AES-256-GCM
                </label>
                <input
                  type="password"
                  value={passphrase}
                  onChange={(e) => setPassphrase(e.target.value)}
                  placeholder="Nhập mật khẩu mã hóa"
                  className="w-full rounded-xl border border-border bg-card px-3.5 py-2 text-xs focus:border-primary focus:outline-none"
                />
              </div>
            )}
          </div>

          <div className="flex items-center justify-end gap-2 border-t border-border px-6 py-3.5">
            <button
              onClick={onClose}
              className="rounded-full px-4 py-2 text-xs font-medium text-primary hover:bg-hover"
            >
              {t.cancel}
            </button>
            <button
              disabled={loading || !outputDir.trim() || (node.encrypted && !passphrase)}
              onClick={() => void submit()}
              className="flex items-center gap-2 rounded-full bg-primary px-5 py-2 text-xs font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-40"
            >
              {loading && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {t.startRestore}
            </button>
          </div>
        </div>
      </div>

      <FolderBrowserModal
        open={browseOpen}
        title={t.restoreDest}
        initialPath={outputDir}
        onSelect={setOutputDir}
        onClose={() => setBrowseOpen(false)}
      />
    </>
  )
}
