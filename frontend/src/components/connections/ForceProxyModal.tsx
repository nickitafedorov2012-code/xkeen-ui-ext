import type React from 'react'
import { ToggleSwitch } from '../ui/ToggleSwitch'
import { IconCheck, IconDevices, IconShield, IconZap } from '../ui/Icons'
import type { ForceProxyModalState } from './connectionUtils'

export interface ForceProxyModalProps {
  modal: ForceProxyModalState
  setModal: React.Dispatch<React.SetStateAction<ForceProxyModalState>>
  onSubmit: (e: React.FormEvent) => void
}

export function ForceProxyModal({ modal, setModal, onSubmit }: ForceProxyModalProps) {
  if (!modal.isOpen) return null

  return (
    <div className="modal-overlay" onClick={() => !modal.submitting && setModal((prev) => ({ ...prev, isOpen: false }))}>
      <div className="modal force-proxy-modal" style={{ maxWidth: 540 }} onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <IconZap size={20} />
            <h2 style={{ margin: 0, fontSize: 18 }}>Жестко отправить в прокси</h2>
          </div>
          <button
            type="button"
            className="btn btn-sm ghost"
            disabled={modal.submitting}
            onClick={() => setModal((prev) => ({ ...prev, isOpen: false }))}
          >
            ✕
          </button>
        </div>

        <form onSubmit={onSubmit} className="modal-body" style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
          {modal.rawHost && (
            <div className="force-proxy-info-box">
              <div style={{ display: 'flex', justifyContent: 'space-between', marginBottom: 4 }}>
                <span className="muted small">Исходный хост:</span>
                <b style={{ fontFamily: 'monospace', fontSize: 13 }}>{modal.rawHost}</b>
              </div>
              {modal.clientIp && (
                <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                  <span className="muted small">Устройство клиента:</span>
                  <span style={{ fontSize: 12.5 }}>
                    {modal.clientName ? `${modal.clientName} (${modal.clientIp})` : modal.clientIp}
                  </span>
                </div>
              )}
            </div>
          )}

          {/* Выбор целевого домена */}
          <div className="form-group" style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
            <label style={{ fontSize: 13, fontWeight: 600 }}>Домен для перенаправления:</label>
            {modal.rootDomain && modal.fullHost && modal.rootDomain !== modal.fullHost && (
              <div style={{ display: 'flex', gap: 8, marginBottom: 4 }}>
                <button
                  type="button"
                  className={`btn btn-xs ${modal.targetDomain === modal.rootDomain ? 'btn-primary' : 'btn-secondary'}`}
                  onClick={() => setModal((prev) => ({ ...prev, targetDomain: modal.rootDomain }))}
                >
                  Корневой: <b>{modal.rootDomain}</b> (рекомендуется)
                </button>
                <button
                  type="button"
                  className={`btn btn-xs ${modal.targetDomain === modal.fullHost ? 'btn-primary' : 'btn-secondary'}`}
                  onClick={() => setModal((prev) => ({ ...prev, targetDomain: modal.fullHost }))}
                >
                  Точный: <b>{modal.fullHost}</b>
                </button>
              </div>
            )}
            <input
              type="text"
              className="input sm"
              style={{ fontFamily: 'Consolas, monospace', fontSize: 13.5 }}
              placeholder="например: discord.gg, googlevideo.com, habr.com"
              value={modal.targetDomain}
              onChange={(e) => setModal((prev) => ({ ...prev, targetDomain: e.target.value }))}
              required
            />
            <span className="muted small">
              Правило <code style={{ color: 'var(--accent)' }}>DOMAIN-SUFFIX</code> охватит указанный домен и все его поддомены.
            </span>
          </div>

          {/* Область действия: Глобально или для конкретного устройства */}
          <div className="form-group" style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
            <label style={{ fontSize: 13, fontWeight: 600 }}>Область применения:</label>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
              <label className="radio-label" style={{ display: 'flex', alignItems: 'center', gap: 8, cursor: 'pointer' }}>
                <input
                  type="radio"
                  name="proxy_scope"
                  value="global"
                  checked={modal.scope === 'global'}
                  onChange={() => setModal((prev) => ({ ...prev, scope: 'global' }))}
                />
                <div>
                  <div style={{ fontWeight: 600, fontSize: 13, display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                    <IconShield size={14} />
                    Для всех устройств сети (Глобально)
                  </div>
                  <div className="muted small">
                    Добавляет в «Принудительно через прокси», автоматически находит сопутствующие CDN и синхронизирует с ipset <code style={{ color: 'var(--accent)' }}>geo_override</code> ядра роутера.
                  </div>
                </div>
              </label>

              {modal.clientIp && (
                <label className="radio-label" style={{ display: 'flex', alignItems: 'center', gap: 8, cursor: 'pointer' }}>
                  <input
                    type="radio"
                    name="proxy_scope"
                    value="device"
                    checked={modal.scope === 'device'}
                    onChange={() => setModal((prev) => ({ ...prev, scope: 'device' }))}
                  />
                  <div>
                    <div style={{ fontWeight: 600, fontSize: 13, display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                      <IconDevices size={14} />
                      Только для устройства {modal.clientName ? `${modal.clientName} (${modal.clientIp})` : modal.clientIp}
                    </div>
                    <div className="muted small">
                      Создает персональное правило перенаправления для этого клиента без влияния на другие домашние гаджеты.
                    </div>
                  </div>
                </label>
              )}
            </div>
          </div>

          {/* Чекбокс немедленного разрыва текущей сессии */}
          {modal.connectionId && (
            <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
              <ToggleSwitch
                checked={modal.closeCurrent}
                onChange={(checked) => setModal((prev) => ({ ...prev, closeCurrent: checked }))}
                size="sm"
                label="Немедленно разорвать текущее соединение"
              />
              <span
                style={{ fontSize: 13, cursor: 'pointer' }}
                onClick={() => setModal((prev) => ({ ...prev, closeCurrent: !prev.closeCurrent }))}
              >
                Немедленно разорвать текущее соединение (чтобы трафик сразу пошёл через прокси)
              </span>
            </div>
          )}

          <div className="modal-actions" style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 10 }}>
            <button
              type="button"
              className="btn sm secondary"
              disabled={modal.submitting}
              onClick={() => setModal((prev) => ({ ...prev, isOpen: false }))}
            >
              Отмена
            </button>
            <button
              type="submit"
              className="btn sm primary"
              disabled={modal.submitting || !modal.targetDomain.trim()}
              style={{ minWidth: 160, display: 'inline-flex', alignItems: 'center', justifyContent: 'center', gap: 6 }}
            >
              <IconCheck size={14} />
              {modal.submitting ? 'Применение...' : 'Отправить жестко в прокси'}
            </button>
          </div>
        </form>
      </div>
    </div>
  )
}
