import { useEffect, useState } from 'react'
import { Bookmark, Hash, Loader2, Plus, Users, X } from 'lucide-react'
import { api } from '../api'
import type { Lang } from '../i18n'
import { dict } from '../i18n'
import type { TelegramDialogInfo, Vault } from '../types'

interface Props {
  open: boolean
  lang: Lang
  onVaultAdded: (vault: Vault) => void
  onClose: () => void
}

export function VaultModal({ open, lang, onVaultAdded, onClose }: Props) {
  const t = dict[lang]
  const [dialogs, setDialogs] = useState<TelegramDialogInfo[]>([])
  const [loading, setLoading] = useState(false)
  const [creating, setCreating] = useState(false)
  const [channelTitle, setChannelTitle] = useState('StreamVault Storage')
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!open) return
    setLoading(true)
    setError(null)
    api
      .listDialogs()
      .then(setDialogs)
      .catch((e) => setError(e instanceof Error ? e.message : String(e)))
      .finally(() => setLoading(false))
  }, [open])

  if (!open) return null

  const createChannel = async () => {
    if (!channelTitle.trim()) return
    setCreating(true)
    setError(null)
    try {
      const vault = await api.createChannelVault(
        channelTitle.trim(),
        'Private StreamVault storage channel'
      )
      onVaultAdded(vault)
      onClose()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setCreating(false)
    }
  }

  const attach = async (d: TelegramDialogInfo) => {
    setError(null)
    try {
      const vault = await api.attachVault({
        name: d.title,
        kind: d.kind,
        peer_id: d.peer_id,
        access_hash: d.access_hash,
      })
      onVaultAdded(vault)
      onClose()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4">
      <div className="flex max-h-[82vh] w-full max-w-lg flex-col overflow-hidden rounded-3xl border border-border bg-surface shadow-2xl">
        <div className="flex items-center justify-between px-6 py-4">
          <h3 className="text-[17px] font-medium">{t.addVault}</h3>
          <button
            onClick={onClose}
            className="rounded-full p-2 text-muted-foreground hover:bg-hover hover:text-foreground"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-5 overflow-y-auto px-6 pb-6">
          {error && (
            <div className="rounded-xl bg-destructive/10 px-3.5 py-2 text-xs text-destructive">
              {error}
            </div>
          )}

          <div className="rounded-2xl border border-border bg-muted/50 p-4">
            <div className="mb-2 text-xs font-medium text-foreground">{t.createChannel}</div>
            <div className="flex gap-2">
              <input
                value={channelTitle}
                onChange={(e) => setChannelTitle(e.target.value)}
                className="flex-1 rounded-xl border border-border bg-surface px-3.5 py-2 text-xs focus:border-primary focus:outline-none"
              />
              <button
                disabled={creating || !channelTitle.trim()}
                onClick={() => void createChannel()}
                className="flex items-center gap-1.5 rounded-full bg-primary px-4 py-2 text-xs font-medium text-primary-foreground hover:opacity-90 disabled:opacity-40"
              >
                {creating ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Plus className="h-3.5 w-3.5" />}
                Tạo kênh
              </button>
            </div>
          </div>

          <div>
            <div className="mb-2 text-xs font-medium text-muted-foreground">{t.attachDialog}</div>
            {loading ? (
              <div className="flex items-center justify-center py-8 text-xs text-muted-foreground">
                <Loader2 className="mr-2 h-4 w-4 animate-spin text-primary" />
                Đang tải danh sách kênh Telegram...
              </div>
            ) : (
              <div className="divide-y divide-border overflow-hidden rounded-2xl border border-border bg-card">
                {dialogs.map((d) => (
                  <button
                    key={`${d.kind}-${d.peer_id}`}
                    onClick={() => void attach(d)}
                    className="flex w-full items-center justify-between px-4 py-3 text-left transition hover:bg-hover"
                  >
                    <div className="flex min-w-0 items-center gap-3">
                      {d.kind === 'telegram_saved_messages' ? (
                        <Bookmark className="h-4 w-4 shrink-0 text-primary" />
                      ) : d.kind === 'telegram_channel' ? (
                        <Hash className="h-4 w-4 shrink-0 text-muted-foreground" />
                      ) : (
                        <Users className="h-4 w-4 shrink-0 text-muted-foreground" />
                      )}
                      <div className="min-w-0">
                        <div className="truncate text-[13px] font-medium">{d.title}</div>
                        <div className="font-mono text-[11px] text-muted-foreground">
                          id:{d.peer_id}
                        </div>
                      </div>
                    </div>
                    <span className="text-xs font-medium text-primary">Chọn</span>
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  )
}
