export interface LatestRelease {
  version: string
  notes: string
}

export const RELEASES_URL = 'https://github.com/Roswin216/StreamVault/releases/latest'

function parseVersion(value: string): number[] | null {
  const match = /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.exec(value.trim())
  return match ? match.slice(1).map(Number) : null
}

export function isNewerVersion(candidate: string, current: string): boolean {
  const next = parseVersion(candidate)
  const installed = parseVersion(current)
  if (!next || !installed) return false
  for (let i = 0; i < next.length; i++) {
    if (next[i] !== installed[i]) return next[i] > installed[i]
  }
  return false
}

export async function fetchLatestRelease(): Promise<LatestRelease> {
  const response = await fetch('https://api.github.com/repos/Roswin216/StreamVault/releases/latest', {
    headers: { Accept: 'application/vnd.github+json' },
    cache: 'no-store',
  })
  if (!response.ok) throw new Error(`GitHub Releases returned HTTP ${response.status}`)
  const release = (await response.json()) as { tag_name?: unknown; body?: unknown }
  if (typeof release.tag_name !== 'string' || !parseVersion(release.tag_name)) {
    throw new Error('GitHub release has an invalid version tag')
  }
  return {
    version: release.tag_name,
    notes: typeof release.body === 'string' ? release.body.slice(0, 12000) : '',
  }
}
