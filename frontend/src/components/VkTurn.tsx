import { useState, useEffect, useRef, useCallback } from 'react'
import { HelpTip } from './ui/HelpTip'
import {
  apiPost,
  getVkTurnStatus,
  getVkTurnLogs,
  saveVkTurnConfig,
  vkTurnAction,
  saveVkTurnAuth,
  logoutVkTurnAuth,
  decryptCsqttProfile,
} from '../api'
import type { VkTurnStatus, VkTurnPhase } from '../types'
import { parseCsqttLink } from '../utils/csqttLink'
import {
  type VkTurnAuthMode,
  type VkTurnProps,
  VK_APP_ID,
  VK_OAUTH_SCOPE,
  VK_REDIRECT_URI,
  VK_AUTH_URL,
  DEFAULT_CSQTT_PORT,
  MAX_LINKS_FALLBACK,
  DEFAULT_STREAMS,
  vkTurnTiming,
  badgeStyle,
  parseVkRedirectFragment,
  hostFromPeer,
  portFromPeer,
  formatTraffic,
  installProgressText,
  waitForCoreInstall,
  errMessage,
  resolveEffectiveAuthMode,
} from './vkturn/vkturnHelpers'
import { VkTurnSetupWizard } from './vkturn/VkTurnSetupWizard'
import { VkTurnDetailsSection } from './vkturn/VkTurnDetailsSection'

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
export default function VkTurn({ notify }: VkTurnProps) {
  const [status, setStatus] = useState<VkTurnStatus | null>(null)
  const [loading, setLoading] = useState(true)
  const [statusUnavailable, setStatusUnavailable] = useState(false)
  const [actionPending, setActionPending] = useState(false)
  const [logs, setLogs] = useState<string[]>([])
  const [loadingLogs, setLoadingLogs] = useState(false)
  const [accordionOpen, setAccordionOpen] = useState(false)
  const [testResult, setTestResult] = useState<{ delay: number | null; at: Date } | null>(null)
  const [testingPing, setTestingPing] = useState(false)
  const testTicket = useRef(0)

  // Мастер настройки (строковый ввод порта сохраняет свободный Backspace)
  const [peerHost, setPeerHost] = useState('')
  const [portInput, setPortInput] = useState<string>(String(DEFAULT_CSQTT_PORT))
  const [password, setPassword] = useState('')
  const [callLinks, setCallLinks] = useState<string[]>([''])
  const [sourceMode, setSourceMode] = useState<VkTurnAuthMode | null>(null)
  const [profileToken, setProfileToken] = useState<string | null>(null)
  const [profilePower, setProfilePower] = useState<number | null>(null)
  const wizardTouchedRef = useRef(false)

  // Карточка мониторинга: редактирование адреса сервера, ссылки, пароля и потоков
  const [newLinkInput, setNewLinkInput] = useState('')
  const [updatingLink, setUpdatingLink] = useState(false)
  const [newPassword, setNewPassword] = useState('')
  const [updatingPassword, setUpdatingPassword] = useState(false)
  const [editPeerInput, setEditPeerInput] = useState('')
  const [updatingPeer, setUpdatingPeer] = useState(false)
  const peerEditedRef = useRef(false)
  const [manualSwitchPending, setManualSwitchPending] = useState(false)

  const [draftStreamsInput, setDraftStreamsInput] = useState<string | null>(null)
  const [streamsUpdating, setStreamsUpdating] = useState(false)
  const [transportUpdating, setTransportUpdating] = useState(false)

  // Расширенные настройки csqtt (AUD-04)
  const [checkingLinks, setCheckingLinks] = useState(false)
  const [linkCheckResult, setLinkCheckResult] = useState<string | null>(null)
  const [advancedOpen, setAdvancedOpen] = useState(false)
  const [savingAdvanced, setSavingAdvanced] = useState(false)
  const [vkAuthMode, setVkAuthMode] = useState('vkcalls')
  const [vkHashMode, setVkHashMode] = useState('auto')
  const [srtpMode, setSrtpMode] = useState('auto')
  const [obfsMode, setObfsMode] = useState('audio')
  const [fingerprint, setFingerprint] = useState('chrome')
  const [turnSubnet, setTurnSubnet] = useState('')
  const [customTurnIps, setCustomTurnIps] = useState('')
  const [clientIdsInput, setClientIdsInput] = useState('')
  const [goobyEnabled, setGoobyEnabled] = useState(false)
  const [goobyStrategy, setGoobyStrategy] = useState('current')
  const [vkJsBootstrap, setVkJsBootstrap] = useState('')
  const [vkJsBootstrapDirty, setVkJsBootstrapDirty] = useState(false)
  const advancedDirtyRef = useRef(false)

  // VK OAuth модальное окно
  const [authModalOpen, setAuthModalOpen] = useState(false)
  const [vkRiskModalOpen, setVkRiskModalOpen] = useState(false)
  const [oauthSelectedNoToken, setOauthSelectedNoToken] = useState(false)
  const [manualTokenInput, setManualTokenInput] = useState('')
  const [authSubmitting, setAuthSubmitting] = useState(false)

  const pollingRef = useRef<boolean>(false)
  const importTicket = useRef(0)

  useEffect(() => () => { importTicket.current += 1 }, [])

  useEffect(() => {
    testTicket.current += 1
    setTestResult(null)
  }, [status?.peer, status?.pid, status?.restarts, status?.enabled, status?.tunnel_ready])

  // Синхронизация редактируемого адреса сервера и полей мастера при возврате из сохранённого состояния
  useEffect(() => {
    if (!status) return
    if (status.peer && !peerEditedRef.current) {
      setEditPeerInput(status.peer)
    }
    if (!wizardTouchedRef.current) {
      if (status.peer && !peerHost) {
        setPeerHost(hostFromPeer(status.peer))
        setPortInput(portFromPeer(status.peer))
      }
      if (status.links && status.links.length > 0 && callLinks.length === 1 && callLinks[0] === '') {
        const unmaskedLinks = status.links.filter((l) => l && !l.includes('…') && !l.includes('***'))
        if (unmaskedLinks.length > 0) {
          setCallLinks(unmaskedLinks)
        }
      }
    }
    if (!advancedDirtyRef.current) {
      setVkAuthMode(status.vk_auth_mode || 'vkcalls')
      setVkHashMode(status.vk_hash_mode || 'auto')
      setSrtpMode(status.srtp_mode || 'auto')
      setObfsMode(status.obfs_mode || 'audio')
      setFingerprint(status.fingerprint || 'chrome')
      setTurnSubnet(status.turn_subnet || '')
      setCustomTurnIps(
        typeof status.custom_turn_ips === 'string'
          ? status.custom_turn_ips
          : Array.isArray(status.custom_turn_ips)
            ? (status.custom_turn_ips as unknown as string[]).join(', ')
            : '',
      )
      setClientIdsInput(Array.isArray(status.client_ids) ? status.client_ids.join(', ') : '')
      setGoobyEnabled(Boolean(status.gooby_enabled))
      setGoobyStrategy(status.gooby_strategy || 'current')
    }
    if (status.auth_mode === 'manual' && manualSwitchPending) {
      setManualSwitchPending(false)
    }
  }, [status, peerHost, callLinks, manualSwitchPending])

  const selectedSource: VkTurnAuthMode =
    sourceMode ??
    (status?.auth_mode === 'profile_token' && status.has_profile_token
      ? 'profile_token'
      : status?.auth_mode === 'manual' && (status?.links_count ?? 0) > 0
        ? 'manual'
        : status?.has_token
          ? 'oauth'
          : 'manual')

  const loadStatus = useCallback(async (isInitial = false) => {
    if (document.hidden && !isInitial) return
    if (pollingRef.current) return
    pollingRef.current = true
    try {
      const data = await getVkTurnStatus()
      setStatus(data)
      setStatusUnavailable(false)
    } catch {
      setStatusUnavailable(true)
    } finally {
      pollingRef.current = false
      if (isInitial) setLoading(false)
    }
  }, [])

  useEffect(() => {
    loadStatus(true)
    const interval = setInterval(() => {
      loadStatus(false)
    }, 3000)
    return () => clearInterval(interval)
  }, [loadStatus])

  const fetchLogs = async () => {
    setLoadingLogs(true)
    try {
      const res = await getVkTurnLogs()
      setLogs(res.lines || [])
    } catch (err: unknown) {
      notify(errMessage(err, 'Не удалось загрузить логи VK-туннеля'), true)
    } finally {
      setLoadingLogs(false)
    }
  }

  const maxLinks = status?.max_links || MAX_LINKS_FALLBACK

  const installCore = async () => {
    await vkTurnAction('install_core')
    await waitForCoreInstall(getVkTurnStatus, setStatus, vkTurnTiming.installPollMs)
  }

  const handleCallLinkChange = (index: number, val: string) => {
    wizardTouchedRef.current = true
    setCallLinks((prev) => {
      const copy = [...prev]
      copy[index] = val
      return copy
    })
  }

  // Мастер: «Включить»
  const handleWizardEnable = async () => {
    const host = peerHost.trim()
    if (!host) {
      notify('Укажите адрес сервера VPS (IP или домен)', true)
      return
    }
    const rawPort = portInput.trim()
    const portNum = rawPort === '' ? DEFAULT_CSQTT_PORT : Number(rawPort)
    if (!Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
      notify('Порт сервера csqtt должен быть от 1 до 65535', true)
      return
    }
    const hasSavedPassword = Boolean(status?.has_password)
    if (!password.trim() && !hasSavedPassword) {
      notify('Укажите пароль подключения к серверу csqtt', true)
      return
    }
    const links = callLinks.map((l) => l.trim()).filter(Boolean)
    if (
      (selectedSource === 'manual' && links.length === 0) ||
      (selectedSource === 'oauth' && !status?.has_token) ||
      (selectedSource === 'profile_token' && !(profileToken || (profileToken === null && status?.has_profile_token)))
    ) {
      notify('Укажите хотя бы одну ссылку на звонок или выполните вход через VK ID', true)
      return
    }

    setActionPending(true)
    try {
      if (status && (!status.installed || status.core_update_required)) {
        notify(
          status.installed
            ? 'Обновляю компонент VK-туннеля перед запуском…'
            : 'Скачиваю компонент VK-туннеля (около 11 МБ) — на медленном интернете это займёт несколько минут…',
        )
        await installCore()
      }

      notify('Сохранение конфигурации и запуск...')
      const peer = host.includes(':') ? `[${host}]:${portNum}` : `${host}:${portNum}`
      await saveVkTurnConfig({
        enabled: true,
        peer,
        ...(password.trim() ? { password: password.trim() } : {}),
        links: selectedSource === 'manual' ? links : [],
        auth_mode: selectedSource,
        ...(profileToken !== null ? { profile_token: profileToken } : {}),
        ...(profilePower !== null ? { streams: profilePower } : {}),
      })
      setPassword('')
      wizardTouchedRef.current = false
      notify('VK-туннель настроен. Соединение устанавливается автоматически.')
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Ошибка настройки VK-туннеля'), true)
    } finally {
      setActionPending(false)
    }
  }

  const resolveCsqttInput = async (raw: string) => {
    const trimmed = raw.trim()
    let parsed = parseCsqttLink(trimmed)
    if (!parsed && /^csqtt:\/\/[a-z0-9_+/=-]{40,}$/i.test(trimmed)) {
      const result = await decryptCsqttProfile(trimmed)
      parsed = parseCsqttLink(result.link)
    }
    return parsed
  }

  const importProfile = async (raw: string): Promise<boolean> => {
    const ticket = ++importTicket.current
    const trimmed = raw.trim()
    let parsed = parseCsqttLink(trimmed)
    if (!parsed && /^csqtt:\/\/[a-z0-9_+/=-]{40,}$/i.test(trimmed)) {
      try {
        const result = await decryptCsqttProfile(trimmed)
        parsed = parseCsqttLink(result.link)
      } catch {
        if (ticket === importTicket.current) notify('Не удалось прочитать профиль CSQTTR', true)
        return false
      }
    }
    if (ticket !== importTicket.current || !parsed) return false
    if (parsed.host.includes(':')) {
      notify('Адреса IPv6 в профилях пока не поддерживаются; нужен IPv4 или домен', true)
      return false
    }
    wizardTouchedRef.current = true
    setPeerHost(parsed.host)
    setPortInput(String(parsed.port))
    setPassword(parsed.password)
    setCallLinks(parsed.hashes?.map((h) => `https://vk.com/call/join/${h}`) || [''])
    setProfileToken(parsed.token || '')
    setProfilePower(parsed.power ?? null)
    setSourceMode(
      parsed.token ? 'profile_token' : parsed.hashes?.length ? 'manual' : (status?.has_token ? 'oauth' : 'manual'),
    )
    notify('Настройки сервера, порт и пароль успешно извлечены из ссылки csqtt://')
    return true
  }

  const handleHostChange = (val: string) => {
    wizardTouchedRef.current = true
    setPeerHost(val)
    void importProfile(val)
  }

  const handleImportFromClipboard = async () => {
    try {
      const text = await navigator.clipboard.readText()
      if (!await importProfile(text)) {
        notify('В буфере обмена нет ссылки csqtt:// (ожидается csqtt://connect?v=2... или csqtt://password@host:port)', true)
      }
    } catch {
      notify('Не удалось прочитать буфер обмена. Вставьте ссылку вручную в поле адреса', true)
    }
  }

  // Запуск OAuth авторизации VK в popup
  const handleStartVkOAuth = () => {
    const width = 640
    const height = 660
    const left = Math.max(0, Math.floor(window.screenX + (window.outerWidth - width) / 2))
    const top = Math.max(0, Math.floor(window.screenY + (window.outerHeight - height) / 2))
    const popup = window.open(
      VK_AUTH_URL,
      'vk_oauth_popup',
      `width=${width},height=${height},left=${left},top=${top},status=no,toolbar=no,menubar=no,noopener,noreferrer`,
    )

    setAuthModalOpen(true)

    if (!popup) {
      notify('Всплывающее окно заблокировано браузером. Вставьте адрес авторизации вручную', true)
    }
  }

  const handlePasteFromClipboard = async () => {
    try {
      const text = await navigator.clipboard.readText()
      const trimmed = text.trim()
      if (!trimmed) {
        notify('Буфер обмена пуст — скопируйте адрес из адресной строки окна VK', true)
        return
      }
      await handleSaveAuthString(trimmed)
    } catch {
      notify('Нажмите сочетание Ctrl+V в поле ввода ниже, чтобы вставить адрес', true)
    }
  }

  const hasActiveAuthSource =
    status?.auth_mode === 'oauth'
      ? Boolean(status?.has_token)
      : status?.auth_mode === 'profile_token'
        ? Boolean(status?.has_profile_token)
        : (status?.links_count ?? 0) > 0
  const isConfigured = Boolean(
    status?.peer &&
      status?.has_password &&
      (hasActiveAuthSource || status?.auth_mode === 'oauth' || (status?.links_count ?? 0) > 0),
  )

  const handleSaveAuthString = async (str: string) => {
    const trimmed = str.trim()
    if (!trimmed) {
      notify('Введите ссылку авторизации или access_token', true)
      return
    }
    setAuthSubmitting(true)
    try {
      const parsed = parseVkRedirectFragment(trimmed)
      const token = parsed?.token || trimmed
      const res = await saveVkTurnAuth({
        token,
        user_id: parsed?.userId,
        url: trimmed,
        ...(!isConfigured ? { auth_mode: 'oauth' } : {}),
      })
      if (res.success) {
        notify(res.message || `✓ Учетная запись ${res.user_name || ''} успешно подключена!`)
        setAuthModalOpen(false)
        setManualTokenInput('')
        setSourceMode('oauth')
        await loadStatus(true)
      } else {
        notify('Ошибка сохранения данных авторизации VK', true)
      }
    } catch (err: unknown) {
      notify(errMessage(err, 'Ошибка авторизации VK'), true)
    } finally {
      setAuthSubmitting(false)
    }
  }

  const handleLogoutVk = async () => {
    if (!window.confirm('Вы действительно хотите выйти из учетной записи VK?')) return
    setActionPending(true)
    try {
      const res = await logoutVkTurnAuth()
      if (res.success) {
        notify('Вы вышли из учетной записи VK')
        await loadStatus(true)
      }
    } catch (err: unknown) {
      notify(errMessage(err, 'Ошибка выхода из учетной записи VK'), true)
    } finally {
      setActionPending(false)
    }
  }

  const handleToggleEnabled = async (checked: boolean) => {
    setActionPending(true)
    try {
      await saveVkTurnConfig({ enabled: checked })
      notify(checked ? 'VK-туннель включен' : 'VK-туннель выключен')
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Ошибка переключения туннеля'), true)
    } finally {
      setActionPending(false)
    }
  }

  const confirmOAuthRiskAndProceed = async () => {
    setVkRiskModalOpen(false)
    if (!status?.has_token) {
      setManualSwitchPending(false)
      setOauthSelectedNoToken(true)
      notify('Вход в аккаунт VK не выполнен — войдите через VK ID или перейдите на ручные ссылки', true)
      handleStartVkOAuth()
      return
    }
    setOauthSelectedNoToken(false)
    setActionPending(true)
    try {
      await saveVkTurnConfig({ auth_mode: 'oauth' })
      setManualSwitchPending(false)
      notify('Источник звонков переключён: Мой аккаунт VK')
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Не удалось переключить источник звонков'), true)
    } finally {
      setActionPending(false)
    }
  }

  const handleSwitchAuthMode = async (mode: VkTurnAuthMode) => {
    if (mode === 'oauth') {
      setVkRiskModalOpen(true)
      return
    }
    setOauthSelectedNoToken(false)
    if (mode === 'manual' && (status?.links_count ?? 0) === 0) {
      setManualSwitchPending(true)
      setAccordionOpen(true)
      notify('Добавьте ссылку на звонок ВКонтакте для переключения на ручной режим', true)
      return
    }
    setActionPending(true)
    try {
      await saveVkTurnConfig({ auth_mode: mode })
      setManualSwitchPending(false)
      const label =
        mode === 'profile_token' ? 'Токен профиля' : 'Ручные ссылки'
      notify(`Источник звонков переключён: ${label}`)
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Не удалось переключить источник звонков'), true)
    } finally {
      setActionPending(false)
    }
  }

  const handleTest = async () => {
    const ticket = ++testTicket.current
    setTestResult(null)
    setTestingPing(true)
    try {
      const res = await vkTurnAction('test')
      if (ticket !== testTicket.current) return
      if (typeof res.delay_ms === 'number' && res.delay_ms > 0) {
        setTestResult({ delay: res.delay_ms, at: new Date() })
        notify(`Проверка связи: задержка ${res.delay_ms} мс`)
      } else {
        setTestResult({ delay: null, at: new Date() })
        notify('Не удалось измерить задержку туннеля', true)
      }
    } catch (err: unknown) {
      if (ticket === testTicket.current) {
        setTestResult({ delay: null, at: new Date() })
        notify(errMessage(err, 'Ошибка проверки туннеля'), true)
      }
    } finally {
      setTestingPing(false)
    }
  }

  const handleRestart = async () => {
    testTicket.current += 1
    setTestResult(null)
    setActionPending(true)
    try {
      await vkTurnAction('restart')
      notify('VK-туннель перезапущен')
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Ошибка перезапуска туннеля'), true)
    } finally {
      setActionPending(false)
    }
  }

  const handleResetServer = async () => {
    if (!window.confirm('Сбросить текущий сервер csqtt и настройки туннеля? Вы вернетесь в мастер настройки для ввода нового сервера.')) {
      return
    }
    testTicket.current += 1
    setTestResult(null)
    setActionPending(true)
    try {
      await vkTurnAction('reset')
      wizardTouchedRef.current = false
      peerEditedRef.current = false
      setPeerHost('')
      setPortInput(String(DEFAULT_CSQTT_PORT))
      setPassword('')
      setCallLinks([''])
      setSourceMode(null)
      setProfileToken(null)
      setProfilePower(null)
      setLogs([])
      setNewPassword('')
      setNewLinkInput('')
      setEditPeerInput('')
      setManualSwitchPending(false)
      notify('Настройки сервера csqtt сброшены. Вы можете указать новый сервер.')
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Ошибка сброса настроек туннеля'), true)
    } finally {
      setActionPending(false)
    }
  }

  const handleInstallCore = async () => {
    setActionPending(true)
    try {
      notify('Скачиваю компонент VK-туннеля (около 11 МБ) — на медленном интернете это займёт несколько минут…')
      await installCore()
      notify('Компонент успешно установлен')
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Ошибка установки компонента'), true)
    } finally {
      setActionPending(false)
    }
  }

  const handleUpdateCallLink = async (asBackup = false) => {
    const trimmed = newLinkInput.trim()
    if (!trimmed) {
      notify('Введите новую ссылку на звонок', true)
      return
    }
    setUpdatingLink(true)
    try {
      await saveVkTurnConfig(
        asBackup
          ? { append_link: trimmed, auth_mode: 'manual' }
          : { primary_link: trimmed, auth_mode: 'manual' },
      )
      notify(asBackup ? 'Запасная ссылка добавлена' : 'Ссылка на звонок обновлена')
      setNewLinkInput('')
      setManualSwitchPending(false)
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Ошибка обновления ссылки'), true)
    } finally {
      setUpdatingLink(false)
    }
  }

  const handleRemoveLink = async (index: number) => {
    setUpdatingLink(true)
    try {
      await saveVkTurnConfig({ remove_link_index: index })
      notify('Ссылка на звонок удалена')
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Не удалось удалить ссылку'), true)
    } finally {
      setUpdatingLink(false)
    }
  }

  const handleUpdatePassword = async () => {
    const trimmed = newPassword.trim()
    if (!trimmed) {
      notify('Введите новый пароль подключения', true)
      return
    }
    setUpdatingPassword(true)
    try {
      await saveVkTurnConfig({ password: trimmed })
      notify('Пароль подключения обновлён, переподключаюсь')
      setNewPassword('')
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Ошибка обновления пароля'), true)
    } finally {
      setUpdatingPassword(false)
    }
  }

  const handleUpdatePeer = async () => {
    const trimmed = editPeerInput.trim()
    if (!trimmed) {
      notify('Укажите адрес сервера (host:port или ссылку csqtt://)', true)
      return
    }
    setUpdatingPeer(true)
    try {
      if (trimmed.toLowerCase().startsWith('csqtt://')) {
        const parsed = await resolveCsqttInput(trimmed)
        if (!parsed) {
          notify('Не удалось разобрать ссылку csqtt://', true)
          return
        }
        const nextPeer = parsed.host.includes(':') ? `[${parsed.host}]:${parsed.port}` : `${parsed.host}:${parsed.port}`
        await saveVkTurnConfig({
          peer: nextPeer,
          ...(parsed.password ? { password: parsed.password } : {}),
          ...(parsed.hashes?.length
            ? {
                links: parsed.hashes.map((h) => `https://vk.com/call/join/${h}`),
                ...(!parsed.token ? { auth_mode: 'manual' } : {}),
              }
            : {}),
          ...(parsed.token ? { profile_token: parsed.token, auth_mode: 'profile_token' } : {}),
          ...(parsed.power ? { streams: parsed.power } : {}),
        })
        setEditPeerInput(nextPeer)
        peerEditedRef.current = false
        notify('Адрес и параметры профиля csqtt:// обновлены')
      } else {
        const normalizedPeer = trimmed.includes(':') ? trimmed : `${trimmed}:${DEFAULT_CSQTT_PORT}`
        await saveVkTurnConfig({ peer: normalizedPeer })
        setEditPeerInput(normalizedPeer)
        peerEditedRef.current = false
        notify('Адрес сервера csqtt обновлён, переподключаюсь')
      }
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Ошибка обновления адреса сервера'), true)
    } finally {
      setUpdatingPeer(false)
    }
  }

  const handleSaveStreams = async () => {
    const candidate =
      draftStreamsInput !== null && /^\d+$/.test(draftStreamsInput.trim())
        ? Number(draftStreamsInput.trim())
        : (status?.target_streams ?? DEFAULT_STREAMS)
    if (!Number.isInteger(candidate) || candidate < 3 || candidate > 100) {
      notify('Число потоков должно быть от 3 до 100', true)
      return
    }
    setStreamsUpdating(true)
    try {
      await saveVkTurnConfig({ streams: candidate })
      notify(`Число потоков изменено на ${candidate}; туннель переподключается`)
      setDraftStreamsInput(null)
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Не удалось изменить число потоков'), true)
      await loadStatus(true)
    } finally {
      setStreamsUpdating(false)
    }
  }

  const handleSaveTurnTransport = async (mode: 'auto' | 'udp' | 'tcp') => {
    setTransportUpdating(true)
    try {
      await saveVkTurnConfig({ turn_transport: mode })
      const label = mode === 'auto' ? 'Авто (UDP → TCP)' : mode.toUpperCase()
      notify(`Транспорт TURN переключён на ${label}; туннель переподключается`)
      await loadStatus(true)
    } catch (err: unknown) {
      notify(errMessage(err, 'Не удалось изменить транспорт TURN'), true)
      await loadStatus(true)
    } finally {
      setTransportUpdating(false)
    }
  }

  if (loading && !status) {
    return (
      <div className="vk-section" style={{ padding: 40, textAlign: 'center' }}>
        <div className="spinner" style={{ margin: '0 auto 16px' }} />
        <div className="muted">Загрузка модуля VK-туннель…</div>
      </div>
    )
  }

  if (statusUnavailable || !status) {
    return (
      <section className="vk-section" role="alert">
        <h2>Не удалось получить состояние VK-туннеля</h2>
        <p className="muted">Состояние туннеля сейчас неизвестно. Повторите попытку после восстановления связи.</p>
        <button type="button" className="btn" onClick={() => void loadStatus(true)}>Повторить</button>
      </section>
    )
  }

  const installing = Boolean(status?.install?.running)
  const effectiveAuthMode = resolveEffectiveAuthMode(status)

  const renderPhaseBadge = (phase: VkTurnPhase = 'disabled', connected = 0) => {
    switch (phase) {
      case 'connected':
        if (!status?.tunnel_ready || connected === 0) {
          return <span className="badge badge-warning" data-testid="status-badge" style={badgeStyle}>🟡 Подключаю туннель…</span>
        }
        return (
          <span className="badge badge-success" data-testid="status-badge" style={badgeStyle}>
            🟢 Подключён · соединений: {connected}
          </span>
        )
      case 'starting':
      case 'connecting':
      case 'authorizing':
        return (
          <span className="badge badge-warning" data-testid="status-badge" style={badgeStyle}>
            🟡 Подключаюсь…
          </span>
        )
      case 'stopping':
        return (
          <span className="badge badge-neutral" data-testid="status-badge" style={badgeStyle}>
            ⏳ Останавливается…
          </span>
        )
      case 'solving_captcha':
        return (
          <span className="badge badge-warning" data-testid="status-badge" style={badgeStyle}>
            🟡 ВК проверяет, что мы не робот…
          </span>
        )
      case 'captcha_required':
        return (
          <span className="badge badge-danger" data-testid="status-badge" style={badgeStyle}>
            🔴 ВК запросил капчу, повторю через 10 минут
          </span>
        )
      case 'link_invalid':
        return (
          <span className="badge badge-danger" data-testid="status-badge" style={badgeStyle}>
            🔴 Ссылка на звонок не работает
          </span>
        )
      case 'auth_failed':
        return (
          <span className="badge badge-danger" data-testid="status-badge" style={badgeStyle}>
            {status?.error_source === 'vk' ? '🔴 Ошибка авторизации VK' : '🔴 Сервер отклонил пароль'}
          </span>
        )
      case 'server_unreachable':
        return (
          <span className="badge badge-danger" data-testid="status-badge" style={badgeStyle}>
            🔴 Сервер на VPS не отвечает
          </span>
        )
      case 'degraded':
      case 'reconnecting':
      case 'backoff':
        return (
          <span className="badge badge-warning" data-testid="status-badge" style={badgeStyle}>
            🟡 Переподключаюсь
          </span>
        )
      case 'not_installed':
        return (
          <span className="badge badge-neutral" data-testid="status-badge" style={badgeStyle}>
            Компонент не установлен
          </span>
        )
      case 'crashed':
        return (
          <span className="badge badge-danger" data-testid="status-badge" style={badgeStyle}>
            🔴 Сбой процесса
          </span>
        )
      case 'disabled':
      default:
        return (
          <span className="badge badge-neutral" data-testid="status-badge" style={badgeStyle}>
            Отключен
          </span>
        )
    }
  }

  const renderVkAccountCard = () => {
    const isAuthorized = Boolean(status?.has_token || status?.vk_user_id)
    const isProfileTokenActive = effectiveAuthMode === 'profile_token' && Boolean(status?.has_profile_token)

    return (
      <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
        {isProfileTokenActive && (
          <div
            className="vk-subcard vk-profile-token-card"
            data-testid="vk-profile-token-card"
            style={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              flexWrap: 'wrap',
              gap: 10,
              borderColor: 'rgba(34, 197, 94, 0.35)',
            }}
          >
            <div>
              <div style={{ fontWeight: 600, fontSize: 14 }}>🔑 Токен из профиля csqtt:// активен</div>
              <div className="muted" style={{ fontSize: 12, marginTop: 3 }}>
                Звонки создаются автоматически по токену, встроенному в подключённый профиль сервера.
              </div>
            </div>
            <span className="badge badge-success" style={{ fontSize: 12 }}>Готов</span>
          </div>
        )}

        {isAuthorized ? (
          <div
            className="vk-subcard vk-account-card"
            data-testid="vk-account-card"
            style={{
              borderColor: 'rgba(34, 197, 94, 0.35)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              flexWrap: 'wrap',
              gap: 12,
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
              <div
                style={{
                  width: 38,
                  height: 38,
                  borderRadius: '50%',
                  background: '#0077ff',
                  color: '#fff',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  fontWeight: 700,
                  fontSize: 16,
                  flexShrink: 0,
                }}
              >
                VK
              </div>
              <div>
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
                  <span className={status?.vk_token_verified === false ? 'badge badge-warning' : 'badge badge-success'} style={{ fontSize: 12 }}>
                    {status?.vk_token_verified === false ? 'Токен сохранён · аккаунт не проверен' : '✓ Учетная запись подключена'}
                  </span>
                  <span style={{ fontWeight: 600, fontSize: 14 }}>
                    {status?.vk_user_name || 'Пользователь VK'}
                  </span>
                  {status?.vk_user_id && (
                    <span className="badge badge-neutral" style={{ fontSize: 11 }}>
                      ID: {status.vk_user_id}
                    </span>
                  )}
                </div>
                <div className="muted" style={{ fontSize: 12, marginTop: 4 }}>
                  {isConfigured && effectiveAuthMode !== 'oauth'
                    ? 'Для туннеля сейчас выбран другой источник звонков'
                    : 'Аккаунт доступен для автоматического создания звонков'}
                </div>
              </div>
            </div>
            <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
              {isConfigured && effectiveAuthMode !== 'oauth' && (
                <button
                  type="button"
                  className="btn btn-primary"
                  data-testid="use-vk-account-btn"
                  disabled={actionPending}
                  onClick={() => void handleSwitchAuthMode('oauth')}
                  style={{ fontSize: 13, padding: '6px 14px' }}
                >
                  Использовать этот аккаунт
                </button>
              )}
              <button
                type="button"
                className="btn btn-secondary"
                disabled={actionPending}
                onClick={handleLogoutVk}
                style={{ fontSize: 13, padding: '6px 14px' }}
              >
                Выйти из аккаунта
              </button>
            </div>
          </div>
        ) : (
          <div
            className="vk-auth-banner vk-auth-card"
            data-testid="vk-auth-card"
            style={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              flexWrap: 'wrap',
              gap: 12,
            }}
          >
            <div>
              <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 4 }}>
                <span style={{ fontSize: 20 }}>🔵</span>
                <h4 style={{ margin: 0, fontSize: 15, fontWeight: 700 }}>Учетная запись ВКонтакте (VK ID)</h4>
                {!isProfileTokenActive && <span className="badge badge-warning" style={{ fontSize: 11 }}>Рекомендуется</span>}
              </div>
              <div className="muted" style={{ fontSize: 13 }}>
                Войдите через VK ID: роутер будет сам создавать звонки и удерживать их без ручного копирования ссылок.
              </div>
            </div>
            <button
              type="button"
              className="btn"
              data-testid="vk-login-btn"
              onClick={handleStartVkOAuth}
              style={{
                background: '#0077ff',
                color: '#ffffff',
                border: 'none',
                fontWeight: 600,
                fontSize: 14,
                padding: '9px 18px',
                display: 'inline-flex',
                alignItems: 'center',
                gap: 8,
                boxShadow: '0 2px 8px rgba(0, 119, 255, 0.35)',
                cursor: 'pointer',
                borderRadius: 8,
              }}
            >
              <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                <path d="M15.684 0H8.316C2.992 0 0 2.992 0 8.316v7.368C0 21.008 2.992 24 8.316 24h7.368C21.008 24 24 21.008 24 15.684V8.316C24 2.992 21.008 0 15.684 0zm3.692 17.124h-1.744c-.66 0-.862-.524-2.05-1.713-1.034-1.01-1.493-1.139-1.751-1.139-.366 0-.473.108-.473.624v1.549c0 .409-.129.678-1.226.678-1.808 0-3.819-1.097-5.24-3.142-2.13-3.033-2.733-5.315-2.733-5.788 0-.258.107-.495.624-.495h1.743c.473 0 .645.215.84.731 1.01 2.948 2.71 5.53 3.42 5.53.258 0 .387-.129.387-.818v-3.185c-.086-1.463-.861-1.592-.861-2.108 0-.215.172-.43.452-.43h2.819c.387 0 .538.215.538.688v4.282c0 .388.172.538.28.538.237 0 .43-.15.861-.581 1.334-1.485 2.28-3.787 2.28-3.787.129-.258.344-.473.818-.473h1.743c.516 0 .645.28.538.688-.237 1.076-2.474 4.218-2.582 4.411-.215.344-.301.495 0 .904.215.301.925.904 1.42 1.485 1.033 1.14 1.808 2.109 2.023 2.776.215.645-.108.99-.753.99z"/>
              </svg>
              <span>Войти через ВКонтакте (VK ID)</span>
            </button>
          </div>
        )}
      </div>
    )
  }

  const renderAuthModal = () => {
    if (!authModalOpen) return null
    return (
      <div
        data-testid="auth-modal"
        style={{
          position: 'fixed',
          top: 0,
          left: 0,
          right: 0,
          bottom: 0,
          background: 'rgba(0, 0, 0, 0.72)',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'center',
          zIndex: 9999,
          padding: 16,
        }}
      >
        <div
          className="vk-section"
          style={{
            maxWidth: 580,
            width: '100%',
            padding: 24,
            borderRadius: 16,
            boxShadow: '0 8px 32px rgba(0, 0, 0, 0.45)',
          }}
        >
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 14 }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
              <span style={{ fontSize: 24 }}>🔵</span>
              <h3 style={{ margin: 0, fontSize: 17, fontWeight: 700 }}>Подключение аккаунта ВКонтакте</h3>
            </div>
            <button
              type="button"
              onClick={() => setAuthModalOpen(false)}
              style={{ background: 'none', border: 'none', fontSize: 20, color: 'var(--muted)', cursor: 'pointer' }}
            >
              ✕
            </button>
          </div>

          <div className="vk-auth-banner" style={{ marginBottom: 16, fontSize: 13, lineHeight: 1.5 }}>
            <div style={{ fontWeight: 600, marginBottom: 4, color: 'var(--accent)' }}>💡 Как завершить вход:</div>
            <div>1. В открывшемся окне авторизуйтесь и подтвердите вход.</div>
            <div>2. Страница перейдёт на белый экран <code>oauth.vk.ru/blank.html#access_token=...</code></div>
            <div>3. Скопируйте адрес из адресной строки того окна (Ctrl+L, Ctrl+C). Вставьте его в поле ниже или используйте кнопку буфера.</div>
          </div>

          <div style={{ display: 'flex', gap: 10, marginBottom: 16 }}>
            <button
              type="button"
              className="btn"
              data-testid="modal-paste-btn"
              onClick={handlePasteFromClipboard}
              style={{
                flex: 1,
                background: '#0077ff',
                color: '#fff',
                padding: '10px 18px',
                fontWeight: 600,
                fontSize: 14,
                display: 'inline-flex',
                alignItems: 'center',
                justifyContent: 'center',
                gap: 8,
                borderRadius: 8,
                border: 'none',
                cursor: 'pointer',
              }}
            >
              <span>📋</span>
              <span>Вставить из буфера и подключить</span>
            </button>
          </div>

          <div className="muted" style={{ fontSize: 12.5, marginBottom: 6 }}>
            Или вставьте скопированную ссылку / токен вручную:
          </div>

          <div style={{ display: 'flex', gap: 8, alignItems: 'center', marginBottom: 16 }}>
            <input
              type="text"
              className="input"
              autoFocus
              data-testid="modal-token-input"
              placeholder="https://oauth.vk.ru/blank.html#access_token=vk1.a...."
              value={manualTokenInput}
              onChange={(e) => setManualTokenInput(e.target.value)}
              style={{ flex: 1, fontSize: 13 }}
            />
            <button
              type="button"
              className="btn btn-primary"
              data-testid="modal-save-btn"
              disabled={authSubmitting || !manualTokenInput.trim()}
              onClick={() => handleSaveAuthString(manualTokenInput)}
              style={{ padding: '8px 16px', fontSize: 13 }}
            >
              {authSubmitting ? 'Сохранение…' : 'Подключить'}
            </button>
          </div>

          <div style={{ display: 'flex', justifyContent: 'flex-end' }}>
            <button
              type="button"
              className="btn btn-secondary"
              onClick={() => setAuthModalOpen(false)}
              style={{ fontSize: 13 }}
            >
              Закрыть
            </button>
          </div>
        </div>
      </div>
    )
  }

  const renderCoreUpdateBanner = () => (
    <div
      data-testid="vkturn-core-update-banner"
      style={{
        marginTop: 12,
        marginBottom: 12,
        padding: '10px 12px',
        borderRadius: 10,
        border: '1px solid rgba(245, 158, 11, 0.45)',
        background: 'rgba(245, 158, 11, 0.1)',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'space-between',
        gap: 12,
        flexWrap: 'wrap',
      }}
    >
      <div style={{ fontSize: 13 }}>
        <b>Требуется обновление ядра csqtt</b> для поддержки Multi-WAN и актуального туннеля.
      </div>
      <button
        type="button"
        className="btn primary sm"
        data-testid="vkturn-core-update-btn"
        disabled={actionPending || Boolean(status?.install?.running)}
        onClick={async () => {
          setActionPending(true)
          try {
            notify('Обновляю ядро csqtt...')
            await installCore()
            notify('Ядро csqtt обновлено')
          } catch (err: unknown) {
            notify(errMessage(err, 'Не удалось обновить ядро csqtt'), true)
          } finally {
            setActionPending(false)
          }
        }}
      >
        {status?.install?.running ? 'Обновляю…' : 'Обновить ядро'}
      </button>
    </div>
  )

  // ---------------------------------------------------------
  // A. Мастер (туннель ещё не настроен)
  // ---------------------------------------------------------
  if (!isConfigured) {
    return (
      <VkTurnSetupWizard
        status={status}
        selectedSource={selectedSource}
        setSourceMode={setSourceMode}
        peerHost={peerHost}
        handleHostChange={handleHostChange}
        portInput={portInput}
        setPortInput={setPortInput}
        password={password}
        setPassword={setPassword}
        wizardTouchedRef={wizardTouchedRef}
        callLinks={callLinks}
        setCallLinks={setCallLinks}
        handleCallLinkChange={handleCallLinkChange}
        handleImportFromClipboard={handleImportFromClipboard}
        handleWizardEnable={handleWizardEnable}
        actionPending={actionPending}
        installing={installing}
        maxLinks={maxLinks}
        profileToken={profileToken}
        coreUpdateBanner={status?.installed && status?.core_update_required ? renderCoreUpdateBanner() : null}
        renderVkAccountCard={renderVkAccountCard}
        renderAuthModal={renderAuthModal}
      />
    )
  }
  // ---------------------------------------------------------
  // B. Карточка мониторинга
  // ---------------------------------------------------------
  const phase = status?.phase || 'disabled'
  const isRunning = phase === 'connected' && Boolean(status?.tunnel_ready) && (status?.connected_streams ?? 0) > 0
  const waitingTunnel = Boolean(status?.enabled && !status?.tunnel_ready && phase !== 'not_installed')
  const isVkAuthFailure = status?.error_source === 'vk' && phase === 'auth_failed'
  const showPasswordFix = !isVkAuthFailure && (phase === 'auth_failed' || phase === 'server_unreachable')
  const showLastError = Boolean(
    status?.enabled && status?.last_error && !['captcha_required', 'disabled', 'not_installed'].includes(phase),
  )
  const showManualLinksSection = effectiveAuthMode === 'manual' || manualSwitchPending

  const targetStreams = status?.target_streams ?? DEFAULT_STREAMS
  const displayedStreamsStr = draftStreamsInput ?? String(targetStreams)
  const parsedDraftStreams =
    draftStreamsInput !== null && /^\d+$/.test(draftStreamsInput.trim()) ? Number(draftStreamsInput.trim()) : null
  const rangeStreams =
    parsedDraftStreams !== null ? Math.max(3, Math.min(100, parsedDraftStreams)) : targetStreams
  const canSaveStreams =
    !streamsUpdating &&
    Boolean(status?.enabled) &&
    parsedDraftStreams !== null &&
    parsedDraftStreams >= 3 &&
    parsedDraftStreams <= 100 &&
    parsedDraftStreams !== targetStreams

  return (
    <div className="vkturn-container" style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
      <section
        className={`vk-section ${isRunning ? 'vk-alert-ok' : ''}`}
        style={{ padding: '20px 24px' }}
      >
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: 14 }}>
          <div>
            <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap', marginBottom: 6 }}>
              <h2 style={{ margin: 0, fontSize: 18, fontWeight: 700 }}>VK-туннель</h2>
              <span className="muted" style={{ fontSize: 12 }}>
                Ядро csqtt {status?.core_version ? `· ${status.core_version}` : ''} {status?.pid ? `(PID: ${status.pid})` : ''}
              </span>
              {renderPhaseBadge(phase, status?.connected_streams)}
            </div>
            <div className="muted" style={{ fontSize: 13 }}>
              Звонки ВКонтакте → сервер csqtt: <b>{status?.peer || 'не указан'}</b>
              {isRunning && (
                <span data-testid="traffic-line">
                  {' '}• ↓ {formatTraffic(status?.bytes_down)} ↑ {formatTraffic(status?.bytes_up)}
                </span>
              )}
            </div>
          </div>

          <label className="switch" title={status?.enabled ? 'Отключить туннель' : 'Включить туннель'}>
            <input
              type="checkbox"
              aria-label="Включить или отключить VK-туннель"
              checked={Boolean(status?.enabled)}
              disabled={actionPending}
              onChange={(e) => handleToggleEnabled(e.target.checked)}
            />
            <span className="slider" />
          </label>
        </div>

        {status?.installed && status?.core_update_required && renderCoreUpdateBanner()}

        {/* Единый переключатель источника звонков */}
        <div
          data-testid="vk-source-switcher"
          style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: 10, marginTop: 14, paddingTop: 14, borderTop: '1px solid var(--border)' }}
        >
          <span className="muted" style={{ fontSize: 13, fontWeight: 600 }}>Источник звонков:</span>
          <div className="vk-source-pills">
            <button
              type="button"
              className={`vk-source-pill${(effectiveAuthMode === 'oauth' || oauthSelectedNoToken) && !manualSwitchPending ? ' active' : ''}`}
              disabled={actionPending}
              onClick={() => void handleSwitchAuthMode('oauth')}
            >
              🔵 Аккаунт VK
            </button>
            {status?.has_profile_token && (
              <button
                type="button"
                className={`vk-source-pill${effectiveAuthMode === 'profile_token' && !manualSwitchPending && !oauthSelectedNoToken ? ' active' : ''}`}
                disabled={actionPending}
                onClick={() => void handleSwitchAuthMode('profile_token')}
              >
                🔑 Токен профиля
              </button>
            )}
            <button
              type="button"
              className={`vk-source-pill${showManualLinksSection && !oauthSelectedNoToken ? ' active' : ''}`}
              disabled={actionPending}
              onClick={() => void handleSwitchAuthMode('manual')}
            >
              🔗 Ручные ссылки
            </button>
          </div>
        </div>

        {(oauthSelectedNoToken || (effectiveAuthMode === 'oauth' && !status?.has_token)) && (
          <div className="vk-alert vk-alert-danger" style={{ marginTop: 12, fontSize: 13.5 }} data-testid="vk-not-logged-in-error">
            <div style={{ fontWeight: 600, color: 'var(--danger-fg, #ef4444)', marginBottom: 6 }}>
              ❌ Выбран режим «Аккаунт VK», но вход в аккаунт не выполнен.
            </div>
            <div className="muted" style={{ fontSize: 12.5, marginBottom: 8 }}>
              Без авторизованного аккаунта VK звонки не могут создаваться автоматически. Войдите через VK ID или переключитесь на «Ручные ссылки».
            </div>
          </div>
        )}

        <div style={{ marginTop: 14 }}>
          {renderVkAccountCard()}
        </div>

        {installing && (
          <div className="vk-alert vk-alert-warn" style={{ marginTop: 14, fontSize: 13.5 }} data-testid="install-progress">
            ⏳ Скачиваю компонент VK-туннеля: {installProgressText(status?.install)}
          </div>
        )}

        {phase === 'not_installed' && !installing && (
          <div
            className="vk-alert vk-alert-warn"
            style={{ marginTop: 14, fontSize: 13.5, display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 12 }}
          >
            <div>Компонент ядра VK-туннеля не установлен на роутере.</div>
            <button
              type="button"
              className="btn btn-primary"
              disabled={actionPending}
              onClick={handleInstallCore}
              style={{ fontSize: 13 }}
            >
              Установить компонент
            </button>
          </div>
        )}

        {waitingTunnel && phase === 'connected' && (
          <div className="vk-alert vk-alert-warn" style={{ marginTop: 14, fontSize: 13.5 }} data-testid="waiting-tunnel">
            ⏳ Соединение с сервером есть, подключаю туннель к роутеру — узел заработает в списке серверов автоматически.
          </div>
        )}

        {phase === 'captcha_required' && (
          <div className="vk-alert vk-alert-danger" style={{ marginTop: 14, fontSize: 13.5, color: 'var(--danger-fg, #ef4444)' }}>
            ⚠️ ВКонтакте запросил капчу, и автоматически пройти её не удалось. Повторная попытка будет предпринята
            автоматически через 10 минут.
          </div>
        )}

        {isVkAuthFailure && (
          <div className="vk-alert vk-alert-danger" style={{ marginTop: 14, fontSize: 13.5 }} data-testid="vk-auth-failure">
            <div style={{ marginBottom: 8, fontWeight: 600, color: 'var(--danger-fg, #ef4444)' }}>
              ⚠️ {status?.last_error || 'Вход в аккаунт VK отклонён: аккаунт заблокирован или токен отозван.'}
            </div>
            {effectiveAuthMode === 'profile_token' ? (
              <div style={{ display: 'flex', gap: 10, alignItems: 'center', flexWrap: 'wrap' }}>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={handleStartVkOAuth}
                  style={{ fontSize: 13 }}
                >
                  Войти через VK ID
                </button>
                <button
                  type="button"
                  className="btn btn-secondary"
                  onClick={() => void handleSwitchAuthMode('manual')}
                  style={{ fontSize: 13 }}
                >
                  Перейти на ручные ссылки
                </button>
              </div>
            ) : effectiveAuthMode === 'manual' ? (
              <div style={{ display: 'flex', gap: 10, alignItems: 'center', flexWrap: 'wrap' }}>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={handleStartVkOAuth}
                  style={{ fontSize: 13 }}
                >
                  Войти через VK ID
                </button>
              </div>
            ) : (
              <div style={{ display: 'flex', gap: 10, alignItems: 'center', flexWrap: 'wrap' }}>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={handleStartVkOAuth}
                  style={{ fontSize: 13 }}
                >
                  Войти под другим аккаунтом VK
                </button>
                <button
                  type="button"
                  className="btn btn-secondary"
                  disabled={actionPending}
                  onClick={handleLogoutVk}
                  style={{ fontSize: 13 }}
                >
                  Сбросить авторизацию
                </button>
              </div>
            )}
          </div>
        )}

        {showPasswordFix && (
          <div className="vk-alert vk-alert-danger" style={{ marginTop: 14, fontSize: 13.5 }} data-testid="password-fix">
            <div style={{ marginBottom: 10, fontWeight: 600, color: 'var(--danger-fg, #ef4444)' }}>
              {phase === 'auth_failed'
                ? status?.last_error || 'Сервер csqtt отклонил пароль подключения.'
                : 'Сервер на VPS не отвечает. Проверьте, что сервер csqtt запущен и открыт его UDP-порт. ' +
                  'При неверном пароле сервер тоже молчит — если пароль или адрес могли измениться, обновите их ниже.'}
            </div>
            <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap', marginBottom: 8 }}>
              <input
                type="text"
                className="input"
                data-testid="quick-fix-peer-input"
                placeholder="Адрес:порт или csqtt://..."
                value={editPeerInput}
                onChange={(e) => {
                  peerEditedRef.current = true
                  setEditPeerInput(e.target.value)
                }}
                style={{ flex: '1 1 220px' }}
              />
              <button
                type="button"
                className="btn btn-secondary"
                disabled={updatingPeer || !editPeerInput.trim()}
                onClick={handleUpdatePeer}
                style={{ fontSize: 13 }}
              >
                {updatingPeer ? 'Сохранение…' : 'Сохранить адрес'}
              </button>
            </div>
            <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
              <input
                type="password"
                className="input"
                autoComplete="new-password"
                placeholder="Новый пароль подключения"
                value={newPassword}
                onChange={(e) => setNewPassword(e.target.value)}
                style={{ flex: 1 }}
              />
              <button
                type="button"
                className="btn btn-primary"
                disabled={updatingPassword || !newPassword.trim()}
                onClick={handleUpdatePassword}
                style={{ fontSize: 13 }}
              >
                {updatingPassword ? 'Сохранение…' : 'Сохранить пароль'}
              </button>
            </div>
          </div>
        )}

        {phase === 'link_invalid' && (
          <div className="vk-alert vk-alert-danger" style={{ marginTop: 14, fontSize: 13.5 }}>
            <div style={{ marginBottom: 8, fontWeight: 600, color: 'var(--danger-fg, #ef4444)' }}>
              Ссылка на звонок больше не действует или звонок был завершён.
            </div>
            <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
              <input
                type="text"
                className="input"
                placeholder="Новая ссылка на звонок (https://vk.com/call/join/...)"
                value={newLinkInput}
                onChange={(e) => setNewLinkInput(e.target.value)}
                style={{ flex: 1 }}
              />
              <button
                type="button"
                className="btn btn-primary"
                disabled={updatingLink || !newLinkInput.trim()}
                onClick={() => void handleUpdateCallLink(false)}
                style={{ fontSize: 13 }}
              >
                {updatingLink ? 'Обновление…' : 'Обновить ссылку'}
              </button>
            </div>
          </div>
        )}

        {showLastError && !showPasswordFix && (
          <div className="muted" data-testid="last-error" style={{ marginTop: 12, fontSize: 13 }}>
            ⚠️ {status?.last_error}
          </div>
        )}

        <div style={{ display: 'flex', alignItems: 'center', gap: 10, marginTop: 18, flexWrap: 'wrap' }}>
          <button
            type="button"
            className="btn btn-secondary"
            disabled={testingPing || actionPending || !status?.enabled || !status?.tunnel_ready}
            onClick={handleTest}
            title={status?.tunnel_ready ? '' : 'Станет доступно, когда туннель подключится к серверу'}
            style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
          >
            <span>{testingPing ? '⏳' : '⚡'}</span>
            <span>{testingPing ? 'Проверяю…' : 'Проверить'}</span>
          </button>

          <button
            type="button"
            className="btn btn-secondary"
            disabled={actionPending || !status?.enabled}
            onClick={handleRestart}
            style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
          >
            <span>🔄</span>
            <span>Перезапустить</span>
          </button>

          <button
            type="button"
            className="btn btn-secondary"
            disabled={actionPending}
            onClick={handleResetServer}
            title="Отвязать текущий сервер csqtt и вернуться к мастеру настройки"
            data-testid="reset-server-btn"
            style={{
              display: 'inline-flex',
              alignItems: 'center',
              gap: 6,
              color: 'var(--danger-fg, #ef4444)',
              borderColor: 'rgba(239, 68, 68, 0.3)',
            }}
          >
            <span>🗑️</span>
            <span>Сбросить сервер</span>
          </button>

          {testResult !== null && (
            <span className={testResult.delay === null ? 'badge badge-danger' : 'badge badge-success'} data-testid="latency-badge" style={{ fontSize: 13 }}>
              {testResult.delay === null ? 'Последняя проверка: ошибка' : `Задержка ${testResult.delay} мс ✓`} · {testResult.at.toLocaleTimeString()}
            </span>
          )}

          <button
            type="button"
            className="btn btn-secondary"
            data-testid="check-links-btn"
            disabled={checkingLinks || actionPending}
            onClick={async () => {
              setCheckingLinks(true)
              setLinkCheckResult(null)
              try {
                const res = await apiPost<{
                  ok?: boolean
                  message?: string
                  valid_count?: number
                  invalid_count?: number
                  unavailable_count?: number
                  total?: number
                }>('vkturn/check-links', {})
                const msg =
                  res?.message ||
                  (typeof res?.valid_count === 'number'
                    ? `Рабочих ссылок: ${res.valid_count} из ${res.total ?? res.valid_count}`
                    : 'Проверка ссылок завершена')
                setLinkCheckResult(msg)
                notify(msg, res?.ok === false)
              } catch (err: unknown) {
                const msg = errMessage(err, 'Ошибка проверки ссылок')
                setLinkCheckResult(msg)
                notify(msg, true)
              } finally {
                setCheckingLinks(false)
              }
            }}
            style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
          >
            <span>{checkingLinks ? '⏳' : '🔗'}</span>
            <span>{checkingLinks ? 'Проверка ссылок…' : 'Проверить ссылки'}</span>
          </button>

          <button
            type="button"
            className="btn btn-secondary"
            data-testid="toggle-advanced-btn"
            onClick={() => setAdvancedOpen((v) => !v)}
            style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
          >
            <span>⚙️</span>
            <span>{advancedOpen ? 'Скрыть параметры' : 'Параметры csqtt'}</span>
          </button>
        </div>

        {(status?.turn_transport === 'tcp' || status?.active_transport === 'tcp') && (
          <div className="muted" data-testid="tcp-transport-notice" style={{ marginTop: 10, fontSize: 12.5 }}>
            🔒 Активен транспорт TCP: соединения туннеля инкапсулированы в TCP TURN (устойчиво при блокировке UDP).
          </div>
        )}

        {status?.startup_progress && (
          <div className="muted" data-testid="startup-progress" style={{ marginTop: 8, fontSize: 12.5 }}>
            ⏳ Прогресс запуска: {status.startup_progress}
          </div>
        )}

        {((status?.traffic_tx_bps ?? 0) > 0 || (status?.traffic_rx_bps ?? 0) > 0) && (
          <div className="muted" data-testid="csqtt-traffic-line" style={{ marginTop: 8, fontSize: 12.5, fontFamily: 'monospace' }}>
            {`Трафик ядра: ↓ ${formatTraffic(status?.traffic_rx_bps)}/с · ↑ ${formatTraffic(status?.traffic_tx_bps)}/с`}
          </div>
        )}

        {linkCheckResult && (
          <div className="muted" data-testid="link-check-result" style={{ marginTop: 8, fontSize: 12.5 }}>
            {linkCheckResult}
          </div>
        )}

        {advancedOpen && (
          <div
            data-testid="vkturn-advanced-controls"
            style={{ marginTop: 14, paddingTop: 14, borderTop: '1px solid rgba(255,255,255,0.08)', display: 'grid', gap: 10 }}
          >
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: 10 }}>
              <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
                <span>Режим авторизации VK (vk_auth_mode)</span>
                <select
                  className="input"
                  data-testid="select-vk-auth-mode"
                  value={vkAuthMode}
                  onChange={(e) => { advancedDirtyRef.current = true; setVkAuthMode(e.target.value) }}
                >
                  <option value="vkcalls">vkcalls</option>
                  <option value="legacy">legacy</option>
                  <option value="auto_js">auto_js</option>
                </select>
              </label>

              <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
                <span>Режим хэша (vk_hash_mode)</span>
                <select
                  className="input"
                  data-testid="select-vk-hash-mode"
                  value={vkHashMode}
                  onChange={(e) => { advancedDirtyRef.current = true; setVkHashMode(e.target.value) }}
                >
                  <option value="auto">auto</option>
                  <option value="auto_js">auto_js</option>
                  <option value="manual">manual</option>
                </select>
              </label>

              <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                  Режим SRTP (srtp_mode)
                  <HelpTip text="Параметры маскировки трафика VK-звонков от DPI-фильтров провайдера" />
                </span>
                <select
                  className="input"
                  data-testid="select-srtp-mode"
                  value={srtpMode}
                  onChange={(e) => { advancedDirtyRef.current = true; setSrtpMode(e.target.value) }}
                >
                  <option value="auto">auto</option>
                  <option value="dtls-srtp">dtls-srtp</option>
                  <option value="wrap-srtp">wrap-srtp</option>
                </select>
              </label>

              <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                  Обфускация (obfs_mode)
                  <HelpTip text="Маскировка пакетов под аудио/видео RTP-потоки для обхода ТСПУ" />
                </span>
                <select
                  className="input"
                  data-testid="select-obfs-mode"
                  value={obfsMode}
                  onChange={(e) => { advancedDirtyRef.current = true; setObfsMode(e.target.value) }}
                >
                  <option value="audio">audio</option>
                  <option value="video">video</option>
                  <option value="unified">unified</option>
                </select>
              </label>

              <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
                <span>TLS-профиль (fingerprint)</span>
                <select
                  className="input"
                  data-testid="select-fingerprint"
                  value={fingerprint}
                  onChange={(e) => { advancedDirtyRef.current = true; setFingerprint(e.target.value) }}
                >
                  <option value="chrome">chrome</option>
                  <option value="firefox">firefox</option>
                  <option value="safari">safari</option>
                  <option value="edge">edge</option>
                  <option value="opera">opera</option>
                </select>
              </label>

              <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
                <span>Подсеть TURN (turn_subnet)</span>
                <select
                  className="input"
                  data-testid="select-turn-subnet"
                  value={turnSubnet}
                  onChange={(e) => { advancedDirtyRef.current = true; setTurnSubnet(e.target.value) }}
                >
                  <option value="">Авто (от VK)</option>
                  {(status?.turn_subnets || []).map((s) => (
                    <option key={s.id} value={s.id}>
                      {`${s.title} (${s.count} IP)`}
                    </option>
                  ))}
                  {turnSubnet && !(status?.turn_subnets || []).some((s) => s.id === turnSubnet) && (
                    <option value={turnSubnet}>{turnSubnet}</option>
                  )}
                </select>
              </label>
            </div>

            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: 10 }}>
              <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
                <span>Свои IP TURN (custom_turn_ips, через запятую)</span>
                <input
                  type="text"
                  className="input"
                  data-testid="input-custom-turn-ips"
                  placeholder="95.142.200.1, 95.142.200.2"
                  value={customTurnIps}
                  onChange={(e) => { advancedDirtyRef.current = true; setCustomTurnIps(e.target.value) }}
                />
              </label>

              <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
                <span>Client IDs VK (client_ids, через запятую)</span>
                <input
                  type="text"
                  className="input"
                  data-testid="input-client-ids"
                  placeholder="8202606, 6287487"
                  value={clientIdsInput}
                  onChange={(e) => { advancedDirtyRef.current = true; setClientIdsInput(e.target.value) }}
                />
              </label>
            </div>

            {(vkHashMode === 'auto_js' || vkAuthMode === 'auto_js' || status?.has_vk_js_bootstrap) && (
              <div style={{ display: 'flex', gap: 8, alignItems: 'flex-end', flexWrap: 'wrap' }}>
                <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5, flex: '1 1 260px' }}>
                  <span>Данные Auto JS (vk_js_bootstrap)</span>
                  <input
                    type="password"
                    className="input"
                    data-testid="input-vk-js-bootstrap"
                    autoComplete="off"
                    placeholder={
                      status?.has_vk_js_bootstrap
                        ? 'Сохранено (оставьте пустым, чтобы не менять)'
                        : 'VK_JS_BOOTSTRAP:..., JSON с token или токен VK'
                    }
                    value={vkJsBootstrap}
                    onChange={(e) => {
                      advancedDirtyRef.current = true
                      setVkJsBootstrapDirty(true)
                      setVkJsBootstrap(e.target.value)
                    }}
                  />
                </label>
                {status?.has_vk_js_bootstrap && (
                  <button
                    type="button"
                    className="btn btn-secondary"
                    data-testid="clear-vk-js-bootstrap-btn"
                    onClick={() => {
                      advancedDirtyRef.current = true
                      setVkJsBootstrapDirty(true)
                      setVkJsBootstrap('')
                    }}
                  >
                    Очистить
                  </button>
                )}
              </div>
            )}

            <div style={{ display: 'flex', alignItems: 'center', gap: 12, flexWrap: 'wrap' }}>
              <label style={{ display: 'inline-flex', alignItems: 'center', gap: 6, fontSize: 13 }}>
                <input
                  type="checkbox"
                  checked={goobyEnabled}
                  onChange={(e) => { advancedDirtyRef.current = true; setGoobyEnabled(e.target.checked) }}
                />
                <span>Gooby (gooby_enabled)</span>
              </label>
              <select
                className="input"
                data-testid="select-gooby-strategy"
                value={goobyStrategy}
                onChange={(e) => { advancedDirtyRef.current = true; setGoobyStrategy(e.target.value) }}
                disabled={!goobyEnabled}
                style={{ flex: '1 1 200px' }}
              >
                <option value="current">current</option>
                <option value="gentle">gentle</option>
                <option value="extended">extended</option>
              </select>
              <button
                type="button"
                className="btn btn-primary"
                data-testid="save-advanced-btn"
                disabled={savingAdvanced}
                onClick={async () => {
                  setSavingAdvanced(true)
                  try {
                    const normalizedIps = customTurnIps
                      .split(',')
                      .map((s) => s.trim())
                      .filter(Boolean)
                      .join(',')
                    const parsedClientIds = clientIdsInput
                      .split(',')
                      .map((s) => s.trim())
                      .filter(Boolean)
                    await saveVkTurnConfig({
                      vk_auth_mode: vkAuthMode,
                      vk_hash_mode: vkHashMode,
                      srtp_mode: srtpMode,
                      obfs_mode: obfsMode,
                      fingerprint,
                      turn_subnet: turnSubnet,
                      custom_turn_ips: normalizedIps,
                      client_ids: parsedClientIds,
                      gooby_enabled: goobyEnabled,
                      gooby_strategy: goobyStrategy,
                      ...(vkJsBootstrapDirty ? { vk_js_bootstrap: vkJsBootstrap.trim() } : {}),
                    })
                    advancedDirtyRef.current = false
                    setVkJsBootstrapDirty(false)
                    setVkJsBootstrap('')
                    notify('Параметры csqtt сохранены')
                    await loadStatus(true)
                  } catch (err: unknown) {
                    notify(errMessage(err, 'Ошибка сохранения параметров csqtt'), true)
                  } finally {
                    setSavingAdvanced(false)
                  }
                }}
              >
                {savingAdvanced ? 'Сохранение…' : 'Сохранить параметры'}
              </button>
            </div>
          </div>
        )}
      </section>

      <VkTurnDetailsSection
        status={status}
        phase={phase}
        showPasswordFix={showPasswordFix}
        accordionOpen={accordionOpen}
        setAccordionOpen={setAccordionOpen}
        fetchLogs={fetchLogs}
        loadingLogs={loadingLogs}
        logs={logs}
        maxLinks={maxLinks}
        showManualLinksSection={showManualLinksSection}
        newLinkInput={newLinkInput}
        setNewLinkInput={setNewLinkInput}
        updatingLink={updatingLink}
        handleUpdateCallLink={handleUpdateCallLink}
        handleRemoveLink={handleRemoveLink}
        editPeerInput={editPeerInput}
        setEditPeerInput={setEditPeerInput}
        peerEditedRef={peerEditedRef}
        updatingPeer={updatingPeer}
        handleUpdatePeer={handleUpdatePeer}
        newPassword={newPassword}
        setNewPassword={setNewPassword}
        updatingPassword={updatingPassword}
        handleUpdatePassword={handleUpdatePassword}
        actionPending={actionPending}
        targetStreams={targetStreams}
        displayedStreamsStr={displayedStreamsStr}
        rangeStreams={rangeStreams}
        canSaveStreams={canSaveStreams}
        streamsUpdating={streamsUpdating}
        setDraftStreamsInput={setDraftStreamsInput}
        handleSaveStreams={handleSaveStreams}
        transportUpdating={transportUpdating}
        handleSaveTurnTransport={handleSaveTurnTransport}
      />
      {vkRiskModalOpen && (
        <div className="modal-backdrop" role="dialog" aria-modal="true" data-testid="vk-risk-modal">
          <div className="modal" style={{ maxWidth: 480 }}>
            <div className="modal-header">
              <h3 style={{ margin: 0, fontSize: 16 }}>⚠️ Предупреждение о безопасности аккаунта VK</h3>
              <button type="button" className="btn btn-xs" onClick={() => setVkRiskModalOpen(false)}>✕</button>
            </div>
            <div className="modal-body" style={{ fontSize: 13.5, lineHeight: 1.55 }}>
              <p style={{ marginTop: 0 }}>
                Использование авторизации через ваш личный аккаунт ВКонтакте для автоматического создания и удержания звонков может привести к <strong>временной заморозке или полной блокировке (бану) аккаунта</strong> со стороны ВКонтакте.
              </p>
              <p style={{ marginBottom: 0, color: 'var(--muted)' }}>
                Продолжая, вы подтверждаете, что используете данный режим исключительно на свой страх и риск. Разработчик полностью снимает с себя любую ответственность за возможные ограничения, санкции или блокировку вашего аккаунта VK.
              </p>
            </div>
            <div className="modal-footer" style={{ display: 'flex', justifyContent: 'flex-end', gap: 10 }}>
              <button type="button" className="btn btn-secondary" onClick={() => setVkRiskModalOpen(false)}>
                Отмена
              </button>
              <button
                type="button"
                className="btn btn-primary"
                data-testid="vk-risk-confirm-btn"
                onClick={() => void confirmOAuthRiskAndProceed()}
              >
                Понимаю риски, продолжить
              </button>
            </div>
          </div>
        </div>
      )}
      {renderAuthModal()}
    </div>
  )
}
