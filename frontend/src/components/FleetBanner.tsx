import { useEffect, useState } from 'react'
import { apiGet } from '../api'
import type { FleetStatus } from '../types'
import { IconAlert } from './ui/Icons'

interface FleetBannerProps {
  /** Опциональный предзагруженный статус (для тестов или внешнего управления) */
  initialStatus?: FleetStatus | null
}

export default function FleetBanner({ initialStatus }: FleetBannerProps) {
  const [fleet, setFleet] = useState<FleetStatus | null>(initialStatus ?? null)

  useEffect(() => {
    if (initialStatus !== undefined) {
      setFleet(initialStatus)
      return
    }
    let cancelled = false
    let inFlight = false
    let activeController: AbortController | null = null
    const load = async () => {
      if ((typeof document !== 'undefined' && document.hidden) || inFlight) return
      inFlight = true
      const controller = new AbortController()
      activeController = controller
      try {
        const data = await apiGet<FleetStatus>('fleet/status', controller.signal, 8000)
        if (!cancelled && data) setFleet(data)
      } catch {
        // Игнорируем временную недоступность API
      } finally {
        if (activeController === controller) {
          activeController = null
        }
        inFlight = false
      }
    }
    load()
    const timer = setInterval(load, 60_000)
    return () => {
      cancelled = true
      activeController?.abort()
      clearInterval(timer)
    }
  }, [initialStatus])

  if (!fleet || fleet.client_status !== 'paused_unpaid') {
    return null
  }

  const phone = (fleet.support_phone || '').trim()
  const customMsg = (fleet.client_message || '').trim()
  const text =
    customMsg ||
    (phone
      ? `Подписка приостановлена из-за отсутствия оплаты. Для продления позвоните по номеру ${phone}.`
      : 'Подписка приостановлена из-за отсутствия оплаты. Для продления свяжитесь с администратором.')

  return (
    <div
      data-testid="fleet-paused-banner"
      role="alert"
      style={{
        boxSizing: 'border-box',
        width: '100%',
        maxWidth: '100%',
        minWidth: 0,
        background: 'var(--err-bg, #4c1d1d)',
        color: 'var(--err-fg, #fecaca)',
        borderBottom: '1px solid rgba(248, 113, 113, 0.35)',
        borderRadius: '10px',
        marginTop: '8px',
        padding: '10px 14px',
        display: 'flex',
        flexWrap: 'wrap',
        alignItems: 'center',
        justifyContent: 'center',
        gap: '8px',
        textAlign: 'center',
        fontSize: '13px',
        lineHeight: 1.4,
        fontWeight: 600,
        overflowWrap: 'anywhere',
        wordBreak: 'break-word',
      }}
    >
      <IconAlert size={16} />
      <span style={{ maxWidth: '100%', minWidth: 0, overflowWrap: 'anywhere' }}>{text}</span>
      {phone && !text.includes(phone) && (
        <a
          href={`tel:${phone.replace(/[^+\d]/g, '')}`}
          style={{
            color: '#fff',
            textDecoration: 'underline',
            maxWidth: '100%',
            overflowWrap: 'anywhere',
          }}
        >
          {phone}
        </a>
      )}
    </div>
  )
}
