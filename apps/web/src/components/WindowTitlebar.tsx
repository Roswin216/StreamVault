import { useEffect, useState } from 'react'

declare global {
  interface Window {
    __STREAMVAULT_DESKTOP__?: boolean
    __STREAMVAULT_PLATFORM__?: 'windows' | 'linux' | 'macos'
    __STREAMVAULT_CUSTOM_TITLEBAR__?: boolean
    __svWinAction?: (
      action: 'minimize' | 'toggleMaximize' | 'close' | 'drag' | 'systemMenu' | 'sync'
    ) => void
    __svWinResize?: (dir: 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'se' | 'sw') => void
  }
}

interface Props {
  iconSvg: string
  title?: string
}

export function WindowTitlebar({ iconSvg, title = 'StreamVault' }: Props) {
  const isDesktop =
    typeof window !== 'undefined' &&
    Boolean(window.__STREAMVAULT_CUSTOM_TITLEBAR__ ?? (window.__STREAMVAULT_DESKTOP__ && !window.__STREAMVAULT_PLATFORM__))
  const [maximized, setMaximized] = useState(false)

  useEffect(() => {
    if (!isDesktop) return
    const onState = (e: Event) => {
      const detail = (e as CustomEvent<{ maximized?: boolean }>).detail
      if (typeof detail?.maximized === 'boolean') {
        setMaximized(detail.maximized)
      }
    }
    window.addEventListener('sv-win-state', onState)
    window.__svWinAction?.('sync')
    return () => window.removeEventListener('sv-win-state', onState)
  }, [isDesktop])

  if (!isDesktop) return null

  const startResize = (dir: 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'se' | 'sw') => (
    e: React.MouseEvent
  ) => {
    if (e.button !== 0) return
    e.preventDefault()
    e.stopPropagation()
    window.__svWinResize?.(dir)
  }

  return (
    <>
      {/* Subtle 1px inset frame matching ExplorerBlurMica's clean edge when not maximized */}
      {!maximized && (
        <div className="pointer-events-none fixed inset-0 z-[95] ring-1 ring-inset ring-foreground/12" />
      )}

      {/* Invisible native resize edge handles (WebView2 covers the Win32 client area) */}
      {!maximized && (
        <>
          <div
            onMouseDown={startResize('n')}
            className="fixed left-2 right-2 top-0 z-[100] h-[5px] cursor-n-resize"
          />
          <div
            onMouseDown={startResize('s')}
            className="fixed bottom-0 left-2 right-2 z-[100] h-[5px] cursor-s-resize"
          />
          <div
            onMouseDown={startResize('w')}
            className="fixed bottom-2 left-0 top-2 z-[100] w-[5px] cursor-w-resize"
          />
          <div
            onMouseDown={startResize('e')}
            className="fixed bottom-2 right-0 top-2 z-[100] w-[5px] cursor-e-resize"
          />
          <div
            onMouseDown={startResize('nw')}
            className="fixed left-0 top-0 z-[101] h-[8px] w-[8px] cursor-nw-resize"
          />
          <div
            onMouseDown={startResize('ne')}
            className="fixed right-0 top-0 z-[101] h-[8px] w-[8px] cursor-ne-resize"
          />
          <div
            onMouseDown={startResize('sw')}
            className="fixed bottom-0 left-0 z-[101] h-[8px] w-[8px] cursor-sw-resize"
          />
          <div
            onMouseDown={startResize('se')}
            className="fixed bottom-0 right-0 z-[101] h-[8px] w-[8px] cursor-se-resize"
          />
        </>
      )}

      {/* Seamless 30px titlebar that shares the exact same Acrylic/Mica surface as the header */}
      <div
        className="sv-titlebar sv-glass-bar relative z-[90] flex h-[30px] shrink-0 select-none items-center justify-between pl-2.5"
        onMouseDown={(e) => {
          if (e.button !== 0) return
          if (e.detail === 2) {
            window.__svWinAction?.('toggleMaximize')
          } else {
            window.__svWinAction?.('drag')
          }
        }}
        onContextMenu={(e) => {
          e.preventDefault()
          window.__svWinAction?.('systemMenu')
        }}
      >
        <div className="pointer-events-none flex items-center gap-2 text-[12px] font-normal text-foreground/90">
          <div
            className="h-4 w-4 shrink-0 [&>svg]:h-full [&>svg]:w-full"
            dangerouslySetInnerHTML={{ __html: iconSvg }}
          />
          <span className="tracking-[0.01em]">{title}</span>
        </div>

        <div
          className="flex h-full items-stretch"
          onMouseDown={(e) => e.stopPropagation()}
          onContextMenu={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            aria-label="Minimize"
            onClick={() => window.__svWinAction?.('minimize')}
            className="flex h-full w-[46px] items-center justify-center text-foreground/85 transition-colors hover:bg-foreground/10 active:bg-foreground/15"
          >
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
              <path d="M0 5h10" stroke="currentColor" strokeWidth="1" />
            </svg>
          </button>

          <button
            type="button"
            aria-label={maximized ? 'Restore' : 'Maximize'}
            onClick={() => window.__svWinAction?.('toggleMaximize')}
            className="flex h-full w-[46px] items-center justify-center text-foreground/85 transition-colors hover:bg-foreground/10 active:bg-foreground/15"
          >
            {maximized ? (
              <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
                <path
                  d="M2.5 2.5V0.5H9.5V7.5H7.5M0.5 2.5H7.5V9.5H0.5V2.5Z"
                  stroke="currentColor"
                  strokeWidth="1"
                />
              </svg>
            ) : (
              <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
                <rect x="0.5" y="0.5" width="9" height="9" stroke="currentColor" strokeWidth="1" />
              </svg>
            )}
          </button>

          <button
            type="button"
            aria-label="Close"
            onClick={() => window.__svWinAction?.('close')}
            className="flex h-full w-[46px] items-center justify-center text-foreground/85 transition-colors hover:bg-[#e81123] hover:text-white active:bg-[#c42b1c] active:text-white"
          >
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
              <path d="M0.5 0.5L9.5 9.5M9.5 0.5L0.5 9.5" stroke="currentColor" strokeWidth="1" />
            </svg>
          </button>
        </div>
      </div>
    </>
  )
}
