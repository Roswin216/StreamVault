import { useCallback, useEffect, useRef, useState } from 'react'
import {
  AlertTriangle,
  ArrowLeft,
  Bookmark,
  Check,
  Clock,
  Cloud,
  Copy,
  ExternalLink,
  Eye,
  EyeOff,
  Hash,
  HelpCircle,
  KeyRound,
  Loader2,
  Lock,
  MessageSquare,
  Phone,
  Plus,
  QrCode,
  RefreshCw,
  Send,
  Smartphone,
  Users,
  X,
} from 'lucide-react'
import { api } from '../api'
import type { Lang } from '../i18n'
import type {
  AccountSummary,
  QrChallenge,
  SentCodeInfo,
  TelegramDialogInfo,
  Vault,
} from '../types'

interface Props {
  open: boolean
  lang: Lang
  savedApiId?: number | null
  savedApiHashHint?: string | null
  onAuthenticated: (account: AccountSummary, selectedVault?: Vault) => void
  onClose: () => void
}

type WizardStep = 'credentials' | 'method' | 'otp' | 'password' | 'channel'
type MethodTab = 'qr' | 'phone'

const COUNTRIES = [
  { code: '84', label: 'VN (+84)' },
  { code: '65', label: 'SG (+65)' },
  { code: '1', label: 'US/CA (+1)' },
  { code: '44', label: 'UK (+44)' },
  { code: '81', label: 'JP (+81)' },
  { code: '82', label: 'KR (+82)' },
  { code: '49', label: 'DE (+49)' },
  { code: '61', label: 'AU (+61)' },
  { code: '33', label: 'FR (+33)' },
  { code: '', label: 'Manual (+...)' },
] as const

function formatPhoneE164(countryCode: string, rawInput: string): string {
  const trimmed = rawInput.trim()
  if (!trimmed) return ''
  if (trimmed.startsWith('+')) {
    return '+' + trimmed.slice(1).replace(/\D/g, '')
  }
  let digits = trimmed.replace(/\D/g, '')
  if (!digits) return ''
  if (!countryCode) {
    if (digits.startsWith('00')) digits = digits.slice(2)
    return `+${digits}`
  }
  if (digits.startsWith(countryCode) && digits.length >= countryCode.length + 8) {
    return `+${digits}`
  }
  if (digits.startsWith('0')) {
    digits = digits.slice(1)
  }
  return `+${countryCode}${digits}`
}

function maskPhoneDisplay(phone: string): string {
  const clean = phone.replace(/[^\d+]/g, '')
  if (clean.length <= 5) return clean
  return `${clean.slice(0, 4)}****${clean.slice(-3)}`
}

function translateAuthError(raw: string, lang: Lang): string {
  const upper = raw.toUpperCase()
  const isVi = lang === 'vi'

  if (upper.includes('API_ID_INVALID') || upper.includes('API_HASH_INVALID')) {
    return isVi
      ? 'API ID hoặc API Hash không đúng (Telegram trả về API_ID_INVALID). Hãy kiểm tra lại từng chữ số của App api_id (tài khoản mới tạo tại my.telegram.org thường có 8 chữ số) và đảm bảo App api_hash 32 ký tự khớp cùng ứng dụng.'
      : 'Invalid API ID or API Hash (Telegram returned API_ID_INVALID). Double-check every digit of your App api_id (newer apps on my.telegram.org usually have 8 digits) and verify the 32-character App api_hash matches the same app.'
  }
  if (upper.includes('API_ID_FORMAT')) {
    return isVi
      ? 'API ID phải là một dãy số nguyên dương lấy từ my.telegram.org.'
      : 'API ID must be a positive integer from my.telegram.org.'
  }
  if (upper.includes('API_HASH_FORMAT')) {
    return isVi
      ? 'API Hash phải gồm đúng 32 ký tự hex (0-9, a-f), không chứa dấu cách.'
      : 'API Hash must be exactly 32 hexadecimal characters (0-9, a-f) with no spaces.'
  }
  if (upper.includes('API_ID_PUBLISHED_FLOOD')) {
    return isVi
      ? 'API ID này đang bị Telegram giới hạn do được chia sẻ công khai. Hãy tạo API ID riêng tại my.telegram.org.'
      : 'This API ID is rate-limited by Telegram because it was publicly shared. Create your own API ID at my.telegram.org.'
  }
  if (upper.includes('PHONE_NUMBER_INVALID')) {
    return isVi
      ? 'Số điện thoại không hợp lệ. Hãy kiểm tra mã quốc gia (VD: +84912345678).'
      : 'Invalid phone number. Please check the country code and digits (e.g. +84912345678).'
  }
  if (upper.includes('PHONE_NUMBER_BANNED')) {
    return isVi
      ? 'Số điện thoại này đang bị Telegram hạn chế đăng nhập.'
      : 'This phone number is banned by Telegram.'
  }
  if (upper.includes('PHONE_CODE_INVALID') || upper.includes('PHONE_CODE_EMPTY')) {
    return isVi
      ? 'Mã OTP không đúng. Vui lòng kiểm tra lại tin nhắn từ Telegram và nhập lại.'
      : 'Incorrect verification code. Please check your Telegram message and try again.'
  }
  if (upper.includes('PHONE_CODE_EXPIRED') || upper.includes('PHONE_HASH_EXPIRED')) {
    return isVi
      ? 'Mã OTP đã hết hạn. Vui lòng quay lại gửi mã mới hoặc đăng nhập bằng mã QR.'
      : 'The verification code has expired. Please request a new code or use QR sign-in.'
  }
  if (upper.includes('PASSWORD_HASH_INVALID')) {
    return isVi
      ? 'Mật khẩu xác minh 2 bước (2FA) không đúng. Vui lòng thử lại.'
      : 'Incorrect Two-Step Verification (2FA) password. Please try again.'
  }
  if (upper.includes('FLOOD_WAIT')) {
    const m = /FLOOD_WAIT[_\s]*(\d+)/i.exec(raw)
    const secs = m ? Number(m[1]) : null
    return isVi
      ? `Telegram tạm giới hạn thao tác${secs ? ` (${secs} giây)` : ''}. Hãy đợi một lát hoặc thử quét mã QR.`
      : `Telegram temporarily rate-limited this action${secs ? ` (${secs}s)` : ''}. Please wait or try QR sign-in.`
  }
  if (upper.includes('SIGN_UP_REQUIRED')) {
    return isVi
      ? 'Số điện thoại này chưa có tài khoản Telegram. Hãy đăng ký trên ứng dụng Telegram chính thức trước.'
      : 'This phone number does not have a Telegram account yet. Please sign up on the official Telegram app first.'
  }
  if (upper.includes('NETWORK_ERROR') || upper.includes('TIMED OUT') || upper.includes('ECONNREFUSED')) {
    return isVi
      ? 'Không thể kết nối tới máy chủ Telegram. Vui lòng kiểm tra lại kết nối mạng.'
      : 'Unable to reach Telegram servers. Please check your internet connection.'
  }
  return raw
}

export function AuthModal({
  open,
  lang,
  savedApiId,
  savedApiHashHint,
  onAuthenticated,
  onClose,
}: Props) {
  const isVi = lang === 'vi'

  // Wizard step state
  const [step, setStep] = useState<WizardStep>('credentials')
  const [tab, setTab] = useState<MethodTab>('qr')

  // Step 1: API Credentials
  const [editingCreds, setEditingCreds] = useState(false)
  const [apiId, setApiId] = useState('')
  const [apiHash, setApiHash] = useState('')
  const [showApiHash, setShowApiHash] = useState(true)
  const [showApiGuide, setShowApiGuide] = useState(false)
  const [verifiedApiId, setVerifiedApiId] = useState<number | null>(null)

  // Step 2: QR & Phone
  const [qrChallenge, setQrChallenge] = useState<QrChallenge | null>(null)
  const [qrNowSec, setQrNowSec] = useState(() => Math.floor(Date.now() / 1000))
  const [qrCopied, setQrCopied] = useState(false)
  const [countryCode, setCountryCode] = useState<string>(isVi ? '84' : '1')
  const [phoneInput, setPhoneInput] = useState('')

  // Step 3: OTP
  const [sentCode, setSentCode] = useState<SentCodeInfo | null>(null)
  const [otpDigits, setOtpDigits] = useState<string[]>(['', '', '', '', ''])
  const [resendAtMs, setResendAtMs] = useState(0)
  const [nowMs, setNowMs] = useState(() => Date.now())
  const [resending, setResending] = useState(false)
  const otpRefs = useRef<Array<HTMLInputElement | null>>([])

  // Step 4: 2FA Password
  const [password, setPassword] = useState('')
  const [showPassword, setShowPassword] = useState(false)
  const [passwordHint, setPasswordHint] = useState<string | null>(null)
  const [passwordOrigin, setPasswordOrigin] = useState<'qr' | 'otp'>('otp')

  // Step 5: Channel / Vault Setup
  const [authedAccount, setAuthedAccount] = useState<AccountSummary | null>(null)
  const [dialogs, setDialogs] = useState<TelegramDialogInfo[]>([])
  const [loadingDialogs, setLoadingDialogs] = useState(false)
  const [selectedVaultChoice, setSelectedVaultChoice] = useState<string>('create_channel')
  const [newChannelTitle, setNewChannelTitle] = useState('StreamVault Storage')

  // Shared UI state
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const qrInFlightRef = useRef(false)

  const hasSavedCreds = Boolean(savedApiId && savedApiHashHint)

  // Reset modal cleanly when opened
  useEffect(() => {
    if (!open) return
    setStep('credentials')
    setTab('qr')
    setEditingCreds(!hasSavedCreds)
    setApiId(savedApiId ? String(savedApiId) : '')
    setApiHash('')
    setShowApiGuide(false)
    setVerifiedApiId(null)
    setQrChallenge(null)
    setPhoneInput('')
    setSentCode(null)
    setOtpDigits(['', '', '', '', ''])
    setPassword('')
    setPasswordHint(null)
    setAuthedAccount(null)
    setDialogs([])
    setSelectedVaultChoice('create_channel')
    setError(null)
    setLoading(false)
  }, [open, hasSavedCreds, savedApiId])

  const enterChannelStep = useCallback(async (account: AccountSummary) => {
    setAuthedAccount(account)
    setStep('channel')
    setError(null)
    setLoadingDialogs(true)
    try {
      const list = await api.listDialogs()
      setDialogs(list)
      const existingSv = list.find(
        (d) =>
          d.kind === 'telegram_channel' &&
          (d.title.toLowerCase().includes('streamvault') || d.title.toLowerCase().includes('teledrive'))
      )
      if (existingSv) {
        setSelectedVaultChoice(`dialog:${existingSv.peer_id}`)
      } else {
        setSelectedVaultChoice('create_channel')
      }
    } catch {
      setDialogs([])
    } finally {
      setLoadingDialogs(false)
    }
  }, [])

  // QR auto-polling when on Step 2 + QR tab
  useEffect(() => {
    if (!open || step !== 'method' || tab !== 'qr') return

    let cancelled = false
    const pollOnce = async () => {
      if (cancelled || qrInFlightRef.current) return
      qrInFlightRef.current = true
      try {
        const res = await api.authQrPoll()
        if (cancelled) return
        if (res.status === 'pending') {
          setQrChallenge((prev) =>
            prev?.login_url === res.challenge.login_url && prev.expires_at === res.challenge.expires_at
              ? prev
              : res.challenge
          )
          setError(null)
        } else if (res.status === 'authorized') {
          void enterChannelStep(res.account)
        } else if (res.status === 'password_required') {
          setPasswordHint(res.hint ?? null)
          setPasswordOrigin('qr')
          setStep('password')
        }
      } catch (e) {
        if (!cancelled) {
          const msg = e instanceof Error ? e.message : String(e)
          setError(translateAuthError(msg, lang))
        }
      } finally {
        qrInFlightRef.current = false
      }
    }

    if (!qrChallenge) {
      void pollOnce()
    }
    const pollTimer = window.setInterval(() => void pollOnce(), 2500)
    const tickTimer = window.setInterval(() => setQrNowSec(Math.floor(Date.now() / 1000)), 1000)

    return () => {
      cancelled = true
      window.clearInterval(pollTimer)
      window.clearInterval(tickTimer)
    }
  }, [open, step, tab, qrChallenge, lang, enterChannelStep])

  // OTP resend countdown tick
  useEffect(() => {
    if (step !== 'otp' || resendAtMs <= Date.now()) return
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [step, resendAtMs])

  // Focus first OTP box on entering OTP step
  useEffect(() => {
    if (step === 'otp') {
      window.setTimeout(() => otpRefs.current[0]?.focus(), 80)
    }
  }, [step])

  if (!open) return null

  const cleanApiId = apiId.replace(/\D/g, '')
  const cleanApiHash = apiHash.trim()
  const apiHashValid = cleanApiHash.length === 32 && /^[0-9a-fA-F]{32}$/.test(cleanApiHash)
  const formattedPhone = formatPhoneE164(countryCode, phoneInput)
  const qrRemainingSec = qrChallenge ? Math.max(0, qrChallenge.expires_at - qrNowSec) : 0
  const resendRemainingSec = Math.max(0, Math.ceil((resendAtMs - nowMs) / 1000))

  const openExternal = async (url: string) => {
    try {
      await api.openExternalUrl(url)
    } catch {
      window.open(url, '_blank', 'noopener,noreferrer')
    }
  }

  // ---------- Step 1 Handler: Continue (Verify API ID + Hash live) ----------
  const handleContinueCredentials = async (useSaved = false) => {
    setError(null)
    if (!useSaved) {
      const parsedId = Number(cleanApiId)
      if (!Number.isInteger(parsedId) || parsedId <= 0) {
        setError(
          isVi
            ? 'Vui lòng nhập API ID hợp lệ (chỉ gồm các chữ số lấy từ my.telegram.org).'
            : 'Please enter a valid numeric API ID from my.telegram.org.'
        )
        return
      }
      if (!apiHashValid) {
        setError(
          isVi
            ? `API Hash phải gồm đúng 32 ký tự hex (hiện tại: ${cleanApiHash.length}/32).`
            : `API Hash must be exactly 32 hexadecimal characters (currently ${cleanApiHash.length}/32).`
        )
        return
      }
    }

    setLoading(true)
    try {
      const res = useSaved
        ? await api.authVerifyCredentials()
        : await api.authVerifyCredentials(Number(cleanApiId), cleanApiHash)

      setVerifiedApiId(res.api_id)
      if (res.status === 'authorized') {
        await enterChannelStep(res.account)
      } else if (res.status === 'password_required') {
        setPasswordHint(res.hint ?? null)
        setPasswordOrigin('qr')
        setStep('password')
      } else {
        setQrChallenge(res.initial_qr)
        setQrNowSec(Math.floor(Date.now() / 1000))
        setStep('method')
      }
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e)
      if (useSaved && msg.toUpperCase().includes('API_ID_INVALID')) {
        setEditingCreds(true)
      }
      setError(translateAuthError(msg, lang))
    } finally {
      setLoading(false)
    }
  }

  // ---------- Step 2 Handler: Send Phone OTP ----------
  const handleSendPhone = async (e: React.FormEvent) => {
    e.preventDefault()
    setError(null)
    if (!formattedPhone || formattedPhone.length < 8) {
      setError(
        isVi
          ? 'Vui lòng nhập số điện thoại đầy đủ (VD: 0912345678 hoặc +84912345678).'
          : 'Please enter a valid full phone number (e.g. +84912345678).'
      )
      return
    }
    setLoading(true)
    try {
      const res = await api.authSendCode(formattedPhone)
      if (res.status === 'authorized') {
        await enterChannelStep(res.account)
      } else if (res.status === 'password_required') {
        setPasswordHint(res.hint ?? null)
        setPasswordOrigin('otp')
        setStep('password')
      } else {
        const info = res.sent_code
        setSentCode(info)
        const len = Math.max(4, Math.min(8, info.code_length || 5))
        setOtpDigits(Array.from({ length: len }, () => ''))
        setResendAtMs(Date.now() + (info.timeout_seconds || 60) * 1000)
        setNowMs(Date.now())
        setStep('otp')
      }
    } catch (e) {
      setError(translateAuthError(e instanceof Error ? e.message : String(e), lang))
    } finally {
      setLoading(false)
    }
  }

  // ---------- Step 3 Handlers: Verify / Resend OTP ----------
  const submitOtpString = async (codeStr: string) => {
    if (loading) return
    setError(null)
    setLoading(true)
    try {
      const res = await api.authVerifyCode(codeStr)
      if (res.status === 'authorized' && res.account) {
        await enterChannelStep(res.account)
      } else if (res.status === 'password_required') {
        setPasswordHint(res.hint ?? null)
        setPasswordOrigin('otp')
        setStep('password')
      }
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e)
      setError(translateAuthError(msg, lang))
      if (msg.toUpperCase().includes('PHONE_CODE_INVALID')) {
        setOtpDigits((prev) => prev.map(() => ''))
        window.setTimeout(() => otpRefs.current[0]?.focus(), 40)
      } else if (
        msg.toUpperCase().includes('PHONE_CODE_EXPIRED') ||
        msg.toUpperCase().includes('PHONE_HASH_EXPIRED')
      ) {
        setStep('method')
        setTab('phone')
      }
    } finally {
      setLoading(false)
    }
  }

  const handleOtpChange = (idx: number, raw: string) => {
    const digits = raw.replace(/\D/g, '')
    setError(null)
    if (!digits) {
      setOtpDigits((prev) => {
        const next = [...prev]
        next[idx] = ''
        return next
      })
      return
    }
    const next = [...otpDigits]
    for (let i = 0; i < digits.length && idx + i < next.length; i++) {
      next[idx + i] = digits[i]
    }
    setOtpDigits(next)
    const nextFocus = Math.min(idx + digits.length, next.length - 1)
    otpRefs.current[nextFocus]?.focus()
    if (next.every((d) => d.length === 1)) {
      void submitOtpString(next.join(''))
    }
  }

  const handleOtpKeyDown = (idx: number, e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Backspace' && !otpDigits[idx] && idx > 0) {
      otpRefs.current[idx - 1]?.focus()
    } else if (e.key === 'ArrowLeft' && idx > 0) {
      otpRefs.current[idx - 1]?.focus()
    } else if (e.key === 'ArrowRight' && idx < otpDigits.length - 1) {
      otpRefs.current[idx + 1]?.focus()
    }
  }

  const handleOtpPaste = (e: React.ClipboardEvent<HTMLInputElement>) => {
    e.preventDefault()
    const pasted = e.clipboardData.getData('text').replace(/\D/g, '').slice(0, otpDigits.length)
    if (!pasted) return
    const next = otpDigits.map((_, i) => pasted[i] ?? '')
    setOtpDigits(next)
    otpRefs.current[Math.min(pasted.length, next.length - 1)]?.focus()
    if (pasted.length === next.length) {
      void submitOtpString(pasted)
    }
  }

  const handleResendOtp = async () => {
    if (resending || resendRemainingSec > 0) return
    setResending(true)
    setError(null)
    try {
      const res = await api.authResendCode()
      if (res.status === 'authorized') {
        await enterChannelStep(res.account)
      } else if (res.status === 'code_sent') {
        setSentCode(res.sent_code)
        setResendAtMs(Date.now() + (res.sent_code.timeout_seconds || 60) * 1000)
        setNowMs(Date.now())
      }
    } catch (e) {
      setError(translateAuthError(e instanceof Error ? e.message : String(e), lang))
    } finally {
      setResending(false)
    }
  }

  // ---------- Step 4 Handler: Verify 2FA Password ----------
  const handleVerifyPassword = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!password || loading) return
    setError(null)
    setLoading(true)
    try {
      const res = await api.authVerifyPassword(password)
      await enterChannelStep(res.account)
    } catch (e) {
      setError(translateAuthError(e instanceof Error ? e.message : String(e), lang))
    } finally {
      setLoading(false)
    }
  }

  // ---------- Step 5 Handler: Confirm Storage Vault ----------
  const handleFinishVaultSetup = async () => {
    if (!authedAccount || loading) return
    setError(null)
    setLoading(true)
    try {
      let chosenVault: Vault | undefined
      if (selectedVaultChoice === 'create_channel') {
        const title = newChannelTitle.trim() || 'StreamVault Storage'
        chosenVault = await api.createChannelVault(
          title,
          'Dedicated private Telegram storage vault created by StreamVault'
        )
      } else if (selectedVaultChoice.startsWith('dialog:')) {
        const peerId = Number(selectedVaultChoice.slice('dialog:'.length))
        const dlg = dialogs.find((d) => d.peer_id === peerId)
        if (dlg) {
          chosenVault = await api.attachVault({
            name: dlg.title,
            kind: dlg.kind,
            peer_id: dlg.peer_id,
            access_hash: dlg.access_hash,
          })
        }
      }
      onAuthenticated(authedAccount, chosenVault)
      onClose()
    } catch (e) {
      setError(translateAuthError(e instanceof Error ? e.message : String(e), lang))
    } finally {
      setLoading(false)
    }
  }

  const stepIndex =
    step === 'credentials'
      ? 0
      : step === 'method'
        ? 1
        : step === 'otp' || step === 'password'
          ? 2
          : 3

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
      <div className="w-full max-w-[430px] overflow-hidden rounded-[28px] border border-border bg-surface shadow-2xl">
        {/* Top bar */}
        <div className="flex items-center justify-between px-6 pt-5 pb-2">
          <span className="text-[11px] font-medium text-muted-foreground">
            {isVi ? `Bước ${stepIndex + 1} / 4` : `Step ${stepIndex + 1} of 4`}
          </span>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close"
            className="rounded-full p-1.5 text-muted-foreground transition hover:bg-hover hover:text-foreground"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="max-h-[82vh] overflow-y-auto px-6 pb-6 pt-1">
          {/* Shared Error Banner */}
          {error && (
            <div className="mb-4 flex items-start gap-2.5 rounded-2xl border border-destructive/25 bg-destructive/10 px-3.5 py-3 text-xs leading-relaxed text-destructive">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          {/* ==================== STEP 1: API CREDENTIALS (Mahmud0808/TeleDrive CredentialsStep) ==================== */}
          {step === 'credentials' && (
            <div className="space-y-4">
              <div className="flex flex-col items-center text-center">
                <div className="mb-3 flex h-12 w-12 items-center justify-center rounded-full bg-primary/15 text-primary">
                  <KeyRound className="h-5 w-5" />
                </div>
                <h2 className="text-lg font-semibold text-foreground">
                  {isVi ? 'Kết nối API Telegram' : 'Telegram API Access'}
                </h2>
                <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
                  {isVi
                    ? 'Thiết lập một lần bằng API ID và API Hash chính chủ từ my.telegram.org. Dữ liệu chỉ lưu cục bộ trên máy bạn.'
                    : 'One-time setup using your own API ID & API Hash from my.telegram.org. Stored locally on your PC only.'}
                </p>

                <button
                  type="button"
                  onClick={() => setShowApiGuide((v) => !v)}
                  className="mt-3 inline-flex items-center gap-1.5 rounded-full bg-secondary px-3.5 py-1.5 text-xs font-medium text-primary transition hover:bg-hover"
                >
                  <HelpCircle className="h-3.5 w-3.5" />
                  <span>
                    {showApiGuide
                      ? isVi
                        ? 'Ẩn hướng dẫn'
                        : 'Hide guide'
                      : isVi
                        ? 'Lấy mã này ở đâu?'
                        : 'Where do I get these?'}
                  </span>
                </button>
              </div>

              {/* Inline ApiGuideDialog */}
              {showApiGuide && (
                <div className="space-y-2.5 rounded-2xl border border-border bg-card p-3.5 text-xs">
                  <div className="flex items-start gap-2.5">
                    <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-primary/15 text-[11px] font-semibold text-primary">
                      1
                    </span>
                    <div className="space-y-1.5">
                      <p className="text-foreground">
                        {isVi
                          ? 'Truy cập trang nhà phát triển Telegram và đăng nhập bằng số điện thoại của bạn:'
                          : 'Open the official Telegram developer portal and sign in with your phone number:'}
                      </p>
                      <button
                        type="button"
                        onClick={() => void openExternal('https://my.telegram.org')}
                        className="inline-flex items-center gap-1.5 rounded-full bg-primary/15 px-3 py-1 font-medium text-primary hover:bg-primary/25"
                      >
                        <span>my.telegram.org</span>
                        <ExternalLink className="h-3 w-3" />
                      </button>
                    </div>
                  </div>
                  <div className="flex items-start gap-2.5">
                    <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-primary/15 text-[11px] font-semibold text-primary">
                      2
                    </span>
                    <p className="text-muted-foreground">
                      {isVi ? (
                        <>
                          Chọn mục <strong className="text-foreground">API development tools</strong>{' '}
                          (nếu chưa có ứng dụng, đặt tên bất kỳ rồi nhấn Create).
                        </>
                      ) : (
                        <>
                          Choose <strong className="text-foreground">API development tools</strong>{' '}
                          (if first time, enter any app title & short name and create).
                        </>
                      )}
                    </p>
                  </div>
                  <div className="flex items-start gap-2.5">
                    <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-primary/15 text-[11px] font-semibold text-primary">
                      3
                    </span>
                    <p className="text-muted-foreground">
                      {isVi ? (
                        <>
                          Copy chính xác <strong className="text-foreground">App api_id</strong> (dãy
                          số nguyên, thường 7–8 chữ số) và{' '}
                          <strong className="text-foreground">App api_hash</strong> (đúng 32 ký tự).
                        </>
                      ) : (
                        <>
                          Copy your exact <strong className="text-foreground">App api_id</strong>{' '}
                          (usually 7–8 digits) and{' '}
                          <strong className="text-foreground">App api_hash</strong> (32 hex chars).
                        </>
                      )}
                    </p>
                  </div>
                </div>
              )}

              {/* Saved Credentials Shortcut */}
              {hasSavedCreds && !editingCreds ? (
                <div className="space-y-3 pt-1">
                  <div className="rounded-2xl border border-border bg-card p-4">
                    <div className="flex items-center justify-between text-xs">
                      <span className="text-muted-foreground">API ID</span>
                      <span className="font-mono font-medium text-foreground">{savedApiId}</span>
                    </div>
                    <div className="mt-2 flex items-center justify-between text-xs">
                      <span className="text-muted-foreground">API Hash</span>
                      <span className="font-mono text-muted-foreground">{savedApiHashHint}</span>
                    </div>
                  </div>

                  <button
                    type="button"
                    disabled={loading}
                    onClick={() => void handleContinueCredentials(true)}
                    className="flex h-11 w-full items-center justify-center gap-2 rounded-full bg-primary text-sm font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-50"
                  >
                    {loading && <Loader2 className="h-4 w-4 animate-spin" />}
                    <span>
                      {loading
                        ? isVi
                          ? 'Đang xác thực với Telegram...'
                          : 'Verifying with Telegram...'
                        : isVi
                          ? 'Tiếp tục với API đã lưu'
                          : 'Continue with saved API'}
                    </span>
                  </button>

                  <button
                    type="button"
                    disabled={loading}
                    onClick={() => {
                      setEditingCreds(true)
                      setError(null)
                    }}
                    className="w-full rounded-full py-2 text-xs font-medium text-primary hover:bg-hover"
                  >
                    {isVi ? 'Nhập API ID / API Hash khác' : 'Use a different API ID / Hash'}
                  </button>
                </div>
              ) : (
                <form
                  onSubmit={(e) => {
                    e.preventDefault()
                    void handleContinueCredentials(false)
                  }}
                  className="space-y-3.5 pt-1"
                >
                  <div>
                    <div className="mb-1.5 flex items-center justify-between">
                      <label htmlFor="sv-api-id" className="text-xs font-medium text-foreground">
                        App api_id
                      </label>
                      {cleanApiId.length > 0 && (
                        <span className="text-[11px] text-muted-foreground">
                          {cleanApiId.length} {isVi ? 'chữ số' : 'digits'}
                        </span>
                      )}
                    </div>
                    <input
                      id="sv-api-id"
                      type="text"
                      inputMode="numeric"
                      autoComplete="off"
                      spellCheck={false}
                      value={apiId}
                      onChange={(e) => {
                        setApiId(e.target.value.replace(/\D/g, ''))
                        setError(null)
                      }}
                      placeholder={isVi ? 'VD: 28471920' : 'e.g. 28471920'}
                      disabled={loading}
                      className="h-11 w-full rounded-xl border border-border bg-card px-3.5 font-mono text-sm text-foreground placeholder:text-muted-foreground/50 focus:border-primary focus:outline-none"
                    />
                  </div>

                  <div>
                    <div className="mb-1.5 flex items-center justify-between">
                      <label htmlFor="sv-api-hash" className="text-xs font-medium text-foreground">
                        App api_hash
                      </label>
                      <span
                        className={`font-mono text-[11px] ${
                          apiHashValid
                            ? 'text-emerald-500'
                            : cleanApiHash.length > 0
                              ? 'text-amber-500'
                              : 'text-muted-foreground'
                        }`}
                      >
                        {cleanApiHash.length}/32 hex
                      </span>
                    </div>
                    <div className="relative">
                      <input
                        id="sv-api-hash"
                        type={showApiHash ? 'text' : 'password'}
                        autoComplete="off"
                        spellCheck={false}
                        value={apiHash}
                        onChange={(e) => {
                          setApiHash(e.target.value.replace(/\s+/g, ''))
                          setError(null)
                        }}
                        placeholder="0123456789abcdef0123456789abcdef"
                        disabled={loading}
                        className="h-11 w-full rounded-xl border border-border bg-card pl-3.5 pr-10 font-mono text-xs text-foreground placeholder:text-muted-foreground/50 focus:border-primary focus:outline-none"
                      />
                      <button
                        type="button"
                        tabIndex={-1}
                        onClick={() => setShowApiHash((v) => !v)}
                        title={showApiHash ? 'Hide' : 'Show'}
                        className="absolute right-2.5 top-1/2 -translate-y-1/2 rounded-lg p-1 text-muted-foreground hover:text-foreground"
                      >
                        {showApiHash ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
                      </button>
                    </div>
                  </div>

                  <button
                    type="submit"
                    disabled={loading || !cleanApiId || !cleanApiHash}
                    className="flex h-11 w-full items-center justify-center gap-2 rounded-full bg-primary text-sm font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-45"
                  >
                    {loading && <Loader2 className="h-4 w-4 animate-spin" />}
                    <span>
                      {loading
                        ? isVi
                          ? 'Đang xác thực với Telegram...'
                          : 'Verifying with Telegram...'
                        : isVi
                          ? 'Tiếp tục'
                          : 'Continue'}
                    </span>
                  </button>

                  {hasSavedCreds && (
                    <button
                      type="button"
                      disabled={loading}
                      onClick={() => {
                        setEditingCreds(false)
                        setError(null)
                      }}
                      className="w-full rounded-full py-1.5 text-xs text-muted-foreground hover:bg-hover hover:text-foreground"
                    >
                      {isVi ? 'Quay lại API đã lưu' : 'Back to saved API'}
                    </button>
                  )}
                </form>
              )}
            </div>
          )}

          {/* ==================== STEP 2: SIGN IN METHOD (QR OR PHONE) ==================== */}
          {step === 'method' && (
            <div className="space-y-4">
              {/* Segmented Method Toggle (senapati484/teledrive style) */}
              <div className="grid grid-cols-2 rounded-full bg-secondary p-1">
                <button
                  type="button"
                  onClick={() => {
                    setTab('qr')
                    setError(null)
                  }}
                  className={`flex items-center justify-center gap-1.5 rounded-full py-2 text-xs font-medium transition ${
                    tab === 'qr'
                      ? 'bg-surface text-foreground shadow-sm'
                      : 'text-muted-foreground hover:text-foreground'
                  }`}
                >
                  <QrCode className="h-3.5 w-3.5" />
                  <span>{isVi ? 'Quét mã QR' : 'QR Code'}</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setTab('phone')
                    setError(null)
                  }}
                  className={`flex items-center justify-center gap-1.5 rounded-full py-2 text-xs font-medium transition ${
                    tab === 'phone'
                      ? 'bg-surface text-foreground shadow-sm'
                      : 'text-muted-foreground hover:text-foreground'
                  }`}
                >
                  <Phone className="h-3.5 w-3.5" />
                  <span>{isVi ? 'Số điện thoại' : 'Phone Number'}</span>
                </button>
              </div>

              {tab === 'qr' ? (
                <div className="space-y-3.5 text-center">
                  <div>
                    <h2 className="text-base font-semibold text-foreground">
                      {isVi ? 'Đăng nhập bằng mã QR' : 'Sign in with QR Code'}
                    </h2>
                    <p className="mt-0.5 text-xs text-muted-foreground">
                      {isVi
                        ? 'Nhanh nhất và không cần chờ tin nhắn SMS'
                        : 'Fastest sign-in without waiting for SMS'}
                    </p>
                  </div>

                  {/* White QR Surface */}
                  <div className="flex justify-center">
                    <div className="rounded-2xl border border-border bg-white p-3 shadow-sm">
                      {qrChallenge ? (
                        <div
                          className="h-[192px] w-[192px] [&>svg]:h-full [&>svg]:w-full"
                          dangerouslySetInnerHTML={{ __html: qrChallenge.svg }}
                        />
                      ) : (
                        <div className="flex h-[192px] w-[192px] flex-col items-center justify-center gap-2 text-slate-500">
                          <Loader2 className="h-6 w-6 animate-spin text-[#0B57D0]" />
                          <span className="text-xs">
                            {isVi ? 'Đang tạo mã QR...' : 'Generating QR...'}
                          </span>
                        </div>
                      )}
                    </div>
                  </div>

                  {/* Live status & countdown */}
                  <div className="flex items-center justify-center gap-2 text-xs text-muted-foreground">
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-primary" />
                    <span>
                      {isVi ? 'Đang chờ xác nhận từ Telegram' : 'Waiting for Telegram confirmation'}
                      {qrRemainingSec > 0 ? ` (${qrRemainingSec}s)` : ''}
                    </span>
                    <button
                      type="button"
                      onClick={() => setQrChallenge(null)}
                      title={isVi ? 'Làm mới mã QR' : 'Refresh QR'}
                      className="rounded-full p-1 text-muted-foreground hover:bg-hover hover:text-foreground"
                    >
                      <RefreshCw className="h-3.5 w-3.5" />
                    </button>
                  </div>

                  {/* 3 Numbered Instructions (Mahmud0808/TeleDrive QrStep style) */}
                  <div className="space-y-1.5 rounded-2xl bg-card px-4 py-3 text-left text-xs text-muted-foreground">
                    <div className="flex items-center gap-2">
                      <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-primary/15 text-[10px] font-semibold text-primary">
                        1
                      </span>
                      <span>
                        {isVi ? 'Mở Telegram trên điện thoại' : 'Open Telegram on your phone'}
                      </span>
                    </div>
                    <div className="flex items-center gap-2">
                      <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-primary/15 text-[10px] font-semibold text-primary">
                        2
                      </span>
                      <span>
                        {isVi
                          ? 'Vào Cài đặt → Thiết bị → Liên kết thiết bị máy tính'
                          : 'Go to Settings → Devices → Link Desktop Device'}
                      </span>
                    </div>
                    <div className="flex items-center gap-2">
                      <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-primary/15 text-[10px] font-semibold text-primary">
                        3
                      </span>
                      <span>
                        {isVi
                          ? 'Hướng camera quét mã QR phía trên'
                          : 'Point your phone at this QR code to confirm'}
                      </span>
                    </div>
                  </div>

                  {/* 1-Tap Open in Telegram Desktop + Copy Link */}
                  {qrChallenge?.login_url && (
                    <div className="space-y-2 pt-0.5">
                      <button
                        type="button"
                        onClick={() => void openExternal(qrChallenge.login_url)}
                        className="flex h-10 w-full items-center justify-center gap-2 rounded-full bg-primary text-xs font-medium text-primary-foreground transition hover:opacity-90"
                      >
                        <Send className="h-3.5 w-3.5" />
                        <span>
                          {isVi ? 'Mở bằng Telegram trên máy này' : 'Open in Telegram on this PC'}
                        </span>
                        <ExternalLink className="h-3 w-3 opacity-80" />
                      </button>

                      <button
                        type="button"
                        onClick={() => {
                          void navigator.clipboard.writeText(qrChallenge.login_url)
                          setQrCopied(true)
                          window.setTimeout(() => setQrCopied(false), 1800)
                        }}
                        className="inline-flex items-center gap-1.5 text-[11px] text-muted-foreground hover:text-foreground"
                      >
                        {qrCopied ? (
                          <>
                            <Check className="h-3 w-3 text-emerald-500" />
                            <span>{isVi ? 'Đã sao chép liên kết' : 'Link copied'}</span>
                          </>
                        ) : (
                          <>
                            <Copy className="h-3 w-3" />
                            <span>{isVi ? 'Sao chép liên kết đăng nhập' : 'Copy login link'}</span>
                          </>
                        )}
                      </button>
                    </div>
                  )}
                </div>
              ) : (
                <form onSubmit={(e) => void handleSendPhone(e)} className="space-y-4">
                  <div className="text-center">
                    <h2 className="text-base font-semibold text-foreground">
                      {isVi ? 'Đăng nhập bằng số điện thoại' : 'Sign in with Phone Number'}
                    </h2>
                    <p className="mt-0.5 text-xs text-muted-foreground">
                      {isVi
                        ? 'Telegram sẽ gửi mã xác nhận về ứng dụng Telegram hoặc SMS của bạn'
                        : 'Telegram will send a verification code to your Telegram app or SMS'}
                    </p>
                  </div>

                  <div className="space-y-2.5">
                    <div className="grid grid-cols-[120px_1fr] gap-2">
                      <select
                        value={countryCode}
                        onChange={(e) => setCountryCode(e.target.value)}
                        disabled={loading}
                        className="h-11 rounded-xl border border-border bg-card px-2.5 text-xs text-foreground focus:border-primary focus:outline-none"
                      >
                        {COUNTRIES.map((c) => (
                          <option key={c.label} value={c.code}>
                            {c.label}
                          </option>
                        ))}
                      </select>
                      <input
                        type="tel"
                        inputMode="tel"
                        autoFocus
                        value={phoneInput}
                        onChange={(e) => {
                          setPhoneInput(e.target.value)
                          setError(null)
                        }}
                        placeholder={countryCode === '84' ? '0912 345 678' : '+84912345678'}
                        disabled={loading}
                        className="h-11 w-full rounded-xl border border-border bg-card px-3.5 font-mono text-sm text-foreground placeholder:text-muted-foreground/50 focus:border-primary focus:outline-none"
                      />
                    </div>

                    {formattedPhone.length >= 6 && (
                      <div className="flex items-center gap-1.5 px-1 text-xs text-primary">
                        <Smartphone className="h-3.5 w-3.5 shrink-0" />
                        <span>{isVi ? 'Gửi mã tới:' : 'Code will be sent to:'}</span>
                        <span className="font-mono font-semibold">{formattedPhone}</span>
                      </div>
                    )}
                  </div>

                  <button
                    type="submit"
                    disabled={loading || formattedPhone.length < 8}
                    className="flex h-11 w-full items-center justify-center gap-2 rounded-full bg-primary text-sm font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-45"
                  >
                    {loading && <Loader2 className="h-4 w-4 animate-spin" />}
                    <span>
                      {loading
                        ? isVi
                          ? 'Đang gửi mã...'
                          : 'Sending code...'
                        : isVi
                          ? 'Tiếp tục'
                          : 'Continue'}
                    </span>
                  </button>
                </form>
              )}

              {/* Back to API credentials */}
              <div className="flex items-center justify-between border-t border-border pt-3 text-[11px]">
                <button
                  type="button"
                  onClick={() => {
                    setStep('credentials')
                    setEditingCreds(true)
                    setError(null)
                  }}
                  className="inline-flex items-center gap-1 font-medium text-primary hover:underline"
                >
                  <ArrowLeft className="h-3 w-3" />
                  <span>{isVi ? 'Đổi API ID / Hash' : 'Change API ID / Hash'}</span>
                </button>
                {verifiedApiId && (
                  <span className="font-mono text-muted-foreground">API #{verifiedApiId}</span>
                )}
              </div>
            </div>
          )}

          {/* ==================== STEP 3: OTP VERIFICATION (senapati484/teledrive OtpBox style) ==================== */}
          {step === 'otp' && (
            <form
              onSubmit={(e) => {
                e.preventDefault()
                const code = otpDigits.join('')
                if (code.length === otpDigits.length) void submitOtpString(code)
              }}
              className="space-y-4"
            >
              <div className="flex flex-col items-center text-center">
                <div className="mb-2.5 flex h-11 w-11 items-center justify-center rounded-full bg-primary/15 text-primary">
                  <MessageSquare className="h-5 w-5" />
                </div>
                <h2 className="text-base font-semibold text-foreground">
                  {isVi ? 'Nhập mã xác nhận' : 'Enter Verification Code'}
                </h2>
                <p className="mt-1 text-xs text-muted-foreground">
                  {isVi ? 'Mã đã gửi cho số ' : 'Code sent for '}
                  <span className="font-mono font-medium text-foreground">
                    {maskPhoneDisplay(sentCode?.phone || formattedPhone)}
                  </span>
                </p>
              </div>

              {/* Delivery method card */}
              {sentCode?.delivery === 'app' ? (
                <div className="space-y-2 rounded-2xl border border-primary/20 bg-primary/10 p-3 text-xs">
                  <div className="flex items-start gap-2">
                    <Send className="mt-0.5 h-4 w-4 shrink-0 text-primary" />
                    <div>
                      <p className="font-medium text-foreground">
                        {isVi ? 'Đã gửi qua ứng dụng Telegram' : 'Sent via Telegram App'}
                      </p>
                      <p className="mt-0.5 text-[11px] text-muted-foreground">
                        {isVi
                          ? 'Mở khung chat chính thức "Telegram" trên điện thoại hoặc máy tính để lấy mã.'
                          : 'Check the official "Telegram" chat on any signed-in device.'}
                      </p>
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => void openExternal('tg://resolve?domain=telegram')}
                    className="flex w-full items-center justify-center gap-1.5 rounded-xl bg-surface py-1.5 text-xs font-medium text-primary hover:bg-hover"
                  >
                    <span>{isVi ? 'Mở Telegram' : 'Open Telegram'}</span>
                    <ExternalLink className="h-3 w-3" />
                  </button>
                </div>
              ) : (
                <div className="rounded-2xl bg-card px-3.5 py-2.5 text-center text-xs text-muted-foreground">
                  {sentCode?.delivery === 'email'
                    ? isVi
                      ? `Kiểm tra hộp thư ${sentCode.email_pattern || 'email của bạn'}`
                      : `Check your email ${sentCode.email_pattern || ''}`
                    : sentCode?.delivery === 'call'
                      ? isVi
                        ? 'Telegram đang thực hiện cuộc gọi xác nhận tới số của bạn'
                        : 'Telegram is calling your phone with the code'
                      : isVi
                        ? 'Kiểm tra tin nhắn SMS trên điện thoại của bạn'
                        : 'Check your SMS messages for the code'}
                </div>
              )}

              {/* Individual OTP Digit Boxes */}
              <div className="flex justify-center gap-2">
                {otpDigits.map((digit, idx) => (
                  <input
                    key={idx}
                    ref={(el) => {
                      otpRefs.current[idx] = el
                    }}
                    type="text"
                    inputMode="numeric"
                    maxLength={1}
                    value={digit}
                    disabled={loading}
                    onChange={(e) => handleOtpChange(idx, e.target.value)}
                    onKeyDown={(e) => handleOtpKeyDown(idx, e)}
                    onPaste={handleOtpPaste}
                    className={`h-12 w-11 rounded-xl border bg-card text-center font-mono text-xl font-semibold text-foreground outline-none transition focus:border-primary ${
                      digit ? 'border-primary/60' : 'border-border'
                    }`}
                  />
                ))}
              </div>

              {/* Resend footer */}
              <div className="flex items-center justify-between px-1 text-xs">
                {resendRemainingSec > 0 ? (
                  <span className="inline-flex items-center gap-1 text-muted-foreground">
                    <Clock className="h-3.5 w-3.5" />
                    {isVi
                      ? `Gửi lại mã sau ${resendRemainingSec}s`
                      : `Resend in ${resendRemainingSec}s`}
                  </span>
                ) : (
                  <button
                    type="button"
                    disabled={resending || loading}
                    onClick={() => void handleResendOtp()}
                    className="inline-flex items-center gap-1 font-medium text-primary hover:underline disabled:opacity-50"
                  >
                    {resending && <Loader2 className="h-3 w-3 animate-spin" />}
                    <span>{isVi ? 'Gửi lại mã' : 'Resend code'}</span>
                  </button>
                )}

                <button
                  type="button"
                  onClick={() => {
                    setStep('method')
                    setTab('qr')
                    setError(null)
                  }}
                  className="inline-flex items-center gap-1 font-medium text-primary hover:underline"
                >
                  <QrCode className="h-3.5 w-3.5" />
                  <span>{isVi ? 'Quét mã QR' : 'Use QR'}</span>
                </button>
              </div>

              <div className="space-y-1.5 pt-1">
                <button
                  type="submit"
                  disabled={loading || otpDigits.some((d) => !d)}
                  className="flex h-11 w-full items-center justify-center gap-2 rounded-full bg-primary text-sm font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-45"
                >
                  {loading && <Loader2 className="h-4 w-4 animate-spin" />}
                  <span>{isVi ? 'Xác nhận' : 'Verify'}</span>
                </button>

                <button
                  type="button"
                  disabled={loading}
                  onClick={() => {
                    setStep('method')
                    setTab('phone')
                    setError(null)
                  }}
                  className="flex h-9 w-full items-center justify-center gap-1.5 rounded-full text-xs font-medium text-primary hover:bg-hover"
                >
                  <ArrowLeft className="h-3.5 w-3.5" />
                  <span>{isVi ? 'Đổi số điện thoại' : 'Use a different number'}</span>
                </button>
              </div>
            </form>
          )}

          {/* ==================== STEP 4: 2FA CLOUD PASSWORD ==================== */}
          {step === 'password' && (
            <form onSubmit={(e) => void handleVerifyPassword(e)} className="space-y-4">
              <div className="flex flex-col items-center text-center">
                <div className="mb-2.5 flex h-11 w-11 items-center justify-center rounded-full bg-amber-500/15 text-amber-500">
                  <Lock className="h-5 w-5" />
                </div>
                <h2 className="text-base font-semibold text-foreground">
                  {isVi ? 'Xác minh 2 bước (2FA)' : 'Two-Step Verification'}
                </h2>
                <p className="mt-1 text-xs text-muted-foreground">
                  {passwordHint
                    ? isVi
                      ? `Nhập mật khẩu Cloud Telegram của bạn. Gợi ý: ${passwordHint}`
                      : `Enter your Telegram cloud password. Hint: ${passwordHint}`
                    : isVi
                      ? 'Tài khoản của bạn bật bảo mật 2 lớp. Vui lòng nhập mật khẩu Telegram.'
                      : 'Your account is protected by a Telegram cloud password.'}
                </p>
              </div>

              <div className="relative">
                <input
                  type={showPassword ? 'text' : 'password'}
                  autoFocus
                  value={password}
                  onChange={(e) => {
                    setPassword(e.target.value)
                    setError(null)
                  }}
                  placeholder={isVi ? 'Nhập mật khẩu 2FA...' : 'Enter cloud password...'}
                  disabled={loading}
                  className="h-11 w-full rounded-xl border border-border bg-card pl-3.5 pr-10 text-sm text-foreground placeholder:text-muted-foreground/50 focus:border-primary focus:outline-none"
                />
                <button
                  type="button"
                  tabIndex={-1}
                  onClick={() => setShowPassword((v) => !v)}
                  className="absolute right-2.5 top-1/2 -translate-y-1/2 rounded-lg p-1 text-muted-foreground hover:text-foreground"
                >
                  {showPassword ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
                </button>
              </div>

              <div className="space-y-1.5 pt-1">
                <button
                  type="submit"
                  disabled={loading || !password}
                  className="flex h-11 w-full items-center justify-center gap-2 rounded-full bg-primary text-sm font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-45"
                >
                  {loading && <Loader2 className="h-4 w-4 animate-spin" />}
                  <span>{isVi ? 'Đăng nhập' : 'Sign in'}</span>
                </button>

                <button
                  type="button"
                  disabled={loading}
                  onClick={() => {
                    setStep(passwordOrigin === 'otp' ? 'otp' : 'method')
                    setPassword('')
                    setError(null)
                  }}
                  className="flex h-9 w-full items-center justify-center gap-1.5 rounded-full text-xs font-medium text-primary hover:bg-hover"
                >
                  <ArrowLeft className="h-3.5 w-3.5" />
                  <span>{isVi ? 'Quay lại' : 'Back'}</span>
                </button>
              </div>
            </form>
          )}

          {/* ==================== STEP 5: CHOOSE / CREATE STORAGE VAULT (Mahmud0808/TeleDrive ChannelSelectStep) ==================== */}
          {step === 'channel' && authedAccount && (
            <div className="space-y-4">
              <div className="flex flex-col items-center text-center">
                <div className="mb-2.5 flex h-11 w-11 items-center justify-center rounded-full bg-emerald-500/15 text-emerald-500">
                  <Cloud className="h-5 w-5" />
                </div>
                <h2 className="text-base font-semibold text-foreground">
                  {isVi
                    ? `Xin chào, ${authedAccount.first_name}!`
                    : `Welcome, ${authedAccount.first_name}!`}
                </h2>
                <p className="mt-1 text-xs text-muted-foreground">
                  {isVi
                    ? 'Chọn nơi lưu trữ các bản sao lưu ZIP64 và tệp trên Telegram của bạn'
                    : 'Choose where your Telegram files & ZIP64 backups will be stored'}
                </p>
              </div>

              <div className="max-h-60 space-y-2 overflow-y-auto pr-1">
                {/* Option 1: Create Dedicated Private Channel */}
                <label
                  className={`block cursor-pointer rounded-2xl border p-3 transition ${
                    selectedVaultChoice === 'create_channel'
                      ? 'border-primary bg-primary/10'
                      : 'border-border bg-card hover:bg-hover'
                  }`}
                >
                  <div className="flex items-start gap-2.5">
                    <input
                      type="radio"
                      name="vault_choice"
                      checked={selectedVaultChoice === 'create_channel'}
                      onChange={() => setSelectedVaultChoice('create_channel')}
                      className="mt-1 accent-[var(--primary)]"
                    />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5 text-xs font-medium text-foreground">
                        <Plus className="h-3.5 w-3.5 text-primary" />
                        <span>
                          {isVi
                            ? 'Tạo kênh riêng tư mới (Khuyên dùng)'
                            : 'Create private storage channel (Recommended)'}
                        </span>
                      </div>
                      <p className="mt-0.5 text-[11px] text-muted-foreground">
                        {isVi
                          ? 'Tách riêng khỏi Saved Messages, gọn gàng cho backup hàng trăm GB.'
                          : 'Keeps backups separated from Saved Messages.'}
                      </p>
                      {selectedVaultChoice === 'create_channel' && (
                        <input
                          value={newChannelTitle}
                          onChange={(e) => setNewChannelTitle(e.target.value)}
                          placeholder="StreamVault Storage"
                          className="mt-2 h-9 w-full rounded-xl border border-border bg-surface px-3 text-xs text-foreground focus:border-primary focus:outline-none"
                        />
                      )}
                    </div>
                  </div>
                </label>

                {/* Option 2: Saved Messages */}
                <label
                  className={`flex cursor-pointer items-center gap-2.5 rounded-2xl border p-3 transition ${
                    selectedVaultChoice === 'saved_messages'
                      ? 'border-primary bg-primary/10'
                      : 'border-border bg-card hover:bg-hover'
                  }`}
                >
                  <input
                    type="radio"
                    name="vault_choice"
                    checked={selectedVaultChoice === 'saved_messages'}
                    onChange={() => setSelectedVaultChoice('saved_messages')}
                    className="accent-[var(--primary)]"
                  />
                  <Bookmark className="h-4 w-4 shrink-0 text-primary" />
                  <div className="min-w-0 flex-1">
                    <p className="text-xs font-medium text-foreground">Telegram Saved Messages</p>
                    <p className="text-[11px] text-muted-foreground">
                      {isVi ? 'Dùng ngay không cần tạo kênh' : 'Ready immediately'}
                    </p>
                  </div>
                </label>

                {/* Existing Channels / Groups */}
                {loadingDialogs ? (
                  <div className="flex items-center justify-center gap-2 py-3 text-xs text-muted-foreground">
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    <span>{isVi ? 'Đang quét các kênh Telegram...' : 'Loading channels...'}</span>
                  </div>
                ) : (
                  dialogs
                    .filter((d) => d.kind !== 'telegram_saved_messages')
                    .slice(0, 15)
                    .map((d) => {
                      const val = `dialog:${d.peer_id}`
                      return (
                        <label
                          key={d.peer_id}
                          className={`flex cursor-pointer items-center gap-2.5 rounded-2xl border p-3 transition ${
                            selectedVaultChoice === val
                              ? 'border-primary bg-primary/10'
                              : 'border-border bg-card hover:bg-hover'
                          }`}
                        >
                          <input
                            type="radio"
                            name="vault_choice"
                            checked={selectedVaultChoice === val}
                            onChange={() => setSelectedVaultChoice(val)}
                            className="accent-[var(--primary)]"
                          />
                          {d.kind === 'telegram_channel' ? (
                            <Hash className="h-4 w-4 shrink-0 text-muted-foreground" />
                          ) : (
                            <Users className="h-4 w-4 shrink-0 text-muted-foreground" />
                          )}
                          <div className="min-w-0 flex-1">
                            <p className="truncate text-xs font-medium text-foreground">{d.title}</p>
                            <p className="text-[11px] text-muted-foreground">
                              {d.kind === 'telegram_channel'
                                ? isVi
                                  ? 'Kênh Telegram'
                                  : 'Channel'
                                : isVi
                                  ? 'Nhóm Telegram'
                                  : 'Group'}
                            </p>
                          </div>
                        </label>
                      )
                    })
                )}
              </div>

              <button
                type="button"
                disabled={loading}
                onClick={() => void handleFinishVaultSetup()}
                className="flex h-11 w-full items-center justify-center gap-2 rounded-full bg-primary text-sm font-medium text-primary-foreground transition hover:opacity-90 disabled:opacity-45"
              >
                {loading && <Loader2 className="h-4 w-4 animate-spin" />}
                <span>{isVi ? 'Hoàn tất & mở kho lưu trữ' : 'Finish & Open Vault'}</span>
              </button>
            </div>
          )}

          {/* Step Dots (senapati484/teledrive style) */}
          <div className="mt-5 flex items-center justify-center gap-1.5" aria-hidden="true">
            {[0, 1, 2, 3].map((i) => (
              <div
                key={i}
                className={`h-1 rounded-full transition-all duration-300 ${
                  i === stepIndex
                    ? 'w-5 bg-primary'
                    : i < stepIndex
                      ? 'w-2 bg-primary/50'
                      : 'w-2 bg-border'
                }`}
              />
            ))}
          </div>
        </div>
      </div>
    </div>
  )
}
