import { useState, useEffect, useRef, useCallback, useMemo } from 'react'
import {
  getVkTurnStatus,
  getVkTurnLogs,
  vkTurnAction,
  selectVkTurnProfile,
} from '../api'
import type { VkTurnStatus } from '../types'
import {
  type VkTurnProps,
  VK_APP_ID,
  VK_OAUTH_SCOPE,
  VK_REDIRECT_URI,
  VK_AUTH_URL,
  vkTurnTiming,
  parseVkRedirectFragment,
  hostFromPeer,
  formatTraffic,
  installProgressText,
  waitForCoreInstall,
  errMessage,
} from './vkturn/vkturnHelpers'
import { VkTurnHeader } from './vkturn/VkTurnHeader'
import { VkTurnProfilesTab } from './vkturn/VkTurnProfilesTab'
import { VkTurnAuthTab } from './vkturn/VkTurnAuthTab'
import { VkTurnCoreSettingsTab } from './vkturn/VkTurnCoreSettingsTab'
import { VkTurnLogsTab } from './vkturn/VkTurnLogsTab'

export {
  VK_APP_ID,
  VK_OAUTH_SCOPE,
  VK_REDIRECT_URI,
  VK_AUTH_URL,
  vkTurnTiming,
  parseVkRedirectFragment,
  hostFromPeer,
  formatTraffic,
  installProgressText,
  waitForCoreInstall,
}

type VkTurnSubTab = 'profiles' | 'auth' | 'core' | 'logs'

const SUBTAB_STORAGE_KEY = 'xkeen_vkturn_subtab'

function loadSavedSubTab(): VkTurnSubTab {
  try {
    const saved = localStorage.getItem(SUBTAB_STORAGE_KEY)
    if (saved === 'profiles' || saved === 'auth' || saved === 'core' || saved === 'logs') {
      return saved
    }
  } catch {
    // ignore storage errors in private mode / tests
  }
  return 'profiles'
}

export default function VkTurn({ notify }: VkTurnProps) {
  const [status, setStatus] = useState<VkTurnStatus | null>(null)
  const [loading, setLoading] = useState(true)
  const [statusUnavailable, setStatusUnavailable] = useState(false)
  const [activeTab, setActiveTab] = useState<VkTurnSubTab>(loadSavedSubTab)
  const [actionPending, setActionPending] = useState(false)
  const [logs, setLogs] = useState<string[]>([])
  const [loadingLogs, setLoadingLogs] = useState(false)
  const [testingPing, setTestingPing] = useState(false)
  const [testResult, setTestResult] = useState<{ delay: number | null; at: Date } | null>(null)
  const authAutoFocusedRef = useRef(false)
  const installAbortRef = useRef<AbortController | null>(null)

  useEffect(() => {
    return () => {
      installAbortRef.current?.abort()
      installAbortRef.current = null
    }
  }, [])

  const handleSelectTab = useCallback((tab: VkTurnSubTab) => {
    setActiveTab(tab)
    try {
      localStorage.setItem(SUBTAB_STORAGE_KEY, tab)
    } catch {
      // ignore
    }
  }, [])

  const statusInFlightRef = useRef(false)
  const logsInFlightRef = useRef(false)
  const mountedRef = useRef(true)
  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
    }
  }, [])

  const fetchStatus = useCallback(async (isBackground = false, signal?: AbortSignal) => {
    if (isBackground && document.hidden) return
    if (signal?.aborted) return
    if (statusInFlightRef.current) return
    statusInFlightRef.current = true
    try {
      const s = await (getVkTurnStatus as (s?: AbortSignal) => Promise<VkTurnStatus>)(signal)
      if (!mountedRef.current || signal?.aborted) return
      setStatus(s)
      setStatusUnavailable(false)
      setLoading(false)
    } catch {
      if (!mountedRef.current || signal?.aborted) return
      setStatusUnavailable(true)
      setLoading(false)
    } finally {
      statusInFlightRef.current = false
    }
  }, [])

  const fetchLogs = useCallback(async (isBackground = false, signal?: AbortSignal) => {
    if (isBackground && document.hidden) return
    if (signal?.aborted) return
    if (logsInFlightRef.current) return
    logsInFlightRef.current = true
    if (!isBackground) {
      setLoadingLogs(true)
    }
    try {
      const res = await (getVkTurnLogs as (s?: AbortSignal) => Promise<{ lines: string[] }>)(signal)
      if (!mountedRef.current || signal?.aborted) return
      setLogs(res.lines || [])
    } catch {
      // ignore transient log fetch errors
    } finally {
      logsInFlightRef.current = false
      if (mountedRef.current && !signal?.aborted && !isBackground) {
        setLoadingLogs(false)
      }
    }
  }, [])

  useEffect(() => {
    const controller = new AbortController()
    void fetchStatus(false, controller.signal)
    const timer = window.setInterval(() => void fetchStatus(true, controller.signal), 3000)
    return () => {
      controller.abort()
      window.clearInterval(timer)
    }
  }, [fetchStatus])

  useEffect(() => {
    if (activeTab !== 'logs') return
    const controller = new AbortController()
    void fetchLogs(false, controller.signal)
    const timer = window.setInterval(() => void fetchLogs(true, controller.signal), 4000)
    return () => {
      controller.abort()
      window.clearInterval(timer)
    }
  }, [activeTab, fetchLogs])

  // Умный автофокус на 2-ю под-вкладку «Авторизация VK» при auth_required
  useEffect(() => {
    if (status?.phase === 'auth_required') {
      if (!authAutoFocusedRef.current) {
        authAutoFocusedRef.current = true
        setActiveTab('auth')
      }
    } else {
      authAutoFocusedRef.current = false
    }
  }, [status?.phase])

  const activeProfile = useMemo(() => {
    if (!status?.profiles?.length) return null
    if (status.active_profile_id) {
      const found = status.profiles.find((p) => p.id === status.active_profile_id)
      if (found) return found
    }
    return status.profiles[0] || null
  }, [status?.profiles, status?.active_profile_id])

  const handleToggleEnabled = async () => {
    if (!status) return
    setActionPending(true)
    try {
      const nextAction = status.enabled ? 'disable' : 'enable'
      const res = await vkTurnAction(nextAction)
      notify(res.message || (status.enabled ? 'VK-туннель отключён' : 'VK-туннель запускается'))
      await fetchStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось переключить VK-туннель'), true)
    } finally {
      setActionPending(false)
    }
  }

  const handleSelectProfile = async (id: string) => {
    if (!id) return
    setActionPending(true)
    try {
      const res = await selectVkTurnProfile(id)
      notify(res.message || 'Активный профиль переключён')
      await fetchStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось переключить профиль'), true)
    } finally {
      setActionPending(false)
    }
  }

  const handleInstallCore = async () => {
    installAbortRef.current?.abort()
    const abortCtrl = new AbortController()
    installAbortRef.current = abortCtrl
    setActionPending(true)
    try {
      await vkTurnAction('install_core')
      notify('Начинаю загрузку ядра focsq…')
      await waitForCoreInstall(
        getVkTurnStatus,
        (st) => setStatus(st),
        vkTurnTiming.installPollMs,
        undefined,
        abortCtrl.signal,
      )
      notify('Ядро focsq успешно установлено')
      await fetchStatus()
    } catch (err) {
      if (abortCtrl.signal.aborted) return
      notify(errMessage(err, 'Ошибка установки ядра focsq'), true)
      await fetchStatus()
    } finally {
      if (installAbortRef.current === abortCtrl) {
        installAbortRef.current = null
      }
      if (!abortCtrl.signal.aborted) {
        setActionPending(false)
      }
    }
  }

  const handleTestPing = async () => {
    setTestingPing(true)
    try {
      const res = await vkTurnAction('test')
      const delay = typeof res.delay_ms === 'number' ? res.delay_ms : null
      setTestResult({ delay, at: new Date() })
      notify(res.message || (delay ? `Задержка: ${delay} мс` : 'Узел не ответил'), !delay)
    } catch (err) {
      setTestResult({ delay: null, at: new Date() })
      notify(errMessage(err, 'Проверка задержки не удалась'), true)
    } finally {
      setTestingPing(false)
    }
  }

  const handleRestart = async () => {
    setActionPending(true)
    try {
      const res = await vkTurnAction('restart')
      notify(res.message || 'VK-туннель перезапущен')
      await fetchStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось перезапустить VK-туннель'), true)
    } finally {
      setActionPending(false)
    }
  }

  const handleReset = async () => {
    if (!window.confirm('Сбросить все профили, подписки и настройки VK-туннеля?')) return
    setActionPending(true)
    try {
      const res = await vkTurnAction('reset')
      notify(res.message || 'Настройки VK-туннеля сброшены')
      await fetchStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось сбросить настройки'), true)
    } finally {
      setActionPending(false)
    }
  }

  if (loading && !status) {
    return (
      <div className="card" style={{ padding: 24, textAlign: 'center', color: 'var(--text-secondary)' }}>
        Загрузка статуса VK-туннеля…
      </div>
    )
  }

  if (statusUnavailable && !status) {
    return (
      <div className="card" style={{ padding: 24, textAlign: 'center' }}>
        <p style={{ margin: '0 0 12px', color: '#fca5a5' }}>Не удалось получить статус VK-туннеля с роутера.</p>
        <button type="button" className="btn btn-primary" onClick={() => void fetchStatus()}>
          Повторить
        </button>
      </div>
    )
  }

  if (!status) return null

  const subTabs: Array<{ id: VkTurnSubTab; label: string; alert?: boolean }> = [
    { id: 'profiles', label: `Профили и подписки (${(status.profiles || []).length})` },
    {
      id: 'auth',
      label: 'Авторизация VK',
      alert: status.phase === 'auth_required',
    },
    { id: 'core', label: 'Настройки ядра и роутинг' },
    { id: 'logs', label: 'Логи и ядро' },
  ]

  return (
    <div data-testid="vkturn-root" style={{ display: 'flex', flexDirection: 'column', gap: 0 }}>
      <VkTurnHeader
        status={status}
        activeProfile={activeProfile}
        actionPending={actionPending}
        testingPing={testingPing}
        testResult={testResult}
        onToggleEnabled={handleToggleEnabled}
        onSelectProfile={handleSelectProfile}
        onInstallCore={handleInstallCore}
        onTestPing={handleTestPing}
        onGoToAuth={() => handleSelectTab('auth')}
      />

      {/* Навигация по 4 под-вкладкам */}
      <div
        role="tablist"
        aria-label="Разделы VK-туннеля"
        style={{
          display: 'flex',
          flexWrap: 'wrap',
          gap: 6,
          marginBottom: 14,
          padding: 4,
          borderRadius: 10,
          background: 'rgba(255, 255, 255, 0.03)',
          border: '1px solid var(--border)',
        }}
      >
        {subTabs.map((t) => {
          const isSelected = activeTab === t.id
          return (
            <button
              key={t.id}
              role="tab"
              type="button"
              aria-selected={isSelected}
              data-testid={`vkturn-subtab-${t.id}`}
              onClick={() => handleSelectTab(t.id)}
              style={{
                flex: '1 1 auto',
                padding: '8px 12px',
                borderRadius: 8,
                border: isSelected ? '1px solid rgba(56, 189, 248, 0.5)' : '1px solid transparent',
                background: isSelected ? 'rgba(56, 189, 248, 0.14)' : 'transparent',
                color: isSelected ? 'var(--text-primary)' : 'var(--text-secondary)',
                fontWeight: isSelected ? 600 : 500,
                fontSize: 13,
                cursor: 'pointer',
                whiteSpace: 'nowrap',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                gap: 6,
              }}
            >
              <span>{t.label}</span>
              {t.alert && (
                <span
                  style={{
                    width: 8,
                    height: 8,
                    borderRadius: '50%',
                    background: '#f59e0b',
                    display: 'inline-block',
                    flexShrink: 0,
                  }}
                />
              )}
            </button>
          )
        })}
      </div>

      {activeTab === 'profiles' && (
        <VkTurnProfilesTab
          status={status}
          notify={notify}
          onRefreshStatus={fetchStatus}
          onSelectProfile={handleSelectProfile}
        />
      )}

      {activeTab === 'auth' && (
        <VkTurnAuthTab status={status} notify={notify} onRefreshStatus={fetchStatus} />
      )}

      {activeTab === 'core' && (
        <VkTurnCoreSettingsTab
          status={status}
          activeProfile={activeProfile}
          notify={notify}
          onRefreshStatus={fetchStatus}
        />
      )}

      {activeTab === 'logs' && (
        <VkTurnLogsTab
          status={status}
          logs={logs}
          loadingLogs={loadingLogs}
          actionPending={actionPending}
          notify={notify}
          onRefreshLogs={fetchLogs}
          onClearLogs={() => setLogs([])}
          onInstallCore={handleInstallCore}
          onRestartTunnel={handleRestart}
          onResetConfig={handleReset}
        />
      )}
    </div>
  )
}
