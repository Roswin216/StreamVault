import { useEffect, useState } from 'react'
import { Copy, FolderOpen, FolderUp, KeyRound, Loader2, Lock, ShieldCheck, Trash2, Upload, X } from 'lucide-react'
import { api } from '../api'
import type { Lang } from '../i18n'
import type { AppSettings, JobInfo, Vault } from '../types'
import { FolderBrowserModal } from './FolderBrowserModal'

function genDirectKey(): string {
  const alphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*'
  const bytes = new Uint8Array(24)
  crypto.getRandomValues(bytes)
  return Array.from(bytes, (b) => alphabet[b % alphabet.length]).join('')
}

interface Props {
  open: boolean
  lang: Lang
  vaults: Vault[]
  activeVaultId: string
  currentParentId: string | null
  settings: AppSettings
  onStarted: (job: JobInfo) => void
  onClose: () => void
}

export function DirectUploadModal({
  open,
  lang,
  vaults,
  activeVaultId,
  currentParentId,
  settings,
  onStarted,
  onClose,
}: Props) {
  const isVi = lang === 'vi'
  const [paths, setPaths] = useState<string[]>([])
  const [manualInput, setManualInput] = useState('')
  const [vaultId, setVaultId] = useState(activeVaultId)
  const [includeRootFolder, setIncludeRootFolder] = useState(true)
  const [interopMahmud, setInteropMahmud] = useState(settings.interop_mahmud_captions)
  const [interopSenapati, setInteropSenapati] = useState(settings.interop_senapati_index)
  const [e2eePass, setE2eePass] = useState('')
  const [e2eeConfirm, setE2eeConfirm] = useState('')
  const [showKey, setShowKey] = useState(false)
  const [copiedKey, setCopiedKey] = useState(false)
  const [browseOpen, setBrowseOpen] = useState(false)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!open) return
    setVaultId(activeVaultId)
    setInteropMahmud(settings.interop_mahmud_captions)
    setInteropSenapati(settings.interop_senapati_index)
    setCopiedKey(false)
    setError(null)
  }, [open, activeVaultId, settings.interop_mahmud_captions, settings.interop_senapati_index])

  if (!open) return null

  const addManualPath = () => {
    const clean = manualInput.trim().replace(/^"+|"+$/g, '')
    if (!clean) return
    setPaths((prev) => (prev.includes(clean) ? prev : [...prev, clean]))
    setManualInput('')
    setError(null)
  }

  const submit = async () => {
    const finalPaths =
      paths.length > 0
        ? paths
        : manualInput.trim()
          ? [manualInput.trim().replace(/^"+|"+$/g, '')]
          : []
    if (finalPaths.length === 0) {
      setError(
        isVi
          ? 'Vui lòng chọn ít nhất một tệp hoặc thư mục trên máy.'
          : 'Please select at least one file or folder from your computer.'
      )
      return
    }
    const cleanPass = e2eePass.trim()
    if (cleanPass && cleanPass !== e2eeConfirm.trim()) {
      setError(
        isVi
          ? 'Mật khẩu mã hóa đầu cuối xác nhận chưa khớp!'
          : 'Confirmation E2EE passphrase does not match!'
      )
      return
    }
    setLoading(true)
    setError(null)
    try {
      const targetVault = vaultId || activeVaultId
      const job = await api.startDirectUpload({
        vault_id: targetVault,
        parent_id: targetVault === activeVaultId ? currentParentId : null,
        paths: finalPaths,
        include_root_folder: includeRootFolder,
        interop_mahmud: cleanPass ? false : interopMahmud,
        interop_senapati: cleanPass ? false : interopSenapati,
        encryption_passphrase: cleanPass || undefined,
      })
      setPaths([])
      setManualInput('')
      setE2eePass('')
      setE2eeConfirm('')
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
            <div className="flex items-center gap-3">
              <div className="flex h-10 w-10 items-center justify-center rounded-full bg-primary/15 text-primary">
                <FolderUp className="h-5 w-5" />
              </div>
              <div>
                <h3 className="text-[17px] font-medium text-foreground">
                  {isVi
                    ? 'Tải tệp / thư mục trực tiếp (Không nén)'
                    : 'Direct Uncompressed Upload'}
                </h3>
                <p className="mt-0.5 text-xs text-muted-foreground">
                  {isVi
                    ? 'Tải nguyên từng tệp & cấu trúc thư mục lên Telegram, xem và tải được ngay từ cả 2 app TeleDrive.'
                    : 'Upload individual files & folder trees without ZIP archiving — directly readable in both TeleDrive apps.'}
                </p>
              </div>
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

            {/* Path selector */}
            <div>
              <label className="mb-1.5 block text-xs font-medium text-muted-foreground">
                {isVi ? 'Chọn tệp hoặc thư mục từ ổ cứng' : 'Select files or folders from disk'}
              </label>
              <div className="flex gap-2">
                <input
                  value={manualInput}
                  onChange={(e) => setManualInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') {
                      e.preventDefault()
                      addManualPath()
                    }
                  }}
                  placeholder={
                    isVi
                      ? 'C:\\Users\\Public\\Pictures hoặc bấm Chọn trên máy...'
                      : 'C:\\Users\\Public\\Pictures or click Browse...'
                  }
                  className="flex-1 rounded-xl border border-border bg-card px-3.5 py-2 font-mono text-xs focus:border-primary focus:outline-none"
                />
                <button
                  type="button"
                  onClick={() => setBrowseOpen(true)}
                  className="flex items-center gap-1.5 rounded-xl border border-border bg-card px-3.5 py-2 text-xs font-medium hover:bg-hover"
                >
                  <FolderOpen className="h-4 w-4 text-primary" />
                  {isVi ? 'Chọn trên máy' : 'Browse'}
                </button>
              </div>

              {paths.length > 0 && (
                <div className="mt-2.5 max-h-36 divide-y divide-border overflow-y-auto rounded-2xl border border-border bg-card">
                  {paths.map((p) => (
                    <div
                      key={p}
                      className="flex items-center justify-between gap-2 px-3.5 py-2 text-xs"
                    >
                      <span className="truncate font-mono text-foreground">{p}</span>
                      <button
                        type="button"
                        onClick={() => setPaths((prev) => prev.filter((x) => x !== p))}
                        className="rounded-full p-1 text-muted-foreground hover:bg-hover hover:text-destructive"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>

            {/* Destination Vault */}
            <div>
              <label className="mb-1.5 block text-xs font-medium text-muted-foreground">
                {isVi ? 'Kho lưu trữ đích' : 'Destination Vault'}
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

            {/* Zero-Knowledge E2EE for Direct Upload */}
            <div className="space-y-2 rounded-2xl border border-border bg-muted/40 p-3.5 text-xs">
              <div className="flex items-center justify-between gap-2">
                <span className="flex items-center gap-1.5 font-medium text-foreground">
                  <Lock className="h-3.5 w-3.5 text-primary" />
                  {isVi
                    ? 'Mã hóa đầu cuối Zero-Knowledge (Tùy chọn)'
                    : 'Zero-Knowledge E2EE Encryption (Optional)'}
                </span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => {
                      const k = genDirectKey()
                      setE2eePass(k)
                      setE2eeConfirm(k)
                      setShowKey(true)
                      setCopiedKey(false)
                    }}
                    className="flex items-center gap-1 rounded-full bg-secondary px-2.5 py-1 text-[11px] font-medium text-foreground hover:bg-hover"
                  >
                    <KeyRound className="h-3 w-3" />
                    {isVi ? 'Tạo khóa mạnh' : 'Generate'}
                  </button>
                  {e2eePass && (
                    <button
                      type="button"
                      onClick={() => {
                        void navigator.clipboard.writeText(e2eePass)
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
                  type={showKey ? 'text' : 'password'}
                  value={e2eePass}
                  onChange={(e) => setE2eePass(e.target.value)}
                  placeholder={isVi ? 'Để trống nếu không mã hóa' : 'Leave blank for plain upload'}
                  className="w-full rounded-xl border border-border bg-card px-3 py-2 font-mono text-xs focus:border-primary focus:outline-none"
                />
                <input
                  type={showKey ? 'text' : 'password'}
                  value={e2eeConfirm}
                  onChange={(e) => setE2eeConfirm(e.target.value)}
                  placeholder={isVi ? 'Nhập lại mật khẩu xác nhận' : 'Confirm passphrase'}
                  className="w-full rounded-xl border border-border bg-card px-3 py-2 font-mono text-xs focus:border-primary focus:outline-none"
                />
              </div>
              <div className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-emerald-500" />
                <span>
                  {isVi
                    ? 'Khi bật E2EE: tệp được mã hóa AES-256-GCM (600k PBKDF2) theo khối 4 MiB, đổi tên ngẫu nhiên sv_*.bin và không gửi caption rõ lên kênh Telegram.'
                    : 'When enabled: encrypts streaming 4 MiB AES-256-GCM chunks, blinds filename to sv_*.bin, and hides metadata captions from Telegram.'}
                </span>
              </div>
            </div>

            {/* Interop & Folder options */}
            <div className="space-y-2.5 rounded-2xl border border-border bg-muted/40 p-3.5 text-xs">
              <label className="flex cursor-pointer items-center gap-2.5 text-foreground">
                <input
                  type="checkbox"
                  checked={includeRootFolder}
                  onChange={(e) => setIncludeRootFolder(e.target.checked)}
                  className="h-4 w-4 rounded accent-[var(--primary)]"
                />
                <span>
                  {isVi
                    ? 'Giữ nguyên thư mục gốc khi tải cả thư mục'
                    : 'Keep root folder name when uploading directories'}
                </span>
              </label>

              {!e2eePass.trim() && (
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
                        ? 'Ghi caption chuẩn td1: (tương thích 100% Mahmud0808/TeleDrive)'
                        : 'Write td1: captions (100% compatible with Mahmud0808/TeleDrive)'}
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
                        ? 'Đồng bộ teledrive_index gz: (tương thích 100% senapati484/teledrive)'
                        : 'Sync teledrive_index gz: (100% compatible with senapati484/teledrive)'}
                    </span>
                  </label>
                </>
              )}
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
              disabled={loading || (paths.length === 0 && !manualInput.trim())}
              onClick={() => void submit()}
              className="flex items-center gap-2 rounded-full bg-primary px-5 py-2 text-xs font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-40"
            >
              {loading ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Upload className="h-3.5 w-3.5" />
              )}
              <span>{isVi ? 'Tải lên trực tiếp' : 'Start Direct Upload'}</span>
            </button>
          </div>
        </div>
      </div>

      <FolderBrowserModal
        open={browseOpen}
        mode="multi"
        title={isVi ? 'Chọn tệp hoặc thư mục cần tải lên' : 'Select Files or Folders'}
        initialPath={manualInput}
        onSelect={(p) => setPaths((prev) => (prev.includes(p) ? prev : [...prev, p]))}
        onSelectMultiple={(picked) =>
          setPaths((prev) => Array.from(new Set([...prev, ...picked])))
        }
        onClose={() => setBrowseOpen(false)}
      />
    </>
  )
}
