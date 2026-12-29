import type { AppIconId, AppSettings, ColorStyleId, ThemeColorId } from './types'

declare global {
  interface Window {
    __svSetMica?: (enabled: boolean) => void
    __svSetNativeIcon?: (payload: { small: string; big: string }) => void
  }
}

export interface ThemeColorSpec {
  id: ThemeColorId
  label: string
  topHex: string
  bottomHex: string
  lightPrimary: string
  lightPrimaryFg: string
  lightAccent: string
  lightAccentFg: string
  darkPrimary: string
  darkPrimaryFg: string
  darkAccent: string
  darkAccentFg: string
}

/** Exact 10 Material 3 Expressive seed palettes inspired by Mahmud0808/TeleDrive `ThemePalette.kt`. */
export const THEME_COLORS: ThemeColorSpec[] = [
  {
    id: 'blue',
    label: 'Blue',
    topHex: '#2397FB',
    bottomHex: '#A8C7FA',
    lightPrimary: '#0B57D0',
    lightPrimaryFg: '#FFFFFF',
    lightAccent: '#C2E7FF',
    lightAccentFg: '#001D35',
    darkPrimary: '#A8C7FA',
    darkPrimaryFg: '#003258',
    darkAccent: '#004A77',
    darkAccentFg: '#C2E7FF',
  },
  {
    id: 'teal',
    label: 'Teal',
    topHex: '#00BFA5',
    bottomHex: '#80CBC4',
    lightPrimary: '#006A60',
    lightPrimaryFg: '#FFFFFF',
    lightAccent: '#9EF2E5',
    lightAccentFg: '#00201C',
    darkPrimary: '#80D5C8',
    darkPrimaryFg: '#003731',
    darkAccent: '#005048',
    darkAccentFg: '#9EF2E5',
  },
  {
    id: 'green',
    label: 'Green',
    topHex: '#22C55E',
    bottomHex: '#86EFAC',
    lightPrimary: '#1E6E3B',
    lightPrimaryFg: '#FFFFFF',
    lightAccent: '#B7F3C7',
    lightAccentFg: '#00210D',
    darkPrimary: '#86D99C',
    darkPrimaryFg: '#003919',
    darkAccent: '#005327',
    darkAccentFg: '#B7F3C7',
  },
  {
    id: 'yellow',
    label: 'Yellow',
    topHex: '#FFC107',
    bottomHex: '#FFE082',
    lightPrimary: '#785A00',
    lightPrimaryFg: '#FFFFFF',
    lightAccent: '#FFDF91',
    lightAccentFg: '#251A00',
    darkPrimary: '#F4C542',
    darkPrimaryFg: '#3F2E00',
    darkAccent: '#5B4300',
    darkAccentFg: '#FFDF91',
  },
  {
    id: 'orange',
    label: 'Orange',
    topHex: '#FB923C',
    bottomHex: '#FED7AA',
    lightPrimary: '#984716',
    lightPrimaryFg: '#FFFFFF',
    lightAccent: '#FFDBCA',
    lightAccentFg: '#341100',
    darkPrimary: '#FFB68E',
    darkPrimaryFg: '#552000',
    darkAccent: '#783200',
    darkAccentFg: '#FFDBCA',
  },
  {
    id: 'red',
    label: 'Red',
    topHex: '#F87171',
    bottomHex: '#FECACA',
    lightPrimary: '#B3261E',
    lightPrimaryFg: '#FFFFFF',
    lightAccent: '#FFDAD6',
    lightAccentFg: '#410002',
    darkPrimary: '#FFB4AB',
    darkPrimaryFg: '#690005',
    darkAccent: '#93000A',
    darkAccentFg: '#FFDAD6',
  },
  {
    id: 'pink',
    label: 'Pink',
    topHex: '#F472B6',
    bottomHex: '#FBCFE8',
    lightPrimary: '#9E3769',
    lightPrimaryFg: '#FFFFFF',
    lightAccent: '#FFD8E6',
    lightAccentFg: '#3E0021',
    darkPrimary: '#FFB0D0',
    darkPrimaryFg: '#620D3B',
    darkAccent: '#802052',
    darkAccentFg: '#FFD8E6',
  },
  {
    id: 'purple',
    label: 'Purple',
    topHex: '#A78BFA',
    bottomHex: '#DDD6FE',
    lightPrimary: '#6750A4',
    lightPrimaryFg: '#FFFFFF',
    lightAccent: '#EADDFF',
    lightAccentFg: '#21005D',
    darkPrimary: '#D0BCFF',
    darkPrimaryFg: '#381E72',
    darkAccent: '#4F378B',
    darkAccentFg: '#EADDFF',
  },
  {
    id: 'indigo',
    label: 'Indigo',
    topHex: '#818CF8',
    bottomHex: '#C7D2FE',
    lightPrimary: '#4355B9',
    lightPrimaryFg: '#FFFFFF',
    lightAccent: '#DEE0FF',
    lightAccentFg: '#00105C',
    darkPrimary: '#BAC3FF',
    darkPrimaryFg: '#0B2389',
    darkAccent: '#293CA0',
    darkAccentFg: '#DEE0FF',
  },
  {
    id: 'brown',
    label: 'Brown',
    topHex: '#D6A276',
    bottomHex: '#F2D3B6',
    lightPrimary: '#7F5439',
    lightPrimaryFg: '#FFFFFF',
    lightAccent: '#FFDBC7',
    lightAccentFg: '#311302',
    darkPrimary: '#F3BA97',
    darkPrimaryFg: '#4A2811',
    darkAccent: '#643E24',
    darkAccentFg: '#FFDBC7',
  },
]

export interface AppIconSpec {
  id: AppIconId
  label: string
  bg: string
  cloud: string
  plane: string
  border?: string
}

/** All 12 Launcher Icons matching Mahmud0808/TeleDrive Appearance screen. */
export const APP_ICONS: AppIconSpec[] = [
  { id: 'classic', label: 'Classic', bg: '#0B2D63', cloud: '#35A4FF', plane: '#FFFFFF' },
  { id: 'light', label: 'Light', bg: '#FFFFFF', cloud: '#2397FB', plane: '#FFFFFF', border: '#D4DBE6' },
  { id: 'midnight', label: 'Midnight', bg: '#05070B', cloud: '#38BDF8', plane: '#FFFFFF', border: '#272A30' },
  { id: 'glass', label: 'Frosted Glass', bg: 'linear-gradient(135deg,#2563EB,#9333EA,#06B6D4)', cloud: 'rgba(255,255,255,0.42)', plane: '#FFFFFF' },
  { id: 'clay', label: 'Clay', bg: '#E3ECFA', cloud: '#4A90E2', plane: '#FFFFFF' },
  { id: 'neon', label: 'Neon', bg: '#0B0C14', cloud: 'none', plane: '#F472B6', border: '#22D3EE' },
  { id: 'blueprint', label: 'Blueprint', bg: '#0D47A1', cloud: 'none', plane: '#BBDEFB', border: '#64B5F6' },
  { id: 'paper', label: 'Papercraft', bg: '#F4E7D3', cloud: '#38BDF8', plane: '#FFFFFF' },
  { id: 'pixel', label: 'Pixel', bg: '#1D4ED8', cloud: '#60A5FA', plane: '#FFFFFF' },
  { id: 'sunset', label: 'Sunset', bg: 'linear-gradient(135deg,#4C0519,#BE123C)', cloud: '#FDA4AF', plane: '#FFFFFF' },
  { id: 'aurora', label: 'Aurora', bg: 'linear-gradient(135deg,#0F172A,#312E81,#0D9488)', cloud: '#C4B5FD', plane: '#FFFFFF' },
  { id: 'gold', label: 'Gold', bg: 'linear-gradient(135deg,#271C07,#452B07)', cloud: '#FACC15', plane: '#FFFBEB' },
]

export function getAppIconSpec(id: string): AppIconSpec {
  return APP_ICONS.find((i) => i.id === id) ?? APP_ICONS[0]
}

export function buildAppIconSvgString(id: AppIconId): string {
  const spec = getAppIconSpec(id)
  const isGrad = spec.bg.startsWith('linear-gradient')
  const bgFill = isGrad
    ? id === 'glass'
      ? 'url(#g_glass)'
      : id === 'sunset'
        ? 'url(#g_sunset)'
        : id === 'aurora'
          ? 'url(#g_aurora)'
          : 'url(#g_gold)'
    : spec.bg
  const cloudMarkup =
    spec.cloud === 'none'
      ? `<path d="M12 24h16a5 5 0 0 0 .5-9.97A7 7 0 0 0 14.8 12.6 5.5 5.5 0 0 0 12 24Z" fill="none" stroke="${spec.border || '#60A5FA'}" stroke-width="1.8"/>`
      : `<path d="M12 24h16a5 5 0 0 0 .5-9.97A7 7 0 0 0 14.8 12.6 5.5 5.5 0 0 0 12 24Z" fill="${spec.cloud}"/>`
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 36">
    <defs>
      <linearGradient id="g_glass" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#2563EB"/><stop offset="50%" stop-color="#9333EA"/><stop offset="100%" stop-color="#06B6D4"/></linearGradient>
      <linearGradient id="g_sunset" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#4C0519"/><stop offset="100%" stop-color="#BE123C"/></linearGradient>
      <linearGradient id="g_aurora" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#0F172A"/><stop offset="55%" stop-color="#312E81"/><stop offset="100%" stop-color="#0D9488"/></linearGradient>
      <linearGradient id="g_gold" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#271C07"/><stop offset="100%" stop-color="#78470A"/></linearGradient>
    </defs>
    <rect width="36" height="36" rx="18" fill="${bgFill}"/>
    ${cloudMarkup}
    <path d="M25.5 14.2 13.4 19l4.2 1.6 1.5 4.2 2.1-2.2 3.1 2.1 1.2-10.5Z" fill="${spec.plane}" opacity="0.96"/>
  </svg>`
}

export function applyAppearanceToDocument(settings: Pick<
  AppSettings,
  'theme_mode' | 'theme_color' | 'color_style' | 'liquid_glass' | 'mica_background' | 'compact_layout' | 'app_icon'
>): void {
  const root = document.documentElement
  const prefersDark =
    typeof window !== 'undefined' &&
    window.matchMedia &&
    window.matchMedia('(prefers-color-scheme: dark)').matches

  const resolvedMode =
    settings.theme_mode === 'system' ? (prefersDark ? 'dark' : 'light') : settings.theme_mode

  const micaSupported =
    typeof window !== 'undefined' &&
    window.__STREAMVAULT_PLATFORM__ !== 'linux' &&
    window.__STREAMVAULT_PLATFORM__ !== 'macos'
  const micaActive = settings.mica_background && micaSupported

  root.classList.remove('dark', 'amoled', 'liquid-glass', 'compact-layout', 'mica')
  if (resolvedMode === 'dark') root.classList.add('dark')
  if (resolvedMode === 'amoled') root.classList.add('amoled')
  if (settings.liquid_glass) root.classList.add('liquid-glass')
  if (settings.compact_layout) root.classList.add('compact-layout')
  if (micaActive) root.classList.add('mica')
  if (window.__svSetMica) {
    if (lastAppliedMica !== micaActive) {
      lastAppliedMica = micaActive
      window.__svSetMica(micaActive)
    }
    root.dataset.svMica = micaActive ? '1' : '0'
  }

  const isDark = resolvedMode === 'dark' || resolvedMode === 'amoled'
  const palette = THEME_COLORS.find((c) => c.id === settings.theme_color) ?? THEME_COLORS[0]
  const style: ColorStyleId = settings.color_style || 'vibrant'

  if (style === 'monochrome') {
    root.style.setProperty('--primary', isDark ? '#E3E3E3' : '#1F1F1F')
    root.style.setProperty('--primary-foreground', isDark ? '#131314' : '#FFFFFF')
    root.style.setProperty('--accent', isDark ? '#303134' : '#E0E3E7')
    root.style.setProperty('--accent-foreground', isDark ? '#FFFFFF' : '#1F1F1F')
    root.style.setProperty('--selected', isDark ? 'rgba(255,255,255,0.14)' : 'rgba(0,0,0,0.08)')
  } else {
    root.style.setProperty('--primary', isDark ? palette.darkPrimary : palette.lightPrimary)
    root.style.setProperty(
      '--primary-foreground',
      isDark ? palette.darkPrimaryFg : palette.lightPrimaryFg
    )
    root.style.setProperty('--accent', isDark ? palette.darkAccent : palette.lightAccent)
    root.style.setProperty(
      '--accent-foreground',
      isDark ? palette.darkAccentFg : palette.lightAccentFg
    )
    root.style.setProperty(
      '--selected',
      isDark ? `${palette.darkAccent}8c` : `${palette.lightAccent}cc`
    )
  }

  // Update dynamic SVG favicon only when the selected icon actually changes
  if (lastAppliedIconId !== settings.app_icon) {
    lastAppliedIconId = settings.app_icon
    const svg = buildAppIconSvgString(settings.app_icon)
    const encoded = `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`
    let link = document.querySelector<HTMLLinkElement>("link[rel='icon']")
    if (!link) {
      link = document.createElement('link')
      link.rel = 'icon'
      document.head.appendChild(link)
    }
    link.href = encoded

    // Push the selected icon into the native Windows titlebar/taskbar when available.
    if (window.__svSetNativeIcon) {
      const sequence = ++nativeIconSequence
      void renderNativeIcon(svg, sequence)
    }
  }
}

let lastAppliedMica: boolean | null = null
let lastAppliedIconId: string | null = null
let nativeIconSequence = 0

async function renderNativeIcon(svg: string, sequence: number) {
  const render = async (size: number): Promise<string> => {
    const img = new Image()
    const ready = new Promise<void>((resolve, reject) => {
      img.onload = () => resolve()
      img.onerror = () => reject(new Error('icon load failed'))
    })
    img.src = `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`
    await ready
    const canvas = document.createElement('canvas')
    canvas.width = size
    canvas.height = size
    const ctx = canvas.getContext('2d')
    if (!ctx) throw new Error('canvas unavailable')
    ctx.clearRect(0, 0, size, size)
    ctx.drawImage(img, 0, 0, size, size)
    const data = ctx.getImageData(0, 0, size, size).data
    let binary = ''
    for (let i = 0; i < data.length; i++) binary += String.fromCharCode(data[i])
    return window.btoa(binary)
  }
  try {
    const [small, big] = await Promise.all([render(32), render(64)])
    if (sequence !== nativeIconSequence) return
    window.__svSetNativeIcon?.({ small, big })
  } catch {
    // Keep the in-app icon even if native rendering is unavailable.
  }
}
