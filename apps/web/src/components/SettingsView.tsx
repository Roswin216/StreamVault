import { useEffect, useState } from 'react'
import {
  ArrowLeft,
  Bell,
  Check,
  ChevronRight,
  Cloud,
  ExternalLink,
  HardDrive,
  Info,
  Loader2,
  Lock,
  LogOut,
  Palette,
  Play,
  RefreshCw,
  Sliders,
  Trash2,
  User,
} from 'lucide-react'
import { api } from '../api'
import { fmtBytes, type Lang } from '../i18n'
import { APP_ICONS, buildAppIconSvgString, THEME_COLORS } from '../themeEngine'
import type {
  AccountSummary,
  AppIconId,
  AppSettings,
  ColorStyleId,
  SettingsPatch,
  StorageUsageResponse,
  ThemeColorId,
  ThemeModeId,
  Vault,
} from '../types'

type SectionId =
  | 'overview'
  | 'account'
  | 'backup'
  | 'storage'
  | 'appearance'
  | 'playback'
  | 'notifications'
  | 'security'
  | 'advanced'
  | 'about'

interface Props {
  lang: Lang
  settings: AppSettings
  account?: AccountSummary | null
  savedApiId?: number | null
  vaults: Vault[]
  activeVaultId: string
  version: string
  checkingUpdates: boolean
  onCheckUpdates: () => void
  onUpdateSettings: (patch: SettingsPatch) => Promise<void>
  onOpenAuth: () => void
  onLogout: () => Promise<void>
  onScanChannel: (vaultId: string) => Promise<void>
  onSyncPush: (vaultId: string) => Promise<void>
  onNotify: (msg: string, err?: boolean) => void
}

function Toggle({
  checked,
  onChange,
  disabled,
}: {
  checked: boolean
  onChange: (next: boolean) => void
  disabled?: boolean
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative inline-flex h-7 w-12 shrink-0 cursor-pointer items-center rounded-full border transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
        checked ? 'border-primary bg-primary' : 'border-border bg-secondary'
      }`}
    >
      <span
        className={`inline-block h-5 w-5 transform rounded-full transition-transform ${
          checked
            ? 'translate-x-6 bg-primary-foreground'
            : 'translate-x-1 bg-muted-foreground/70'
        }`}
      />
    </button>
  )
}

export function SettingsView({
  lang,
  settings,
  account,
  savedApiId,
  vaults,
  activeVaultId,
  version,
  checkingUpdates,
  onCheckUpdates,
  onUpdateSettings,
  onOpenAuth,
  onLogout,
  onScanChannel,
  onSyncPush,
  onNotify,
}: Props) {
  const isVi = lang === 'vi'
  const [section, setSection] = useState<SectionId>('overview')
  const [usage, setUsage] = useState<StorageUsageResponse | null>(null)
  const [busy, setBusy] = useState(false)
  const [pinDraft, setPinDraft] = useState('')
  const [proxyDraft, setProxyDraft] = useState(settings.proxy_url ?? '')
  const [customDnsDraft, setCustomDnsDraft] = useState(settings.custom_dns ?? '')
  const [vpnEndpointDraft, setVpnEndpointDraft] = useState(settings.vpn_endpoint ?? '')
  const [customRamDraft, setCustomRamDraft] = useState(String(settings.default_segment_mb))
  const [netTesting, setNetTesting] = useState(false)
  const [netTestResult, setNetTestResult] = useState<{
    ok: boolean
    target: string
    latency_ms: number
    dns_ok?: boolean | null
    message: string
  } | null>(null)

  useEffect(() => {
    setCustomRamDraft(String(settings.default_segment_mb))
  }, [settings.default_segment_mb])

  useEffect(() => {
    setProxyDraft(settings.proxy_url ?? '')
  }, [settings.proxy_url])

  useEffect(() => {
    setCustomDnsDraft(settings.custom_dns ?? '')
  }, [settings.custom_dns])

  useEffect(() => {
    setVpnEndpointDraft(settings.vpn_endpoint ?? '')
  }, [settings.vpn_endpoint])

  useEffect(() => {
    if (section === 'storage') {
      api.getStorageUsage().then(setUsage).catch(() => {})
    }
  }, [section])

  const patch = (p: SettingsPatch) => {
    void onUpdateSettings(p)
  }

  const activeVault = vaults.find((v) => v.id === activeVaultId) ?? vaults[0]

  const sectionTitleMap: Record<SectionId, string> = {
    overview: isVi ? 'Cài đặt' : 'Settings',
    account: isVi ? 'Tài khoản & Đồng bộ' : 'Account',
    backup: isVi ? 'Sao lưu & Tải lên' : 'Backup & Upload',
    storage: isVi ? 'Bộ nhớ & Dọn dẹp' : 'Storage',
    appearance: isVi ? 'Giao diện' : 'Appearance',
    playback: isVi ? 'Phát trực tiếp' : 'Playback',
    notifications: isVi ? 'Thông báo' : 'Notifications',
    security: isVi ? 'Bảo mật' : 'Security',
    advanced: isVi ? 'Nâng cao & Tương thích' : 'Advanced',
    about: isVi ? 'Giới thiệu' : 'About',
  }

  const overviewGroups: Array<
    Array<{ id: SectionId; title: string; subtitle: string; icon: React.ReactNode }>
  > = [
    [
      {
        id: 'account',
        title: isVi ? 'Tài khoản' : 'Account',
        subtitle: isVi
          ? 'Phiên Telegram, quét kênh TeleDrive, đồng bộ, đăng xuất'
          : 'Telegram session, TeleDrive channel scan, sync, log out',
        icon: <User className="h-5 w-5" />,
      },
      {
        id: 'backup',
        title: isVi ? 'Sao lưu & Tải lên' : 'Backup',
        subtitle: isVi
          ? 'Chế độ không nén / ZIP64, mảnh RAM Ping-Pong, nén thông minh'
          : 'Uncompressed vs ZIP64 mode, RAM segment size, smart codec',
        icon: <Cloud className="h-5 w-5" />,
      },
      {
        id: 'storage',
        title: isVi ? 'Bộ nhớ' : 'Storage',
        subtitle: isVi
          ? 'Bộ nhớ đệm cục bộ, dọn thùng rác tự động, dung lượng dữ liệu'
          : 'Cache, trash auto-clear, local storage usage',
        icon: <HardDrive className="h-5 w-5" />,
      },
    ],
    [
      {
        id: 'appearance',
        title: isVi ? 'Giao diện' : 'Appearance',
        subtitle: isVi
          ? 'Biểu tượng ứng dụng, màu chủ đề, phong cách, Liquid glass, bố cục'
          : 'App icon, theme color, style, liquid glass, grid layout',
        icon: <Palette className="h-5 w-5" />,
      },
      {
        id: 'playback',
        title: isVi ? 'Phát media' : 'Playback',
        subtitle: isVi
          ? 'Phát trực tiếp HTTP 206, tự động phát, kích thước đoạn đệm'
          : 'Streaming chunk size, autoplay preview, background audio',
        icon: <Play className="h-5 w-5" />,
      },
      {
        id: 'notifications',
        title: isVi ? 'Thông báo' : 'Notifications',
        subtitle: isVi
          ? 'Cảnh báo hoàn thành tải lên và thông báo lỗi'
          : 'Progress and failure alerts',
        icon: <Bell className="h-5 w-5" />,
      },
    ],
    [
      {
        id: 'security',
        title: isVi ? 'Bảo mật' : 'Security',
        subtitle: isVi
          ? 'Khóa ứng dụng bằng mã PIN, mã hóa mặc định AES-256-GCM'
          : 'App PIN lock, default AES-256-GCM encryption',
        icon: <Lock className="h-5 w-5" />,
      },
      {
        id: 'advanced',
        title: isVi ? 'Nâng cao' : 'Advanced',
        subtitle: isVi
          ? 'Luồng truyền tải song song, tương thích 2 app TeleDrive, proxy'
          : 'Parallel upload workers, TeleDrive cross-app interop, proxy',
        icon: <Sliders className="h-5 w-5" />,
      },
    ],
    [
      {
        id: 'about',
        title: isVi ? 'Giới thiệu' : 'About',
        subtitle: isVi
          ? 'Phiên bản StreamVault, liên kết repo nguồn & giấy phép'
          : 'Version, source repository links & license',
        icon: <Info className="h-5 w-5" />,
      },
    ],
  ]

  const colorStyleLabels: Record<ColorStyleId, string> = {
    vibrant: 'Vibrant',
    tonal: 'Tonal Spot',
    expressive: 'Expressive',
    monochrome: 'Monochrome',
  }

  const themeModeLabels: Record<ThemeModeId, string> = {
    system: isVi ? 'Theo hệ thống' : 'Follow system',
    light: isVi ? 'Sáng (Light)' : 'Light',
    dark: isVi ? 'Tối (Google Dark)' : 'Dark',
    amoled: isVi ? 'Đen tuyền (AMOLED)' : 'Pure Black (AMOLED)',
  }

  return (
    <div className="mx-auto w-full max-w-4xl px-5 py-5">
      {/* Expressive Material 3 Pill Header (matches Mahmud0808/TeleDrive Screenshots #1 & #2) */}
      <div className="mb-5 flex items-center gap-3">
        {section !== 'overview' && (
          <button
            type="button"
            onClick={() => setSection('overview')}
            className="flex h-10 w-10 items-center justify-center rounded-full border border-border bg-card text-foreground transition hover:bg-hover"
          >
            <ArrowLeft className="h-4 w-4" />
          </button>
        )}
        <div className="rounded-full border border-border bg-card px-5 py-2 text-[17px] font-medium text-foreground">
          {sectionTitleMap[section]}
        </div>
      </div>

      {/* ==================== OVERVIEW ==================== */}
      {section === 'overview' && (
        <div className="space-y-4">
          {overviewGroups.map((group, gIdx) => (
            <div
              key={gIdx}
              className="divide-y divide-border/70 overflow-hidden rounded-[22px] border border-border bg-card"
            >
              {group.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setSection(item.id)}
                  className="flex w-full items-center justify-between gap-4 px-5 py-4 text-left transition hover:bg-hover"
                >
                  <div className="flex min-w-0 items-center gap-4">
                    <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-accent text-accent-foreground">
                      {item.icon}
                    </div>
                    <div className="min-w-0">
                      <div className="text-[14.5px] font-medium text-foreground">{item.title}</div>
                      <div className="truncate text-xs text-muted-foreground">{item.subtitle}</div>
                    </div>
                  </div>
                  <ChevronRight className="h-4 w-4 shrink-0 text-muted-foreground" />
                </button>
              ))}
            </div>
          ))}
        </div>
      )}

      {/* ==================== APPEARANCE (Matches Screenshot #2!) ==================== */}
      {section === 'appearance' && (
        <div className="space-y-6">
          {/* App Icon */}
          <div>
            <h3 className="mb-2.5 px-1 text-xs font-medium text-primary">
              {isVi ? 'Biểu tượng ứng dụng' : 'App icon'}
            </h3>
            <div className="rounded-[22px] border border-border bg-card p-5">
              <p className="mb-4 text-xs text-muted-foreground">
                {isVi
                  ? 'Thay đổi biểu tượng StreamVault trên thanh tiêu đề ứng dụng và tab.'
                  : 'Changes the StreamVault brand icon across the app header, window title bar, and taskbar.'}
              </p>
              <div className="grid grid-cols-4 gap-3 sm:grid-cols-6">
                {APP_ICONS.map((icon) => {
                  const selected = settings.app_icon === icon.id
                  const svg = buildAppIconSvgString(icon.id)
                  return (
                    <button
                      key={icon.id}
                      type="button"
                      onClick={() => patch({ app_icon: icon.id as AppIconId })}
                      className="flex flex-col items-center gap-1.5 rounded-2xl p-2 transition hover:bg-hover"
                    >
                      <div
                        className={`flex h-12 w-12 items-center justify-center rounded-full p-0.5 transition ${
                          selected
                            ? 'ring-2 ring-primary ring-offset-2 ring-offset-card'
                            : 'opacity-90 hover:opacity-100'
                        }`}
                      >
                        <div
                          className="h-11 w-11 [&>svg]:h-full [&>svg]:w-full"
                          dangerouslySetInnerHTML={{ __html: svg }}
                        />
                      </div>
                      <span
                        className={`text-[11px] ${
                          selected ? 'font-medium text-primary' : 'text-muted-foreground'
                        }`}
                      >
                        {icon.label}
                      </span>
                    </button>
                  )
                })}
              </div>
            </div>
          </div>

          {/* Theme Color & Color Style */}
          <div>
            <h3 className="mb-2.5 px-1 text-xs font-medium text-primary">
              {isVi ? 'Màu chủ đề' : 'Theme color'}
            </h3>
            <div className="divide-y divide-border/70 overflow-hidden rounded-[22px] border border-border bg-card">
              <div className="p-5">
                <div className="grid grid-cols-5 gap-3 sm:grid-cols-10">
                  {THEME_COLORS.map((c) => {
                    const selected = settings.theme_color === c.id
                    return (
                      <button
                        key={c.id}
                        type="button"
                        onClick={() => patch({ theme_color: c.id as ThemeColorId })}
                        className={`flex flex-col items-center gap-1.5 rounded-2xl px-1.5 py-2 transition ${
                          selected ? 'bg-secondary' : 'hover:bg-hover'
                        }`}
                      >
                        <div
                          className={`relative flex h-10 w-10 items-center justify-center overflow-hidden rounded-full transition ${
                            selected ? 'ring-2 ring-primary ring-offset-2 ring-offset-card' : ''
                          }`}
                          style={{
                            background: `linear-gradient(180deg, ${c.topHex} 50%, ${c.bottomHex} 50%)`,
                          }}
                        >
                          {selected && (
                            <span className="flex h-5 w-5 items-center justify-center rounded-full bg-black/55 text-white">
                              <Check className="h-3.5 w-3.5" />
                            </span>
                          )}
                        </div>
                        <span
                          className={`text-[11px] ${
                            selected ? 'font-medium text-primary' : 'text-muted-foreground'
                          }`}
                        >
                          {c.label}
                        </span>
                      </button>
                    )
                  })}
                </div>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
                <div>
                  <div className="text-[14px] font-medium text-foreground">
                    {isVi ? 'Phong cách màu sắc' : 'Color style'}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {colorStyleLabels[settings.color_style] || 'Vibrant'}
                  </div>
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {(['vibrant', 'tonal', 'expressive', 'monochrome'] as ColorStyleId[]).map(
                    (st) => (
                      <button
                        key={st}
                        type="button"
                        onClick={() => patch({ color_style: st })}
                        className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition ${
                          settings.color_style === st
                            ? 'bg-accent text-accent-foreground'
                            : 'bg-secondary text-muted-foreground hover:text-foreground'
                        }`}
                      >
                        {colorStyleLabels[st]}
                      </button>
                    )
                  )}
                </div>
              </div>
            </div>
          </div>

          {/* Style: Theme Mode, Language, Liquid Glass, Compact, Grid */}
          <div>
            <h3 className="mb-2.5 px-1 text-xs font-medium text-primary">
              {isVi ? 'Kiểu hiển thị' : 'Style'}
            </h3>
            <div className="divide-y divide-border/70 overflow-hidden rounded-[22px] border border-border bg-card">
              <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
                <div>
                  <div className="text-[14px] font-medium text-foreground">
                    {isVi ? 'Chế độ nền' : 'Theme'}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {themeModeLabels[settings.theme_mode]}
                  </div>
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {(['system', 'light', 'dark', 'amoled'] as ThemeModeId[]).map((m) => (
                    <button
                      key={m}
                      type="button"
                      onClick={() => patch({ theme_mode: m })}
                      className={`rounded-full px-3 py-1.5 text-xs font-medium transition ${
                        settings.theme_mode === m
                          ? 'bg-accent text-accent-foreground'
                          : 'bg-secondary text-muted-foreground hover:text-foreground'
                      }`}
                    >
                      {themeModeLabels[m]}
                    </button>
                  ))}
                </div>
              </div>

              <div className="flex items-center justify-between gap-3 px-5 py-4">
                <div>
                  <div className="text-[14px] font-medium text-foreground">
                    {isVi ? 'Ngôn ngữ' : 'Language'}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {settings.language === 'vi' ? 'Tiếng Việt' : 'English'}
                  </div>
                </div>
                <div className="flex gap-1.5">
                  <button
                    type="button"
                    onClick={() => patch({ language: 'vi' })}
                    className={`rounded-full px-3.5 py-1.5 text-xs font-medium ${
                      settings.language === 'vi'
                        ? 'bg-accent text-accent-foreground'
                        : 'bg-secondary text-muted-foreground'
                    }`}
                  >
                    Tiếng Việt
                  </button>
                  <button
                    type="button"
                    onClick={() => patch({ language: 'en' })}
                    className={`rounded-full px-3.5 py-1.5 text-xs font-medium ${
                      settings.language === 'en'
                        ? 'bg-accent text-accent-foreground'
                        : 'bg-secondary text-muted-foreground'
                    }`}
                  >
                    English
                  </button>
                </div>
              </div>

              <div className="flex items-center justify-between gap-3 px-5 py-4">
                <div>
                  <div className="text-[14px] font-medium text-foreground">Liquid glass</div>
                  <div className="text-xs text-muted-foreground">
                    {isVi
                      ? 'Tạm khóa trong lúc hoàn thiện hiệu ứng nền Mica.'
                      : 'Temporarily disabled while Mica styling is refined.'}
                  </div>
                </div>
                <Toggle
                  checked={false}
                  disabled
                  onChange={() => {}}
                />
              </div>

              <div className="flex items-center justify-between gap-3 px-5 py-4">
                <div>
                  <div className="text-[14px] font-medium text-foreground">
                    {isVi ? 'Nền Mica' : 'Mica background'}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {typeof window !== 'undefined' &&
                    (window.__STREAMVAULT_PLATFORM__ === 'linux' ||
                      window.__STREAMVAULT_PLATFORM__ === 'macos')
                      ? isVi
                        ? 'Chỉ hỗ trợ trên Windows 10/11 (Linux/macOS dùng nền chuẩn native).'
                        : 'Windows 10/11 only (Linux/macOS use the standard native backdrop).'
                      : isVi
                        ? 'Hiệu ứng blur/mica nền cho app desktop (Windows 10/11).'
                        : 'Blur/Mica background for the desktop app (Windows 10/11).'}
                  </div>
                </div>
                <Toggle
                  checked={
                    settings.mica_background &&
                    !(
                      typeof window !== 'undefined' &&
                      (window.__STREAMVAULT_PLATFORM__ === 'linux' ||
                        window.__STREAMVAULT_PLATFORM__ === 'macos')
                    )
                  }
                  disabled={
                    typeof window !== 'undefined' &&
                    (window.__STREAMVAULT_PLATFORM__ === 'linux' ||
                      window.__STREAMVAULT_PLATFORM__ === 'macos')
                  }
                  onChange={(v) => patch({ mica_background: v })}
                />
              </div>

              <div className="flex items-center justify-between gap-3 px-5 py-4">
                <div>
                  <div className="text-[14px] font-medium text-foreground">
                    {isVi ? 'Bố cục thu gọn (Compact)' : 'Compact layout'}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {isVi
                      ? 'Hiển thị nhiều tệp hơn trên một màn hình danh sách.'
                      : 'Tighter list rows to fit more files on screen.'}
                  </div>
                </div>
                <Toggle
                  checked={settings.compact_layout}
                  onChange={(v) => patch({ compact_layout: v })}
                />
              </div>

              <div className="flex items-center justify-between gap-3 px-5 py-4">
                <div>
                  <div className="text-[14px] font-medium text-foreground">
                    {isVi ? 'Số cột chế độ Lưới' : 'Grid columns'}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {settings.grid_columns} {isVi ? 'cột' : 'columns'}
                  </div>
                </div>
                <input
                  type="range"
                  min={2}
                  max={6}
                  value={settings.grid_columns}
                  onChange={(e) => patch({ grid_columns: Number(e.target.value) })}
                  className="w-36 accent-[var(--primary)]"
                />
              </div>
            </div>
          </div>
        </div>
      )}

      {/* ==================== ACCOUNT ==================== */}
      {section === 'account' && (
        <div className="space-y-4">
          <div className="rounded-[22px] border border-border bg-card p-5">
            {account ? (
              <div className="flex flex-wrap items-center justify-between gap-4">
                <div className="flex items-center gap-4">
                  <div className="flex h-12 w-12 items-center justify-center rounded-full bg-primary text-lg font-semibold text-primary-foreground">
                    {account.first_name[0]?.toUpperCase() || 'T'}
                  </div>
                  <div>
                    <div className="text-[15px] font-medium text-foreground">
                      {account.first_name} {account.last_name || ''}
                    </div>
                    <div className="text-xs text-muted-foreground">
                      {account.username ? `@${account.username} · ` : ''}
                      ID {account.user_id}
                      {savedApiId ? ` · API #${savedApiId}` : ''}
                    </div>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => void onLogout()}
                  className="flex items-center gap-1.5 rounded-full border border-destructive/40 px-4 py-2 text-xs font-medium text-destructive hover:bg-destructive/10"
                >
                  <LogOut className="h-3.5 w-3.5" />
                  <span>{isVi ? 'Đăng xuất' : 'Sign out'}</span>
                </button>
              </div>
            ) : (
              <div className="flex items-center justify-between gap-4">
                <div>
                  <div className="text-sm font-medium text-foreground">
                    {isVi ? 'Chưa đăng nhập Telegram' : 'Not signed in to Telegram'}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {isVi
                      ? 'Đăng nhập để đồng bộ file với kênh Telegram và 2 app TeleDrive.'
                      : 'Sign in to sync files across Telegram vaults and both TeleDrive apps.'}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={onOpenAuth}
                  className="rounded-full bg-primary px-5 py-2 text-xs font-medium text-primary-foreground hover:opacity-90"
                >
                  {isVi ? 'Đăng nhập Telegram' : 'Sign in'}
                </button>
              </div>
            )}
          </div>

          {activeVault && activeVault.kind !== 'local_segments' && (
            <div className="divide-y divide-border/70 overflow-hidden rounded-[22px] border border-border bg-card">
              <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
                <div>
                  <div className="text-[14px] font-medium text-foreground">
                    {isVi
                      ? `Quét & nhập file từ kênh "${activeVault.name}"`
                      : `Scan & import from "${activeVault.name}"`}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {isVi
                      ? 'Tự động nhận diện tệp & thư mục được up từ Mahmud0808/TeleDrive (td1:), senapati484/teledrive (teledrive_index) và Telegram gốc.'
                      : 'Imports files & folders uploaded by Mahmud0808/TeleDrive, senapati484/teledrive, and raw Telegram messages.'}
                  </div>
                </div>
                <button
                  type="button"
                  disabled={busy}
                  onClick={async () => {
                    setBusy(true)
                    try {
                      await onScanChannel(activeVault.id)
                    } finally {
                      setBusy(false)
                    }
                  }}
                  className="flex items-center gap-1.5 rounded-full bg-primary px-4 py-2 text-xs font-medium text-primary-foreground hover:opacity-90 disabled:opacity-50"
                >
                  {busy ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <RefreshCw className="h-3.5 w-3.5" />
                  )}
                  <span>{isVi ? 'Quét ngay' : 'Scan now'}</span>
                </button>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
                <div>
                  <div className="text-[14px] font-medium text-foreground">
                    {isVi ? 'Đẩy mục lục lên kênh Telegram' : 'Push index to Telegram channel'}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {isVi
                      ? 'Xuất cả catalog StreamVault lẫn teledrive_index gz: để 2 app kia đọc ngay.'
                      : 'Publishes both StreamVault catalog and senapati484/teledrive gzip index.'}
                  </div>
                </div>
                <button
                  type="button"
                  disabled={busy}
                  onClick={async () => {
                    setBusy(true)
                    try {
                      await onSyncPush(activeVault.id)
                    } finally {
                      setBusy(false)
                    }
                  }}
                  className="rounded-full border border-border px-4 py-2 text-xs font-medium text-foreground hover:bg-hover disabled:opacity-50"
                >
                  {isVi ? 'Đồng bộ lên' : 'Push index'}
                </button>
              </div>
            </div>
          )}
        </div>
      )}

      {/* ==================== BACKUP & UPLOAD ==================== */}
      {section === 'backup' && (
        <div className="divide-y divide-border/70 overflow-hidden rounded-[22px] border border-border bg-card">
          <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Chế độ tải lên mặc định' : 'Default upload mode'}
              </div>
              <div className="text-xs text-muted-foreground">
                {isVi
                  ? 'Trực tiếp không nén (xem/tải trên mọi app) hoặc Backup ZIP64 giữ 100% NTFS.'
                  : 'Direct uncompressed files or Zero-Disk ZIP64 archive preserving NTFS.'}
              </div>
            </div>
            <div className="flex gap-1.5">
              <button
                type="button"
                onClick={() => patch({ default_upload_mode: 'direct' })}
                className={`rounded-full px-3.5 py-1.5 text-xs font-medium ${
                  settings.default_upload_mode === 'direct'
                    ? 'bg-accent text-accent-foreground'
                    : 'bg-secondary text-muted-foreground'
                }`}
              >
                {isVi ? 'Không nén (Trực tiếp)' : 'Direct Uncompressed'}
              </button>
              <button
                type="button"
                onClick={() => patch({ default_upload_mode: 'zip64' })}
                className={`rounded-full px-3.5 py-1.5 text-xs font-medium ${
                  settings.default_upload_mode === 'zip64'
                    ? 'bg-accent text-accent-foreground'
                    : 'bg-secondary text-muted-foreground'
                }`}
              >
                ZIP64 Zero-Disk
              </button>
            </div>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'RAM đệm nén (Ping-Pong ZIP64)' : 'ZIP64 Ping-Pong RAM buffer'}
              </div>
              <div className="text-xs text-muted-foreground">
                {isVi
                  ? `Mảnh ${settings.default_segment_mb} MiB · RAM dùng cố định ~${settings.default_segment_mb * 2} MiB (máy 4–8GB chọn 32–64M, 16GB+ chọn 256–512M)`
                  : `Segment ${settings.default_segment_mb} MiB · Fixed RAM ~${settings.default_segment_mb * 2} MiB`}
              </div>
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              {[16, 32, 64, 128, 256, 512, 1024].map((mb) => (
                <button
                  key={mb}
                  type="button"
                  onClick={() => patch({ default_segment_mb: mb })}
                  className={`rounded-full px-3 py-1 font-mono text-xs ${
                    settings.default_segment_mb === mb
                      ? 'bg-accent text-accent-foreground'
                      : 'bg-secondary text-muted-foreground'
                  }`}
                >
                  {mb >= 1024 ? `${(mb / 1024).toFixed(0)}G` : `${mb}M`}
                </button>
              ))}
              <div className="flex items-center gap-1 pl-1">
                <input
                  type="number"
                  min={8}
                  max={1900}
                  value={customRamDraft}
                  onChange={(e) => setCustomRamDraft(e.target.value)}
                  onBlur={() => {
                    const v = Math.min(1900, Math.max(8, Number(customRamDraft) || 256))
                    setCustomRamDraft(String(v))
                    if (v !== settings.default_segment_mb) patch({ default_segment_mb: v })
                  }}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') {
                      const v = Math.min(1900, Math.max(8, Number(customRamDraft) || 256))
                      setCustomRamDraft(String(v))
                      patch({ default_segment_mb: v })
                    }
                  }}
                  title={isVi ? 'Nhập MiB tùy chỉnh (8 - 1900)' : 'Custom MiB (8 - 1900)'}
                  className="w-16 rounded-full border border-border bg-surface px-2.5 py-1 text-center font-mono text-xs focus:border-primary focus:outline-none"
                />
                <span className="text-[11px] text-muted-foreground">MiB</span>
              </div>
            </div>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Mức độ & tốc độ nén Deflate' : 'Deflate compression speed'}
              </div>
              <div className="text-xs text-muted-foreground">
                {isVi
                  ? 'Level 1 nhanh nhất cho CPU yếu; Level 3 cân bằng tốc độ & dung lượng'
                  : 'Level 1 is fastest; Level 3 balances speed and compression ratio'}
              </div>
            </div>
            <select
              value={settings.default_deflate_level}
              onChange={(e) => patch({ default_deflate_level: Number(e.target.value) })}
              className="rounded-xl border border-border bg-surface px-3 py-1.5 text-xs focus:border-primary focus:outline-none"
            >
              <option value={1}>{isVi ? 'Siêu nhanh (Level 1)' : 'Fastest (Level 1)'}</option>
              <option value={3}>{isVi ? 'Nhanh & cân bằng (Level 3)' : 'Fast balanced (Level 3)'}</option>
              <option value={6}>{isVi ? 'Nén sâu (Level 6)' : 'Higher ratio (Level 6)'}</option>
              <option value={9}>{isVi ? 'Nén tối đa (Level 9 - chậm)' : 'Maximum (Level 9 - slow)'}</option>
            </select>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Chiến lược nén thông minh' : 'Smart codec policy'}
              </div>
              <div className="text-xs text-muted-foreground">
                {isVi
                  ? 'Auto: Store ảnh/video, Deflate văn bản & DB'
                  : 'Auto: Store media, Deflate text & databases'}
              </div>
            </div>
            <select
              value={settings.default_codec}
              onChange={(e) =>
                patch({ default_codec: e.target.value as 'auto' | 'store' | 'deflate' })
              }
              className="rounded-xl border border-border bg-surface px-3 py-1.5 text-xs focus:border-primary focus:outline-none"
            >
              <option value="auto">Auto</option>
              <option value="store">Store (0% CPU)</option>
              <option value="deflate">Deflate</option>
            </select>
          </div>

          <div className="flex items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Tự động nối tiếp từ checkpoint' : 'Auto-resume from checkpoints'}
              </div>
              <div className="text-xs text-muted-foreground">
                {isVi
                  ? 'Bỏ qua các mảnh đã tải thành công khi chạy lại backup bị gián đoạn.'
                  : 'Skip already-uploaded segments when resuming interrupted backups.'}
              </div>
            </div>
            <Toggle
              checked={settings.auto_resume_checkpoints}
              onChange={(v) => patch({ auto_resume_checkpoints: v })}
            />
          </div>
        </div>
      )}

      {/* ==================== STORAGE ==================== */}
      {section === 'storage' && (
        <div className="space-y-4">
          <div className="divide-y divide-border/70 overflow-hidden rounded-[22px] border border-border bg-card">
            <div className="px-5 py-4">
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Dung lượng dữ liệu cục bộ' : 'Local data usage'}
              </div>
              <div className="mt-1 font-mono text-[11px] text-muted-foreground">
                {usage?.data_dir ||
                  (typeof window !== 'undefined' && window.__STREAMVAULT_PLATFORM__ === 'linux'
                    ? '~/.streamvault'
                    : '%APPDATA%\\StreamVault')}
              </div>
              <div className="mt-3 grid grid-cols-2 gap-3 sm:grid-cols-4">
                <div className="rounded-2xl bg-secondary/70 p-3">
                  <div className="text-[11px] text-muted-foreground">Catalog</div>
                  <div className="mt-1 font-mono text-sm font-medium">
                    {fmtBytes(usage?.catalog_bytes ?? 0)}
                  </div>
                </div>
                <div className="rounded-2xl bg-secondary/70 p-3">
                  <div className="text-[11px] text-muted-foreground">Restore Cache</div>
                  <div className="mt-1 font-mono text-sm font-medium">
                    {fmtBytes(usage?.staging_bytes ?? 0)}
                  </div>
                </div>
                <div className="rounded-2xl bg-secondary/70 p-3">
                  <div className="text-[11px] text-muted-foreground">Local Vault</div>
                  <div className="mt-1 font-mono text-sm font-medium">
                    {fmtBytes(usage?.local_vault_bytes ?? 0)}
                  </div>
                </div>
                <div className="rounded-2xl bg-secondary/70 p-3">
                  <div className="text-[11px] text-muted-foreground">WebView2</div>
                  <div className="mt-1 font-mono text-sm font-medium">
                    {fmtBytes(usage?.webview_bytes ?? 0)}
                  </div>
                </div>
              </div>
            </div>

            <div className="flex items-center justify-between gap-3 px-5 py-4">
              <div>
                <div className="text-[14px] font-medium text-foreground">
                  {isVi ? 'Xóa bộ nhớ đệm giải nén tạm' : 'Clear restore staging cache'}
                </div>
                <div className="text-xs text-muted-foreground">
                  {isVi
                    ? 'Giải phóng ngay các tệp tạm còn sót sau khi khôi phục bị hủy.'
                    : 'Frees temporary files left behind by cancelled restores.'}
                </div>
              </div>
              <button
                type="button"
                onClick={async () => {
                  const res = await api.clearCache()
                  onNotify(
                    isVi
                      ? `Đã giải phóng ${fmtBytes(res.freed_bytes)}`
                      : `Freed ${fmtBytes(res.freed_bytes)}`
                  )
                  api.getStorageUsage().then(setUsage).catch(() => {})
                }}
                className="rounded-full border border-border px-4 py-2 text-xs font-medium hover:bg-hover"
              >
                {isVi ? 'Dọn cache' : 'Clear cache'}
              </button>
            </div>

            {activeVault && (
              <div className="flex items-center justify-between gap-3 px-5 py-4">
                <div>
                  <div className="text-[14px] font-medium text-foreground">
                    {isVi
                      ? `Dọn sạch Thùng rác (${activeVault.name})`
                      : `Empty Trash (${activeVault.name})`}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {isVi
                      ? 'Xóa vĩnh viễn mọi mục trong Thùng rác của kho đang chọn.'
                      : 'Permanently delete all trashed items in the current vault.'}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={async () => {
                    const res = await api.emptyTrash(activeVault.id)
                    onNotify(
                      isVi
                        ? `Đã dọn thùng rác (${res.deleted_messages} tin nhắn từ xa)`
                        : `Emptied trash (${res.deleted_messages} remote messages)`
                    )
                  }}
                  className="flex items-center gap-1.5 rounded-full border border-destructive/40 px-4 py-2 text-xs font-medium text-destructive hover:bg-destructive/10"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  <span>{isVi ? 'Dọn thùng rác' : 'Empty trash'}</span>
                </button>
              </div>
            )}

            <div className="flex items-center justify-between gap-3 px-5 py-4">
              <div>
                <div className="text-[14px] font-medium text-foreground">
                  {isVi ? 'Tự dọn Thùng rác sau' : 'Auto-clear trash after'}
                </div>
                <div className="text-xs text-muted-foreground">
                  {settings.trash_auto_clear_days === 0
                    ? isVi
                      ? 'Không tự động xóa'
                      : 'Never'
                    : `${settings.trash_auto_clear_days} ${isVi ? 'ngày' : 'days'}`}
                </div>
              </div>
              <select
                value={settings.trash_auto_clear_days}
                onChange={(e) => patch({ trash_auto_clear_days: Number(e.target.value) })}
                className="rounded-xl border border-border bg-surface px-3 py-1.5 text-xs focus:border-primary focus:outline-none"
              >
                <option value={0}>{isVi ? 'Tắt' : 'Never'}</option>
                <option value={7}>7 {isVi ? 'ngày' : 'days'}</option>
                <option value={30}>30 {isVi ? 'ngày' : 'days'}</option>
                <option value={90}>90 {isVi ? 'ngày' : 'days'}</option>
              </select>
            </div>
          </div>
        </div>
      )}

      {/* ==================== PLAYBACK ==================== */}
      {section === 'playback' && (
        <div className="divide-y divide-border/70 overflow-hidden rounded-[22px] border border-border bg-card">
          <div className="flex items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Kích thước mỗi đoạn đệm HTTP 206 Range' : 'HTTP 206 streaming chunk size'}
              </div>
              <div className="text-xs text-muted-foreground">
                {settings.stream_chunk_mb} MiB / {isVi ? 'lượt tua video' : 'seek request'}
              </div>
            </div>
            <input
              type="range"
              min={1}
              max={12}
              value={settings.stream_chunk_mb}
              onChange={(e) => patch({ stream_chunk_mb: Number(e.target.value) })}
              className="w-36 accent-[var(--primary)]"
            />
          </div>

          <div className="flex items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Tự động phát khi mở video / âm thanh' : 'Autoplay video & audio preview'}
              </div>
              <div className="text-xs text-muted-foreground">
                {isVi
                  ? 'Phát ngay khi bấm xem trước tệp media trên Telegram.'
                  : 'Start playback immediately when opening a media preview.'}
              </div>
            </div>
            <Toggle
              checked={settings.autoplay_preview}
              onChange={(v) => patch({ autoplay_preview: v })}
            />
          </div>

          <div className="flex items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Cho phép phát âm thanh nền' : 'Background audio'}
              </div>
              <div className="text-xs text-muted-foreground">
                {isVi
                  ? 'Giữ luồng phát media ổn định khi thu nhỏ cửa sổ.'
                  : 'Keep media streams active while window is unfocused.'}
              </div>
            </div>
            <Toggle
              checked={settings.background_audio}
              onChange={(v) => patch({ background_audio: v })}
            />
          </div>
        </div>
      )}

      {/* ==================== NOTIFICATIONS ==================== */}
      {section === 'notifications' && (
        <div className="divide-y divide-border/70 overflow-hidden rounded-[22px] border border-border bg-card">
          <div className="flex items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Thông báo khi tải lên / backup hoàn tất' : 'Completion alerts'}
              </div>
              <div className="text-xs text-muted-foreground">
                {isVi
                  ? 'Hiển thị thông báo nhanh khi tác vụ hoàn thành.'
                  : 'Show toast alert whenever an upload, backup, or restore completes.'}
              </div>
            </div>
            <Toggle
              checked={settings.notify_on_complete}
              onChange={(v) => patch({ notify_on_complete: v })}
            />
          </div>
          <div className="flex items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Cảnh báo lỗi truyền tải' : 'Failure alerts'}
              </div>
              <div className="text-xs text-muted-foreground">
                {isVi
                  ? 'Thông báo ngay khi một tác vụ gặp sự cố mạng hoặc Telegram RPC.'
                  : 'Notify immediately when a transfer encounters a network or RPC error.'}
              </div>
            </div>
            <Toggle
              checked={settings.notify_on_error}
              onChange={(v) => patch({ notify_on_error: v })}
            />
          </div>
        </div>
      )}

      {/* ==================== SECURITY ==================== */}
      {section === 'security' && (
        <div className="divide-y divide-border/70 overflow-hidden rounded-[22px] border border-border bg-card">
          <div className="space-y-3 px-5 py-4">
            <div className="flex items-center justify-between gap-3">
              <div>
                <div className="text-[14px] font-medium text-foreground">
                  {isVi ? 'Khóa ứng dụng bằng mã PIN' : 'App PIN Lock'}
                </div>
                <div className="text-xs text-muted-foreground">
                  {settings.app_lock_enabled
                    ? isVi
                      ? 'Đang bật — yêu cầu mã PIN mỗi khi mở StreamVault.'
                      : 'Enabled — PIN required when launching StreamVault.'
                    : isVi
                      ? 'Đặt mã PIN 4–8 số để bảo vệ dữ liệu trên máy dùng chung.'
                      : 'Set a 4–8 digit PIN to lock StreamVault on shared PCs.'}
                </div>
              </div>
              {settings.app_lock_enabled && (
                <button
                  type="button"
                  onClick={() => {
                    patch({ new_pin: '', app_lock_enabled: false })
                    onNotify(isVi ? 'Đã tắt khóa PIN' : 'PIN lock disabled')
                  }}
                  className="rounded-full border border-destructive/40 px-3.5 py-1.5 text-xs font-medium text-destructive hover:bg-destructive/10"
                >
                  {isVi ? 'Tắt khóa PIN' : 'Disable PIN'}
                </button>
              )}
            </div>

            <div className="flex gap-2">
              <input
                type="password"
                inputMode="numeric"
                maxLength={8}
                value={pinDraft}
                onChange={(e) => setPinDraft(e.target.value.replace(/\D/g, ''))}
                placeholder={isVi ? 'Nhập mã PIN mới (4–8 chữ số)...' : 'Enter new PIN (4–8 digits)...'}
                className="flex-1 rounded-xl border border-border bg-surface px-3.5 py-2 font-mono text-xs focus:border-primary focus:outline-none"
              />
              <button
                type="button"
                disabled={pinDraft.length < 4}
                onClick={() => {
                  patch({ new_pin: pinDraft, app_lock_enabled: true })
                  setPinDraft('')
                  onNotify(isVi ? 'Đã bật khóa mã PIN' : 'App PIN lock enabled')
                }}
                className="rounded-full bg-primary px-4 py-2 text-xs font-medium text-primary-foreground hover:opacity-90 disabled:opacity-40"
              >
                {isVi ? 'Lưu PIN' : 'Save PIN'}
              </button>
            </div>
          </div>

          <div className="flex items-center justify-between gap-3 px-5 py-4">
            <div>
              <div className="text-[14px] font-medium text-foreground">
                {isVi ? 'Gợi ý bật mã hóa AES-256-GCM cho ZIP64' : 'Encourage AES-256-GCM encryption'}
              </div>
              <div className="text-xs text-muted-foreground">
                {isVi
                  ? 'Nhắc nhập mật khẩu E2EE mỗi khi mở hộp thoại Backup ZIP64.'
                  : 'Highlight E2EE passphrase input by default when creating ZIP64 backups.'}
              </div>
            </div>
            <Toggle
              checked={settings.default_encrypt_backups}
              onChange={(v) => patch({ default_encrypt_backups: v })}
            />
          </div>
        </div>
      )}

      {/* ==================== ADVANCED & INTEROP ==================== */}
      {section === 'advanced' && (
        <div className="space-y-4">
          <div className="divide-y divide-border/70 overflow-hidden rounded-[22px] border border-border bg-card">
            <div className="flex items-center justify-between gap-3 px-5 py-4">
              <div>
                <div className="text-[14px] font-medium text-foreground">
                  {isVi
                    ? 'Tương thích Mahmud0808/TeleDrive (caption td1:)'
                    : 'Mahmud0808/TeleDrive Interop (td1: captions)'}
                </div>
                <div className="text-xs text-muted-foreground">
                  {isVi
                    ? 'Tự động đính kèm metadata td1: vào mọi tệp tải lên để app Mahmud0808/TeleDrive đọc & tải ngay.'
                    : 'Attach td1: metadata captions to uploaded files so Mahmud0808/TeleDrive displays them in exact folders.'}
                </div>
              </div>
              <Toggle
                checked={settings.interop_mahmud_captions}
                onChange={(v) => patch({ interop_mahmud_captions: v })}
              />
            </div>

            <div className="flex items-center justify-between gap-3 px-5 py-4">
              <div>
                <div className="text-[14px] font-medium text-foreground">
                  {isVi
                    ? 'Tương thích senapati484/teledrive (teledrive_index gz:)'
                    : 'senapati484/teledrive Interop (teledrive_index gz:)'}
                </div>
                <div className="text-xs text-muted-foreground">
                  {isVi
                    ? 'Tự động cập nhật mục lục gzip teledrive_index trong kênh để app senapati484/teledrive thấy ngay.'
                    : 'Automatically publish compressed teledrive_index messages for senapati484/teledrive.'}
                </div>
              </div>
              <Toggle
                checked={settings.interop_senapati_index}
                onChange={(v) => patch({ interop_senapati_index: v })}
              />
            </div>

            <div className="flex items-center justify-between gap-3 px-5 py-4">
              <div>
                <div className="text-[14px] font-medium text-foreground">
                  {isVi ? 'Số luồng upload song song MTProto' : 'Parallel MTProto upload workers'}
                </div>
                <div className="text-xs text-muted-foreground">
                  {settings.upload_workers} {isVi ? 'luồng × 512 KiB' : 'workers × 512 KiB'}
                </div>
              </div>
              <input
                type="range"
                min={1}
                max={16}
                value={settings.upload_workers}
                onChange={(e) => patch({ upload_workers: Number(e.target.value) })}
                className="w-36 accent-[var(--primary)]"
              />
            </div>

            <div className="flex items-center justify-between gap-3 px-5 py-4">
              <div>
                <div className="text-[14px] font-medium text-foreground">
                  {isVi ? 'Số luồng tải xuống song song' : 'Parallel download workers'}
                </div>
                <div className="text-xs text-muted-foreground">
                  {settings.download_workers ?? 6}{' '}
                  {isVi ? 'luồng tải đồng thời' : 'concurrent download workers'}
                </div>
              </div>
              <input
                type="range"
                min={1}
                max={16}
                value={settings.download_workers ?? 6}
                onChange={(e) => patch({ download_workers: Number(e.target.value) })}
                className="w-36 accent-[var(--primary)]"
              />
            </div>

            <div className="flex items-center justify-between gap-3 px-5 py-4">
              <div>
                <div className="text-[14px] font-medium text-foreground">
                  {isVi ? 'Giới hạn tin nhắn khi quét kênh' : 'Channel history scan limit'}
                </div>
                <div className="text-xs text-muted-foreground">
                  {settings.channel_scan_limit} {isVi ? 'tin nhắn gần nhất' : 'recent messages'}
                </div>
              </div>
              <select
                value={settings.channel_scan_limit}
                onChange={(e) => patch({ channel_scan_limit: Number(e.target.value) })}
                className="rounded-xl border border-border bg-surface px-3 py-1.5 text-xs focus:border-primary focus:outline-none"
              >
                <option value={200}>200</option>
                <option value={500}>500</option>
                <option value={1500}>1,500</option>
                <option value={5000}>5,000</option>
              </select>
            </div>

            <div className="space-y-2.5 px-5 py-4">
              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-[14px] font-medium text-foreground">
                    {isVi ? 'Proxy MTProto (SOCKS5)' : 'MTProto Proxy (SOCKS5)'}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    {isVi
                      ? 'Kết nối Telegram thực qua SOCKS5 (Clash, v2rayN, Shadowsocks, WARP, Tor...)'
                      : 'Routes real MTProto traffic over SOCKS5 (Clash, v2rayN, Tor, WARP...)'}
                  </div>
                </div>
                <button
                  type="button"
                  disabled={netTesting}
                  onClick={async () => {
                    setNetTesting(true)
                    try {
                      const res = await api.testNetwork({
                        proxy_url: proxyDraft.trim() || undefined,
                        dns_mode: settings.dns_mode ?? 'system',
                        custom_dns: customDnsDraft.trim() || undefined,
                        vpn_mode: settings.vpn_mode ?? 'system',
                        vpn_endpoint: vpnEndpointDraft.trim() || undefined,
                      })
                      setNetTestResult(res)
                    } catch (e) {
                      setNetTestResult({
                        ok: false,
                        target: 'Network',
                        latency_ms: 0,
                        message: e instanceof Error ? e.message : String(e),
                      })
                    } finally {
                      setNetTesting(false)
                    }
                  }}
                  className="rounded-full border border-border px-3.5 py-1.5 text-xs font-medium hover:bg-hover disabled:opacity-50"
                >
                  {netTesting
                    ? isVi
                      ? 'Đang đo...'
                      : 'Testing...'
                    : isVi
                      ? 'Kiểm tra kết nối'
                      : 'Test connection'}
                </button>
              </div>
              <div className="flex gap-2">
                <input
                  value={proxyDraft}
                  onChange={(e) => setProxyDraft(e.target.value)}
                  placeholder="socks5://127.0.0.1:1080 hoặc socks5://user:pass@host:port"
                  className="flex-1 rounded-xl border border-border bg-surface px-3.5 py-2 font-mono text-xs focus:border-primary focus:outline-none"
                />
                <button
                  type="button"
                  onClick={() => {
                    patch({ proxy_url: proxyDraft.trim() })
                    onNotify(
                      isVi
                        ? 'Đã lưu & áp dụng proxy mới cho Telegram'
                        : 'Saved & applied Telegram proxy'
                    )
                  }}
                  className="rounded-full border border-border px-4 py-2 text-xs font-medium hover:bg-hover"
                >
                  {isVi ? 'Lưu' : 'Save'}
                </button>
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                {[
                  { label: 'Clash (:7890)', val: 'socks5://127.0.0.1:7890' },
                  { label: 'v2rayN (:10808)', val: 'socks5://127.0.0.1:10808' },
                  { label: 'Tor (:9050)', val: 'socks5://127.0.0.1:9050' },
                  { label: isVi ? 'Tắt Proxy' : 'Clear', val: '' },
                ].map((preset) => (
                  <button
                    key={preset.label}
                    type="button"
                    onClick={() => {
                      setProxyDraft(preset.val)
                      patch({ proxy_url: preset.val })
                    }}
                    className="rounded-full bg-secondary px-2.5 py-1 text-[11px] text-muted-foreground hover:bg-hover hover:text-foreground"
                  >
                    {preset.label}
                  </button>
                ))}
              </div>
              {netTestResult && (
                <div
                  className={`rounded-xl px-3 py-2 text-xs ${
                    netTestResult.ok
                      ? 'bg-emerald-500/10 text-emerald-500'
                      : 'bg-destructive/10 text-destructive'
                  }`}
                >
                  <span className="font-medium">{netTestResult.target}:</span>{' '}
                  {netTestResult.message}
                  {netTestResult.dns_ok !== undefined && netTestResult.dns_ok !== null && (
                    <span className="ml-2 font-mono">
                      · DNS: {netTestResult.dns_ok ? 'OK' : 'FAIL'}
                    </span>
                  )}
                </div>
              )}
            </div>

            <div className="space-y-2 px-5 py-4">
              <div className="flex items-center justify-between gap-3">
                <div>
                  <div className="text-[14px] font-medium text-foreground">DNS</div>
                  <div className="text-xs text-muted-foreground">
                    {isVi ? 'Chọn máy chủ phân giải tên miền' : 'Domain name resolver'}
                  </div>
                </div>
                <select
                  value={settings.dns_mode ?? 'system'}
                  onChange={(e) =>
                    patch({
                      dns_mode: e.target.value as
                        | 'system'
                        | 'cloudflare'
                        | 'google'
                        | 'quad9'
                        | 'custom',
                    })
                  }
                  className="rounded-xl border border-border bg-surface px-3 py-1.5 text-xs focus:border-primary focus:outline-none"
                >
                  <option value="system">{isVi ? 'Mặc định hệ thống' : 'System default'}</option>
                  <option value="cloudflare">Cloudflare (1.1.1.1)</option>
                  <option value="google">Google (8.8.8.8)</option>
                  <option value="quad9">Quad9 (9.9.9.9)</option>
                  <option value="custom">{isVi ? 'Tùy chỉnh' : 'Custom'}</option>
                </select>
              </div>
              {(settings.dns_mode ?? 'system') === 'custom' && (
                <div className="flex gap-2 pt-1">
                  <input
                    value={customDnsDraft}
                    onChange={(e) => setCustomDnsDraft(e.target.value)}
                    placeholder="1.1.1.1 hoặc https://dns.google/dns-query"
                    className="flex-1 rounded-xl border border-border bg-surface px-3.5 py-2 font-mono text-xs focus:border-primary focus:outline-none"
                  />
                  <button
                    type="button"
                    onClick={() => {
                      patch({ custom_dns: customDnsDraft.trim() })
                      onNotify(isVi ? 'Đã lưu DNS tùy chỉnh' : 'Custom DNS saved')
                    }}
                    className="rounded-full border border-border px-4 py-2 text-xs font-medium hover:bg-hover"
                  >
                    {isVi ? 'Lưu' : 'Save'}
                  </button>
                </div>
              )}
            </div>

            <div className="space-y-2 px-5 py-4">
              <div className="flex items-center justify-between gap-3">
                <div>
                  <div className="text-[14px] font-medium text-foreground">VPN / Tunnel</div>
                  <div className="text-xs text-muted-foreground">
                    {isVi ? 'Định tuyến lưu lượng qua VPN' : 'Route traffic through VPN'}
                  </div>
                </div>
                <select
                  value={settings.vpn_mode ?? 'system'}
                  onChange={(e) =>
                    patch({ vpn_mode: e.target.value as 'none' | 'system' | 'custom' })
                  }
                  className="rounded-xl border border-border bg-surface px-3 py-1.5 text-xs focus:border-primary focus:outline-none"
                >
                  <option value="system">{isVi ? 'Theo VPN hệ thống' : 'System VPN'}</option>
                  <option value="none">{isVi ? 'Không dùng' : 'None'}</option>
                  <option value="custom">{isVi ? 'Tùy chỉnh endpoint' : 'Custom endpoint'}</option>
                </select>
              </div>
              {(settings.vpn_mode ?? 'system') === 'custom' && (
                <div className="flex gap-2 pt-1">
                  <input
                    value={vpnEndpointDraft}
                    onChange={(e) => setVpnEndpointDraft(e.target.value)}
                    placeholder="wg0 / 10.0.0.1:51820 hoặc socks5://..."
                    className="flex-1 rounded-xl border border-border bg-surface px-3.5 py-2 font-mono text-xs focus:border-primary focus:outline-none"
                  />
                  <button
                    type="button"
                    onClick={() => {
                      patch({ vpn_endpoint: vpnEndpointDraft.trim() })
                      onNotify(isVi ? 'Đã lưu cấu hình VPN' : 'VPN setting saved')
                    }}
                    className="rounded-full border border-border px-4 py-2 text-xs font-medium hover:bg-hover"
                  >
                    {isVi ? 'Lưu' : 'Save'}
                  </button>
                </div>
              )}
            </div>
          </div>
        </div>
      )}

      {/* ==================== ABOUT ==================== */}
      {section === 'about' && (
        <div className="space-y-4">
          <div className="rounded-[22px] border border-border bg-card p-6">
            <div className="flex items-center gap-4">
              <div
                className="h-14 w-14 shrink-0 [&>svg]:h-full [&>svg]:w-full"
                dangerouslySetInnerHTML={{ __html: buildAppIconSvgString(settings.app_icon) }}
              />
              <div>
                <h3 className="text-lg font-semibold text-foreground">StreamVault Desktop</h3>
                <p className="text-xs text-muted-foreground">
                  {version} · Pure Rust MTProto + Zero-Disk Streaming ZIP64 + Full Windows NTFS 0x000A
                </p>
              </div>
            </div>
            <p className="mt-4 text-xs leading-relaxed text-muted-foreground">
              {isVi
                ? 'Kết hợp sức mạnh sao lưu ZIP64 không tốn ổ tạm (Ping-Pong RAM) với chế độ tải tệp/thư mục trực tiếp tương thích 2 chiều cùng cả Mahmud0808/TeleDrive và senapati484/teledrive.'
                : 'Combines Zero-Disk Ping-Pong RAM ZIP64 NTFS backups with direct uncompressed file/folder cloud drive fully interoperable with both Mahmud0808/TeleDrive and senapati484/teledrive.'}
            </p>
            <div className="mt-4 flex flex-wrap gap-2">
              <button
                type="button"
                onClick={onCheckUpdates}
                disabled={checkingUpdates}
                className="inline-flex items-center gap-1.5 rounded-full bg-primary px-4 py-2 text-xs font-medium text-primary-foreground hover:opacity-90 disabled:opacity-50"
              >
                <RefreshCw className={`h-3.5 w-3.5 ${checkingUpdates ? 'animate-spin' : ''}`} />
                {isVi ? 'Kiểm tra cập nhật' : 'Check for updates'}
              </button>
              <button
                type="button"
                onClick={() => void api.openExternalUrl('https://github.com/Mahmud0808/TeleDrive')}
                className="inline-flex items-center gap-1.5 rounded-full bg-secondary px-4 py-2 text-xs font-medium text-foreground hover:bg-hover"
              >
                <span>Mahmud0808/TeleDrive</span>
                <ExternalLink className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                onClick={() => void api.openExternalUrl('https://github.com/senapati484/teledrive')}
                className="inline-flex items-center gap-1.5 rounded-full bg-secondary px-4 py-2 text-xs font-medium text-foreground hover:bg-hover"
              >
                <span>senapati484/teledrive</span>
                <ExternalLink className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
