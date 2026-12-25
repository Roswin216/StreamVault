import { Download, X } from 'lucide-react'
import type { Lang } from '../i18n'

interface Props {
  lang: Lang
  currentVersion: string
  version: string
  notes: string
  onLater: () => void
  onDownload: () => void
}

export function UpdateDialog({ lang, currentVersion, version, notes, onLater, onDownload }: Props) {
  const isVi = lang === 'vi'
  return (
    <div className="fixed inset-0 z-[70] flex items-center justify-center bg-black/55 p-4 backdrop-blur-sm">
      <section
        role="dialog"
        aria-modal="true"
        aria-labelledby="update-dialog-title"
        className="w-full max-w-xl rounded-[28px] border border-border bg-surface p-6 text-foreground shadow-2xl"
      >
        <div className="flex items-start justify-between gap-4">
          <div>
            <h2 id="update-dialog-title" className="text-xl font-semibold">
              {isVi ? `Cập nhật lên ${version}` : `Update to ${version}`}
            </h2>
            <p className="mt-2 text-xs text-muted-foreground">
              {isVi
                ? `Đang dùng ${currentVersion}, hiện có ${version}`
                : `Installed ${currentVersion}, available ${version}`}
            </p>
          </div>
          <button type="button" onClick={onLater} aria-label={isVi ? 'Để sau' : 'Close'} className="rounded-full p-2 text-muted-foreground hover:bg-hover hover:text-foreground">
            <X className="h-4 w-4" />
          </button>
        </div>
        <h3 className="mt-5 text-sm font-semibold">{isVi ? 'Có gì mới' : "What's new"}</h3>
        <div className="mt-2 max-h-64 overflow-y-auto whitespace-pre-wrap rounded-xl bg-card p-3 text-xs leading-relaxed text-muted-foreground">
          {notes.trim() || (isVi ? 'Không có ghi chú phát hành.' : 'No release notes provided.')}
        </div>
        <div className="mt-6 flex justify-end gap-2">
          <button type="button" onClick={onLater} className="rounded-full border border-border px-4 py-2 text-xs font-medium text-muted-foreground hover:bg-hover">
            {isVi ? 'Để sau' : 'Later'}
          </button>
          <button type="button" onClick={onDownload} className="inline-flex items-center gap-2 rounded-full bg-primary px-4 py-2 text-xs font-medium text-primary-foreground hover:opacity-90">
            <Download className="h-4 w-4" />
            {isVi ? 'Tải xuống' : 'Download'}
          </button>
        </div>
      </section>
    </div>
  )
}
