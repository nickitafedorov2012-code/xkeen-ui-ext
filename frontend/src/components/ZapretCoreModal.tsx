import { useState, useEffect, useCallback } from 'react'
import { apiGet, apiPost } from '../api'
import type { ZapretStatus } from '../types'
import { HelpTip } from './ui/HelpTip'

interface ZapretUpdateCheckResp {
  current_engine?: 'v1' | 'v2'
  current_version?: string
  latest_version?: string
  update_available?: boolean
  label?: string
  v1_installed?: boolean
  v2_installed?: boolean
  notes?: string[]
}

interface Props {
  isOpen: boolean
  onClose: () => void
  notify: (msg: string, isError?: boolean) => void
  onUpdated?: () => void
}

export default function ZapretCoreModal({ isOpen, onClose, notify, onUpdated }: Props) {
  const [status, setStatus] = useState<ZapretStatus | null>(null)
  const [updInfo, setUpdInfo] = useState<ZapretUpdateCheckResp | null>(null)
  const [busy, setBusy] = useState(false)
  const [stage, setStage] = useState('')

  const loadData = useCallback(async () => {
    const [stRes, updRes] = await Promise.allSettled([
      apiGet<ZapretStatus>('zapret/status'),
      apiGet<ZapretUpdateCheckResp>('zapret/update/check'),
    ])
    const st = stRes.status === 'fulfilled' ? stRes.value : null
    const upd = updRes.status === 'fulfilled' ? updRes.value : null
    if (st) setStatus(st)
    if (upd) setUpdInfo(upd)
    if (!st && !upd) {
      const firstErr =
        stRes.status === 'rejected'
          ? stRes.reason
          : updRes.status === 'rejected'
          ? updRes.reason
          : null
      notify(firstErr instanceof Error ? firstErr.message : 'Ошибка загрузки данных Zapret', true)
    }
  }, [notify])

  useEffect(() => {
    if (isOpen) {
      void loadData()
    }
  }, [isOpen, loadData])

  useEffect(() => {
    if (!isOpen) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !busy) {
        e.preventDefault()
        onClose()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [isOpen, busy, onClose])

  const handleSwitchEngine = async (targetEngine: 'v1' | 'v2') => {
    if (busy) return
    setBusy(true)
    setStage(targetEngine === 'v2' ? 'Переключение на Zapret 2 (Modern 2.0)…' : 'Переключение на Zapret 1 (Legacy 1.x)…')
    try {
      const res = await apiPost<{ success: boolean; message?: string }>('zapret/action', {
        action: 'switch_engine',
        engine: targetEngine,
      })
      notify(res?.message || `Движок Zapret успешно переключён на ${targetEngine === 'v2' ? 'Zapret 2.0' : 'Zapret 1.x'}`)
      window.dispatchEvent(
        new CustomEvent('xr:zapret-updated', {
          detail: {
            engine: targetEngine,
            update_available: false,
          },
        })
      )
      if (onUpdated) onUpdated()
      await loadData()
    } catch (e) {
      notify(e instanceof Error ? e.message : 'Ошибка смены движка Zapret', true)
    } finally {
      setBusy(false)
      setStage('')
    }
  }

  const handleUpgradeZapret2 = async () => {
    if (busy) return
    setBusy(true)
    setStage('Установка Zapret 2.0 (nfqws2 + Lua библиотеки)…')
    try {
      const res = await apiPost<{ success: boolean; message?: string }>('zapret/action', {
        action: 'upgrade_zapret2',
      })
      notify(res?.message || 'Zapret 2.0 успешно установлен')

      try {
        localStorage.removeItem('xr_zapret_last_check')
      } catch {
        /* ignore */
      }

      let forcedUpd: ZapretUpdateCheckResp | null = null
      try {
        forcedUpd = await apiGet<ZapretUpdateCheckResp>('zapret/update/check?force=1')
        if (forcedUpd) setUpdInfo(forcedUpd)
      } catch {
        /* ignore */
      }

      const resolvedVersion =
        forcedUpd?.current_version ||
        forcedUpd?.latest_version ||
        updInfo?.latest_version ||
        status?.latest_version ||
        updInfo?.current_version ||
        'v2'

      window.dispatchEvent(
        new CustomEvent('xr:zapret-updated', {
          detail: {
            engine: 'v2',
            version: resolvedVersion,
            latest_version: resolvedVersion,
            update_available: false,
          },
        })
      )
      window.dispatchEvent(new CustomEvent('xr:refresh-status'))
      if (onUpdated) onUpdated()
      await loadData()
    } catch (e) {
      notify(e instanceof Error ? e.message : 'Ошибка установки Zapret 2.0', true)
    } finally {
      setBusy(false)
      setStage('')
    }
  }

  if (!isOpen) return null

  const activeEngine = status?.engine || updInfo?.current_engine || 'v1'
  const isV2Installed = Boolean(status?.v2_installed || updInfo?.v2_installed || activeEngine === 'v2')
  const curVersion = status?.version || updInfo?.current_version || ''
  const latVersion = updInfo?.latest_version || status?.latest_version || ''
  const hasUpdate = Boolean(updInfo?.update_available)

  const changelogItems = [
    {
      title: 'Движок nfqws2 на базе Lua',
      desc: 'Поддержка современных модулей десинхронизации --lua-desync, Lua-скриптов обработки трафика и расширенной модификации пакетов.',
      tip: 'Очередь ядра Linux для модификации DPI-пакетов; v2 добавляет Lua-стратегии и кастомные сценарии desync',
    },
    {
      title: 'YouTube Web + googlevideo CDN',
      desc: 'Десинхронизация TCP/TLS соединений для YouTube Web и googlevideo CDN без необходимости маршрутизации через внешний прокси.',
      tip: 'GGC — локальные кэш-серверы Google/YouTube у провайдера; при Direct дают максимальную скорость',
    },
    {
      title: 'Discord Web + Голосовые каналы (UDP Voice)',
      desc: 'Пакетная модификация и десинхронизация для веб-клиента и голосовых UDP-потоков Discord.',
      tip: 'QUIC / UDP 443 DROP блокирует HTTP/3, переводя сайты на TCP, где работает Zapret',
    },
    {
      title: 'Стойкость к ТСПУ v2 нового поколения',
      desc: 'Алгоритмы multisplit, multidisorder, фейковые TLS SNI, рандомизация Session ID (rnd_sid) и перекрытие последовательностей (seqovl_ack).',
      tip: 'DPI Tuning (Fake+Split2 / seqovl+midsld) — технические способы разбиения и маскировки первых пакетов соединения для обхода блокировок',
    },
    {
      title: 'Безопасный откат и защита от падения сети',
      desc: 'Автоматическое сохранение резервной копии конфигурации v1 в zapret.v1.conf.bak для быстрого возврата в любой момент.',
      tip: '--queue-bypass пропускает пакеты напрямую, если демон Zapret остановился, чтобы не падал интернет',
    },
    {
      title: 'Детальная аналитика за период',
      desc: 'Накопительный счётчик спасённого трафика, сохраняющийся между перезапусками служб роутера.',
    },
  ]

  return (
    <div className="modal-backdrop" onClick={() => !busy && onClose()}>
      <div
        className="modal-card zapret-modal-card"
        onClick={(e) => e.stopPropagation()}
        style={{ maxWidth: 660, width: '94vw', maxHeight: '88vh', display: 'flex', flexDirection: 'column', padding: '24px 28px' }}
      >
        {/* Заголовок */}
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 16 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
            <div
              style={{
                width: 38,
                height: 38,
                borderRadius: 10,
                background: 'linear-gradient(135deg, rgba(34, 197, 94, 0.2), rgba(16, 185, 129, 0.2))',
                border: '1px solid rgba(34, 197, 94, 0.35)',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                color: '#22c55e',
                flexShrink: 0,
              }}
            >
              <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                <polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2" />
              </svg>
            </div>
            <div>
              <h3 style={{ margin: 0, fontSize: 18, fontWeight: 700 }}>Управление ядром Zapret (DPI)</h3>
              <div className="muted small">Выбор ядра 1 или 2, обновление версий и журнал нововведений</div>
            </div>
          </div>
          {!busy && (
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

        {/* Карточка текущей версии и выбор ядра */}
        <div
          style={{
            background: 'linear-gradient(135deg, rgba(30, 41, 59, 0.5) 0%, rgba(15, 23, 42, 0.6) 100%)',
            border: '1px solid rgba(34, 197, 94, 0.25)',
            borderRadius: 12,
            padding: '16px 18px',
            marginBottom: 16,
            display: 'flex',
            justifyContent: 'space-between',
            alignItems: 'center',
            flexWrap: 'wrap',
            gap: 14,
            boxShadow: '0 4px 16px rgba(0, 0, 0, 0.2)',
          }}
        >
          <div>
            <div className="muted small" style={{ marginBottom: 4 }}>Текущее активное ядро на роутере</div>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
              <span className="upd-dot" style={{ background: '#22c55e', boxShadow: '0 0 8px #22c55e' }} />
              <span style={{ fontWeight: 700, fontSize: 16, color: '#f8fafc' }}>
                {activeEngine === 'v2' ? 'Zapret 2 (nfqws2)' : 'Zapret 1 (nfqws)'} {curVersion}
              </span>
              <span
                className="badge"
                style={{
                  fontSize: 11,
                  background: activeEngine === 'v2' ? 'rgba(56, 189, 248, 0.15)' : 'rgba(234, 179, 8, 0.15)',
                  color: activeEngine === 'v2' ? '#38bdf8' : '#facc15',
                  borderColor: activeEngine === 'v2' ? 'rgba(56, 189, 248, 0.35)' : 'rgba(234, 179, 8, 0.35)',
                }}
              >
                {activeEngine === 'v2' ? 'Modern 2.0' : 'Legacy 1.x'}
              </span>
              {hasUpdate && (
                <span className="badge" style={{ fontSize: 11, background: 'rgba(34, 197, 94, 0.2)', color: '#4ade80', borderColor: 'rgba(34, 197, 94, 0.4)' }}>
                  Доступно {latVersion}
                </span>
              )}
            </div>
          </div>

          {/* Переключатель Ядро 1 / Ядро 2 */}
          <div style={{ display: 'flex', alignItems: 'center', gap: 6, background: 'rgba(15, 23, 42, 0.7)', padding: 4, borderRadius: 10, border: '1px solid var(--border)' }}>
            <button
              type="button"
              className="btn sm"
              disabled={busy}
              onClick={() => handleSwitchEngine('v1')}
              style={{
                background: activeEngine === 'v1' ? 'rgba(234, 179, 8, 0.25)' : 'transparent',
                color: activeEngine === 'v1' ? '#facc15' : 'var(--muted)',
                border: activeEngine === 'v1' ? '1px solid rgba(234, 179, 8, 0.4)' : 'none',
                fontWeight: 600,
                fontSize: 12,
                padding: '6px 12px',
              }}
            >
              Ядро 1 (Legacy)
            </button>
            <button
              type="button"
              className="btn sm"
              disabled={busy}
              onClick={() => {
                if (isV2Installed) {
                  handleSwitchEngine('v2')
                } else {
                  handleUpgradeZapret2()
                }
              }}
              style={{
                background: activeEngine === 'v2' ? 'rgba(56, 189, 248, 0.25)' : 'transparent',
                color: activeEngine === 'v2' ? '#38bdf8' : 'var(--muted)',
                border: activeEngine === 'v2' ? '1px solid rgba(56, 189, 248, 0.4)' : 'none',
                fontWeight: 600,
                fontSize: 12,
                padding: '6px 12px',
              }}
            >
              {isV2Installed ? 'Ядро 2 (Modern)' : '⚡ Установить Ядро 2'}
            </button>
          </div>
        </div>

        {/* Прогресс переключения / установки */}
        {busy && (
          <div
            style={{
              background: 'linear-gradient(135deg, rgba(34, 197, 94, 0.15) 0%, rgba(16, 185, 129, 0.15) 100%)',
              border: '1px solid rgba(34, 197, 94, 0.4)',
              borderRadius: 10,
              padding: '12px 16px',
              marginBottom: 16,
              display: 'flex',
              alignItems: 'center',
              gap: 12,
            }}
          >
            <span className="spin-icon" style={{ fontSize: 18, color: '#22c55e' }}>⏳</span>
            <div>
              <div style={{ fontWeight: 600, color: '#22c55e' }}>{stage || 'Выполнение операции…'}</div>
              <div className="muted small">Служба S51zapret перезапускается с выбранной конфигурацией</div>
            </div>
          </div>
        )}

        {/* Список нововведений */}
        <div style={{ flex: 1, overflowY: 'auto', marginBottom: 16, display: 'flex', flexDirection: 'column', gap: 10 }}>
          <div style={{ fontWeight: 600, fontSize: 13, color: '#38bdf8', marginBottom: 2 }}>
            Основные изменения и возможности Zapret 2.0:
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(280px, 1fr))', gap: 10 }}>
            {changelogItems.map((item, idx) => (
              <div
                key={idx}
                style={{
                  background: 'rgba(0, 0, 0, 0.25)',
                  border: '1px solid var(--border)',
                  borderRadius: 10,
                  padding: '12px 14px',
                  display: 'flex',
                  flexDirection: 'column',
                  gap: 4,
                }}
              >
                <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 6 }}>
                  <div style={{ fontWeight: 600, fontSize: 13, color: 'var(--text-bright)' }}>{item.title}</div>
                  {item.tip && <HelpTip text={item.tip} />}
                </div>
                <div className="muted small" style={{ fontSize: 11.5, lineHeight: 1.45 }}>{item.desc}</div>
              </div>
            ))}
          </div>
        </div>

        {/* Футер */}
        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 10 }}>
          {!busy && (
            <button type="button" className="btn ghost" onClick={onClose}>
              Закрыть
            </button>
          )}
          {hasUpdate && !busy && (
            <button
              type="button"
              className="btn btn-primary"
              onClick={handleUpgradeZapret2}
              style={{
                padding: '8px 18px',
                fontWeight: 600,
                background: 'linear-gradient(135deg, #16a34a, #22c55e)',
                boxShadow: '0 2px 10px rgba(34, 197, 94, 0.4)',
                borderColor: '#22c55e',
              }}
            >
              🚀 Обновить Zapret до {latVersion}
            </button>
          )}
        </div>
      </div>
    </div>
  )
}
