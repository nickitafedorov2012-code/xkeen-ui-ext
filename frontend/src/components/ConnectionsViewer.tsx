import { useEffect, useState, useRef, useCallback, useMemo } from 'react'
import { apiGet, apiPost, apiDelete } from '../api'
import { ToggleSwitch } from './ui/ToggleSwitch'
import { HelpTip } from './ui/HelpTip'
import {
  IconActivity,
  IconPlus,
  IconRefresh,
  IconRoute,
  IconStop,
  IconTrash,
  IconZap,
} from './ui/Icons'
import { getErrorMessage } from '../utils/errorMessage'
import {
  formatBytes,
  parseHostPort,
  registrableDomain,
  extractCleanDomain,
  detectAppFromConn,
  type ConnectionItem,
  type ForceProxyModalState,
} from './connections/connectionUtils'
import { ForceProxyModal } from './connections/ForceProxyModal'

export {
  parseHostPort,
  registrableDomain,
  extractCleanDomain,
  detectAppFromConn,
  type ConnectionMetadata,
  type ConnectionItem,
  type ParsedHostPort,
} from './connections/connectionUtils'

interface ConnectionsResponse {
  downloadTotal: number
  uploadTotal: number
  connections: ConnectionItem[]
}

interface ConnectionsViewerProps {
  notify: (msg: string, error?: boolean) => void
}

export default function ConnectionsViewer({ notify }: ConnectionsViewerProps) {
  const [connections, setConnections] = useState<ConnectionItem[]>([])
  const [closedConnections, setClosedConnections] = useState<ConnectionItem[]>([])
  const [downloadTotal, setDownloadTotal] = useState(0)
  const [uploadTotal, setUploadTotal] = useState(0)
  const [loading, setLoading] = useState(true)
  const [autoRefresh, setAutoRefresh] = useState(true)
  const [search, setSearch] = useState('')
  const [sortBy, setSortBy] = useState<'traffic' | 'download' | 'upload' | 'time'>('traffic')
  const [filterTab, setFilterTab] = useState<'all' | 'active' | 'proxy' | 'direct' | 'closed'>('all')
  const [groupByApp, setGroupByApp] = useState(false)

  // Имена устройств локальной сети (IP -> имя)
  const [deviceNames, setDeviceNames] = useState<Record<string, string>>({})
  // Списки проксируемых и direct доменов
  const [forceDomains, setForceDomains] = useState<string[]>([])
  const [directDomains, setDirectDomains] = useState<string[]>([])
  const [busyDirectHost, setBusyDirectHost] = useState<string | null>(null)

  // Состояние модального окна «Жестко отправить в прокси»
  const [modal, setModal] = useState<ForceProxyModalState>({
    isOpen: false,
    rawHost: '',
    targetDomain: '',
    rootDomain: '',
    fullHost: '',
    clientIp: '',
    clientName: '',
    scope: 'global',
    closeCurrent: true,
    submitting: false,
  })

  const activeRef = useRef(true)
  const prevActiveMapRef = useRef<Map<string, ConnectionItem>>(new Map())

  // Загрузка вспомогательных данных (устройства и списки доменов)
  const loadAuxData = useCallback(async (signal?: AbortSignal) => {
    try {
      const [devRes, domRes] = await Promise.allSettled([
        apiGet<{ devices: Array<{ ip: string; name: string }> }>('devices', signal),
        apiGet<{ direct: string[]; force: string[] }>('domains', signal),
      ])
      if (signal?.aborted) return
      if (devRes.status === 'fulfilled' && Array.isArray(devRes.value?.devices)) {
        const map: Record<string, string> = {}
        for (const d of devRes.value.devices) {
          if (d?.ip && d?.name) map[d.ip] = d.name
        }
        setDeviceNames(map)
      }
      if (domRes.status === 'fulfilled' && domRes.value) {
        if (Array.isArray(domRes.value.force)) setForceDomains(domRes.value.force.map((d) => String(d).toLowerCase()))
        if (Array.isArray(domRes.value.direct)) setDirectDomains(domRes.value.direct.map((d) => String(d).toLowerCase()))
      }
    } catch {
      // Игнорируем ошибки фоновой загрузки доп. данных
    }
  }, [])

  useEffect(() => {
    const controller = new AbortController()
    void loadAuxData(controller.signal)
    return () => controller.abort()
  }, [loadAuxData])

  const inFlightRef = useRef(false)
  const pollControllerRef = useRef<AbortController | null>(null)
  const [pollStale, setPollStale] = useState(false)
  const [limit, setLimit] = useState(50)
  const PAGE = 50

  useEffect(() => {
    setLimit(50)
  }, [filterTab, search, sortBy, groupByApp])

  // Загрузка активных соединений и расчёт истории закрытых (сериализация по inFlightRef защищает prevActiveMapRef)
  const loadData = useCallback(async (isManual = false) => {
    if (!isManual && document.hidden) return
    if (inFlightRef.current) return
    inFlightRef.current = true
    const controller = new AbortController()
    pollControllerRef.current = controller
    try {
      if (isManual) setLoading(true)
      const res = await apiGet<ConnectionsResponse>('connections', controller.signal)
      if (!activeRef.current || controller.signal.aborted) return
      setPollStale(false)

      const live = Array.isArray(res?.connections) ? res.connections : []
      setConnections(live)
      setDownloadTotal(res?.downloadTotal || 0)
      setUploadTotal(res?.uploadTotal || 0)

      // Вычисляем только что закрывшиеся соединения
      const currentIds = new Set(live.map((c) => c.id))
      const newlyClosed: ConnectionItem[] = []
      const now = Date.now()

      for (const [id, item] of prevActiveMapRef.current.entries()) {
        if (!currentIds.has(id)) {
          newlyClosed.push({
            ...item,
            isClosed: true,
            closedAt: now,
          })
        }
      }

      if (newlyClosed.length > 0) {
        setClosedConnections((prev) => {
          const merged = [...newlyClosed, ...prev]
          // Ограничиваем историю 150 последними закрытыми сессиями
          return merged.slice(0, 150)
        })
      }

      // Обновляем карту активных ID для следующего цикла
      const nextMap = new Map<string, ConnectionItem>()
      for (const c of live) {
        nextMap.set(c.id, c)
      }
      prevActiveMapRef.current = nextMap
    } catch (e: unknown) {
      if (!activeRef.current || controller.signal.aborted) return
      setPollStale(true)
      if (isManual) {
        const msg = e instanceof Error ? e.message : String(e)
        notify('Ошибка загрузки соединений: ' + msg, true)
      }
    } finally {
      if (pollControllerRef.current === controller) {
        pollControllerRef.current = null
      }
      inFlightRef.current = false
      if (isManual && activeRef.current) setLoading(false)
    }
  }, [notify])

  useEffect(() => {
    activeRef.current = true
    void loadData(true)
    let interval: ReturnType<typeof setInterval> | null = null
    if (autoRefresh) {
      interval = setInterval(() => {
        if (document.hidden) return
        void loadData(false)
      }, 2500)
    }
    return () => {
      activeRef.current = false
      pollControllerRef.current?.abort()
      if (interval) clearInterval(interval)
    }
  }, [loadData, autoRefresh])

  const handleCloseAll = async () => {
    if (!window.confirm('Закрыть все активные сетевые соединения?')) return
    try {
      await apiDelete('connections')
      notify('Все соединения закрыты')
      loadData(false)
    } catch (e: unknown) {
      notify('Ошибка закрытия соединений: ' + getErrorMessage(e), true)
    }
  }

  const handleCloseOne = async (id: string) => {
    try {
      await apiDelete(`connections/${encodeURIComponent(id)}`)
      setConnections((prev) => prev.filter((c) => c.id !== id))
      notify('Соединение разорвано')
    } catch (e: unknown) {
      notify('Ошибка: ' + getErrorMessage(e), true)
    }
  }

  const handleClearClosed = () => {
    setClosedConnections([])
    notify('История завершённых сессий очищена')
  }

  // Открытие модального окна для жесткой отправки в прокси
  const openForceProxyModal = (c?: ConnectionItem) => {
    if (!c) {
      // Ручной ввод
      setModal({
        isOpen: true,
        rawHost: '',
        targetDomain: '',
        rootDomain: '',
        fullHost: '',
        clientIp: '',
        clientName: '',
        scope: 'global',
        closeCurrent: false,
        submitting: false,
      })
      return
    }

    const host = c.metadata.host || c.metadata.destinationIP || ''
    const { host: cleanHost, rootDomain } = extractCleanDomain(host)
    const clientIp = c.metadata.sourceIP || ''
    const clientName = deviceNames[clientIp] || ''

    setModal({
      isOpen: true,
      connectionId: c.id,
      rawHost: host,
      targetDomain: rootDomain || cleanHost,
      rootDomain: rootDomain || cleanHost,
      fullHost: cleanHost,
      clientIp,
      clientName,
      scope: 'global',
      closeCurrent: !c.isClosed,
      submitting: false,
    })
  }

  // Применение принудительного направления в прокси
  const handleForceProxySubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    const domain = modal.targetDomain.trim().toLowerCase()
    if (!domain) {
      notify('Введите домен для направления в прокси', true)
      return
    }

    setModal((prev) => ({ ...prev, submitting: true }))
    try {
      // Баг 136: только атомарный эндпоинт — без запасного read-modify-write `domains` и правил
      // с жёсткой целью. Повтор безопасен: force-add не дублирует уже добавленный домен.
      await apiPost('domains/force-add', {
        domain,
        client_ip: modal.scope === 'device' ? modal.clientIp : undefined,
        close_connection_id: modal.closeCurrent ? modal.connectionId : undefined,
      })

      notify(
        `✓ Домен «${domain}» успешно отправлен жестко в прокси ${
          modal.scope === 'device' ? `для устройства ${modal.clientName || modal.clientIp}` : 'глобально (все устройства)'
        }`
      )

      // Обновляем список force доменов и перезагружаем соединения
      setForceDomains((prev) => (prev.includes(domain) ? prev : [...prev, domain]))
      setModal((prev) => ({ ...prev, isOpen: false, submitting: false }))
      loadData(false)
    } catch (e: unknown) {
      notify('Ошибка отправки в прокси: ' + getErrorMessage(e), true)
      setModal((prev) => ({ ...prev, submitting: false }))
      // Ответ мог потеряться после применения на сервере — показываем фактические списки
      loadAuxData()
    }
  }

  // 1-клик отправка домена соединения в обход (Direct)
  const handleOneClickDirect = async (c: ConnectionItem) => {
    const rawHost = c.metadata.host || c.metadata.destinationIP || ''
    const { host: cleanHost, isIp } = parseHostPort(rawHost)
    if (!cleanHost || isIp) {
      notify('Направление в обход в 1 клик доступно только для доменных имен', true)
      return
    }
    const domain = registrableDomain(cleanHost) || cleanHost
    if (!domain) return
    if (busyDirectHost === domain) return
    setBusyDirectHost(domain)
    try {
      const domRes = await apiGet<{ direct: string[]; force: string[]; revision?: string }>('domains')
      const curDirect = domRes.direct || []
      const curForce = domRes.force || []
      if (!curDirect.some((d) => d.toLowerCase() === domain)) {
        await apiPost('domains', {
          direct: [...curDirect, domain],
          force: curForce.filter((d) => d.toLowerCase() !== domain),
          ...(domRes.revision !== undefined ? { expected_revision: domRes.revision } : {}),
        })
      }
      if (!c.isClosed) {
        await apiDelete(`connections/${encodeURIComponent(c.id)}`).catch((err) => {
          console.warn('Не удалось закрыть соединение после добавления правила:', err)
        })
      }
      setDirectDomains((prev) => (prev.includes(domain) ? prev : [...prev, domain]))
      setForceDomains((prev) => prev.filter((d) => d !== domain))
      notify(`✓ Домен «${domain}» направлен напрямую (Direct)`)
      loadData(false)
    } catch (e: unknown) {
      notify('Ошибка направления напрямую: ' + (e instanceof Error ? e.message : String(e)), true)
    } finally {
      setBusyDirectHost((prev) => (prev === domain ? null : prev))
    }
  }

  // Проверка: находится ли домен хоста уже в force_domains
  const isHostAlreadyForced = useCallback(
    (rawHost: string): boolean => {
      if (!rawHost) return false
      const { host, rootDomain } = extractCleanDomain(rawHost)
      return (
        forceDomains.includes(host) ||
        forceDomains.includes(rootDomain) ||
        forceDomains.some((fd) => host.endsWith(`.${fd}`))
      )
    },
    [forceDomains]
  )

  // Проверка: находится ли домен хоста уже в direct_domains
  const isHostAlreadyDirect = useCallback(
    (rawHost: string): boolean => {
      if (!rawHost) return false
      const { host, rootDomain } = extractCleanDomain(rawHost)
      return (
        directDomains.includes(host) ||
        directDomains.includes(rootDomain) ||
        directDomains.some((dd) => host.endsWith(`.${dd}`))
      )
    },
    [directDomains]
  )

  // Объединяем активные и завершённые сессии
  const allConnections = useMemo(() => {
    return [...connections, ...closedConnections]
  }, [connections, closedConnections])

  // Фильтрация по табам и поиску
  const filtered = useMemo(() => {
    return allConnections.filter((c) => {
      if (!c) return false
      // Фильтр по типу таба
      const chains = Array.isArray(c.chains) ? c.chains : []
      const isProxy = chains.length > 0 && String(chains[0] || '').toUpperCase() !== 'DIRECT'
      const isDirect = !isProxy

      if (filterTab === 'active' && c.isClosed) return false
      if (filterTab === 'closed' && !c.isClosed) return false
      if (filterTab === 'proxy' && !isProxy) return false
      if (filterTab === 'direct' && !isDirect) return false

      // Поиск
      if (!search.trim()) return true
      const q = search.toLowerCase()
      const host = (c.metadata?.host || '').toLowerCase()
      const srcIp = (c.metadata?.sourceIP || '').toLowerCase()
      const dstIp = (c.metadata?.destinationIP || '').toLowerCase()
      const devName = (deviceNames[c.metadata?.sourceIP || ''] || '').toLowerCase()
      const rule = (c.rule || '').toLowerCase()
      const chainStr = chains.join(' ').toLowerCase()

      return (
        host.includes(q) ||
        srcIp.includes(q) ||
        dstIp.includes(q) ||
        devName.includes(q) ||
        rule.includes(q) ||
        chainStr.includes(q)
      )
    })
  }, [allConnections, filterTab, search, deviceNames])

  // Сортировка
  const sorted = useMemo(() => {
    const copy = [...filtered]
    copy.sort((a, b) => {
      if (sortBy === 'traffic') return (b.download + b.upload) - (a.download + a.upload)
      if (sortBy === 'download') return b.download - a.download
      if (sortBy === 'upload') return b.upload - a.upload
      const timeA = a.closedAt || new Date(a.start).getTime()
      const timeB = b.closedAt || new Date(b.start).getTime()
      return timeB - timeA
    })
    return copy
  }, [filtered, sortBy])

  // Пагинированный срез соединений и мемоизация парсинга хостов/доменов
  const visibleConnections = useMemo(() => sorted.slice(0, limit), [sorted, limit])

  const hostMetaMap = useMemo(() => {
    const map = new Map<string, { isIp: boolean; directKey: string; isForced: boolean; isDirect: boolean }>()
    const sourceList = groupByApp ? sorted : visibleConnections
    for (const c of sourceList) {
      const host = c.metadata?.host || c.metadata?.destinationIP || 'Неизвестно'
      if (map.has(host)) continue
      const parsed = parseHostPort(host)
      const directKey = registrableDomain(parsed.host) || parsed.host
      map.set(host, {
        isIp: parsed.isIp,
        directKey,
        isForced: isHostAlreadyForced(host),
        isDirect: isHostAlreadyDirect(host),
      })
    }
    return map
  }, [groupByApp, sorted, visibleConnections, isHostAlreadyForced, isHostAlreadyDirect])

  // Группировка потоков по приложениям (Live Flow Inspector)
  const groupedApps = useMemo(() => {
    if (!groupByApp) return []
    const map = new Map<string, { app: { name: string; icon: string; category: string }; conns: ConnectionItem[]; download: number; upload: number }>()
    for (const c of sorted) {
      const app = detectAppFromConn(c)
      const existing = map.get(app.name)
      if (existing) {
        existing.conns.push(c)
        existing.download += c.download
        existing.upload += c.upload
      } else {
        map.set(app.name, {
          app,
          conns: [c],
          download: c.download,
          upload: c.upload,
        })
      }
    }
    return Array.from(map.values()).sort((a, b) => (b.download + b.upload) - (a.download + a.upload))
  }, [groupByApp, sorted])

  // Подсчёт количеств для табов
  const counts = useMemo(() => {
    const total = allConnections.length
    const activeCount = connections.length
    const closedCount = closedConnections.length
    const proxyCount = allConnections.filter(
      (c) => Array.isArray(c.chains) && c.chains.length > 0 && String(c.chains[0] ?? '').toUpperCase() !== 'DIRECT'
    ).length
    const directCount = total - proxyCount
    return { total, activeCount, closedCount, proxyCount, directCount }
  }, [allConnections, connections, closedConnections])

  return (
    <div className="connections-view">
      <div className="section-header" style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 12, marginBottom: 16 }}>
        <div>
          <h2 style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
            <IconActivity size={20} />
            Соединения
          </h2>
          <p className="muted" style={{ margin: 0 }}>
            Мониторинг сетевых сессий ядра Mihomo в реальном времени и точечное управление маршрутами.
          </p>
        </div>
        {pollStale && (
          <span
            data-testid="connections-stale-badge"
            style={{
              padding: '4px 10px',
              borderRadius: 999,
              fontSize: 12,
              fontWeight: 600,
              background: 'rgba(245, 158, 11, 0.16)',
              color: '#fbbf24',
              border: '1px solid rgba(245, 158, 11, 0.4)',
            }}
          >
            Нет связи с роутером — показаны устаревшие данные
          </span>
        )}
      </div>

      {/* Метрики (плитки в 1/4 ширины) */}
      <div className="stats-grid four-col">
        <div className="stat-card">
          <div className="stat-label">Активных сессий</div>
          <div className="stat-value tabular-nums">{connections.length}</div>
          <div className="muted small">Открытых сетевых сокетов</div>
        </div>
        <div className="stat-card">
          <div className="stat-label">Всего скачано (Down)</div>
          <div className="stat-value down-color tabular-nums">{formatBytes(downloadTotal)}</div>
          <div className="muted small">Входящий трафик сессий</div>
        </div>
        <div className="stat-card">
          <div className="stat-label">Всего отдано (Up)</div>
          <div className="stat-value up-color tabular-nums">{formatBytes(uploadTotal)}</div>
          <div className="muted small">Исходящий трафик сессий</div>
        </div>
        <div className="stat-card">
          <div className="stat-label">В таблице</div>
          <div className="stat-value tabular-nums" style={{ color: 'var(--accent)' }}>
            {sorted.length}
          </div>
          <div className="muted small">{search ? 'С учётом поиска' : 'Все соединения'}</div>
        </div>
      </div>

      {/* Панель фильтров и управления */}
      <div className="card toolbar-card">
        {/* Сегментированные вкладки-фильтры */}
        <div className="conn-filter-tabs">
          <button
            type="button"
            className={`conn-tab-btn ${filterTab === 'all' ? 'active' : ''}`}
            onClick={() => setFilterTab('all')}
          >
            <IconActivity size={13} />
            Все соединения <span className="tab-count tabular-nums">{counts.total}</span>
          </button>
          <button
            type="button"
            className={`conn-tab-btn ${filterTab === 'active' ? 'active' : ''}`}
            onClick={() => setFilterTab('active')}
          >
            <span className="conn-dot conn-dot-active" /> Активные <span className="tab-count tabular-nums">{counts.activeCount}</span>
          </button>
          <button
            type="button"
            className={`conn-tab-btn ${filterTab === 'proxy' ? 'active' : ''}`}
            onClick={() => setFilterTab('proxy')}
          >
            <IconZap size={13} />
            Через прокси <span className="tab-count tabular-nums">{counts.proxyCount}</span>
          </button>
          <button
            type="button"
            className={`conn-tab-btn ${filterTab === 'direct' ? 'active' : ''}`}
            onClick={() => setFilterTab('direct')}
          >
            <IconRoute size={13} />
            Прямые (DIRECT) <span className="tab-count tabular-nums">{counts.directCount}</span>
          </button>
          <HelpTip
            text="Принудительно перенаправляет выбранный домен через прокси или напрямую мимо VPN"
            label="О фильтрах прямых и прокси-соединений"
          />
          <button
            type="button"
            className={`conn-tab-btn ${filterTab === 'closed' ? 'active' : ''}`}
            onClick={() => setFilterTab('closed')}
          >
            <span className="conn-dot conn-dot-closed" /> Завершённые <span className="tab-count tabular-nums">{counts.closedCount}</span>
          </button>
        </div>

        <div className="connections-controls">
          <div className="connections-controls-row">
            <input
              type="text"
              className="input-text connections-search"
              placeholder="Поиск по хосту, клиенту (192.168...), назначению или правилу..."
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />

            <div className="controls-group">
              <div className="checkbox-label" style={{ cursor: 'default' }}>
                <ToggleSwitch
                  checked={autoRefresh}
                  onChange={setAutoRefresh}
                  size="sm"
                  label="Автообновление (2.5с)"
                  testId="connections-autorefresh-toggle"
                />
                <span onClick={() => setAutoRefresh((prev) => !prev)} style={{ cursor: 'pointer' }}>
                  Автообновление (2.5с)
                </span>
              </div>

              <select
                className="select editor-select"
                value={sortBy}
                onChange={(e) => {
                  const val = e.target.value
                  if (val === 'traffic' || val === 'download' || val === 'upload' || val === 'time') {
                    setSortBy(val)
                  }
                }}
              >
                <option value="traffic">Сортировка: По объёму трафика (всего)</option>
                <option value="download">Сортировка: По скачиванию</option>
                <option value="upload">Сортировка: По отдаче</option>
                <option value="time">Сортировка: По времени</option>
              </select>
            </div>
          </div>

          <div className="connections-actions-group">
            <button
              type="button"
              className={`btn btn-sm btn-group-apps ${groupByApp ? 'btn-active-app' : 'btn-secondary'}`}
              onClick={() => setGroupByApp((prev) => !prev)}
              title="Инспектор потоков: группировать по приложениям"
              data-testid="connections-group-apps-btn"
              style={{ minWidth: 162, justifyContent: 'center', whiteSpace: 'nowrap' }}
            >
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" style={{ flexShrink: 0 }}>
                <rect x="3" y="3" width="7" height="7" />
                <rect x="14" y="3" width="7" height="7" />
                <rect x="14" y="14" width="7" height="7" />
                <rect x="3" y="14" width="7" height="7" />
              </svg>
              {groupByApp ? 'Группировка: Вкл' : 'По приложениям'}
            </button>
            <div style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
              <button
                type="button"
                className="btn btn-sm btn-subtle-proxy"
                onClick={() => openForceProxyModal()}
                title="Добавить любой домен принудительно в прокси вручную"
              >
                <IconPlus size={13} />
                В прокси по домену
              </button>
              <HelpTip
                text="Принудительно перенаправляет выбранный домен через прокси или напрямую мимо VPN"
                label="О правиле по домену"
              />
            </div>
            <button
              type="button"
              className="btn btn-sm btn-secondary"
              onClick={() => loadData(true)}
              title="Обновить список соединений вручную"
            >
              <IconRefresh size={13} className={loading ? 'spin' : undefined} />
              Обновить
            </button>
            <button
              type="button"
              className="btn btn-sm btn-danger-soft"
              onClick={handleCloseAll}
              disabled={connections.length === 0}
              title="Закрыть все открытые соединения"
            >
              <IconStop size={13} />
              Закрыть все ({connections.length})
            </button>
            {closedConnections.length > 0 && (
              <button
                type="button"
                className="btn btn-sm btn-secondary"
                onClick={handleClearClosed}
                title="Очистить историю завершённых сессий"
              >
                <IconTrash size={13} />
                Очистить завершённые
              </button>
            )}
          </div>
        </div>
      </div>

      {/* Список соединений */}
      {loading && allConnections.length === 0 ? (
        <div className="card loading-placeholder">Загрузка списка соединений…</div>
      ) : sorted.length === 0 ? (
        <div className="card empty-placeholder">
          {search ? 'Соединений по данному запросу не найдено' : 'Подключения в данном разделе отсутствуют'}
        </div>
      ) : groupByApp ? (
        /* РЕЖИМ ГРУППИРОВКИ ПО ПРИЛОЖЕНИЯМ (Live Flow Inspector) */
        <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
          {groupedApps.map(({ app, conns, download, upload }) => (
            <div
              key={app.name}
              className="card"
              style={{
                background: 'rgba(255, 255, 255, 0.02)',
                border: '1px solid var(--border)',
                borderRadius: 10,
                padding: '12px 16px',
              }}
            >
              <div
                style={{
                  display: 'flex',
                  justifyContent: 'space-between',
                  alignItems: 'center',
                  flexWrap: 'wrap',
                  gap: 10,
                  marginBottom: 10,
                  borderBottom: '1px solid rgba(255,255,255,0.06)',
                  paddingBottom: 8,
                }}
              >
                <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                  <span style={{ fontSize: 20 }}>{app.icon}</span>
                  <div>
                    <b style={{ fontSize: 14, color: 'var(--text-bright)' }}>{app.name}</b>
                    <span className="badge" style={{ marginLeft: 8, fontSize: 10, background: 'rgba(255,255,255,0.06)' }}>
                      {app.category}
                    </span>
                    <span className="muted small tabular-nums" style={{ marginLeft: 8, fontSize: 11 }}>
                      {conns.length} сессий
                    </span>
                  </div>
                </div>

                <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap' }}>
                  <span className="tabular-nums" style={{ fontSize: 12, fontFamily: 'monospace', color: '#38bdf8' }}>{formatBytes(download)}</span>
                  <span className="tabular-nums" style={{ fontSize: 12, fontFamily: 'monospace', color: '#a855f7' }}>{formatBytes(upload)}</span>
                  <button
                    type="button"
                    className="btn btn-xs"
                    style={{
                      background: 'rgba(56, 189, 248, 0.15)',
                      color: '#38bdf8',
                      border: '1px solid rgba(56, 189, 248, 0.4)',
                      borderRadius: 6,
                      padding: '3px 8px',
                      fontWeight: 600,
                    }}
                    disabled={busyDirectHost !== null}
                    onClick={() => {
                      if (conns[0]) handleOneClickDirect(conns[0])
                    }}
                    title="Направить домен первого соединения этого приложения напрямую (Direct)"
                  >
                    ⚡ В обход (Direct)
                  </button>
                  <button
                    type="button"
                    className="btn btn-xs btn-force-proxy"
                    style={{ borderRadius: 6, padding: '3px 8px', fontWeight: 600 }}
                    onClick={() => {
                      if (conns[0]) openForceProxyModal(conns[0])
                    }}
                    title="Направить в прокси"
                  >
                    ⚡ В прокси
                  </button>
                </div>
              </div>

              {/* Мини-таблица соединений приложения */}
              <div className="table-responsive">
                <table className="connections-table" style={{ fontSize: 12 }}>
                  <tbody>
                    {conns.slice(0, PAGE).map((c) => {
                      const host = c.metadata?.host || c.metadata?.destinationIP || 'Неизвестно'
                      const chains = Array.isArray(c.chains) ? c.chains : []
                      const isProxy = chains.length > 0 && String(chains[0] || '').toUpperCase() !== 'DIRECT'
                      const hostMeta = hostMetaMap.get(host)
                      const isForced = hostMeta ? hostMeta.isForced : isHostAlreadyForced(host)
                      const isDirect = hostMeta ? hostMeta.isDirect : isHostAlreadyDirect(host)
                      const isIpHost = hostMeta ? hostMeta.isIp : parseHostPort(host).isIp
                      const directKey = hostMeta ? hostMeta.directKey : ''
                      const net = (c.metadata?.network || 'TCP').toLowerCase()
                      return (
                        <tr key={c.id}>
                          <td style={{ width: 60 }}>
                            <span className={`net-badge ${net}`}>{c.metadata?.network || 'TCP'}</span>
                          </td>
                          <td className="host-cell" title={`${host}:${c.metadata?.destinationPort || ''}`}>
                            <span className="host-name">{host}</span>
                            <span className="host-port muted">:{c.metadata?.destinationPort || ''}</span>
                          </td>
                          <td style={{ width: 140 }}>
                            <span className="client-ip">{c.metadata?.sourceIP || '—'}</span>
                          </td>
                          <td style={{ width: 100 }}>
                            <span className="chain-badge">{c.chains?.[0] || 'DIRECT'}</span>
                          </td>
                          <td className="traffic-cell down-color tabular-nums" style={{ width: 90 }}>{formatBytes(c.download)}</td>
                          <td className="traffic-cell up-color tabular-nums" style={{ width: 90 }}>{formatBytes(c.upload)}</td>
                          <td style={{ width: 130, textAlign: 'right' }}>
                            <div style={{ display: 'inline-flex', gap: 6, alignItems: 'center' }}>
                              {isProxy ? (
                                isDirect ? (
                                  <span
                                    className="badge-already-forced"
                                    style={{
                                      background: 'rgba(56, 189, 248, 0.12)',
                                      color: '#38bdf8',
                                      borderColor: 'rgba(56, 189, 248, 0.35)',
                                      padding: '2px 4px',
                                      fontSize: 10,
                                    }}
                                    title="Уже в обходе (Direct)"
                                  >
                                    ✓ В обход
                                  </span>
                                ) : (
                                  <button
                                    type="button"
                                    className="btn btn-xs"
                                    style={{
                                      background: 'rgba(56, 189, 248, 0.12)',
                                      color: '#38bdf8',
                                      border: '1px solid rgba(56, 189, 248, 0.35)',
                                      padding: '2px 5px',
                                      fontSize: 10,
                                      fontWeight: 600,
                                    }}
                                    disabled={isIpHost || busyDirectHost === directKey}
                                    title={isIpHost ? 'Недоступно для IP-адреса без доменного имени' : 'Направить напрямую (Direct)'}
                                    onClick={() => handleOneClickDirect(c)}
                                  >
                                    ⚡ Обход
                                  </button>
                                )
                              ) : isForced ? (
                                <span
                                  className="badge-already-forced"
                                  style={{ padding: '2px 4px', fontSize: 10 }}
                                  title="Уже в прокси"
                                >
                                  ✓ В прокси
                                </span>
                              ) : (
                                <button
                                  type="button"
                                  className="btn btn-xs btn-force-proxy"
                                  style={{ padding: '2px 5px', fontSize: 10 }}
                                  title="Направить в прокси"
                                  onClick={() => openForceProxyModal(c)}
                                >
                                  ⚡ Прокси
                                </button>
                              )}
                              {!c.isClosed && (
                                <button
                                  type="button"
                                  className="btn-icon-danger"
                                  style={{ width: 20, height: 20, fontSize: 10 }}
                                  onClick={() => handleCloseOne(c.id)}
                                >
                                  ✕
                                </button>
                              )}
                            </div>
                          </td>
                        </tr>
                      )
                    })}
                  </tbody>
                </table>
              </div>
            </div>
          ))}
        </div>
      ) : (
        <div className="card table-card">
          <div className="table-responsive">
            <table className="connections-table">
              <thead>
                <tr>
                  <th style={{ width: 70, whiteSpace: 'nowrap' }}>Сеть</th>
                  <th style={{ minWidth: 180 }}>Хост / Назначение</th>
                  <th style={{ minWidth: 120, whiteSpace: 'nowrap' }}>Клиент (IP)</th>
                  <th style={{ minWidth: 140, whiteSpace: 'nowrap' }}>Маршрут / Цепочка</th>
                  <th style={{ minWidth: 110, whiteSpace: 'nowrap' }}>Правило</th>
                  <th
                    style={{ cursor: 'pointer', userSelect: 'none', whiteSpace: 'nowrap' }}
                    onClick={() => setSortBy((prev) => (prev === 'download' ? 'traffic' : 'download'))}
                    title="Сортировка по объёму входящего трафика"
                  >
                    Скачано{sortBy === 'download' ? ' •' : ''}
                  </th>
                  <th
                    style={{ cursor: 'pointer', userSelect: 'none' }}
                    onClick={() => setSortBy((prev) => (prev === 'upload' ? 'traffic' : 'upload'))}
                    title="Сортировка по объёму исходящего трафика"
                  >
                    Отдано{sortBy === 'upload' ? ' •' : ''}
                  </th>
                  <th style={{ width: 160, textAlign: 'center' }}>Действие</th>
                </tr>
              </thead>
              <tbody>
                {visibleConnections.map((c) => {
                  const meta: Partial<ConnectionItem['metadata']> = c.metadata ?? {}
                  const host = meta.host || meta.destinationIP || 'Неизвестно'
                  const client = meta.sourceIP || '—'
                  const clientName = deviceNames[client]
                  const chains = Array.isArray(c.chains) ? c.chains : []
                  const chain = chains.length > 0 ? chains.join(' → ') : 'DIRECT'
                  const hostMeta = hostMetaMap.get(host)
                  const isForced = hostMeta ? hostMeta.isForced : isHostAlreadyForced(host)
                  const isDirect = hostMeta ? hostMeta.isDirect : isHostAlreadyDirect(host)
                  const isIpHost = hostMeta ? hostMeta.isIp : parseHostPort(host).isIp
                  const directKey = hostMeta ? hostMeta.directKey : ''
                  const isProxy = chains.length > 0 && String(chains[0] ?? '').toUpperCase() !== 'DIRECT'
                  const net = String(meta.network || 'tcp')
                  const destPort = meta.destinationPort || '—'

                  return (
                    <tr key={c.id} className={c.isClosed ? 'conn-row-closed' : ''}>
                      <td>
                        <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                          <span
                            className={`conn-dot ${c.isClosed ? 'conn-dot-closed' : 'conn-dot-active'}`}
                            title={c.isClosed ? 'Сессия завершена' : 'Активная сессия'}
                          />
                          <span className={`net-badge ${net.toLowerCase()}`}>
                            {net}
                          </span>
                        </div>
                      </td>
                      <td className="host-cell" title={`${host}:${destPort}`}>
                        <div className="host-name">{host}</div>
                        <div className="host-port muted">:{destPort}</div>
                      </td>
                      <td>
                        <div className="client-cell">
                          <span className="client-ip">{client}</span>
                          {clientName && <span className="client-device-name">{clientName}</span>}
                        </div>
                      </td>
                      <td>
                        <span className="chain-badge" title={chain}>
                          {c.chains?.[0] || 'DIRECT'}
                        </span>
                      </td>
                      <td>
                        <span className="rule-badge" title={c.rulePayload || c.rule}>
                          {c.rule}
                        </span>
                      </td>
                      <td className="traffic-cell down-color tabular-nums">{formatBytes(c.download)}</td>
                      <td className="traffic-cell up-color tabular-nums">{formatBytes(c.upload)}</td>
                      <td style={{ textAlign: 'center' }}>
                        <div style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                          {isForced ? (
                            <span className="badge-already-forced" title="Домен уже принудительно направляется в прокси">
                              ✓ В прокси
                            </span>
                          ) : (
                            <button
                              type="button"
                              className="btn btn-xs btn-force-proxy"
                              title="Жестко отправить домен этого соединения в прокси"
                              onClick={() => openForceProxyModal(c)}
                            >
                              ⚡ В прокси
                            </button>
                          )}
                          {isProxy && (
                            isDirect ? (
                              <span
                                className="badge-already-forced"
                                style={{
                                  background: 'rgba(56, 189, 248, 0.15)',
                                  color: '#38bdf8',
                                  borderColor: 'rgba(56, 189, 248, 0.35)',
                                  borderRadius: 4,
                                  padding: '2px 6px',
                                  fontSize: 11,
                                }}
                                title="Домен уже в списке прямого подключения (Direct)"
                              >
                                ✓ В обход
                              </span>
                            ) : (
                              <button
                                type="button"
                                className="btn btn-xs"
                                style={{
                                  background: 'rgba(56, 189, 248, 0.15)',
                                  color: '#38bdf8',
                                  border: '1px solid rgba(56, 189, 248, 0.35)',
                                  borderRadius: 4,
                                  padding: '2px 6px',
                                  fontSize: 11,
                                  fontWeight: 600,
                                }}
                                disabled={isIpHost || busyDirectHost === directKey}
                                title={isIpHost ? 'Недоступно для IP-адреса без доменного имени' : 'Направить домен в обход прокси (Direct)'}
                                onClick={() => handleOneClickDirect(c)}
                              >
                                ⚡ В обход
                              </button>
                            )
                          )}
                          {!c.isClosed && (
                            <button
                              type="button"
                              className="btn-icon-danger"
                              title="Разорвать активное соединение"
                              onClick={() => handleCloseOne(c.id)}
                            >
                              ✕
                            </button>
                          )}
                        </div>
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
          {sorted.length > limit && (
            <div style={{ padding: '10px 12px', textAlign: 'center', borderTop: '1px solid var(--separator, rgba(255,255,255,0.06))' }}>
              <button
                type="button"
                className="btn btn-sm btn-secondary"
                data-testid="connections-show-more-btn"
                onClick={() => setLimit((prev) => prev + PAGE)}
              >
                Показать ещё {Math.min(PAGE, sorted.length - limit)} (осталось {sorted.length - limit})
              </button>
            </div>
          )}
        </div>
      )}

      {/* МОДАЛЬНОЕ ОКНО: «ЖЕСТКО ОТПРАВИТЬ СОЕДИНЕНИЕ В ПРОКСИ» */}
      <ForceProxyModal modal={modal} setModal={setModal} onSubmit={handleForceProxySubmit} />
    </div>
  )
}
