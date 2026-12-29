import { useMemo, useState } from 'react'
import type { VkTurnStatus } from '../../types'
import { copyToClipboard } from '../../utils/clipboard'
import { installProgressText } from './vkturnHelpers'

interface VkTurnLogsTabProps {
  status: VkTurnStatus
  logs: string[]
  loadingLogs: boolean
  actionPending: boolean
  notify: (msg: string, error?: boolean) => void
  onRefreshLogs: () => void
  onClearLogs: () => void
  onInstallCore: () => void
  onRestartTunnel: () => void
  onResetConfig: () => void
}

export function VkTurnLogsTab({
  status,
  logs,
  loadingLogs,
  actionPending,
  notify,
  onRefreshLogs,
  onClearLogs,
  onInstallCore,
  onRestartTunnel,
  onResetConfig,
}: VkTurnLogsTabProps) {
  const [filter, setFilter] = useState('')
  const installRunning = Boolean(status.install?.running)
  const coreSupported = status.core_supported !== false

  const filteredLogs = useMemo(() => {
    const q = filter.trim().toLowerCase()
    if (!q) return logs
    return logs.filter((line) => line.toLowerCase().includes(q))
  }, [logs, filter])

  const handleCopy = async () => {
    const text = filteredLogs.join('\n')
    if (!text) return
    const ok = await copyToClipboard(text)
    if (ok) {
      notify('Логи скопированы в буфер обмена')
    } else {
      notify('Не удалось скопировать логи в буфер обмена', true)
    }
  }

  return (
    <div data-testid="vkturn-tab-logs" style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
      {/* Карточка ядра focsq */}
      <div className="card" style={{ padding: 16, display: 'flex', flexDirection: 'column', gap: 10 }}>
        <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
          <div>
            <h3 style={{ margin: '0 0 4px', fontSize: 15 }}>Ядро VK-туннеля (focsq)</h3>
            <div style={{ fontSize: 12.5, color: 'var(--text-secondary)' }}>
              Источник: <code>{status.core_upstream || 'luminescq/focsq'}</code> · Тег:{' '}
              <code>{status.core_version || 'не установлено'}</code> · Интерфейс:{' '}
              <code>{status.interface}</code>
              {status.pid ? ` · PID ${status.pid}` : ''} · Перезапусков: {status.restarts}
            </div>
          </div>

          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
            <button
              type="button"
              className="btn btn-primary"
              disabled={installRunning || actionPending || !coreSupported}
              onClick={onInstallCore}
              style={{ fontSize: 12.5, whiteSpace: 'nowrap' }}
            >
              {installRunning
                ? `Загрузка: ${installProgressText(status.install)}`
                : !status.installed
                  ? 'Установить ядро'
                  : status.core_update_required
                    ? 'Обновить ядро'
                    : 'Переустановить ядро'}
            </button>
            <button
              type="button"
              className="btn btn-secondary"
              disabled={actionPending || !status.enabled}
              onClick={onRestartTunnel}
              style={{ fontSize: 12.5, whiteSpace: 'nowrap' }}
            >
              Перезапустить
            </button>
            <button
              type="button"
              className="btn btn-danger"
              disabled={actionPending}
              onClick={onResetConfig}
              style={{ fontSize: 12.5, whiteSpace: 'nowrap' }}
            >
              Сбросить всё
            </button>
          </div>
        </div>
      </div>

      {/* Живые логи */}
      <div className="card" style={{ padding: 16, display: 'flex', flexDirection: 'column', gap: 10 }}>
        <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between', gap: 8 }}>
          <h3 style={{ margin: 0, fontSize: 15 }}>Журнал событий ({filteredLogs.length})</h3>
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6, alignItems: 'center' }}>
            <input
              type="text"
              className="input"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder="Фильтр по логам…"
              style={{ height: 30, fontSize: 12.5, minWidth: 160, boxSizing: 'border-box' }}
            />
            <button
              type="button"
              className="btn btn-secondary"
              style={{ fontSize: 12, padding: '4px 10px' }}
              disabled={loadingLogs}
              onClick={onRefreshLogs}
            >
              {loadingLogs ? 'Обновляю…' : 'Обновить'}
            </button>
            <button
              type="button"
              className="btn btn-secondary"
              style={{ fontSize: 12, padding: '4px 10px' }}
              disabled={filteredLogs.length === 0}
              onClick={handleCopy}
            >
              Копировать
            </button>
            <button
              type="button"
              className="btn btn-secondary"
              style={{ fontSize: 12, padding: '4px 10px' }}
              disabled={logs.length === 0}
              onClick={onClearLogs}
            >
              Очистить
            </button>
          </div>
        </div>

        <pre
          data-testid="vkturn-logs-pre"
          style={{
            margin: 0,
            padding: 12,
            borderRadius: 8,
            background: '#0b1020',
            border: '1px solid var(--border)',
            color: '#cbd5e1',
            fontSize: 12,
            lineHeight: 1.45,
            maxHeight: 380,
            overflow: 'auto',
            whiteSpace: 'pre-wrap',
            wordBreak: 'break-word',
          }}
        >
          {filteredLogs.length > 0 ? filteredLogs.join('\n') : 'Журнал пока пуст.'}
        </pre>
      </div>
    </div>
  )
}
