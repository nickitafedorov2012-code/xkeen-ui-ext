import { useState } from 'react'
import { HelpTip } from '../ui/HelpTip'
import type { VkTurnProfile, VkTurnStatus } from '../../types'
import {
  deleteVkTurnProfile,
  deleteVkTurnSubscription,
  importVkTurnSubscription,
  refreshVkTurnSubscription,
  saveVkTurnConfig,
  saveVkTurnProfile,
} from '../../api'
import { errMessage, POWER_STEPS } from './vkturnHelpers'

interface VkTurnProfilesTabProps {
  status: VkTurnStatus
  notify: (msg: string, error?: boolean) => void
  onRefreshStatus: () => Promise<void>
  onSelectProfile: (id: string) => Promise<void>
}

export function VkTurnProfilesTab({
  status,
  notify,
  onRefreshStatus,
  onSelectProfile,
}: VkTurnProfilesTabProps) {
  const profiles = status.profiles || []
  const subscriptions = status.subscriptions || []

  // Форма добавления/редактирования профиля
  const [addMode, setAddMode] = useState<'link' | 'manual'>('link')
  const [editingId, setEditingId] = useState<string | null>(null)
  const [csqttLink, setCsqttLink] = useState('')
  const [applyLinkHashes, setApplyLinkHashes] = useState(true)
  const [profName, setProfName] = useState('')
  const [profPeer, setProfPeer] = useState('')
  const [profPassword, setProfPassword] = useState('')
  const [profPower, setProfPower] = useState(20)
  const [profCertFp, setProfCertFp] = useState('')
  const [savingProfile, setSavingProfile] = useState(false)

  // Подписки
  const [subUrl, setSubUrl] = useState('')
  const [subAutoHashes, setSubAutoHashes] = useState(false)
  const [importingSub, setImportingSub] = useState(false)
  const [refreshingSubId, setRefreshingSubId] = useState<string | null>(null)
  const [deletingId, setDeletingId] = useState<string | null>(null)

  // Подтверждение HTTP для подписок
  const [httpConfirmOpen, setHttpConfirmOpen] = useState(false)
  const [savingHttpToggle, setSavingHttpToggle] = useState(false)

  const resetForm = () => {
    setEditingId(null)
    setCsqttLink('')
    setProfName('')
    setProfPeer('')
    setProfPassword('')
    setProfPower(20)
    setProfCertFp('')
  }

  const startEditProfile = (p: VkTurnProfile) => {
    setAddMode('manual')
    setEditingId(p.id)
    setProfName(p.name)
    setProfPeer(p.peer)
    setProfPassword('')
    setProfPower(p.power)
    setProfCertFp(p.cert_fingerprint || '')
  }

  const handleSaveProfile = async (e: React.FormEvent) => {
    e.preventDefault()
    setSavingProfile(true)
    try {
      if (addMode === 'link' && !editingId) {
        if (!csqttLink.trim()) {
          notify('Вставьте ссылку csqtt://', true)
          return
        }
        const res = await saveVkTurnProfile({
          csqtt_link: csqttLink.trim(),
          name: profName.trim() || undefined,
          apply_hashes: applyLinkHashes,
          select: true,
          auto_connect: true,
        })
        notify(res.message || 'Профиль добавлен')
      } else {
        if (!profPeer.trim()) {
          notify('Укажите адрес сервера (host:port)', true)
          return
        }
        const res = await saveVkTurnProfile({
          id: editingId || undefined,
          name: profName.trim() || undefined,
          peer: profPeer.trim(),
          password: profPassword.trim() || undefined,
          power: profPower,
          cert_fingerprint: editingId ? profCertFp.trim() : profCertFp.trim() || undefined,
          select: !editingId,
        })
        notify(res.message || 'Профиль сохранён')
      }
      resetForm()
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось сохранить профиль'), true)
    } finally {
      setSavingProfile(false)
    }
  }

  const handleDeleteProfile = async (p: VkTurnProfile) => {
    setDeletingId(p.id)
    try {
      const res = await deleteVkTurnProfile(p.id)
      notify(res.message || 'Профиль удалён')
      if (editingId === p.id) resetForm()
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось удалить профиль'), true)
    } finally {
      setDeletingId(null)
    }
  }

  const handleImportSub = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!subUrl.trim()) {
      notify('Укажите URL подписки', true)
      return
    }
    setImportingSub(true)
    try {
      const res = await importVkTurnSubscription({
        url: subUrl.trim(),
        auto_apply_hashes: subAutoHashes,
        auto_connect: true,
      })
      notify(res.message || 'Подписка импортирована')
      setSubUrl('')
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось загрузить подписку'), true)
    } finally {
      setImportingSub(false)
    }
  }

  const handleRefreshSub = async (id: string) => {
    setRefreshingSubId(id)
    try {
      const res = await refreshVkTurnSubscription(id)
      notify(res.message || 'Подписка обновлена')
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось обновить подписку'), true)
    } finally {
      setRefreshingSubId(null)
    }
  }

  const handleDeleteSub = async (id: string) => {
    setDeletingId(id)
    try {
      const res = await deleteVkTurnSubscription(id)
      notify(res.message || 'Подписка удалена')
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось удалить подписку'), true)
    } finally {
      setDeletingId(null)
    }
  }

  const toggleAllowHttp = async (next: boolean) => {
    setSavingHttpToggle(true)
    try {
      await saveVkTurnConfig({ allow_insecure_http_sub: next })
      notify(next ? 'HTTP для подписок разрешён' : 'Разрешены только HTTPS-подписки')
      setHttpConfirmOpen(false)
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось сохранить настройку'), true)
    } finally {
      setSavingHttpToggle(false)
    }
  }

  return (
    <div data-testid="vkturn-tab-profiles" style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
      {/* Секция 1: Профили серверов */}
      <div className="card" style={{ padding: 16 }}>
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 12 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
            <h3 style={{ margin: 0, fontSize: 15 }}>Профили серверов ({profiles.length})</h3>
            <HelpTip text="Переключайтесь между серверами в один клик. Мощность (число потоков) запоминается отдельно для каждого профиля и автоматически ограничивается лимитом провайдера." />
          </div>
        </div>

        {profiles.length === 0 ? (
          <div
            style={{
              padding: '18px 14px',
              borderRadius: 8,
              border: '1px dashed var(--border)',
              color: 'var(--text-secondary)',
              fontSize: 13,
              textAlign: 'center',
              marginBottom: 14,
            }}
          >
            Профилей пока нет. Импортируйте подписку focsq ниже или вставьте ссылку <code>csqtt://</code>.
          </div>
        ) : (
          <div
            style={{
              display: 'grid',
              gridTemplateColumns: 'repeat(auto-fill, minmax(260px, 1fr))',
              gap: 10,
              marginBottom: 16,
            }}
          >
            {profiles.map((p) => {
              const isActive = status.active_profile_id === p.id
              return (
                <div
                  key={p.id}
                  data-testid={`vkturn-profile-card-${p.id}`}
                  style={{
                    padding: 12,
                    borderRadius: 10,
                    border: isActive ? '1.5px solid #38bdf8' : '1px solid var(--border)',
                    background: isActive ? 'rgba(56, 189, 248, 0.08)' : 'rgba(255,255,255,0.02)',
                    display: 'flex',
                    flexDirection: 'column',
                    gap: 8,
                  }}
                >
                  <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 6 }}>
                    <strong style={{ fontSize: 14, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                      {p.name}
                    </strong>
                    {isActive && (
                      <span
                        style={{
                          fontSize: 11,
                          fontWeight: 600,
                          padding: '2px 7px',
                          borderRadius: 999,
                          background: 'rgba(56,189,248,0.18)',
                          color: '#38bdf8',
                          whiteSpace: 'nowrap',
                          flexShrink: 0,
                        }}
                      >
                        Активен
                      </span>
                    )}
                  </div>

                  <div style={{ fontSize: 12, color: 'var(--text-secondary)', wordBreak: 'break-all' }}>
                    <code>{p.peer}</code>
                  </div>

                  <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6, fontSize: 11.5 }}>
                    <span
                      style={{
                        padding: '2px 7px',
                        borderRadius: 6,
                        background: 'rgba(148,163,184,0.14)',
                        whiteSpace: 'nowrap',
                      }}
                    >
                      {p.power} потоков{p.threads_limit ? ` (лимит ${p.threads_limit})` : ''}
                    </span>
                    <span
                      style={{
                        padding: '2px 7px',
                        borderRadius: 6,
                        background: p.subscription_url ? 'rgba(168,85,247,0.15)' : 'rgba(148,163,184,0.14)',
                        color: p.subscription_url ? '#c084fc' : 'var(--text-secondary)',
                        whiteSpace: 'nowrap',
                      }}
                    >
                      {p.subscription_url ? 'Подписка' : 'Ручной'}
                    </span>
                    {p.has_token && (
                      <span
                        style={{
                          padding: '2px 7px',
                          borderRadius: 6,
                          background: 'rgba(34,197,94,0.14)',
                          color: '#22c55e',
                          whiteSpace: 'nowrap',
                        }}
                      >
                        Свой токен
                      </span>
                    )}
                    {p.cert_fingerprint && (
                      <span
                        title={`SHA-256: ${p.cert_fingerprint}`}
                        style={{
                          padding: '2px 7px',
                          borderRadius: 6,
                          background: 'rgba(56,189,248,0.14)',
                          color: '#38bdf8',
                          whiteSpace: 'nowrap',
                        }}
                      >
                        🔒 DTLS-пиннинг
                      </span>
                    )}
                  </div>

                  <div style={{ display: 'flex', gap: 6, marginTop: 'auto', paddingTop: 4 }}>
                    {!isActive && (
                      <button
                        type="button"
                        className="btn btn-primary"
                        style={{ fontSize: 12, padding: '4px 10px', flex: 1, whiteSpace: 'nowrap' }}
                        onClick={() => onSelectProfile(p.id)}
                      >
                        Выбрать
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn btn-secondary"
                      style={{ fontSize: 12, padding: '4px 10px', whiteSpace: 'nowrap' }}
                      onClick={() => startEditProfile(p)}
                    >
                      Изменить
                    </button>
                    <button
                      type="button"
                      className="btn btn-danger"
                      style={{ fontSize: 12, padding: '4px 10px', whiteSpace: 'nowrap' }}
                      disabled={deletingId === p.id}
                      onClick={() => handleDeleteProfile(p)}
                    >
                      Удалить
                    </button>
                  </div>
                </div>
              )
            })}
          </div>
        )}

        {/* Форма добавления/редактирования профиля */}
        <form
          onSubmit={handleSaveProfile}
          style={{
            paddingTop: 12,
            borderTop: '1px solid var(--border)',
            display: 'flex',
            flexDirection: 'column',
            gap: 10,
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: 8 }}>
            <strong style={{ fontSize: 13.5 }}>
              {editingId ? 'Редактирование профиля' : 'Добавить профиль'}
            </strong>
            {!editingId && (
              <div style={{ display: 'flex', gap: 6 }}>
                <button
                  type="button"
                  className={addMode === 'link' ? 'btn btn-primary' : 'btn btn-secondary'}
                  style={{ fontSize: 12, padding: '4px 10px' }}
                  onClick={() => setAddMode('link')}
                >
                  Из ссылки csqtt://
                </button>
                <button
                  type="button"
                  className={addMode === 'manual' ? 'btn btn-primary' : 'btn btn-secondary'}
                  style={{ fontSize: 12, padding: '4px 10px' }}
                  onClick={() => setAddMode('manual')}
                >
                  Вручную
                </button>
              </div>
            )}
          </div>

          {addMode === 'link' && !editingId ? (
            <>
              <input
                type="text"
                className="input"
                value={csqttLink}
                onChange={(e) => setCsqttLink(e.target.value)}
                placeholder="csqtt://connect?v=2&host=... или зашифрованная ссылка csqtt://..."
                style={{ width: '100%', boxSizing: 'border-box' }}
              />
              <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 10 }}>
                <input
                  type="text"
                  className="input"
                  value={profName}
                  onChange={(e) => setProfName(e.target.value)}
                  placeholder="Название (необязательно)"
                  style={{ flex: 1, minWidth: 180, boxSizing: 'border-box' }}
                />
                <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 12.5, cursor: 'pointer' }}>
                  <input
                    type="checkbox"
                    checked={applyLinkHashes}
                    onChange={(e) => setApplyLinkHashes(e.target.checked)}
                  />
                  Применить хеши из ссылки
                </label>
                <button type="submit" className="btn btn-primary" disabled={savingProfile}>
                  {savingProfile ? 'Добавляю…' : 'Добавить профиль'}
                </button>
              </div>
            </>
          ) : (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: 8 }}>
              <input
                type="text"
                className="input"
                value={profName}
                onChange={(e) => setProfName(e.target.value)}
                placeholder="Название профиля"
                style={{ width: '100%', boxSizing: 'border-box' }}
              />
              <input
                type="text"
                className="input"
                value={profPeer}
                onChange={(e) => setProfPeer(e.target.value)}
                placeholder="host:46000"
                style={{ width: '100%', boxSizing: 'border-box' }}
              />
              <input
                type="password"
                className="input"
                value={profPassword}
                onChange={(e) => setProfPassword(e.target.value)}
                placeholder={editingId ? 'Пароль (оставьте пустым чтобы не менять)' : 'Пароль сервера'}
                style={{ width: '100%', boxSizing: 'border-box' }}
              />
              <select
                aria-label="Потоки профиля"
                value={profPower}
                onChange={(e) => setProfPower(Number(e.target.value))}
              >
                {POWER_STEPS.map((n) => (
                  <option key={n} value={n}>
                    {n} потоков
                  </option>
                ))}
              </select>
              <input
                type="text"
                className="input"
                aria-label="DTLS-отпечаток сертификата"
                value={profCertFp}
                onChange={(e) => setProfCertFp(e.target.value)}
                placeholder="SHA-256 отпечаток сертификата (необязательно)"
                style={{ width: '100%', boxSizing: 'border-box', fontFamily: 'monospace', fontSize: 12 }}
              />
              <div style={{ display: 'flex', gap: 6 }}>
                <button type="submit" className="btn btn-primary" disabled={savingProfile} style={{ flex: 1 }}>
                  {savingProfile ? 'Сохраняю…' : editingId ? 'Сохранить' : 'Добавить'}
                </button>
                {editingId && (
                  <button type="button" className="btn btn-secondary" onClick={resetForm}>
                    Отмена
                  </button>
                )}
              </div>
            </div>
          )}
        </form>
      </div>

      {/* Секция 2: Подписки focsq */}
      <div className="card" style={{ padding: 16 }}>
        <div
          style={{
            display: 'flex',
            flexWrap: 'wrap',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 8,
            marginBottom: 12,
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
            <h3 style={{ margin: 0, fontSize: 15 }}>Подписки focsq ({subscriptions.length})</h3>
            <HelpTip text="Загружаются сначала через прокси Mihomo, при недоступности — напрямую. Обновляются строго вручную по кнопке, чтобы не прерывать активный туннель." />
          </div>
          {subscriptions.length > 0 && (
            <button
              type="button"
              className="btn btn-secondary"
              disabled={refreshingSubId !== null}
              onClick={() => handleRefreshSub('all')}
              style={{ fontSize: 12, padding: '5px 12px', whiteSpace: 'nowrap' }}
            >
              {refreshingSubId === 'all' ? 'Обновляю все…' : '🔄 Обновить все'}
            </button>
          )}
        </div>

        <form onSubmit={handleImportSub} style={{ display: 'flex', flexDirection: 'column', gap: 8, marginBottom: 14 }}>
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
            <input
              type="text"
              className="input"
              value={subUrl}
              onChange={(e) => setSubUrl(e.target.value)}
              placeholder="https://example.com/sub/..."
              style={{ flex: 1, minWidth: 220, boxSizing: 'border-box' }}
            />
            <button type="submit" className="btn btn-primary" disabled={importingSub} style={{ whiteSpace: 'nowrap' }}>
              {importingSub ? 'Загружаю…' : 'Импортировать подписку'}
            </button>
          </div>
          <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
            <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 12.5, cursor: 'pointer' }}>
              <input
                type="checkbox"
                checked={subAutoHashes}
                onChange={(e) => setSubAutoHashes(e.target.checked)}
              />
              Автоматически применять хеши звонков из подписки
            </label>

            <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 12.5, cursor: 'pointer', color: 'var(--text-secondary)' }}>
              <input
                type="checkbox"
                checked={Boolean(status.allow_insecure_http_sub)}
                disabled={savingHttpToggle}
                onChange={(e) => {
                  if (e.target.checked) {
                    setHttpConfirmOpen(true)
                  } else {
                    toggleAllowHttp(false)
                  }
                }}
              />
              Разрешить HTTP для подписок
            </label>
          </div>
        </form>

        {subscriptions.length > 0 && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
            {subscriptions.map((sub) => (
              <div
                key={sub.id}
                data-testid={`vkturn-sub-row-${sub.id}`}
                style={{
                  display: 'flex',
                  flexWrap: 'wrap',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  gap: 10,
                  padding: '10px 12px',
                  borderRadius: 8,
                  border: '1px solid var(--border)',
                  background: 'rgba(255,255,255,0.02)',
                }}
              >
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div style={{ fontWeight: 600, fontSize: 13.5 }}>{sub.title}</div>
                  <div style={{ fontSize: 12, color: 'var(--text-secondary)', wordBreak: 'break-all' }}>
                    {sub.url} · узлов: {sub.node_count}
                    {sub.last_updated ? ` · обновлено ${new Date(sub.last_updated * 1000).toLocaleString()}` : ''}
                  </div>
                </div>
                <div style={{ display: 'flex', gap: 6, flexShrink: 0 }}>
                  <button
                    type="button"
                    className="btn btn-secondary"
                    style={{ fontSize: 12, padding: '4px 10px', whiteSpace: 'nowrap' }}
                    disabled={refreshingSubId !== null}
                    onClick={() => handleRefreshSub(sub.id)}
                  >
                    {refreshingSubId === sub.id ? 'Обновляю…' : 'Обновить'}
                  </button>
                  <button
                    type="button"
                    className="btn btn-danger"
                    style={{ fontSize: 12, padding: '4px 10px', whiteSpace: 'nowrap' }}
                    disabled={deletingId === sub.id}
                    onClick={() => handleDeleteSub(sub.id)}
                  >
                    Удалить
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Модалка подтверждения незашифрованного HTTP */}
      {httpConfirmOpen && (
        <div
          style={{
            position: 'fixed',
            inset: 0,
            zIndex: 1200,
            background: 'rgba(0,0,0,0.68)',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            padding: 16,
          }}
          onClick={() => setHttpConfirmOpen(false)}
        >
          <div className="card" style={{ maxWidth: 440, width: '100%', padding: 18 }} onClick={(e) => e.stopPropagation()}>
            <h4 style={{ margin: '0 0 8px' }}>⚠️ Разрешить незашифрованный HTTP?</h4>
            <p style={{ fontSize: 13, color: 'var(--text-secondary)', margin: '0 0 14px', lineHeight: 1.5 }}>
              При загрузке подписки по <code>http://</code> пароли серверов и ссылки передаются в открытом виде и могут
              быть перехвачены. Включайте эту опцию только если провайдер не поддерживает HTTPS.
            </p>
            <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8 }}>
              <button type="button" className="btn btn-secondary" onClick={() => setHttpConfirmOpen(false)}>
                Отмена
              </button>
              <button
                type="button"
                className="btn btn-danger"
                disabled={savingHttpToggle}
                onClick={() => toggleAllowHttp(true)}
              >
                Разрешить HTTP
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
