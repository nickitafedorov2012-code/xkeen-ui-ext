import { useMemo, useState } from 'react'
import { HelpTip } from '../ui/HelpTip'
import type { VkTurnStatus } from '../../types'
import {
  checkVkTurnLinks,
  logoutVkTurnAuth,
  resetVkTurnDeviceId,
  saveVkTurnAuth,
  saveVkTurnConfig,
} from '../../api'
import { generateQrSvg } from '../../utils/qrCode'
import { copyToClipboard } from '../../utils/clipboard'
import { errMessage, parseVkAuthInput, VK_AUTH_URL } from './vkturnHelpers'
import { BanDisclaimerModal } from './BanDisclaimerModal'

interface VkTurnAuthTabProps {
  status: VkTurnStatus
  notify: (msg: string, error?: boolean) => void
  onRefreshStatus: () => Promise<void>
}

export function VkTurnAuthTab({ status, notify, onRefreshStatus }: VkTurnAuthTabProps) {
  const [authInput, setAuthInput] = useState('')
  const [submittingAuth, setSubmittingAuth] = useState(false)
  const [loggingOut, setLoggingOut] = useState(false)
  const [savingMode, setSavingMode] = useState(false)
  const [resettingDeviceId, setResettingDeviceId] = useState(false)
  const [showTokenForm, setShowTokenForm] = useState(false)

  // Модалка предупреждения при первом включении Авто ВК (auto_js)
  const [disclaimerOpen, setDisclaimerOpen] = useState(false)
  const [pendingModeChange, setPendingModeChange] = useState<{ vk_auth_mode?: string; vk_hash_mode?: string } | null>(null)

  // Ручные ссылки
  const [newLink, setNewLink] = useState('')
  const [savingLink, setSavingLink] = useState(false)
  const [checkingLinks, setCheckingLinks] = useState(false)
  const [linkCheckSummary, setLinkCheckSummary] = useState<string | null>(null)

  const qrDataUrl = useMemo(() => {
    try {
      return generateQrSvg(VK_AUTH_URL, 168)
    } catch {
      return null
    }
  }, [])

  const parsedPreview = useMemo(() => {
    if (!authInput.trim()) return null
    return parseVkAuthInput(authInput)
  }, [authInput])

  const hasToken = Boolean(status.vk_token_present ?? status.has_token)
  const authRequired = status.phase === 'auth_required'
  const isFormExpanded = !hasToken || authRequired || showTokenForm
  const currentAuthMode = status.vk_auth_mode || 'auto_js'
  const currentHashMode = status.vk_hash_mode || 'auto_js'
  const isVkTeams = currentAuthMode === 'vk_teams'

  const handleSaveToken = async (e: React.FormEvent) => {
    e.preventDefault()
    const check = parseVkAuthInput(authInput)
    if (!check.ok) {
      notify(check.error || 'Некорректная ссылка или токен VK', true)
      return
    }
    setSubmittingAuth(true)
    try {
      const res = await saveVkTurnAuth({
        url: authInput.trim(),
        user_id: check.userId,
      })
      notify(res.message || 'Токен VK сохранён')
      setAuthInput('')
      setShowTokenForm(false)
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось сохранить токен VK'), true)
    } finally {
      setSubmittingAuth(false)
    }
  }

  const handleLogout = async () => {
    setLoggingOut(true)
    try {
      const res = await logoutVkTurnAuth()
      notify(res.message || 'Токен VK удалён')
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось выполнить выход'), true)
    } finally {
      setLoggingOut(false)
    }
  }

  const applyModePatch = async (patch: { vk_auth_mode?: string; vk_hash_mode?: string; ban_disclaimer_accepted?: boolean }) => {
    setSavingMode(true)
    try {
      await saveVkTurnConfig(patch)
      notify('Режим авторизации обновлён')
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось изменить режим'), true)
    } finally {
      setSavingMode(false)
      setDisclaimerOpen(false)
      setPendingModeChange(null)
    }
  }

  const requestModeChange = (patch: { vk_auth_mode?: string; vk_hash_mode?: string }) => {
    const wantsAutoJs = patch.vk_auth_mode === 'auto_js' || patch.vk_hash_mode === 'auto_js'
    if (wantsAutoJs && !status.ban_disclaimer_accepted) {
      setPendingModeChange(patch)
      setDisclaimerOpen(true)
      return
    }
    applyModePatch(patch)
  }

  const handleResetDeviceId = async () => {
    setResettingDeviceId(true)
    try {
      const res = await resetVkTurnDeviceId()
      notify(res.message || 'device_id обновлён')
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось обновить device_id'), true)
    } finally {
      setResettingDeviceId(false)
    }
  }

  const handleAddLink = async (asPrimary: boolean) => {
    if (!newLink.trim()) return
    setSavingLink(true)
    try {
      await saveVkTurnConfig(asPrimary ? { primary_link: newLink.trim() } : { append_link: newLink.trim() })
      notify(asPrimary ? 'Основная ссылка сохранена' : 'Запасная ссылка добавлена')
      setNewLink('')
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Некорректная ссылка на звонок VK'), true)
    } finally {
      setSavingLink(false)
    }
  }

  const handleRemoveLink = async (idx: number) => {
    setSavingLink(true)
    try {
      await saveVkTurnConfig({ remove_link_index: idx })
      notify('Ссылка удалена')
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось удалить ссылку'), true)
    } finally {
      setSavingLink(false)
    }
  }

  const handleCheckLinks = async () => {
    setCheckingLinks(true)
    setLinkCheckSummary(null)
    try {
      const res = await checkVkTurnLinks()
      setLinkCheckSummary(res.message || (res.ok ? 'Все ссылки рабочие' : 'Есть нерабочие ссылки'))
      notify(res.message || 'Проверка ссылок завершена', !res.ok)
    } catch (err) {
      notify(errMessage(err, 'Не удалось проверить ссылки'), true)
    } finally {
      setCheckingLinks(false)
    }
  }

  return (
    <div data-testid="vkturn-tab-auth" style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
      {/* Блок 1: Токен VK + QR-код OAuth (скрыт в гостевом режиме VK Teams) */}
      {!isVkTeams && (
      <div className="card" style={{ padding: 16 }}>
        <div
          style={{
            display: 'flex',
            flexWrap: 'wrap',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 10,
            marginBottom: isFormExpanded ? 12 : 0,
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <h3 style={{ margin: 0, fontSize: 15 }}>Аккаунт ВКонтакте</h3>
            <HelpTip text="Токен сохраняется локально без лишних запросов к users.get/account.getAppPermissions — это снижает риск антифрода VK." />
          </div>
          {hasToken && (
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
              <span
                data-testid="vkturn-auth-account-status"
                style={{
                  fontSize: 13,
                  color: authRequired ? '#f59e0b' : '#22c55e',
                  fontWeight: 600,
                }}
              >
                {authRequired
                  ? `⚠️ Токен VK устарел (${status.vk_user_name || (status.vk_user_id ? `VK ID ${status.vk_user_id}` : 'требуется повторный вход')})`
                  : `✓ ${status.vk_user_name || (status.vk_user_id ? `VK ID ${status.vk_user_id}` : 'Токен сохранён')}${status.vk_token ? ` (${status.vk_token})` : ''}`}
              </span>
              {!authRequired && (
                <button
                  type="button"
                  data-testid="vkturn-toggle-token-form"
                  className="btn btn-secondary"
                  style={{ fontSize: 12, padding: '4px 10px', whiteSpace: 'nowrap' }}
                  onClick={() => setShowTokenForm((v) => !v)}
                >
                  {showTokenForm ? 'Скрыть форму' : 'Обновить токен'}
                </button>
              )}
              <button
                type="button"
                className="btn btn-danger"
                style={{ fontSize: 12, padding: '4px 10px', whiteSpace: 'nowrap' }}
                disabled={loggingOut}
                onClick={handleLogout}
              >
                {loggingOut ? 'Выход…' : 'Выйти'}
              </button>
            </div>
          )}
        </div>

        {isFormExpanded && (
          <>
            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 16, alignItems: 'flex-start' }}>
              <div style={{ flex: 1, minWidth: 260, display: 'flex', flexDirection: 'column', gap: 10 }}>
                <div style={{ fontSize: 13, color: 'var(--text-secondary)', lineHeight: 1.5 }}>
                  1. Откройте страницу авторизации VK (кнопкой ниже или по QR-коду с телефона).<br />
                  2. Подтвердите вход — браузер перенаправит на пустую страницу <code>oauth.vk.ru/blank.html#access_token=…</code>.<br />
                  3. Скопируйте <strong>полный адрес</strong> из адресной строки и вставьте сюда.
                </div>

                <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                  <a
                    href={VK_AUTH_URL}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="btn btn-primary"
                    style={{ textDecoration: 'none', whiteSpace: 'nowrap' }}
                  >
                    🔗 Открыть oauth.vk.ru
                  </a>
                  <button
                    type="button"
                    className="btn btn-secondary"
                    onClick={async () => {
                      const ok = await copyToClipboard(VK_AUTH_URL)
                      if (ok) {
                        notify('Ссылка авторизации скопирована')
                      } else {
                        notify('Не удалось скопировать ссылку авторизации', true)
                      }
                    }}
                    style={{ whiteSpace: 'nowrap' }}
                  >
                    Скопировать ссылку
                  </button>
                </div>

                <form onSubmit={handleSaveToken} style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                  <textarea
                    data-testid="vkturn-oauth-input"
                    className="input"
                    rows={2}
                    value={authInput}
                    onChange={(e) => setAuthInput(e.target.value)}
                    placeholder="Вставьте https://oauth.vk.ru/blank.html#access_token=... или токен vk1.a...."
                    style={{ width: '100%', boxSizing: 'border-box', resize: 'vertical', fontFamily: 'monospace', fontSize: 12 }}
                  />
                  {parsedPreview && (
                    <div
                      data-testid="vkturn-oauth-diagnostic"
                      style={{
                        fontSize: 12.5,
                        padding: '6px 10px',
                        borderRadius: 6,
                        background: parsedPreview.ok ? 'rgba(34,197,94,0.12)' : 'rgba(239,68,68,0.12)',
                        color: parsedPreview.ok ? '#4ade80' : '#fca5a5',
                      }}
                    >
                      {parsedPreview.ok
                        ? `✓ Токен распознан${parsedPreview.userId ? ` (VK ID ${parsedPreview.userId})` : ''}`
                        : `⚠️ ${parsedPreview.error}`}
                    </div>
                  )}
                  <div>
                    <button
                      type="submit"
                      className="btn btn-primary"
                      disabled={submittingAuth || !authInput.trim() || (parsedPreview !== null && !parsedPreview.ok)}
                    >
                      {submittingAuth ? 'Сохраняю…' : 'Сохранить токен VK'}
                    </button>
                  </div>
                </form>
              </div>

              {qrDataUrl && (
                <div
                  data-testid="vkturn-oauth-qr"
                  style={{
                    padding: 10,
                    borderRadius: 10,
                    background: '#ffffff',
                    border: '1px solid var(--border)',
                    display: 'flex',
                    flexDirection: 'column',
                    alignItems: 'center',
                    gap: 6,
                    flexShrink: 0,
                  }}
                >
                  <img src={qrDataUrl} alt="QR-код авторизации VK" width={156} height={156} style={{ display: 'block' }} />
                  <span style={{ fontSize: 11, color: '#334155', fontWeight: 600 }}>Вход с телефона</span>
                </div>
              )}
            </div>

            <div
              style={{
                marginTop: 12,
                padding: '8px 12px',
                borderRadius: 8,
                background: 'rgba(245, 158, 11, 0.08)',
                border: '1px solid rgba(245, 158, 11, 0.25)',
                fontSize: 12,
                color: 'var(--text-secondary)',
                lineHeight: 1.5,
              }}
            >
              🛡️ <strong>Памятка по безопасности аккаунта VK:</strong> после отключения анонимных звонков (<code>error_code=960</code>)
              рабочим остаётся режим <strong>«Авто ВК»</strong> на <strong>прогретом</strong> аккаунте (не используйте свежие новореги — высокий риск
              пермабана). Оптимальный профиль 24/7 для роутера — <strong>10–20 потоков</strong>, не используйте один токен на нескольких устройствах.
            </div>
          </>
        )}
      </div>
      )}

      {/* Блок 2: Режимы авторизации и хешей */}
      <div className="card" style={{ padding: 16, display: 'flex', flexDirection: 'column', gap: 14 }}>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(260px, 1fr))', gap: 14 }}>
          <div>
            <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginBottom: 6 }}>
              <strong style={{ fontSize: 13.5 }}>Режим авторизации ядра</strong>
              <HelpTip text="«VK Teams (без аккаунта)» (vk_teams) — гостевое подключение без аккаунта ВК, ссылок и капчи. «Авто ВК» (auto_js) — встроенная авторизация и ротация звонков ядра focsq. «Звонки» (vkcalls) — классическое подключение по звонкам. «Legacy» (legacy) — старый режим совместимости." />
            </div>
            <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
              {[
                { id: 'vk_teams', label: 'VK Teams (без аккаунта)' },
                { id: 'auto_js', label: 'Авто ВК (рекомендуется)' },
                { id: 'vkcalls', label: 'Звонки' },
                { id: 'legacy', label: 'Legacy (старый)' },
              ].map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  disabled={savingMode}
                  className={currentAuthMode === opt.id ? 'btn btn-primary' : 'btn btn-secondary'}
                  style={{ fontSize: 12.5, padding: '5px 12px', whiteSpace: 'nowrap' }}
                  onClick={() => requestModeChange({ vk_auth_mode: opt.id })}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>

          {!isVkTeams && (
          <div>
            <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginBottom: 6 }}>
              <strong style={{ fontSize: 13.5 }}>Источник хешей звонков</strong>
              <HelpTip text="«Авто ВК» — ядро само управляет звонками. «Авто API» — панель создаёт звонки через VK API с таймингами 80/202 мс. «Ручной» — ваши ссылки vk.com/call/join/..." />
            </div>
            <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
              {[
                { id: 'auto_js', label: 'Авто ВК (рекомендуется)' },
                { id: 'auto_api', label: 'Авто API' },
                { id: 'manual', label: 'Ручной' },
              ].map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  disabled={savingMode}
                  className={currentHashMode === opt.id ? 'btn btn-primary' : 'btn btn-secondary'}
                  style={{ fontSize: 12.5, padding: '5px 12px', whiteSpace: 'nowrap' }}
                  onClick={() => requestModeChange({ vk_hash_mode: opt.id })}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>
          )}
        </div>

        {isVkTeams && (
          <div
            style={{
              padding: '10px 12px',
              borderRadius: 8,
              background: 'rgba(34, 197, 94, 0.1)',
              border: '1px solid rgba(34, 197, 94, 0.35)',
              fontSize: 12.5,
              color: 'var(--text-primary)',
            }}
          >
            Гостевой режим <strong>VK Teams</strong> активен: аккаунт ВКонтакте, OAuth-токен, ручные ссылки на звонки и капча не требуются.
            Достаточно указать адрес сервера, пароль и параметры потоков/транспорта во вкладках «Профили» и «Настройки ядра».
          </div>
        )}

        {/* Ручные ссылки при manual */}
        {!isVkTeams && currentHashMode === 'manual' && (
          <div style={{ paddingTop: 12, borderTop: '1px solid var(--border)', display: 'flex', flexDirection: 'column', gap: 8 }}>
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: 8 }}>
              <strong style={{ fontSize: 13.5 }}>
                Ручные ссылки на звонки VK ({status.links_count} / {status.max_links})
              </strong>
              <button
                type="button"
                className="btn btn-secondary"
                disabled={checkingLinks || status.links_count === 0}
                onClick={handleCheckLinks}
                style={{ fontSize: 12, padding: '4px 10px' }}
              >
                {checkingLinks ? 'Проверяю…' : 'Проверить ссылки'}
              </button>
            </div>
            {linkCheckSummary && (
              <div style={{ fontSize: 12.5, color: 'var(--text-secondary)' }}>{linkCheckSummary}</div>
            )}
            <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
              <input
                type="text"
                className="input"
                value={newLink}
                onChange={(e) => setNewLink(e.target.value)}
                placeholder="https://vk.com/call/join/..."
                style={{ flex: 1, minWidth: 220, boxSizing: 'border-box' }}
              />
              <button
                type="button"
                className="btn btn-primary"
                disabled={savingLink || !newLink.trim()}
                onClick={() => handleAddLink(true)}
                style={{ fontSize: 12.5, whiteSpace: 'nowrap' }}
              >
                Сделать основной
              </button>
              <button
                type="button"
                className="btn btn-secondary"
                disabled={savingLink || !newLink.trim()}
                onClick={() => handleAddLink(false)}
                style={{ fontSize: 12.5, whiteSpace: 'nowrap' }}
              >
                Добавить запасную
              </button>
            </div>
            {status.links.length > 0 && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                {status.links.map((lnk, idx) => (
                  <div
                    key={`${lnk}-${idx}`}
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                      gap: 8,
                      padding: '6px 10px',
                      borderRadius: 6,
                      background: 'rgba(255,255,255,0.03)',
                      fontSize: 12.5,
                    }}
                  >
                    <span>
                      {idx === 0 ? '★ ' : `${idx + 1}. `}
                      <code>{lnk}</code>
                    </span>
                    <button
                      type="button"
                      className="btn btn-danger"
                      style={{ fontSize: 11.5, padding: '2px 8px' }}
                      disabled={savingLink}
                      onClick={() => handleRemoveLink(idx)}
                    >
                      Удалить
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        {/* device_id */}
        <div
          style={{
            paddingTop: 12,
            borderTop: '1px solid var(--border)',
            display: 'flex',
            flexWrap: 'wrap',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 10,
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
            <span style={{ fontSize: 13, color: 'var(--text-secondary)' }}>ID устройства (device_id):</span>
            <code style={{ fontSize: 12 }}>{status.device_id || '—'}</code>
            <HelpTip text="Постоянный UUID v4 для VK. Сохраняется между перезапусками, чтобы VK не считал каждый рестарт входом с нового устройства." />
          </div>
          <button
            type="button"
            className="btn btn-secondary"
            disabled={resettingDeviceId}
            onClick={handleResetDeviceId}
            style={{ fontSize: 12, padding: '4px 10px', whiteSpace: 'nowrap' }}
          >
            {resettingDeviceId ? 'Обновляю…' : 'Сбросить device_id'}
          </button>
        </div>
      </div>

      <BanDisclaimerModal
        open={disclaimerOpen}
        busy={savingMode}
        onCancel={() => {
          setDisclaimerOpen(false)
          setPendingModeChange(null)
        }}
        onAccept={() =>
          applyModePatch({
            ...(pendingModeChange || { vk_auth_mode: 'auto_js', vk_hash_mode: 'auto_js' }),
            ban_disclaimer_accepted: true,
          })
        }
      />
    </div>
  )
}
