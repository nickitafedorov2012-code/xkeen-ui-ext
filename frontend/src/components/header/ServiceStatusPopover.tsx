import type { StatusInfo } from '../../types'

interface ServiceStatusPopoverProps {
  isRunning: boolean
  status: StatusInfo | null
  memTotal: number
  memUsed: number
  cpuPercent: number
  cpuTemp: number | undefined
}

export function ServiceStatusPopover({
  isRunning,
  status,
  memTotal,
  memUsed,
  cpuPercent,
  cpuTemp,
}: ServiceStatusPopoverProps) {
  return (
    <div className="header-status-popover">
      <div className="status-popover-header">
        <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
          <span className={`status-dot ${isRunning ? 'status-dot-running' : 'status-dot-stopped'}`} />
          <span style={{ fontWeight: 600, color: 'var(--text-bright, #fff)' }}>
            {isRunning ? 'Службы XKeen активны' : 'Службы остановлены'}
          </span>
        </div>
        <span style={{ fontSize: 11, color: 'var(--muted, #94a3b8)' }}>
          {status?.router?.model || 'Keenetic'}
        </span>
      </div>

      <div className="status-popover-section">
        <div className="status-popover-sec-title">KeeneticOS & Оборудование</div>
        <div className="status-popover-row">
          <span>Память ОЗУ</span>
          <span style={{ fontWeight: 600, color: '#38bdf8' }} className="tabular-nums">
            {status?.stack_memory
              ? `${status.stack_memory.keenetic_free_mb.toFixed(0)} МБ своб. из ${status.stack_memory.keenetic_total_mb.toFixed(0)} МБ`
              : memTotal > 0 ? `${memTotal - memUsed} МБ своб. из ${memTotal} МБ` : '—'}
          </span>
        </div>
        <div className="status-popover-row">
          <span>Загрузка ЦП</span>
          <span style={{ fontWeight: 600, color: cpuPercent > 80 ? '#ef4444' : '#22c55e' }} className="tabular-nums">
            {cpuPercent}% {cpuTemp ? `(${cpuTemp}°C)` : ''}
          </span>
        </div>
      </div>

      {status?.stack_memory && (
        <div className="status-popover-section">
          <div className="status-popover-sec-title">
            Стек процессов XKeen ({Math.round(status.stack_memory.total_stack_rss_mb)} МБ)
          </div>
          <div className="status-popover-proc-list">
            {status.stack_memory.processes.map((p) => (
              <div key={p.name} className="status-popover-proc-item">
                <span>{p.display_name}</span>
                <span className={p.running ? 'proc-val-active' : 'proc-val-dim'}>
                  {p.running ? `${p.rss_mb.toFixed(1)} МБ` : 'выкл'}
                </span>
              </div>
            ))}
          </div>
        </div>
      )}

      <div className="status-popover-hint">
        Кликните для перехода в Диспетчер задач
      </div>
    </div>
  )
}
