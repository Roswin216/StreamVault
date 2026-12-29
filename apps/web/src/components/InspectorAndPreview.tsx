import { useEffect, useState } from 'react'
import {
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Download,
  Eye,
  File,
  HardDriveDownload,
  Loader2,
  Lock,
  Search,
  X,
  XCircle,
} from 'lucide-react'
import { api } from '../api'
import type { Lang } from '../i18n'
import { dict, fmtBytes, fmtDate } from '../i18n'
import type { ArchiveEntrySummary, DriveNode, JobInfo } from '../types'
import { DriveFileIcon, DriveFolderSvg } from './FileIcons'

interface InspectorProps {
  node: DriveNode | null
  lang: Lang
  onClose: () => void
  onRestore: (node: DriveNode) => void
  onPreview: (node: DriveNode) => void
}

export function InspectorDrawer({ node, lang, onClose, onRestore, onPreview }: InspectorProps) {
  const t = dict[lang]
  const [entries, setEntries] = useState<ArchiveEntrySummary[]>([])
  const [filter, setFilter] = useState('')
  const [loadingEntries, setLoadingEntries] = useState(false)

  useEffect(() => {
    if (!node || node.kind !== 'zip64_backup') {
      setEntries([])
      return
    }
    setLoadingEntries(true)
    const timer = window.setTimeout(() => {
      api
        .getArchiveEntries(node.id, filter.trim() || undefined)
        .then(setEntries)
        .catch(() => setEntries([]))
        .finally(() => setLoadingEntries(false))
    }, 180)
    return () => window.clearTimeout(timer)
  }, [node, filter])

  if (!node) return null

  const ratio =
    node.size > 0 ? Math.round(((node.size - node.stored_size) / node.size) * 100) : 0

  return (
    <aside className="mb-3 mr-3 flex w-88 shrink-0 flex-col overflow-hidden rounded-[20px] border border-border bg-surface">
      <div className="flex items-center justify-between border-b border-border px-5 py-3.5">
        <div className="flex min-w-0 items-center gap-2.5">
          <DriveFileIcon node={node} size="sm" />
          <span className="truncate text-[14px] font-medium">{node.name}</span>
        </div>
        <button
          onClick={onClose}
          className="rounded-full p-1.5 text-muted-foreground hover:bg-hover hover:text-foreground"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      <div className="flex-1 space-y-5 overflow-y-auto p-5">
        {/* Primary action */}
        {node.kind === 'zip64_backup' && (
          <button
            onClick={() => onRestore(node)}
            className="flex w-full items-center justify-center gap-2 rounded-full bg-primary px-4 py-2.5 text-xs font-medium text-primary-foreground transition hover:opacity-90"
          >
            <HardDriveDownload className="h-4 w-4" />
            {t.restoreNtfs}
          </button>
        )}
        {node.kind === 'file' && (
          <div className="flex gap-2">
            <button
              onClick={() => onPreview(node)}
              className="flex flex-1 items-center justify-center gap-1.5 rounded-full bg-primary px-3 py-2 text-xs font-medium text-primary-foreground hover:opacity-90"
            >
              <Eye className="h-3.5 w-3.5" />
              {t.preview}
            </button>
            <button
              type="button"
              onClick={() => {
                if (node.encrypted) {
                  const p = window.prompt('Nhập mật khẩu E2EE để giải mã và tải tệp:')
                  if (!p) return
                  window.location.href = api.fileStreamUrl(node.id, true, p)
                } else {
                  window.location.href = api.fileStreamUrl(node.id, true)
                }
              }}
              className="flex items-center justify-center gap-1.5 rounded-full border border-border px-3.5 py-2 text-xs font-medium hover:bg-hover"
            >
              <Download className="h-3.5 w-3.5" />
              {t.download}
            </button>
          </div>
        )}

        {/* Properties */}
        <div className="space-y-2.5 text-xs">
          <div className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
            {t.inspector}
          </div>
          <div className="grid grid-cols-[100px_1fr] gap-y-2 text-[12.5px]">
            <span className="text-muted-foreground">{t.type}</span>
            <span>
              {node.kind === 'zip64_backup'
                ? 'ZIP64 (NTFS 0x000A)'
                : node.kind === 'folder'
                  ? t.folder
                  : node.mime_type}
            </span>

            <span className="text-muted-foreground">{t.size}</span>
            <span className="font-mono tabular-nums">
              {fmtBytes(node.size)}
              {node.kind === 'zip64_backup'
                ? ` → ${fmtBytes(node.stored_size)}${ratio > 0 ? ` (-${ratio}%)` : ''}`
                : ''}
            </span>

            <span className="text-muted-foreground">{t.modified}</span>
            <span className="tabular-nums">{fmtDate(node.modified_at)}</span>

            {node.encrypted && (
              <>
                <span className="text-muted-foreground">Bảo mật</span>
                <span className="inline-flex items-center gap-1 font-medium text-primary">
                  <Lock className="h-3 w-3" /> AES-256-GCM
                </span>
              </>
            )}

            {node.archive_manifest && (
              <>
                <span className="text-muted-foreground">Nội dung</span>
                <span className="tabular-nums">
                  {node.archive_manifest.file_count} tệp · {node.archive_manifest.dir_count} thư mục
                </span>
              </>
            )}
          </div>

          {node.sha256 && (
            <div className="pt-1">
              <div className="mb-1 text-[11px] text-muted-foreground">SHA-256</div>
              <div className="break-all rounded-xl bg-muted px-3 py-2 font-mono text-[10.5px] text-muted-foreground">
                {node.sha256}
              </div>
            </div>
          )}
        </div>

        {/* Segments */}
        {node.segments.length > 0 && (
          <div>
            <div className="mb-2 text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
              {t.segments} ({node.segments.length})
            </div>
            <div className="max-h-36 divide-y divide-border overflow-y-auto rounded-xl border border-border">
              {node.segments.map((seg) => (
                <div
                  key={seg.index}
                  className="flex items-center justify-between px-3 py-2 text-[11.5px]"
                >
                  <span className="truncate font-mono">{seg.file_name}</span>
                  <span className="ml-2 shrink-0 font-mono text-muted-foreground tabular-nums">
                    {fmtBytes(seg.size)}
                  </span>
                </div>
              ))}
            </div>
          </div>
        )}

        {/* Archive Explorer (inspired by senapati484/teledrive ArchiveExplorer) */}
        {node.kind === 'zip64_backup' && (
          <div>
            <div className="mb-2 text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
              {t.innerFiles}
            </div>
            <div className="relative mb-2">
              <Search className="pointer-events-none absolute left-3 top-2.5 h-3.5 w-3.5 text-muted-foreground" />
              <input
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
                placeholder={t.filterInner}
                className="w-full rounded-full bg-secondary py-1.5 pl-8.5 pr-3 text-xs focus:outline-none focus:ring-2 focus:ring-primary/40"
              />
            </div>
            <div className="max-h-64 space-y-0.5 overflow-y-auto rounded-xl border border-border p-1.5">
              {loadingEntries ? (
                <div className="py-5 text-center text-xs text-muted-foreground">Đang tải...</div>
              ) : entries.length === 0 ? (
                <div className="py-5 text-center text-xs text-muted-foreground">
                  Không tìm thấy mục nào
                </div>
              ) : (
                entries.map((e, i) => (
                  <div
                    key={`${e.path}-${i}`}
                    className="flex items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-[11.5px] hover:bg-hover"
                  >
                    <span className="flex min-w-0 items-center gap-2 truncate">
                      {e.is_dir ? (
                        <DriveFolderSvg className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
                      ) : (
                        <File className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
                      )}
                      <span className="truncate font-mono">{e.path}</span>
                    </span>
                    {!e.is_dir && (
                      <span className="shrink-0 font-mono text-[10.5px] text-muted-foreground tabular-nums">
                        {fmtBytes(e.size)}
                      </span>
                    )}
                  </div>
                ))
              )}
            </div>
          </div>
        )}
      </div>
    </aside>
  )
}

export function PreviewModal({
  node,
  autoplay = true,
  onClose,
}: {
  node: DriveNode | null
  autoplay?: boolean
  onClose: () => void
}) {
  const [textPreview, setTextPreview] = useState<string | null>(null)
  const [passInput, setPassInput] = useState('')
  const [unlockedPass, setUnlockedPass] = useState<string | undefined>(undefined)

  useEffect(() => {
    setTextPreview(null)
    setPassInput('')
    setUnlockedPass(undefined)
  }, [node])

  useEffect(() => {
    setTextPreview(null)
    if (!node) return
    if (node.encrypted && !unlockedPass) return
    const isText =
      node.mime_type.startsWith('text/') ||
      node.mime_type.includes('json') ||
      node.mime_type.includes('xml')
    if (isText) {
      fetch(api.fileStreamUrl(node.id, false, unlockedPass))
        .then(async (r) => {
          if (!r.ok) throw new Error(await r.text())
          return r.text()
        })
        .then((txt) => setTextPreview(txt.slice(0, 120_000)))
        .catch((err) =>
          setTextPreview(`Không thể giải mã / tải nội dung: ${err instanceof Error ? err.message : ''}`)
        )
    }
  }, [node, unlockedPass])

  useEffect(() => {
    if (!node) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [node, onClose])

  if (!node) return null

  const locked = node.encrypted && !unlockedPass
  const url = api.fileStreamUrl(node.id, false, unlockedPass)
  const isImage = node.mime_type.startsWith('image/')
  const isVideo = node.mime_type.startsWith('video/')
  const isAudio = node.mime_type.startsWith('audio/')

  return (
    <div
      className="fixed inset-0 z-50 flex flex-col bg-black/90"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose()
      }}
    >
      {/* Google Drive minimalist top lightbox bar */}
      <div className="flex items-center justify-between px-5 py-3 text-white">
        <div className="flex min-w-0 items-center gap-3">
          <button onClick={onClose} className="rounded-full p-2 hover:bg-white/10">
            <X className="h-5 w-5" />
          </button>
          <span className="truncate text-sm font-medium">{node.name}</span>
          {node.encrypted && (
            <span className="rounded-full bg-emerald-500/20 px-2.5 py-0.5 text-[11px] text-emerald-300">
              E2EE
            </span>
          )}
        </div>
        {!locked && (
          <a
            href={api.fileStreamUrl(node.id, true, unlockedPass)}
            className="flex items-center gap-2 rounded-full bg-white/15 px-4 py-1.5 text-xs font-medium text-white hover:bg-white/25"
          >
            <Download className="h-4 w-4" />
            Tải xuống
          </a>
        )}
      </div>

      <div className="flex flex-1 items-center justify-center overflow-auto p-6">
        {locked ? (
          <form
            onSubmit={(e) => {
              e.preventDefault()
              if (passInput.trim()) setUnlockedPass(passInput.trim())
            }}
            className="w-full max-w-sm space-y-3 rounded-2xl border border-white/10 bg-[#1e1f20] p-6 text-white"
          >
            <div className="text-sm font-medium">Tệp được mã hóa đầu cuối (AES-256-GCM)</div>
            <p className="text-xs text-[#c4c7c5]">
              Nhập mật khẩu E2EE để giải mã trực tiếp trên máy trước khi xem hoặc tải xuống.
            </p>
            <input
              type="password"
              autoFocus
              value={passInput}
              onChange={(e) => setPassInput(e.target.value)}
              placeholder="Nhập mật khẩu E2EE..."
              className="w-full rounded-xl border border-white/15 bg-black/40 px-3.5 py-2 font-mono text-xs text-white focus:border-blue-400 focus:outline-none"
            />
            <button
              type="submit"
              disabled={!passInput.trim()}
              className="w-full rounded-full bg-blue-600 py-2 text-xs font-medium text-white hover:bg-blue-500 disabled:opacity-40"
            >
              Mở khóa & Xem tệp
            </button>
          </form>
        ) : isImage ? (
          <img src={url} alt={node.name} className="max-h-[82vh] rounded-lg object-contain" />
        ) : isVideo ? (
          <video
            src={url}
            controls
            autoPlay={autoplay}
            className="max-h-[82vh] max-w-5xl rounded-lg bg-black"
          />
        ) : isAudio ? (
          <audio src={url} controls autoPlay={autoplay} className="w-full max-w-md" />
        ) : textPreview !== null ? (
          <pre className="max-h-[82vh] w-full max-w-4xl overflow-auto rounded-2xl border border-white/10 bg-[#131314] p-5 font-mono text-xs text-[#e3e3e3]">
            {textPreview}
          </pre>
        ) : (
          <div className="rounded-2xl bg-[#1e1f20] px-8 py-6 text-center text-sm text-[#c4c7c5]">
            Chưa hỗ trợ xem trực tiếp định dạng <span className="font-mono">{node.mime_type}</span>.
          </div>
        )}
      </div>
    </div>
  )
}

export function formatEta(seconds?: number | null, lang: Lang = 'vi'): string | null {
  if (seconds == null || !Number.isFinite(seconds) || seconds <= 0) return null
  const s = Math.round(seconds)
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const rem = s % 60
  if (h > 0) {
    return lang === 'vi' ? `Còn ~${h}g ${m}p` : `~${h}h ${m}m left`
  }
  if (m > 0) {
    return lang === 'vi' ? `Còn ~${m}p ${rem}s` : `~${m}m ${rem}s left`
  }
  return lang === 'vi' ? `Còn ~${rem}s` : `~${rem}s left`
}

export function computeJobMetrics(job: JobInfo) {
  const isCompleted = job.state === 'completed'
  const isQueued = job.state === 'running' && job.stage === 'queued'
  const isScanning =
    !isQueued &&
    (job.stage === 'scanning' || (job.state === 'running' && job.bytes_total === 0))
  const hasUploadTrack =
    job.kind === 'zero_disk_backup' &&
    ((job.bytes_uploaded ?? 0) > 0 || (job.active_segment_total ?? 0) > 0)

  const primaryBytes = hasUploadTrack
    ? Math.max(job.bytes_uploaded ?? 0, 0)
    : job.bytes_processed

  const rawPct = isCompleted
    ? 100
    : job.bytes_total > 0
      ? Math.min(99.9, (primaryBytes / job.bytes_total) * 100)
      : 0

  const segTotal = job.active_segment_total ?? 0
  const segSent = job.active_segment_sent ?? 0
  const segPct = segTotal > 0 ? Math.min(100, Math.round((segSent / segTotal) * 100)) : 0

  const effectiveSpeed =
    (job.upload_speed_bps ?? 0) > 0 ? (job.upload_speed_bps ?? 0) : job.speed_bps

  return {
    isQueued,
    isScanning,
    hasUploadTrack,
    primaryBytes,
    pct: rawPct,
    pctLabel: isCompleted
      ? '100%'
      : isQueued
        ? '—'
        : job.bytes_total > 0
          ? `${rawPct.toFixed(1)}%`
          : '…',
    segTotal,
    segSent,
    segPct,
    effectiveSpeed,
  }
}

/** Discreet Google Drive bottom-right upload/transfer drawer (only shown when jobs exist) */
export function TransferDrawer({
  jobs,
  lang,
  onCancel,
  onClearFinished,
  onDismiss,
}: {
  jobs: JobInfo[]
  lang: Lang
  onCancel: (id: string) => void
  onClearFinished?: () => void
  onDismiss: () => void
}) {
  const t = dict[lang]
  const [collapsed, setCollapsed] = useState(false)
  if (jobs.length === 0) return null

  const active = jobs.filter((j) => j.state === 'running').length
  const finished = jobs.length - active

  return (
    <div className="fixed bottom-4 right-5 z-30 w-[400px] overflow-hidden rounded-2xl border border-border bg-popover shadow-2xl">
      <div className="flex items-center justify-between bg-card px-4 py-3">
        <button
          onClick={() => setCollapsed((c) => !c)}
          className="flex flex-1 items-center gap-2 text-left text-[13px] font-medium text-foreground"
        >
          {active > 0 ? (
            <Loader2 className="h-4 w-4 animate-spin text-primary" />
          ) : (
            <CheckCircle2 className="h-4 w-4 text-[#1e8e3e] dark:text-[#81c995]" />
          )}
          <span>
            {active > 0
              ? `${active} tác vụ đang chạy`
              : `${jobs.length} tác vụ đã xong`}
          </span>
        </button>
        <div className="flex items-center gap-1">
          {finished > 0 && onClearFinished && (
            <button
              onClick={onClearFinished}
              className="rounded-full px-2 py-1 text-[11px] font-medium text-primary hover:bg-hover"
              title={lang === 'vi' ? 'Xóa các mục đã xong/hủy' : 'Clear finished'}
            >
              {lang === 'vi' ? 'Dọn' : 'Clear'}
            </button>
          )}
          <button
            onClick={() => setCollapsed((c) => !c)}
            className="rounded-full p-1 text-muted-foreground hover:bg-hover"
          >
            {collapsed ? <ChevronUp className="h-4 w-4" /> : <ChevronDown className="h-4 w-4" />}
          </button>
          {active === 0 && (
            <button
              onClick={onDismiss}
              className="rounded-full p-1 text-muted-foreground hover:bg-hover"
            >
              <X className="h-4 w-4" />
            </button>
          )}
        </div>
      </div>

      {!collapsed && (
        <div className="max-h-72 divide-y divide-border overflow-y-auto border-t border-border">
          {jobs.map((job) => {
            const m = computeJobMetrics(job)
            const eta = job.state === 'running' ? formatEta(job.eta_seconds, lang) : null
            return (
              <div key={job.id} className="space-y-1.5 px-4 py-3 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <span className="truncate font-medium">{job.title}</span>
                  <div className="flex shrink-0 items-center gap-2">
                    {job.state === 'running' && (
                      <span className="font-mono text-[11px] font-semibold text-primary tabular-nums">
                        {m.pctLabel}
                      </span>
                    )}
                    {job.state === 'running' ? (
                      <button
                        onClick={() => onCancel(job.id)}
                        className="text-[11px] font-medium text-destructive hover:underline"
                      >
                        {job.kind === 'zero_disk_backup'
                          ? lang === 'vi'
                            ? 'Tạm dừng'
                            : 'Pause'
                          : t.cancel}
                      </button>
                    ) : job.state === 'completed' ? (
                      <CheckCircle2 className="h-4 w-4 shrink-0 text-[#1e8e3e] dark:text-[#81c995]" />
                    ) : (
                      <XCircle className="h-4 w-4 shrink-0 text-destructive" />
                    )}
                  </div>
                </div>

                <div className="flex items-center justify-between gap-2 text-[11px] text-muted-foreground tabular-nums">
                  <span className="truncate">{job.phase}</span>
                  {m.effectiveSpeed > 0 && job.state === 'running' && (
                    <span className="shrink-0 font-mono">{fmtBytes(m.effectiveSpeed)}/s</span>
                  )}
                </div>

                {/* Accurate overall progress bar */}
                <div className="h-1.5 overflow-hidden rounded-full bg-secondary">
                  <div
                    className={`h-full transition-[width] duration-150 ease-out ${
                      job.state === 'failed' || job.state === 'cancelled'
                        ? 'bg-destructive'
                        : job.state === 'completed'
                          ? 'bg-[#1e8e3e] dark:bg-[#81c995]'
                          : m.isScanning
                            ? 'animate-pulse bg-primary/70'
                            : 'bg-primary'
                    }`}
                    style={{
                      width: `${m.isScanning ? 100 : Math.max(job.state === 'running' ? 1 : 0, m.pct)}%`,
                    }}
                  />
                </div>

                {/* Live stats row: bytes / total + ETA */}
                {job.state === 'running' && (
                  <div className="flex items-center justify-between font-mono text-[10.5px] text-muted-foreground tabular-nums">
                    <span>
                      {fmtBytes(m.primaryBytes)}
                      {job.bytes_total > 0 ? ` / ${fmtBytes(job.bytes_total)}` : ''}
                      {job.total_segments > 0
                        ? ` · ${job.segments_completed ?? 0}/${job.total_segments}`
                        : ''}
                    </span>
                    {eta && <span>{eta}</span>}
                  </div>
                )}

                {job.error && (
                  <div className="text-[11px] text-destructive">{job.error}</div>
                )}
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
