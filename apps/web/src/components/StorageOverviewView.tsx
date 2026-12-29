import { useCallback, useEffect, useState } from 'react'
import {
  Activity,
  Archive,
  Bookmark,
  ChevronRight,
  Cloud,
  FileText,
  Folder,
  HardDrive,
  Hash,
  Image,
  Lock,
  Music,
  Package,
  RefreshCw,
  Trash2,
  Users,
  Video,
} from 'lucide-react'
import { api } from '../api'
import type { Lang } from '../i18n'
import { fmtBytes } from '../i18n'
import type {
  DriveNode,
  OrphanScanReport,
  StorageCategorySlice,
  StorageOverviewResponse,
} from '../types'

interface Props {
  lang: Lang
  activeVaultId: string
  telegramAuthorized: boolean
  onSelectVault: (vaultId: string) => void
  onOpenTransfers: () => void
  onOpenNode: (node: DriveNode) => void
  onScanChannel: (vaultId: string) => Promise<void>
  onNotify: (msg: string, err?: boolean) => void
}

export const STORAGE_CATEGORY_META: Record<
  string,
  {
    color: string
    labelVi: string
    labelEn: string
    icon: React.ComponentType<{ className?: string }>
  }
> = {
  photos: { color: '#4285F4', labelVi: 'Ảnh', labelEn: 'Photos', icon: Image },
  videos: { color: '#EA4335', labelVi: 'Video', labelEn: 'Videos', icon: Video },
  audio: { color: '#A142F4', labelVi: 'Âm thanh', labelEn: 'Audio', icon: Music },
  documents: { color: '#FBBC04', labelVi: 'Tài liệu', labelEn: 'Documents', icon: FileText },
  archives: {
    color: '#34A853',
    labelVi: 'Bản sao lưu ZIP64 & Nén',
    labelEn: 'ZIP64 Backups & Archives',
    icon: Archive,
  },
  other: { color: '#78909C', labelVi: 'Khác', labelEn: 'Other', icon: Package },
}

/**
 * Multi-color rounded-pill Storage Bar faithful to `Mahmud0808/TeleDrive`'s `StorageBar.kt`:
 * every non-empty category keeps at least a 2% sliver so small categories stay visible.
 */
export function MultiColorStorageBar({
  slices,
  heightClass = 'h-3.5',
}: {
  slices: StorageCategorySlice[]
  heightClass?: string
}) {
  const total = slices.reduce((sum, s) => sum + s.bytes, 0)
  if (total <= 0) {
    return <div className={`w-full rounded-full bg-secondary ${heightClass}`} />
  }
  const weights = slices.map((s) => Math.max(0.03, s.bytes / total))
  const weightSum = weights.reduce((a, b) => a + b, 0)

  return (
    <div className={`flex w-full items-stretch gap-[3px] ${heightClass}`}>
      {slices.map((s, idx) => {
        const meta = STORAGE_CATEGORY_META[s.id] ?? STORAGE_CATEGORY_META.other
        const widthPct = (weights[idx] / weightSum) * 100
        return (
          <div
            key={s.id}
            style={{ width: `${widthPct}%`, backgroundColor: meta.color }}
            className="h-full rounded-full transition-[width] duration-200 ease-out"
            title={`${meta.labelVi}: ${fmtBytes(s.bytes)} (${s.percentage.toFixed(1)}%)`}
          />
        )
      })}
    </div>
  )
}

export function StorageOverviewView({
  lang,
  activeVaultId,
  telegramAuthorized,
  onSelectVault,
  onOpenTransfers,
  onOpenNode,
  onScanChannel,
  onNotify,
}: Props) {
  const isVi = lang === 'vi'
  const [scope, setScope] = useState<'all' | 'active'>('all')
  const [data, setData] = useState<StorageOverviewResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [busyAction, setBusyAction] = useState<string | null>(null)
  const [orphanVault, setOrphanVault] = useState<{ id: string; name: string } | null>(null)
  const [orphanReport, setOrphanReport] = useState<OrphanScanReport | null>(null)
  const [selectedOrphanIds, setSelectedOrphanIds] = useState<Set<number>>(new Set())

  const load = useCallback(async () => {
    setLoading(true)
    try {
      const res = await api.getStorageOverview(scope === 'all' ? 'all' : activeVaultId)
      setData(res)
    } catch (e) {
      onNotify(e instanceof Error ? e.message : String(e), true)
    } finally {
      setLoading(false)
    }
  }, [scope, activeVaultId, onNotify])

  useEffect(() => {
    void load()
  }, [load])

  const overview = data?.overview
  const localDisk = data?.local_disk
  const checkpoints = data?.checkpoints ?? []

  const activeVaultSummary = overview?.vaults.find((v) => v.vault_id === activeVaultId)
  const headlineBytes =
    scope === 'all'
      ? (overview?.total_cloud_stored_bytes ?? 0) + (overview?.total_in_progress_bytes ?? 0)
      : (activeVaultSummary?.stored_bytes ?? 0) + (activeVaultSummary?.in_progress_bytes ?? 0)

  const savedBytes = overview
    ? Math.max(0, overview.total_cloud_original_bytes - overview.total_cloud_stored_bytes)
    : 0

  const handleClearCache = async () => {
    setBusyAction('cache')
    try {
      const res = await api.clearCache()
      onNotify(
        isVi
          ? `Đã dọn bộ nhớ đệm (${fmtBytes(res.freed_bytes)})`
          : `Cleared cache (${fmtBytes(res.freed_bytes)})`
      )
      await load()
    } catch (e) {
      onNotify(e instanceof Error ? e.message : String(e), true)
    } finally {
      setBusyAction(null)
    }
  }

  const handleEmptyTrash = async () => {
    setBusyAction('trash')
    try {
      await api.emptyTrash(activeVaultId)
      onNotify(isVi ? 'Đã dọn sạch thùng rác kho hiện tại' : 'Emptied active vault trash')
      await load()
    } catch (e) {
      onNotify(e instanceof Error ? e.message : String(e), true)
    } finally {
      setBusyAction(null)
    }
  }

  const handleScanOrphans = async (vaultId: string, vaultName: string, silent = false) => {
    setBusyAction(`orphan-scan:${vaultId}`)
    setOrphanVault({ id: vaultId, name: vaultName })
    try {
      const report = await api.scanOrphans(vaultId)
      setOrphanReport(report)
      setSelectedOrphanIds(
        new Set(report.items.filter((i) => !i.in_checkpoint).map((i) => i.message_id))
      )
      if (!silent) {
        onNotify(
          isVi
            ? `Đã quét ${report.messages_scanned} tin: tìm thấy ${report.orphan_count} mảnh rác (${fmtBytes(report.orphan_bytes)})`
            : `Scanned ${report.messages_scanned} messages: found ${report.orphan_count} orphan segments (${fmtBytes(report.orphan_bytes)})`
        )
      }
    } catch (e) {
      setOrphanReport(null)
      onNotify(e instanceof Error ? e.message : String(e), true)
    } finally {
      setBusyAction(null)
    }
  }

  const handleDeleteSelectedOrphans = async () => {
    if (!orphanVault || selectedOrphanIds.size === 0) return
    setBusyAction(`orphan-del:${orphanVault.id}`)
    try {
      const ids = Array.from(selectedOrphanIds)
      const res = await api.deleteOrphans(orphanVault.id, ids)
      onNotify(
        isVi
          ? `Đã xóa ${res.deleted_count} mảnh rác trên Telegram${
              res.skipped_protected > 0 ? ` (bỏ qua ${res.skipped_protected} mục được bảo vệ)` : ''
            }`
          : `Deleted ${res.deleted_count} orphan segments on Telegram${
              res.skipped_protected > 0 ? ` (skipped ${res.skipped_protected} protected)` : ''
            }`
      )
      await handleScanOrphans(orphanVault.id, orphanVault.name, true)
      await load()
    } catch (e) {
      onNotify(e instanceof Error ? e.message : String(e), true)
    } finally {
      setBusyAction(null)
    }
  }

  return (
    <div className="mx-auto max-w-4xl space-y-5 p-6">
      {/* Header + Scope Switcher */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-lg font-medium text-foreground">
            {isVi ? 'Tổng quan bộ nhớ' : 'Storage Overview'}
          </h2>
          <p className="mt-0.5 text-xs text-muted-foreground">
            {isVi
              ? 'Phân tích dung lượng Cloud Telegram theo loại tệp, từng kho lưu trữ, checkpoint đang tải và bộ nhớ cục bộ'
              : 'Telegram cloud storage breakdown by category, per-vault metrics, active checkpoints, and local disk usage'}
          </p>
        </div>

        <div className="flex items-center gap-2">
          <div className="flex rounded-full border border-border bg-card p-0.5 text-xs">
            <button
              onClick={() => setScope('all')}
              className={`rounded-full px-3 py-1 font-medium transition ${
                scope === 'all'
                  ? 'bg-accent text-accent-foreground'
                  : 'text-muted-foreground hover:text-foreground'
              }`}
            >
              {isVi ? 'Tất cả kho' : 'All Vaults'}
            </button>
            <button
              onClick={() => setScope('active')}
              className={`rounded-full px-3 py-1 font-medium transition ${
                scope === 'active'
                  ? 'bg-accent text-accent-foreground'
                  : 'text-muted-foreground hover:text-foreground'
              }`}
            >
              {activeVaultSummary?.name ?? (isVi ? 'Kho hiện tại' : 'Active Vault')}
            </button>
          </div>
          <button
            onClick={() => void load()}
            disabled={loading}
            className="flex items-center gap-1.5 rounded-lg border border-border px-3 py-1.5 text-xs font-medium hover:bg-hover"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
            {isVi ? 'Làm mới' : 'Refresh'}
          </button>
        </div>
      </div>

      {/* Hero Storage Card (Mahmud0808/TeleDrive StorageCard + StorageBar + StorageLegend) */}
      <div className="rounded-3xl border border-border bg-card p-5">
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <div className="flex items-center gap-2 text-xs font-medium text-muted-foreground">
              <Cloud className="h-4 w-4 text-primary" />
              <span>
                {scope === 'all'
                  ? isVi
                    ? 'Tổng dung lượng đã lưu trên Telegram Cloud'
                    : 'Total Telegram Cloud Storage'
                  : activeVaultSummary?.name}
              </span>
            </div>
            <div className="mt-1.5 flex items-baseline gap-2.5">
              <span className="text-3xl font-semibold tracking-tight text-foreground tabular-nums">
                {fmtBytes(headlineBytes)}
              </span>
              <span className="rounded-full bg-accent px-2.5 py-0.5 text-[11px] font-medium text-accent-foreground">
                {isVi ? 'Không giới hạn (Telegram)' : 'Unlimited (Telegram)'}
              </span>
            </div>
            <div className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
              <span>
                {overview?.total_files ?? 0} {isVi ? 'tệp' : 'files'}
              </span>
              <span>·</span>
              <span>
                {overview?.total_folders ?? 0} {isVi ? 'thư mục' : 'folders'}
              </span>
              <span>·</span>
              <span>
                {overview?.total_backups ?? 0} {isVi ? 'bản sao lưu ZIP64' : 'ZIP64 backups'}
              </span>
              <span>·</span>
              <span>
                {(overview?.total_segments ?? 0) + (overview?.total_in_progress_segments ?? 0)}{' '}
                {isVi ? 'mảnh trên Telegram' : 'Telegram segments'}
              </span>
            </div>
          </div>

          {savedBytes > 0 && (
            <div className="rounded-2xl bg-muted px-3.5 py-2 text-right">
              <div className="text-[11px] text-muted-foreground">
                {isVi ? 'Tiết kiệm nhờ nén Smart Codec' : 'Saved by Smart Codec'}
              </div>
              <div className="text-sm font-semibold text-emerald-500 tabular-nums">
                -{fmtBytes(savedBytes)}
              </div>
            </div>
          )}
        </div>

        <div className="mt-5">
          <MultiColorStorageBar slices={overview?.categories ?? []} heightClass="h-3.5" />
        </div>

        {/* Category Legend (Mahmud0808/TeleDrive StorageLegend) */}
        {overview && overview.categories.length > 0 ? (
          <div className="mt-4 grid grid-cols-1 gap-2 sm:grid-cols-2">
            {overview.categories.map((slice) => {
              const meta = STORAGE_CATEGORY_META[slice.id] ?? STORAGE_CATEGORY_META.other
              const Icon = meta.icon
              return (
                <div
                  key={slice.id}
                  className="flex items-center justify-between rounded-2xl bg-muted/60 px-3.5 py-2.5"
                >
                  <div className="flex items-center gap-3">
                    <div
                      className="flex h-9 w-9 items-center justify-center rounded-xl"
                      style={{ backgroundColor: `${meta.color}22`, color: meta.color }}
                    >
                      <Icon className="h-4.5 w-4.5" />
                    </div>
                    <div>
                      <div className="text-[13px] font-medium text-foreground">
                        {isVi ? meta.labelVi : meta.labelEn}
                      </div>
                      <div className="text-[11px] text-muted-foreground">
                        {slice.count} {isVi ? 'mục' : 'items'} · {slice.percentage.toFixed(1)}%
                      </div>
                    </div>
                  </div>
                  <div className="font-mono text-xs font-medium text-foreground tabular-nums">
                    {fmtBytes(slice.bytes)}
                  </div>
                </div>
              )
            })}
          </div>
        ) : (
          <div className="mt-4 rounded-2xl bg-muted/50 px-4 py-3 text-center text-xs text-muted-foreground">
            {isVi
              ? 'Chưa có tệp nào được lập chỉ mục trong phạm vi này. Bấm "Quét kênh TeleDrive" nếu kênh đã có sẵn tệp.'
              : 'No indexed files in this scope yet. Click "Scan TeleDrive Channel" to import existing channel files.'}
          </div>
        )}
      </div>

      {/* KPI Metrics Row (senapati484/teledrive StorageSection + StreamVault Checkpoints) */}
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
        <div className="rounded-2xl border border-border bg-card p-4">
          <div className="flex items-center gap-2 text-xs text-muted-foreground">
            <Activity className="h-3.5 w-3.5 text-primary" />
            {isVi ? 'Đang tải / Checkpoint' : 'In-Progress'}
          </div>
          <div className="mt-1.5 font-mono text-base font-semibold tabular-nums">
            {fmtBytes(overview?.total_in_progress_bytes ?? 0)}
          </div>
          <div className="mt-0.5 text-[11px] text-muted-foreground">
            {overview?.total_in_progress_segments ?? 0} {isVi ? 'mảnh đã lên' : 'segments uploaded'}
          </div>
          {checkpoints.length > 0 && (
            <button
              onClick={onOpenTransfers}
              className="mt-2 text-[11px] font-medium text-primary hover:underline"
            >
              {isVi ? 'Mở quản lý truyền tải →' : 'Open transfers →'}
            </button>
          )}
        </div>

        <div className="rounded-2xl border border-border bg-card p-4">
          <div className="flex items-center gap-2 text-xs text-muted-foreground">
            <Lock className="h-3.5 w-3.5 text-emerald-500" />
            {isVi ? 'Mã hóa đầu cuối' : 'E2EE Encrypted'}
          </div>
          <div className="mt-1.5 font-mono text-base font-semibold tabular-nums">
            {overview?.total_encrypted ?? 0}
          </div>
          <div className="mt-0.5 text-[11px] text-muted-foreground">
            AES-256-GCM + SHA-256
          </div>
        </div>

        <div className="rounded-2xl border border-border bg-card p-4">
          <div className="flex items-center gap-2 text-xs text-muted-foreground">
            <Trash2 className="h-3.5 w-3.5 text-destructive" />
            {isVi ? 'Thùng rác' : 'Trash'}
          </div>
          <div className="mt-1.5 font-mono text-base font-semibold tabular-nums">
            {fmtBytes(overview?.total_trashed_bytes ?? 0)}
          </div>
          <div className="mt-0.5 flex items-center justify-between text-[11px] text-muted-foreground">
            <span>
              {overview?.total_trashed_count ?? 0} {isVi ? 'mục' : 'items'}
            </span>
            {(overview?.total_trashed_count ?? 0) > 0 && (
              <button
                disabled={busyAction === 'trash'}
                onClick={() => void handleEmptyTrash()}
                className="font-medium text-destructive hover:underline"
              >
                {isVi ? 'Dọn' : 'Empty'}
              </button>
            )}
          </div>
        </div>

        <div className="rounded-2xl border border-border bg-card p-4">
          <div className="flex items-center gap-2 text-xs text-muted-foreground">
            <Folder className="h-3.5 w-3.5 text-amber-500" />
            {isVi ? 'Số kho lưu trữ' : 'Connected Vaults'}
          </div>
          <div className="mt-1.5 font-mono text-base font-semibold tabular-nums">
            {overview?.vaults.length ?? 0}
          </div>
          <div className="mt-0.5 text-[11px] text-muted-foreground">
            {isVi ? 'Đa kênh & Offline' : 'Multi-channel & Local'}
          </div>
        </div>
      </div>

      {/* Per-Vault Breakdown */}
      <div className="rounded-3xl border border-border bg-card p-5">
        <div className="mb-3 flex items-center justify-between">
          <h3 className="text-sm font-medium text-foreground">
            {isVi ? 'Chi tiết từng kho lưu trữ (Vaults)' : 'Per-Vault Breakdown'}
          </h3>
        </div>
        <div className="space-y-2">
          {overview?.vaults.map((v) => {
            const Icon =
              v.kind === 'local_segments'
                ? HardDrive
                : v.kind === 'telegram_saved_messages'
                  ? Bookmark
                  : v.kind === 'telegram_channel'
                    ? Hash
                    : Users
            const totalVaultBytes = v.stored_bytes + v.in_progress_bytes
            return (
              <div
                key={v.vault_id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-border/70 bg-muted/40 px-4 py-3"
              >
                <div className="flex min-w-0 items-center gap-3">
                  <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-accent text-accent-foreground">
                    <Icon className="h-4.5 w-4.5" />
                  </div>
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <span className="truncate text-[13.5px] font-medium text-foreground">
                        {v.name}
                      </span>
                      {v.vault_id === activeVaultId && (
                        <span className="rounded-full bg-primary/15 px-2 py-0.5 text-[10px] font-medium text-primary">
                          {isVi ? 'Đang chọn' : 'Active'}
                        </span>
                      )}
                    </div>
                    <div className="mt-0.5 text-[11.5px] text-muted-foreground">
                      {v.file_count} {isVi ? 'tệp' : 'files'} · {v.backup_count} ZIP64 ·{' '}
                      {v.segment_count + v.in_progress_segments} {isVi ? 'mảnh' : 'segments'}
                      {v.in_progress_bytes > 0 && (
                        <span className="text-primary">
                          {' '}
                          · {isVi ? 'Đang tải' : 'In progress'}: +{fmtBytes(v.in_progress_bytes)}
                        </span>
                      )}
                    </div>
                  </div>
                </div>

                <div className="flex items-center gap-2">
                  <div className="text-right font-mono text-xs font-semibold tabular-nums">
                    {fmtBytes(totalVaultBytes)}
                  </div>
                  {v.kind !== 'local_segments' && telegramAuthorized && (
                    <>
                      <button
                        onClick={() => void handleScanOrphans(v.vault_id, v.name)}
                        disabled={busyAction === `orphan-scan:${v.vault_id}`}
                        className="rounded-lg border border-border px-2.5 py-1 text-[11px] font-medium text-amber-500 hover:bg-hover disabled:opacity-50"
                      >
                        {busyAction === `orphan-scan:${v.vault_id}`
                          ? isVi
                            ? 'Đang quét...'
                            : 'Scanning...'
                          : isVi
                            ? 'Dọn mảnh rác'
                            : 'Clean Orphans'}
                      </button>
                      <button
                        onClick={async () => {
                          setBusyAction(`scan:${v.vault_id}`)
                          try {
                            await onScanChannel(v.vault_id)
                            await load()
                          } finally {
                            setBusyAction(null)
                          }
                        }}
                        disabled={busyAction === `scan:${v.vault_id}`}
                        className="rounded-lg border border-border px-2.5 py-1 text-[11px] font-medium hover:bg-hover"
                      >
                        {isVi ? 'Quét kênh' : 'Scan'}
                      </button>
                    </>
                  )}
                  <button
                    onClick={() => onSelectVault(v.vault_id)}
                    className="rounded-full p-1.5 text-muted-foreground hover:bg-hover hover:text-foreground"
                    title={isVi ? 'Mở kho này' : 'Open vault'}
                  >
                    <ChevronRight className="h-4 w-4" />
                  </button>
                </div>
              </div>
            )
          })}
        </div>

        {/* Orphan Telegram Segments Scanner & Cleaner Panel */}
        {orphanVault && orphanReport && (
          <div className="mt-4 space-y-3 rounded-2xl border border-amber-500/30 bg-muted/50 p-4">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div>
                <div className="text-sm font-medium text-foreground">
                  {isVi
                    ? `Kết quả quét mảnh dở trên "${orphanVault.name}"`
                    : `Orphan Segment Scan on "${orphanVault.name}"`}
                </div>
                <div className="mt-0.5 text-xs text-muted-foreground tabular-nums">
                  {isVi
                    ? `Đã quét ${orphanReport.messages_scanned} tin nhắn · `
                    : `Scanned ${orphanReport.messages_scanned} messages · `}
                  <strong className="text-amber-500">
                    {orphanReport.orphan_count} {isVi ? 'mảnh rác' : 'orphans'} (
                    {fmtBytes(orphanReport.orphan_bytes)})
                  </strong>
                  {orphanReport.checkpoint_count > 0 && (
                    <>
                      {' · '}
                      <span className="text-primary">
                        {orphanReport.checkpoint_count}{' '}
                        {isVi ? 'mảnh thuộc checkpoint (được bảo vệ)' : 'in checkpoint (protected)'}{' '}
                        ({fmtBytes(orphanReport.checkpoint_bytes)})
                      </span>
                    </>
                  )}
                </div>
                <p className="mt-1 text-[11px] text-muted-foreground">
                  {isVi
                    ? 'Chỉ liệt kê tin nhắn nội bộ StreamVault không gắn với tệp/backup nào trong danh mục. Không bao giờ đụng tới ảnh/video thường, td1: (TeleDrive) hay snapshot catalog.'
                    : 'Only lists internal StreamVault segment messages not referenced by any catalog node. Regular files, td1: captions, and catalog snapshots are never touched.'}
                </p>
              </div>
              <button
                onClick={() => {
                  setOrphanVault(null)
                  setOrphanReport(null)
                  setSelectedOrphanIds(new Set())
                }}
                className="rounded-full border border-border px-2.5 py-1 text-[11px] text-muted-foreground hover:bg-hover"
              >
                {isVi ? 'Đóng' : 'Close'}
              </button>
            </div>

            {orphanReport.items.length === 0 ? (
              <div className="rounded-xl bg-card/60 px-3 py-4 text-center text-xs text-muted-foreground">
                {isVi
                  ? 'Không tìm thấy mảnh StreamVault dư thừa nào trong kênh.'
                  : 'No leftover StreamVault segments found in this channel.'}
              </div>
            ) : (
              <>
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-xs">
                    <button
                      onClick={() =>
                        setSelectedOrphanIds(
                          new Set(
                            orphanReport.items
                              .filter((i) => !i.in_checkpoint)
                              .map((i) => i.message_id)
                          )
                        )
                      }
                      className="rounded-full border border-border px-2.5 py-1 text-[11px] hover:bg-hover"
                    >
                      {isVi ? 'Chọn tất cả mảnh rác' : 'Select all orphans'}
                    </button>
                    <button
                      onClick={() => setSelectedOrphanIds(new Set())}
                      className="rounded-full border border-border px-2.5 py-1 text-[11px] hover:bg-hover"
                    >
                      {isVi ? 'Bỏ chọn' : 'Clear selection'}
                    </button>
                  </div>
                  <button
                    disabled={
                      selectedOrphanIds.size === 0 || busyAction === `orphan-del:${orphanVault.id}`
                    }
                    onClick={() => void handleDeleteSelectedOrphans()}
                    className="rounded-lg bg-destructive px-3.5 py-1.5 text-xs font-medium text-white hover:opacity-90 disabled:opacity-40"
                  >
                    {busyAction === `orphan-del:${orphanVault.id}`
                      ? isVi
                        ? 'Đang xóa...'
                        : 'Deleting...'
                      : isVi
                        ? `Xóa ${selectedOrphanIds.size} mảnh đã chọn trên Telegram`
                        : `Delete ${selectedOrphanIds.size} selected on Telegram`}
                  </button>
                </div>

                <div className="max-h-64 divide-y divide-border overflow-y-auto rounded-xl border border-border bg-card/70">
                  {orphanReport.items.map((item) => {
                    const checked = selectedOrphanIds.has(item.message_id)
                    const dateStr = new Date(item.uploaded_at * 1000).toLocaleString()
                    return (
                      <label
                        key={item.message_id}
                        className={`flex items-center justify-between gap-3 px-3 py-2 text-xs ${
                          item.in_checkpoint ? 'opacity-65' : 'cursor-pointer hover:bg-hover/60'
                        }`}
                      >
                        <div className="flex min-w-0 items-center gap-2.5">
                          <input
                            type="checkbox"
                            disabled={item.in_checkpoint}
                            checked={checked}
                            onChange={(e) => {
                              setSelectedOrphanIds((prev) => {
                                const next = new Set(prev)
                                if (e.target.checked) next.add(item.message_id)
                                else next.delete(item.message_id)
                                return next
                              })
                            }}
                          />
                          <div className="min-w-0">
                            <div className="flex flex-wrap items-center gap-1.5">
                              <span className="truncate font-mono font-medium">
                                {item.file_name}
                              </span>
                              <span className="rounded-full bg-secondary px-1.5 py-0.5 text-[10px] text-muted-foreground">
                                {item.kind}
                                {item.seg_index !== undefined && item.seg_index !== null
                                  ? ` #${item.seg_index}`
                                  : ''}
                              </span>
                              {item.in_checkpoint && (
                                <span className="rounded-full bg-primary/15 px-1.5 py-0.5 text-[10px] font-medium text-primary">
                                  {isVi
                                    ? `Checkpoint: ${item.checkpoint_name}`
                                    : `Checkpoint: ${item.checkpoint_name}`}
                                </span>
                              )}
                            </div>
                            <div className="text-[10.5px] text-muted-foreground">
                              msg #{item.message_id} · {dateStr}
                            </div>
                          </div>
                        </div>
                        <span className="shrink-0 font-mono text-[11px] font-medium tabular-nums">
                          {fmtBytes(item.size)}
                        </span>
                      </label>
                    )
                  })}
                </div>
              </>
            )}
          </div>
        )}
      </div>

      {/* Largest Items */}
      {overview && overview.largest_items.length > 0 && (
        <div className="rounded-3xl border border-border bg-card p-5">
          <h3 className="mb-3 text-sm font-medium text-foreground">
            {isVi ? 'Các tệp & bản sao lưu lớn nhất' : 'Largest Files & Backups'}
          </h3>
          <div className="divide-y divide-border">
            {overview.largest_items.map((node) => (
              <button
                key={node.id}
                onClick={() => onOpenNode(node)}
                className="flex w-full items-center justify-between gap-3 py-2.5 text-left hover:bg-hover/60 rounded-xl px-2 transition"
              >
                <div className="min-w-0">
                  <div className="truncate text-[13px] font-medium text-foreground">
                    {node.name}
                  </div>
                  <div className="text-[11px] text-muted-foreground">
                    {node.kind === 'zip64_backup'
                      ? `ZIP64 · ${node.segments.length} mảnh`
                      : node.mime_type}
                    {node.encrypted ? ' · E2EE' : ''}
                  </div>
                </div>
                <span className="shrink-0 font-mono text-xs font-medium text-foreground tabular-nums">
                  {fmtBytes(node.stored_size || node.size)}
                </span>
              </button>
            ))}
          </div>
        </div>
      )}

      {/* Local PC Disk & Cache Card */}
      {localDisk && (
        <div className="rounded-3xl border border-border bg-card p-5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h3 className="text-sm font-medium text-foreground">
                {isVi ? 'Bộ nhớ cục bộ trên máy tính' : 'Local Computer Storage'}
              </h3>
              <p className="mt-0.5 font-mono text-[11px] text-muted-foreground">
                {localDisk.data_dir}
              </p>
            </div>
            <button
              disabled={busyAction === 'cache'}
              onClick={() => void handleClearCache()}
              className="rounded-lg border border-border px-3.5 py-1.5 text-xs font-medium hover:bg-hover"
            >
              {isVi ? 'Dọn bộ nhớ đệm tạm' : 'Clear Temp Cache'}
            </button>
          </div>

          <div className="mt-4 grid grid-cols-2 gap-2.5 sm:grid-cols-4">
            <div className="rounded-2xl bg-muted/60 p-3">
              <div className="text-[11px] text-muted-foreground">Local Vault</div>
              <div className="mt-1 font-mono text-xs font-semibold tabular-nums">
                {fmtBytes(localDisk.local_vault_bytes)}
              </div>
            </div>
            <div className="rounded-2xl bg-muted/60 p-3">
              <div className="text-[11px] text-muted-foreground">Restore Staging</div>
              <div className="mt-1 font-mono text-xs font-semibold tabular-nums">
                {fmtBytes(localDisk.staging_bytes)}
              </div>
            </div>
            <div className="rounded-2xl bg-muted/60 p-3">
              <div className="text-[11px] text-muted-foreground">WebView2 Cache</div>
              <div className="mt-1 font-mono text-xs font-semibold tabular-nums">
                {fmtBytes(localDisk.webview_bytes)}
              </div>
            </div>
            <div className="rounded-2xl bg-muted/60 p-3">
              <div className="text-[11px] text-muted-foreground">Catalog Index</div>
              <div className="mt-1 font-mono text-xs font-semibold tabular-nums">
                {fmtBytes(localDisk.catalog_bytes)}
              </div>
            </div>
          </div>

          {localDisk.drives.length > 0 && (
            <div className="mt-4 space-y-2 border-t border-border pt-3.5">
              <div className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                {isVi ? 'Dung lượng trống các ổ đĩa Windows' : 'Windows Local Drives'}
              </div>
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                {localDisk.drives.map((d) => {
                  const used = Math.max(0, d.total_bytes - d.free_bytes)
                  const pct = d.total_bytes > 0 ? Math.round((used / d.total_bytes) * 100) : 0
                  const low = d.free_bytes < 5 * 1024 * 1024 * 1024
                  return (
                    <div key={d.path} className="rounded-2xl bg-muted/50 p-3">
                      <div className="flex items-center justify-between text-xs font-medium">
                        <span>{d.name}</span>
                        <span
                          className={`font-mono text-[11px] tabular-nums ${
                            low ? 'text-destructive' : 'text-muted-foreground'
                          }`}
                        >
                          {isVi ? 'Trống' : 'Free'} {fmtBytes(d.free_bytes)}
                        </span>
                      </div>
                      <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-secondary">
                        <div
                          className={`h-full rounded-full ${low ? 'bg-destructive' : 'bg-primary'}`}
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                      <div className="mt-1 text-[10.5px] text-muted-foreground tabular-nums">
                        {fmtBytes(used)} / {fmtBytes(d.total_bytes)} ({pct}%)
                      </div>
                    </div>
                  )
                })}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  )
}
