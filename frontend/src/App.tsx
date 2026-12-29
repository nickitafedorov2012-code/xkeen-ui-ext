import { useCallback, useEffect, useRef, useState, lazy, Suspense } from 'react'
import React from 'react'
import Dashboard from './components/Dashboard'
import FleetBanner from './components/FleetBanner'
import Header from './components/Header'
import LoginModal from './components/LoginModal'
import { confirmDiscardUnsaved, useHasUnsavedChanges } from './utils/dirtyGuard'

// 12 Secondary Tabs (Code Splitting via React.lazy)
const Servers = lazy(() => import('./components/Servers'))
const Devices = lazy(() => import('./components/Devices'))
const Whitelist = lazy(() => import('./components/Whitelist'))
const Zapret = lazy(() => import('./components/Zapret'))
const VkTurn = lazy(() => import('./components/VkTurn'))
const Gaming = lazy(() => import('./components/Gaming'))
const Antigravity = lazy(() => import('./components/Antigravity'))
const ConnectionsViewer = lazy(() => import('./components/ConnectionsViewer'))
const RulesViewer = lazy(() => import('./components/RulesViewer'))
const Diagnostics = lazy(() => import('./components/Diagnostics'))
const Settings = lazy(() => import('./components/Settings'))
const AdGuard = lazy(() => import('./components/AdGuard'))
const Help = lazy(() => import('./components/Help'))

// 4 Heavy Modals (Code Splitting via React.lazy)
const ConfigEditor = lazy(() => import('./components/ConfigEditor'))
const UpdateModal = lazy(() => import('./components/UpdateModal'))
const MihomoCoreModal = lazy(() => import('./components/MihomoCoreModal'))
const ZapretCoreModal = lazy(() => import('./components/ZapretCoreModal'))

import { apiGet, apiPost } from './api'
import type { AuthStatus, StatusInfo } from './types'
import { useUpdateCheck } from './hooks/useUpdateCheck'
import { tabFromHash, type TabId } from './utils/tabHash'
import { isLiteEdition } from './utils/edition'
import {
  IconActivity,
  IconAlert,
  IconCheck,
  IconDevices,
  IconGamepad,
  IconRoute,
  IconServer,
  IconShield,
  IconSliders,
  IconSparkles,
  IconStethoscope,
  IconZap,
} from './components/ui/Icons'

function IconGlobe() {
  return (
    <svg className="hig-icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <circle cx="12" cy="12" r="10" />
      <line x1="2" y1="12" x2="22" y2="12" />
      <path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z" />
    </svg>
  )
}

const TABS: { id: TabId; label: string; icon: React.ReactNode }[] = [
  { id: 'dashboard', label: 'Дашборд', icon: <IconActivity size={16} /> },
  { id: 'servers', label: 'Серверы', icon: <IconServer size={16} /> },
  { id: 'devices', label: 'Устройства', icon: <IconDevices size={16} /> },
  { id: 'whitelist', label: 'Белые списки', icon: <IconRoute size={16} /> },
  { id: 'zapret', label: 'Zapret', icon: <IconZap size={16} /> },
  { id: 'gaming', label: 'Игры', icon: <IconGamepad size={16} /> },
  { id: 'google-ai', label: 'Antigravity', icon: <IconSparkles size={16} /> },
  { id: 'adguard', label: 'AdGuard', icon: <IconShield size={16} /> },
  { id: 'connections', label: 'Соединения', icon: <IconGlobe /> },
  { id: 'rules', label: 'Правила', icon: <IconSliders size={16} /> },
  { id: 'diagnostics', label: 'Диагностика', icon: <IconStethoscope size={16} /> },
]

interface Toast {
  id: number
  msg: string
  error: boolean
  exiting?: boolean
}

const TOAST_VISIBLE_MS = 4780
const TOAST_EXIT_MS = 220

let toastSeq = 1

class ErrorBoundary extends React.Component<
  { children: React.ReactNode },
  { error: Error | null }
> {
  state = { error: null as Error | null }
  static getDerivedStateFromError(error: Error) {
    return { error }
  }
  render() {
    if (this.state.error) {
      return (
        <section className="card">
          <h2 style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <IconAlert size={18} />
            <span>Ошибка интерфейса</span>
          </h2>
          <p className="muted">{this.state.error.message}</p>
          <button className="btn" onClick={() => this.setState({ error: null })}>Перезагрузить</button>
        </section>
      )
    }
    return this.props.children
  }
}

export function TabLoadingFallback() {
  return (
    <div className="tab-skeleton" role="status" aria-label="Загрузка раздела">
      <div className="tab-skeleton-line wide" />
      <div className="tab-skeleton-line" />
      <div className="tab-skeleton-line short" />
    </div>
  )
}

export default function App() {
  const initial = tabFromHash(window.location.hash) ?? 'dashboard'
  const [tab, setTab] = useState<TabId>(initial)
  const [status, setStatus] = useState<StatusInfo | null>(null)
  const [connected, setConnected] = useState(true)
  const [toasts, setToasts] = useState<Toast[]>([])
  const liteMode = isLiteEdition(status)
  const visibleTabs = TABS.filter((t) => {
    if (!liteMode) return true
    if (t.id === 'adguard') return false
    if (t.id === 'zapret' && status?.zapret && !status.zapret.installed) return false
    return true
  })

  const tabsRef = useRef<HTMLElement | null>(null)
  const [canScrollLeft, setCanScrollLeft] = useState(false)
  const [canScrollRight, setCanScrollRight] = useState(false)

  const updateTabScrollHints = useCallback(() => {
    const el = tabsRef.current
    if (!el) return
    const left = el.scrollLeft > 6
    const right = el.scrollWidth - el.clientWidth - el.scrollLeft > 6
    setCanScrollLeft(left)
    setCanScrollRight(right)
  }, [])

  useEffect(() => {
    updateTabScrollHints()
    window.addEventListener('resize', updateTabScrollHints)
    const el = tabsRef.current
    let ro: ResizeObserver | null = null
    if (el && typeof ResizeObserver !== 'undefined') {
      ro = new ResizeObserver(() => updateTabScrollHints())
      ro.observe(el)
    }
    return () => {
      window.removeEventListener('resize', updateTabScrollHints)
      ro?.disconnect()
    }
  }, [updateTabScrollHints, visibleTabs.length])

  useEffect(() => {
    const nav = tabsRef.current
    if (!nav) return
    const activeBtn = nav.querySelector<HTMLElement>('.tab.active')
    if (activeBtn && typeof activeBtn.scrollIntoView === 'function') {
      activeBtn.scrollIntoView({ behavior: 'smooth', inline: 'center', block: 'nearest' })
    }
    updateTabScrollHints()
  }, [tab, liteMode, updateTabScrollHints])

  useEffect(() => {
    if (liteMode && tab === 'adguard') {
      setTab('dashboard')
    }
  }, [liteMode, tab])

  // Авторизация
  const [authStatus, setAuthStatus] = useState<AuthStatus>({ enabled: false, authenticated: true })

  // Тема (Dark / Light)
  const [theme, setTheme] = useState<'dark' | 'light'>(() => {
    try {
      return localStorage.getItem('xr_theme') === 'light' ? 'light' : 'dark'
    } catch {
      return 'dark'
    }
  })

  // Глобальный редактор конфигов
  const [globalEditorOpen, setGlobalEditorOpen] = useState(false)

  // Обновление XKeen Route
  const [updateModalOpen, setUpdateModalOpen] = useState(false)
  const { updateInfo } = useUpdateCheck()

  // Управление ядром Mihomo (релизы и обновление)
  const [mihomoModalOpen, setMihomoModalOpen] = useState(false)
  // Управление ядром Zapret (DPI)
  const [zapretModalOpen, setZapretModalOpen] = useState(false)

  useEffect(() => {
    const handleOpenMihomo = () => setMihomoModalOpen(true)
    const handleOpenUpdate = () => setUpdateModalOpen(true)
    const handleOpenZapret = () => setZapretModalOpen(true)
    window.addEventListener('xr:open-mihomo-modal', handleOpenMihomo)
    window.addEventListener('xr:open-update-modal', handleOpenUpdate)
    window.addEventListener('xr:open-zapret-modal', handleOpenZapret)
    return () => {
      window.removeEventListener('xr:open-mihomo-modal', handleOpenMihomo)
      window.removeEventListener('xr:open-update-modal', handleOpenUpdate)
      window.removeEventListener('xr:open-zapret-modal', handleOpenZapret)
    }
  }, [])


  // Применение темы
  useEffect(() => {
    document.documentElement.setAttribute('data-theme', theme)
    try {
      localStorage.setItem('xr_theme', theme)
    } catch {
      /* localStorage недоступен (SecurityError / quota) — тема остаётся только в памяти */
    }
  }, [theme])

  const checkAuth = useCallback(async () => {
    try {
      const res = await apiGet<AuthStatus>('auth/status')
      setAuthStatus(res)
    } catch {
      /* при ошибке проверки не блокируем */
    }
  }, [])

  useEffect(() => {
    checkAuth()
    const handleAuthRequired = () => {
      setAuthStatus((prev) => ({ ...prev, enabled: true, authenticated: false }))
    }
    window.addEventListener('xr:auth-required', handleAuthRequired)
    return () => window.removeEventListener('xr:auth-required', handleAuthRequired)
  }, [checkAuth])

  // Предупреждение браузера при закрытии/обновлении вкладки с несохранёнными правками
  const hasUnsaved = useHasUnsavedChanges()
  useEffect(() => {
    if (!hasUnsaved) return
    const handleBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault()
      e.returnValue = ''
    }
    window.addEventListener('beforeunload', handleBeforeUnload)
    return () => window.removeEventListener('beforeunload', handleBeforeUnload)
  }, [hasUnsaved])

  // Синхронизация активной вкладки при навигации назад/вперед в браузере
  useEffect(() => {
    const handleLocationChange = () => {
      const targetTab = tabFromHash(window.location.hash)
      if (targetTab && targetTab !== tab) {
        if (!confirmDiscardUnsaved()) {
          window.history.replaceState(null, '', '#' + tab)
          return
        }
        setTab(targetTab)
      }
    }
    window.addEventListener('popstate', handleLocationChange)
    window.addEventListener('hashchange', handleLocationChange)
    return () => {
      window.removeEventListener('popstate', handleLocationChange)
      window.removeEventListener('hashchange', handleLocationChange)
    }
  }, [tab])

  const notifyTimersRef = useRef<Set<ReturnType<typeof setTimeout>>>(new Set())
  const mountedRef = useRef(true)

  const notify = useCallback((msg: string, error = false) => {
    const id = toastSeq++
    const maxToasts = typeof window !== 'undefined' && window.innerWidth <= 640 ? 2 : 3
    setToasts((prev) => [...prev, { id, msg, error }].slice(-maxToasts))
    const outerTimer = setTimeout(() => {
      notifyTimersRef.current.delete(outerTimer)
      if (!mountedRef.current) return
      setToasts((prev) => prev.map((t) => (t.id === id ? { ...t, exiting: true } : t)))
      const innerTimer = setTimeout(() => {
        notifyTimersRef.current.delete(innerTimer)
        if (!mountedRef.current) return
        setToasts((prev) => prev.filter((t) => t.id !== id))
      }, TOAST_EXIT_MS)
      notifyTimersRef.current.add(innerTimer)
    }, TOAST_VISIBLE_MS)
    notifyTimersRef.current.add(outerTimer)
  }, [])

  const handleLogout = useCallback(async () => {
    try {
      await apiPost('auth/logout')
    } catch (err) {
      console.warn('Ошибка при вызове logout API:', err)
    }
    setAuthStatus((prev) => ({ ...prev, authenticated: false }))
    notify('Вы вышли из веб-панели')
  }, [notify])

  // FE-01: защита поллинга — не допускаем наложение запросов и опрос в фоновой вкладке
  const refreshInFlight = useRef(false)
  const pendingRefresh = useRef(false)
  const refreshAbortRef = useRef<AbortController | null>(null)
  const lastRefreshOkRef = useRef(true)
  const refresh = useCallback(async (force = false) => {
    if (refreshInFlight.current) {
      if (force) {
        pendingRefresh.current = true
      }
      return
    }
    if (!force && document.hidden) return
    refreshInFlight.current = true
    const controller = new AbortController()
    refreshAbortRef.current = controller
    try {
      const data = await apiGet<StatusInfo>('status', controller.signal, force ? 12000 : 7000)
      if (!mountedRef.current || controller.signal.aborted) return
      setStatus(data)
      setConnected(true)
      lastRefreshOkRef.current = true
    } catch {
      /* роутер недоступен — оставляем прошлые данные, но показываем плашку */
      lastRefreshOkRef.current = false
      if (mountedRef.current && !controller.signal.aborted) {
        setConnected(false)
      }
    } finally {
      if (refreshAbortRef.current === controller) {
        refreshAbortRef.current = null
      }
      refreshInFlight.current = false
      if (mountedRef.current && pendingRefresh.current) {
        pendingRefresh.current = false
        void refresh(true)
      }
    }
  }, [])

  useEffect(() => {
    mountedRef.current = true
    const timers = notifyTimersRef.current
    return () => {
      mountedRef.current = false
      refreshAbortRef.current?.abort()
      refreshAbortRef.current = null
      timers.forEach((timerId) => clearTimeout(timerId))
      timers.clear()
    }
  }, [])

  const tabRef = useRef(tab)
  tabRef.current = tab
  const switchTab = useCallback((t: TabId) => {
    if (t !== tabRef.current && !confirmDiscardUnsaved()) return
    setTab(t)
    if (window.location.hash !== '#' + t) {
      window.location.hash = t
    }
    if (t === 'dashboard' || t === 'settings') {
      refresh(true)
    }
  }, [refresh])

  const handleHeaderSwitchTab = useCallback((t: string) => switchTab(t as TabId), [switchTab])
  const handleToggleTheme = useCallback(() => setTheme((prev) => (prev === 'dark' ? 'light' : 'dark')), [])
  const handleOpenEditor = useCallback(() => setGlobalEditorOpen(true), [])
  const handleOpenUpdateModal = useCallback(() => setUpdateModalOpen(true), [])
  const handleOpenMihomoModal = useCallback(() => setMihomoModalOpen(true), [])
  const handleOpenZapretModal = useCallback(() => setZapretModalOpen(true), [])

  // Первичная загрузка статуса: ровно один раз при монтировании
  useEffect(() => {
    void refresh()
  }, [refresh])

  // Периодический опрос: смена интервала перезапускает только таймер, но не шлёт лишний запрос
  const rawRefreshSec = Number(status?.refresh_interval_sec)
  const refreshIntervalSec = Number.isFinite(rawRefreshSec) ? Math.max(3, rawRefreshSec) : 3
  useEffect(() => {
    const interval = setInterval(() => {
      void refresh(false)
    }, refreshIntervalSec * 1000)
    return () => clearInterval(interval)
  }, [refresh, refreshIntervalSec])

  useEffect(() => {
    const handleRefreshStatus = () => {
      refresh(true)
    }
    window.addEventListener('xr:refresh-status', handleRefreshStatus)
    return () => window.removeEventListener('xr:refresh-status', handleRefreshStatus)
  }, [refresh])

  // Ожидаемое действие для вкладки Servers (Ctrl+K / Ctrl+P) до монтирования lazy-компонента
  const pendingServersActionRef = useRef<'xr:focus-search' | 'xr:ping-all' | null>(null)

  useEffect(() => {
    const handleServersReady = () => {
      const action = pendingServersActionRef.current
      if (action) {
        pendingServersActionRef.current = null
        window.dispatchEvent(new CustomEvent(action))
      }
    }
    window.addEventListener('xr:servers-ready', handleServersReady)
    return () => window.removeEventListener('xr:servers-ready', handleServersReady)
  }, [])

  // Глобальные горячие клавиши (Ctrl+K, Ctrl+P, Alt+R)
  useEffect(() => {
    const dispatchOrQueueServersAction = (eventName: 'xr:focus-search' | 'xr:ping-all') => {
      const ev = new CustomEvent(eventName, { cancelable: true })
      const wasHandled = !window.dispatchEvent(ev)
      if (!wasHandled) {
        pendingServersActionRef.current = eventName
      }
    }

    const handleKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement
      const isInput =
        target &&
        (target.tagName === 'INPUT' ||
          target.tagName === 'TEXTAREA' ||
          target.tagName === 'SELECT' ||
          target.isContentEditable)

      // Ctrl+K (или Cmd+K): мгновенный переход к поиску серверов
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        switchTab('servers')
        dispatchOrQueueServersAction('xr:focus-search')
      }
      // Ctrl+P (или Cmd+P): пинг всех серверов
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'p') {
        e.preventDefault()
        switchTab('servers')
        dispatchOrQueueServersAction('xr:ping-all')
      }
      // Ctrl+, (или Cmd+,): быстрый переход в настройки
      else if ((e.ctrlKey || e.metaKey) && e.key === ',') {
        e.preventDefault()
        switchTab('settings')
      }
      // Alt+R или Shift+R: быстрое обновление панели (когда не в инпуте)
      else if (
        !isInput &&
        ((e.altKey && e.key.toLowerCase() === 'r') ||
          (e.shiftKey && e.key === 'R' && !e.ctrlKey && !e.metaKey))
      ) {
        e.preventDefault()
        void (async () => {
          await refresh(true)
          if (!mountedRef.current) return
          if (lastRefreshOkRef.current) {
            notify('Данные обновлены')
          } else {
            notify('Не удалось обновить данные: нет связи с роутером', true)
          }
        })()
      }
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [refresh, notify, switchTab])

  // Слушатель смены вкладки по событию xr:switch-tab
  useEffect(() => {
    const handleSwitchTab = (e: Event) => {
      const ce = e as CustomEvent<TabId>
      const target = ce.detail as TabId
      if (target && (TABS.some((t) => t.id === target) || target === 'settings' || target === 'help' || target === 'vkturn')) {
        switchTab(target)
      }
    }
    window.addEventListener('xr:switch-tab', handleSwitchTab)
    return () => window.removeEventListener('xr:switch-tab', handleSwitchTab)
  }, [switchTab])

  return (
    <div className="app">
      <ErrorBoundary>
        <Header
          status={status}
          notify={notify}
          refresh={refresh}
          onSwitchTab={handleHeaderSwitchTab}
          activeTab={tab}
          theme={theme}
          onToggleTheme={handleToggleTheme}
          onOpenEditor={handleOpenEditor}
          onOpenUpdateModal={handleOpenUpdateModal}
          onOpenMihomoModal={handleOpenMihomoModal}
          onOpenZapretModal={handleOpenZapretModal}
          authStatus={authStatus}
          onLogout={handleLogout}
        />
      </ErrorBoundary>

      <div className={`tabs-scroll-wrap${canScrollLeft ? ' can-scroll-left' : ''}${canScrollRight ? ' can-scroll-right' : ''}`}>
        <nav ref={tabsRef} className="tabs" onScroll={updateTabScrollHints}>
          {visibleTabs.map((t) => {
            const isActive = tab === t.id || (tab === 'vkturn' && t.id === 'whitelist')
            return (
              <button
                key={t.id}
                type="button"
                data-tab={t.id}
                className={'tab' + (isActive ? ' active' : '')}
                onClick={() => switchTab(t.id)}
              >
                {t.icon}
                <span>{t.label}</span>
              </button>
            )
          })}
        </nav>
      </div>

      {/* FE-03: бета-баннер убран — вводил в заблуждение в релизных версиях */}

      <FleetBanner />

      {!connected && (
        <div
          style={{
            background: 'var(--warn-bg, #4a3b12)',
            color: 'var(--warn-fg, #ffd54f)',
            padding: '8px 16px',
            textAlign: 'center',
            fontWeight: 600,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            gap: 8,
          }}
        >
          <IconAlert size={16} />
          <span>Нет связи с роутером — переподключение…</span>
        </div>
      )}

      <main className="content">
        <ErrorBoundary key={tab}>
          <Suspense fallback={<TabLoadingFallback />}>
            {tab === 'dashboard' && <Dashboard status={status} notify={notify} refresh={refresh} onSwitchTab={switchTab} />}
            {tab === 'servers' && <Servers notify={notify} status={status} refresh={refresh} />}
            {tab === 'devices' && <Devices notify={notify} />}
            {(tab === 'whitelist' || tab === 'vkturn') && (
              <div className="whitelist-workspace">
                <nav className="hig-segmented whitelist-workspace-segmented" aria-label="Настройки белых списков">
                  <button
                    type="button"
                    className={`hig-segmented-item${tab === 'whitelist' ? ' is-active' : ''}`}
                    aria-current={tab === 'whitelist' ? 'page' : undefined}
                    onClick={() => switchTab('whitelist')}
                  >
                    <IconRoute size={15} />
                    <span>Режим и устройства</span>
                  </button>
                  <button
                    type="button"
                    className={`hig-segmented-item${tab === 'vkturn' ? ' is-active' : ''}`}
                    aria-current={tab === 'vkturn' ? 'page' : undefined}
                    onClick={() => switchTab('vkturn')}
                  >
                    <IconShield size={15} />
                    <span>Звонки ВКонтакте</span>
                  </button>
                </nav>
                {tab === 'whitelist' ? <Whitelist notify={notify} status={status} refresh={refresh} /> : <VkTurn notify={notify} />}
              </div>
            )}
            {tab === 'zapret' && <Zapret notify={notify} />}
            {(tab === 'gaming' || tab === 'xbox-dns') && <Gaming notify={notify} />}
            {(tab === 'google-ai' || tab === 'antigravity') && <Antigravity notify={notify} />}
            {tab === 'connections' && <ConnectionsViewer notify={notify} />}
            {tab === 'rules' && <RulesViewer notify={notify} />}
            {tab === 'diagnostics' && <Diagnostics notify={notify} />}
            {tab === 'settings' && <Settings notify={notify} status={status} refresh={refresh} />}
            {tab === 'adguard' && <AdGuard notify={notify} />}
            {tab === 'help' && <Help status={status} />}
          </Suspense>
        </ErrorBoundary>
      </main>

      <div className="toasts">
        {toasts.map((t) => (
          <div key={t.id} className={'toast' + (t.error ? ' err' : '') + (t.exiting ? ' toast-exit' : '')}>
            <span className="toast-icon" style={{ color: t.error ? 'var(--accent-red, #ef4444)' : 'var(--accent-green, #22c55e)' }}>
              {t.error ? <IconAlert size={15} /> : <IconCheck size={15} />}
            </span>
            <span>{t.msg}</span>
          </div>
        ))}
      </div>

      {/* Модальное окно авторизации */}
      <LoginModal
        isOpen={authStatus.enabled && !authStatus.authenticated}
        onSuccess={() => {
          checkAuth()
          refresh()
          notify('Успешная авторизация')
        }}
      />

      {/* Глобальное модальное окно редактора конфигов */}
      {globalEditorOpen && (
        <ErrorBoundary>
          <Suspense fallback={null}>
            <ConfigEditor
              isOpen={globalEditorOpen}
              onClose={() => setGlobalEditorOpen(false)}
              notify={notify}
            />
          </Suspense>
        </ErrorBoundary>
      )}

      {/* Модальное окно 1-клик обновления XKeen Route */}
      {updateModalOpen && (
        <ErrorBoundary>
          <Suspense fallback={null}>
            <UpdateModal
              isOpen={updateModalOpen}
              onClose={() => setUpdateModalOpen(false)}
              currentVersion={updateInfo?.current || status?.version || ''}
              latestVersion={updateInfo?.latest || ''}
              notes={updateInfo?.notes || []}
              notify={notify}
            />
          </Suspense>
        </ErrorBoundary>
      )}

      {/* Модальное окно управления и обновления ядра Mihomo */}
      {mihomoModalOpen && (
        <ErrorBoundary>
          <Suspense fallback={null}>
            <MihomoCoreModal
              isOpen={mihomoModalOpen}
              onClose={() => setMihomoModalOpen(false)}
              notify={notify}
              onUpdated={refresh}
              currentVersion={status?.mihomo_version}
            />
          </Suspense>
        </ErrorBoundary>
      )}

      {/* Модальное окно управления и выбора ядра Zapret (DPI) */}
      {zapretModalOpen && (
        <ErrorBoundary>
          <Suspense fallback={null}>
            <ZapretCoreModal
              isOpen={zapretModalOpen}
              onClose={() => setZapretModalOpen(false)}
              notify={notify}
              onUpdated={refresh}
            />
          </Suspense>
        </ErrorBoundary>
      )}
    </div>
  )
}


