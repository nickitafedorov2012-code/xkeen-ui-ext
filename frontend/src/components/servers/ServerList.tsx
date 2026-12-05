import React, { useEffect, useState } from 'react'
import { apiGet, apiPost } from '../../api'
import { pingClass, type FreeSubMode, type FreeSubStatus, type ServerInfo, type SpeedtestResult, type StatusInfo } from '../../types'
import { Sparkline, isPoolServer } from './serversHelpers'
import { FreeSubPoolSubmenu } from './FreeSubPoolSubmenu'

export interface ServerListProps {
  loading: boolean
  columns: number
  viewMode: 'detailed' | 'compact'
  filtered: ServerInfo[]
  limit: number
  pageSize: number
  setLimit: React.Dispatch<React.SetStateAction<number>>
  status?: StatusInfo | null
  providerColorMap: Map<string, string>
  failoverChain: string[]
  ignored: Set<string>
  speedResults: Record<string, SpeedtestResult>
  speedtestingId: string | null
  editingAliasId: string | null
  aliasInput: string
  aliasSaving: boolean
  setEditingAliasId: React.Dispatch<React.SetStateAction<string | null>>
  setAliasInput: React.Dispatch<React.SetStateAction<string>>
  setShareServer: React.Dispatch<React.SetStateAction<ServerInfo | null>>
  openProvidersModal: () => void
  saveAlias: (id: string) => void
  saveAliasWithVal: (id: string, val: string) => void
  activate: (s: ServerInfo) => Promise<void> | void
  runSpeedtest: (s: ServerInfo) => void
  toggleWhitelist: (id: string) => void
  makeServerNormal: (id: string) => void
  addToFailover: (serverId: string, position: 'start' | 'end') => void
  notify?: (msg: string, isError?: boolean) => void
  onFreeSubChanged?: () => void
}

export function ServerList({
  loading,
  columns,
  viewMode,
  filtered,
  limit,
  pageSize,
  setLimit,
  status,
  providerColorMap,
  failoverChain,
  ignored,
  speedResults,
  speedtestingId,
  editingAliasId,
  aliasInput,
  aliasSaving,
  setEditingAliasId,
  setAliasInput,
  setShareServer,
  openProvidersModal,
  saveAlias,
  saveAliasWithVal,
  activate,
  runSpeedtest,
  toggleWhitelist,
  makeServerNormal,
  addToFailover,
  notify,
  onFreeSubChanged,
}: ServerListProps) {
  const PAGE = pageSize
  const [expandedFreeSubIds, setExpandedFreeSubIds] = useState<Record<string, boolean>>({})
  const [freeSubBusyId, setFreeSubBusyId] = useState<string | null>(null)
  const [freeSubStatus, setFreeSubStatus] = useState<FreeSubStatus | null>(null)
  const [freeSubStatuses, setFreeSubStatuses] = useState<Partial<Record<FreeSubMode, FreeSubStatus>>>({})

  const hasFreeSubCards = filtered.some((s) => s.protocol === 'FREE-VPN' || s.protocol === 'FREE-WL')
  const anyFreeSubRunning =
    Boolean(freeSubStatus?.running) || Object.values(freeSubStatuses).some((st) => Boolean(st?.running))

  const applyFreeSubPayload = (res?: {
    status?: FreeSubStatus
    statuses?: Partial<Record<FreeSubMode, FreeSubStatus>>
  } | null) => {
    if (!res) return
    if (res.statuses) {
      setFreeSubStatuses((prev) => {
        for (const m of ['vpn', 'whitelist'] as FreeSubMode[]) {
          const prevSt = prev[m]
          const nextSt = res.statuses?.[m]
          if (prevSt?.running && nextSt && !nextSt.running) {
            if (nextSt.stage === 'connected') {
              notify?.(`Подключено: ${nextSt.active_node ?? 'рабочий узел'}`)
              onFreeSubChanged?.()
            } else if (nextSt.stage === 'error' && nextSt.error) {
              notify?.(nextSt.error, true)
            }
          }
        }
        return { ...prev, ...res.statuses }
      })
      if (res.status) {
        setFreeSubStatus(res.status)
      }
      return
    }
    if (res.status) {
      const nextSt = res.status
      setFreeSubStatuses((prev) => ({ ...prev, [nextSt.mode]: nextSt }))
      setFreeSubStatus((prev) => {
        if (prev?.running && !nextSt.running && prev.mode === nextSt.mode) {
          if (nextSt.stage === 'connected') {
            notify?.(`Подключено: ${nextSt.active_node ?? 'рабочий узел'}`)
            onFreeSubChanged?.()
          } else if (nextSt.stage === 'error' && nextSt.error) {
            notify?.(nextSt.error, true)
          }
        }
        return nextSt
      })
    }
  }

  const refreshFreeSubStatus = async () => {
    try {
      const res = await apiGet<{
        status: FreeSubStatus
        statuses?: Partial<Record<FreeSubMode, FreeSubStatus>>
      }>('providers/free-sub/status')
      applyFreeSubPayload(res)
    } catch {
      // ignore transient poll errors
    }
  }

  useEffect(() => {
    if (!hasFreeSubCards) return
    void refreshFreeSubStatus()
  }, [hasFreeSubCards])

  useEffect(() => {
    if (!hasFreeSubCards) return
    const intervalMs = anyFreeSubRunning ? 600 : 2500
    const timer = window.setInterval(async () => {
      try {
        const res = await apiGet<{
          status: FreeSubStatus
          statuses?: Partial<Record<FreeSubMode, FreeSubStatus>>
        }>('providers/free-sub/status')
        applyFreeSubPayload(res)
      } catch {
        // ignore transient poll errors
      }
    }, intervalMs)
    return () => window.clearInterval(timer)
  }, [hasFreeSubCards, anyFreeSubRunning, notify, onFreeSubChanged])

  const startOptimisticFreeSub = (mode: FreeSubMode, label: string) => {
    const optimistic: FreeSubStatus = {
      running: true,
      mode,
      stage: 'sources',
      stage_label: label,
      ttff_ms: null,
      stats: {
        total_raw: 0,
        rejected_invalid: 0,
        rejected_dns: 0,
        deduplicated: 0,
        tcp_checked: 0,
        tcp_passed: 0,
        tcp_retried: 0,
        l7_checked: 0,
        l7_passed: 0,
        working_count: 0,
      },
      active_node: null,
      preserved_active: false,
      source_used: null,
      error: null,
      updated_at: Math.floor(Date.now() / 1000),
    }
    setFreeSubStatus(optimistic)
    setFreeSubStatuses((prev) => ({ ...prev, [mode]: optimistic }))
  }

  const handleFreeSubConnect = async (s: ServerInfo) => {
    const mode: FreeSubMode = s.protocol === 'FREE-WL' ? 'whitelist' : 'vpn'
    setFreeSubBusyId(s.id)
    startOptimisticFreeSub(mode, 'Запуск поиска рабочих узлов…')
    try {
      await activate(s)
      const res = await apiGet<{
        status: FreeSubStatus
        statuses?: Partial<Record<FreeSubMode, FreeSubStatus>>
      }>('providers/free-sub/status')
      if (res?.status || res?.statuses) {
        applyFreeSubPayload(res)
        const targetSt = res.statuses?.[mode] ?? (res.status?.mode === mode ? res.status : undefined)
        if (targetSt && !targetSt.running) {
          onFreeSubChanged?.()
        }
      } else {
        setFreeSubStatus(null)
      }
    } catch {
      await refreshFreeSubStatus()
    } finally {
      setFreeSubBusyId(null)
    }
  }

  const handleFreeSubDisconnect = async (s: ServerInfo, mode: FreeSubMode) => {
    setFreeSubBusyId(s.id)
    try {
      const res = await apiPost<{ restored_server?: string | null }>('providers/free-sub/disconnect', { mode })
      notify?.(res.restored_server ? `Отключено. Возвращён сервер: ${res.restored_server}` : 'Бесплатная подписка отключена')
      onFreeSubChanged?.()
    } catch (e) {
      notify?.(`Ошибка отключения: ${e instanceof Error ? e.message : String(e)}`, true)
    } finally {
      setFreeSubBusyId(null)
    }
  }

  const handleFreeSubRemove = async (s: ServerInfo, mode: FreeSubMode) => {
    setFreeSubBusyId(s.id)
    try {
      await apiPost('providers/free-sub/remove', { mode })
      notify?.(`Подписка ${s.name} удалена`)
      onFreeSubChanged?.()
    } catch (e) {
      notify?.(`Ошибка удаления: ${e instanceof Error ? e.message : String(e)}`, true)
    } finally {
      setFreeSubBusyId(null)
    }
  }

  return (
  <div className="servers-main-content">
    {loading ? (
    /* Скелетоны при загрузке (Skeleton Shimmers) */
    <div className={`server-list cols-${columns}`} style={{ marginTop: 12 }}>
      {Array.from({ length: 8 }).map((_, idx) => (
        <div
          key={idx}
          className="server-card skeleton-shimmer"
          style={{
            minHeight: 110,
            display: 'flex',
            flexDirection: 'column',
            justifyContent: 'space-between',
            padding: '12px 14px',
            border: '1px solid rgba(255, 255, 255, 0.06)',
          }}
        >
          <div style={{ display: 'flex', justifyContent: 'space-between' }}>
            <div style={{ width: 60, height: 16, borderRadius: 4, background: 'rgba(255, 255, 255, 0.06)' }} />
            <div style={{ width: 50, height: 16, borderRadius: 4, background: 'rgba(255, 255, 255, 0.06)' }} />
          </div>
          <div style={{ width: '70%', height: 18, borderRadius: 4, background: 'rgba(255, 255, 255, 0.08)', margin: '10px 0' }} />
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
            <div style={{ width: 80, height: 24, borderRadius: 6, background: 'rgba(255, 255, 255, 0.06)' }} />
            <div style={{ display: 'flex', gap: 6 }}>
              <div style={{ width: 24, height: 24, borderRadius: 6, background: 'rgba(255, 255, 255, 0.05)' }} />
              <div style={{ width: 24, height: 24, borderRadius: 6, background: 'rgba(255, 255, 255, 0.05)' }} />
            </div>
          </div>
        </div>
      ))}
    </div>
  ) : (
    <div>
      <div className="pinned-divider" style={{ margin: '14px 0 12px' }}>
        <span>Список серверов ({filtered.length})</span>
      </div>

      {/* ОСНОВНОЙ СПИСОК СЕРВЕРОВ */}
      {filtered.length === 0 ? (
        <p className="muted">Серверов по заданному фильтру не найдено.</p>
      ) : viewMode === 'detailed' ? (
        /* ПОДРОБНЫЙ ВИД (КАРТОЧКИ) */
        <div className={`server-list cols-${columns}`}>
          {filtered.slice(0, limit).map((s) => {
            const isFreeSub = s.protocol === 'FREE-VPN' || s.protocol === 'FREE-WL'
            const isPool = isPoolServer(s)
            return (
            <div key={s.id} className={'server-card' + (s.is_active ? ' active' : '')}>
              {/* 1. Верхняя строка: метаданные слева, метрики справа */}
              <div className="server-card-top">
                <div className="server-card-badges">
                  <span
                    className="badge protocol-badge"
                    style={s.protocol === 'VK-CALL' ? {
                      background: 'rgba(34, 197, 94, 0.16)',
                      border: '1px solid rgba(34, 197, 94, 0.42)',
                      color: '#4ade80',
                    } : undefined}
                  >{s.protocol}</span>
                  {s.provider && !isFreeSub && (
                    <span
                      className="tag-provider"
                      title={`Подписка: ${s.provider_name || s.provider} (кликните для управления)`}
                      onClick={openProvidersModal}
                    >
                      <span
                        className="sub-marker-dot"
                        style={{ backgroundColor: providerColorMap.get(s.provider) || '#a855f7' }}
                      />
                      <span className="tag-provider-name">{s.provider_name || s.provider}</span>
                    </span>
                  )}
                  {(s.is_whitelist || status?.whitelist_servers?.includes(s.id)) && (
                    <span className="badge" style={{ background: 'rgba(168, 85, 247, 0.2)', color: '#c084fc', border: '1px solid rgba(168, 85, 247, 0.4)', fontSize: 10, whiteSpace: 'nowrap', flexShrink: 0 }}>
                      🟣 Белый список
                    </span>
                  )}
                  {!s.is_active && s.is_pool_selected && (
                    <span
                      className="badge"
                      data-testid={`pool-selected-badge-${s.id}`}
                      style={{ background: 'rgba(56, 189, 248, 0.14)', color: '#7dd3fc', border: '1px solid rgba(56, 189, 248, 0.35)', fontSize: 10, whiteSpace: 'nowrap', flexShrink: 0 }}
                      title="Узел автоматически выбран активным авто-пулом (Fastest / Fallback). Нажмите «Подключить» для ручного закрепления."
                    >
                      Выбран в авто-пуле
                    </span>
                  )}
                  {ignored.has(s.id) && (
                    <span className="tag ignored" title="Сервер исключён из авто-выбора (Fastest / Fallback)">
                      🚫 Исключён
                    </span>
                  )}
                </div>

                <div className="server-card-metrics">
                  {speedResults[s.id] && (
                    <span
                      className="badge badge-speed"
                      title={`Замер скорости: ${speedResults[s.id].speed_mbps.toFixed(2)} Мбит/с (${speedResults[s.id].latency_ms} мс)`}
                    >
                      ⚡ {speedResults[s.id].speed_mbps.toFixed(1)} М
                    </span>
                  )}
                  <span className={'ping ' + pingClass(s.ping_ms)}>
                    {s.ping_ms > 0 ? `${s.ping_ms} мс` : '—'}
                  </span>
                  <Sparkline ping={s.ping_ms} />
                </div>
              </div>

              {/* 2. Средняя строка: Название сервера или inline-редактирование псевдонима */}
              <div className="server-card-main">
                {editingAliasId === s.id ? (
                  <div style={{ display: 'flex', gap: 6, alignItems: 'center', width: '100%', margin: '4px 0' }}>
                    <input
                      className="input sm"
                      style={{ flex: 1, fontSize: 13 }}
                      value={aliasInput}
                      onChange={(e) => setAliasInput(e.target.value)}
                      placeholder="Новое имя (пусто — сброс)"
                      autoFocus
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') saveAlias(s.id)
                        if (e.key === 'Escape') setEditingAliasId(null)
                      }}
                    />
                    <button className="btn sm primary" onClick={() => saveAlias(s.id)} disabled={aliasSaving}>
                      ✓
                    </button>
                    <button className="btn sm ghost" onClick={() => setEditingAliasId(null)}>
                      ✕
                    </button>
                  </div>
                ) : (
                  <div className="server-card-name" style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                    <span title={`${s.name}\nХост: ${s.host}${s.port ? `:${s.port}` : ''}\nПротокол: ${s.protocol}`}>
                      {s.custom_alias ? `${s.custom_alias} (${s.name})` : s.name}
                    </span>
                    <button
                      type="button"
                      className="btn sm ghost"
                      style={{ padding: '0 4px', fontSize: 11, height: 20, opacity: 0.6 }}
                      onClick={(e) => {
                        e.stopPropagation()
                        setEditingAliasId(s.id)
                        setAliasInput(s.custom_alias || '')
                      }}
                      title="Задать псевдоним (пользовательское имя)"
                    >
                      ✏️
                    </button>
                    {s.custom_alias && (
                      <button
                        type="button"
                        className="btn sm ghost"
                        style={{ padding: '0 4px', fontSize: 11, height: 20, opacity: 0.6, color: 'var(--text-danger, #ef4444)' }}
                        onClick={(e) => {
                          e.stopPropagation()
                          saveAliasWithVal(s.id, '')
                        }}
                        title="Сбросить пользовательский псевдоним"
                      >
                        ✕
                      </button>
                    )}
                  </div>
                )}
                {(() => {
                  const hostTrim = (s.host || '').trim()
                  const hostUpper = hostTrim.toUpperCase()
                  const isEmptyPoolHost =
                    !hostTrim ||
                    hostTrim === 'Нет доступных серверов' ||
                    hostUpper === 'COMPATIBLE' ||
                    hostUpper === 'DIRECT' ||
                    hostUpper === 'REJECT' ||
                    hostTrim === '—' ||
                    hostTrim === '-'
                  if (!isEmptyPoolHost || (!isFreeSub && !isPool)) return null
                  return (
                    <div
                      className="muted small"
                      data-testid={`empty-pool-caption-${s.id}`}
                      style={{ fontSize: 11, color: '#fbbf24', marginTop: 2 }}
                    >
                      {isFreeSub
                        ? 'Пул пуст — нажмите «Подключить» для автоподбора узлов'
                        : 'Нет доступных серверов (DIRECT)'}
                    </div>
                  )
                })()}
              </div>

              {/* 3. Нижняя строка: Кнопки действий без разрыва строк */}
              <div className="server-card-actions">
                <div className="server-card-action-primary">
                  {s.is_active ? (
                    <div style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                      <span className="tag current-active-badge">
                        <span>✓</span>
                        <span className="btn-label-optional">ПОДКЛЮЧЁН</span>
                      </span>
                      {(s.protocol === 'FREE-VPN' || s.protocol === 'FREE-WL') && (
                        <button
                          type="button"
                          className="btn sm ghost"
                          data-testid={`free-sub-disconnect-${s.protocol === 'FREE-WL' ? 'whitelist' : 'vpn'}`}
                          disabled={freeSubBusyId === s.id}
                          onClick={() => void handleFreeSubDisconnect(s, s.protocol === 'FREE-WL' ? 'whitelist' : 'vpn')}
                          title="Отключить бесплатную подписку и вернуть предыдущий сервер"
                        >
                          ⏹ Отключить
                        </button>
                      )}
                    </div>
                  ) : (
                    (() => {
                      const isFreeSub = s.protocol === 'FREE-VPN' || s.protocol === 'FREE-WL'
                      const mode: FreeSubMode = s.protocol === 'FREE-WL' ? 'whitelist' : 'vpn'
                      const modeStatus = isFreeSub
                        ? (freeSubStatuses[mode] ?? (freeSubStatus?.mode === mode ? freeSubStatus : null))
                        : null
                      const modeRunning = isFreeSub && Boolean(modeStatus?.running)
                      return (
                        <button
                          type="button"
                          className="btn sm btn-connect"
                          onClick={() => (isFreeSub ? void handleFreeSubConnect(s) : activate(s))}
                          disabled={modeRunning}
                          title="Сделать этот сервер активным"
                        >
                          <span>{modeRunning ? '⏳' : '🔌'}</span>
                          <span className="btn-label-optional">{modeRunning ? 'Поиск…' : 'Подключить'}</span>
                        </button>
                      )
                    })()
                  )}
                </div>

                {s.protocol === 'FREE-VPN' || s.protocol === 'FREE-WL' ? (
                  <div className="server-card-action-secondary">
                    {(() => {
                      const mode: FreeSubMode = s.protocol === 'FREE-WL' ? 'whitelist' : 'vpn'
                      const isOpen = !!expandedFreeSubIds[s.id]
                      return (
                        <>
                          <button
                            type="button"
                            className={`btn sm ${isOpen ? 'primary' : 'ghost'}`}
                            data-testid={`free-sub-toggle-${mode}`}
                            onClick={() =>
                              setExpandedFreeSubIds((prev) => ({ ...prev, [s.id]: !prev[s.id] }))
                            }
                            title="Управление пулом узлов и историей трафика"
                          >
                            Узлы и история {isOpen ? '▴' : '▾'}
                          </button>
                          <button
                            type="button"
                            className="btn sm ghost"
                            data-testid={`free-sub-remove-${mode}`}
                            disabled={freeSubBusyId === s.id}
                            onClick={() => void handleFreeSubRemove(s, mode)}
                            title="Удалить бесплатную подписку и её карточку"
                          >
                            🗑 Удалить
                          </button>
                        </>
                      )
                    })()}
                  </div>
                ) : (
                  <div className="server-card-action-secondary">
                  <button
                    type="button"
                    className={`btn sm ghost btn-speedtest ${speedtestingId === s.id ? 'loading' : ''}`}
                    onClick={() => runSpeedtest(s)}
                    disabled={speedtestingId !== null}
                    title="Замерить реальную скорость загрузки через этот прокси"
                  >
                    <span>{speedtestingId === s.id ? '⏳' : '🚀'}</span>
                    <span className="btn-label-optional">{speedtestingId === s.id ? 'Замер…' : 'Скорость'}</span>
                  </button>

                  {s.protocol === 'VK-CALL' ? (
                    <button
                      type="button"
                      className="btn sm ghost"
                      onClick={() => window.dispatchEvent(new CustomEvent('xr:switch-tab', { detail: 'vkturn' }))}
                      title="Открыть настройки VK-туннеля"
                    >
                      <span>📞</span>
                      <span className="btn-label-optional">Настройки ВК</span>
                    </button>
                  ) : !isPool ? (
                    <button
                      type="button"
                      className="btn sm ghost"
                      onClick={() => setShareServer(s)}
                      title="Сгенерировать ссылку подключения (vless/vmess/ss) и QR-код"
                    >
                      <span>🔗</span>
                      <span className="btn-label-optional">Ссылка</span>
                    </button>
                  ) : null}

                  {(() => {
                    const chainIdx = failoverChain.indexOf(s.id)
                    const isStart = chainIdx === 0

                    return (
                      <>
                        <button
                          type="button"
                          className={`btn sm ghost ${isStart ? 'is-priority' : ''}`}
                          onClick={() => addToFailover(s.id, 'start')}
                          style={isStart ? { background: 'rgba(56, 189, 248, 0.2)', color: '#38bdf8', borderColor: '#38bdf8', fontWeight: 700 } : undefined}
                          title={isStart ? 'Основной узел Failover (#1). Нажмите для снятия' : 'Сделать основным узлом (в начало Failover)'}
                        >
                          <span>{isStart ? '👑' : '⚡↑'}</span>
                          <span className="btn-label-optional">{isStart ? 'Основной' : 'В начало'}</span>
                        </button>
                        <button
                          type="button"
                          className={`btn sm ghost ${chainIdx > 0 ? 'is-priority' : ''}`}
                          onClick={() => addToFailover(s.id, 'end')}
                          style={chainIdx > 0 ? { background: 'rgba(245, 158, 11, 0.15)', color: '#fbbf24', borderColor: '#fbbf24', fontWeight: 600 } : undefined}
                          title={chainIdx > 0 ? `Резерв #${chainIdx + 1} в Failover. Нажмите для снятия` : 'Добавить резервом (в конец Failover)'}
                        >
                          <span>{chainIdx > 0 ? `⚡#${chainIdx + 1}` : '⚡↓'}</span>
                          <span className="btn-label-optional">{chainIdx > 0 ? 'Резерв' : 'В конец'}</span>
                        </button>
                      </>
                    )
                  })()}

                  <button
                    type="button"
                    className={`btn sm btn-whitelist ${s.is_whitelist ? 'is-whitelist' : 'ghost'}`}
                    onClick={() => toggleWhitelist(s.id)}
                    title={s.is_whitelist ? 'Удалить из белого списка (аварийный туннель)' : 'Включить в белый список (аварийный 100% туннель)'}
                  >
                    <span style={{ fontSize: 11 }}>{s.is_whitelist ? '🟣' : '⚪'}</span>
                    <span className="btn-label-full">{s.is_whitelist ? 'В белом списке' : 'Белый список'}</span>
                    <span className="btn-label-short">{s.is_whitelist ? 'БС ON' : 'БС'}</span>
                  </button>
                  {s.is_whitelist && (
                    <button
                      type="button"
                      className="btn sm ghost"
                      onClick={() => makeServerNormal(s.id)}
                      title="Сделать узел обычным: перекрыть тег БС и убрать из аварийного туннеля"
                    >
                      <span className="btn-label-full">Сделать обычным</span>
                      <span className="btn-label-short">Обычный</span>
                    </button>
                  )}
                </div>
                )}
              </div>
              {(s.protocol === 'FREE-VPN' || s.protocol === 'FREE-WL') && (() => {
                const mode: FreeSubMode = s.protocol === 'FREE-WL' ? 'whitelist' : 'vpn'
                const modeStatus =
                  freeSubStatuses[mode] ?? (freeSubStatus?.mode === mode ? freeSubStatus : null)
                const showProgress =
                  modeStatus &&
                  modeStatus.mode === mode &&
                  (modeStatus.running || (modeStatus.stage === 'error' && Boolean(modeStatus.error)))
                return (
                  <>
                    {showProgress && modeStatus && (
                      <div
                        data-testid={`free-sub-progress-${mode}`}
                        style={{
                          marginTop: 8,
                          padding: '6px 10px',
                          borderRadius: 8,
                          fontSize: 11,
                          background: modeStatus.stage === 'error' ? 'rgba(239, 68, 68, 0.12)' : 'rgba(56, 189, 248, 0.1)',
                          border: `1px solid ${modeStatus.stage === 'error' ? 'rgba(239, 68, 68, 0.35)' : 'rgba(56, 189, 248, 0.28)'}`,
                          color: modeStatus.stage === 'error' ? '#fca5a5' : '#bae6fd',
                          display: 'flex',
                          flexDirection: 'column',
                          gap: 3,
                        }}
                      >
                        <div style={{ fontWeight: 600 }}>
                          {modeStatus.running ? '⏳ ' : '⚠️ '}
                          {modeStatus.stage === 'error' && modeStatus.error
                            ? modeStatus.error
                            : modeStatus.stage_label || 'Поиск рабочих узлов…'}
                        </div>
                        {modeStatus.running && (
                          <div style={{ fontSize: 10, opacity: 0.88 }}>
                            {modeStatus.source_used ? `Источник: ${modeStatus.source_used} · ` : ''}
                            TCP: {modeStatus.stats.tcp_passed}/{modeStatus.stats.tcp_checked} · L7: {modeStatus.stats.l7_passed}/{modeStatus.stats.l7_checked} · Рабочих: {modeStatus.stats.working_count}
                          </div>
                        )}
                      </div>
                    )}
                    <FreeSubPoolSubmenu
                      mode={mode}
                      notify={notify}
                      onUpdated={() => onFreeSubChanged?.()}
                      open={!!expandedFreeSubIds[s.id]}
                      freeSubStatus={modeStatus}
                      onJobStarted={(m) => {
                        startOptimisticFreeSub(m, 'Фоновый подбор свежих узлов…')
                        void refreshFreeSubStatus()
                      }}
                    />
                  </>
                )
              })()}
            </div>
            )
          })}
          {filtered.length > limit && (
            <button
              className="btn wide"
              style={{ gridColumn: '1 / -1', marginTop: 12, padding: '10px 16px', fontWeight: 600 }}
              onClick={() => setLimit(limit + PAGE)}
            >
              Показать ещё {PAGE} (осталось {filtered.length - limit})
            </button>
          )}
        </div>
      ) : (
        /* КОМПАКТНЫЙ ВИД (ОДНОСТРОЧНАЯ ТАБЛИЦА) */
        <div className={`server-compact-list cols-${columns}`}>
          {filtered.slice(0, limit).map((s) => {
            const isFreeSub = s.protocol === 'FREE-VPN' || s.protocol === 'FREE-WL'
            const isPool = isPoolServer(s)
            const compactMode: FreeSubMode = s.protocol === 'FREE-WL' ? 'whitelist' : 'vpn'
            const compactStatus = isFreeSub
              ? (freeSubStatuses[compactMode] ?? (freeSubStatus?.mode === compactMode ? freeSubStatus : null))
              : null
            const compactRunning = Boolean(compactStatus?.running)
            const compactExpanded = Boolean(expandedFreeSubIds[s.id])
            const showCompactProgress = Boolean(
              compactStatus &&
              compactStatus.mode === compactMode &&
              (compactStatus.running || (compactStatus.stage === 'error' && Boolean(compactStatus.error)))
            )
            return (
            <React.Fragment key={s.id}>
            <div className={'server-compact-row' + (s.is_active ? ' active' : '')}>
              <span className="badge" style={{ minWidth: 46, textAlign: 'center', whiteSpace: 'nowrap', flexShrink: 0 }}>
                {s.protocol}
              </span>
              {s.provider && !isFreeSub && (
                <span
                  className="sub-marker-dot"
                  title={s.provider_name || s.provider}
                  style={{ backgroundColor: providerColorMap.get(s.provider) || '#a855f7' }}
                />
              )}
              {(s.is_whitelist || status?.whitelist_servers?.includes(s.id)) && (
                <span className="badge" style={{ background: 'rgba(168, 85, 247, 0.2)', color: '#c084fc', border: '1px solid rgba(168, 85, 247, 0.4)', fontSize: 9, padding: '1px 4px' }}>
                  🟣
                </span>
              )}
              {editingAliasId === s.id ? (
                <div style={{ display: 'inline-flex', gap: 4, alignItems: 'center', flex: 1 }}>
                  <input
                    className="input sm"
                    style={{ height: 24, fontSize: 12 }}
                    value={aliasInput}
                    onChange={(e) => setAliasInput(e.target.value)}
                    placeholder="Псевдоним"
                    autoFocus
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') saveAlias(s.id)
                      if (e.key === 'Escape') setEditingAliasId(null)
                    }}
                  />
                  <button className="btn sm primary" style={{ padding: '0 6px', height: 24 }} onClick={() => saveAlias(s.id)}>✓</button>
                  <button className="btn sm ghost" style={{ padding: '0 6px', height: 24 }} onClick={() => setEditingAliasId(null)}>✕</button>
                </div>
              ) : (
                <span
                  className="server-compact-name"
                  title={`${s.name}\nХост: ${s.host}${s.port ? `:${s.port}` : ''}`}
                  style={{ display: 'inline-flex', alignItems: 'center', gap: 4, minWidth: 90 }}
                >
                  <span>{s.custom_alias ? `${s.custom_alias} (${s.name})` : s.name}</span>
                  <button
                    type="button"
                    className="btn sm ghost"
                    style={{ padding: '0 2px', fontSize: 10, height: 18, opacity: 0.5 }}
                    onClick={() => {
                      setEditingAliasId(s.id)
                      setAliasInput(s.custom_alias || '')
                    }}
                    title="Переименовать"
                  >
                    ✏️
                  </button>
                  {s.custom_alias && (
                    <button
                      type="button"
                      className="btn sm ghost"
                      style={{ padding: '0 2px', fontSize: 10, height: 18, opacity: 0.5, color: 'var(--text-danger, #ef4444)' }}
                      onClick={() => saveAliasWithVal(s.id, '')}
                      title="Сбросить псевдоним"
                    >
                      ✕
                    </button>
                  )}
                </span>
              )}
              {!s.is_active && s.is_pool_selected && (
                <span
                  className="badge"
                  data-testid={`pool-selected-badge-${s.id}`}
                  style={{ background: 'rgba(56, 189, 248, 0.14)', color: '#7dd3fc', border: '1px solid rgba(56, 189, 248, 0.35)', fontSize: 9.5, padding: '1px 5px', whiteSpace: 'nowrap', flexShrink: 0 }}
                  title="Выбран в активном авто-пуле"
                >
                  Выбран в авто-пуле
                </span>
              )}
              {ignored.has(s.id) && (
                <span className="tag ignored" style={{ fontSize: 10, padding: '1px 5px' }} title="Исключён из авто-выбора">
                  🚫 Исключён
                </span>
              )}
              {speedResults[s.id] && (
                <span className="badge badge-speed" style={{ fontSize: 10, padding: '1px 5px' }}>
                  ⚡ {speedResults[s.id].speed_mbps.toFixed(1)}M
                </span>
              )}
              <span
                className={'ping ' + pingClass(s.ping_ms)}
                style={{ minWidth: 44, textAlign: 'right', whiteSpace: 'nowrap' }}
              >
                {s.ping_ms > 0 ? `${s.ping_ms} мс` : '—'}
              </span>
              <Sparkline ping={s.ping_ms} />
              <div style={{ display: 'inline-flex', gap: 4, alignItems: 'center', flexShrink: 0, marginLeft: 'auto' }}>
                {!isFreeSub && (s.protocol === 'VK-CALL' ? (
                  <button
                    className="btn sm ghost"
                    onClick={() => window.dispatchEvent(new CustomEvent('xr:switch-tab', { detail: 'vkturn' }))}
                    style={{ padding: '3px 6px' }}
                    title="Открыть настройки VK-туннеля"
                  >
                    📞
                  </button>
                ) : !isPool ? (
                  <button
                    className="btn sm ghost"
                    onClick={() => setShareServer(s)}
                    style={{ padding: '3px 6px' }}
                    title="Ссылка подключения и QR-код"
                  >
                    🔗
                  </button>
                ) : null)}
                {!isFreeSub && (
                  <button
                    className={`btn sm ghost btn-speedtest ${speedtestingId === s.id ? 'loading' : ''}`}
                    onClick={() => runSpeedtest(s)}
                    disabled={speedtestingId !== null}
                    style={{ padding: '3px 6px' }}
                    title="Замерить скорость"
                  >
                    {speedtestingId === s.id ? '⏳' : '🚀'}
                  </button>
                )}
                {s.is_active ? (
                  <>
                    <span className="tag current" style={{ fontSize: 10, padding: '2px 6px' }}>✓</span>
                    {isFreeSub && (
                      <button
                        type="button"
                        className="btn sm ghost"
                        data-testid={`free-sub-disconnect-${compactMode}`}
                        disabled={freeSubBusyId === s.id}
                        onClick={() => void handleFreeSubDisconnect(s, compactMode)}
                        style={{ padding: '3px 6px' }}
                        title="Отключить"
                      >
                        ⏹
                      </button>
                    )}
                  </>
                ) : (
                  <button
                    className="btn sm btn-connect"
                    disabled={isFreeSub && (freeSubBusyId === s.id || compactRunning)}
                    onClick={() => {
                      if (isFreeSub) {
                        void handleFreeSubConnect(s)
                      } else {
                        activate(s)
                      }
                    }}
                    style={{ padding: '3px 8px' }}
                  >
                    {compactRunning ? '⏳' : '🔌'}
                  </button>
                )}
                {isFreeSub ? (
                  <>
                    <button
                      type="button"
                      className={`btn sm ${compactExpanded ? 'primary' : 'ghost'}`}
                      data-testid={`free-sub-toggle-${compactMode}`}
                      onClick={() =>
                        setExpandedFreeSubIds((prev) => ({ ...prev, [s.id]: !prev[s.id] }))
                      }
                      style={{ padding: '3px 8px', whiteSpace: 'nowrap' }}
                      title="Управление пулом узлов и историей трафика"
                    >
                      Узлы {compactExpanded ? '▴' : '▾'}
                    </button>
                    <button
                      type="button"
                      className="btn sm ghost"
                      data-testid={`free-sub-remove-${compactMode}`}
                      disabled={freeSubBusyId === s.id}
                      onClick={() => void handleFreeSubRemove(s, compactMode)}
                      style={{ padding: '3px 6px' }}
                      title="Удалить бесплатную подписку и её карточку"
                    >
                      🗑
                    </button>
                  </>
                ) : (
                  <>
                {(() => {
                  const chainIdx = failoverChain.indexOf(s.id)
                  const isStart = chainIdx === 0
                  return (
                    <>
                      <button
                        type="button"
                        className={`btn sm ghost ${isStart ? 'is-priority' : ''}`}
                        onClick={() => addToFailover(s.id, 'start')}
                        style={{
                          padding: '3px 6px',
                          ...(isStart ? { background: 'rgba(56, 189, 248, 0.2)', color: '#38bdf8', borderColor: '#38bdf8', fontWeight: 700 } : {}),
                        }}
                        title={isStart ? 'Основной узел Failover (#1). Нажмите для снятия' : 'В начало Failover (основной)'}
                      >
                        {isStart ? '👑' : '⚡↑'}
                      </button>
                      <button
                        type="button"
                        className={`btn sm ghost ${chainIdx > 0 ? 'is-priority' : ''}`}
                        onClick={() => addToFailover(s.id, 'end')}
                        style={{
                          padding: '3px 6px',
                          ...(chainIdx > 0 ? { background: 'rgba(245, 158, 11, 0.15)', color: '#fbbf24', borderColor: '#fbbf24', fontWeight: 600 } : {}),
                        }}
                        title={chainIdx > 0 ? `Резерв #${chainIdx + 1} в Failover. Нажмите для снятия` : 'В конец Failover (резерв)'}
                      >
                        {chainIdx > 0 ? `⚡#${chainIdx + 1}` : '⚡↓'}
                      </button>
                    </>
                  )
                })()}
                <button
                  type="button"
                  className={`btn sm btn-whitelist ${s.is_whitelist ? 'is-whitelist' : 'ghost'}`}
                  onClick={() => toggleWhitelist(s.id)}
                  style={{ padding: '3px 8px' }}
                  title={s.is_whitelist ? 'Удалить из белого списка' : 'В белый список (аварийный туннель)'}
                >
                  <span style={{ fontSize: 11 }}>{s.is_whitelist ? '🟣' : '⚪'}</span>
                  <span style={{ fontSize: 11, fontWeight: 600 }}>{s.is_whitelist ? 'БС ON' : 'БС'}</span>
                </button>
                {s.is_whitelist && (
                  <button
                    type="button"
                    className="btn sm ghost"
                    onClick={() => makeServerNormal(s.id)}
                    style={{ padding: '3px 8px' }}
                    title="Сделать узел обычным: перекрыть тег БС и убрать из аварийного туннеля"
                  >
                    <span style={{ fontSize: 11 }}>Обычный</span>
                  </button>
                )}
                  </>
                )}
              </div>
            </div>
            {isFreeSub && (showCompactProgress || compactExpanded) && (
              <div style={{ gridColumn: '1 / -1', marginBottom: 6 }}>
                {showCompactProgress && compactStatus && (
                  <div
                    data-testid={`free-sub-progress-${compactMode}`}
                    style={{
                      marginBottom: compactExpanded ? 6 : 0,
                      padding: '6px 10px',
                      borderRadius: 8,
                      fontSize: 11,
                      background: compactStatus.stage === 'error' ? 'rgba(239, 68, 68, 0.12)' : 'rgba(56, 189, 248, 0.1)',
                      border: `1px solid ${compactStatus.stage === 'error' ? 'rgba(239, 68, 68, 0.35)' : 'rgba(56, 189, 248, 0.28)'}`,
                      color: compactStatus.stage === 'error' ? '#fca5a5' : '#bae6fd',
                    }}
                  >
                    {compactStatus.running ? '⏳ ' : '⚠️ '}
                    {compactStatus.stage === 'error' && compactStatus.error
                      ? compactStatus.error
                      : compactStatus.stage_label || 'Поиск рабочих узлов…'}
                  </div>
                )}
                <FreeSubPoolSubmenu
                  mode={compactMode}
                  notify={notify}
                  onUpdated={() => onFreeSubChanged?.()}
                  open={compactExpanded}
                  freeSubStatus={compactStatus}
                  onJobStarted={(m) => {
                    startOptimisticFreeSub(m, 'Фоновый подбор свежих узлов…')
                    void refreshFreeSubStatus()
                  }}
                />
              </div>
            )}
            </React.Fragment>
            )
          })}
          {filtered.length > limit && (
            <button
              className="btn wide"
              style={{ gridColumn: '1 / -1', marginTop: 12, padding: '10px 16px', fontWeight: 600 }}
              onClick={() => setLimit(limit + PAGE)}
            >
              Показать ещё {PAGE} (осталось {filtered.length - limit})
            </button>
          )}
        </div>
      )}
    </div>
  )}
  </div>
  )
}
