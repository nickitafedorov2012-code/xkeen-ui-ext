import { useState, useEffect, useCallback, useMemo, useRef } from 'react'
import { apiGet, apiPost } from '../api'
import { diffSettings } from '../utils/settingsDiff'
import type {
  AdGuardConfig,
  AghStatus,
  AghHealth,
  AghOverview,
  AghQueryLogItem,
  AghFilterSubscription,
  AghRewriteEntry,
  AghDiagnostics,
  AghInstallStatus,
} from '../types'
import { HelpTip } from './ui/HelpTip'
import { IconRefresh } from './ui/Icons'
import { getErrorMessage } from '../utils/errorMessage'

interface AdGuardProps {
  notify: (msg: string, error?: boolean) => void
}

type SubTab = 'overview' | 'querylog' | 'filtering' | 'rewrites' | 'diagnostics' | 'settings'

export default function AdGuard({ notify }: AdGuardProps) {
  const [activeSubTab, setActiveSubTab] = useState<SubTab>('overview')
  const [loading, setLoading] = useState(true)
  const [actionPending, setActionPending] = useState(false)
  const [installStatus, setInstallStatus] = useState<AghInstallStatus | null>(null)

  // Данные AdGuard Home
  const [status, setStatus] = useState<AghStatus | null>(null)
  const [health, setHealth] = useState<AghHealth | null>(null)
  const [overview, setOverview] = useState<AghOverview | null>(null)
  const [config, setConfig] = useState<AdGuardConfig | null>(null)
  const [diagnostics, setDiagnostics] = useState<AghDiagnostics | null>(null)

  // Журнал запросов
  const [queryLog, setQueryLog] = useState<AghQueryLogItem[]>([])
  const [logSearch, setLogSearch] = useState('')
  const [logStatusFilter, setLogStatusFilter] = useState('')
  const [logLoading, setLogLoading] = useState(false)

  // Фильтры и правила
  const [filters, setFilters] = useState<AghFilterSubscription[]>([])
  const filterToggleInFlightRef = useRef<Set<string>>(new Set())
  const [togglingFilterUrls, setTogglingFilterUrls] = useState<Set<string>>(new Set())
  const [userRulesText, setUserRulesText] = useState('')
  const [rulesSaving, setRulesSaving] = useState(false)

  // DNS Rewrites
  const [rewrites, setRewrites] = useState<AghRewriteEntry[]>([])
  const [newRewriteDomain, setNewRewriteDomain] = useState('')
  const [newRewriteAnswer, setNewRewriteAnswer] = useState('')
  const [rewriteAdding, setRewriteAdding] = useState(false)

  // Форма настроек
  const [savingSettings, setSavingSettings] = useState(false)
  const [settingsForm, setSettingsForm] = useState<AdGuardConfig>({
    enabled: true,
    host: '127.0.0.1',
    http_port: 3000,
    dns_port: 53,
    username: '',
    password: '',
    integration_mode: 'managed',
    upstream_dns: ['tls://1.1.1.1', 'tls://8.8.8.8'],
    failsafe_rollback: true,
    config_path: '/opt/etc/AdGuardHome.yaml',
  })
  const formDirtyRef = useRef(false)

  const loadInFlightRef = useRef(false)
  const loadReqIdRef = useRef(0)
  const bgAbortRef = useRef<AbortController | null>(null)
  const mountedRef = useRef(true)
  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      bgAbortRef.current?.abort()
      bgAbortRef.current = null
    }
  }, [])

  // Загрузка первичных данных (без вспышки loading на фоновом поллинге)
  const loadData = useCallback(async (isBackground = false) => {
    if (isBackground && document.hidden) return
    if (isBackground && loadInFlightRef.current) return
    if (!isBackground && bgAbortRef.current) {
      bgAbortRef.current.abort()
      bgAbortRef.current = null
    }
    const reqId = ++loadReqIdRef.current
    const controller = new AbortController()
    if (isBackground) {
      bgAbortRef.current = controller
    }
    loadInFlightRef.current = true
    if (!isBackground) {
      setLoading(true)
    }
    try {
      const [st, hl, ov, cfg, diag] = await Promise.all([
        apiGet<AghStatus>('/adguard/status', controller.signal).catch(() => null),
        apiGet<AghHealth>('/adguard/health', controller.signal).catch(() => null),
        apiGet<AghOverview>('/adguard/overview', controller.signal).catch(() => null),
        apiGet<AdGuardConfig>('/adguard/config', controller.signal).catch(() => null),
        apiGet<AghDiagnostics>('/adguard/diagnostics', controller.signal).catch(() => null),
      ])

      if (!mountedRef.current || controller.signal.aborted || reqId !== loadReqIdRef.current) return
      if (st) setStatus(st)
      if (hl) setHealth(hl)
      if (ov) setOverview(ov)
      if (cfg) {
        setConfig(cfg)
        if (!formDirtyRef.current) {
          setSettingsForm(cfg)
        }
      }
      if (diag) setDiagnostics(diag)
    } catch (e: unknown) {
      if (mountedRef.current && !controller.signal.aborted && reqId === loadReqIdRef.current && !isBackground) {
        const msg = e instanceof Error ? e.message : String(e)
        notify(`Ошибка загрузки данных AdGuard Home: ${msg}`, true)
      }
    } finally {
      if (bgAbortRef.current === controller) {
        bgAbortRef.current = null
      }
      if (reqId === loadReqIdRef.current) {
        loadInFlightRef.current = false
      }
      if (mountedRef.current && !isBackground && reqId === loadReqIdRef.current) {
        setLoading(false)
      }
    }
  }, [notify])

  useEffect(() => {
    void loadData(false)
    const controller = new AbortController()
    apiGet<AghInstallStatus>('/adguard/install/status', controller.signal)
      .then((inst) => {
        if (mountedRef.current && inst && typeof inst.stage === 'string' && inst.stage !== 'idle') {
          setInstallStatus(inst)
        }
      })
      .catch(() => {})
    const timer = setInterval(() => void loadData(true), 10000)
    return () => {
      controller.abort()
      clearInterval(timer)
    }
  }, [loadData])

  useEffect(() => {
    if (!installStatus?.running) return
    let active = true
    let inFlight = false
    const controller = new AbortController()
    const timer = window.setInterval(async () => {
      if (document.hidden || inFlight || controller.signal.aborted) return
      inFlight = true
      try {
        const next = await apiGet<AghInstallStatus>('/adguard/install/status', controller.signal)
        if (!active || controller.signal.aborted || !next || typeof next.stage !== 'string') return
        setInstallStatus(next)
        if (!next.running) {
          window.clearInterval(timer)
          setActionPending(false)
          if (next.stage === 'done') {
            notify(`Установка завершена: ${next.output || 'успешно'}`)
            await apiPost('/adguard/service', { action: 'start' }).catch(() => {})
            await loadData()
          } else if (next.stage === 'error') {
            notify(`Ошибка установки AdGuard Home: ${next.error || next.stage_label}`, true)
          }
        }
      } catch {
        // transient poll error
      } finally {
        inFlight = false
      }
    }, 500)
    return () => {
      active = false
      controller.abort()
      window.clearInterval(timer)
    }
  }, [installStatus?.running, loadData, notify])

  // Загрузка журнала запросов (M-17: защита от гонки устаревших ответов)
  const queryLogReqIdRef = useRef(0)
  const loadQueryLog = useCallback(async () => {
    const reqId = ++queryLogReqIdRef.current
    setLogLoading(true)
    try {
      const params = new URLSearchParams()
      params.set('limit', '50')
      if (logSearch.trim()) params.set('search', logSearch.trim())
      if (logStatusFilter) params.set('response_status', logStatusFilter)

      const res = await apiGet<{ data: AghQueryLogItem[] }>(`/adguard/query-log?${params.toString()}`)
      if (reqId !== queryLogReqIdRef.current) return
      setQueryLog(res?.data || [])
    } catch (e: unknown) {
      if (reqId !== queryLogReqIdRef.current) return
      notify(`Не удалось загрузить журнал запросов: ${getErrorMessage(e)}`, true)
    } finally {
      if (reqId === queryLogReqIdRef.current) {
        setLogLoading(false)
      }
    }
  }, [logSearch, logStatusFilter, notify])

  useEffect(() => {
    if (activeSubTab !== 'querylog' || !status?.running) return
    if (!logSearch.trim()) {
      loadQueryLog()
      return
    }
    const t = window.setTimeout(() => {
      loadQueryLog()
    }, 250)
    return () => window.clearTimeout(t)
  }, [activeSubTab, loadQueryLog, logSearch, status?.running])

  // Загрузка фильтрации
  const loadFiltering = useCallback(async () => {
    try {
      const res = await apiGet<{ filters: AghFilterSubscription[]; user_rules: string[] }>('/adguard/filtering')
      if (res?.filters) setFilters(res.filters)
      if (Array.isArray(res?.user_rules)) setUserRulesText(res.user_rules.join('\n'))
    } catch (e: unknown) {
      notify(`Ошибка загрузки фильтров: ${getErrorMessage(e)}`, true)
    }
  }, [notify])

  // Загрузка DNS Rewrites
  const loadRewrites = useCallback(async () => {
    try {
      const res = await apiGet<AghRewriteEntry[]>('/adguard/rewrites')
      if (Array.isArray(res)) setRewrites(res)
    } catch (e: unknown) {
      notify(`Ошибка загрузки DNS переопределений: ${getErrorMessage(e)}`, true)
    }
  }, [notify])

  useEffect(() => {
    if (activeSubTab === 'filtering' && status?.running) loadFiltering()
    if (activeSubTab === 'rewrites' && status?.running) loadRewrites()
  }, [activeSubTab, loadFiltering, loadRewrites, status?.running])

  // Слушаем синхронизацию защиты AdGuard с главной страницы (Дашборда)
  useEffect(() => {
    const handleSync = (e: Event) => {
      const detail = (e as CustomEvent<{ enabled: boolean }>).detail
      if (detail && typeof detail.enabled === 'boolean') {
        setStatus((prev) => (prev ? { ...prev, protection_enabled: detail.enabled } : null))
      }
    }
    window.addEventListener('xr:adguard-protection-changed', handleSync)
    return () => window.removeEventListener('xr:adguard-protection-changed', handleSync)
  }, [])

  // Переключение защиты (Protection Toggle, H-07 / BUG-208: учитываем iptables_active и legacy iptables_redirect_active)
  const handleToggleProtection = async () => {
    if (!status || actionPending) return
    const iptActive = status.iptables_active ?? status.iptables_redirect_active
    const effectiveActive = Boolean(status.protection_enabled && iptActive !== false)
    const nextState = !effectiveActive
    setActionPending(true)
    try {
      const res = await apiPost<{ enabled: boolean }>('/adguard/protection', { enabled: nextState })
      const effectiveState = res?.enabled !== undefined ? res.enabled : nextState
      if (nextState && !effectiveState) {
        setStatus((prev) => (prev ? { ...prev, protection_enabled: false } : prev))
        notify('Не удалось включить защиту AdGuard Home', true)
        return
      }
      setStatus((prev) => (prev ? { ...prev, protection_enabled: effectiveState } : prev))
      window.dispatchEvent(new CustomEvent('xr:adguard-protection-changed', { detail: { enabled: effectiveState } }))
      notify(effectiveState ? 'Защита AdGuard Home включена' : 'Защита AdGuard Home временно отключена')
      await loadData()
    } catch (e: unknown) {
      notify(`Не удалось изменить статус защиты: ${getErrorMessage(e)}`, true)
    } finally {
      setActionPending(false)
    }
  }

  // Управление службой (Restart / Start / Stop)
  const handleServiceAction = async (action: 'start' | 'stop' | 'restart') => {
    setActionPending(true)
    try {
      if (action === 'start' && !isInstalled) {
        notify('Запуск AdGuard Home: установка и подготовка службы (может занять 1–2 минуты)...')
      }
      const res =
        action === 'start' && !isInstalled
          ? await apiPost<{ output: string }>('/adguard/service', { action }, undefined, 240_000)
          : await apiPost<{ output: string }>('/adguard/service', { action })
      notify(`Служба AdGuard Home: ${action} (${res.output || 'успешно'})`)
      await new Promise((r) => setTimeout(r, 2000))
      await loadData()
    } catch (e: unknown) {
      notify(`Ошибка управления службой AdGuard Home: ${getErrorMessage(e)}`, true)
    } finally {
      setActionPending(false)
    }
  }

  // Автоматическая фоновая загрузка с официального CDN AdGuard и установка с прогресс-баром
  const handleInstallAdGuard = async () => {
    setActionPending(true)
    try {
      const res = await apiPost<AghInstallStatus & { output?: string }>('/adguard/install')
      if (res && typeof res.stage === 'string') {
        setInstallStatus(res)
        if (!res.running && res.stage === 'done') {
          notify(`Установка завершена: ${res.output || 'успешно'}`)
          setActionPending(false)
          await handleServiceAction('start')
        } else if (!res.running && res.stage === 'error') {
          setActionPending(false)
          notify(`Ошибка установки AdGuard Home: ${res.error || res.stage_label}`, true)
        } else {
          notify('Запущена загрузка и установка AdGuard Home…')
        }
      } else {
        notify(`Установка завершена: ${res?.output || 'успешно'}`)
        setActionPending(false)
        await handleServiceAction('start')
      }
    } catch (e: unknown) {
      setActionPending(false)
      notify(`Ошибка установки AdGuard Home: ${getErrorMessage(e)}`, true)
    }
  }

  // Сохранение пользовательских правил
  const handleSaveRules = async () => {
    setRulesSaving(true)
    try {
      const rules = userRulesText
        .split('\n')
        .map((s) => s.trim())
        .filter((s) => s.length > 0)

      await apiPost('/adguard/filtering/rules', { rules })
      notify(`Пользовательские правила сохранены (правил: ${rules.length})`)
      await loadFiltering()
    } catch (e: unknown) {
      notify(`Ошибка сохранения правил: ${getErrorMessage(e)}`, true)
    } finally {
      setRulesSaving(false)
    }
  }

  // Переключение подписки фильтрации
  const handleToggleFilter = async (url: string, currentEnabled: boolean) => {
    if (filterToggleInFlightRef.current.has(url)) return
    filterToggleInFlightRef.current.add(url)
    setTogglingFilterUrls(new Set(filterToggleInFlightRef.current))
    const nextEnabled = !currentEnabled
    setFilters((prev) => prev.map((f) => (f.url === url ? { ...f, enabled: nextEnabled } : f)))
    try {
      await apiPost('/adguard/filtering/toggle-filter', {
        url,
        enabled: nextEnabled,
        whitelist: false,
      })
      notify(`Список фильтров ${nextEnabled ? 'включен' : 'отключен'}`)
      await loadFiltering()
    } catch (e: unknown) {
      setFilters((prev) => prev.map((f) => (f.url === url ? { ...f, enabled: currentEnabled } : f)))
      notify(`Ошибка переключения фильтра: ${getErrorMessage(e)}`, true)
    } finally {
      filterToggleInFlightRef.current.delete(url)
      setTogglingFilterUrls(new Set(filterToggleInFlightRef.current))
    }
  }

  // Добавление DNS Rewrite
  const handleAddRewrite = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!newRewriteDomain.trim() || !newRewriteAnswer.trim()) {
      notify('Укажите домен и ответ для переопределения', true)
      return
    }

    setRewriteAdding(true)
    try {
      await apiPost('/adguard/rewrites/add', {
        domain: newRewriteDomain.trim(),
        answer: newRewriteAnswer.trim(),
      })
      notify(`DNS Rewrite добавлен: ${newRewriteDomain} -> ${newRewriteAnswer}`)
      setNewRewriteDomain('')
      setNewRewriteAnswer('')
      await loadRewrites()
    } catch (e: unknown) {
      notify(`Ошибка добавления DNS Rewrite: ${getErrorMessage(e)}`, true)
    } finally {
      setRewriteAdding(false)
    }
  }

  // Удаление DNS Rewrite
  const handleDeleteRewrite = async (entry: AghRewriteEntry) => {
    if (!confirm(`Удалить переопределение для домена ${entry.domain}?`)) return
    try {
      await apiPost('/adguard/rewrites/delete', {
        domain: entry.domain,
        answer: entry.answer,
      })
      notify(`DNS Rewrite удален: ${entry.domain}`)
      await loadRewrites()
    } catch (e: unknown) {
      notify(`Ошибка удаления DNS Rewrite: ${getErrorMessage(e)}`, true)
    }
  }

  // Быстрое добавление домена в пользовательские правила (Заблокировать)
  const handleQuickBlockDomain = async (domain: string) => {
    const rule = `||${domain}^`
    try {
      // Баг 134: берём свежий список с сервера — несохранённый текст редактора и устаревшая копия
      // не уходят, правила из веб-UI AdGuard Home не стираются
      const res = await apiGet<{ user_rules?: string[] }>('/adguard/filtering')
      const current = (res?.user_rules ?? []).map((s) => s.trim()).filter((s) => s.length > 0)
      if (current.includes(rule)) {
        notify(`Правило для ${domain} уже присутствует в списке`, true)
        return
      }
      await apiPost('/adguard/filtering/rules', { rules: [...current, rule] })
      // Редактор меняем только после успеха; правки пользователя в нём сохраняются
      setUserRulesText((prev) => {
        const lines = prev.split('\n').map((s) => s.trim())
        if (lines.includes(rule)) return prev
        return prev.trim() ? `${prev}\n${rule}` : rule
      })
      notify(`Домен ${domain} заблокирован пользовательским правилом`)
    } catch (e: unknown) {
      notify(`Ошибка блокировки: ${getErrorMessage(e)}`, true)
    }
  }

  // Сохранение настроек интеграции
  const handleSaveSettings = async (e: React.FormEvent) => {
    e.preventDefault()
    if (savingSettings) return
    if (config === null) {
      notify('Конфигурация AdGuard Home ещё не загружена', true)
      return
    }
    if (!Number.isInteger(settingsForm.http_port) || settingsForm.http_port < 1 || settingsForm.http_port > 65535) {
      notify('HTTP порт должен быть в диапазоне от 1 до 65535', true)
      return
    }
    if (!Number.isInteger(settingsForm.dns_port) || settingsForm.dns_port < 1 || settingsForm.dns_port > 65535) {
      notify('DNS порт должен быть в диапазоне от 1 до 65535', true)
      return
    }
    setSavingSettings(true)
    try {
      // Баг 133: только изменённые поля — иначе снимок с момента открытия откатывает порт и включение,
      // которые за это время поменял сторож. Включение меняется переключателем, не этой формой.
      const patch = diffSettings(config, settingsForm) as Partial<AdGuardConfig> | undefined
      if (patch) delete patch.enabled
      if (!patch || Object.keys(patch).length === 0) {
        formDirtyRef.current = false
        notify('Изменений нет')
        return
      }
      await apiPost('/adguard/config', patch)
      formDirtyRef.current = false
      notify('Настройки интеграции AdGuard Home успешно сохранены')
      await loadData()
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e)
      notify(`Ошибка сохранения настроек: ${msg}`, true)
    } finally {
      setSavingSettings(false)
    }
  }

  // Проверка факта установки AdGuard Home в системе
  const isInstalled = useMemo(() => {
    return Boolean(
      diagnostics?.detected_service_path ||
      diagnostics?.detected_config_path ||
      status?.version
    )
  }, [diagnostics?.detected_service_path, diagnostics?.detected_config_path, status?.version])

  // Ссылка на родную веб-панель AGH
  const nativePanelUrl = useMemo(() => {
    const host = config?.host || '127.0.0.1'
    const targetHost = host === '127.0.0.1' || host === '0.0.0.0' ? window.location.hostname : host
    const port = config?.http_port || 3000
    return `http://${targetHost}:${port}`
  }, [config?.host, config?.http_port])

  // Вспомогательный расчет максимальных значений для шкал топов
  const maxQueries = useMemo(() => {
    if (!overview?.top_queried_domains?.length) return 1
    return Math.max(...overview.top_queried_domains.map((d) => d.count), 1)
  }, [overview?.top_queried_domains])

  const maxBlocked = useMemo(() => {
    if (!overview?.top_blocked_domains?.length) return 1
    return Math.max(...overview.top_blocked_domains.map((d) => d.count), 1)
  }, [overview?.top_blocked_domains])

  const maxClients = useMemo(() => {
    if (!overview?.top_clients?.length) return 1
    return Math.max(...overview.top_clients.map((c) => c.count), 1)
  }, [overview?.top_clients])

  return (
    <div className="agh-container" data-testid="adguard-view">
      {/* 0. СТАТУСНАЯ ПОЛОСКА СЛУЖБЫ */}
      <div className="dash-info-strip" style={{ marginBottom: 14 }}>
        <div className="dash-info-group">
          <span className="dash-info-badge" title="Статус службы AdGuard Home на роутере">
            <span>🛡️ Служба AGH:</span>
            <b>{loading && !status ? 'Проверка... ⏳' : status?.running ? 'Активна 🟢' : isInstalled ? 'Остановлена 🔴' : 'Не установлена ⚪'}</b>
            {status?.version && (
              <>
                <span className="dash-info-sep">·</span>
                <span className="muted">v{status.version}</span>
              </>
            )}
            <span className="dash-info-sep">·</span>
            <span className="muted">DNS порт: {status?.dns_port || 5354}</span>
          </span>
        </div>
      </div>

      {/* 1. ГЛАВНЫЙ СТАТУСНЫЙ HERO-БАННЕР */}
      <section className="card agh-hero-card">
        <div className="agh-hero-header">
          <div className="agh-hero-title-group">
            <div className="agh-hero-icon" title="Сетевой щит AdGuard Home">
              🛡️
            </div>
            <div>
              <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap' }}>
                <h2 className="agh-hero-title">AdGuard Home</h2>
                {status?.version && (
                  <span
                    className="badge"
                    style={{
                      background: 'rgba(16, 185, 129, 0.15)',
                      color: '#34d399',
                      borderColor: 'rgba(16, 185, 129, 0.35)',
                    }}
                  >
                    v{status.version}
                  </span>
                )}
                {loading && <span className="muted" style={{ fontSize: 12 }}>⏳ Обновление…</span>}
                <span
                  className={`agh-status-badge ${status?.running ? 'running' : 'stopped'}`}
                  title={status?.running ? 'Служба активна' : isInstalled ? 'Служба остановлена' : 'Не установлен'}
                >
                  <span>{loading && !status ? '⏳ Проверка…' : status?.running ? '🟢 В сети' : isInstalled ? '🔴 Не запущен' : '⚪ Не установлен'}</span>
                </span>
                {health?.loop_risk && (
                  <span
                    className="badge"
                    style={{
                      background: 'rgba(245, 158, 11, 0.18)',
                      color: '#fbbf24',
                      borderColor: 'rgba(245, 158, 11, 0.4)',
                    }}
                  >
                    ⚠️ Риск петли DNS
                  </span>
                )}
              </div>
              <div className="agh-hero-subtitle">
                Сетевой DNS-сервер: фильтрация рекламы, трекеров, фишинга и локальное переопределение доменов в Keenetic
              </div>
            </div>
          </div>

          <div className="agh-hero-controls">
            {/* Тумблер защиты */}
            <button
              type="button"
              onClick={handleToggleProtection}
              disabled={actionPending || (loading && !status)}
              data-testid="adguard-protection-toggle"
              className={`btn btn-sm ${status?.protection_enabled ? 'btn-primary' : 'btn-secondary'}`}
              style={{
                background: status?.protection_enabled
                  ? 'linear-gradient(135deg, #10b981 0%, #059669 100%)'
                  : 'rgba(239, 68, 68, 0.15)',
                borderColor: status?.protection_enabled ? '#10b981' : 'rgba(239, 68, 68, 0.35)',
                color: status?.protection_enabled ? '#ffffff' : '#f87171',
                gap: 7,
              }}
              title="Включить или временно отключить блокировку DNS"
            >
              <span
                style={{
                  width: 8,
                  height: 8,
                  borderRadius: '50%',
                  background: loading && !status ? '#94a3b8' : status?.protection_enabled ? '#34d399' : '#ef4444',
                  boxShadow: status?.protection_enabled ? '0 0 6px #34d399' : 'none',
                }}
              />
              <b>
                {loading && !status
                  ? 'Проверка…'
                  : status?.running && status?.protection_enabled
                    ? (diagnostics && !diagnostics.iptables_redirect_active ? 'НЕТ IPTABLES ⚠️' : 'Защита включена')
                    : 'Защита отключена'}
              </b>
              {actionPending && <span style={{ fontSize: 12 }}>⏳</span>}
            </button>

            {/* Ссылка в веб-панель AGH (скрыта, если пакет ещё не установлен) */}
            {(isInstalled || status?.running) && (
              status?.running ? (
                <a
                  href={nativePanelUrl}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="btn btn-sm btn-secondary"
                  title="Открыть нативную веб-панель AdGuard Home в новой вкладке"
                >
                  <span>Веб-панель AGH</span>
                  <span style={{ fontSize: 11, opacity: 0.8 }}>↗</span>
                </a>
              ) : (
                <span
                  className="btn btn-sm btn-secondary disabled"
                  style={{ opacity: 0.5, cursor: 'not-allowed' }}
                  title="Веб-панель недоступна, пока AdGuard Home не запущен"
                >
                  <span>Веб-панель AGH</span>
                  <span style={{ fontSize: 11, opacity: 0.8 }}>↗</span>
                </span>
              )
            )}

            {/* Кнопка установки при отсутствии пакета */}
            {!isInstalled && !status?.running && (
              <button
                type="button"
                onClick={handleInstallAdGuard}
                disabled={actionPending || Boolean(installStatus?.running)}
                data-testid="adguard-install-btn"
                className="btn btn-sm btn-primary"
                style={{
                  background: 'linear-gradient(135deg, #3b82f6 0%, #2563eb 100%)',
                  borderColor: '#2563eb',
                  color: '#ffffff',
                }}
                title="Автоматическая установка AdGuard Home"
              >
                {actionPending || installStatus?.running ? '⏳ Установка…' : '📦 Установить AGH'}
              </button>
            )}

            {/* Быстрый перезапуск / запуск службы */}
            {isInstalled && (
              <button
                type="button"
                onClick={() => handleServiceAction(status?.running ? 'restart' : 'start')}
                disabled={actionPending}
                data-testid="adguard-service-action-btn"
                className="btn btn-sm btn-secondary"
                title={
                  status?.running
                    ? 'Перезапустить службу AdGuard Home'
                    : 'Запустить службу AdGuard Home'
                }
              >
                {actionPending
                  ? '⏳'
                  : status?.running
                  ? '🔄 Перезапуск'
                  : '▶ Запуск'}
              </button>
            )}
          </div>
        </div>

        {/* Прогресс-бар установки AdGuard Home */}
        {installStatus && installStatus.stage !== 'idle' && (installStatus.running || installStatus.stage === 'error') && (
          <div
            data-testid="adguard-install-progress"
            style={{
              marginTop: 12,
              padding: '10px 12px',
              borderRadius: 8,
              border: `1px solid ${
                installStatus.stage === 'error' ? 'rgba(239, 68, 68, 0.45)' : 'rgba(56, 189, 248, 0.38)'
              }`,
              background:
                installStatus.stage === 'error' ? 'rgba(239, 68, 68, 0.08)' : 'rgba(56, 189, 248, 0.08)',
              display: 'flex',
              flexDirection: 'column',
              gap: 6,
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
              <span style={{ fontSize: 12, fontWeight: 600 }}>
                {installStatus.running ? '📦 ' : '⚠️ '}
                {installStatus.stage === 'error' && installStatus.error
                  ? installStatus.error
                  : installStatus.stage_label || 'Установка AdGuard Home…'}
              </span>
              <span className="tabular-nums" style={{ fontSize: 12, fontWeight: 700, color: installStatus.stage === 'error' ? '#f87171' : '#38bdf8' }}>
                {installStatus.stage === 'error' ? 'Ошибка' : `${installStatus.percent}%`}
              </span>
            </div>
            <div
              className="progress-bar"
              role="progressbar"
              aria-valuenow={installStatus.percent}
              aria-valuemin={0}
              aria-valuemax={100}
            >
              <div
                className="progress-fill"
                data-testid="adguard-install-progress-fill"
                style={{
                  width: `${installStatus.stage === 'error' ? 100 : Math.max(2, installStatus.percent)}%`,
                  background:
                    installStatus.stage === 'error'
                      ? '#ef4444'
                      : 'linear-gradient(90deg, #38bdf8 0%, #22c55e 100%)',
                }}
              />
            </div>
            {(installStatus.source_label || installStatus.route || installStatus.downloaded_bytes > 0) && (
              <div className="muted small" style={{ display: 'flex', justifyContent: 'space-between', flexWrap: 'wrap', gap: 8 }}>
                <span>
                  {[installStatus.source_label, installStatus.route].filter(Boolean).join(' · ') || 'Подготовка…'}
                </span>
                {installStatus.downloaded_bytes > 0 && (
                  <span className="tabular-nums">
                    {(installStatus.downloaded_bytes / (1024 * 1024)).toFixed(1)}
                    {installStatus.total_bytes ? ` / ${(installStatus.total_bytes / (1024 * 1024)).toFixed(1)}` : ''} МБ
                    {installStatus.speed_bps > 0 ? ` · ${Math.round(installStatus.speed_bps / 1024)} КБ/с` : ''}
                  </span>
                )}
              </div>
            )}
          </div>
        )}

        {/* Предупреждение о циклической пересылке (Loop Warning) */}
        {health?.loop_warning && (
          <div className="agh-warning-banner">
            <span style={{ fontSize: 18 }}>⚠️</span>
            <div>
              <strong>Внимание! Обнаружен риск петли DNS:</strong> {health.loop_warning}
            </div>
          </div>
        )}

        {/* Информационный баннер при отсутствии установки */}
        {!isInstalled && !status?.running && (
          <div
            className="agh-warning-banner"
            style={{
              borderColor: 'rgba(59, 130, 246, 0.4)',
              background: 'rgba(59, 130, 246, 0.08)',
              color: '#93c5fd',
              marginTop: 14,
            }}
          >
            <span style={{ fontSize: 18 }}>ℹ️</span>
            <div style={{ flex: 1 }}>
              <strong>AdGuard Home не установлен на роутере:</strong> Служба или бинарный файл не обнаружены.
              Нажмите <b>«📦 Установить AGH»</b> или <b>«🚀 Установить и запустить»</b> — система автоматически определит архитектуру процессора роутера, скачает бинарный файл с официального CDN AdGuard, создаст службу и применит готовую конфигурацию без ручной настройки.
            </div>
          </div>
        )}
      </section>

      {/* 2. НАВИГАЦИОННЫЕ ВКЛАДКИ РАЗДЕЛА */}
      <div className="agh-tabs">
        <button
          type="button"
          data-testid="subtab-overview"
          onClick={() => setActiveSubTab('overview')}
          className={`agh-tab ${activeSubTab === 'overview' ? 'active' : ''}`}
        >
          <span>📊</span>
          <span>Обзор и статистика</span>
        </button>
        <button
          type="button"
          data-testid="subtab-querylog"
          onClick={() => setActiveSubTab('querylog')}
          className={`agh-tab ${activeSubTab === 'querylog' ? 'active' : ''}`}
        >
          <span>📜</span>
          <span>Журнал запросов</span>
        </button>
        <button
          type="button"
          data-testid="subtab-filtering"
          onClick={() => setActiveSubTab('filtering')}
          className={`agh-tab ${activeSubTab === 'filtering' ? 'active' : ''}`}
        >
          <span>🛡️</span>
          <span>Фильтры и правила</span>
        </button>
        <button
          type="button"
          data-testid="subtab-rewrites"
          onClick={() => setActiveSubTab('rewrites')}
          className={`agh-tab ${activeSubTab === 'rewrites' ? 'active' : ''}`}
        >
          <span>🔀</span>
          <span>DNS Переопределения</span>
        </button>
        <button
          type="button"
          data-testid="subtab-diagnostics"
          onClick={() => setActiveSubTab('diagnostics')}
          className={`agh-tab ${activeSubTab === 'diagnostics' ? 'active' : ''}`}
        >
          <span>🩺</span>
          <span>Диагностика и сеть</span>
        </button>
        <button
          type="button"
          data-testid="subtab-settings"
          onClick={() => setActiveSubTab('settings')}
          className={`agh-tab ${activeSubTab === 'settings' ? 'active' : ''}`}
        >
          <span>⚙️</span>
          <span>Настройки</span>
        </button>
      </div>

      {/* 3. СОДЕРЖИМОЕ ВКЛАДОК */}

      {/* TAB 1: ОБЗОР И СТАТИСТИКА */}
      {activeSubTab === 'overview' && (
        <div style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
          {/* 4-Колоночная сетка ключевых метрик */}
          <div className="agh-metrics-grid">
            <div className="agh-metric-card">
              <div className="agh-metric-top">
                <span className="agh-metric-label">DNS Запросов (24ч)</span>
                <div className="agh-metric-icon-box blue">🌐</div>
              </div>
              <div className="agh-metric-val tabular-nums">
                {overview?.num_dns_queries !== undefined ? overview.num_dns_queries.toLocaleString() : '0'}
              </div>
              <div className="agh-metric-sub">Все входящие DNS-резолвы сети</div>
            </div>

            <div className="agh-metric-card">
              <div className="agh-metric-top">
                <span className="agh-metric-label">Заблокировано</span>
                <div className="agh-metric-icon-box green">🛑</div>
              </div>
              <div className="agh-metric-val tabular-nums">
                <span style={{ color: '#34d399' }}>
                  {overview?.num_blocked_filtering !== undefined ? overview.num_blocked_filtering.toLocaleString() : '0'}
                </span>
                <span style={{ fontSize: 14, fontWeight: 500, color: 'var(--muted)' }}>
                  ({overview?.block_percentage !== undefined ? overview.block_percentage : 0}%)
                </span>
              </div>
              <div className="agh-metric-sub">Реклама, трекеры и угрозы</div>
            </div>

            <div className="agh-metric-card">
              <div className="agh-metric-top">
                <span className="agh-metric-label">Активных правил</span>
                <div className="agh-metric-icon-box purple">📑</div>
              </div>
              <div className="agh-metric-val tabular-nums">
                {overview?.active_rules_count !== undefined ? overview.active_rules_count.toLocaleString() : '0'}
              </div>
              <div className="agh-metric-sub">Правил в подписках и вручную</div>
            </div>

            <div className="agh-metric-card">
              <div className="agh-metric-top">
                <span className="agh-metric-label">Время обработки</span>
                <div className="agh-metric-icon-box amber">⚡</div>
              </div>
              <div className="agh-metric-val tabular-nums">
                {overview?.avg_processing_time_ms ? `${overview.avg_processing_time_ms.toFixed(1)} мс` : '—'}
              </div>
              <div className="agh-metric-sub">Средняя задержка ответа клиенту</div>
            </div>
          </div>

          {/* 3-Колоночная сетка топов (Запросы / Блокировки / Клиенты) */}
          <div className="agh-stats-grid">
            {/* Карточка 1: Топ запросов */}
            <div className="agh-stat-card">
              <div className="agh-stat-card-header">
                <h3 className="agh-stat-card-title">
                  <span>📈</span>
                  <span>Топ запросов</span>
                </h3>
                <span className="badge">24ч</span>
              </div>
              {overview?.top_queried_domains && overview.top_queried_domains.length > 0 ? (
                <ul className="agh-stat-list">
                  {overview.top_queried_domains.map((d, i) => {
                    const pct = Math.min(100, Math.round((d.count / maxQueries) * 100))
                    return (
                      <li key={i} className="agh-stat-item">
                        <div className="agh-stat-row">
                          <span className="agh-stat-rank tabular-nums">#{i + 1}</span>
                          <span className="agh-stat-domain" title={d.domain}>
                            {d.domain}
                          </span>
                          <span className="agh-stat-count tabular-nums">{d.count.toLocaleString()}</span>
                        </div>
                        <div className="agh-stat-bar-track">
                          <div className="agh-stat-bar-fill blue" style={{ width: `${pct}%` }} />
                        </div>
                      </li>
                    )
                  })}
                </ul>
              ) : (
                <div className="agh-empty-state">
                  <div className="agh-empty-icon">📊</div>
                  <div className="agh-empty-text">Нет данных о запросах</div>
                </div>
              )}
            </div>

            {/* Карточка 2: Топ заблокированных */}
            <div className="agh-stat-card">
              <div className="agh-stat-card-header">
                <h3 className="agh-stat-card-title">
                  <span>🚫</span>
                  <span>Топ заблокированных</span>
                </h3>
                <span className="badge" style={{ color: '#f87171', borderColor: 'rgba(239, 68, 68, 0.3)' }}>
                  24ч
                </span>
              </div>
              {overview?.top_blocked_domains && overview.top_blocked_domains.length > 0 ? (
                <ul className="agh-stat-list">
                  {overview.top_blocked_domains.map((d, i) => {
                    const pct = Math.min(100, Math.round((d.count / maxBlocked) * 100))
                    return (
                      <li key={i} className="agh-stat-item">
                        <div className="agh-stat-row">
                          <span className="agh-stat-rank tabular-nums" style={{ color: '#f87171' }}>
                            #{i + 1}
                          </span>
                          <span className="agh-stat-domain" title={d.domain} style={{ color: '#fca5a5' }}>
                            {d.domain}
                          </span>
                          <span
                            className="agh-stat-count tabular-nums"
                            style={{
                              background: 'rgba(239, 68, 68, 0.12)',
                              color: '#f87171',
                              borderColor: 'rgba(239, 68, 68, 0.25)',
                            }}
                          >
                            {d.count.toLocaleString()}
                          </span>
                        </div>
                        <div className="agh-stat-bar-track">
                          <div className="agh-stat-bar-fill red" style={{ width: `${pct}%` }} />
                        </div>
                      </li>
                    )
                  })}
                </ul>
              ) : (
                <div className="agh-empty-state">
                  <div className="agh-empty-icon">🛡️</div>
                  <div className="agh-empty-text">Блокировок не зафиксировано</div>
                </div>
              )}
            </div>

            {/* Карточка 3: Топ клиентов */}
            <div className="agh-stat-card">
              <div className="agh-stat-card-header">
                <h3 className="agh-stat-card-title">
                  <span>📱</span>
                  <span>Топ клиентов</span>
                </h3>
                <span className="badge">24ч</span>
              </div>
              {overview?.top_clients && overview.top_clients.length > 0 ? (
                <ul className="agh-stat-list">
                  {overview.top_clients.map((c, i) => {
                    const pct = Math.min(100, Math.round((c.count / maxClients) * 100))
                    return (
                      <li key={i} className="agh-stat-item">
                        <div className="agh-stat-row">
                          <span className="agh-stat-rank tabular-nums">#{i + 1}</span>
                          <div style={{ flex: 1, minWidth: 0 }}>
                            <span className="agh-stat-domain" title={c.ip}>
                              {c.ip}
                            </span>
                            {c.name && (
                              <div style={{ fontSize: 11, color: 'var(--muted)', marginTop: 1 }} className="truncate">
                                {c.name}
                              </div>
                            )}
                          </div>
                          <span className="agh-stat-count tabular-nums">{c.count.toLocaleString()}</span>
                        </div>
                        <div className="agh-stat-bar-track">
                          <div className="agh-stat-bar-fill emerald" style={{ width: `${pct}%` }} />
                        </div>
                      </li>
                    )
                  })}
                </ul>
              ) : (
                <div className="agh-empty-state">
                  <div className="agh-empty-icon">👥</div>
                  <div className="agh-empty-text">Нет данных о клиентах</div>
                </div>
              )}
            </div>
          </div>

          {/* Дополнительная карточка: Апстримы и порты */}
          <div className="grid2">
            <div className="card">
              <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                <h2>🌐 Вышестоящие DNS-серверы (Upstreams)</h2>
                <HelpTip text="Внешние DNS (или локальный Mihomo), куда AdGuard отправляет незаблокированные запросы" />
              </div>
              <p className="muted" style={{ fontSize: 12.5, margin: '0 0 10px' }}>
                Серверы разрешения внешних имен, настроенные в конфигурации AdGuard Home
              </p>
              <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                {(config?.upstream_dns && config.upstream_dns.length > 0
                  ? config.upstream_dns
                  : ['tls://1.1.1.1', 'tls://8.8.8.8']
                ).map((u, i) => (
                  <div
                    key={i}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                      padding: '7px 10px',
                      borderRadius: 8,
                      background: 'var(--panel-2)',
                      border: '1px solid var(--border)',
                      fontSize: 12.5,
                      fontFamily: 'monospace',
                    }}
                  >
                    <span>{u}</span>
                    <span className={status?.running ? 'badge badge-flow-ok' : 'badge'}>
                      {status?.running ? 'Активен' : 'Ожидает'}
                    </span>
                  </div>
                ))}
              </div>
            </div>

            <div className="card">
              <h2>⚡ Сетевые порты и статус</h2>
              <ul className="kv">
                <li>
                  <span>Порт DNS (UDP/TCP):</span>
                  <span className="mono">{status?.dns_port || 53}</span>
                </li>
                <li>
                  <span>Порт Веб-панели (HTTP):</span>
                  <span className="mono">{status?.http_port || 3000}</span>
                </li>
                <li>
                  <span>IP-адреса слушателя:</span>
                  <span className="mono">
                    {Array.isArray(status?.dns_addresses) && status.dns_addresses.length ? status.dns_addresses.join(', ') : '0.0.0.0'}
                  </span>
                </li>
                <li>
                  <span>Режим работы:</span>
                  <span className="badge" style={{ color: '#38bdf8' }}>
                    {config?.integration_mode === 'external' ? 'Внешний сервер' : 'Локальный (Entware)'}
                  </span>
                </li>
              </ul>
            </div>
          </div>
        </div>
      )}

      {/* TAB 2: ЖУРНАЛ ЗАПРОСОВ (QUERY LOG) */}
      {activeSubTab === 'querylog' && (
        <div className="card">
          <div className="agh-toolbar">
            <div className="agh-search-group">
              <input
                type="text"
                value={logSearch}
                onChange={(e) => setLogSearch(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && loadQueryLog()}
                placeholder="Поиск по домену или IP клиента (Enter)..."
                className="input"
                style={{ flex: 1, minWidth: 220 }}
              />
              <select
                value={logStatusFilter}
                onChange={(e) => setLogStatusFilter(e.target.value)}
                className="select"
                style={{ minWidth: 160 }}
              >
                <option value="">Все статусы</option>
                <option value="filtered">Заблокировано (Blocked)</option>
                <option value="rewritten">Переопределено (Rewrite)</option>
                <option value="ok">Разрешено (OK)</option>
              </select>
            </div>

            <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
              <span className="badge tabular-nums">Записей: {queryLog.length}</span>
              <button
                type="button"
                onClick={loadQueryLog}
                disabled={logLoading}
                className="btn btn-sm btn-secondary"
                title="Обновить журнал запросов"
              >
                <span>{logLoading ? 'Загрузка…' : '🔄 Обновить'}</span>
              </button>
            </div>
          </div>

          <div className="agh-table-container">
            <table className="agh-table">
              <thead>
                <tr>
                  <th>Время</th>
                  <th>Клиент</th>
                  <th>Домен</th>
                  <th>Тип</th>
                  <th>Статус</th>
                  <th>Ответ</th>
                  <th style={{ textAlign: 'right' }}>Действие</th>
                </tr>
              </thead>
              <tbody>
                {queryLog.length > 0 ? (
                  queryLog.map((item, idx) => {
                    const isBlocked =
                      item.status === 'Filtered' ||
                      item.status === 'Blocked' ||
                      item.reason === 'FilteredBlockedService'
                    const isRewrite = item.status === 'Rewrite' || item.reason === 'Rewrite'
                    const timePart = item.timestamp ? new Date(item.timestamp).toLocaleTimeString() : '—'

                    return (
                      <tr key={idx}>
                        <td className="mono tabular-nums" style={{ color: 'var(--muted)', whiteSpace: 'nowrap' }}>
                          {timePart}
                        </td>
                        <td style={{ whiteSpace: 'nowrap' }}>
                          <span className="mono" style={{ display: 'block', fontWeight: 600 }}>
                            {item.client_ip}
                          </span>
                          {item.client_name && (
                            <span style={{ fontSize: 11, color: 'var(--muted)', display: 'block' }}>
                              {item.client_name}
                            </span>
                          )}
                        </td>
                        <td>
                          <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
                            <span className="mono" style={{ fontWeight: 600 }} title={item.question_name}>
                              {item.question_name}
                            </span>
                            {item.rule && (
                              <span
                                className="badge"
                                style={{
                                  fontSize: 10,
                                  background: 'rgba(239, 68, 68, 0.1)',
                                  color: '#f87171',
                                }}
                                title={item.rule}
                              >
                                {item.rule}
                              </span>
                            )}
                          </div>
                        </td>
                        <td>
                          <span className="badge mono">{item.question_type}</span>
                        </td>
                        <td>
                          {isBlocked ? (
                            <span className="agh-pill blocked">Блокировка</span>
                          ) : isRewrite ? (
                            <span className="agh-pill rewrite">Rewrite</span>
                          ) : (
                            <span className="agh-pill ok">ОК</span>
                          )}
                        </td>
                        <td className="mono tabular-nums" style={{ color: 'var(--muted)', fontSize: 12 }}>
                          {item.elapsed_ms ? `${item.elapsed_ms.toFixed(1)} мс` : '<1 мс'}
                        </td>
                        <td style={{ textAlign: 'right', whiteSpace: 'nowrap' }}>
                          {!isBlocked ? (
                            <button
                              type="button"
                              onClick={() => handleQuickBlockDomain(item.question_name)}
                              className="btn btn-xs btn-danger"
                              title="Добавить домен в правила блокировки"
                            >
                              Заблокировать
                            </button>
                          ) : (
                            <span className="muted" style={{ fontSize: 12 }}>—</span>
                          )}
                        </td>
                      </tr>
                    )
                  })
                ) : (
                  <tr>
                    <td colSpan={7}>
                      <div className="agh-empty-state">
                        <div className="agh-empty-icon">📜</div>
                        <div className="agh-empty-text">
                          {logLoading ? 'Загрузка записей журнала…' : 'Записей журнала запросов не найдено'}
                        </div>
                      </div>
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {/* TAB 3: ФИЛЬТРЫ И ПРАВИЛА */}
      {activeSubTab === 'filtering' && (
        <div className="grid2">
          {/* Списки подписок */}
          <div className="card" style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
              <div>
                <h2>Подписки фильтрации (Blocklists)</h2>
                <p className="muted" style={{ fontSize: 12, margin: 0 }}>
                  Официальные и сторонние базы блокировки рекламы и угроз
                </p>
              </div>
              <button
                type="button"
                className="btn btn-sm btn-secondary"
                onClick={loadFiltering}
                title="Обновить список подписок"
                style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
              >
                <IconRefresh size={14} />
                <span>Обновить</span>
              </button>
            </div>

            <div style={{ display: 'flex', flexDirection: 'column', gap: 8, marginTop: 6 }}>
              {filters.length > 0 ? (
                filters.map((flt) => (
                  <div key={flt.id} className="agh-filter-item">
                    <div style={{ flex: 1, minWidth: 0 }}>
                      <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
                        <span style={{ fontWeight: 600, fontSize: 13, color: 'var(--text-bright)' }}>{flt.name}</span>
                        <span className="badge mono tabular-nums">{flt.rules_count?.toLocaleString()} правил</span>
                      </div>
                      <div
                        className="mono muted"
                        style={{
                          fontSize: 11,
                          marginTop: 3,
                          overflow: 'hidden',
                          textOverflow: 'ellipsis',
                          whiteSpace: 'nowrap',
                        }}
                      >
                        {flt.url}
                      </div>
                    </div>

                    <label className="switch" title={flt.enabled ? 'Отключить подписку' : 'Включить подписку'}>
                      <input
                        type="checkbox"
                        checked={flt.enabled}
                        disabled={togglingFilterUrls.has(flt.url)}
                        onChange={() => handleToggleFilter(flt.url, flt.enabled)}
                      />
                      <span className="slider" />
                    </label>
                  </div>
                ))
              ) : (
                <div className="agh-empty-state">
                  <div className="agh-empty-icon">🛡️</div>
                  <div className="agh-empty-text">Списки фильтров не настроены</div>
                </div>
              )}
            </div>
          </div>

          {/* Пользовательские правила */}
          <div className="card" style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
              <div>
                <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                  <h2>Пользовательские правила</h2>
                  <HelpTip text="Синтаксис Adblock: ||domain^ блокирует домен и все поддомены; @@||domain^ исключает из блокировки; ! комментарий" />
                </div>
                <p className="muted" style={{ fontSize: 12, margin: 0 }}>
                  Собственные правила блокировки (||domain^) и исключений (@@||domain^)
                </p>
              </div>
              <button
                type="button"
                onClick={handleSaveRules}
                disabled={rulesSaving}
                className="btn btn-sm btn-primary"
              >
                {rulesSaving ? 'Сохранение…' : '💾 Сохранить правила'}
              </button>
            </div>

            {/* Быстрые вставки синтаксиса */}
            <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
              <button
                type="button"
                className="badge"
                style={{ cursor: 'pointer', background: 'var(--panel-2)' }}
                onClick={() => setUserRulesText((prev) => (prev ? `${prev}\n||example.com^` : '||example.com^'))}
                title="Добавить шаблон блокировки домена"
              >
                + Блок: ||domain^
              </button>
              <button
                type="button"
                className="badge"
                style={{ cursor: 'pointer', background: 'var(--panel-2)' }}
                onClick={() => setUserRulesText((prev) => (prev ? `${prev}\n@@||example.com^` : '@@||example.com^'))}
                title="Добавить шаблон белого списка"
              >
                + Белый список: @@||domain^
              </button>
              <button
                type="button"
                className="badge"
                style={{ cursor: 'pointer', background: 'var(--panel-2)' }}
                onClick={() => setUserRulesText((prev) => (prev ? `${prev}\n! Комментарий` : '! Комментарий'))}
                title="Добавить комментарий"
              >
                + Комментарий: ! Текст
              </button>
            </div>

            <textarea
              value={userRulesText}
              onChange={(e) => setUserRulesText(e.target.value)}
              placeholder="||ad.example.com^&#10;! Мой комментарий&#10;@@||whitelist.example.com^"
              rows={14}
              className="agh-rules-editor"
            />
          </div>
        </div>
      )}

      {/* TAB 4: DNS ПЕРЕОПРЕДЕЛЕНИЯ (REWRITES) */}
      {activeSubTab === 'rewrites' && (
        <div style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
          {/* Форма добавления */}
          <div className="card">
            <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
              <h2>Добавить DNS Rewrite</h2>
              <HelpTip text="Локальная подмена адреса сайта на нужный IP или имя внутри домашней сети" />
            </div>
            <p className="muted" style={{ fontSize: 12.5, margin: '0 0 14px' }}>
              Переопределение доменного имени на произвольный IP-адрес или CNAME для локальной сети и сервисов
            </p>

            <form onSubmit={handleAddRewrite} style={{ display: 'flex', gap: 10, flexWrap: 'wrap', alignItems: 'center' }}>
              <input
                type="text"
                value={newRewriteDomain}
                onChange={(e) => setNewRewriteDomain(e.target.value)}
                placeholder="Домен (например, router.lan или *.local)"
                className="input"
                style={{ flex: 1, minWidth: 200 }}
              />
              <input
                type="text"
                value={newRewriteAnswer}
                onChange={(e) => setNewRewriteAnswer(e.target.value)}
                placeholder="IP-адрес или целевой CNAME (192.168.1.1)"
                className="input"
                style={{ flex: 1, minWidth: 200 }}
              />
              <button
                type="submit"
                disabled={rewriteAdding}
                className="btn btn-primary"
                style={{ whiteSpace: 'nowrap' }}
              >
                {rewriteAdding ? 'Добавление…' : '+ Добавить переопределение'}
              </button>
            </form>
          </div>

          {/* Таблица существующих rewrites */}
          <div className="card">
            <h2>Текущие переопределения ({rewrites.length})</h2>

            <div className="agh-table-container" style={{ marginTop: 12 }}>
              <table className="agh-table">
                <thead>
                  <tr>
                    <th>Домен</th>
                    <th>Ответ (IP / CNAME)</th>
                    <th style={{ textAlign: 'right' }}>Действие</th>
                  </tr>
                </thead>
                <tbody>
                  {rewrites.length > 0 ? (
                    rewrites.map((r, i) => (
                      <tr key={i}>
                        <td className="mono" style={{ fontWeight: 600 }}>
                          {r.domain}
                        </td>
                        <td className="mono" style={{ color: '#34d399' }}>
                          {r.answer}
                        </td>
                        <td style={{ textAlign: 'right' }}>
                          <button
                            type="button"
                            onClick={() => handleDeleteRewrite(r)}
                            className="btn btn-xs btn-danger"
                          >
                            Удалить
                          </button>
                        </td>
                      </tr>
                    ))
                  ) : (
                    <tr>
                      <td colSpan={3}>
                        <div className="agh-empty-state">
                          <div className="agh-empty-icon">🔀</div>
                          <div className="agh-empty-text">Нет настроенных DNS переопределений</div>
                        </div>
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            </div>
          </div>
        </div>
      )}

      {/* TAB 5: ДИАГНОСТИКА И СЕТЬ */}
      {activeSubTab === 'diagnostics' && (
        <div style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
          <div className="grid2">
            <div className="card">
              <h2>Состояние портов и слушателей</h2>
              <ul className="kv">
                <li>
                  <span>Порт 53 (DNS UDP Listener):</span>
                  <span
                    className={
                      diagnostics?.port_53_status === 'active' ? 'badge badge-flow-ok' : 'badge badge-flow-blocked'
                    }
                  >
                    {diagnostics?.port_53_status === 'active' ? 'Открыт и отвечает' : 'Не отвечает'}
                  </span>
                </li>
                <li>
                  <span>Порт 3000 (Веб-интерфейс):</span>
                  <span
                    className={
                      diagnostics?.port_3000_status === 'active' ? 'badge badge-flow-ok' : 'badge badge-flow-blocked'
                    }
                  >
                    {diagnostics?.port_3000_status === 'active' ? 'Активен' : 'Не отвечает'}
                  </span>
                </li>
                <li>
                  <span>Перехват iptables NAT (Port 53):</span>
                  <span className={diagnostics?.iptables_redirect_active ? 'badge badge-flow-ok' : 'badge'}>
                    {diagnostics?.iptables_redirect_active ? 'Активен' : 'Отключен'}
                  </span>
                </li>
              </ul>
            </div>

            <div className="card">
              <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                <h2>Системные файлы и watchdog</h2>
                <HelpTip text="Автооткат правил iptables 53->5353, если AdGuard Home перестал отвечать на DNS" />
              </div>
              <ul className="kv">
                <li>
                  <span>Служба Entware:</span>
                  <span className="mono" style={{ fontSize: 11 }}>
                    {diagnostics?.detected_service_path || 'Не найдена'}
                  </span>
                </li>
                <li>
                  <span>Файл конфигурации:</span>
                  <span className="mono" style={{ fontSize: 11 }}>
                    {diagnostics?.detected_config_path || 'Не найден'}
                  </span>
                </li>
                <li>
                  <span>Защитный откат DNS (Watchdog):</span>
                  <span className={config?.failsafe_rollback && status?.running ? 'badge badge-flow-ok' : 'badge'} data-testid="adguard-watchdog-badge">
                    {config?.failsafe_rollback && status?.running ? 'Активен' : 'Отключен'}
                  </span>
                </li>
              </ul>
            </div>
          </div>

          {/* Рекомендации */}
          {diagnostics?.recommendations && diagnostics.recommendations.length > 0 && (
            <div className="card">
              <h2>Рекомендации системы</h2>
              <ul style={{ margin: '8px 0 0', paddingLeft: 18, color: 'var(--text)' }}>
                {diagnostics.recommendations.map((rec, i) => (
                  <li key={i} style={{ marginBottom: 4, fontSize: 13 }}>
                    {rec.replace(/\s*или выполните\s*['"]opkg install adguardhome['"]/gi, '')}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}

      {/* TAB 6: НАСТРОЙКИ ИНТЕГРАЦИИ */}
      {activeSubTab === 'settings' && (
        <form onSubmit={handleSaveSettings} className="card" style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
          <div>
            <h2>Параметры подключения к AdGuard Home</h2>
            <p className="muted" style={{ fontSize: 12.5, margin: '2px 0 0' }}>
              Настройка хоста, порта и авторизации панели управления
            </p>
          </div>

          <div className="grid2" style={{ gap: 14 }}>
            <div>
              <label style={{ display: 'flex', alignItems: 'center', gap: 4, fontSize: 12, color: 'var(--muted)', marginBottom: 6, fontWeight: 500 }}>
                <span>Режим интеграции</span>
                <HelpTip text="Managed — панель сама ставит и настраивает AdGuard на роутере; External — подключение к уже работающему серверу" />
              </label>
              <select
                value={settingsForm.integration_mode}
                onChange={(e) => {
                  formDirtyRef.current = true
                  const mode = e.target.value === 'external' ? 'external' : 'managed'
                  setSettingsForm({ ...settingsForm, integration_mode: mode })
                }}
                className="select"
                style={{ width: '100%' }}
              >
                <option value="managed">Managed (на роутере Keenetic / Entware)</option>
                <option value="external">External (внешний сервер AdGuard Home)</option>
              </select>
            </div>

            <div>
              <label style={{ display: 'block', fontSize: 12, color: 'var(--muted)', marginBottom: 6, fontWeight: 500 }}>
                Хост API
              </label>
              <input
                type="text"
                value={settingsForm.host}
                onChange={(e) => { formDirtyRef.current = true; setSettingsForm({ ...settingsForm, host: e.target.value }) }}
                className="input"
                style={{ width: '100%' }}
              />
            </div>

            <div>
              <label style={{ display: 'block', fontSize: 12, color: 'var(--muted)', marginBottom: 6, fontWeight: 500 }}>
                HTTP Порт API (по умолчанию 3000)
              </label>
              <input
                type="number"
                value={settingsForm.http_port}
                min={1}
                max={65535}
                data-testid="adguard-http-port-input"
                onChange={(e) => {
                  formDirtyRef.current = true
                  const parsed = parseInt(e.target.value, 10)
                  setSettingsForm({ ...settingsForm, http_port: Number.isNaN(parsed) ? 0 : parsed })
                }}
                className="input"
                style={{ width: '100%' }}
              />
            </div>

            <div>
              <label style={{ display: 'flex', alignItems: 'center', gap: 4, fontSize: 12, color: 'var(--muted)', marginBottom: 6, fontWeight: 500 }}>
                <span>DNS Порт (по умолчанию 5354)</span>
                <HelpTip text="Локальный DNS-порт AdGuard Home на роутере (5353/5354), на который iptables перенаправляет трафик с порта 53" />
              </label>
              <input
                type="number"
                value={settingsForm.dns_port}
                min={1}
                max={65535}
                data-testid="adguard-dns-port-input"
                onChange={(e) => {
                  formDirtyRef.current = true
                  const parsed = parseInt(e.target.value, 10)
                  setSettingsForm({ ...settingsForm, dns_port: Number.isNaN(parsed) ? 0 : parsed })
                }}
                className="input"
                style={{ width: '100%' }}
              />
            </div>

            <div>
              <label style={{ display: 'block', fontSize: 12, color: 'var(--muted)', marginBottom: 6, fontWeight: 500 }}>
                Логин веб-панели AGH (опционально)
              </label>
              <input
                type="text"
                value={settingsForm.username || ''}
                onChange={(e) => { formDirtyRef.current = true; setSettingsForm({ ...settingsForm, username: e.target.value }) }}
                placeholder="admin"
                className="input"
                style={{ width: '100%' }}
              />
            </div>

            <div>
              <label style={{ display: 'block', fontSize: 12, color: 'var(--muted)', marginBottom: 6, fontWeight: 500 }}>
                Пароль веб-панели AGH (опционально)
              </label>
              <input
                type="password"
                value={settingsForm.password || ''}
                onChange={(e) => { formDirtyRef.current = true; setSettingsForm({ ...settingsForm, password: e.target.value }) }}
                placeholder="••••••••"
                className="input"
                style={{ width: '100%' }}
              />
            </div>
          </div>

          <div style={{ display: 'flex', justifyContent: 'flex-end', marginTop: 8 }}>
            <button type="submit" className="btn btn-primary" disabled={savingSettings || config === null}>
              {savingSettings ? '⏳ Сохранение…' : '💾 Сохранить параметры'}
            </button>
          </div>
        </form>
      )}
    </div>
  )
}
