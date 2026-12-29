import { useEffect, useMemo, useState, useRef } from 'react'
import { apiGet, apiPost, getWsUrl } from '../api'
import { IconServer, IconSettings, IconTrash } from './ui/Icons'
import { getErrorMessage } from '../utils/errorMessage'

interface LogsViewerProps {
  notify: (msg: string, error?: boolean) => void
}

export function isErrorLogLine(line: string): boolean {
  const lower = line.toLowerCase()
  return (
    /\b(error|err|fatal|panic|crit)\b/.test(lower) ||
    /level=(error|err|fatal)\b/.test(lower) ||
    line.includes('❌') ||
    line.includes('🔴')
  )
}

export function isWarnLogLine(line: string): boolean {
  const lower = line.toLowerCase()
  return /\bwarn(ing)?\b/.test(lower) || /level=warn(ing)?\b/.test(lower) || line.includes('⚠️') || line.includes('🟡')
}

export function isInfoLogLine(line: string): boolean {
  const lower = line.toLowerCase()
  return /\binfo\b/.test(lower) || /level=info\b/.test(lower) || line.includes('✓') || line.includes('🟢')
}

export default function LogsViewer({ notify }: LogsViewerProps) {
  const [source, setSource] = useState<'daemon' | 'mihomo'>('daemon')
  const [lines, setLines] = useState<string[]>([])
  const [loading, setLoading] = useState<boolean>(true)
  const [paused, setPaused] = useState<boolean>(false)
  const [filterLevel, setFilterLevel] = useState<'all' | 'error' | 'warn' | 'info'>('all')
  const [filterQuery, setFilterQuery] = useState<string>('')
  const [wsState, setWsState] = useState<'connected' | 'reconnecting' | 'disconnected'>('connected')
  const [pollStale, setPollStale] = useState<boolean>(false)
  const terminalRef = useRef<HTMLDivElement>(null)
  const pausedRef = useRef<boolean>(paused)
  const scrollRafRef = useRef<number | null>(null)

  useEffect(() => {
    pausedRef.current = paused
  }, [paused])

  // Загрузка логов демона или Mihomo
  useEffect(() => {
    let ws: WebSocket | null = null
    let reconnectTimer: ReturnType<typeof setTimeout> | null = null
    let reconnectDelayMs = 3000
    let active = true
    let inFlight = false
    let hadWsDisconnect = false
    const controller = new AbortController()

    setWsState('connected')
    setPollStale(false)

    const detachWs = (socket: WebSocket | null) => {
      if (!socket) return
      socket.onopen = null
      socket.onmessage = null
      socket.onerror = null
      socket.onclose = null
    }

    const catchUpDaemonLogs = async () => {
      if (!active || source !== 'daemon' || pausedRef.current) return
      try {
        const res = await apiGet<{ text: string }>('logs?lines=100', controller.signal)
        if (!active || pausedRef.current) return
        const fresh = res.text ? res.text.split('\n') : []
        if (fresh.length > 0) {
          setLines(fresh.slice(-500))
        }
      } catch {
        // Игнорируем ошибку догрузки, поток WS уже подключен
      }
    }

    const scheduleReconnect = () => {
      if (!active || source !== 'daemon') return
      hadWsDisconnect = true
      setWsState('reconnecting')
      if (reconnectTimer) clearTimeout(reconnectTimer)
      const delay = reconnectDelayMs
      reconnectDelayMs = Math.min(reconnectDelayMs * 2, 30_000)
      reconnectTimer = setTimeout(() => {
        reconnectTimer = null
        if (!active || source !== 'daemon') return
        if (document.hidden) {
          scheduleReconnect()
          return
        }
        connectWs()
      }, delay)
    }

    const connectWs = () => {
      if (!active || source !== 'daemon') return
      if (document.hidden) {
        scheduleReconnect()
        return
      }
      if (ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) {
        return
      }
      try {
        const wsUrl = getWsUrl('logs/ws?lines=0')
        const socket = new WebSocket(wsUrl)
        ws = socket
        socket.onopen = () => {
          if (!active) return
          reconnectDelayMs = 3000
          setWsState('connected')
          if (hadWsDisconnect) {
            hadWsDisconnect = false
            void catchUpDaemonLogs()
          }
        }
        socket.onmessage = (e) => {
          if (!pausedRef.current && active) {
            setLines((prev) => [...prev.slice(-500), String(e.data)])
          }
        }
        socket.onerror = () => {
          if (!active) return
          hadWsDisconnect = true
          setWsState('disconnected')
          if (socket.readyState === WebSocket.OPEN || socket.readyState === WebSocket.CONNECTING) {
            try {
              socket.close()
            } catch {}
          }
        }
        socket.onclose = () => {
          if (ws === socket) ws = null
          if (!active) return
          scheduleReconnect()
        }
      } catch {
        ws = null
        setWsState('disconnected')
        scheduleReconnect()
      }
    }

    const fetchLogs = async (isBackground = false) => {
      if (isBackground && (document.hidden || pausedRef.current)) return
      if (inFlight) return
      inFlight = true
      if (!isBackground) {
        setLoading(true)
      }
      try {
        if (source === 'daemon') {
          const res = await apiGet<{ text: string }>('logs?lines=300', controller.signal)
          if (active) {
            setLines(res.text ? res.text.split('\n') : [])
            setPollStale(false)
          }
          connectWs()
        } else {
          const res = await apiGet<{ text: string }>('logs/mihomo?lines=300', controller.signal)
          if (active && (!isBackground || !pausedRef.current)) {
            setLines(res.text ? res.text.split('\n') : [])
            setPollStale(false)
          }
        }
      } catch (err: unknown) {
        if (active && !controller.signal.aborted) {
          if (isBackground) {
            setPollStale(true)
          } else {
            const msg = err instanceof Error ? err.message : String(err)
            notify('Ошибка загрузки логов: ' + msg, true)
          }
          if (source === 'daemon') {
            scheduleReconnect()
          }
        }
      } finally {
        inFlight = false
        if (active && !isBackground) setLoading(false)
      }
    }

    const handleVisibilityChange = () => {
      if (!active || document.hidden) return
      if (source === 'daemon') {
        if (!ws || ws.readyState === WebSocket.CLOSED) {
          if (reconnectTimer) {
            clearTimeout(reconnectTimer)
            reconnectTimer = null
          }
          reconnectDelayMs = 3000
          connectWs()
        }
      } else {
        void fetchLogs(true)
      }
    }

    document.addEventListener('visibilitychange', handleVisibilityChange)
    void fetchLogs(false)

    // Периодический опрос для Mihomo логов
    const interval = source === 'mihomo' ? setInterval(() => void fetchLogs(true), 3000) : null

    return () => {
      active = false
      document.removeEventListener('visibilitychange', handleVisibilityChange)
      controller.abort()
      if (reconnectTimer) clearTimeout(reconnectTimer)
      if (ws) {
        detachWs(ws)
        ws.close()
        ws = null
      }
      if (interval) clearInterval(interval)
    }
  }, [source, notify])

  // Автопрокрутка вниз при новых строках через rAF (без синхронного layout thrashing на каждом сообщении WS)
  useEffect(() => {
    if (paused || !terminalRef.current) return
    if (scrollRafRef.current !== null) {
      cancelAnimationFrame(scrollRafRef.current)
    }
    scrollRafRef.current = requestAnimationFrame(() => {
      scrollRafRef.current = null
      if (terminalRef.current) {
        terminalRef.current.scrollTop = terminalRef.current.scrollHeight
      }
    })
    return () => {
      if (scrollRafRef.current !== null) {
        cancelAnimationFrame(scrollRafRef.current)
        scrollRafRef.current = null
      }
    }
  }, [lines, paused])

  const handleClear = async () => {
    if (source === 'daemon') {
      try {
        await apiPost('logs/clear', {})
        setLines([])
        notify('Журнал очищен')
      } catch (err: unknown) {
        notify('Ошибка очистки лога: ' + getErrorMessage(err), true)
      }
    } else {
      try {
        await apiPost('logs/mihomo/clear', {})
        setLines([])
        notify('Журнал Mihomo очищен')
      } catch (err: unknown) {
        notify('Ошибка очистки лога Mihomo: ' + getErrorMessage(err), true)
      }
    }
  }

  // Мемоизированная классификация и подсчёт строк (один проход вместо 4+ regex-сканов на рендер)
  const classifiedLines = useMemo(() => {
    let all = 0
    let err = 0
    let warn = 0
    let info = 0
    const items: Array<{ text: string; lower: string; isErr: boolean; isWarn: boolean; isInfo: boolean; lineClass: string }> = []
    for (const line of lines) {
      if (!line.trim()) continue
      all++
      const isErr = isErrorLogLine(line)
      const isWarn = isWarnLogLine(line)
      const isInfo = isInfoLogLine(line)
      const isSuccess = line.includes('✓') || line.includes('🟢')
      if (isErr) err++
      if (isWarn) warn++
      if (isInfo) info++
      let lineClass = 'log-line'
      if (isErr) lineClass += ' log-error'
      else if (isWarn) lineClass += ' log-warn'
      else if (isSuccess) lineClass += ' log-success'
      items.push({ text: line, lower: line.toLowerCase(), isErr, isWarn, isInfo, lineClass })
    }
    return { items, countAll: all, countErr: err, countWarn: warn, countInfo: info }
  }, [lines])

  const { countAll, countErr, countWarn, countInfo } = classifiedLines

  const filteredLines = useMemo(() => {
    const q = filterQuery.trim().toLowerCase()
    return classifiedLines.items.filter((item) => {
      if (q && !item.lower.includes(q)) return false
      if (filterLevel === 'error') return item.isErr
      if (filterLevel === 'warn') return item.isWarn
      if (filterLevel === 'info') return item.isInfo
      return true
    })
  }, [classifiedLines.items, filterQuery, filterLevel])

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

          {source === 'daemon' && (
            <a
              href="/api/logs/download"
              download="xkeen-route.log"
              className="btn btn-sm btn-secondary"
              title="Скачать полный лог демона"
            >
              Скачать
            </a>
          )}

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
          filteredLines.map((item, idx) => (
            <div key={idx} className={item.lineClass}>
              {item.text}
            </div>
          ))
        )}
      </div>

      <div className="logs-status-bar muted">
        <span>Источник: <b>{source === 'daemon' ? `xkeen-route (порт ${window.location.port || '1001'})` : 'Mihomo Core (REST API)'}</b></span>
        <span className="tabular-nums">Отображается строк: <b>{filteredLines.length}</b> из {lines.length}</span>
        {source === 'daemon' && wsState !== 'connected' && (
          <span
            className="logs-ws-status-badge"
            data-testid="logs-ws-status"
            style={{
              padding: '2px 8px',
              borderRadius: 999,
              fontSize: 11,
              fontWeight: 600,
              background: wsState === 'reconnecting' ? 'rgba(245, 158, 11, 0.16)' : 'rgba(239, 68, 68, 0.16)',
              color: wsState === 'reconnecting' ? '#fbbf24' : '#f87171',
              border: `1px solid ${wsState === 'reconnecting' ? 'rgba(245, 158, 11, 0.4)' : 'rgba(239, 68, 68, 0.4)'}`,
            }}
          >
            {wsState === 'reconnecting' ? 'Переподключение потока…' : 'Поток отключён'}
          </span>
        )}
        {source === 'mihomo' && pollStale && (
          <span
            className="logs-ws-status-badge"
            data-testid="logs-poll-stale"
            style={{
              padding: '2px 8px',
              borderRadius: 999,
              fontSize: 11,
              fontWeight: 600,
              background: 'rgba(245, 158, 11, 0.16)',
              color: '#fbbf24',
              border: '1px solid rgba(245, 158, 11, 0.4)',
            }}
          >
            Нет связи с ядром — показаны устаревшие логи
          </span>
        )}
        {paused && <span className="logs-paused-badge">Поток на паузе</span>}
      </div>
    </div>
  )
}
