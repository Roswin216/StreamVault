import { useEffect, useState } from 'react'
import { Copy, FolderOpen, KeyRound, Loader2, Lock, ShieldCheck, X } from 'lucide-react'
import { api } from '../api'
import type { Lang } from '../i18n'
import { dict, fmtBytes } from '../i18n'
import type { DriveNode, JobInfo, Vault } from '../types'
import { FolderBrowserModal } from './FolderBrowserModal'

function generateStrongPassphrase(): string {
  const alphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*'
  const bytes = new Uint8Array(24)
  crypto.getRandomValues(bytes)
  return Array.from(bytes, (b) => alphabet[b % alphabet.length]).join('')
}

function passphraseStrength(pass: string): { score: number; labelVi: string; labelEn: string; cls: string } {
  if (!pass) return { score: 0, labelVi: '', labelEn: '', cls: '' }
  let s = 0
  if (pass.length >= 8) s++
  if (pass.length >= 14) s++
  if (/[A-Z]/.test(pass) && /[a-z]/.test(pass)) s++
  if (/[0-9]/.test(pass) && /[^A-Za-z0-9]/.test(pass)) s++
  if (s <= 1) return { score: s, labelVi: 'Yếu (nên ≥ 12 ký tự)', labelEn: 'Weak', cls: 'text-destructive' }
  if (s === 2) return { score: s, labelVi: 'Trung bình', labelEn: 'Medium', cls: 'text-amber-500' }
  return { score: s, labelVi: 'Mạnh (Zero-Knowledge AES-256-GCM)', labelEn: 'Strong', cls: 'text-emerald-500' }
}

interface BackupProps {
  open: boolean
  lang: Lang
  vaults: Vault[]
  activeVaultId: string
  currentParentId: string | null
  defaultSegmentMb?: number
  defaultCodec?: 'auto' | 'store' | 'deflate'
  defaultDeflateLevel?: number
  defaultResume?: boolean
  onStarted: (job: JobInfo) => void
  onClose: () => void
}

const SEGMENT_PRESETS = [16, 32, 64, 128, 256, 512, 1024]

export function BackupModal({
  open,
  lang,
  vaults,
  activeVaultId,
  currentParentId,
  defaultSegmentMb = 256,
  defaultCodec = 'auto',
  defaultDeflateLevel = 3,
  defaultResume = true,
  onStarted,
  onClose,
}: BackupProps) {
  const t = dict[lang]
  const isVi = lang === 'vi'
  const [sourcePath, setSourcePath] = useState('')
  const [archiveName, setArchiveName] = useState('')
  const [vaultId, setVaultId] = useState(activeVaultId)
  const [segmentMb, setSegmentMb] = useState(defaultSegmentMb)
  const [codec, setCodec] = useState<'auto' | 'store' | 'deflate'>(defaultCodec)
  const [passphrase, setPassphrase] = useState('')
  const [confirmPass, setConfirmPass] = useState('')
  const [showPass, setShowPass] = useState(false)
  const [copiedKey, setCopiedKey] = useState(false)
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
      setCopiedKey(false)
    }
  }, [open, activeVaultId, defaultSegmentMb, defaultCodec, defaultResume])

  if (!open) return null

  const strength = passphraseStrength(passphrase)

  const handleSelectFolder = (p: string) => {
    setSourcePath(p)
    const parts = p.replace(/[\\/]+$/, '').split(/[\\/]/)
    const base = parts[parts.length - 1]
    if (base && !archiveName) setArchiveName(base)
  }

  const submit = async () => {
    setError(null)
    if (!sourcePath.trim()) {
      setError(isVi ? 'Vui lòng chọn thư mục nguồn' : 'Please select a source folder')
      return
    }
    const cleanPass = passphrase.trim()
    if (cleanPass && cleanPass !== confirmPass.trim()) {
      setError(
        isVi
          ? 'Mật khẩu mã hóa đầu cuối xác nhận chưa khớp!'
          : 'Confirmation E2EE passphrase does not match!'
      )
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
        level: defaultDeflateLevel,
        encryption_passphrase: cleanPass || undefined,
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
              <div className="grid grid-cols-7 gap-1.5">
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
                    {mb >= 1024 ? `${(mb / 1024).toFixed(0)}G` : `${mb}M`}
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

            <div className="space-y-2 rounded-2xl border border-border bg-muted/40 p-3.5">
              <div className="flex items-center justify-between gap-2">
                <label className="flex items-center gap-1.5 text-xs font-medium text-foreground">
                  <Lock className="h-3.5 w-3.5 text-primary" />
                  {t.e2eeLabel}
                </label>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => {
                      const k = generateStrongPassphrase()
                      setPassphrase(k)
                      setConfirmPass(k)
                      setShowPass(true)
                      setCopiedKey(false)
                    }}
                    className="flex items-center gap-1 rounded-full bg-secondary px-2.5 py-1 text-[11px] font-medium text-foreground hover:bg-hover"
                  >
                    <KeyRound className="h-3 w-3" />
                    {isVi ? 'Tạo khóa mạnh' : 'Generate key'}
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
                  placeholder={t.e2eePlaceholder}
                  className="w-full rounded-xl border border-border bg-card px-3 py-2 font-mono text-xs focus:border-primary focus:outline-none"
                />
                <input
                  type={showPass ? 'text' : 'password'}
                  value={confirmPass}
                  onChange={(e) => setConfirmPass(e.target.value)}
                  placeholder={isVi ? 'Nhập lại mật khẩu xác nhận' : 'Confirm passphrase'}
                  className="w-full rounded-xl border border-border bg-card px-3 py-2 font-mono text-xs focus:border-primary focus:outline-none"
                />
              </div>
              <div className="flex items-center justify-between text-[11px]">
                <span className="flex items-center gap-1 text-muted-foreground">
                  <ShieldCheck className="h-3.5 w-3.5 text-emerald-500" />
                  {isVi
                    ? 'AES-256-GCM (600k PBKDF2) · Ẩn tên thư mục & dữ liệu khỏi Telegram'
                    : 'AES-256-GCM (600k PBKDF2) · Blinds filenames & data from Telegram'}
                </span>
                {passphrase && (
                  <span className={`font-medium ${strength.cls}`}>
                    {isVi ? strength.labelVi : strength.labelEn}
                  </span>
                )}
              </div>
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
