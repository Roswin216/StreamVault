import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  Activity,
  Archive,
  ArrowUpDown,
  Bookmark,
  Check,
  ChevronRight,
  Clock,
  Cloud,
  Contrast,
  Download,
  FolderPlus,
  FolderUp,
  HardDrive,
  Hash,
  Info,
  LayoutGrid,
  List,
  Lock,
  LogOut,
  Moon,
  MoreVertical,
  Pause,
  Play,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Star,
  Sun,
  Trash2,
  Upload,
  Users,
  X,
} from 'lucide-react'
import { api } from './api'
import { AuthModal } from './components/AuthModal'
import { BackupModal, RestoreModal } from './components/BackupRestoreModals'
import { FileContextMenu } from './components/ContextMenu'
import { DirectUploadModal } from './components/DirectUploadModal'
import { DropUploadModal } from './components/DropUploadModal'
import { DriveFileIcon, GooglePlusSvg } from './components/FileIcons'
import {
  computeJobMetrics,
  formatEta,
  InspectorDrawer,
  PreviewModal,
  TransferDrawer,
} from './components/InspectorAndPreview'
import { SettingsView } from './components/SettingsView'
import { UpdateDialog } from './components/UpdateDialog'
import { WindowTitlebar } from './components/WindowTitlebar'
import { MultiColorStorageBar, StorageOverviewView } from './components/StorageOverviewView'
import { VaultModal } from './components/VaultModal'
import { dict, fmtBytes, fmtDate, type Lang } from './i18n'
import { applyAppearanceToDocument, buildAppIconSvgString } from './themeEngine'
import { fetchLatestRelease, isNewerVersion, RELEASES_URL } from './updates'
import type {
  AppSettings,
  BreadcrumbItem,
  CheckpointSummary,
  DriveNode,
  DriveStats,
  DroppedPathInfo,
  JobInfo,
  SearchHit,
  SettingsPatch,
  StatusResponse,
  StorageOverviewResponse,
  ThemeModeId,
  Vault,
} from './types'

type NavView =
  | 'browse'
  | 'backups'
  | 'starred'
  | 'recent'
  | 'transfers'
  | 'storage'
  | 'trash'
  | 'settings'
type SortKey = 'name' | 'modified' | 'size'

const DEFAULT_SETTINGS: AppSettings = {
  app_icon: 'classic',
  theme_color: 'blue',
  color_style: 'vibrant',
  theme_mode: 'dark',
  language: 'vi',
  liquid_glass: false,
  mica_background: false,
  compact_layout: false,
  default_view: 'list',
  grid_columns: 4,
  default_upload_mode: 'direct',
  default_segment_mb: 256,
  default_codec: 'auto',
  default_deflate_level: 4,
  auto_resume_checkpoints: true,
  default_encrypt_backups: false,
  interop_mahmud_captions: true,
  interop_senapati_index: true,
  channel_scan_limit: 500,
  stream_chunk_mb: 4,
  autoplay_preview: true,
  background_audio: true,
  trash_auto_clear_days: 30,
  notify_on_complete: true,
  notify_on_error: true,
  app_lock_enabled: false,
  upload_workers: 4,
  max_retries: 6,
  proxy_url: null,
}

export default function App() {
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS)
  const [pinLocked, setPinLocked] = useState(false)
  const [pinUnlockInput, setPinUnlockInput] = useState('')
  const [pinError, setPinError] = useState(false)

  const [viewMode, setViewMode] = useState<'list' | 'grid'>('list')
  const [sortBy, setSortBy] = useState<SortKey>('name')
  const [sortAsc, setSortAsc] = useState(true)
  const [navView, setNavView] = useState<NavView>('browse')

  const [status, setStatus] = useState<StatusResponse | null>(null)
  const [activeVaultId, setActiveVaultId] = useState<string>('')
  const [currentParentId, setCurrentParentId] = useState<string | null>(null)
  const [nodes, setNodes] = useState<DriveNode[]>([])
  const [breadcrumbs, setBreadcrumbs] = useState<BreadcrumbItem[]>([])
  const [stats, setStats] = useState<DriveStats | null>(null)

  const [searchQuery, setSearchQuery] = useState('')
  const [searchHits, setSearchHits] = useState<SearchHit[] | null>(null)
  const [selectedNode, setSelectedNode] = useState<DriveNode | null>(null)
  const [inspectorOpen, setInspectorOpen] = useState(false)
  const [previewNode, setPreviewNode] = useState<DriveNode | null>(null)
  const [restoreNode, setRestoreNode] = useState<DriveNode | null>(null)

  const [jobs, setJobs] = useState<JobInfo[]>([])
  const [checkpoints, setCheckpoints] = useState<CheckpointSummary[]>([])
  const [sidebarStorage, setSidebarStorage] = useState<StorageOverviewResponse | null>(null)
  const [resumePassKey, setResumePassKey] = useState<string | null>(null)
  const [resumePassInput, setResumePassInput] = useState('')
  const [resumingKey, setResumingKey] = useState<string | null>(null)
  const [confirmDeleteCpKey, setConfirmDeleteCpKey] = useState<string | null>(null)
  const [deletingCpKey, setDeletingCpKey] = useState<string | null>(null)
  const [drawerDismissed, setDrawerDismissed] = useState(false)
  const [toast, setToast] = useState<{ msg: string; err?: boolean } | null>(null)
  const [updateInfo, setUpdateInfo] = useState<{ version: string; notes: string } | null>(null)
  const [checkingUpdates, setCheckingUpdates] = useState(false)
  const autoUpdateChecked = useRef(false)

  // Popovers & Modals
  const [newMenuOpen, setNewMenuOpen] = useState(false)
  const [accountMenuOpen, setAccountMenuOpen] = useState(false)
  const [authOpen, setAuthOpen] = useState(false)
  const [vaultModalOpen, setVaultModalOpen] = useState(false)
  const [directUploadOpen, setDirectUploadOpen] = useState(false)
  const [backupOpen, setBackupOpen] = useState(false)
  const [syncing, setSyncing] = useState(false)
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; node: DriveNode } | null>(null)

  // Drag & Drop (pointer-based internal drag + native desktop OS drop + browser fallback)
  const [dragNodeId, setDragNodeId] = useState<string | null>(null)
  const [dropTargetId, setDropTargetId] = useState<string | null>(null)
  const [dragGhostPos, setDragGhostPos] = useState<{ x: number; y: number } | null>(null)
  const [osDropActive, setOsDropActive] = useState(false)
  const [osDragPreview, setOsDragPreview] = useState<DroppedPathInfo[]>([])
  const [droppedItems, setDroppedItems] = useState<DroppedPathInfo[]>([])
  const [dropModalOpen, setDropModalOpen] = useState(false)

  const dragPointerRef = useRef<{
    nodeId: string
    startX: number
    startY: number
    active: boolean
  } | null>(null)
  const dropTargetRef = useRef<string | null>(null)
  const suppressClickRef = useRef(false)
  const dragActionsRef = useRef<{
    nodes: DriveNode[]
    move: (nodeId: string, destFolderId: string | null) => Promise<void>
    star: (node: DriveNode) => Promise<void>
    trash: (node: DriveNode, trashed: boolean) => Promise<void>
  }>({
    nodes: [],
    move: async () => {},
    star: async () => {},
    trash: async () => {},
  })

  const fileInputRef = useRef<HTMLInputElement>(null)
  const searchInputRef = useRef<HTMLInputElement>(null)

  const lang: Lang = settings.language
  const theme: ThemeModeId = settings.theme_mode
  const t = dict[lang]

  const notify = useCallback((msg: string, err = false) => {
    setToast({ msg, err })
    window.setTimeout(() => {
      setToast((prev) => (prev?.msg === msg ? null : prev))
    }, 3200)
  }, [])

  const updateSettings = useCallback(
    async (patch: SettingsPatch) => {
      setSettings((prev) => ({ ...prev, ...patch }))
      try {
        const saved = await api.updateSettings(patch)
        setSettings(saved)
      } catch (e) {
        notify(e instanceof Error ? e.message : String(e), true)
      }
    },
    [notify]
  )

  // Strip one-time local session bootstrap token from URL bar (already stored in HttpOnly cookie).
  useEffect(() => {
    if (window.location.search.includes('sv_token=')) {
      const clean = new URL(window.location.href)
      clean.searchParams.delete('sv_token')
      window.history.replaceState({}, '', clean.pathname + clean.search + clean.hash)
    }
  }, [])

  // Load persisted settings from backend on startup
  useEffect(() => {
    api
      .getSettings()
      .then((s) => {
        if ((s.theme_mode as string) === 'mica') {
          s.theme_mode = 'dark'
          s.mica_background = true
          void api.updateSettings({
            theme_mode: 'dark',
            mica_background: true,
          })
        }
        setSettings(s)
        setViewMode(s.default_view === 'grid' ? 'grid' : 'list')
        if (s.app_lock_enabled) setPinLocked(true)
      })
      .catch(() => {})
  }, [])

  // Apply Expressive Material 3 Appearance (10 theme colors, 4 styles, 4 modes, liquid glass, 12 icons)
  useEffect(() => {
    applyAppearanceToDocument(settings)
  }, [settings])

  const loadStorageSummary = useCallback(async () => {
    try {
      const ov = await api.getStorageOverview('all')
      setSidebarStorage(ov)
    } catch {
      // ignore transient error
    }
  }, [])

  const loadStatus = useCallback(async () => {
    try {
      const s = await api.status()
      setStatus(s)
      setJobs(s.active_jobs)
      setCheckpoints(s.checkpoints ?? [])
      setActiveVaultId((prev) => {
        if (prev && s.vaults.some((v) => v.id === prev)) return prev
        return s.vaults[0]?.id ?? ''
      })
      void loadStorageSummary()
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e), true)
    }
  }, [notify, loadStorageSummary])

  const checkForUpdates = useCallback(async (manual = false) => {
    if (!status?.version) {
      if (manual) notify(lang === 'vi' ? 'Chưa lấy được phiên bản hiện tại.' : 'Current version is not available yet.', true)
      return
    }
    setCheckingUpdates(true)
    try {
      const release = await fetchLatestRelease()
      if (isNewerVersion(release.version, status.version)) {
        setUpdateInfo(release)
      } else if (manual) {
        notify(lang === 'vi' ? 'Bạn đang dùng phiên bản mới nhất.' : 'You are already on the latest version.')
      }
    } catch (e) {
      if (manual) {
        notify(
          lang === 'vi'
            ? `Không thể kiểm tra cập nhật: ${e instanceof Error ? e.message : String(e)}`
            : `Could not check for updates: ${e instanceof Error ? e.message : String(e)}`,
          true
        )
      }
    } finally {
      setCheckingUpdates(false)
    }
  }, [status?.version, lang, notify])

  useEffect(() => {
    if (status?.version && !autoUpdateChecked.current) {
      autoUpdateChecked.current = true
      void checkForUpdates()
    }
  }, [status?.version, checkForUpdates])

  const loadDrive = useCallback(async () => {
    if (
      !activeVaultId ||
      navView === 'transfers' ||
      navView === 'settings' ||
      navView === 'storage'
    )
      return
    try {
      const res = await api.listNodes({
        vault_id: activeVaultId,
        view: navView,
        parent_id: navView === 'browse' ? currentParentId : null,
      })
      setNodes(res.nodes)
      setBreadcrumbs(res.breadcrumbs)
      setStats(res.stats)
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e), true)
    }
  }, [activeVaultId, navView, currentParentId, notify])

  useEffect(() => {
    void loadStatus()
  }, [loadStatus])

  useEffect(() => {
    void loadDrive()
  }, [loadDrive])

  // Real-time SSE job stream
  const prevJobStatesRef = useRef<Map<string, string>>(new Map())
  useEffect(() => {
    const map = prevJobStatesRef.current
    for (const j of jobs) map.set(j.id, j.state)
  }, [jobs])

  useEffect(() => {
    const es = new EventSource('/api/events')
    es.onmessage = (evt) => {
      try {
        const job = JSON.parse(evt.data) as JobInfo
        const isTerminal =
          job.state === 'completed' || job.state === 'cancelled' || job.state === 'failed'
        const prevState = prevJobStatesRef.current.get(job.id)
        prevJobStatesRef.current.set(job.id, job.state)
        if (prevState === undefined || (isTerminal && prevState !== job.state)) {
          setDrawerDismissed(false)
        }
        setJobs((prev) => {
          const idx = prev.findIndex((j) => j.id === job.id)
          if (idx >= 0) {
            const copy = [...prev]
            copy[idx] = job
            return copy
          }
          return [job, ...prev].slice(0, 15)
        })
        if (isTerminal) {
          void loadDrive()
          void loadStatus()
        }
      } catch {
        // ignore keepalive
      }
    }
    return () => es.close()
  }, [loadDrive, loadStatus])

  // Debounced Vietnamese accent-insensitive search
  useEffect(() => {
    const q = searchQuery.trim()
    if (!q || !activeVaultId) {
      setSearchHits(null)
      return
    }
    const timer = window.setTimeout(() => {
      api
        .searchNodes(activeVaultId, q)
        .then(setSearchHits)
        .catch(() => setSearchHits([]))
    }, 160)
    return () => window.clearTimeout(timer)
  }, [searchQuery, activeVaultId])

  // Keyboard shortcuts (inspired by senapati484/teledrive)
  const handleRename = useCallback(
    async (node: DriveNode) => {
      const next = window.prompt(t.rename, node.name)
      if (!next?.trim() || next.trim() === node.name) return
      try {
        const updated = await api.updateNode(node.id, { name: next.trim() })
        if (selectedNode?.id === node.id) setSelectedNode(updated)
        await loadDrive()
      } catch (e) {
        notify(e instanceof Error ? e.message : String(e), true)
      }
    },
    [t.rename, selectedNode, loadDrive, notify]
  )

  const handleTrash = useCallback(
    async (node: DriveNode, trashed: boolean) => {
      try {
        await api.updateNode(node.id, { trashed })
        if (selectedNode?.id === node.id) setSelectedNode(null)
        await loadDrive()
      } catch (e) {
        notify(e instanceof Error ? e.message : String(e), true)
      }
    },
    [selectedNode, loadDrive, notify]
  )

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null
      const typing =
        target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        searchInputRef.current?.focus()
        return
      }
      if (typing) return
      if (e.key === '/') {
        e.preventDefault()
        searchInputRef.current?.focus()
      } else if (e.key === 'Escape') {
        setSelectedNode(null)
        setCtxMenu(null)
        setNewMenuOpen(false)
        setAccountMenuOpen(false)
      } else if (e.key === 'F2' && selectedNode && navView !== 'trash') {
        e.preventDefault()
        void handleRename(selectedNode)
      } else if (e.key === 'Delete' && selectedNode && navView !== 'trash') {
        e.preventDefault()
        void handleTrash(selectedNode, true)
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [selectedNode, navView, handleRename, handleTrash])

  const activeVault: Vault | undefined = status?.vaults.find((v) => v.id === activeVaultId)

  const handleCreateFolder = async () => {
    setNewMenuOpen(false)
    const name = window.prompt(t.newFolder)
    if (!name?.trim() || !activeVaultId) return
    try {
      await api.createFolder(activeVaultId, currentParentId, name.trim())
      await loadDrive()
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e), true)
    }
  }

  const handleUploadFiles = async (fileList: FileList | File[]) => {
    if (!activeVaultId) return
    const files = Array.from(fileList)
    for (const file of files) {
      try {
        notify(`Đang tải lên ${file.name}...`)
        await api.uploadFile(activeVaultId, currentParentId, file)
        await loadDrive()
        notify(`Đã tải lên ${file.name}`)
      } catch (e) {
        notify(e instanceof Error ? e.message : String(e), true)
      }
    }
  }

  const handleMoveNode = async (nodeId: string, destFolderId: string | null) => {
    if (nodeId === destFolderId) return
    try {
      await api.updateNode(
        nodeId,
        destFolderId === null ? { move_to_root: true } : { parent_id: destFolderId }
      )
      notify(t.movedOk)
      await loadDrive()
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e), true)
    }
  }

  const handleToggleStar = async (node: DriveNode) => {
    try {
      const updated = await api.updateNode(node.id, { starred: !node.starred })
      if (selectedNode?.id === node.id) setSelectedNode(updated)
      await loadDrive()
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e), true)
    }
  }

  dragActionsRef.current = {
    nodes,
    move: handleMoveNode,
    star: handleToggleStar,
    trash: handleTrash,
  }

  const startNodePointerDrag = (e: React.PointerEvent, nodeId: string) => {
    if (navView === 'trash' || e.button !== 0) return
    const target = e.target as HTMLElement | null
    if (target?.closest('button, a, input, select, textarea')) return
    dragPointerRef.current = {
      nodeId,
      startX: e.clientX,
      startY: e.clientY,
      active: false,
    }
  }

  useEffect(() => {
    const isValidTarget = (target: string | null, draggedId: string): boolean => {
      if (!target) return false
      if (target === `folder:${draggedId}`) return false
      return true
    }

    const onPointerMove = (e: PointerEvent) => {
      const st = dragPointerRef.current
      if (!st) return
      if (!st.active) {
        if (Math.hypot(e.clientX - st.startX, e.clientY - st.startY) < 6) return
        st.active = true
        setDragNodeId(st.nodeId)
        window.getSelection()?.removeAllRanges()
      }
      setDragGhostPos({ x: e.clientX, y: e.clientY })
      const hit = document
        .elementFromPoint(e.clientX, e.clientY)
        ?.closest('[data-sv-drop-target]') as HTMLElement | null
      const attr = hit?.getAttribute('data-sv-drop-target') ?? null
      const valid = isValidTarget(attr, st.nodeId) ? attr : null
      if (dropTargetRef.current !== valid) {
        dropTargetRef.current = valid
        setDropTargetId(valid)
      }
    }

    const onPointerUp = () => {
      const st = dragPointerRef.current
      if (!st) return
      const target = dropTargetRef.current
      dragPointerRef.current = null
      dropTargetRef.current = null
      setDragNodeId(null)
      setDropTargetId(null)
      setDragGhostPos(null)

      if (!st.active) return
      suppressClickRef.current = true
      window.setTimeout(() => {
        suppressClickRef.current = false
      }, 0)

      if (!target) return
      const actions = dragActionsRef.current
      const dragged = actions.nodes.find((n) => n.id === st.nodeId)
      if (target === '__ROOT__' || target === 'nav:browse') {
        void actions.move(st.nodeId, null)
      } else if (target === 'nav:starred' && dragged && !dragged.starred) {
        void actions.star(dragged)
      } else if (target === 'nav:trash' && dragged) {
        void actions.trash(dragged, true)
      } else if (target.startsWith('folder:')) {
        const destId = target.slice('folder:'.length)
        if (destId && destId !== st.nodeId) {
          void actions.move(st.nodeId, destId)
        }
      }
    }

    const onPointerCancel = () => {
      dragPointerRef.current = null
      dropTargetRef.current = null
      setDragNodeId(null)
      setDropTargetId(null)
      setDragGhostPos(null)
    }

    window.addEventListener('pointermove', onPointerMove)
    window.addEventListener('pointerup', onPointerUp)
    window.addEventListener('pointercancel', onPointerCancel)
    return () => {
      window.removeEventListener('pointermove', onPointerMove)
      window.removeEventListener('pointerup', onPointerUp)
      window.removeEventListener('pointercancel', onPointerCancel)
    }
  }, [])

  // Native Windows Explorer drag-and-drop bridge (from StreamVault.exe wry drag_drop_handler)
  useEffect(() => {
    const onEnter = (evt: Event) => {
      const items = (evt as CustomEvent<{ items?: DroppedPathInfo[] }>).detail?.items ?? []
      setOsDragPreview(items)
      setOsDropActive(true)
    }
    const onOver = () => {
      setOsDropActive(true)
    }
    const onLeave = () => {
      setOsDropActive(false)
      setOsDragPreview([])
    }
    const onDrop = (evt: Event) => {
      setOsDropActive(false)
      setOsDragPreview([])
      const items = (evt as CustomEvent<{ items?: DroppedPathInfo[] }>).detail?.items ?? []
      if (items.length === 0) return
      setDroppedItems(items)
      setDropModalOpen(true)
    }

    window.addEventListener('sv-os-drag-enter', onEnter)
    window.addEventListener('sv-os-drag-over', onOver)
    window.addEventListener('sv-os-drag-leave', onLeave)
    window.addEventListener('sv-os-drop', onDrop)
    return () => {
      window.removeEventListener('sv-os-drag-enter', onEnter)
      window.removeEventListener('sv-os-drag-over', onOver)
      window.removeEventListener('sv-os-drag-leave', onLeave)
      window.removeEventListener('sv-os-drop', onDrop)
    }
  }, [])

  const handleDeleteForever = async (node: DriveNode) => {
    if (!window.confirm(`${t.deleteForever}: "${node.name}"?`)) return
    try {
      await api.deleteNodeForever(node.id, true)
      if (selectedNode?.id === node.id) setSelectedNode(null)
      await loadDrive()
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e), true)
    }
  }

  const handleSync = async (dir: 'push' | 'pull', vaultIdOverride?: string) => {
    const targetId = vaultIdOverride || activeVault?.id
    const targetVault = status?.vaults.find((v) => v.id === targetId) ?? activeVault
    if (!targetVault || targetVault.kind === 'local_segments') return
    setSyncing(true)
    try {
      if (dir === 'push') {
        await api.syncPush(targetVault.id)
        notify(t.syncSuccess)
      } else {
        const res = await api.syncPull(targetVault.id)
        notify(`${t.pullSuccess} (+${res.nodes_merged})`)
        await loadStatus()
        await loadDrive()
      }
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e), true)
    } finally {
      setSyncing(false)
    }
  }

  const handleScanChannel = async (vaultIdOverride?: string) => {
    const targetId = vaultIdOverride || activeVault?.id
    if (!targetId) return
    setSyncing(true)
    try {
      const rep = await api.syncScan(targetId)
      notify(
        lang === 'vi'
          ? `Đã quét ${rep.messages_scanned} tin nhắn · nhập +${rep.total_added} mục (TeleDrive: ${rep.imported_mahmud + rep.imported_senapati})`
          : `Scanned ${rep.messages_scanned} messages · imported +${rep.total_added} items (TeleDrive: ${rep.imported_mahmud + rep.imported_senapati})`
      )
      await loadStatus()
      await loadDrive()
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e), true)
    } finally {
      setSyncing(false)
    }
  }

  const openNode = (node: DriveNode) => {
    if (node.kind === 'folder') {
      setNavView('browse')
      setCurrentParentId(node.id)
      setSearchQuery('')
      setSelectedNode(null)
    } else if (node.kind === 'file') {
      setPreviewNode(node)
    } else if (node.kind === 'zip64_backup') {
      setSelectedNode(node)
      setInspectorOpen(true)
    }
  }

  const sortedNodes = useMemo(() => {
    const base: DriveNode[] = searchHits ? searchHits.map((h) => h.node) : nodes
    const copy = [...base]
    copy.sort((a, b) => {
      const af = a.kind === 'folder' ? 0 : 1
      const bf = b.kind === 'folder' ? 0 : 1
      if (af !== bf) return af - bf
      let cmp = 0
      if (sortBy === 'name') cmp = a.name.localeCompare(b.name)
      else if (sortBy === 'size') cmp = a.size - b.size
      else cmp = a.modified_at - b.modified_at
      return sortAsc ? cmp : -cmp
    })
    return copy
  }, [nodes, searchHits, sortBy, sortAsc])

  const folderItems = useMemo(() => sortedNodes.filter((n) => n.kind === 'folder'), [sortedNodes])
  const fileItems = useMemo(() => sortedNodes.filter((n) => n.kind !== 'folder'), [sortedNodes])

  const runningJobsCount = jobs.filter((j) => j.state === 'running').length

  const cycleTheme = () => {
    const next: ThemeModeId =
      theme === 'dark' ? 'amoled' : theme === 'amoled' ? 'light' : 'dark'
    void updateSettings({ theme_mode: next })
  }

  const initials = status?.account?.first_name
    ? status.account.first_name.slice(0, 1).toUpperCase()
    : 'S'

  const navItems: Array<{
    id: NavView
    label: string
    icon: typeof HardDrive
    badge?: number
    dropAction?: 'root' | 'star' | 'trash'
  }> = [
    { id: 'browse', label: t.myVault, icon: HardDrive, dropAction: 'root' },
    { id: 'backups', label: t.backups, icon: Archive },
    { id: 'recent', label: t.recent, icon: Clock },
    { id: 'starred', label: t.starred, icon: Star, dropAction: 'star' },
    {
      id: 'transfers',
      label: lang === 'vi' ? 'Truyền tải' : 'Transfers',
      icon: Activity,
      badge: runningJobsCount > 0 ? runningJobsCount : undefined,
    },
    { id: 'trash', label: t.trash, icon: Trash2, dropAction: 'trash' },
    { id: 'settings', label: lang === 'vi' ? 'Cài đặt' : 'Settings', icon: Settings },
  ]

  const headerIconSvg = useMemo(
    () => buildAppIconSvgString(settings.app_icon),
    [settings.app_icon]
  )

  const draggedNodeName = useMemo(
    () => (dragNodeId ? nodes.find((n) => n.id === dragNodeId)?.name ?? '' : ''),
    [dragNodeId, nodes]
  )

  const searchHitsById = useMemo(() => {
    if (!searchHits) return null
    const map = new Map<string, string[]>()
    for (const h of searchHits) {
      map.set(h.node.id, h.matched_entries)
    }
    return map
  }, [searchHits])

  return (
    <div
      className={`flex h-screen flex-col overflow-hidden sv-app-shell bg-background text-foreground ${
        dragNodeId ? 'select-none' : ''
      }`}
      onClick={() => {
        if (newMenuOpen) setNewMenuOpen(false)
        if (accountMenuOpen) setAccountMenuOpen(false)
      }}
    >
      <input
        ref={fileInputRef}
        type="file"
        multiple
        className="hidden"
        onChange={(e) => {
          if (e.target.files?.length) {
            void handleUploadFiles(e.target.files)
            e.target.value = ''
          }
        }}
      />

      <WindowTitlebar iconSvg={headerIconSvg} />

      {/* Top App Bar (Google Drive / senapati484/teledrive layout — flat on ambient canvas) */}
      <header className="sv-glass-bar relative z-20 flex h-15 shrink-0 items-center justify-between px-4">
        {/* Left brand aligned with sidebar */}
        <div className="flex w-[240px] shrink-0 items-center gap-2.5 pl-1">
          <div
            className="h-7 w-7 shrink-0 [&>svg]:h-full [&>svg]:w-full"
            dangerouslySetInnerHTML={{ __html: headerIconSvg }}
          />
          <span className="text-[19px] font-normal tracking-tight text-foreground">
            StreamVault
          </span>
        </div>

        {/* Center Google Drive Pill Search Bar */}
        <div className="mx-3 flex max-w-2xl flex-1 items-center">
          <div className="relative flex w-full items-center">
            <Search className="pointer-events-none absolute left-4 h-4.5 w-4.5 text-muted-foreground" />
            <input
              ref={searchInputRef}
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder={t.searchPlaceholder}
              className="h-11 w-full rounded-full bg-secondary pl-11 pr-10 text-[13.5px] text-foreground placeholder:text-muted-foreground transition focus:bg-surface focus:shadow-md focus:outline-none focus:ring-1 focus:ring-border"
            />
            {searchQuery && (
              <button
                onClick={() => setSearchQuery('')}
                className="absolute right-2.5 rounded-full p-1.5 text-muted-foreground hover:bg-hover"
              >
                <X className="h-4 w-4" />
              </button>
            )}
          </div>
        </div>

        {/* Right utility bar */}
        <div className="flex items-center gap-1">
          {activeVault && activeVault.kind !== 'local_segments' && status?.telegram_authorized && (
            <button
              disabled={syncing}
              onClick={() => void handleScanChannel()}
              title={
                lang === 'vi'
                  ? 'Quét & đồng bộ kênh (TeleDrive Mahmud + Senapati + Telegram)'
                  : 'Scan & Sync channel (Mahmud + Senapati TeleDrive Interop)'
              }
              className="rounded-full p-2 text-muted-foreground transition hover:bg-hover hover:text-foreground"
            >
              <RefreshCw className={`h-4.5 w-4.5 ${syncing ? 'animate-spin' : ''}`} />
            </button>
          )}

          <button
            onClick={() => setNavView('settings')}
            title={lang === 'vi' ? 'Cài đặt & Tùy biến giao diện' : 'Settings & Appearance'}
            className={`rounded-full p-2 transition ${
              navView === 'settings'
                ? 'bg-accent text-accent-foreground'
                : 'text-muted-foreground hover:bg-hover hover:text-foreground'
            }`}
          >
            <Settings className="h-4.5 w-4.5" />
          </button>

          <button
            onClick={cycleTheme}
            title={`Theme: ${theme.toUpperCase()} (Light / Dark / AMOLED)`}
            className="rounded-full p-2 text-muted-foreground transition hover:bg-hover hover:text-foreground"
          >
            {theme === 'light' ? (
              <Sun className="h-4.5 w-4.5" />
            ) : theme === 'amoled' ? (
              <Contrast className="h-4.5 w-4.5" />
            ) : (
              <Moon className="h-4.5 w-4.5" />
            )}
          </button>

          <button
            onClick={() => void updateSettings({ language: lang === 'vi' ? 'en' : 'vi' })}
            className="rounded-full px-2.5 py-1.5 text-xs font-medium text-muted-foreground transition hover:bg-hover hover:text-foreground"
          >
            {lang.toUpperCase()}
          </button>

          {/* Account Avatar & Popover */}
          <div className="relative ml-1">
            <button
              onClick={(e) => {
                e.stopPropagation()
                setAccountMenuOpen((o) => !o)
              }}
              className="flex h-8 w-8 items-center justify-center rounded-full bg-primary text-xs font-semibold text-primary-foreground transition hover:opacity-90"
              title={status?.account?.first_name || t.connectTelegram}
            >
              {initials}
            </button>

            {accountMenuOpen && (
              <div
                onClick={(e) => e.stopPropagation()}
                className="absolute right-0 top-10 z-40 w-72 overflow-hidden rounded-2xl border border-border bg-popover p-3 shadow-2xl"
              >
                {status?.telegram_authorized && status.account ? (
                  <div className="space-y-3">
                    <div className="flex items-center gap-3 px-1">
                      <div className="flex h-10 w-10 items-center justify-center rounded-full bg-primary text-sm font-semibold text-primary-foreground">
                        {initials}
                      </div>
                      <div className="min-w-0">
                        <div className="truncate text-sm font-medium">
                          {status.account.first_name}
                        </div>
                        <div className="truncate text-xs text-muted-foreground">
                          {status.account.username
                            ? `@${status.account.username}`
                            : `ID ${status.account.user_id}`}
                        </div>
                      </div>
                    </div>

                    {activeVault && activeVault.kind !== 'local_segments' && (
                      <div className="space-y-1.5">
                        <button
                          disabled={syncing}
                          onClick={() => {
                            setAccountMenuOpen(false)
                            void handleScanChannel()
                          }}
                          className="flex w-full items-center justify-center gap-1.5 rounded-full bg-accent py-1.5 text-xs font-medium text-accent-foreground hover:opacity-90"
                        >
                          <RefreshCw className={`h-3.5 w-3.5 ${syncing ? 'animate-spin' : ''}`} />
                          {lang === 'vi' ? 'Quét & đồng bộ TeleDrive' : 'Scan TeleDrive Channel'}
                        </button>
                        <div className="grid grid-cols-2 gap-1.5">
                          <button
                            disabled={syncing}
                            onClick={() => void handleSync('push')}
                            className="flex items-center justify-center gap-1.5 rounded-full border border-border py-1.5 text-xs font-medium hover:bg-hover"
                          >
                            <RefreshCw className="h-3.5 w-3.5" />
                            Push Index
                          </button>
                          <button
                            disabled={syncing}
                            onClick={() => void handleSync('pull')}
                            className="flex items-center justify-center gap-1.5 rounded-full border border-border py-1.5 text-xs font-medium hover:bg-hover"
                          >
                            <Download className="h-3.5 w-3.5" />
                            Pull Sync
                          </button>
                        </div>
                      </div>
                    )}

                    <div className="border-t border-border pt-2">
                      <button
                        onClick={async () => {
                          setAccountMenuOpen(false)
                          await api.authLogout()
                          await loadStatus()
                        }}
                        className="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 text-xs text-destructive hover:bg-hover"
                      >
                        <LogOut className="h-4 w-4" />
                        {t.signOut}
                      </button>
                    </div>
                  </div>
                ) : (
                  <div className="space-y-3 p-1">
                    <div className="text-xs text-muted-foreground">
                      Chưa kết nối tài khoản Telegram. Đăng nhập để sao lưu không giới hạn dung lượng.
                    </div>
                    <button
                      onClick={() => {
                        setAccountMenuOpen(false)
                        setAuthOpen(true)
                      }}
                      className="flex w-full items-center justify-center gap-2 rounded-full bg-primary py-2 text-xs font-medium text-primary-foreground hover:opacity-90"
                    >
                      <Cloud className="h-4 w-4" />
                      {t.connectTelegram}
                    </button>
                  </div>
                )}

                <div className="mt-3 border-t border-border pt-2.5">
                  <div className="mb-1.5 px-1 text-[11px] text-muted-foreground">Giao diện</div>
                  <div className="grid grid-cols-3 gap-1 rounded-full bg-secondary p-1 text-[11px]">
                    {(['light', 'dark', 'amoled'] as const).map((m) => (
                      <button
                        key={m}
                        onClick={() => void updateSettings({ theme_mode: m })}
                        className={`rounded-full py-1 font-medium capitalize transition ${
                          theme === m
                            ? 'bg-surface text-foreground shadow-sm'
                            : 'text-muted-foreground hover:text-foreground'
                        }`}
                      >
                        {m}
                      </button>
                    ))}
                  </div>
                </div>
              </div>
            )}
          </div>
        </div>
      </header>

      {/* Main Body: Left Sidebar + Inset Rounded Surface Sheet + Optional Right Info Sheet */}
      <div className="flex flex-1 overflow-hidden">
        {/* Left Navigation Sidebar (Google Drive / senapati484 + Mahmud0808 multi-vaults) */}
        <aside className="relative z-10 flex w-[252px] shrink-0 flex-col px-3 pb-4">
          {/* Elevated "+ New" Google Drive FAB */}
          <div className="relative px-1 pb-3 pt-1">
            <button
              onClick={(e) => {
                e.stopPropagation()
                setNewMenuOpen((o) => !o)
              }}
              className="flex h-13 items-center gap-3 rounded-[16px] border border-border bg-card px-4.5 text-[14px] font-medium text-foreground shadow-sm transition hover:bg-hover hover:shadow-md"
            >
              <GooglePlusSvg className="h-5.5 w-5.5" />
              <span>{t.newBtn}</span>
            </button>

            {newMenuOpen && (
              <div
                onClick={(e) => e.stopPropagation()}
                className="absolute left-1 top-15 z-40 w-76 overflow-hidden rounded-xl border border-border bg-popover py-1.5 shadow-xl"
              >
                <button
                  onClick={() => void handleCreateFolder()}
                  className="flex w-full items-center gap-3 px-4 py-2.5 text-left text-[13px] hover:bg-hover"
                >
                  <FolderPlus className="h-4.5 w-4.5 text-muted-foreground" />
                  {t.newFolder}
                </button>
                <button
                  onClick={() => {
                    setNewMenuOpen(false)
                    setDirectUploadOpen(true)
                  }}
                  className="flex w-full items-center gap-3 px-4 py-2.5 text-left text-[13px] font-medium text-primary hover:bg-hover"
                >
                  <FolderUp className="h-4.5 w-4.5" />
                  <div>
                    <div>
                      {lang === 'vi'
                        ? 'Tải tệp / thư mục không nén'
                        : 'Direct Uncompressed Upload'}
                    </div>
                    <div className="text-[11px] font-normal text-muted-foreground">
                      {lang === 'vi'
                        ? 'Giữ nguyên từng tệp · Tương thích 2 app TeleDrive'
                        : 'No ZIP · Compatible with both TeleDrive apps'}
                    </div>
                  </div>
                </button>
                <button
                  onClick={() => {
                    setNewMenuOpen(false)
                    fileInputRef.current?.click()
                  }}
                  className="flex w-full items-center gap-3 px-4 py-2.5 text-left text-[13px] hover:bg-hover"
                >
                  <Upload className="h-4.5 w-4.5 text-muted-foreground" />
                  {t.uploadFiles}
                </button>
                <div className="my-1.5 border-t border-border" />
                <button
                  onClick={() => {
                    setNewMenuOpen(false)
                    setBackupOpen(true)
                  }}
                  className="flex w-full items-center gap-3 px-4 py-2.5 text-left text-[13px] hover:bg-hover"
                >
                  <Archive className="h-4.5 w-4.5 text-muted-foreground" />
                  <div>
                    <div>{t.zeroDiskBackup}</div>
                    <div className="text-[11px] font-normal text-muted-foreground">
                      ZIP64 · NTFS 100 ns · 0 MB ổ tạm
                    </div>
                  </div>
                </button>
              </div>
            )}
          </div>

          {/* Primary Pill Navigation */}
          <nav className="space-y-0.5">
            {navItems.map((item) => {
              const Icon = item.icon
              const active = navView === item.id && !searchQuery
              const dropOver = dropTargetId === `nav:${item.id}`
              return (
                <button
                  key={item.id}
                  data-sv-drop-target={item.dropAction ? `nav:${item.id}` : undefined}
                  onClick={() => {
                    setNavView(item.id)
                    setSearchQuery('')
                    if (item.id !== 'browse') setCurrentParentId(null)
                  }}
                  className={`flex h-9 w-full items-center gap-3.5 rounded-lg px-4 text-[13.5px] transition ${
                    dropOver
                      ? 'bg-accent text-accent-foreground ring-2 ring-primary'
                      : active
                        ? 'bg-accent font-medium text-accent-foreground'
                        : 'text-foreground/85 hover:bg-hover'
                  }`}
                >
                  <Icon className="h-4.5 w-4.5 shrink-0" />
                  <span className="flex-1 truncate text-left">{item.label}</span>
                  {item.badge !== undefined && (
                    <span className="rounded-full bg-primary px-2 py-0.5 text-[10.5px] font-semibold text-primary-foreground tabular-nums">
                      {item.badge}
                    </span>
                  )}
                </button>
              )
            })}
          </nav>

          {/* Drives / Vaults Switcher (Mahmud0808/TeleDrive multi-drive pattern) */}
          <div className="mt-5 flex-1 overflow-y-auto border-t border-border pt-3">
            <div className="mb-1.5 flex items-center justify-between px-3">
              <span className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                {t.vaults}
              </span>
              <button
                onClick={() => {
                  if (status?.telegram_authorized) setVaultModalOpen(true)
                  else setAuthOpen(true)
                }}
                title={t.addVault}
                className="rounded-full p-1 text-muted-foreground hover:bg-hover hover:text-foreground"
              >
                <Plus className="h-3.5 w-3.5" />
              </button>
            </div>
            <div className="space-y-0.5">
              {status?.vaults.map((v) => {
                const Icon =
                  v.kind === 'local_segments'
                    ? HardDrive
                    : v.kind === 'telegram_saved_messages'
                      ? Bookmark
                      : v.kind === 'telegram_channel'
                        ? Hash
                        : Users
                const selected = v.id === activeVaultId
                return (
                  <button
                    key={v.id}
                    onClick={() => {
                      setActiveVaultId(v.id)
                      setCurrentParentId(null)
                      setSelectedNode(null)
                      if (navView === 'transfers' || navView === 'settings' || navView === 'storage')
                        setNavView('browse')
                    }}
                    className={`flex h-8.5 w-full items-center gap-3 rounded-lg px-3.5 text-left text-[13px] transition ${
                      selected
                        ? 'bg-secondary font-medium text-foreground'
                        : 'text-muted-foreground hover:bg-hover hover:text-foreground'
                    }`}
                  >
                    <Icon className="h-4 w-4 shrink-0" />
                    <span className="truncate">{v.name}</span>
                  </button>
                )
              })}
            </div>
          </div>

          {/* Interactive Multi-Category Storage Overview Widget (Mahmud0808 + senapati484) */}
          <div className="mt-2 border-t border-border px-2 pt-2.5">
            <button
              onClick={() => {
                setNavView('storage')
                setSearchQuery('')
              }}
              className={`w-full rounded-2xl p-2.5 text-left transition ${
                navView === 'storage' ? 'bg-accent/70' : 'hover:bg-hover'
              }`}
              title={lang === 'vi' ? 'Xem tổng quan bộ nhớ chi tiết' : 'Open Storage Overview'}
            >
              <div className="mb-2 flex items-center justify-between text-xs">
                <span className="flex items-center gap-2 font-medium text-foreground">
                  <Cloud className="h-4 w-4 text-primary" />
                  {lang === 'vi' ? 'Bộ nhớ' : 'Storage'}
                </span>
                <ChevronRight className="h-3.5 w-3.5 text-muted-foreground" />
              </div>

              <MultiColorStorageBar
                slices={sidebarStorage?.overview.categories ?? []}
                heightClass="h-2"
              />

              {(() => {
                const ov = sidebarStorage?.overview
                const activeLiveBytes = jobs
                  .filter((j) => j.state === 'running')
                  .reduce((acc, j) => acc + (j.bytes_uploaded ?? 0), 0)
                const cloudDone = ov?.total_cloud_stored_bytes ?? stats?.stored_bytes ?? 0
                const inProg = Math.max(ov?.total_in_progress_bytes ?? 0, activeLiveBytes)
                const totalUsed = cloudDone + inProg
                const totalItems = (ov?.total_files ?? 0) + (ov?.total_backups ?? 0)
                const totalSegs =
                  (ov?.total_segments ?? 0) + (ov?.total_in_progress_segments ?? 0)
                return (
                  <div className="mt-2 space-y-0.5 text-[11px] tabular-nums">
                    <div className="flex items-center justify-between text-foreground">
                      <span className="font-mono font-medium">{fmtBytes(totalUsed)}</span>
                      <span className="text-[10.5px] text-muted-foreground">
                        {lang === 'vi' ? 'Không giới hạn' : 'Unlimited'}
                      </span>
                    </div>
                    <div className="truncate text-[10.5px] text-muted-foreground">
                      {totalItems} {lang === 'vi' ? 'mục' : 'items'} · {totalSegs}{' '}
                      {lang === 'vi' ? 'mảnh' : 'segs'}
                      {inProg > 0
                        ? ` · ${lang === 'vi' ? 'Checkpoint' : 'In-progress'} ${fmtBytes(inProg)}`
                        : ''}
                    </div>
                  </div>
                )
              })()}
            </button>
            {!status?.telegram_authorized && (
              <button
                onClick={() => setAuthOpen(true)}
                className="mt-2 w-full rounded-full border border-border py-1.5 text-xs font-medium text-primary transition hover:bg-hover"
              >
                {t.connectTelegram}
              </button>
            )}
          </div>
        </aside>

        {/* Main Inset Rounded File Sheet (Google Drive Signature Surface) */}
        <section
          className="sv-glass-surface relative z-0 mb-3 mr-3 flex flex-1 flex-col overflow-hidden rounded-xl border border-border bg-surface"
          onDragOver={(e) => {
            if (e.dataTransfer.types.includes('Files')) {
              e.preventDefault()
              setOsDropActive(true)
            }
          }}
          onDragLeave={(e) => {
            if (e.currentTarget === e.target) setOsDropActive(false)
          }}
          onDrop={(e) => {
            if (!e.dataTransfer.types.includes('Files')) return
            e.preventDefault()
            setOsDropActive(false)
            setOsDragPreview([])
            // In browser mode (outside StreamVault.exe), detect folder drops gracefully
            const dtItems = Array.from(e.dataTransfer.items ?? [])
            const hasDirectory = dtItems.some((item) => {
              const entry = (
                item as DataTransferItem & {
                  webkitGetAsEntry?: () => { isDirectory?: boolean } | null
                }
              ).webkitGetAsEntry?.()
              return Boolean(entry?.isDirectory)
            })
            if (hasDirectory) {
              notify(
                lang === 'vi'
                  ? 'Trình duyệt không hỗ trợ đọc thư mục khi kéo thả. Hãy mở StreamVault.exe hoặc bấm "+ Tạo mới" → Backup ZIP64 / Tải trực tiếp.'
                  : 'Browser mode cannot read dropped folders. Use StreamVault.exe or "+ New" → Backup ZIP64 / Direct Upload.',
                true
              )
              return
            }
            if (e.dataTransfer.files?.length > 0) {
              void handleUploadFiles(e.dataTransfer.files)
            }
          }}
        >
          {/* OS File / Folder Drop Overlay */}
          {osDropActive && (
            <div className="pointer-events-none absolute inset-3 z-40 flex flex-col items-center justify-center rounded-2xl border-2 border-dashed border-primary bg-surface/92 px-6 text-center backdrop-blur-sm">
              <Upload className="mb-2.5 h-10 w-10 text-primary" />
              <div className="text-[15px] font-medium text-foreground">
                {osDragPreview.length > 0
                  ? lang === 'vi'
                    ? `Thả ${osDragPreview.length} mục vào StreamVault`
                    : `Drop ${osDragPreview.length} item(s) into StreamVault`
                  : t.dropToUpload}
              </div>
              <div className="mt-1 text-xs text-muted-foreground">
                {osDragPreview.length > 0
                  ? osDragPreview
                      .slice(0, 3)
                      .map((i) => i.name)
                      .join(', ') +
                    (osDragPreview.length > 3 ? ` (+${osDragPreview.length - 3})` : '')
                  : lang === 'vi'
                    ? 'Hỗ trợ kéo thả cả thư mục (ZIP64 nén RAM hoặc tải trực tiếp)'
                    : 'Supports folders (Zero-Disk ZIP64 or Direct Upload)'}
              </div>
            </div>
          )}

          {/* Sheet Header Toolbar (hidden inside SettingsView & StorageOverviewView) */}
          {navView !== 'settings' && navView !== 'storage' && (
          <div className="flex h-13 shrink-0 items-center justify-between border-b border-border px-5">
            {/* Breadcrumb Path */}
            <div className="flex min-w-0 items-center gap-1 overflow-x-auto text-[15px]">
              {searchQuery ? (
                <span className="font-normal">
                  {lang === 'vi' ? `Kết quả cho "${searchQuery}"` : `Search results for "${searchQuery}"`}
                </span>
              ) : navView === 'transfers' ? (
                <span className="font-normal">
                  {lang === 'vi' ? 'Quản lý truyền tải & sao lưu' : 'Transfers & Backups'}
                </span>
              ) : navView !== 'browse' ? (
                <span className="font-normal">
                  {navItems.find((n) => n.id === navView)?.label}
                </span>
              ) : (
                <>
                  <button
                    data-sv-drop-target="__ROOT__"
                    onClick={() => setCurrentParentId(null)}
                    className={`rounded-full px-3 py-1 transition ${
                      dropTargetId === '__ROOT__'
                        ? 'bg-accent text-accent-foreground ring-2 ring-primary'
                        : 'hover:bg-hover'
                    }`}
                  >
                    {activeVault?.name ?? t.myVault}
                  </button>
                  {breadcrumbs.map((b) => (
                    <div key={b.id} className="flex items-center gap-0.5">
                      <ChevronRight className="h-4 w-4 text-muted-foreground" />
                      <button
                        data-sv-drop-target={`folder:${b.id}`}
                        onClick={() => setCurrentParentId(b.id)}
                        className={`rounded-full px-3 py-1 transition ${
                          dropTargetId === `folder:${b.id}`
                            ? 'bg-accent text-accent-foreground ring-2 ring-primary'
                            : 'hover:bg-hover'
                        }`}
                      >
                        {b.name}
                      </button>
                    </div>
                  ))}
                </>
              )}
            </div>

            {/* Right Controls: Sort, Authentic Google Drive List/Grid Pill Toggle, Info (i) */}
            {navView !== 'transfers' && (
              <div className="flex shrink-0 items-center gap-2">
                <button
                  onClick={() => {
                    const order: SortKey[] = ['name', 'modified', 'size']
                    const next = order[(order.indexOf(sortBy) + 1) % order.length]
                    setSortBy(next)
                  }}
                  className="flex items-center gap-1.5 rounded-full px-2.5 py-1.5 text-xs text-muted-foreground hover:bg-hover hover:text-foreground"
                  title="Đổi tiêu chí sắp xếp"
                >
                  <ArrowUpDown className="h-3.5 w-3.5" />
                  <span className="hidden sm:inline">
                    {sortBy === 'name' ? t.name : sortBy === 'size' ? t.size : t.modified}
                  </span>
                </button>

                {/* Google Drive Segmented List/Grid Toggle */}
                <div className="flex overflow-hidden rounded-lg border border-border">
                  <button
                    onClick={() => setViewMode('list')}
                    className={`flex items-center gap-1 px-2.5 py-1.5 text-xs transition ${
                      viewMode === 'list'
                        ? 'bg-accent text-accent-foreground'
                        : 'text-muted-foreground hover:bg-hover'
                    }`}
                    title="List layout"
                  >
                    {viewMode === 'list' && <Check className="h-3.5 w-3.5" />}
                    <List className="h-3.5 w-3.5" />
                  </button>
                  <button
                    onClick={() => setViewMode('grid')}
                    className={`flex items-center gap-1 border-l border-border px-2.5 py-1.5 text-xs transition ${
                      viewMode === 'grid'
                        ? 'bg-accent text-accent-foreground'
                        : 'text-muted-foreground hover:bg-hover'
                    }`}
                    title="Grid layout"
                  >
                    {viewMode === 'grid' && <Check className="h-3.5 w-3.5" />}
                    <LayoutGrid className="h-3.5 w-3.5" />
                  </button>
                </div>

                <button
                  onClick={() => setInspectorOpen((o) => !o)}
                  title={t.inspector}
                  className={`rounded-full p-2 transition ${
                    inspectorOpen
                      ? 'bg-accent text-accent-foreground'
                      : 'text-muted-foreground hover:bg-hover hover:text-foreground'
                  }`}
                >
                  <Info className="h-4.5 w-4.5" />
                </button>
              </div>
            )}
          </div>
          )}

          {/* Sheet Content Area */}
          <div className="flex-1 overflow-y-auto">
            {navView === 'settings' ? (
              <SettingsView
                lang={lang}
                settings={settings}
                account={status?.account}
                savedApiId={status?.saved_api_id}
                vaults={status?.vaults ?? []}
                activeVaultId={activeVaultId}
                version={status?.version ?? '1.1.0'}
                checkingUpdates={checkingUpdates}
                onCheckUpdates={() => void checkForUpdates(true)}
                onUpdateSettings={updateSettings}
                onOpenAuth={() => setAuthOpen(true)}
                onLogout={async () => {
                  await api.authLogout()
                  await loadStatus()
                  notify(lang === 'vi' ? 'Đã đăng xuất Telegram' : 'Signed out')
                }}
                onScanChannel={(vid) => handleScanChannel(vid)}
                onSyncPush={(vid) => handleSync('push', vid)}
                onNotify={notify}
              />
            ) : navView === 'storage' ? (
              <StorageOverviewView
                lang={lang}
                activeVaultId={activeVaultId}
                telegramAuthorized={Boolean(status?.telegram_authorized)}
                onSelectVault={(vid) => {
                  setActiveVaultId(vid)
                  setCurrentParentId(null)
                  setNavView('browse')
                }}
                onOpenTransfers={() => setNavView('transfers')}
                onOpenNode={(node) => {
                  setActiveVaultId(node.vault_id)
                  setSelectedNode(node)
                  setInspectorOpen(true)
                  setNavView('browse')
                }}
                onScanChannel={(vid) => handleScanChannel(vid)}
                onNotify={notify}
              />
            ) : navView === 'transfers' ? (
              /* Dedicated Transfers & Resumable Checkpoints Screen */
              <div className="mx-auto max-w-3xl space-y-5 p-6">
                {/* Active & Recent Transfers */}
                <div className="space-y-3">
                  <div className="flex items-center justify-between">
                    <h3 className="text-xs font-medium uppercase tracking-wider text-muted-foreground">
                      {lang === 'vi' ? 'Tác vụ đang chạy & gần đây' : 'Active & Recent Transfers'}
                    </h3>
                    {jobs.some((j) => j.state !== 'running') && (
                      <button
                        onClick={async () => {
                          await api.clearFinishedJobs()
                          setJobs((prev) => prev.filter((j) => j.state === 'running'))
                        }}
                        className="rounded-full border border-border px-3.5 py-1 text-xs font-medium text-muted-foreground hover:bg-hover hover:text-foreground"
                      >
                        {lang === 'vi' ? 'Dọn đã xong / đã dừng' : 'Clear finished'}
                      </button>
                    )}
                  </div>

                  {jobs.length === 0 ? (
                    <div className="rounded-2xl border border-border/70 bg-card/60 py-10 text-center text-sm text-muted-foreground">
                      {t.noTransfers}
                    </div>
                  ) : (
                    jobs.map((job) => {
                      const m = computeJobMetrics(job)
                      const eta = job.state === 'running' ? formatEta(job.eta_seconds, lang) : null
                      const stageBadge =
                        job.stage === 'queued'
                          ? lang === 'vi'
                            ? 'Đang xếp hàng'
                            : 'Queued'
                          : job.stage === 'scanning'
                            ? lang === 'vi'
                              ? 'Đang quét'
                              : 'Scanning'
                          : job.stage === 'uploading'
                            ? lang === 'vi'
                              ? 'Đang tải lên Telegram'
                              : 'Uploading'
                            : job.stage === 'resuming'
                              ? lang === 'vi'
                                ? 'Đang nối checkpoint'
                                : 'Resuming'
                              : job.stage === 'packing'
                                ? lang === 'vi'
                                  ? 'Đang nén ZIP64 (RAM)'
                                  : 'Packing RAM'
                                : job.stage === 'finalizing'
                                  ? lang === 'vi'
                                    ? 'Hoàn tất & đồng bộ'
                                    : 'Finalizing'
                                  : job.state === 'completed'
                                    ? lang === 'vi'
                                      ? 'Hoàn tất'
                                      : 'Completed'
                                    : job.state === 'cancelled'
                                      ? lang === 'vi'
                                        ? 'Đã tạm dừng'
                                        : 'Paused'
                                      : job.state

                      return (
                        <div
                          key={job.id}
                          className="space-y-3 rounded-2xl border border-border bg-card p-4"
                        >
                          <div className="flex items-start justify-between gap-3">
                            <div className="min-w-0">
                              <div className="flex flex-wrap items-center gap-2">
                                <span className="truncate text-sm font-medium">{job.title}</span>
                                <span
                                  className={`rounded-full px-2 py-0.5 text-[10.5px] font-medium ${
                                    job.state === 'completed'
                                      ? 'bg-emerald-500/15 text-emerald-500'
                                      : job.state === 'failed'
                                        ? 'bg-destructive/15 text-destructive'
                                        : job.state === 'cancelled'
                                          ? 'bg-amber-500/15 text-amber-500'
                                          : 'bg-accent text-accent-foreground'
                                  }`}
                                >
                                  {stageBadge}
                                </span>
                                {job.resumed_segments > 0 && (
                                  <span className="rounded-full bg-emerald-500/15 px-2 py-0.5 text-[10.5px] font-medium text-emerald-500">
                                    {lang === 'vi'
                                      ? `Đã nối ${job.resumed_segments} mảnh cũ`
                                      : `Resumed ${job.resumed_segments}`}
                                  </span>
                                )}
                              </div>
                              <div className="mt-1 text-xs text-muted-foreground">{job.phase}</div>
                            </div>

                            <div className="flex shrink-0 items-center gap-2.5">
                              <div className="text-right font-mono tabular-nums">
                                <div className="text-sm font-semibold text-foreground">
                                  {m.pctLabel}
                                </div>
                                {eta && (
                                  <div className="text-[10.5px] text-muted-foreground">{eta}</div>
                                )}
                              </div>
                              {job.state === 'running' && (
                                <button
                                  onClick={() => void api.cancelJob(job.id)}
                                  className="flex items-center gap-1 rounded-lg border border-border px-3 py-1.5 text-xs font-medium text-destructive hover:bg-hover"
                                  title={
                                    job.kind === 'zero_disk_backup'
                                      ? lang === 'vi'
                                        ? 'Tạm dừng và giữ các mảnh đã tải trong checkpoint'
                                        : 'Pause & keep uploaded segments in checkpoint'
                                      : t.cancel
                                  }
                                >
                                  <Pause className="h-3.5 w-3.5" />
                                  {job.kind === 'zero_disk_backup'
                                    ? lang === 'vi'
                                      ? 'Tạm dừng'
                                      : 'Pause'
                                    : t.cancel}
                                </button>
                              )}
                            </div>
                          </div>

                          {/* Overall accurate progress bar */}
                          <div>
                            <div className="h-2 overflow-hidden rounded-full bg-secondary">
                              <div
                                className={`h-full rounded-full transition-[width] duration-150 ease-out ${
                                  job.state === 'failed'
                                    ? 'bg-destructive'
                                    : job.state === 'cancelled'
                                      ? 'bg-amber-500'
                                      : job.state === 'completed'
                                        ? 'bg-emerald-500'
                                        : m.isScanning
                                          ? 'animate-pulse bg-primary/70'
                                          : 'bg-primary'
                                }`}
                                style={{
                                  width: `${
                                    m.isScanning
                                      ? 100
                                      : Math.max(job.state === 'running' ? 1 : 0, m.pct)
                                  }%`,
                                }}
                              />
                            </div>
                            <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px] text-muted-foreground tabular-nums">
                              <span>
                                {m.hasUploadTrack
                                  ? lang === 'vi'
                                    ? 'Đã lên Telegram: '
                                    : 'Uploaded: '
                                  : ''}
                                <strong className="text-foreground">
                                  {fmtBytes(m.primaryBytes)}
                                </strong>
                                {job.bytes_total > 0 ? ` / ${fmtBytes(job.bytes_total)}` : ''}
                                {job.total_segments > 0
                                  ? ` · ${lang === 'vi' ? 'Mảnh' : 'Seg'} ${job.segments_completed ?? 0}/${job.total_segments}`
                                  : ''}
                              </span>
                              <span>
                                {m.effectiveSpeed > 0 && job.state === 'running'
                                  ? `${fmtBytes(m.effectiveSpeed)}/s`
                                  : ''}
                              </span>
                            </div>
                          </div>

                          {/* Secondary live bar for the current segment uploading to Telegram */}
                          {job.state === 'running' && m.segTotal > 0 && (
                            <div className="rounded-xl bg-muted/60 px-3 py-2">
                              <div className="flex items-center justify-between text-[11px] text-muted-foreground tabular-nums">
                                <span>
                                  {lang === 'vi'
                                    ? `Đang đẩy Mảnh #${job.active_segment_index ?? job.current_segment} lên Telegram`
                                    : `Uploading Segment #${job.active_segment_index ?? job.current_segment}`}
                                </span>
                                <span className="font-mono">
                                  {fmtBytes(m.segSent)} / {fmtBytes(m.segTotal)} ({m.segPct}%)
                                </span>
                              </div>
                              <div className="mt-1.5 h-1 overflow-hidden rounded-full bg-secondary">
                                <div
                                  className="h-full rounded-full bg-primary/80 transition-[width] duration-150 ease-out"
                                  style={{ width: `${m.segPct}%` }}
                                />
                              </div>
                            </div>
                          )}

                          {/* Live RAM packing / file counter line */}
                          {(job.files_total || job.files_processed > 0 || job.current_entry) && (
                            <div className="flex items-center justify-between gap-3 border-t border-border/60 pt-2 font-mono text-[11px] text-muted-foreground tabular-nums">
                              <span className="truncate">
                                {job.kind === 'zero_disk_backup' && job.state === 'running'
                                  ? lang === 'vi'
                                    ? `Nén RAM (${job.files_processed}${job.files_total ? `/${job.files_total}` : ''} tệp): `
                                    : `Packing (${job.files_processed}${job.files_total ? `/${job.files_total}` : ''}): `
                                  : ''}
                                {job.current_entry || '—'}
                              </span>
                              {job.kind === 'zero_disk_backup' &&
                                job.bytes_processed > 0 &&
                                m.hasUploadTrack && (
                                  <span className="shrink-0">
                                    {lang === 'vi' ? 'Đã đọc:' : 'Read:'}{' '}
                                    {fmtBytes(job.bytes_processed)}
                                  </span>
                                )}
                            </div>
                          )}

                          {job.error && (
                            <div className="rounded-xl bg-destructive/10 px-3 py-2 text-xs text-destructive">
                              {job.error}
                            </div>
                          )}
                        </div>
                      )
                    })
                  )}
                </div>

                {/* Paused / Resumable Checkpoints Section */}
                {checkpoints.filter((cp) => !cp.running).length > 0 && (
                  <div className="space-y-3 border-t border-border pt-5">
                    <div>
                      <h3 className="text-xs font-medium uppercase tracking-wider text-muted-foreground">
                        {lang === 'vi'
                          ? 'Bản sao lưu đang tạm dừng (Có thể tiếp tục bất cứ lúc nào)'
                          : 'Paused Backups (Resumable Checkpoints)'}
                      </h3>
                      <p className="mt-0.5 text-xs text-muted-foreground">
                        {lang === 'vi'
                          ? 'Các mảnh đã tải lên Telegram được giữ nguyên — khi bấm Tiếp tục, StreamVault sẽ tự bỏ qua các mảnh đã gửi và chỉ tải tiếp phần còn lại.'
                          : 'Already-uploaded Telegram segments are preserved — clicking Resume skips uploaded segments and continues from the next part.'}
                      </p>
                    </div>

                    {checkpoints
                      .filter((cp) => !cp.running)
                      .map((cp) => {
                        const pct =
                          cp.total_source_bytes > 0
                            ? Math.min(99.9, (cp.uploaded_bytes / cp.total_source_bytes) * 100)
                            : 0
                        const needPassPrompt = cp.encrypted && resumePassKey === cp.job_key
                        return (
                          <div
                            key={cp.job_key}
                            className="space-y-3 rounded-2xl border border-border bg-card p-4"
                          >
                            <div className="flex flex-wrap items-start justify-between gap-3">
                              <div className="min-w-0">
                                <div className="flex flex-wrap items-center gap-2">
                                  <span className="truncate text-sm font-medium">
                                    {cp.archive_name}
                                  </span>
                                  {cp.encrypted && (
                                    <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-2 py-0.5 text-[10.5px] font-medium text-emerald-500">
                                      <Lock className="h-3 w-3" />
                                      E2EE
                                    </span>
                                  )}
                                  {!cp.can_resume && (
                                    <span className="rounded-full bg-amber-500/15 px-2 py-0.5 text-[10.5px] font-medium text-amber-500">
                                      {lang === 'vi'
                                        ? 'Bản mã hóa cũ (thiếu salt để nối tiếp)'
                                        : 'Legacy encrypted checkpoint'}
                                    </span>
                                  )}
                                </div>
                                <div className="mt-0.5 truncate font-mono text-[11px] text-muted-foreground">
                                  {cp.source_path}
                                </div>
                                <div className="mt-1 text-xs text-muted-foreground tabular-nums">
                                  {lang === 'vi' ? 'Đã tải lên' : 'Uploaded'}:{' '}
                                  <strong className="text-foreground">
                                    {fmtBytes(cp.uploaded_bytes)}
                                  </strong>
                                  {cp.total_source_bytes > 0
                                    ? ` / ${fmtBytes(cp.total_source_bytes)} (${pct.toFixed(1)}%)`
                                    : ''}{' '}
                                  · {cp.uploaded_segments}{' '}
                                  {lang === 'vi' ? 'mảnh' : 'segments'} ({cp.segment_mb} MiB/mảnh)
                                </div>
                              </div>

                              <div className="flex items-center gap-2">
                                {cp.can_resume && (
                                  <button
                                    disabled={resumingKey === cp.job_key}
                                    onClick={async () => {
                                      if (cp.encrypted && resumePassKey !== cp.job_key) {
                                        setResumePassKey(cp.job_key)
                                        setResumePassInput('')
                                        return
                                      }
                                      setResumingKey(cp.job_key)
                                      try {
                                        const job = await api.resumeCheckpoint(
                                          cp.job_key,
                                          cp.encrypted ? resumePassInput : undefined
                                        )
                                        setResumePassKey(null)
                                        setResumePassInput('')
                                        setJobs((prev) => [job, ...prev])
                                        void loadStatus()
                                        notify(
                                          lang === 'vi'
                                            ? `Đã tiếp tục sao lưu "${cp.archive_name}"`
                                            : `Resumed "${cp.archive_name}"`
                                        )
                                      } catch (e) {
                                        notify(e instanceof Error ? e.message : String(e), true)
                                      } finally {
                                        setResumingKey(null)
                                      }
                                    }}
                                    className="flex items-center gap-1.5 rounded-lg bg-primary px-4 py-1.5 text-xs font-medium text-primary-foreground hover:opacity-90 disabled:opacity-50"
                                  >
                                    <Play className="h-3.5 w-3.5" />
                                    {lang === 'vi' ? 'Tiếp tục' : 'Resume'}
                                  </button>
                                )}
                                <button
                                  onClick={() =>
                                    setConfirmDeleteCpKey((prev) =>
                                      prev === cp.job_key ? null : cp.job_key
                                    )
                                  }
                                  className="rounded-full border border-border p-1.5 text-muted-foreground hover:bg-hover hover:text-destructive"
                                  title={lang === 'vi' ? 'Xóa checkpoint' : 'Delete checkpoint'}
                                >
                                  <Trash2 className="h-3.5 w-3.5" />
                                </button>
                              </div>
                            </div>

                            {confirmDeleteCpKey === cp.job_key && (
                              <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-destructive/30 bg-destructive/10 p-2.5 text-xs">
                                <span className="text-foreground">
                                  {lang === 'vi'
                                    ? `Xóa checkpoint "${cp.archive_name}" (${cp.uploaded_segments} mảnh)?`
                                    : `Delete checkpoint "${cp.archive_name}" (${cp.uploaded_segments} segments)?`}
                                </span>
                                <div className="flex flex-wrap items-center gap-1.5">
                                  <button
                                    disabled={deletingCpKey === cp.job_key}
                                    onClick={async () => {
                                      setDeletingCpKey(cp.job_key)
                                      try {
                                        await api.deleteCheckpoint(cp.job_key, false)
                                        setConfirmDeleteCpKey(null)
                                        void loadStatus()
                                        notify(
                                          lang === 'vi'
                                            ? 'Đã xóa checkpoint trên máy (giữ nguyên mảnh trên Telegram)'
                                            : 'Deleted local checkpoint (kept Telegram segments)'
                                        )
                                      } catch (e) {
                                        notify(e instanceof Error ? e.message : String(e), true)
                                      } finally {
                                        setDeletingCpKey(null)
                                      }
                                    }}
                                    className="rounded-full border border-border bg-card px-3 py-1 font-medium hover:bg-hover disabled:opacity-50"
                                  >
                                    {lang === 'vi' ? 'Chỉ xóa trên máy' : 'Local only'}
                                  </button>
                                  {cp.uploaded_segments > 0 && (
                                    <button
                                      disabled={deletingCpKey === cp.job_key}
                                      onClick={async () => {
                                        setDeletingCpKey(cp.job_key)
                                        try {
                                          const res = await api.deleteCheckpoint(cp.job_key, true)
                                          setConfirmDeleteCpKey(null)
                                          void loadStatus()
                                          notify(
                                            lang === 'vi'
                                              ? `Đã xóa checkpoint và ${res.deleted_remote ?? 0} mảnh trên Telegram`
                                              : `Deleted checkpoint and ${res.deleted_remote ?? 0} Telegram segments`
                                          )
                                        } catch (e) {
                                          notify(e instanceof Error ? e.message : String(e), true)
                                        } finally {
                                          setDeletingCpKey(null)
                                        }
                                      }}
                                      className="rounded-full bg-destructive px-3 py-1 font-medium text-white hover:opacity-90 disabled:opacity-50"
                                    >
                                      {lang === 'vi'
                                        ? `Xóa cả ${cp.uploaded_segments} mảnh TG`
                                        : `Delete + ${cp.uploaded_segments} TG segs`}
                                    </button>
                                  )}
                                  <button
                                    onClick={() => setConfirmDeleteCpKey(null)}
                                    className="rounded-full px-2.5 py-1 text-muted-foreground hover:bg-hover"
                                  >
                                    {t.cancel}
                                  </button>
                                </div>
                              </div>
                            )}

                            {cp.total_source_bytes > 0 && (
                              <div className="h-1.5 overflow-hidden rounded-full bg-secondary">
                                <div
                                  className="h-full rounded-full bg-amber-500"
                                  style={{ width: `${Math.max(2, pct)}%` }}
                                />
                              </div>
                            )}

                            {needPassPrompt && (
                              <div className="flex flex-wrap items-center gap-2 rounded-xl bg-muted/70 p-2.5">
                                <input
                                  type="password"
                                  value={resumePassInput}
                                  onChange={(e) => setResumePassInput(e.target.value)}
                                  placeholder={
                                    lang === 'vi'
                                      ? 'Nhập lại mật khẩu mã hóa cũ để xác thực & tiếp tục...'
                                      : 'Re-enter encryption passphrase to resume...'
                                  }
                                  className="flex-1 rounded-xl border border-border bg-card px-3 py-1.5 text-xs focus:border-primary focus:outline-none"
                                  autoFocus
                                />
                                <button
                                  disabled={!resumePassInput || resumingKey === cp.job_key}
                                  onClick={async () => {
                                    setResumingKey(cp.job_key)
                                    try {
                                      const job = await api.resumeCheckpoint(
                                        cp.job_key,
                                        resumePassInput
                                      )
                                      setResumePassKey(null)
                                      setResumePassInput('')
                                      setJobs((prev) => [job, ...prev])
                                      void loadStatus()
                                      notify(
                                        lang === 'vi'
                                          ? `Đã xác thực mật khẩu & tiếp tục "${cp.archive_name}"`
                                          : `Verified & resumed "${cp.archive_name}"`
                                      )
                                    } catch (e) {
                                      notify(e instanceof Error ? e.message : String(e), true)
                                    } finally {
                                      setResumingKey(null)
                                    }
                                  }}
                                  className="rounded-full bg-primary px-4 py-1.5 text-xs font-medium text-primary-foreground hover:opacity-90 disabled:opacity-45"
                                >
                                  {lang === 'vi' ? 'Xác nhận & Tiếp tục' : 'Verify & Resume'}
                                </button>
                                <button
                                  onClick={() => setResumePassKey(null)}
                                  className="rounded-full px-3 py-1.5 text-xs text-muted-foreground hover:bg-hover"
                                >
                                  {t.cancel}
                                </button>
                              </div>
                            )}
                          </div>
                        )
                      })}
                  </div>
                )}
              </div>
            ) : sortedNodes.length === 0 ? (
              <div className="flex h-full flex-col items-center justify-center px-6 text-center">
                <div className="mb-3 flex h-14 w-14 items-center justify-center rounded-full bg-muted text-muted-foreground">
                  <Archive className="h-7 w-7" />
                </div>
                <div className="text-[15px] font-medium">{t.emptyFolder}</div>
                <p className="mt-1 max-w-sm text-xs leading-relaxed text-muted-foreground">
                  {t.emptyHint}
                </p>
                <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5">
                  <button
                    onClick={() => setDirectUploadOpen(true)}
                    className="flex items-center gap-1.5 rounded-lg bg-primary px-5 py-2 text-xs font-medium text-primary-foreground hover:opacity-90"
                  >
                    <FolderUp className="h-3.5 w-3.5" />
                    {lang === 'vi' ? 'Tải tệp / thư mục không nén' : 'Direct Upload (Uncompressed)'}
                  </button>
                  <button
                    onClick={() => setBackupOpen(true)}
                    className="rounded-lg border border-border px-4 py-2 text-xs font-medium hover:bg-hover"
                  >
                    {t.zeroDiskBackup}
                  </button>
                  {activeVault && activeVault.kind !== 'local_segments' && status?.telegram_authorized && (
                    <button
                      disabled={syncing}
                      onClick={() => void handleScanChannel()}
                      className="flex items-center gap-1.5 rounded-lg border border-border px-4 py-2 text-xs font-medium text-primary hover:bg-hover"
                    >
                      <RefreshCw className={`h-3.5 w-3.5 ${syncing ? 'animate-spin' : ''}`} />
                      {lang === 'vi' ? 'Quét file từ TeleDrive' : 'Scan TeleDrive Channel'}
                    </button>
                  )}
                  <button
                    onClick={() => void handleCreateFolder()}
                    className="rounded-lg border border-border px-4 py-2 text-xs font-medium hover:bg-hover"
                  >
                    {t.newFolder}
                  </button>
                </div>
              </div>
            ) : viewMode === 'list' ? (
              /* Clean Google Drive High-Density List Table */
              <table className="w-full border-collapse text-left text-[13px]">
                <thead className="sticky top-0 z-10 border-b border-border bg-surface text-xs font-medium text-muted-foreground">
                  <tr>
                    <th className="py-2.5 pl-5 pr-3 font-medium">
                      <button
                        onClick={() => {
                          if (sortBy === 'name') setSortAsc((a) => !a)
                          else {
                            setSortBy('name')
                            setSortAsc(true)
                          }
                        }}
                        className="hover:text-foreground"
                      >
                        {t.name}
                      </button>
                    </th>
                    <th className="hidden w-40 px-3 py-2.5 font-medium md:table-cell">
                      {t.type}
                    </th>
                    <th className="hidden w-44 px-3 py-2.5 font-medium sm:table-cell">
                      {t.modified}
                    </th>
                    <th className="w-28 px-3 py-2.5 text-right font-medium">{t.size}</th>
                    <th className="w-12 pr-4" />
                  </tr>
                </thead>
                <tbody className="divide-y divide-border">
                  {sortedNodes.map((node) => {
                    const isSelected = selectedNode?.id === node.id
                    const isDrop = dropTargetId === `folder:${node.id}` && node.kind === 'folder'
                    const matched = searchHitsById?.get(node.id)
                    return (
                      <tr
                        key={node.id}
                        data-sv-drop-target={node.kind === 'folder' ? `folder:${node.id}` : undefined}
                        onPointerDown={(e) => startNodePointerDrag(e, node.id)}
                        onClick={() => {
                          if (suppressClickRef.current) return
                          setSelectedNode(node)
                        }}
                        onDoubleClick={() => openNode(node)}
                        onContextMenu={(e) => {
                          e.preventDefault()
                          setSelectedNode(node)
                          setCtxMenu({ x: e.clientX, y: e.clientY, node })
                        }}
                        className={`sv-list-row group h-11 cursor-pointer transition-colors duration-75 ${
                          isDrop
                            ? 'bg-accent text-accent-foreground'
                            : isSelected
                              ? 'bg-selected'
                              : 'hover:bg-hover'
                        }`}
                      >
                        <td className="py-2 pl-5 pr-3">
                          <div className="flex items-center gap-3">
                            <DriveFileIcon node={node} size="sm" />
                            <div className="min-w-0">
                              <div className="flex items-center gap-1.5">
                                <span className="truncate font-medium">{node.name}</span>
                                {node.starred && (
                                  <Star className="h-3 w-3 shrink-0 fill-amber-400 text-amber-400" />
                                )}
                                {node.encrypted && (
                                  <Lock className="h-3 w-3 shrink-0 text-muted-foreground" />
                                )}
                              </div>
                              {matched && matched.length > 0 && (
                                <div className="truncate font-mono text-[11px] text-primary">
                                  ↳ {matched[0]}
                                  {matched.length > 1 ? ` (+${matched.length - 1})` : ''}
                                </div>
                              )}
                            </div>
                          </div>
                        </td>
                        <td className="hidden px-3 py-2 text-xs text-muted-foreground md:table-cell">
                          {node.kind === 'zip64_backup'
                            ? `ZIP64 · ${node.segments.length} mảnh`
                            : node.kind === 'folder'
                              ? t.folder
                              : node.mime_type.split('/').pop()}
                        </td>
                        <td className="hidden px-3 py-2 text-xs text-muted-foreground tabular-nums sm:table-cell">
                          {fmtDate(node.modified_at)}
                        </td>
                        <td className="px-3 py-2 text-right font-mono text-xs text-muted-foreground tabular-nums">
                          {node.kind === 'folder' ? '—' : fmtBytes(node.size)}
                        </td>
                        <td className="pr-3 text-right">
                          <button
                            onClick={(e) => {
                              e.stopPropagation()
                              setSelectedNode(node)
                              const r = e.currentTarget.getBoundingClientRect()
                              setCtxMenu({ x: r.left - 180, y: r.bottom + 4, node })
                            }}
                            className="rounded-full p-1.5 text-muted-foreground opacity-0 transition hover:bg-hover hover:text-foreground group-hover:opacity-100"
                          >
                            <MoreVertical className="h-4 w-4" />
                          </button>
                        </td>
                      </tr>
                    )
                  })}
                </tbody>
              </table>
            ) : (
              /* Authentic Google Drive 2-Section Grid View (Compact Folders Row + Clean File Cards) */
              <div className="space-y-6 p-5">
                {folderItems.length > 0 && (
                  <div>
                    <div className="mb-2.5 text-xs font-medium text-muted-foreground">
                      {lang === 'vi' ? 'Thư mục' : 'Folders'}
                    </div>
                    <div
                      className="grid gap-3"
                      style={{
                        gridTemplateColumns: `repeat(${Math.max(2, Math.min(8, settings.grid_columns || 5))}, minmax(0, 1fr))`,
                      }}
                    >
                      {folderItems.map((node) => {
                        const isSelected = selectedNode?.id === node.id
                        const isDrop = dropTargetId === `folder:${node.id}`
                        return (
                          <div
                            key={node.id}
                            data-sv-drop-target={`folder:${node.id}`}
                            onPointerDown={(e) => startNodePointerDrag(e, node.id)}
                            onClick={() => {
                              if (suppressClickRef.current) return
                              setSelectedNode(node)
                            }}
                            onDoubleClick={() => openNode(node)}
                            onContextMenu={(e) => {
                              e.preventDefault()
                              setSelectedNode(node)
                              setCtxMenu({ x: e.clientX, y: e.clientY, node })
                            }}
                            className={`group flex h-12 cursor-pointer items-center gap-3 rounded-xl px-3.5 transition ${
                              isDrop
                                ? 'bg-accent text-accent-foreground ring-2 ring-primary'
                                : isSelected
                                  ? 'bg-selected'
                                  : 'bg-muted hover:bg-hover'
                            }`}
                          >
                            <DriveFileIcon node={node} size="sm" />
                            <span className="flex-1 truncate text-[13px] font-medium">
                              {node.name}
                            </span>
                            <button
                              onClick={(e) => {
                                e.stopPropagation()
                                setSelectedNode(node)
                                const r = e.currentTarget.getBoundingClientRect()
                                setCtxMenu({ x: r.left - 180, y: r.bottom + 4, node })
                              }}
                              className="rounded-full p-1 text-muted-foreground opacity-0 hover:bg-surface/60 group-hover:opacity-100"
                            >
                              <MoreVertical className="h-3.5 w-3.5" />
                            </button>
                          </div>
                        )
                      })}
                    </div>
                  </div>
                )}

                {fileItems.length > 0 && (
                  <div>
                    <div className="mb-2.5 text-xs font-medium text-muted-foreground">
                      {lang === 'vi' ? 'Tệp & Bản sao lưu' : 'Files & Backups'}
                    </div>
                    <div
                      className="grid gap-3.5"
                      style={{
                        gridTemplateColumns: `repeat(${Math.max(2, Math.min(8, settings.grid_columns || 5))}, minmax(0, 1fr))`,
                      }}
                    >
                      {fileItems.map((node) => {
                        const isSelected = selectedNode?.id === node.id
                        const isImg = node.kind === 'file' && node.mime_type.startsWith('image/')
                        return (
                          <div
                            key={node.id}
                            onPointerDown={(e) => startNodePointerDrag(e, node.id)}
                            onClick={() => {
                              if (suppressClickRef.current) return
                              setSelectedNode(node)
                            }}
                            onDoubleClick={() => openNode(node)}
                            onContextMenu={(e) => {
                              e.preventDefault()
                              setSelectedNode(node)
                              setCtxMenu({ x: e.clientX, y: e.clientY, node })
                            }}
                            className={`group flex cursor-pointer flex-col overflow-hidden rounded-xl p-2 transition ${
                              isSelected ? 'bg-selected' : 'bg-muted hover:bg-hover'
                            }`}
                          >
                            <div className="flex items-center justify-between gap-2 px-1.5 pb-2 pt-1">
                              <div className="flex min-w-0 items-center gap-2">
                                <DriveFileIcon node={node} size="sm" />
                                <span className="truncate text-[12.5px] font-medium">
                                  {node.name}
                                </span>
                              </div>
                              <button
                                onClick={(e) => {
                                  e.stopPropagation()
                                  setSelectedNode(node)
                                  const r = e.currentTarget.getBoundingClientRect()
                                  setCtxMenu({ x: r.left - 180, y: r.bottom + 4, node })
                                }}
                                className="rounded-full p-1 text-muted-foreground opacity-0 hover:bg-surface/60 group-hover:opacity-100"
                              >
                                <MoreVertical className="h-3.5 w-3.5" />
                              </button>
                            </div>

                            <div className="flex h-32 items-center justify-center overflow-hidden rounded-lg bg-surface">
                              {isImg ? (
                                <img
                                  src={api.fileStreamUrl(node.id)}
                                  alt={node.name}
                                  loading="lazy"
                                  className="h-full w-full object-cover"
                                />
                              ) : (
                                <div className="flex flex-col items-center gap-1.5 text-muted-foreground">
                                  <DriveFileIcon node={node} size="lg" />
                                  <span className="font-mono text-[11px] tabular-nums">
                                    {fmtBytes(node.size)}
                                  </span>
                                </div>
                              )}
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
        </section>

        {/* Optional Right Inspector Sheet (only open when toggled via (i) or context menu!) */}
        {inspectorOpen && selectedNode && (
          <InspectorDrawer
            node={selectedNode}
            lang={lang}
            onClose={() => setInspectorOpen(false)}
            onRestore={setRestoreNode}
            onPreview={setPreviewNode}
          />
        )}
      </div>

      {/* Cursor-positioned Right-Click Context Menu */}
      {ctxMenu && (
        <FileContextMenu
          x={ctxMenu.x}
          y={ctxMenu.y}
          node={ctxMenu.node}
          inTrash={navView === 'trash'}
          lang={lang}
          onClose={() => setCtxMenu(null)}
          onOpen={openNode}
          onRestoreNtfs={setRestoreNode}
          onDownload={(n) => {
            if (n.encrypted) {
              const p = window.prompt('Nhập mật khẩu E2EE để giải mã và tải tệp:')
              if (!p) return
              window.location.href = api.fileStreamUrl(n.id, true, p)
            } else {
              window.location.href = api.fileStreamUrl(n.id, true)
            }
          }}
          onRename={(n) => void handleRename(n)}
          onToggleStar={(n) => void handleToggleStar(n)}
          onInspect={(n) => {
            setSelectedNode(n)
            setInspectorOpen(true)
          }}
          onTrash={(n, tr) => void handleTrash(n, tr)}
          onDeleteForever={(n) => void handleDeleteForever(n)}
        />
      )}

      {/* Material 3 Modals */}
      <AuthModal
        open={authOpen}
        lang={lang}
        savedApiId={status?.saved_api_id}
        savedApiHashHint={status?.saved_api_hash_hint}
        onAuthenticated={(account, chosenVault) => {
          void loadStatus()
          if (chosenVault) {
            setActiveVaultId(chosenVault.id)
            setCurrentParentId(null)
            setNavView('browse')
          } else {
            setActiveVaultId('tg-saved-messages')
            setCurrentParentId(null)
            setNavView('browse')
          }
          notify(
            lang === 'vi'
              ? `Đã đăng nhập Telegram (${account.first_name})`
              : `Signed in to Telegram (${account.first_name})`
          )
        }}
        onClose={() => setAuthOpen(false)}
      />

      <VaultModal
        open={vaultModalOpen}
        lang={lang}
        onVaultAdded={(v) => {
          void loadStatus()
          setActiveVaultId(v.id)
          notify(`Đã thêm kho "${v.name}"`)
          if (v.kind !== 'local_segments') {
            void handleScanChannel(v.id)
          }
        }}
        onClose={() => setVaultModalOpen(false)}
      />

      <DropUploadModal
        open={dropModalOpen}
        lang={lang}
        items={droppedItems}
        vaults={status?.vaults ?? []}
        targetVaultId={activeVaultId || status?.vaults[0]?.id || ''}
        targetParentId={navView === 'browse' ? currentParentId : null}
        targetFolderName={
          navView === 'browse' && breadcrumbs.length > 0
            ? `${activeVault?.name ?? t.myVault} / ${breadcrumbs.map((b) => b.name).join(' / ')}`
            : activeVault?.name ?? t.myVault
        }
        settings={settings}
        onJobsStarted={(started) => {
          setDrawerDismissed(false)
          setJobs((prev) => {
            const seen = new Set(prev.map((p) => p.id))
            const fresh = started.filter((j) => !seen.has(j.id))
            return [...fresh, ...prev].slice(0, 25)
          })
          notify(
            lang === 'vi'
              ? `Đã bắt đầu ${started.length} tác vụ tải lên`
              : `Started ${started.length} upload job(s)`
          )
        }}
        onClose={() => {
          setDropModalOpen(false)
          setDroppedItems([])
        }}
      />

      <DirectUploadModal
        open={directUploadOpen}
        lang={lang}
        vaults={status?.vaults ?? []}
        activeVaultId={activeVaultId}
        currentParentId={currentParentId}
        settings={settings}
        onStarted={(job) => {
          setDrawerDismissed(false)
          setJobs((prev) => [job, ...prev])
          notify(`Đang tải lên: ${job.title}`)
        }}
        onClose={() => setDirectUploadOpen(false)}
      />

      <BackupModal
        open={backupOpen}
        lang={lang}
        vaults={status?.vaults ?? []}
        activeVaultId={activeVaultId}
        currentParentId={currentParentId}
        defaultSegmentMb={settings.default_segment_mb}
        defaultCodec={settings.default_codec}
        defaultDeflateLevel={settings.default_deflate_level}
        defaultResume={settings.auto_resume_checkpoints}
        onStarted={(job) => {
          setDrawerDismissed(false)
          setJobs((prev) => [job, ...prev])
          notify(`Đang chạy: ${job.title}`)
        }}
        onClose={() => setBackupOpen(false)}
      />

      <RestoreModal
        node={restoreNode}
        lang={lang}
        onStarted={(job) => {
          setDrawerDismissed(false)
          setJobs((prev) => [job, ...prev])
          notify(`Đang khôi phục: ${job.title}`)
        }}
        onClose={() => setRestoreNode(null)}
      />

      <PreviewModal
        node={previewNode}
        autoplay={settings.autoplay_preview}
        onClose={() => setPreviewNode(null)}
      />

      {/* Discreet Google Drive bottom-right transfer drawer */}
      {!drawerDismissed && (
        <TransferDrawer
          jobs={jobs}
          lang={lang}
          onCancel={async (id) => {
            await api.cancelJob(id)
            notify(lang === 'vi' ? 'Đã hủy tác vụ' : 'Transfer cancelled')
          }}
          onClearFinished={async () => {
            await api.clearFinishedJobs()
            setJobs((prev) => prev.filter((j) => j.state === 'running'))
          }}
          onDismiss={() => setDrawerDismissed(true)}
        />
      )}

      {/* Optional App PIN Lock Overlay */}
      {pinLocked && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-background/95 p-4 backdrop-blur-md">
          <form
            onSubmit={async (e) => {
              e.preventDefault()
              const res = await api.verifyPin(pinUnlockInput)
              if (res.ok) {
                setPinLocked(false)
                setPinUnlockInput('')
                setPinError(false)
              } else {
                setPinError(true)
                setPinUnlockInput('')
                if (res.retry_after_secs) {
                  notify(
                    lang === 'vi'
                      ? `Nhập sai quá nhiều lần — thử lại sau ${res.retry_after_secs}s`
                      : `Too many failed attempts — retry in ${res.retry_after_secs}s`,
                    true
                  )
                }
              }
            }}
            className="w-full max-w-xs space-y-4 rounded-3xl border border-border bg-surface p-6 text-center shadow-2xl"
          >
            <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-full bg-primary/15 text-primary">
              <Lock className="h-5 w-5" />
            </div>
            <div>
              <h2 className="text-base font-semibold text-foreground">
                {lang === 'vi' ? 'StreamVault đang khóa' : 'StreamVault Locked'}
              </h2>
              <p className="mt-1 text-xs text-muted-foreground">
                {lang === 'vi' ? 'Nhập mã PIN để tiếp tục' : 'Enter your PIN to unlock'}
              </p>
            </div>
            <input
              type="password"
              inputMode="numeric"
              autoFocus
              maxLength={8}
              value={pinUnlockInput}
              onChange={(e) => {
                setPinUnlockInput(e.target.value.replace(/\D/g, ''))
                setPinError(false)
              }}
              placeholder="••••"
              className="h-11 w-full rounded-xl border border-border bg-card text-center font-mono text-lg tracking-[0.4em] focus:border-primary focus:outline-none"
            />
            {pinError && (
              <div className="text-xs text-destructive">
                {lang === 'vi' ? 'Mã PIN không đúng' : 'Incorrect PIN'}
              </div>
            )}
            <button
              type="submit"
              disabled={pinUnlockInput.length < 4}
              className="h-10 w-full rounded-full bg-primary text-xs font-medium text-primary-foreground hover:opacity-90 disabled:opacity-45"
            >
              {lang === 'vi' ? 'Mở khóa' : 'Unlock'}
            </button>
          </form>
        </div>
      )}

      {/* Floating pointer-drag indicator */}
      {dragNodeId && dragGhostPos && draggedNodeName && (
        <div
          className="pointer-events-none fixed z-50 flex max-w-60 items-center gap-2 rounded-full border border-primary/40 bg-popover px-3.5 py-1.5 text-xs font-medium text-foreground shadow-xl"
          style={{ left: dragGhostPos.x + 14, top: dragGhostPos.y + 14 }}
        >
          <span className="truncate">{draggedNodeName}</span>
        </div>
      )}

      {updateInfo && (
        <UpdateDialog
          lang={lang}
          currentVersion={status?.version ?? '1.1.0'}
          version={updateInfo.version}
          notes={updateInfo.notes}
          onLater={() => setUpdateInfo(null)}
          onDownload={() => {
            void api.openExternalUrl(RELEASES_URL).then(() => setUpdateInfo(null)).catch((e) => {
              notify(e instanceof Error ? e.message : String(e), true)
            })
          }}
        />
      )}

      {/* Material 3 Snackbar Toast */}
      {toast && (
        <div
          className={`fixed bottom-5 left-5 z-50 rounded-xl px-4 py-2.5 text-xs font-medium shadow-xl ${
            toast.err
              ? 'bg-destructive text-white'
              : 'bg-[#303134] text-white dark:bg-[#e3e3e3] dark:text-[#1f1f1f]'
          }`}
        >
          {toast.msg}
        </div>
      )}
    </div>
  )
}
