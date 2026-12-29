import React, { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

export interface HelpTipProps {
  text: string
  label?: string
  className?: string
}

interface PopoverCoords {
  top: number
  left: number
  placement: 'top' | 'bottom'
}

const VIEWPORT_PADDING = 8
const OFFSET_Y = 8

export function HelpTip({ text, label = 'Подсказка', className }: HelpTipProps) {
  const [open, setOpen] = useState(false)
  const [pinned, setPinned] = useState(false)
  const [coords, setCoords] = useState<PopoverCoords>({ top: -9999, left: -9999, placement: 'top' })
  const btnRef = useRef<HTMLButtonElement | null>(null)
  const popoverRef = useRef<HTMLDivElement | null>(null)
  const closeTimerRef = useRef<number | null>(null)
  const tooltipId = useId()

  const clearCloseTimer = useCallback(() => {
    if (closeTimerRef.current !== null) {
      window.clearTimeout(closeTimerRef.current)
      closeTimerRef.current = null
    }
  }, [])

  const updatePosition = useCallback(() => {
    const btn = btnRef.current
    if (!btn) return

    const rect = btn.getBoundingClientRect()
    const popRect = popoverRef.current?.getBoundingClientRect()
    const popWidth = popRect && popRect.width > 0 ? popRect.width : Math.min(300, Math.max(160, window.innerWidth - VIEWPORT_PADDING * 2))
    const popHeight = popRect && popRect.height > 0 ? popRect.height : 72

    const vw = window.innerWidth
    const vh = window.innerHeight

    const spaceAbove = rect.top - VIEWPORT_PADDING
    const spaceBelow = vh - rect.bottom - VIEWPORT_PADDING

    let placement: 'top' | 'bottom' = 'top'
    if (spaceAbove < popHeight + OFFSET_Y && spaceBelow >= spaceAbove) {
      placement = 'bottom'
    }

    let top = placement === 'top' ? rect.top - popHeight - OFFSET_Y : rect.bottom + OFFSET_Y
    top = Math.max(VIEWPORT_PADDING, Math.min(top, Math.max(VIEWPORT_PADDING, vh - popHeight - VIEWPORT_PADDING)))

    let left = rect.left + rect.width / 2 - popWidth / 2
    left = Math.max(VIEWPORT_PADDING, Math.min(left, Math.max(VIEWPORT_PADDING, vw - popWidth - VIEWPORT_PADDING)))

    setCoords({ top, left, placement })
  }, [])

  useLayoutEffect(() => {
    if (!open) return
    updatePosition()
  }, [open, text, updatePosition])

  useEffect(() => {
    if (!open) return

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setPinned(false)
        setOpen(false)
      }
    }

    const handleOutsidePointer = (e: Event) => {
      const target = e.target as Node | null
      if (!target) return
      if (btnRef.current?.contains(target)) return
      if (popoverRef.current?.contains(target)) return
      setPinned(false)
      setOpen(false)
    }

    let rafId: number | null = null
    const handleReposition = () => {
      if (rafId !== null) return
      rafId = window.requestAnimationFrame(() => {
        rafId = null
        updatePosition()
      })
    }

    document.addEventListener('keydown', handleKeyDown)
    document.addEventListener('mousedown', handleOutsidePointer, true)
    document.addEventListener('touchstart', handleOutsidePointer, true)
    window.addEventListener('resize', handleReposition)
    window.addEventListener('scroll', handleReposition, true)

    return () => {
      if (rafId !== null) {
        window.cancelAnimationFrame(rafId)
        rafId = null
      }
      document.removeEventListener('keydown', handleKeyDown)
      document.removeEventListener('mousedown', handleOutsidePointer, true)
      document.removeEventListener('touchstart', handleOutsidePointer, true)
      window.removeEventListener('resize', handleReposition)
      window.removeEventListener('scroll', handleReposition, true)
    }
  }, [open, updatePosition])

  useEffect(() => () => clearCloseTimer(), [clearCloseTimer])

  const isMobileViewport = () => typeof window !== 'undefined' && window.innerWidth <= 640

  const handleMouseEnter = () => {
    if (isMobileViewport()) return
    clearCloseTimer()
    setOpen(true)
  }

  const handleMouseLeave = () => {
    if (isMobileViewport() || pinned) return
    clearCloseTimer()
    closeTimerRef.current = window.setTimeout(() => {
      setOpen(false)
    }, 90)
  }

  const handleFocus = () => {
    if (isMobileViewport()) return
    clearCloseTimer()
    setOpen(true)
  }

  const handleBlur = (e: React.FocusEvent<HTMLButtonElement>) => {
    if (pinned) return
    const next = e.relatedTarget as Node | null
    if (next && popoverRef.current?.contains(next)) return
    setOpen(false)
  }

  const handleClick = (e: React.MouseEvent<HTMLButtonElement>) => {
    e.preventDefault()
    e.stopPropagation()
    clearCloseTimer()
    if (pinned || (open && isMobileViewport())) {
      setPinned(false)
      setOpen(false)
    } else {
      setPinned(true)
      setOpen(true)
    }
  }

  const portalTarget = typeof document !== 'undefined' ? document.body : null

  return (
    <>
      <button
        ref={btnRef}
        type="button"
        className={className ? `hig-helptip-btn ${className}` : 'hig-helptip-btn'}
        aria-label={label}
        aria-expanded={open}
        aria-describedby={open ? tooltipId : undefined}
        onMouseEnter={handleMouseEnter}
        onMouseLeave={handleMouseLeave}
        onFocus={handleFocus}
        onBlur={handleBlur}
        onClick={handleClick}
      >
        ?
      </button>
      {open &&
        portalTarget &&
        createPortal(
          <div
            ref={popoverRef}
            id={tooltipId}
            role="tooltip"
            data-placement={coords.placement}
            className="hig-helptip-popover"
            style={{
              top: `${coords.top}px`,
              left: `${coords.left}px`,
            }}
            onMouseEnter={() => {
              if (!isMobileViewport()) clearCloseTimer()
            }}
            onMouseLeave={handleMouseLeave}
          >
            {text}
          </div>,
          portalTarget,
        )}
    </>
  )
}

export default HelpTip
