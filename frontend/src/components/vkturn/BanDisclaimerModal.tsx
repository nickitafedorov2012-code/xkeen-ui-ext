import { useState } from 'react'

interface BanDisclaimerModalProps {
  open: boolean
  onCancel: () => void
  onAccept: () => void
  busy?: boolean
}

export function BanDisclaimerModal({ open, onCancel, onAccept, busy }: BanDisclaimerModalProps) {
  const [checked, setChecked] = useState(false)

  if (!open) return null

  return (
    <div
      data-testid="vkturn-ban-disclaimer-modal"
      style={{
        position: 'fixed',
        inset: 0,
        zIndex: 1200,
        background: 'rgba(0, 0, 0, 0.72)',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        padding: 16,
      }}
      onClick={onCancel}
    >
      <div
        className="card"
        style={{
          maxWidth: 520,
          width: '100%',
          padding: 20,
          border: '1px solid rgba(245, 158, 11, 0.45)',
          boxShadow: '0 20px 48px rgba(0,0,0,0.45)',
        }}
        onClick={(e) => e.stopPropagation()}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, marginBottom: 12 }}>
          <span style={{ fontSize: 22 }}>⚠️</span>
          <h3 style={{ margin: 0, fontSize: 16 }}>Предупреждение о риске ограничений VK</h3>
        </div>

        <div style={{ fontSize: 13, lineHeight: 1.55, color: 'var(--text-secondary)', marginBottom: 14 }}>
          <p style={{ margin: '0 0 8px' }}>
            Режим <strong>Авто ВК (auto_js)</strong> автоматически создаёт и поддерживает звонки ВКонтакте от имени
            подключённого аккаунта. При частых переподключениях или высоком числе потоков антифрод VK может временно
            ограничить или заблокировать учётную запись.
          </p>
          <ul style={{ margin: 0, paddingLeft: 18 }}>
            <li>Используйте отдельный (не основной) аккаунт VK.</li>
            <li>Не выставляйте 80–100 потоков без необходимости — для роутера обычно хватает 10–30.</li>
            <li>Не запускайте один и тот же токен VK одновременно на нескольких устройствах.</li>
          </ul>
        </div>

        <label
          style={{
            display: 'flex',
            alignItems: 'flex-start',
            gap: 8,
            fontSize: 13,
            cursor: 'pointer',
            padding: '10px 12px',
            borderRadius: 8,
            background: 'rgba(245, 158, 11, 0.08)',
            border: '1px solid rgba(245, 158, 11, 0.25)',
            marginBottom: 16,
          }}
        >
          <input
            type="checkbox"
            checked={checked}
            onChange={(e) => setChecked(e.target.checked)}
            style={{ marginTop: 2 }}
          />
          <span>Я понимаю риски и использую отдельный аккаунт VK для работы туннеля</span>
        </label>

        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8 }}>
          <button type="button" className="btn btn-secondary" onClick={onCancel} disabled={busy}>
            Отмена
          </button>
          <button
            type="button"
            className="btn btn-primary"
            disabled={!checked || busy}
            onClick={onAccept}
          >
            {busy ? 'Сохраняю…' : 'Принять и включить Авто ВК'}
          </button>
        </div>
      </div>
    </div>
  )
}
