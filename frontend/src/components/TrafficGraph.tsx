import { useEffect, useState, useRef } from 'react'
import { apiGet, apiPost } from '../api'
import { IconActivity, IconRefresh } from './ui/Icons'
import { HelpTip } from './ui/HelpTip'

interface TrafficGraphProps {
  notify?: (msg: string, error?: boolean) => void
}

interface SpeedPair {
  down: number
  up: number
  estimated?: boolean
  source?: string
  bytes?: number
  active?: boolean
}

interface TrafficHistoryPoint {
  direct?: SpeedPair
  proxy?: SpeedPair
  whitelist?: SpeedPair
  down?: number
  up?: number
}

interface TrafficPayload {
  direct?: SpeedPair
  proxy?: SpeedPair
  whitelist?: SpeedPair
  total?: SpeedPair
  whitelist_active?: boolean
  whitelist_bytes?: number
  direct_bytes?: number
  proxy_bytes?: number
  down?: number
  up?: number
  history?: TrafficHistoryPoint[]
}

interface TrafficHistoryItem {
  timestamp: number
  directDown: number
  directUp: number
  tunnelDown: number
  tunnelUp: number
}

function formatSpeed(bytesPerSec: number): string {
  if (bytesPerSec < 1024) return `${bytesPerSec} B/s`
  if (bytesPerSec < 1024 * 1024) return `${(bytesPerSec / 1024).toFixed(1)} KB/s`
  if (bytesPerSec < 1024 * 1024 * 1024) return `${(bytesPerSec / (1024 * 1024)).toFixed(2)} MB/s`
  return `${(bytesPerSec / (1024 * 1024 * 1024)).toFixed(2)} GB/s`
}

function formatSpeedMbps(bytesPerSec: number): string {
  if (!bytesPerSec || bytesPerSec <= 0) return '0.00 Mbit/s'
  const bitsPerSec = bytesPerSec * 8
  const mbps = bitsPerSec / 1000000
  if (mbps < 0.01) {
    const kbps = bitsPerSec / 1000
    if (kbps < 1) return `${bitsPerSec.toFixed(0)} bit/s`
    return `${kbps.toFixed(1)} kbit/s`
  }
  return `${mbps.toFixed(2)} Mbit/s`
}

function formatTimestamp(ts: number): string {
  const d = new Date(ts)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
}

function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`
}

export default function TrafficGraph({ notify }: TrafficGraphProps = {}) {
  const [history, setHistory] = useState<TrafficHistoryItem[]>(() => {
    const now = Date.now()
    return Array.from({ length: 60 }, (_, i) => ({
      timestamp: now - (59 - i) * 1000,
      directDown: 0,
      directUp: 0,
      tunnelDown: 0,
      tunnelUp: 0,
    }))
  })

  const [currentDirect, setCurrentDirect] = useState<SpeedPair>({ down: 0, up: 0 })
  const [currentProxy, setCurrentProxy] = useState<SpeedPair>({ down: 0, up: 0 })
  const [currentWhitelist, setCurrentWhitelist] = useState<SpeedPair>({ down: 0, up: 0 })
  const [isWhitelistActive, setIsWhitelistActive] = useState(false)
  const [whitelistBytes, setWhitelistBytes] = useState(0)
  const [proxyBytes, setProxyBytes] = useState(0)
  const [directBytes, setDirectBytes] = useState(0)
  const [peakDirect, setPeakDirect] = useState(0)
  const [peakTunnel, setPeakTunnel] = useState(0)
  const [isDirectEstimated, setIsDirectEstimated] = useState(false)
  const [resettingTarget, setResettingTarget] = useState<string | null>(null)

  const handleResetTraffic = async (target: 'direct' | 'vps' | 'whitelist', label: string) => {
    if (!window.confirm(`Сбросить накопленный трафик (${label}) в 0?`)) {
      return
    }
    setResettingTarget(target)
    try {
      const res = await apiPost<{ status: string; direct_bytes?: number; proxy_bytes?: number; whitelist_bytes?: number }>(
        `traffic/reset?target=${target}`,
        {}
      )
      if (target === 'direct') {
        setDirectBytes(res.direct_bytes ?? 0)
      } else if (target === 'vps') {
        setProxyBytes(res.proxy_bytes ?? 0)
      } else if (target === 'whitelist') {
        setWhitelistBytes(res.whitelist_bytes ?? 0)
      }
      notify?.(`Счётчик трафика (${label}) сброшен`)
    } catch (e: any) {
      notify?.(`Ошибка сброса: ${e?.message || e}`, true)
    } finally {
      setResettingTarget(null)
    }
  }

  // Режим отображения: 'down' (входящий) | 'up' (исходящий) | 'both' (сумма)
  const [metricMode, setMetricMode] = useState<'down' | 'up' | 'both'>('down')

  const activeRef = useRef(true)
  const initialHistoryLoaded = useRef(false)

  useEffect(() => {
    activeRef.current = true
    let inFlight = false

    const poll = async () => {
      if ((document.hidden && initialHistoryLoaded.current) || inFlight) return
      inFlight = true
      try {
        const data = await apiGet<TrafficPayload>('traffic/poll')
        if (!activeRef.current || !data) return

        const wlActive = Boolean(data.whitelist_active ?? data.whitelist?.active)
        const dDown = data.direct?.down ?? 0
        const dUp = data.direct?.up ?? 0
        const pDown = data.proxy?.down ?? 0
        const pUp = data.proxy?.up ?? 0
        const wlDown = data.whitelist?.down ?? (wlActive ? (data.down ?? 0) : 0)
        const wlUp = data.whitelist?.up ?? (wlActive ? (data.up ?? 0) : 0)

        const activeTunnelDown = wlActive ? wlDown : (data.proxy?.down ?? data.down ?? 0)
        const activeTunnelUp = wlActive ? wlUp : (data.proxy?.up ?? data.up ?? 0)

        setIsWhitelistActive(wlActive)
        setCurrentWhitelist({ down: wlDown, up: wlUp })
        setCurrentProxy({ down: pDown, up: pUp })
        setCurrentDirect({ down: dDown, up: dUp, estimated: data.direct?.estimated, source: data.direct?.source })
        setIsDirectEstimated(Boolean(data.direct?.estimated))

        if (typeof data.whitelist_bytes === 'number') {
          setWhitelistBytes(data.whitelist_bytes)
        }
        if (typeof data.proxy_bytes === 'number') {
          setProxyBytes(data.proxy_bytes)
        }
        if (typeof data.direct_bytes === 'number') {
          setDirectBytes(data.direct_bytes)
        }

        setPeakDirect((prev) => Math.max(prev, dDown + dUp))
        setPeakTunnel((prev) => Math.max(prev, activeTunnelDown + activeTunnelUp))

        const now = Date.now()

        if (!initialHistoryLoaded.current && Array.isArray(data.history) && data.history.length > 0) {
          const histLen = data.history.length
          const mapped: TrafficHistoryItem[] = data.history.map((h, idx) => {
            const hWl = Boolean(h.whitelist?.active ?? data.whitelist_active)
            const tDown = hWl ? (h.whitelist?.down ?? h.down ?? 0) : (h.proxy?.down ?? h.down ?? 0)
            const tUp = hWl ? (h.whitelist?.up ?? h.up ?? 0) : (h.proxy?.up ?? h.up ?? 0)
            return {
              timestamp: now - (histLen - 1 - idx) * 1000,
              directDown: h.direct?.down ?? 0,
              directUp: h.direct?.up ?? 0,
              tunnelDown: tDown,
              tunnelUp: tUp,
            }
          })

          let maxD = dDown + dUp
          let maxT = activeTunnelDown + activeTunnelUp
          for (const item of mapped) {
            maxD = Math.max(maxD, item.directDown + item.directUp)
            maxT = Math.max(maxT, item.tunnelDown + item.tunnelUp)
          }
          setPeakDirect((prev) => Math.max(prev, maxD))
          setPeakTunnel((prev) => Math.max(prev, maxT))

          const padLen = Math.max(0, 60 - mapped.length)
          const padded: TrafficHistoryItem[] = Array.from({ length: padLen }, (_, i) => ({
            timestamp: now - (59 - i) * 1000,
            directDown: 0,
            directUp: 0,
            tunnelDown: 0,
            tunnelUp: 0,
          })).concat(mapped)
          setHistory(padded.slice(-60))
          initialHistoryLoaded.current = true
        } else {
          setHistory((prev) => [
            ...prev.slice(1),
            {
              timestamp: now,
              directDown: dDown,
              directUp: dUp,
              tunnelDown: activeTunnelDown,
              tunnelUp: activeTunnelUp,
            },
          ])
        }
      } catch {
        /* игнорируем одиночные ошибки опроса */
      } finally {
        inFlight = false
      }
    }

    poll()
    const interval = setInterval(poll, 1500)
    return () => {
      activeRef.current = false
      clearInterval(interval)
    }
  }, [])

  // Вычисление отображаемого значения в зависимости от режима
  const getValue = (item: TrafficHistoryItem, type: 'direct' | 'tunnel') => {
    if (type === 'direct') {
      if (metricMode === 'down') return item.directDown
      if (metricMode === 'up') return item.directUp
      return item.directDown + item.directUp
    } else {
      if (metricMode === 'down') return item.tunnelDown
      if (metricMode === 'up') return item.tunnelUp
      return item.tunnelDown + item.tunnelUp
    }
  }

  // Стабильное квантование шкалы скорости без скачков и дрожания
  const actualMax = Math.max(
    ...history.map((h) => Math.max(getValue(h, 'direct'), getValue(h, 'tunnel'))),
    0
  )
  const isIdleTraffic = actualMax <= 0

  const getQuantizedMax = (val: number): number => {
    const tiers = [
      4 * 1024,
      8 * 1024,
      16 * 1024,
      32 * 1024,
      64 * 1024,
      128 * 1024,
      256 * 1024,
      512 * 1024,
      1024 * 1024,
      2 * 1024 * 1024,
      5 * 1024 * 1024,
      10 * 1024 * 1024,
      25 * 1024 * 1024,
      50 * 1024 * 1024,
      100 * 1024 * 1024,
      250 * 1024 * 1024,
      500 * 1024 * 1024,
      1024 * 1024 * 1024,
    ]
    for (const t of tiers) {
      if (val <= t) return t
    }
    return Math.ceil(val / (100 * 1024 * 1024)) * 100 * 1024 * 1024
  }

  const maxVal = isIdleTraffic ? 1 : getQuantizedMax(actualMax)

  const width = 640
  const height = 130
  const step = width / (history.length - 1)

  const getPoints = (type: 'direct' | 'tunnel') => {
    return history.map((d, i) => {
      const x = i * step
      const val = getValue(d, type)
      const y = height - (val / maxVal) * (height - 18) - 6
      return { x, y }
    })
  }

  const directPoints = getPoints('direct')
  const tunnelPoints = getPoints('tunnel')

  const lineD = (pts: { x: number; y: number }[]) =>
    pts.reduce((acc, p, i) => `${acc} ${i === 0 ? 'M' : 'L'} ${p.x.toFixed(1)} ${p.y.toFixed(1)}`, '')

  const areaD = (pts: { x: number; y: number }[]) => {
    const l = lineD(pts)
    return `${l} L ${width} ${height} L 0 ${height} Z`
  }

  // Hover Tooltip состояние в стиле KeeneticOS
  const [hoverIndex, setHoverIndex] = useState<number | null>(null)
  const [hoverPos, setHoverPos] = useState<{ x: number; clientX: number } | null>(null)
  const svgWrapperRef = useRef<HTMLDivElement>(null)

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!svgWrapperRef.current) return
    const rect = svgWrapperRef.current.getBoundingClientRect()
    const x = Math.max(0, Math.min(rect.width, e.clientX - rect.left))
    const ratio = rect.width > 0 ? x / rect.width : 0
    const idx = Math.min(history.length - 1, Math.max(0, Math.round(ratio * (history.length - 1))))
    setHoverIndex(idx)
    setHoverPos({ x, clientX: e.clientX })
  }

  const handlePointerLeave = () => {
    setHoverIndex(null)
    setHoverPos(null)
  }

  const hoveredItem = hoverIndex !== null ? history[hoverIndex] : null
  const hoveredDirectUp = hoveredItem ? hoveredItem.directUp : 0
  const hoveredDirectDown = hoveredItem ? hoveredItem.directDown : 0
  const hoveredTunnelUp = hoveredItem ? hoveredItem.tunnelUp : 0
  const hoveredTunnelDown = hoveredItem ? hoveredItem.tunnelDown : 0

  const hoveredTotalUp = hoveredDirectUp + hoveredTunnelUp
  const hoveredTotalDown = hoveredDirectDown + hoveredTunnelDown

  // Вычисление позиции всплывающей карточки с учетом краев контейнера
  const tooltipLeft = hoverPos
    ? Math.max(75, Math.min(svgWrapperRef.current ? svgWrapperRef.current.clientWidth - 75 : hoverPos.x, hoverPos.x))
    : 0

  return (
    <div className="traffic-graph-card card">
      <div className="traffic-graph-header">
        <div className="traffic-graph-title">
          <span className="traffic-icon" aria-hidden="true">
            <IconActivity size={18} />
          </span>
          <div>
            <h3>
              Трафик в реальном времени
              <HelpTip
                text="Скорость трафика напрямую и через активный туннель (VPS или БС); кнопка сброса обнуляет накопленный счётчик"
                label="О каналах трафика"
              />
            </h3>
            {/* Строго два канала: Прямой трафик (всегда) + активный туннель (БС фиолетовый / VPS синий) */}
            <div className="traffic-legend-chips">
              <span className="legend-chip direct">
                <span className="legend-dot green" /> Прямой трафик {isDirectEstimated && <span style={{ opacity: 0.75, fontSize: '0.85em' }}>(оценка)</span>}
              </span>
              {isWhitelistActive ? (
                <span className="legend-chip whitelist">
                  <span className="legend-dot purple" /> Туннель белых списков
                </span>
              ) : (
                <span className="legend-chip proxy">
                  <span className="legend-dot blue" /> Обычные серверы (VPS)
                </span>
              )}
            </div>
          </div>
        </div>

        {/* Переключатель режима: Загрузка / Отдача / Сумма */}
        <div className="traffic-controls">
          <div className="view-toggle" style={{ marginRight: 8 }}>
            <button
              type="button"
              className={`view-toggle-btn ${metricMode === 'down' ? 'active' : ''}`}
              onClick={() => setMetricMode('down')}
              title="Показывать только входящий трафик (загрузка)"
            >
              ↓ Загрузка
            </button>
            <button
              type="button"
              className={`view-toggle-btn ${metricMode === 'up' ? 'active' : ''}`}
              onClick={() => setMetricMode('up')}
              title="Показывать только исходящий трафик (отдача)"
            >
              ↑ Отдача
            </button>
            <button
              type="button"
              className={`view-toggle-btn ${metricMode === 'both' ? 'active' : ''}`}
              onClick={() => setMetricMode('both')}
              title="Показывать суммарную скорость (загрузка + отдача)"
            >
              ↓+↑ Сумма
            </button>
          </div>

          <div className="traffic-stats">
            {/* Канал 1: Прямой трафик — ВСЕГДА отображается */}
            <div
              className="traffic-badge direct tabular-nums"
              title={`Прямой трафик роутера (мимо прокси${isDirectEstimated ? ', оценочный расчёт' : ''})\nНакоплено: ${formatBytes(directBytes)}\nПик: ${formatSpeed(peakDirect)}`}
            >
              <span className="badge-label">
                <span className="legend-dot green" />
                Прямой{isDirectEstimated ? ' (оценка)' : ''}:
              </span>
              <span className="badge-arrow">↓</span>
              <span className="badge-val tabular-nums">{formatSpeed(currentDirect.down)}</span>
              <span className="badge-arrow">↑</span>
              <span className="badge-val tabular-nums">{formatSpeed(currentDirect.up)}</span>
              <button
                type="button"
                className="traffic-reset-btn"
                title={`Сбросить накопленный прямой трафик (${formatBytes(directBytes)})`}
                aria-label="Сбросить накопленный прямой трафик"
                disabled={resettingTarget === 'direct'}
                onClick={(e) => {
                  e.stopPropagation()
                  handleResetTraffic('direct', 'Прямой трафик')
                }}
              >
                <IconRefresh size={11} className={resettingTarget === 'direct' ? 'spin' : undefined} />
              </button>
            </div>

            {/* Канал 2: Проксированный туннель — строго БС или VPS (никогда не оба и без пилюли «Всего») */}
            {isWhitelistActive ? (
              <div
                className="traffic-badge whitelist tabular-nums"
                title={`Туннель белых списков (ноды [БС] с лимитом)\nНакоплено: ${formatBytes(whitelistBytes)}\nПик: ${formatSpeed(peakTunnel)}`}
              >
                <span className="badge-label">
                  <span className="legend-dot purple" />
                  БС:
                </span>
                <span className="badge-arrow">↓</span>
                <span className="badge-val tabular-nums">{formatSpeed(currentWhitelist.down)}</span>
                <span className="badge-arrow">↑</span>
                <span className="badge-val tabular-nums">{formatSpeed(currentWhitelist.up)}</span>
                <button
                  type="button"
                  className="traffic-reset-btn"
                  title={`Сбросить накопленный трафик БС (${formatBytes(whitelistBytes)})`}
                  aria-label="Сбросить накопленный трафик БС"
                  disabled={resettingTarget === 'whitelist'}
                  onClick={(e) => {
                    e.stopPropagation()
                    handleResetTraffic('whitelist', 'Туннель БС')
                  }}
                >
                  <IconRefresh size={11} className={resettingTarget === 'whitelist' ? 'spin' : undefined} />
                </button>
              </div>
            ) : (
              <div
                className="traffic-badge proxy tabular-nums"
                title={`Трафик через серверы VPS (безлимитные)\nНакоплено: ${formatBytes(proxyBytes)}\nПик: ${formatSpeed(peakTunnel)}`}
              >
                <span className="badge-label">
                  <span className="legend-dot blue" />
                  VPS:
                </span>
                <span className="badge-arrow">↓</span>
                <span className="badge-val tabular-nums">{formatSpeed(currentProxy.down)}</span>
                <span className="badge-arrow">↑</span>
                <span className="badge-val tabular-nums">{formatSpeed(currentProxy.up)}</span>
                <button
                  type="button"
                  className="traffic-reset-btn"
                  title={`Сбросить накопленный трафик VPS (${formatBytes(proxyBytes)})`}
                  aria-label="Сбросить накопленный трафик VPS"
                  disabled={resettingTarget === 'vps'}
                  onClick={(e) => {
                    e.stopPropagation()
                    handleResetTraffic('vps', 'VPS трафик')
                  }}
                >
                  <IconRefresh size={11} className={resettingTarget === 'vps' ? 'spin' : undefined} />
                </button>
              </div>
            )}
          </div>
        </div>
      </div>

      <div
        className="traffic-svg-wrapper"
        data-testid="traffic-svg-wrapper"
        ref={svgWrapperRef}
        onPointerMove={handlePointerMove}
        onPointerLeave={handlePointerLeave}
        onPointerOut={handlePointerLeave}
        onMouseMove={(e) => handlePointerMove(e as any)}
        onMouseLeave={handlePointerLeave}
        onMouseOut={handlePointerLeave}
      >
        <svg viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" className="traffic-svg">
          <defs>
            {/* Зелёный градиент прямого трафика (Канал 1) */}
            <linearGradient id="directGrad" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#22c55e" stopOpacity="0.25" />
              <stop offset="100%" stopColor="#22c55e" stopOpacity="0.0" />
            </linearGradient>
            {/* Градиент активного туннеля (Канал 2: фиолетовый БС / синий VPS) */}
            <linearGradient id="tunnelGrad" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor={isWhitelistActive ? "#a855f7" : "#38bdf8"} stopOpacity="0.32" />
              <stop offset="100%" stopColor={isWhitelistActive ? "#a855f7" : "#38bdf8"} stopOpacity="0.0" />
            </linearGradient>
          </defs>

          {/* Сетка графика */}
          <line x1="0" y1={height * 0.25} x2={width} y2={height * 0.25} className="traffic-grid-line" strokeDasharray="3 3" />
          <line x1="0" y1={height * 0.5} x2={width} y2={height * 0.5} className="traffic-grid-line" strokeDasharray="3 3" />
          <line x1="0" y1={height * 0.75} x2={width} y2={height * 0.75} className="traffic-grid-line" strokeDasharray="3 3" />

          {/* Заливки областей */}
          <path d={areaD(directPoints)} fill="url(#directGrad)" />
          <path d={areaD(tunnelPoints)} fill="url(#tunnelGrad)" />

          {/* Зеленая линия прямого трафика (Канал 1: Direct) */}
          <path
            d={lineD(directPoints)}
            fill="none"
            stroke="#22c55e"
            strokeWidth="2.5"
            strokeLinecap="round"
            strokeLinejoin="round"
          />

          {/* Линия активного туннеля (Канал 2: БС фиолетовый / VPS синий) */}
          <path
            d={lineD(tunnelPoints)}
            fill="none"
            stroke={isWhitelistActive ? "#a855f7" : "#38bdf8"}
            strokeWidth="2.5"
            strokeLinecap="round"
            strokeLinejoin="round"
          />

        </svg>

        {/* Идеально круглые HTML-маркеры точек на графике при наведении (без искажения SVG preserveAspectRatio="none") */}
        {hoverIndex !== null && hoverIndex >= 0 && hoverIndex < history.length && (
          <>
            <div
              data-testid="traffic-hover-dot-direct"
              style={{
                position: 'absolute',
                left: `${(directPoints[hoverIndex].x / width) * 100}%`,
                top: `${(directPoints[hoverIndex].y / height) * 100}%`,
                width: 9,
                height: 9,
                borderRadius: '50%',
                background: '#22c55e',
                border: '2px solid #ffffff',
                transform: 'translate(-50%, -50%)',
                pointerEvents: 'none',
                zIndex: 3,
                boxSizing: 'border-box',
              }}
            />
            <div
              data-testid="traffic-hover-dot-tunnel"
              style={{
                position: 'absolute',
                left: `${(tunnelPoints[hoverIndex].x / width) * 100}%`,
                top: `${(tunnelPoints[hoverIndex].y / height) * 100}%`,
                width: 9,
                height: 9,
                borderRadius: '50%',
                background: isWhitelistActive ? '#a855f7' : '#38bdf8',
                border: '2px solid #ffffff',
                transform: 'translate(-50%, -50%)',
                pointerEvents: 'none',
                zIndex: 3,
                boxSizing: 'border-box',
              }}
            />
          </>
        )}

        {/* Вертикальная направляющая линия */}
        {hoverPos && (
          <div
            className="traffic-hover-guide"
            style={{ left: hoverPos.x }}
          />
        )}

        {/* Интерактивный тултип в стиле KeeneticOS */}
        {hoverPos && hoveredItem && (
          <div
            className="traffic-tooltip"
            style={{ left: tooltipLeft }}
          >
            <div className="traffic-tooltip-time">
              {formatTimestamp(hoveredItem.timestamp)}
            </div>
            <div className="traffic-tooltip-row">
              <span className="traffic-tooltip-arrow-down">↓</span>
              <span>Приём:</span>
              <span className="traffic-tooltip-val">
                {formatSpeedMbps(hoveredTotalDown)}
              </span>
            </div>
            <div className="traffic-tooltip-row">
              <span className="traffic-tooltip-arrow-up">↑</span>
              <span>Передача:</span>
              <span className="traffic-tooltip-val">
                {formatSpeedMbps(hoveredTotalUp)}
              </span>
            </div>
          </div>
        )}

        {/* Бейджи шкалы скорости (HTML оверлей — без горизонтального растяжения) */}
        {!hoverPos && (
          isIdleTraffic ? (
            <div className="traffic-scale-badge idle tabular-nums" data-testid="traffic-scale-idle">
              <span className="traffic-scale-text-dim">0 B/s</span>
            </div>
          ) : (
            <>
              <div className="traffic-scale-badge top tabular-nums">
                <span className="traffic-scale-text">{formatSpeed(maxVal)}</span>
              </div>
              <div className="traffic-scale-badge mid tabular-nums">
                <span className="traffic-scale-text-dim">{formatSpeed(maxVal * 0.5)}</span>
              </div>
            </>
          )
        )}
      </div>
    </div>
  )
}


