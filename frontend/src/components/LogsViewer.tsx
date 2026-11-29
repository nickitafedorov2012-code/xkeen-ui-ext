import { useEffect, useState, useRef } from 'react'
import { apiGet, apiPost, getWsUrl } from '../api'
import { IconServer, IconSettings, IconTrash } from './ui/Icons'

interface LogsViewerProps {
  notify: (msg: string, error?: boolean) => void
}

export default function LogsViewer({ notify }: LogsViewerProps) {
  const [source, setSource] = useState<'daemon' | 'mihomo'>('daemon')
  const [lines, setLines] = useState<string[]>([])
  const [loading, setLoading] = useState<boolean>(true)
  const [paused, setPaused] = useState<boolean>(false)
  const [filterLevel, setFilterLevel] = useState<'all' | 'error' | 'warn' | 'info'>('all')
  const [filterQuery, setFilterQuery] = useState<string>('')
  const terminalRef = useRef<HTMLDivElement>(null)
  const pausedRef = useRef<boolean>(paused)

  useEffect(() => {
    pausedRef.current = paused
  }, [paused])

  // Загрузка логов демона или Mihomo
  useEffect(() => {
    let ws: WebSocket | null = null
    let reconnectTimer: any = null
    let active = true

    const connectWs = () => {
      if (!active || source !== 'daemon') return
      try {
        const wsUrl = getWsUrl('logs/ws?lines=0')
        ws = new WebSocket(wsUrl)
        ws.onmessage = (e) => {
          if (!pausedRef.current && active) {
            setLines((prev) => [...prev.slice(-500), e.data])
          }
        }
        ws.onclose = () => {
          if (active && source === 'daemon') {
            reconnectTimer = setTimeout(connectWs, 3000)
          }
        }
      } catch {
        if (active && source === 'daemon') {
          reconnectTimer = setTimeout(connectWs, 5000)
        }
      }
    }

    const fetchLogs = async () => {
      setLoading(true)
      try {
        if (source === 'daemon') {
          const res = await apiGet<{ text: string }>('logs?lines=300')
          if (active) {
            setLines(res.text ? res.text.split('\n') : [])
          }
          connectWs()
        } else {
          const res = await apiGet<{ text: string }>('logs/mihomo?lines=300')
          if (active) {
            setLines(res.text ? res.text.split('\n') : [])
          }
        }
      } catch (err: any) {
        if (active) notify('Ошибка загрузки логов: ' + err.message, true)
      } finally {
        if (active) setLoading(false)
      }
    }

    fetchLogs()

    // Периодический опрос для Mihomo логов
    const interval = source === 'mihomo' ? setInterval(fetchLogs, 3000) : null

    return () => {
      active = false
      if (reconnectTimer) clearTimeout(reconnectTimer)
      if (ws) ws.close()
      if (interval) clearInterval(interval)
    }
  }, [source, notify])

  // Автопрокрутка вниз при новых строках (если не на паузе)
  useEffect(() => {
    if (!paused && terminalRef.current) {
      terminalRef.current.scrollTop = terminalRef.current.scrollHeight
    }
  }, [lines, paused])

  const handleClear = async () => {
    if (source === 'daemon') {
      try {
        await apiPost('logs/clear', {})
        setLines([])
        notify('Журнал очищен')
      } catch (err: any) {
        notify('Ошибка очистки лога: ' + err.message, true)
      }
    } else {
      try {
        await apiPost('logs/mihomo/clear', {})
        setLines([])
        notify('Журнал Mihomo очищен')
      } catch (err: any) {
        notify('Ошибка очистки лога Mihomo: ' + err.message, true)
      }
    }
  }

  // Фильтрация строк
  const isErr = (l: string) => l.toLowerCase().includes('error') || l.toLowerCase().includes('err') || l.includes('❌') || l.includes('🔴')
  const isWarn = (l: string) => l.toLowerCase().includes('warn') || l.includes('⚠️') || l.includes('🟡')
  const isInfo = (l: string) => l.toLowerCase().includes('info') || l.includes('✓') || l.includes('🟢')

  const countAll = lines.filter((l) => l.trim()).length
  const countErr = lines.filter(isErr).length
  const countWarn = lines.filter(isWarn).length
  const countInfo = lines.filter(isInfo).length

  const filteredLines = lines.filter((l) => {
    if (!l.trim()) return false
    if (filterQuery && !l.toLowerCase().includes(filterQuery.toLowerCase())) {
      return false
    }
    if (filterLevel === 'error') return isErr(l)
    if (filterLevel === 'warn') return isWarn(l)
    if (filterLevel === 'info') return isInfo(l)
    return true
  })

  return (
    <div className="logs-viewer-container">
      {/* Панель управления логами */}
      <div className="logs-toolbar">
        <div className="logs-source-tabs">
          <button
            className={`btn btn-sm ${source === 'daemon' ? 'btn-primary' : 'btn-secondary'}`}
            onClick={() => setSource('daemon')}
            style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
          >
            <IconServer size={13} />
            XKeen Route Daemon
          </button>
          <button
            className={`btn btn-sm ${source === 'mihomo' ? 'btn-primary' : 'btn-secondary'}`}
            onClick={() => setSource('mihomo')}
            style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
          >
            <IconSettings size={13} />
            Mihomo Core (Ядро)
          </button>
        </div>

        <div className="logs-filters">
          <input
            type="text"
            className="input-text logs-search"
            placeholder="Поиск в логах..."
            value={filterQuery}
            onChange={(e) => setFilterQuery(e.target.value)}
          />

          <div className="logs-level-pills">
            <button
              type="button"
              className={`logs-pill ${filterLevel === 'all' ? 'active' : ''}`}
              onClick={() => setFilterLevel('all')}
            >
              Все <span className="logs-pill-badge tabular-nums">{countAll}</span>
            </button>
            <button
              type="button"
              className={`logs-pill logs-pill-info ${filterLevel === 'info' ? 'active' : ''}`}
              onClick={() => setFilterLevel('info')}
            >
              <span className="diagnostic-status-dot ok" /> INFO <span className="logs-pill-badge tabular-nums">{countInfo}</span>
            </button>
            <button
              type="button"
              className={`logs-pill logs-pill-warn ${filterLevel === 'warn' ? 'active' : ''}`}
              onClick={() => setFilterLevel('warn')}
            >
              <span className="diagnostic-status-dot warn" /> WARN <span className="logs-pill-badge tabular-nums">{countWarn}</span>
            </button>
            <button
              type="button"
              className={`logs-pill logs-pill-error ${filterLevel === 'error' ? 'active' : ''}`}
              onClick={() => setFilterLevel('error')}
            >
              <span className="diagnostic-status-dot fail" /> ERROR <span className="logs-pill-badge tabular-nums">{countErr}</span>
            </button>
          </div>

          <button
            className={`btn btn-sm ${paused ? 'btn-warn' : 'btn-secondary'}`}
            onClick={() => setPaused(!paused)}
            title={paused ? 'Возобновить автоскролл' : 'Приостановить поток'}
          >
            {paused ? 'Продолжить' : 'Пауза'}
          </button>

          <a
            href="/api/logs/download"
            download="xkeen-route.log"
            className="btn btn-sm btn-secondary"
            title="Скачать полный лог"
          >
            Скачать
          </a>

          <button
            className="btn btn-sm btn-secondary"
            onClick={handleClear}
            title="Очистить лог"
            style={{ display: 'inline-flex', alignItems: 'center', gap: 5 }}
          >
            <IconTrash size={13} />
            Очистить
          </button>
        </div>
      </div>

      {/* Терминал вывода логов */}
      <div className="logs-terminal" ref={terminalRef}>
        {loading && lines.length === 0 ? (
          <div className="logs-loading">Загрузка журнала событий…</div>
        ) : filteredLines.length === 0 ? (
          <div className="logs-empty muted">(Логи отсутствуют или отфильтрованы)</div>
        ) : (
          filteredLines.map((line, idx) => {
            const isErr = line.toLowerCase().includes('error') || line.includes('❌') || line.includes('🔴')
            const isWarn = line.toLowerCase().includes('warn') || line.includes('⚠️') || line.includes('🟡')
            const isSuccess = line.includes('✓') || line.includes('🟢')

            let lineClass = 'log-line'
            if (isErr) lineClass += ' log-error'
            else if (isWarn) lineClass += ' log-warn'
            else if (isSuccess) lineClass += ' log-success'

            return (
              <div key={idx} className={lineClass}>
                {line}
              </div>
            )
          })
        )}
      </div>

      <div className="logs-status-bar muted">
        <span>Источник: <b>{source === 'daemon' ? `xkeen-route (порт ${window.location.port || '1001'})` : 'Mihomo Core (REST API)'}</b></span>
        <span className="tabular-nums">Отображается строк: <b>{filteredLines.length}</b> из {lines.length}</span>
        {paused && <span className="logs-paused-badge">Поток на паузе</span>}
      </div>
    </div>
  )
}
