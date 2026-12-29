import { useEffect, type ReactNode } from 'react'
import { IconSparkles } from './ui/Icons'

export interface DetectedWhitelistItem {
  id: string
  name: string
  reason: string
  type: 'server' | 'provider'
}

export interface DetectedWhitelistResult {
  detectedServerIds: string[]
  detectedProviderIds: string[]
  details: DetectedWhitelistItem[]
}

export interface WhitelistClassifierModalProps {
  open: boolean
  detected: DetectedWhitelistResult | null
  applying: boolean
  onClose: () => void
  onApply: () => void
  title?: ReactNode
  description?: ReactNode
  emptyMessage?: string
  modalTestId?: string
  applyBtnTestId?: string
}

export function WhitelistClassifierModal({
  open,
  detected,
  applying,
  onClose,
  onApply,
  title,
  description,
  emptyMessage = 'Теги белых списков не обнаружены среди доступных узлов и подписок.',
  modalTestId = 'whitelist-classifier-modal',
  applyBtnTestId = 'whitelist-apply-classifier-btn',
}: WhitelistClassifierModalProps) {
  useEffect(() => {
    if (!open || !detected) return
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !applying) {
        onClose()
      }
    }
    document.addEventListener('keydown', handleKeyDown)
    return () => document.removeEventListener('keydown', handleKeyDown)
  }, [open, detected, applying, onClose])

  if (!open || !detected) return null

  const handleSafeClose = () => {
    if (!applying) onClose()
  }

  return (
    <div
      className="modal-backdrop"
      style={{
        position: 'fixed',
        top: 0,
        left: 0,
        right: 0,
        bottom: 0,
        background: 'rgba(0, 0, 0, 0.7)',
        backdropFilter: 'blur(3px)',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        zIndex: 9999,
        padding: 16,
      }}
      onClick={handleSafeClose}
    >
      <div
        className="modal-content card"
        style={{
          maxWidth: 580,
          width: '100%',
          background: 'var(--bg-surface)',
          border: '1px solid var(--border)',
          borderRadius: 12,
          padding: 20,
        }}
        onClick={(e) => e.stopPropagation()}
        data-testid={modalTestId}
      >
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 16 }}>
          <h3 style={{ margin: 0, fontSize: 16, display: 'flex', alignItems: 'center', gap: 8 }}>
            {title ?? (
              <>
                <IconSparkles size={16} />
                Автоопределение серверов и подписок БС
              </>
            )}
          </h3>
          <button type="button" className="btn ghost sm" onClick={handleSafeClose} disabled={applying}>
            ✕
          </button>
        </div>

        {description && (
          <p className="muted small" style={{ margin: '0 0 14px' }}>
            {description}
          </p>
        )}

        {detected.details.length === 0 ? (
          <div
            style={{
              padding: 16,
              borderRadius: 8,
              background: 'var(--bg-grouped)',
              border: '1px solid var(--border)',
              textAlign: 'center',
              color: 'var(--muted)',
              fontSize: 13,
            }}
          >
            {emptyMessage}
          </div>
        ) : (
          <div style={{ maxHeight: 280, overflowY: 'auto', display: 'flex', flexDirection: 'column', gap: 6, marginBottom: 16 }}>
            {detected.details.map((d) => (
              <div
                key={`${d.type}-${d.id}`}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  gap: 10,
                  padding: '8px 12px',
                  background: 'var(--bg-grouped)',
                  border: '1px solid var(--separator)',
                  borderRadius: 6,
                  fontSize: 12,
                }}
              >
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, overflow: 'hidden', minWidth: 0 }}>
                  <span
                    className="badge"
                    style={{
                      background: d.type === 'provider' ? 'var(--accent-blue-soft)' : 'var(--accent-purple-soft)',
                      color: d.type === 'provider' ? 'var(--accent-blue)' : 'var(--accent-purple)',
                      fontSize: 10,
                      flexShrink: 0,
                    }}
                  >
                    {d.type === 'provider' ? 'Подписка' : 'Сервер'}
                  </span>
                  <b style={{ color: 'var(--text-bright)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                    {d.name || d.id}
                  </b>
                </div>
                <span className="muted small" style={{ fontSize: 10.5, whiteSpace: 'nowrap' }}>
                  {d.reason}
                </span>
              </div>
            ))}
          </div>
        )}

        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 16 }}>
          <button type="button" className="btn ghost" onClick={handleSafeClose} disabled={applying}>
            Отмена
          </button>
          <button
            type="button"
            className="btn primary"
            disabled={detected.details.length === 0 || applying}
            onClick={onApply}
            data-testid={applyBtnTestId}
          >
            {applying ? 'Применение…' : `Применить в 1 клик (${detected.details.length})`}
          </button>
        </div>
      </div>
    </div>
  )
}
