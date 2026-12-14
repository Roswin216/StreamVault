import { useEffect, useRef } from 'react'
import {
  Download,
  Eye,
  FolderOpen,
  HardDriveDownload,
  Info,
  Pencil,
  RotateCcw,
  Star,
  Trash2,
} from 'lucide-react'
import type { Lang } from '../i18n'
import { dict } from '../i18n'
import type { DriveNode } from '../types'

interface Props {
  x: number
  y: number
  node: DriveNode
  inTrash: boolean
  lang: Lang
  onClose: () => void
  onOpen: (node: DriveNode) => void
  onRestoreNtfs: (node: DriveNode) => void
  onDownload: (node: DriveNode) => void
  onRename: (node: DriveNode) => void
  onToggleStar: (node: DriveNode) => void
  onInspect: (node: DriveNode) => void
  onTrash: (node: DriveNode, trashed: boolean) => void
  onDeleteForever: (node: DriveNode) => void
}

export function FileContextMenu({
  x,
  y,
  node,
  inTrash,
  lang,
  onClose,
  onOpen,
  onRestoreNtfs,
  onDownload,
  onRename,
  onToggleStar,
  onInspect,
  onTrash,
  onDeleteForever,
}: Props) {
  const t = dict[lang]
  const ref = useRef<HTMLDivElement>(null)

  useEffect(() => {
    const down = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose()
    }
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }
    window.addEventListener('mousedown', down)
    window.addEventListener('keydown', key)
    return () => {
      window.removeEventListener('mousedown', down)
      window.removeEventListener('keydown', key)
    }
  }, [onClose])

  // Clamp inside viewport
  const left = Math.min(x, window.innerWidth - 230)
  const top = Math.min(y, window.innerHeight - 280)

  const itemCls =
    'flex w-full items-center gap-3 px-3.5 py-2 text-left text-[13px] text-foreground transition hover:bg-hover'

  return (
    <div
      ref={ref}
      style={{ left, top }}
      className="fixed z-50 w-56 overflow-hidden rounded-xl border border-border bg-popover py-1.5 shadow-xl"
    >
      {inTrash ? (
        <>
          <button
            className={itemCls}
            onClick={() => {
              onTrash(node, false)
              onClose()
            }}
          >
            <RotateCcw className="h-4 w-4 text-muted-foreground" />
            {t.restoreItem}
          </button>
          <div className="my-1 border-t border-border" />
          <button
            className={`${itemCls} text-destructive`}
            onClick={() => {
              onDeleteForever(node)
              onClose()
            }}
          >
            <Trash2 className="h-4 w-4" />
            {t.deleteForever}
          </button>
        </>
      ) : (
        <>
          {node.kind === 'folder' && (
            <button
              className={itemCls}
              onClick={() => {
                onOpen(node)
                onClose()
              }}
            >
              <FolderOpen className="h-4 w-4 text-muted-foreground" />
              {lang === 'vi' ? 'Mở thư mục' : 'Open folder'}
            </button>
          )}
          {node.kind === 'file' && (
            <>
              <button
                className={itemCls}
                onClick={() => {
                  onOpen(node)
                  onClose()
                }}
              >
                <Eye className="h-4 w-4 text-muted-foreground" />
                {t.preview}
              </button>
              <button
                className={itemCls}
                onClick={() => {
                  onDownload(node)
                  onClose()
                }}
              >
                <Download className="h-4 w-4 text-muted-foreground" />
                {t.download}
              </button>
            </>
          )}
          {node.kind === 'zip64_backup' && (
            <button
              className={itemCls}
              onClick={() => {
                onRestoreNtfs(node)
                onClose()
              }}
            >
              <HardDriveDownload className="h-4 w-4 text-primary" />
              <span className="font-medium">{t.restoreNtfs}</span>
            </button>
          )}

          <div className="my-1 border-t border-border" />

          <button
            className={itemCls}
            onClick={() => {
              onRename(node)
              onClose()
            }}
          >
            <Pencil className="h-4 w-4 text-muted-foreground" />
            <span className="flex-1">{t.rename}</span>
            <span className="text-[11px] text-muted-foreground">F2</span>
          </button>
          <button
            className={itemCls}
            onClick={() => {
              onToggleStar(node)
              onClose()
            }}
          >
            <Star
              className={`h-4 w-4 ${node.starred ? 'fill-amber-400 text-amber-400' : 'text-muted-foreground'}`}
            />
            {node.starred ? t.unstar : t.star}
          </button>
          <button
            className={itemCls}
            onClick={() => {
              onInspect(node)
              onClose()
            }}
          >
            <Info className="h-4 w-4 text-muted-foreground" />
            {t.inspector}
          </button>

          <div className="my-1 border-t border-border" />

          <button
            className={`${itemCls} text-destructive`}
            onClick={() => {
              onTrash(node, true)
              onClose()
            }}
          >
            <Trash2 className="h-4 w-4" />
            <span className="flex-1">{t.moveToTrash}</span>
            <span className="text-[11px] opacity-70">Del</span>
          </button>
        </>
      )}
    </div>
  )
}
