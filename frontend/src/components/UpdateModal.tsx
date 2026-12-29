import { useState, useEffect, useCallback, useRef } from 'react'
import { apiGet, apiPost } from '../api'
import { useUpdateCheck, type UpdateChannel } from '../hooks/useUpdateCheck'
import { compareVersions } from '../utils/version'
import { SegmentedControl } from './ui/SegmentedControl'
import { IconAlert, IconRefresh, IconSparkles } from './ui/Icons'
import { getErrorMessage } from '../utils/errorMessage'

interface UpdateModalProps {
  isOpen: boolean
  onClose: () => void
  currentVersion: string
  latestVersion: string
  notes?: string[]
  notify: (msg: string, error?: boolean) => void
}

export default function UpdateModal({
  isOpen,
  onClose,
  currentVersion: initialCurrent,
  latestVersion: initialLatest,
  notes: initialNotes = [],
  notify,
}: UpdateModalProps) {

  const { updateInfo: sharedInfo, loading: hookLoading, refresh, setChannel } = useUpdateCheck()
  const [checking, setChecking] = useState(false)
  const [installing, setInstalling] = useState(false)
  const [stage, setStage] = useState('')
  const [countdown, setCountdown] = useState<number | null>(null)
  const [installError, setInstallError] = useState<string | null>(null)
  const [lastAllowDowngrade, setLastAllowDowngrade] = useState(false)
  const timerRef = useRef<ReturnType<typeof setInterval> | null>(null)
  const pollTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const pollControllerRef = useRef<AbortController | null>(null)
  const mountedRef = useRef(true)
  const channelRef = useRef<UpdateChannel | undefined>(sharedInfo?.channel)
  channelRef.current = sharedInfo?.channel

  const stopPolling = useCallback(() => {
    if (timerRef.current) {
      clearInterval(timerRef.current)
      timerRef.current = null
    }
    if (pollTimeoutRef.current) {
      clearTimeout(pollTimeoutRef.current)
      pollTimeoutRef.current = null
    }
    if (pollControllerRef.current) {
      pollControllerRef.current.abort()
      pollControllerRef.current = null
    }
  }, [])

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      stopPolling()
    }
  }, [stopPolling])

  const checkUpdates = useCallback(async (force = true) => {
    setChecking(true)
    setInstallError(null)
    try {
      await refresh({ channel: channelRef.current, force })
    } catch (e: unknown) {
      notify('Ошибка проверки обновлений: ' + getErrorMessage(e), true)
    } finally {
      setChecking(false)
    }
  }, [notify, refresh])

  useEffect(() => {
    if (!isOpen) return
    checkUpdates(false)
  }, [isOpen, checkUpdates])

  useEffect(() => {
    if (!isOpen) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !installing) {
        e.preventDefault()
        onClose()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [isOpen, installing, onClose])

  const channel: UpdateChannel = sharedInfo?.channel ?? (initialCurrent.includes('-') ? 'beta' : 'stable')
  const curVer = sharedInfo?.current || initialCurrent || '—'
  const latVer = sharedInfo?.latest || initialLatest || '—'
  const hasUpdate = sharedInfo !== null ? Boolean(sharedInfo.update_available) : Boolean(latVer && curVer && latVer !== curVer && !curVer.includes(latVer))
  const assetReady = sharedInfo?.asset_ready !== false
  const apiError = sharedInfo?.error
  const notesList = sharedInfo?.notes || initialNotes || []
  const canDowngrade =
    !hasUpdate &&
    channel === 'stable' &&
    curVer.includes('-') &&
    latVer !== '—' &&
    compareVersions(curVer, latVer) === 1

  const handleChannelSwitch = async (next: UpdateChannel) => {
    if (installing || next === channel) return
    setChecking(true)
    setInstallError(null)
    try {
      await setChannel(next)
    } catch (e: unknown) {
      notify('Не удалось переключить канал обновлений: ' + getErrorMessage(e), true)
    } finally {
      setChecking(false)
    }
  }

  const startStatusPolling = () => {
    stopPolling()
    const controller = new AbortController()
    pollControllerRef.current = controller

    let elapsed = 0
    let sawRestart = false
    setCountdown(30)
    timerRef.current = setInterval(() => {
      if (!mountedRef.current || controller.signal.aborted) {
        stopPolling()
        return
      }
      elapsed += 1
      setCountdown((prev) => (prev !== null && prev > 0 ? prev - 1 : 0))
      if (elapsed >= 30) {
        stopPolling()
        window.location.reload()
      }
    }, 1000)

    const poll = async () => {
      pollTimeoutRef.current = null
      if (!mountedRef.current || controller.signal.aborted) return
      try {
        const res = await apiGet<{ version?: string }>('status', controller.signal)
        if (!mountedRef.current || controller.signal.aborted) return
        const newVer = (res?.version || '').replace(/^v/, '')
        const oldVer = curVer.replace(/^v/, '')
        if (newVer && newVer !== oldVer) {
          stopPolling()
          window.location.reload()
          return
        }
        if (sawRestart) {
          stopPolling()
          setInstalling(false)
          setStage('')
          setCountdown(null)
          setInstallError(`Панель перезапустилась, но версия осталась ${curVer}. Вероятно, сработал защитный откат.`)
          return
        }
      } catch {
        if (!mountedRef.current || controller.signal.aborted) return
        sawRestart = true
      }
      if (mountedRef.current && !controller.signal.aborted && elapsed < 30) {
        pollTimeoutRef.current = setTimeout(poll, 1500)
      }
    }
    pollTimeoutRef.current = setTimeout(poll, 3000)
  }

  const handleInstall = async (allowDowngrade = false) => {
    if (!assetReady) {
      notify('Артефакт для этой архитектуры ещё собирается', true)
      return
    }
    stopPolling()
    setLastAllowDowngrade(allowDowngrade)
    setInstalling(true)
    setInstallError(null)
    setStage('Загрузка артефакта, проверка ELF-заголовка и создание бэкапа…')

    try {
      await apiPost<{ installed: string; restarting: boolean; success?: boolean }>(
        'update/install',
        {
          channel,
          target_version: latVer,
          allow_downgrade: allowDowngrade,
        },
        undefined,
        660_000,
      )
      if (!mountedRef.current) return
      setStage(`Версия ${latVer} успешно установлена! Ожидание запуска службы…`)
      notify(`Обновление ${latVer} установлено. Служба перезапускается.`)
      startStatusPolling()
    } catch (err: unknown) {
      if (!mountedRef.current) return
      setInstalling(false)
      setStage('')
      const errMsg = err instanceof Error ? err.message : 'Ошибка при установке обновления'
      setInstallError(errMsg)
      notify(errMsg, true)
    }
  }

  if (!isOpen) return null

  return (
    <div className="modal-backdrop" onClick={() => !installing && onClose()}>
      <div
        className="modal-card update-modal-card"
        onClick={(e) => e.stopPropagation()}
        style={{ maxWidth: 660, width: '94vw', maxHeight: '88vh', display: 'flex', flexDirection: 'column', padding: '22px 24px' }}
      >
        {/* Заголовок */}
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 16 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
            <div
              style={{
                width: 38,
                height: 38,
                borderRadius: 10,
                background: 'linear-gradient(135deg, rgba(56, 189, 248, 0.2), rgba(37, 99, 235, 0.2))',
                border: '1px solid rgba(56, 189, 248, 0.35)',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                color: '#38bdf8',
                flexShrink: 0,
              }}
            >
              <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                <path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z" />
                <polyline points="3.27 6.96 12 12.01 20.73 6.96" />
                <line x1="12" y1="22.08" x2="12" y2="12" />
              </svg>
            </div>
            <div>
              <h3 style={{ margin: 0, fontSize: 18, fontWeight: 700 }}>Управление версией XKeen Route</h3>
              <div className="muted small">Официальные релизы веб-панели и обновление в 1 клик</div>
            </div>
          </div>
          {!installing && (
            <button
              type="button"
              className="btn sm ghost"
              onClick={onClose}
              style={{ fontSize: 16, width: 32, height: 32, display: 'inline-flex', alignItems: 'center', justifyContent: 'center', borderRadius: 8, padding: 0 }}
              title="Закрыть"
            >
              ✕
            </button>
          )}
        </div>

        {/* Карточка текущей версии */}
        <div className="update-version-card">
          <div>
            <div className="muted small" style={{ marginBottom: 4 }}>Текущая версия панели на роутере</div>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
              <span className="upd-dot" style={{ background: '#38bdf8', boxShadow: '0 0 8px #38bdf8' }} />
              <span style={{ fontWeight: 700, fontSize: 16, color: 'var(--text-bright)' }} className="tabular-nums">
                {curVer}
              </span>
              {hasUpdate ? (
                <span className="badge update-version-badge">
                  Доступна {latVer}
                </span>
              ) : canDowngrade ? (
                <span className="badge update-version-badge is-beta">
                  Бета-ветка
                </span>
              ) : (
                <span className="badge update-version-badge is-current">
                  Актуальная версия
                </span>
              )}
            </div>
          </div>

          <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
            <button
              type="button"
              className="btn sm"
              onClick={() => checkUpdates(true)}
              disabled={checking || installing || hookLoading}
              title="Проверить наличие новой версии на GitHub"
            >
              {checking || hookLoading ? 'Проверка…' : 'Проверить обновления'}
            </button>
            {hasUpdate && !installing && (
              <button
                type="button"
                className="btn primary sm"
                disabled={!assetReady}
                onClick={() => handleInstall(false)}
                title={`Обновить панель до ${latVer}`}
                style={{
                  background: 'linear-gradient(135deg, #0284c7, #2563eb)',
                  boxShadow: '0 2px 10px rgba(37, 99, 235, 0.4)',
                  borderColor: '#38bdf8',
                  fontWeight: 600,
                }}
              >
                Установить {latVer}
              </button>
            )}
          </div>
        </div>

        {/* Индикатор прогресса установки */}
        {installing && (
          <div
            style={{
              background: 'linear-gradient(135deg, rgba(2, 132, 199, 0.15) 0%, rgba(37, 99, 235, 0.15) 100%)',
              border: '1px solid rgba(56, 189, 248, 0.4)',
              borderRadius: 10,
              padding: '12px 16px',
              marginBottom: 16,
              display: 'flex',
              alignItems: 'center',
              gap: 12,
            }}
          >
            <span className="spin-icon" style={{ fontSize: 18, color: '#38bdf8' }}>⏳</span>
            <div>
              <div style={{ fontWeight: 600, color: '#38bdf8' }}>{stage}</div>
              {countdown !== null && (
                <div className="muted small" style={{ marginTop: 2 }}>
                  Перезагрузка веб-интерфейса через {countdown} сек…
                </div>
              )}
            </div>
          </div>
        )}

        {/* Ошибка установки с кнопкой повтора */}
        {installError && !installing && (
          <div
            style={{
              background: 'rgba(239, 68, 68, 0.12)',
              border: '1px solid rgba(239, 68, 68, 0.35)',
              borderRadius: 10,
              padding: '12px 16px',
              marginBottom: 16,
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              gap: 12,
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
              <span style={{ color: 'var(--accent-red, #f87171)', display: 'inline-flex' }}>
                <IconAlert size={18} />
              </span>
              <div>
                <div style={{ fontWeight: 600, color: '#f87171', fontSize: 13.5 }}>Ошибка установки обновления</div>
                <div className="muted small" style={{ color: '#fca5a5' }}>{installError}</div>
              </div>
            </div>
            <button
              type="button"
              className="btn sm"
              disabled={!assetReady || installing}
              onClick={() => handleInstall(lastAllowDowngrade)}
              style={{ borderColor: '#f87171', color: '#f87171', flexShrink: 0, display: 'inline-flex', alignItems: 'center', gap: 5 }}
            >
              <IconRefresh size={14} />
              <span>Повторить</span>
            </button>
          </div>
        )}

        {/* Переключатель канала обновлений */}
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10, marginBottom: 12, flexWrap: 'wrap' }}>
          <SegmentedControl
            size="sm"
            value={channel}
            onChange={(next) => handleChannelSwitch(next as UpdateChannel)}
            options={[
              { value: 'stable', label: 'Стабильный', disabled: installing || checking || hookLoading },
              { value: 'beta', label: 'Бета', disabled: installing || checking || hookLoading },
            ]}
          />
        </div>

        {channel === 'beta' && (
          <div
            style={{
              background: 'rgba(245, 158, 11, 0.08)',
              border: '1px solid rgba(245, 158, 11, 0.3)',
              borderRadius: 8,
              padding: '8px 12px',
              marginBottom: 12,
              fontSize: 12,
              color: '#fbbf24',
              display: 'flex',
              alignItems: 'center',
              gap: 8,
            }}
          >
            <IconAlert size={15} />
            <span>Тестовые бета-сборки могут содержать экспериментальные изменения и работать нестабильно.</span>
          </div>
        )}

        {apiError && (
          <div
            style={{
              background: 'rgba(239, 68, 68, 0.08)',
              border: '1px solid rgba(239, 68, 68, 0.3)',
              borderRadius: 8,
              padding: '8px 12px',
              marginBottom: 12,
              fontSize: 12,
              color: '#f87171',
            }}
          >
            {apiError}
          </div>
        )}

        {/* Блок списка изменений или статуса актуальности */}
        <div style={{ flex: 1, overflowY: 'auto', marginBottom: 14, display: 'flex', flexDirection: 'column', gap: 12 }}>
          {!hasUpdate && !apiError && canDowngrade && (
            <div
              data-testid="update-beta-on-stable-banner"
              style={{
                background: 'rgba(245, 158, 11, 0.08)',
                border: '1px solid rgba(245, 158, 11, 0.3)',
                borderRadius: 10,
                padding: '12px 16px',
              }}
            >
              <div style={{ fontWeight: 600, fontSize: 13.5, color: 'var(--text-bright)' }}>
                Установлена бета-версия панели ({curVer})
              </div>
              <div className="muted small" style={{ marginTop: 2 }}>
                Актуальный стабильный релиз: {latVer}. При необходимости можно вернуться на стабильную версию ниже.
              </div>
            </div>
          )}

          {!hasUpdate && !apiError && !canDowngrade && (
            <div
              data-testid="update-uptodate-banner"
              style={{
                background: 'rgba(34, 197, 94, 0.08)',
                border: '1px solid rgba(34, 197, 94, 0.28)',
                borderRadius: 10,
                padding: '12px 16px',
              }}
            >
              <div style={{ fontWeight: 600, fontSize: 13.5, color: 'var(--text-bright)' }}>
                {channel === 'beta' || curVer.includes('-')
                  ? `У вас установлена актуальная бета-версия панели (${curVer})`
                  : `У вас установлена последняя стабильная версия панели (${curVer})`}
              </div>
              <div className="muted small" style={{ marginTop: 2 }}>
                Все модули, компоненты и оптимизации работают в актуальном состоянии.
              </div>
            </div>
          )}

          {notesList.length > 0 && (
            <div className="update-notes-card">
              <div className="update-notes-title">
                <IconSparkles size={15} />
                <span>Что нового в {hasUpdate ? latVer : curVer}:</span>
              </div>
              <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                {notesList.map((n, i) => {
                  const parts = n.split(/(\*\*.*?\*\*)/g)
                  return (
                    <div
                      key={i}
                      className="update-note-item"
                    >
                      <span style={{ color: '#38bdf8', fontSize: 14, flexShrink: 0, marginTop: 1 }}>•</span>
                      <div style={{ flex: 1 }}>
                        {parts.map((p, idx) => {
                          if (p.startsWith('**') && p.endsWith('**')) {
                            return (
                              <strong key={idx} style={{ color: 'var(--text-bright)', fontWeight: 600 }}>
                                {p.slice(2, -2)}
                              </strong>
                            )
                          }
                          return <span key={idx}>{p}</span>
                        })}
                      </div>
                    </div>
                  )
                })}
              </div>
            </div>
          )}
        </div>

        {/* Кнопка закрытия / отмены в футере */}
        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 10, flexWrap: 'wrap', alignItems: 'center' }}>
          {!installing && (
            <button type="button" className="btn ghost" onClick={onClose}>
              Закрыть
            </button>
          )}
          {hasUpdate && !assetReady && !installing && (
            <span className="muted small" style={{ color: '#fbbf24' }}>
              Сборка для вашей архитектуры ещё готовится CI, попробуйте через пару минут
            </span>
          )}
          {hasUpdate && !installing && (
            <button
              type="button"
              className="btn btn-primary"
              disabled={!assetReady}
              onClick={() => handleInstall(false)}
              style={{
                padding: '8px 18px',
                fontWeight: 600,
                background: assetReady ? 'linear-gradient(135deg, #0284c7, #2563eb)' : 'rgba(100, 116, 139, 0.3)',
                boxShadow: assetReady ? '0 2px 10px rgba(37, 99, 235, 0.4)' : 'none',
                borderColor: assetReady ? '#38bdf8' : 'transparent',
                cursor: assetReady ? 'pointer' : 'not-allowed',
              }}
            >
              Обновить до {latVer} в 1 клик
            </button>
          )}
          {canDowngrade && !installing && (
            <button
              type="button"
              className="btn btn-primary"
              disabled={!assetReady}
              onClick={() => handleInstall(true)}
              style={{
                padding: '8px 18px',
                fontWeight: 600,
                background: 'linear-gradient(135deg, #0ea5e9, #0284c7)',
                borderColor: '#38bdf8',
              }}
            >
              Вернуться на стабильную {latVer}
            </button>
          )}
        </div>
      </div>
    </div>
  )
}
