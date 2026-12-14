import {
  File,
  FileArchive,
  FileAudio,
  FileCode2,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideo,
} from 'lucide-react'
import type { DriveNode } from '../types'

/** Classic solid Google Drive / Material 3 filled folder icon */
export function DriveFolderSvg({ className = 'h-5 w-5' }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M10 4H4c-1.1 0-1.99.9-1.99 2L2 18c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z" />
    </svg>
  )
}

/** Iconic 4-color Google Drive "+ New" icon (from senapati484/teledrive) */
export function GooglePlusSvg({ className = 'h-6 w-6' }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" className={className} aria-hidden="true">
      <path d="M12 4c-.83 0-1.5.67-1.5 1.5V11h3V5.5c0-.83-.67-1.5-1.5-1.5z" fill="#4285F4" />
      <path d="M18.5 10.5H13v3h5.5c.83 0 1.5-.67 1.5-1.5s-.67-1.5-1.5-1.5z" fill="#EA4335" />
      <path d="M12 20c.83 0 1.5-.67 1.5-1.5V13h-3v5.5c0 .83.67 1.5 1.5 1.5z" fill="#34A853" />
      <path d="M5.5 10.5C4.67 10.5 4 11.17 4 12s.67 1.5 1.5 1.5H11v-3H5.5z" fill="#FBBC05" />
      <rect x="10.5" y="10.5" width="3" height="3" fill="#4285F4" />
    </svg>
  )
}

/** Minimalist StreamVault drive mark (clean geometric Telegram + Cloud Drive shape) */
export function BrandLogoSvg({ className = 'h-7 w-7' }: { className?: string }) {
  return (
    <svg viewBox="0 0 32 32" className={className} fill="none" aria-hidden="true">
      <rect width="32" height="32" rx="8" fill="#0B57D0" />
      <path
        d="M23.6 9.4 7.7 15.6c-1.1.4-1.1 1.1-.2 1.3l4.1 1.3 9.4-5.9c.4-.3.8-.1.5.2l-7.6 6.9-.3 4.2c.4 0 .6-.2.9-.4l2-2 4.2 3.1c.8.4 1.3.2 1.5-.7l2.7-12.8c.3-1.1-.4-1.7-1.3-1.4Z"
        fill="#FFFFFF"
      />
    </svg>
  )
}

/** Authentic Google Workspace / TeleDrive file-type icon colors */
export function DriveFileIcon({
  node,
  size = 'sm',
}: {
  node: Pick<DriveNode, 'name' | 'kind' | 'mime_type'>
  size?: 'sm' | 'md' | 'lg'
}) {
  const dim = size === 'lg' ? 'h-10 w-10' : size === 'md' ? 'h-6 w-6' : 'h-[18px] w-[18px]'

  if (node.kind === 'folder') {
    return <DriveFolderSvg className={`${dim} shrink-0 text-[#5f6368] dark:text-[#9aa0a6]`} />
  }

  if (node.kind === 'zip64_backup') {
    return <FileArchive className={`${dim} shrink-0 text-[#0b57d0] dark:text-[#a8c7fa]`} />
  }

  const ext = node.name.split('.').pop()?.toLowerCase() ?? ''
  const mime = node.mime_type.toLowerCase()

  if (mime.startsWith('image/') || ['jpg', 'jpeg', 'png', 'webp', 'gif', 'heic'].includes(ext)) {
    return <FileImage className={`${dim} shrink-0 text-[#ea4335] dark:text-[#f28b82]`} />
  }
  if (mime.startsWith('video/') || ['mp4', 'mkv', 'mov', 'webm', 'avi'].includes(ext)) {
    return <FileVideo className={`${dim} shrink-0 text-[#ea4335] dark:text-[#f28b82]`} />
  }
  if (mime.startsWith('audio/') || ['mp3', 'flac', 'aac', 'ogg', 'wav', 'm4a'].includes(ext)) {
    return <FileAudio className={`${dim} shrink-0 text-[#a142f4] dark:text-[#d7aefb]`} />
  }
  if (mime.includes('pdf') || ext === 'pdf') {
    return <FileText className={`${dim} shrink-0 text-[#ea4335] dark:text-[#f28b82]`} />
  }
  if (['xlsx', 'xls', 'csv', 'ods'].includes(ext)) {
    return <FileSpreadsheet className={`${dim} shrink-0 text-[#1e8e3e] dark:text-[#81c995]`} />
  }
  if (['zip', '7z', 'rar', 'tar', 'gz', 'xz', 'apk'].includes(ext)) {
    return <FileArchive className={`${dim} shrink-0 text-[#f9ab00] dark:text-[#fdd663]`} />
  }
  if (['json', 'ts', 'tsx', 'js', 'rs', 'py', 'html', 'css', 'xml', 'sql', 'sh', 'ps1'].includes(ext)) {
    return <FileCode2 className={`${dim} shrink-0 text-[#0b57d0] dark:text-[#a8c7fa]`} />
  }
  if (mime.startsWith('text/') || ['txt', 'md', 'log', 'doc', 'docx'].includes(ext)) {
    return <FileText className={`${dim} shrink-0 text-[#0b57d0] dark:text-[#a8c7fa]`} />
  }
  return <File className={`${dim} shrink-0 text-muted-foreground`} />
}
