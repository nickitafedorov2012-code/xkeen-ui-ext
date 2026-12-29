import { useCallback, useEffect, useState } from 'react'
import { apiGet, apiPost } from '../../api'
import type { FleetStatus } from '../../types'
import { getErrorMessage } from '../../utils/errorMessage'

interface FleetSettingsCardProps {
  notify: (msg: string, error?: boolean) => void
}

function formatTs(ts: number): string {
  if (!ts) return '—'
  try {
    return new Date(ts * 1000).toLocaleString('ru-RU')
  } catch {
    return String(ts)
  }
}

export default function FleetSettingsCard({ notify }: FleetSettingsCardProps) {
  const [status, setStatus] = useState<FleetStatus | null>(null)
  const [loading, setLoading] = useState(false)
  const [checking, setChecking] = useState(false)
  const [saving, setSaving] = useState(false)
  const [enabledDraft, setEnabledDraft] = useState(false)
  const [urlsDraft, setUrlsDraft] = useState('')
  const [usbProfileDraft, setUsbProfileDraft] = useState(false)

  const load = useCallback(async () => {
    setLoading(true)
    try {
      const data = await apiGet<FleetStatus>('fleet/status')
      setStatus(data)
      setEnabledDraft(Boolean(data?.enabled))
      setUrlsDraft((data?.manifest_urls || []).join('\n'))
      setUsbProfileDraft(Boolean(data?.managed_usb_profile))
    } catch {
      // ignore
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    load()
  }, [load])

  const handleCheckNow = async () => {
    setChecking(true)
    try {
      const res = await apiPost<{ message?: string }>('fleet/check', {})
      notify(res?.message || 'Проверка обновлений маршрутов выполнена')
      await load()
    } catch (e: unknown) {
      notify(getErrorMessage(e, 'Ошибка проверки обновлений маршрутов'), true)
      await load()
    } finally {
      setChecking(false)
    }
  }

  const handleSave = async () => {
    if (status?.sealed) return
    setSaving(true)
    try {
      const urls = urlsDraft
        .split('\n')
        .map((s) => s.trim())
        .filter(Boolean)
      await apiPost('fleet/settings', {
        enabled: enabledDraft,
        manifest_urls: urls,
        managed_usb_profile: usbProfileDraft,
      })
      notify('Настройки управления парком сохранены')
      await load()
    } catch (e: unknown) {
      notify(getErrorMessage(e, 'Не удалось сохранить настройки парка'), true)
    } finally {
      setSaving(false)
    }
  }

  const sealed = Boolean(status?.sealed)
  const statusLabel =
    status?.client_status === 'paused_unpaid' ? 'Приостановлена (ожидает оплаты)' : 'Активна'

  return (
    <section
      className="card"
      data-testid="fleet-settings-card"
      style={{ padding: 16, display: 'flex', flexDirection: 'column', gap: 12 }}
    >
      <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between', gap: 8 }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
          <h3 style={{ margin: 0 }}>Управление парком</h3>
          {sealed && (
            <span
              data-testid="fleet-sealed-badge"
              style={{
                fontSize: 12,
                padding: '2px 8px',
                borderRadius: 999,
                background: 'rgba(245, 158, 11, 0.16)',
                color: '#f59e0b',
                whiteSpace: 'nowrap',
              }}
            >
              Опломбировано (только чтение)
            </span>
          )}
        </div>
        <button
          type="button"
          className="btn"
          data-testid="fleet-check-btn"
          disabled={checking || loading}
          onClick={handleCheckNow}
        >
          {checking ? 'Проверка…' : 'Проверить обновления маршрутов'}
        </button>
      </div>

      {status && (
        <div
          style={{
            display: 'grid',
            gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))',
            gap: 10,
            fontSize: 13,
          }}
        >
          <div>
            <div className="muted">ID устройства</div>
            <div style={{ fontFamily: 'monospace', wordBreak: 'break-all' }} data-testid="fleet-client-id">
              {status.client_id || '—'}
            </div>
          </div>
          <div>
            <div className="muted">Статус подписки</div>
            <div data-testid="fleet-client-status">{statusLabel}</div>
          </div>
          <div>
            <div className="muted">Версия манифеста</div>
            <div data-testid="fleet-manifest-version">
              {status.last_version > 0 ? `v${status.last_version}` : 'Не применялся'}
            </div>
          </div>
          <div>
            <div className="muted">Последняя проверка</div>
            <div>{formatTs(status.last_checked_at)}</div>
          </div>
          <div>
            <div className="muted">Последнее обновление</div>
            <div>{formatTs(status.last_ok_at)}</div>
          </div>
        </div>
      )}

      {status?.last_error && (
        <div
          data-testid="fleet-last-error"
          style={{
            fontSize: 12,
            padding: '8px 10px',
            borderRadius: 8,
            background: 'rgba(239, 68, 68, 0.12)',
            color: '#f87171',
            wordBreak: 'break-word',
          }}
        >
          Последняя ошибка: {status.last_error}
        </div>
      )}

      <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
        <label style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 13 }}>
          <input
            type="checkbox"
            checked={enabledDraft}
            disabled={sealed}
            onChange={(e) => setEnabledDraft(e.target.checked)}
          />
          <span>Автоматическая синхронизация конфигурации парка</span>
        </label>

        <label style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 13 }}>
          <input
            type="checkbox"
            checked={usbProfileDraft}
            disabled={sealed}
            onChange={(e) => setUsbProfileDraft(e.target.checked)}
          />
          <span>Бережный режим USB-накопителя (логи в RAM)</span>
        </label>

        <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 13 }}>
          <span className="muted">Адреса манифестов (по одному в строке)</span>
          <textarea
            rows={2}
            value={urlsDraft}
            disabled={sealed}
            onChange={(e) => setUrlsDraft(e.target.value)}
            placeholder="https://disk.yandex.ru/d/.../manifest.json"
            style={{ width: '100%', fontFamily: 'monospace', fontSize: 12 }}
          />
        </label>

        {!sealed && (
          <div>
            <button type="button" className="btn primary" disabled={saving} onClick={handleSave}>
              {saving ? 'Сохранение…' : 'Сохранить настройки парка'}
            </button>
          </div>
        )}
      </div>
    </section>
  )
}
