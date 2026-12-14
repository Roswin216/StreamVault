import { useEffect, useState } from 'react'
import { ArrowUp, Check, File, HardDrive, Loader2, X } from 'lucide-react'
import { api } from '../api'
import { fmtBytes } from '../i18n'
import type { FsBrowseResponse } from '../types'
import { DriveFolderSvg } from './FileIcons'

interface Props {
  open: boolean
  title: string
  initialPath?: string
  /** `'folder'` picks a single directory (default); `'multi'` lets user check files & folders for direct upload. */
  mode?: 'folder' | 'multi'
  onSelect: (path: string) => void
  onSelectMultiple?: (paths: string[]) => void
  onClose: () => void
}

export function FolderBrowserModal({
  open,
  title,
  initialPath,
  mode = 'folder',
  onSelect,
  onSelectMultiple,
  onClose,
}: Props) {
  const [data, setData] = useState<FsBrowseResponse | null>(null)
  const [manualPath, setManualPath] = useState(initialPath || '')
  const [selectedPaths, setSelectedPaths] = useState<string[]>([])
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const load = async (path?: string) => {
    setLoading(true)
    setError(null)
    try {
      const res = await api.browseFs(path)
      setData(res)
      setManualPath(res.current_path)
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    if (open) {
      setSelectedPaths([])
      void load(initialPath || undefined)
    }
  }, [open, initialPath])

  if (!open) return null

  const toggleSelect = (p: string) => {
    setSelectedPaths((prev) =>
      prev.includes(p) ? prev.filter((x) => x !== p) : [...prev, p]
    )
  }

  const visibleEntries =
    mode === 'multi'
      ? (data?.entries ?? [])
      : (data?.entries ?? []).filter((e) => e.is_dir)

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4">
      <div className="flex max-h-[82vh] w-full max-w-2xl flex-col overflow-hidden rounded-3xl border border-border bg-surface shadow-2xl">
        <div className="flex items-center justify-between px-6 py-4">
          <h3 className="text-[16px] font-medium text-foreground">{title}</h3>
          <button
            onClick={onClose}
            className="rounded-full p-2 text-muted-foreground transition hover:bg-hover hover:text-foreground"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Drives bar */}
        {data && data.drives.length > 0 && (
          <div className="flex flex-wrap gap-2 border-y border-border bg-muted/40 px-6 py-2.5">
            {data.drives.map((d) => {
              const active = data.current_path.toLowerCase().startsWith(d.path.toLowerCase())
              const lowDisk = d.free_bytes > 0 && d.free_bytes < 5 * 1024 * 1024 * 1024
              return (
                <button
                  key={d.path}
                  onClick={() => void load(d.path)}
                  className={`flex items-center gap-2 rounded-full border px-3 py-1 text-xs transition ${
                    active
                      ? 'border-transparent bg-accent font-medium text-accent-foreground'
                      : 'border-border bg-card text-foreground hover:bg-hover'
                  }`}
                >
                  <HardDrive className="h-3.5 w-3.5" />
                  <span>{d.name}</span>
                  {d.free_bytes > 0 && (
                    <span
                      className={`tabular-nums ${lowDisk ? 'text-amber-600 dark:text-amber-400' : 'opacity-75'}`}
                    >
                      {fmtBytes(d.free_bytes)} free
                    </span>
                  )}
                </button>
              )
            })}
          </div>
        )}

        {/* Path input */}
        <form
          onSubmit={(e) => {
            e.preventDefault()
            void load(manualPath)
          }}
          className="flex items-center gap-2 border-b border-border px-6 py-3"
        >
          <button
            type="button"
            disabled={!data?.parent_path || loading}
            onClick={() => data?.parent_path && void load(data.parent_path)}
            className="rounded-full border border-border p-2 text-muted-foreground hover:bg-hover disabled:opacity-40"
            title="Up"
          >
            <ArrowUp className="h-4 w-4" />
          </button>
          <input
            value={manualPath}
            onChange={(e) => setManualPath(e.target.value)}
            placeholder="C:\Users\Public\Documents"
            className="flex-1 rounded-full bg-secondary px-4 py-2 font-mono text-xs text-foreground focus:outline-none focus:ring-2 focus:ring-primary/50"
          />
          <button
            type="submit"
            className="rounded-full border border-border px-4 py-2 text-xs font-medium hover:bg-hover"
          >
            Open
          </button>
        </form>

        {error && (
          <div className="mx-6 mt-3 rounded-xl bg-destructive/10 px-3.5 py-2 text-xs text-destructive">
            {error}
          </div>
        )}

        <div className="flex-1 overflow-y-auto px-3 py-2">
          {loading ? (
            <div className="flex items-center justify-center py-12 text-xs text-muted-foreground">
              <Loader2 className="mr-2 h-4 w-4 animate-spin text-primary" />
              Loading...
            </div>
          ) : (
            <div>
              {visibleEntries.map((entry) => {
                const checked = selectedPaths.includes(entry.path)
                return (
                  <div
                    key={entry.path}
                    className={`flex items-center gap-2 rounded-xl px-2.5 py-1.5 text-[13px] transition ${
                      checked ? 'bg-selected' : 'hover:bg-hover'
                    }`}
                  >
                    {mode === 'multi' && (
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => toggleSelect(entry.path)}
                        className="h-4 w-4 shrink-0 cursor-pointer rounded accent-[var(--primary)]"
                      />
                    )}
                    <button
                      type="button"
                      onClick={() => {
                        if (entry.is_dir) {
                          void load(entry.path)
                        } else if (mode === 'multi') {
                          toggleSelect(entry.path)
                        }
                      }}
                      className="flex min-w-0 flex-1 items-center justify-between gap-3 py-0.5 text-left text-foreground"
                    >
                      <span className="flex min-w-0 items-center gap-2.5 truncate">
                        {entry.is_dir ? (
                          <DriveFolderSvg className="h-5 w-5 shrink-0 text-[#5f6368] dark:text-[#9aa0a6]" />
                        ) : (
                          <File className="h-4 w-4 shrink-0 text-muted-foreground" />
                        )}
                        <span className="truncate">{entry.name}</span>
                      </span>
                      {!entry.is_dir && (
                        <span className="shrink-0 font-mono text-[11px] text-muted-foreground tabular-nums">
                          {fmtBytes(entry.size)}
                        </span>
                      )}
                    </button>
                  </div>
                )
              })}
              {data && visibleEntries.length === 0 && (
                <p className="py-10 text-center text-xs text-muted-foreground">
                  Không có mục con. Bạn có thể chọn thư mục hiện tại bên dưới.
                </p>
              )}
            </div>
          )}
        </div>

        <div className="flex items-center justify-between border-t border-border px-6 py-3.5">
          <span className="max-w-xs truncate font-mono text-xs text-muted-foreground">
            {mode === 'multi' && selectedPaths.length > 0
              ? `Đã chọn ${selectedPaths.length} mục`
              : manualPath || data?.current_path}
          </span>
          <div className="flex gap-2">
            <button
              onClick={onClose}
              className="rounded-full px-4 py-2 text-xs font-medium text-primary hover:bg-hover"
            >
              Hủy
            </button>
            {mode === 'multi' && onSelectMultiple ? (
              <button
                disabled={selectedPaths.length === 0 && !manualPath.trim()}
                onClick={() => {
                  const chosen =
                    selectedPaths.length > 0 ? selectedPaths : [manualPath.trim()]
                  onSelectMultiple(chosen)
                  onClose()
                }}
                className="flex items-center gap-1.5 rounded-full bg-primary px-5 py-2 text-xs font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-40"
              >
                <Check className="h-3.5 w-3.5" />
                {selectedPaths.length > 0
                  ? `Chọn ${selectedPaths.length} mục`
                  : 'Chọn cả thư mục này'}
              </button>
            ) : (
              <button
                disabled={!manualPath.trim()}
                onClick={() => {
                  onSelect(manualPath.trim())
                  onClose()
                }}
                className="flex items-center gap-1.5 rounded-full bg-primary px-5 py-2 text-xs font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-40"
              >
                <Check className="h-3.5 w-3.5" />
                Chọn thư mục này
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  )
}
