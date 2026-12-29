import type {
  AccountSummary,
  AppSettings,
  ArchiveEntrySummary,
  BreadcrumbItem,
  ChannelScanReport,
  CheckpointSummary,
  CredentialsVerifyResponse,
  DriveNode,
  DriveStats,
  FsBrowseResponse,
  JobInfo,
  OrphanScanReport,
  PhoneCodeStartResponse,
  QrPollResponse,
  SearchHit,
  SettingsPatch,
  StatusResponse,
  StorageOverviewResponse,
  StorageUsageResponse,
  TelegramDialogInfo,
  Vault,
  VaultKind,
} from './types'

async function req<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, init)
  const text = await res.text()
  if (!res.ok) {
    let msg = text || `HTTP ${res.status}`
    try {
      const parsed = JSON.parse(text)
      if (parsed?.error) msg = parsed.error
    } catch {
      // keep raw text
    }
    throw new Error(msg)
  }
  return text ? (JSON.parse(text) as T) : ({} as T)
}

function jsonReq<T>(url: string, method: string, body?: unknown): Promise<T> {
  return req<T>(url, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  })
}

export const api = {
  status: () => req<StatusResponse>('/api/status'),

  // Auth
  authVerifyCredentials: (api_id?: number, api_hash?: string) =>
    jsonReq<CredentialsVerifyResponse>('/api/auth/credentials', 'POST', { api_id, api_hash }),
  authSendCode: (phone: string, api_id?: number, api_hash?: string) =>
    jsonReq<PhoneCodeStartResponse>('/api/auth/phone', 'POST', { phone, api_id, api_hash }),
  authResendCode: () => jsonReq<PhoneCodeStartResponse>('/api/auth/resend', 'POST'),
  authVerifyCode: (code: string) =>
    jsonReq<{ status: 'authorized' | 'password_required'; account?: AccountSummary; hint?: string }>(
      '/api/auth/code',
      'POST',
      { code }
    ),
  authVerifyPassword: (password: string) =>
    jsonReq<{ account: AccountSummary }>('/api/auth/password', 'POST', { password }),
  authQrPoll: (api_id?: number, api_hash?: string) =>
    jsonReq<QrPollResponse>('/api/auth/qr', 'POST', { api_id, api_hash }),
  authLogout: () => jsonReq<{ ok: boolean }>('/api/auth/logout', 'POST'),
  openExternalUrl: (url: string) =>
    jsonReq<{ ok: boolean }>('/api/open-url', 'POST', { url }),

  // Vaults & Telegram dialogs
  listDialogs: () => req<TelegramDialogInfo[]>('/api/telegram/dialogs'),
  createChannelVault: (title: string, about: string) =>
    jsonReq<Vault>('/api/vaults/create-channel', 'POST', { title, about }),
  attachVault: (payload: {
    name: string
    kind: VaultKind
    peer_id?: number
    access_hash?: string | number | null
    local_dir?: string
  }) => jsonReq<Vault>('/api/vaults', 'POST', payload),
  deleteVault: (vaultId: string) => jsonReq<{ ok: boolean }>(`/api/vaults/${vaultId}`, 'DELETE'),
  syncPush: (vaultId: string) =>
    jsonReq<{ message_id: number }>(`/api/vaults/${vaultId}/sync/push`, 'POST'),
  syncPull: (vaultId: string) =>
    jsonReq<{ vaults_merged: number; nodes_merged: number }>(
      `/api/vaults/${vaultId}/sync/pull`,
      'POST'
    ),
  syncScan: (vaultId: string) =>
    jsonReq<ChannelScanReport>(`/api/vaults/${vaultId}/sync/scan`, 'POST'),
  scanOrphans: (vaultId: string, limit?: number) =>
    jsonReq<OrphanScanReport>(`/api/vaults/${vaultId}/orphans/scan`, 'POST', {
      limit: limit ?? undefined,
    }),
  deleteOrphans: (vaultId: string, messageIds: number[]) =>
    jsonReq<{ ok: boolean; deleted_count: number; skipped_protected: number }>(
      `/api/vaults/${vaultId}/orphans/delete`,
      'POST',
      { message_ids: messageIds }
    ),
  emptyTrash: (vaultId: string) =>
    jsonReq<{ ok: boolean; deleted_messages: number }>(
      `/api/vaults/${vaultId}/empty-trash`,
      'POST'
    ),

  // Settings & Storage
  getSettings: () => req<AppSettings>('/api/settings'),
  updateSettings: (patch: SettingsPatch) => jsonReq<AppSettings>('/api/settings', 'PATCH', patch),
  verifyPin: async (pin: string): Promise<{ ok: boolean; retry_after_secs?: number }> => {
    const res = await fetch('/api/settings/verify-pin', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ pin }),
    })
    const text = await res.text()
    try {
      return JSON.parse(text) as { ok: boolean; retry_after_secs?: number }
    } catch {
      return { ok: false }
    }
  },
  testNetwork: (payload: {
    proxy_url?: string
    dns_mode?: string
    custom_dns?: string
    vpn_mode?: string
    vpn_endpoint?: string
  }) =>
    jsonReq<{
      ok: boolean
      target: string
      latency_ms: number
      dns_ok?: boolean | null
      message: string
    }>('/api/network/test', 'POST', payload),
  getStorageUsage: () => req<StorageUsageResponse>('/api/storage/usage'),
  clearCache: () => jsonReq<{ ok: boolean; freed_bytes: number }>('/api/storage/clear-cache', 'POST'),

  // Drive nodes
  listNodes: (params: {
    vault_id: string
    view: 'browse' | 'backups' | 'starred' | 'recent' | 'trash'
    parent_id?: string | null
  }) => {
    const q = new URLSearchParams({ vault_id: params.vault_id, view: params.view })
    if (params.parent_id) q.set('parent_id', params.parent_id)
    return req<{
      nodes: DriveNode[]
      breadcrumbs: BreadcrumbItem[]
      stats: DriveStats
    }>(`/api/nodes?${q.toString()}`)
  },
  searchNodes: (vaultId: string, query: string) =>
    req<SearchHit[]>(
      `/api/search?vault_id=${encodeURIComponent(vaultId)}&q=${encodeURIComponent(query)}`
    ),
  createFolder: (vault_id: string, parent_id: string | null, name: string) =>
    jsonReq<DriveNode>('/api/nodes/folder', 'POST', { vault_id, parent_id, name }),
  updateNode: (
    nodeId: string,
    patch: {
      name?: string
      parent_id?: string | null
      move_to_root?: boolean
      starred?: boolean
      trashed?: boolean
    }
  ) => jsonReq<DriveNode>(`/api/nodes/${nodeId}`, 'PATCH', patch),
  deleteNodeForever: (nodeId: string, purgeRemote = true) =>
    req<{ ok: boolean; deleted_remote_messages: number }>(
      `/api/nodes/${nodeId}?purge_remote=${purgeRemote}`,
      { method: 'DELETE' }
    ),
  getArchiveEntries: (nodeId: string, q?: string) => {
    const qs = q ? `?q=${encodeURIComponent(q)}` : ''
    return req<ArchiveEntrySummary[]>(`/api/nodes/${nodeId}/entries${qs}`)
  },
  uploadFile: async (vaultId: string, parentId: string | null, file: File): Promise<DriveNode> => {
    const fd = new FormData()
    fd.append('vault_id', vaultId)
    if (parentId) fd.append('parent_id', parentId)
    fd.append('file', file)
    return req<DriveNode>('/api/nodes/upload', { method: 'POST', body: fd })
  },
  fileStreamUrl: (nodeId: string, download = false, passphrase?: string) => {
    const q = new URLSearchParams()
    if (download) q.set('download', '1')
    if (passphrase) q.set('passphrase', passphrase)
    const qs = q.toString()
    return `/api/nodes/${nodeId}/stream${qs ? `?${qs}` : ''}`
  },

  // Local FS browser
  browseFs: (path?: string) =>
    req<FsBrowseResponse>(`/api/fs/browse${path ? `?path=${encodeURIComponent(path)}` : ''}`),

  // Jobs
  startBackup: (payload: {
    vault_id: string
    parent_id: string | null
    source_path?: string
    source_paths?: string[]
    archive_name: string
    segment_mb: number
    codec: 'auto' | 'store' | 'deflate'
    level: number
    encryption_passphrase?: string
    resume: boolean
  }) => jsonReq<JobInfo>('/api/jobs/backup', 'POST', payload),
  startDirectUpload: (payload: {
    vault_id: string
    parent_id: string | null
    paths: string[]
    include_root_folder: boolean
    interop_mahmud: boolean
    interop_senapati: boolean
    encryption_passphrase?: string
  }) => jsonReq<JobInfo>('/api/jobs/upload-direct', 'POST', payload),
  startRestore: (payload: {
    node_id: string
    output_dir: string
    passphrase?: string
  }) => jsonReq<JobInfo>('/api/jobs/restore', 'POST', payload),
  clearFinishedJobs: () => jsonReq<{ ok: boolean; cleared: number }>('/api/jobs/clear', 'POST'),
  cancelJob: (jobId: string) => jsonReq<{ ok: boolean }>(`/api/jobs/${jobId}/cancel`, 'POST'),

  // Comprehensive Storage Overview & Resumable Checkpoints
  getStorageOverview: (vaultId?: string) =>
    req<StorageOverviewResponse>(
      `/api/storage/overview${vaultId ? `?vault_id=${encodeURIComponent(vaultId)}` : ''}`
    ),
  listCheckpoints: () => req<CheckpointSummary[]>('/api/checkpoints'),
  resumeCheckpoint: (jobKey: string, passphrase?: string) =>
    jsonReq<JobInfo>(`/api/checkpoints/${encodeURIComponent(jobKey)}/resume`, 'POST', {
      passphrase: passphrase || undefined,
    }),
  deleteCheckpoint: (jobKey: string, deleteRemote = false) =>
    req<{ ok: boolean; deleted_remote?: number }>(
      `/api/checkpoints/${encodeURIComponent(jobKey)}${deleteRemote ? '?delete_remote=true' : ''}`,
      { method: 'DELETE' }
    ),
}
