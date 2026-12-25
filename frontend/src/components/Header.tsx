import { useState, useEffect, useRef } from 'react'
import { apiGet, apiPost } from '../api'
import type { ServiceState, StatusInfo, SystemStats } from '../types'
import { useUpdateCheck } from '../hooks/useUpdateCheck'
import { isUpdateAvailable } from '../utils/version'
import { isLiteEdition } from '../utils/edition'
import { HelpTip } from './ui/HelpTip'
import {
  IconEdit,
  IconHelp,
  IconMoon,
  IconRefresh,
  IconSettings,
  IconStop,
  IconSun,
  IconZap,
} from './ui/Icons'

export function shouldHighlightZapretPill(
  zapret: StatusInfo['zapret'] | undefined,
  updateAvailableOverride: boolean | null,
): boolean {
  if (!zapret?.installed || !zapret?.running) return false
  return updateAvailableOverride !== null
    ? updateAvailableOverride
    : Boolean(zapret.update_available)
}

export function is5AmCheckDue(lastCheckMs: number, nowMs?: number): boolean {
  const now = nowMs !== undefined ? new Date(nowMs) : new Date()
  if (now.getFullYear() < 2024) return false
  if (!lastCheckMs) return true
  const today5am = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 5, 0, 0, 0).getTime()
  if (now.getTime() >= today5am) {
    return lastCheckMs < today5am
  } else {
    const yesterday5am = today5am - 24 * 60 * 60 * 1000
    return lastCheckMs < yesterday5am
  }
}

interface HeaderProps {
  status: StatusInfo | null
  notify: (msg: string, isError?: boolean) => void
  refresh: () => Promise<void>
  onSwitchTab: (tab: string) => void
  activeTab?: string
  theme?: 'dark' | 'light'
  onToggleTheme?: () => void
  onOpenEditor?: () => void
  onOpenUpdateModal?: () => void
  onOpenMihomoModal?: () => void
  onOpenZapretModal?: () => void
  authStatus?: { enabled: boolean; authenticated: boolean }
  onLogout?: () => void
}


function IconCpu() {
  return (
    <svg className="hig-icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="4" y="4" width="16" height="16" rx="2" />
      <rect x="9" y="9" width="6" height="6" />
      <path d="M9 1v3M15 1v3M9 20v3M15 20v3M20 9h3M20 14h3M1 9h3M1 14h3" />
    </svg>
  )
}

function IconBox() {
  return (
    <svg className="hig-icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z" />
      <polyline points="3.27 6.96 12 12.01 20.73 6.96" />
      <line x1="12" y1="22.08" x2="12" y2="12" />
    </svg>
  )
}

function IconPlay() {
  return (
    <svg className="hig-icon" width="14" height="14" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <polygon points="6 3 20 12 6 21 6 3" />
    </svg>
  )
}

function IconLogOut() {
  return (
    <svg className="hig-icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" />
      <polyline points="16 17 21 12 16 7" />
      <line x1="21" y1="12" x2="9" y2="12" />
    </svg>
  )
}


function BrandLogoIcon() {
  return (
    <svg
      className="header-brand-icon"
      width="28"
      height="28"
      viewBox="0 0 28 28"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
    >
      <defs>
        <linearGradient id="brandIconGrad" x1="2" y1="2" x2="26" y2="26" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#00D3F2" />
          <stop offset="50%" stopColor="#2B7FFF" />
          <stop offset="100%" stopColor="#155DFC" />
        </linearGradient>
        <linearGradient id="brandGlowGrad" x1="0" y1="0" x2="28" y2="28" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#00D3F2" stopOpacity="0.25" />
          <stop offset="100%" stopColor="#155DFC" stopOpacity="0.08" />
        </linearGradient>
      </defs>
      {/* Мягкая фоновая сфера */}
      <circle cx="14" cy="14" r="13" fill="url(#brandGlowGrad)" />
      <circle cx="14" cy="14" r="12.5" stroke="url(#brandIconGrad)" strokeWidth="1.6" />
      {/* Меридиан и экватор глобуса */}
      <ellipse cx="14" cy="14" rx="5.2" ry="12.5" stroke="#00D3F2" strokeWidth="1.1" strokeOpacity="0.4" />
      <path d="M 2 14 H 26" stroke="#00D3F2" strokeWidth="1.1" strokeOpacity="0.4" />
      {/* Динамическая кривая маршрутизации трафика (route flow) */}
      <path
        d="M 5 19.5 C 8.5 24, 18.5 24, 22.5 18 C 25.5 13, 22 6, 14 5 C 8.5 4.5, 4.5 9, 6.5 15 C 8 19, 14 19.5, 18 16"
        stroke="url(#brandIconGrad)"
        strokeWidth="2.2"
        strokeLinecap="round"
      />
      {/* Узлы сети (active nodes) */}
      <circle cx="18" cy="16" r="2" fill="#00D3F2" />
      <circle cx="6.5" cy="15" r="1.3" fill="#2B7FFF" />
    </svg>
  )
}

export default function Header({
  status,
  notify,
  refresh,
  onSwitchTab,
  activeTab,
  theme = 'dark',
  onToggleTheme,
  onOpenEditor,
  onOpenUpdateModal,
  onOpenMihomoModal,
  onOpenZapretModal,
  authStatus,
  onLogout,
}: HeaderProps) {
  const [pending, setPending] = useState(false)
  const [liveMetrics, setLiveMetrics] = useState<SystemStats | null>(null)
  const [updateAvailable, setUpdateAvailable] = useState(false)
  const [latestVersion, setLatestVersion] = useState('')
  const liteMode = isLiteEdition(status)
  const showZapretPill = !liteMode || !status?.zapret || status.zapret.installed

  const isRunning = !status
    ? false
    : status.service_stopped
    ? false
    : status.service_running !== undefined
    ? status.service_running
    : Boolean(status.failover?.enabled)

  // Периодическое обновление метрик (раз в 5 сек с защитой от наложения запросов)
  useEffect(() => {
    let active = true
    let inFlight = false
    const fetchMetrics = async () => {
      if (document.hidden || inFlight) return
      inFlight = true
      try {
        const data = await apiGet<SystemStats>('system/metrics')
        if (active && data) {
          setLiveMetrics(data)
        }
      } catch {
        /* временный сбой соединения — не прерываем таймер */
      } finally {
        inFlight = false
      }
    }

    fetchMetrics()
    const timer = setInterval(fetchMetrics, 5000)
    return () => {
      active = false
      clearInterval(timer)
    }
  }, [])

  // Панель XKeen Route: используем общий поллер обновлений
  const { updateInfo: appUpdateInfo } = useUpdateCheck()
  useEffect(() => {
    if (appUpdateInfo) {
      setUpdateAvailable(Boolean(appUpdateInfo.update_available))
      setLatestVersion(appUpdateInfo.latest || '')
    }
  }, [appUpdateInfo])

  // Периодическая проверка обновления ядра Mihomo
  const [mihomoUpdateAvailable, setMihomoUpdateAvailable] = useState(false)
  const [mihomoLatestVersion, setMihomoLatestVersion] = useState('')

  useEffect(() => {
    // Проверка ядра Mihomo не зависит от установки Zapret (Lite-редакция)
    let active = true
    let inFlight = false
    const checkMihomoUpdate = async () => {
      if (document.hidden || inFlight) return
      inFlight = true
      try {
        const res = await apiGet<{ current_version: string; latest_version: string }>('mihomo/releases?light=1')
        if (active && res) {
          const cur = res.current_version || ''
          const lat = res.latest_version || ''
          const hasUpd = isUpdateAvailable(cur, lat)
          setMihomoUpdateAvailable(hasUpd)
          setMihomoLatestVersion(lat)
        }
      } catch {
        /* игнорируем ошибку сети */
      } finally {
        inFlight = false
      }
    }

    checkMihomoUpdate()
    const timer = setInterval(checkMihomoUpdate, 900_000)
    return () => {
      active = false
      clearInterval(timer)
    }
  }, [])

  // Запрет статус и обновление (проверка в 5:00 утра раз в сутки)
  const [zapretUpdateAvailable, setZapretUpdateAvailable] = useState<boolean | null>(null)
  const [zapretLatestVersion, setZapretLatestVersion] = useState<string | null>(null)
  const [zapretVersion, setZapretVersion] = useState('')
  const [zapretEngine, setZapretEngine] = useState<'v1' | 'v2'>('v1')

  const zapretInstalled = Boolean(status?.zapret?.installed)
  const zapretRunning = Boolean(status?.zapret?.running)
  const effectiveZapretUpdate = shouldHighlightZapretPill(status?.zapret, zapretUpdateAvailable)

  const effectiveZapretLatest =
    zapretLatestVersion !== null
      ? zapretLatestVersion
      : (status?.zapret?.latest_version || '')

  useEffect(() => {
    const handleZapretUpdated = (
      e: Event
    ) => {
      const customEvent = e as CustomEvent<{
        update_available?: boolean
        engine?: 'v1' | 'v2'
        version?: string
        latest_version?: string
      }>
      if (customEvent.detail) {
        if (customEvent.detail.update_available !== undefined) {
          setZapretUpdateAvailable(Boolean(customEvent.detail.update_available))
        }
        if (customEvent.detail.engine) setZapretEngine(customEvent.detail.engine)
        if (customEvent.detail.version) setZapretVersion(customEvent.detail.version)
        if (customEvent.detail.latest_version) setZapretLatestVersion(customEvent.detail.latest_version)
      } else {
        setZapretUpdateAvailable(false)
      }
    }
    window.addEventListener('xr:zapret-updated', handleZapretUpdated)
    return () => window.removeEventListener('xr:zapret-updated', handleZapretUpdated)
  }, [])

  useEffect(() => {
    if (status?.zapret) {
      if (status.zapret.engine) {
        setZapretEngine(status.zapret.engine)
      }
      if (status.zapret.version) {
        setZapretVersion(status.zapret.version)
      }
      if (status.zapret.update_available !== undefined) {
        setZapretUpdateAvailable(Boolean(status.zapret.update_available))
      }
      if (status.zapret.latest_version) {
        setZapretLatestVersion(status.zapret.latest_version)
      }
    }
  }, [status?.zapret])

  useEffect(() => {
    if (!showZapretPill) return
    let active = true
    const checkZapretDaily = async (force = false) => {
      if (document.hidden) return
      const lastCheckStr = localStorage.getItem('xr_zapret_last_check')
      const lastCheckMs = lastCheckStr ? parseInt(lastCheckStr, 10) : 0
      if (!force && !is5AmCheckDue(lastCheckMs)) {
        return
      }

      try {
        const res = await apiGet<{
          current_engine?: 'v1' | 'v2'
          current_version?: string
          label?: string
          latest_version?: string
          update_available?: boolean
        }>('zapret/update/check')
        if (active && res) {
          localStorage.setItem('xr_zapret_last_check', Date.now().toString())
          if (res.update_available !== undefined) {
            setZapretUpdateAvailable(Boolean(res.update_available))
          }
          if (res.latest_version) setZapretLatestVersion(res.latest_version)
          if (res.current_version) setZapretVersion(res.current_version)
          if (res.current_engine) setZapretEngine(res.current_engine)
        }
      } catch {
        /* игнорируем ошибку сети */
      }
    }

    checkZapretDaily()
    const timer = setInterval(() => checkZapretDaily(false), 60_000)
    return () => {
      active = false
      clearInterval(timer)
    }
  }, [showZapretPill])

  // Память и CPU (живые из 1-секундного таймера либо из статуса)
  const currentMetrics = liveMetrics || status?.system
  const memUsed = Math.round(currentMetrics?.memory_used_mb ?? 0)
  const memTotal = Math.round(currentMetrics?.memory_total_mb ?? 0)
  const cpuPercent = Math.round(currentMetrics?.cpu_percent ?? 0)
  const appMemMb = Math.round(currentMetrics?.app_memory_mb ?? 0)
  const appCpu = Math.round(currentMetrics?.app_cpu_percent ?? 0)
  const coreMemMb = Math.round(currentMetrics?.core_memory_mb ?? 0)
  const totalXkeenMem = Math.round(currentMetrics?.total_xkeen_memory_mb ?? (appMemMb + coreMemMb))

  const mihomoVersion = status?.mihomo_version || '—'
  const appVersion = status?.version ? status.version.replace(/^v/, '') : '—'
  const zapretEngineLabel = zapretEngine === 'v2' ? 'Zapret 2' : 'Zapret 1'
  const rawZapretVersion = zapretVersion || status?.zapret?.version || ''
  const zapretVersionDisplay = rawZapretVersion
    ? (rawZapretVersion.startsWith('v') ? rawZapretVersion : `v${rawZapretVersion}`)
    : '—'

  const [serviceFeedback, setServiceFeedback] = useState<{ text: string; type: 'info' | 'success' | 'error' } | null>(null)
  const [liveTransition, setLiveTransition] = useState<{
    state: ServiceState
    progress: number
    label: string | null
  } | null>(null)
  const [showStopConfirm, setShowStopConfirm] = useState(false)
  const stopWrapRef = useRef<HTMLDivElement | null>(null)

  // Поллинг прогресса переключения сервиса (/api/status каждые 450мс во время операции)
  useEffect(() => {
    if (!pending) return
    let active = true
    let inFlight = false
    const controller = new AbortController()
    const poll = async () => {
      if (document.hidden || inFlight) return
      inFlight = true
      try {
        const st = await apiGet<StatusInfo>('status', controller.signal)
        if (!active || !st) return
        if (st.service_state) {
          setLiveTransition({
            state: st.service_state,
            progress: typeof st.service_progress === 'number' ? st.service_progress : 0,
            label: st.service_phase_label ?? null,
          })
        }
      } catch {
        /* ignore transient poll error during restart */
      } finally {
        inFlight = false
      }
    }
    const timer = window.setInterval(() => {
      void poll()
    }, 450)
    return () => {
      active = false
      controller.abort()
      window.clearInterval(timer)
    }
  }, [pending])

  const effectiveServiceState: ServiceState = (() => {
    if (liveTransition) return liveTransition.state
    if (status?.service_state) return status.service_state
    if (!status) return 'stopped'
    if (status.service_stopped) return 'stopped'
    if (status.service_running === false || status.mihomo_available === false) return 'degraded'
    return isRunning ? 'running' : 'stopped'
  })()

  const isTransitionState =
    effectiveServiceState === 'starting' ||
    effectiveServiceState === 'restarting' ||
    effectiveServiceState === 'applying' ||
    effectiveServiceState === 'stopping'

  const effectiveProgress = (() => {
    if (!isTransitionState) return 0
    const raw = liveTransition?.progress ?? status?.service_progress ?? 0
    return Math.max(8, Math.min(100, raw))
  })()

  const effectivePhaseLabel = (() => {
    if (liveTransition?.label) return liveTransition.label
    if (serviceFeedback) return serviceFeedback.text
    if (status?.service_phase_label) return status.service_phase_label
    if (!status) return 'Проверка...'
    switch (effectiveServiceState) {
      case 'running':
        return 'Сервис запущен'
      case 'starting':
        return 'Запуск служб…'
      case 'restarting':
        return 'Перезапуск служб…'
      case 'applying':
        return 'Применение маршрутов…'
      case 'stopping':
        return 'Остановка служб…'
      case 'degraded':
        return 'Сбой ядра / переподключение'
      case 'stopped':
      default:
        return 'Сервис остановлен'
    }
  })()

  useEffect(() => {
    if (!isRunning || pending) {
      setShowStopConfirm(false)
    }
  }, [isRunning, pending])

  useEffect(() => {
    if (!showStopConfirm) return
    const handleKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setShowStopConfirm(false)
      }
    }
    const handleOutside = (e: Event) => {
      const target = e.target as Node | null
      if (target && stopWrapRef.current && !stopWrapRef.current.contains(target)) {
        setShowStopConfirm(false)
      }
    }
    document.addEventListener('keydown', handleKey)
    document.addEventListener('mousedown', handleOutside, true)
    document.addEventListener('touchstart', handleOutside, true)
    return () => {
      document.removeEventListener('keydown', handleKey)
      document.removeEventListener('mousedown', handleOutside, true)
      document.removeEventListener('touchstart', handleOutside, true)
    }
  }, [showStopConfirm])

  const handleRestart = async () => {
    if (pending) return
    setPending(true)
    setLiveTransition({ state: 'restarting', progress: 15, label: 'Перезапуск служб…' })
    setServiceFeedback({ text: 'Перезапуск служб…', type: 'info' })
    try {
      const res = await apiPost<{ message?: string }>('xkeen/service', { action: 'restart_all' })
      const msg = res?.message || 'Все компоненты (XKeen, Mihomo, Zapret, Панель) успешно перезапущены!'
      notify(msg)
      setLiveTransition(null)
      setServiceFeedback({ text: 'Все службы перезапущены', type: 'success' })
      setTimeout(() => setServiceFeedback(null), 4000)
      await new Promise((r) => setTimeout(r, 1200))
      window.dispatchEvent(new CustomEvent('xr:data-changed'))
      window.dispatchEvent(new CustomEvent('xr:refresh-status'))
      await refresh()
    } catch (e) {
      const err = e instanceof Error ? e.message : 'Ошибка перезапуска сервисов'
      notify(err, true)
      setLiveTransition(null)
      setServiceFeedback({ text: err, type: 'error' })
      setTimeout(() => setServiceFeedback(null), 5000)
    } finally {
      setLiveTransition(null)
      setPending(false)
    }
  }

  const handleToggle = async () => {
    if (pending) return
    setPending(true)
    const nextAction = isRunning ? 'stop' : 'start'
    setLiveTransition({
      state: nextAction === 'stop' ? 'stopping' : 'starting',
      progress: 15,
      label: nextAction === 'stop' ? 'Остановка служб…' : 'Запуск служб…',
    })
    setServiceFeedback({
      text: nextAction === 'stop' ? 'Остановка служб…' : 'Запуск служб…',
      type: 'info',
    })
    try {
      const res = await apiPost<{ message?: string; service_running?: boolean; service_stopped?: boolean }>(
        'xkeen/service',
        { action: nextAction }
      )
      const msg = res?.message || (nextAction === 'stop'
        ? 'Все службы (XKeen, Mihomo, Zapret) остановлены. Трафик идёт напрямую.'
        : 'Все службы успешно запущены!')
      notify(msg)
      setLiveTransition(null)
      setServiceFeedback({
        text: nextAction === 'stop' ? 'Службы остановлены (DIRECT)' : 'Все службы запущены',
        type: 'success',
      })
      setTimeout(() => setServiceFeedback(null), 4000)
      window.dispatchEvent(new CustomEvent('xr:data-changed'))
      window.dispatchEvent(new CustomEvent('xr:refresh-status'))
      await refresh()
    } catch (e) {
      const err = e instanceof Error ? e.message : 'Ошибка переключения сервиса'
      notify(err, true)
      setLiveTransition(null)
      setServiceFeedback({ text: err, type: 'error' })
      setTimeout(() => setServiceFeedback(null), 5000)
    } finally {
      setLiveTransition(null)
      setPending(false)
    }
  }

  const cpuTemp = currentMetrics?.cpu_temp_c != null ? Math.round(currentMetrics.cpu_temp_c) : undefined
  const appVersionDisplay = appVersion !== '—' && !appVersion.startsWith('v') ? `v${appVersion}` : appVersion
  const showBetaBadge = (appVersion.includes('-') || appUpdateInfo?.channel === 'beta') && !appVersion.toLowerCase().includes('beta')

  return (
    <header className="header-bar header-toolbar">
      {/* 1. ЛОГОТИП */}
      <div className="header-brand-group">
        <a
          href="#dashboard"
          className="header-brand-link"
          onClick={(e) => {
            e.preventDefault()
            onSwitchTab('dashboard')
          }}
        >
          <BrandLogoIcon />
          <span className="header-brand-text">XKeen Route</span>
        </a>
      </div>

      {/* 2. СТАТУС (компактный статус-виджет + выпадающий Apple-style стек сервисов и памяти при наведении) */}
      <div className="header-status-group" data-testid="header-status-group">
        <div
          className={`status-badge-custom ${!status && !liveTransition ? 'status-badge-loading' : `status-badge-${effectiveServiceState}`}`}
          data-service-state={!status && !liveTransition ? 'loading' : effectiveServiceState}
          onClick={(e) => {
            if ((e.target as HTMLElement).closest('button')) return
            onSwitchTab('dashboard')
          }}
          onKeyDown={(e) => {
            if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) {
              e.preventDefault()
              onSwitchTab('dashboard')
            }
          }}
          role="button"
          tabIndex={0}
          title="Нажмите для перехода в Дашборд / Диспетчер задач"
        >
          {isTransitionState && (
            <div className="status-badge-progress-track" aria-hidden="true">
              <div
                className={`status-badge-progress-fill status-progress-${effectiveServiceState}`}
                data-testid="header-service-progress"
                style={{ width: `${effectiveProgress}%` }}
              />
            </div>
          )}
          <div className="status-badge-content">
            <div className="status-badge-row1">
              <span className={`status-dot ${!status && !liveTransition ? 'status-dot-loading' : `status-dot-${effectiveServiceState}`}`} />
              <span
                className="status-label"
                style={serviceFeedback && !liveTransition ? {
                  color: serviceFeedback.type === 'error' ? '#ef4444' : serviceFeedback.type === 'success' ? '#22c55e' : '#38bdf8',
                  fontWeight: 600,
                } : undefined}
                data-testid="header-status-label"
              >
                {effectivePhaseLabel}
              </span>
              <HelpTip
                className="header-inline-helptip"
                label="Расшифровка метрик роутера"
                text="Занято ОЗУ роутера, нагрузка CPU, температура чипа и память ядра прокси (XR)"
              />
            </div>
            <div className="status-badge-row2 tabular-nums">
              <span
                className="status-stat"
                title={memTotal > 0
                  ? `Оперативная память роутера: ${memUsed} из ${memTotal} МБ (${Math.round((memUsed / memTotal) * 100)}%)\nПотребление XKeen: всего ${totalXkeenMem > 0 ? totalXkeenMem : appMemMb} МБ (XR: ${appMemMb} МБ, Mihomo: ${coreMemMb > 0 ? coreMemMb + ' МБ' : '—'})`
                  : 'Оперативная память роутера'}
              >
                <span>{memTotal > 0 ? `${memUsed}/${memTotal} МБ` : '—'}</span>
              </span>
              <span className="status-stat-sep">·</span>
              <span className="status-stat" title={`Нагрузка на процессор роутера: ${cpuPercent}%`}>
                <span>{cpuPercent}%</span>
              </span>
              {(cpuTemp !== undefined && cpuTemp !== null) && (
                <>
                  <span className="status-stat-sep">·</span>
                  <span
                    className="status-stat"
                    title={`Температура процессора: ${cpuTemp}°C${cpuTemp > 90 ? ' (ВНИМАНИЕ: Критический нагрев выше 90°C!)' : ''}`}
                  >
                    <span style={cpuTemp > 90 ? { color: '#ef4444', fontWeight: 'bold' } : {}}>
                      {cpuTemp}°C
                    </span>
                  </span>
                </>
              )}
              {(totalXkeenMem > 0 || appMemMb > 0) && (
                <>
                  <span className="status-stat-sep">·</span>
                  <span
                    className="status-stat"
                    title={`Потребление XKeen: всего ${totalXkeenMem > 0 ? totalXkeenMem : appMemMb} МБ RAM (Панель XR: ${appMemMb} МБ, Ядро Mihomo: ${coreMemMb > 0 ? coreMemMb + ' МБ' : '—'}), CPU: ${appCpu}%`}
                  >
                    <span className="status-xr-label">XR: </span>
                    <span>{totalXkeenMem > 0 ? totalXkeenMem : appMemMb} МБ</span>
                  </span>
                </>
              )}
            </div>
          </div>

          {/* Всплывающее Apple-style окно информации о сервисах и памяти при наведении на статус */}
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
        </div>
      </div>

      {/* 3. БЛОК ВЕРСИЙ: 3 компактных бейджа (Mihomo, Панель, Zapret) */}
      <div className="header-versions-group">
        <button
          type="button"
          data-testid="header-mihomo-pill"
          className={`header-pill-btn ${mihomoUpdateAvailable ? 'header-pill-update-green' : ''}`}
          onClick={() => {
            if (onOpenMihomoModal) {
              onOpenMihomoModal()
            } else {
              onSwitchTab('servers')
            }
          }}
          title={
            mihomoUpdateAvailable
              ? `Доступно обновление ядра Mihomo до ${mihomoLatestVersion}! Нажмите для установки`
              : `Управление ядром Mihomo (версия: ${mihomoVersion})`
          }
        >
          <IconCpu />
          <span className="header-pill-title">Mihomo</span>
          <span className="header-pill-subtitle tabular-nums">{mihomoVersion}</span>
          {mihomoUpdateAvailable && (
            <span
              className="update-pill-badge update-pill-badge-green tabular-nums"
              data-testid="mihomo-update-badge"
              title={`Доступна новая версия ${mihomoLatestVersion}`}
            >
              ↑ {mihomoLatestVersion.replace(/^v/, '')}
            </span>
          )}
        </button>

        <button
          type="button"
          data-testid="header-app-pill"
          className={`header-pill-btn ${updateAvailable ? 'header-pill-update-blue' : ''}`}
          onClick={() => {
            if (onOpenUpdateModal) {
              onOpenUpdateModal()
            }
          }}
          title={
            updateAvailable
              ? `Доступно обновление XKeen Route до ${latestVersion}! Нажмите для установки`
              : `Версия XKeen Route: ${appVersionDisplay}. Нажмите для управления версией`
          }
        >
          <IconBox />
          <span className="header-pill-title">Панель</span>
          {liteMode && (
            <span
              data-testid="header-lite-badge"
              style={{
                fontSize: 9,
                fontWeight: 700,
                padding: '1px 5px',
                borderRadius: 4,
                background: 'rgba(16, 185, 129, 0.18)',
                color: '#34d399',
                border: '1px solid rgba(16, 185, 129, 0.4)',
                whiteSpace: 'nowrap',
                lineHeight: 1.2,
              }}
            >
              LITE
            </span>
          )}
          {showBetaBadge && (
            <span
              style={{
                fontSize: 9,
                fontWeight: 700,
                padding: '1px 4px',
                borderRadius: 4,
                background: 'rgba(245, 158, 11, 0.2)',
                color: '#fbbf24',
                border: '1px solid rgba(245, 158, 11, 0.35)',
                whiteSpace: 'nowrap',
                lineHeight: 1.2,
              }}
            >
              BETA
            </span>
          )}
          <span className="header-pill-subtitle tabular-nums">{appVersionDisplay}</span>
          {updateAvailable && (
            <span
              className="update-pill-badge update-pill-badge-blue tabular-nums"
              data-testid="app-update-badge"
              title={`Доступна новая версия ${latestVersion}`}
            >
              ↑ {latestVersion.replace(/^v/, '')}
            </span>
          )}
        </button>

        {showZapretPill && (
          <button
            type="button"
            data-testid="header-zapret-pill"
            className={`header-pill-btn ${effectiveZapretUpdate ? 'header-pill-update-green' : ''}`}
            onClick={() => {
              if (onOpenZapretModal) {
                onOpenZapretModal()
              } else {
                window.dispatchEvent(new CustomEvent('xr:open-zapret-modal'))
              }
              onSwitchTab('zapret')
            }}
            title={
              !zapretInstalled
                ? 'Zapret не установлен. Нажмите для установки и настройки'
                : !zapretRunning
                ? `${zapretEngineLabel} ${zapretVersionDisplay} (остановлен). Нажмите для управления Zapret`
                : effectiveZapretUpdate
                ? `Доступно обновление Zapret до ${effectiveZapretLatest || 'новой версии'}! Нажмите для перехода`
                : `${zapretEngineLabel} ${zapretVersionDisplay}. Нажмите для управления Zapret`
            }
          >
            <IconZap size={16} />
            <span className="header-pill-title">{zapretEngineLabel}</span>
            <span className="header-pill-subtitle tabular-nums">{zapretVersionDisplay}</span>
            {effectiveZapretUpdate && (
              <span
                className="update-pill-badge update-pill-badge-green tabular-nums"
                data-testid="zapret-update-badge"
                title={`Доступна новая версия ${effectiveZapretLatest}`}
              >
                ↑ {(effectiveZapretLatest || '').replace(/^v/, '')}
              </span>
            )}
          </button>
        )}

        <HelpTip
          className="header-inline-helptip"
          label="О версиях ядра и модулей"
          text="Версия активного прокси-ядра (Mihomo), веб-панели XKeen Route и модуля обхода DPI (Zapret); цветная метка со стрелкой означает доступное обновление."
        />
      </div>

      {/* 4. ЗАПУСК / ОСТАНОВКА (красный только для остановки с защитой от случайного клика) */}
      <div className="header-service-actions">
        <button
          type="button"
          className="header-action-btn"
          data-testid="header-restart-btn"
          onClick={handleRestart}
          disabled={pending}
          aria-label="Перезапустить все службы"
          title={pending ? 'Выполняется перезапуск служб…' : 'Перезапустить все службы (XKeen, Mihomo, Zapret, Панель)'}
        >
          <IconRefresh size={16} className={pending ? 'spin-icon' : ''} />
        </button>

        <div className="header-stop-wrap" ref={stopWrapRef}>
          <button
            type="button"
            data-testid="header-toggle-btn"
            aria-label={isRunning ? 'Остановить службы' : 'Запустить службы'}
            aria-expanded={isRunning ? showStopConfirm : undefined}
            className={`header-action-btn ${isRunning ? 'header-action-btn-stop' : 'header-action-btn-start'}`}
            onClick={() => {
              if (isRunning) {
                setShowStopConfirm((prev) => !prev)
              } else {
                void handleToggle()
              }
            }}
            disabled={pending || !status}
            title={
              pending
                ? 'Выполняется переключение служб…'
                : isRunning
                ? 'Остановить службы (с подтверждением)'
                : 'Запустить службы'
            }
          >
            {isRunning ? <IconStop size={14} /> : <IconPlay />}
          </button>

          {isRunning && showStopConfirm && !pending && (
            <div
              className="header-stop-confirm"
              role="dialog"
              aria-label="Подтверждение остановки служб"
              data-testid="header-stop-confirm"
            >
              <div className="header-stop-confirm-title">Остановить все службы?</div>
              <div className="header-stop-confirm-desc">
                XKeen, Mihomo и Zapret будут остановлены, а весь трафик пойдёт напрямую (DIRECT).
              </div>
              <div className="header-stop-confirm-actions">
                <button
                  type="button"
                  className="btn sm ghost"
                  data-testid="header-stop-cancel-btn"
                  onClick={() => setShowStopConfirm(false)}
                >
                  Отмена
                </button>
                <button
                  type="button"
                  className="btn sm btn-danger"
                  data-testid="header-stop-confirm-btn"
                  onClick={() => {
                    setShowStopConfirm(false)
                    void handleToggle()
                  }}
                >
                  Остановить
                </button>
              </div>
            </div>
          )}
        </div>
      </div>

      {/* 5. СЛУЖЕБНЫЕ КНОПКИ (нейтральные 16px SVG, синий только при активной вкладке) */}
      <div className="header-utility-actions header-actions-right">
        <button
          type="button"
          className={`header-action-btn ${activeTab === 'help' ? 'active' : ''}`}
          onClick={() => onSwitchTab('help')}
          title="Справка, руководство пользователя и API документация"
          aria-label="Справка"
          data-testid="header-help-btn"
        >
          <span className="header-action-icon">
            <IconHelp size={16} />
          </span>
        </button>

        <button
          type="button"
          className={`header-action-btn ${activeTab === 'settings' ? 'active' : ''}`}
          onClick={() => onSwitchTab('settings')}
          title="Настройки"
          aria-label="Настройки"
          data-testid="header-settings-btn"
        >
          <span className="header-action-icon">
            <IconSettings size={16} />
          </span>
        </button>

        {onOpenEditor && (
          <button
            type="button"
            className="header-action-btn"
            onClick={onOpenEditor}
            title="Редактор конфигов"
            aria-label="Редактор конфигов"
          >
            <span className="header-action-icon">
              <IconEdit size={16} />
            </span>
          </button>
        )}

        {onToggleTheme && (
          <button
            type="button"
            className="header-action-btn"
            onClick={onToggleTheme}
            title={theme === 'dark' ? 'Переключить на светлую тему' : 'Переключить на тёмную тему'}
            aria-label={theme === 'dark' ? 'Переключить на светлую тему' : 'Переключить на тёмную тему'}
          >
            <span className="header-action-icon">
              {theme === 'dark' ? <IconMoon size={16} /> : <IconSun size={16} />}
            </span>
          </button>
        )}

        {authStatus?.enabled && authStatus?.authenticated && onLogout && (
          <button
            type="button"
            className="header-action-btn"
            onClick={onLogout}
            title="Выйти из панели"
            aria-label="Выйти из панели"
          >
            <span className="header-action-icon">
              <IconLogOut />
            </span>
          </button>
        )}
      </div>
    </header>
  )
}
