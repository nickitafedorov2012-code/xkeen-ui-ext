import type { VkTurnStatus, VkTurnCoreInstall } from '../../types'

export type VkTurnAuthMode = 'manual' | 'oauth' | 'profile_token'
export interface VkTurnProps {
  notify: (msg: string, error?: boolean) => void
}

/** Параметры официального приложения VK для звонков (CSQTT) */
export const VK_APP_ID = '7793118'
export const VK_OAUTH_SCOPE = '1073737727'
export const VK_REDIRECT_URI = 'https://oauth.vk.ru/blank.html'
export const VK_AUTH_URL =
  'https://oauth.vk.ru/authorize?client_id=7793118&scope=1073737727&redirect_uri=https%3A%2F%2Foauth.vk.ru%2Fblank.html&display=page&response_type=token&revoke=1&v=5.199'

/** Разбор redirect_uri fragment (#access_token=...&user_id=...) */
export function parseVkRedirectFragment(urlOrFragment: string): { token: string; userId?: number } | null {
  let input = urlOrFragment.trim()
  if (!input) return null
  try {
    input = decodeURIComponent(input)
  } catch {
    // Оставляем исходную строку, если URI-декодирование не удалось
  }

  let token = ''
  let userId: number | undefined

  const tokenMatch = input.match(/access_token=([a-zA-Z0-9._-]+)/)
  if (tokenMatch) {
    token = tokenMatch[1]
  }

  const userMatch = input.match(/user_id=([0-9]+)/)
  if (userMatch) {
    const parsed = parseInt(userMatch[1], 10)
    if (!isNaN(parsed)) userId = parsed
  }

  if (token) return { token, userId }
  if (input.startsWith('vk1.a.') || (!input.includes('=') && input.length > 20)) {
    return { token: input }
  }
  return null
}

/** PEER-порт сервера csqtt на VPS по умолчанию */
export const DEFAULT_CSQTT_PORT = 46000
/** Клиент csqtt использует до шести ссылок одновременно */
export const MAX_LINKS_FALLBACK = 6
export const DEFAULT_STREAMS = 20

/** Хост из "host:port" / "[v6]:port" для подстановки в поле адреса сервера. */
export function hostFromPeer(peer?: string | null): string {
  if (!peer) return ''
  const i = peer.lastIndexOf(':')
  const host = i > 0 ? peer.slice(0, i) : peer
  return host.replace(/^\[|\]$/g, '').trim()
}

/** Порт из "host:port" или значение по умолчанию. */
export function portFromPeer(peer?: string | null): string {
  if (!peer) return String(DEFAULT_CSQTT_PORT)
  const i = peer.lastIndexOf(':')
  if (i > 0) {
    const candidate = peer.slice(i + 1).trim()
    if (/^\d+$/.test(candidate)) return candidate
  }
  return String(DEFAULT_CSQTT_PORT)
}

export function formatTraffic(bytes?: number | null): string {
  const b = Number(bytes) || 0
  if (b < 1024) return `${b} Б`
  if (b < 1024 ** 2) return `${(b / 1024).toFixed(1)} КБ`
  if (b < 1024 ** 3) return `${(b / 1024 ** 2).toFixed(1)} МБ`
  return `${(b / 1024 ** 3).toFixed(2)} ГБ`
}

/** Сколько скачано из компонента: «3.2 МБ из 10.3 МБ (31%)» */
export function installProgressText(install?: VkTurnCoreInstall | null): string {
  const done = Number(install?.downloaded) || 0
  const total = Number(install?.total) || 0
  if (total > 0) {
    const pct = Math.min(100, Math.floor((done / total) * 100))
    return `${formatTraffic(done)} из ${formatTraffic(total)} (${pct}%)`
  }
  return done > 0 ? formatTraffic(done) : 'подключаюсь к серверу загрузки'
}

/**
 * Компонент скачивается на роутере в фоне — на медленном канале это минуты, дольше таймаута
 * одного запроса панели. Ждём окончания по статусу.
 */
export async function waitForCoreInstall(
  fetchStatus: () => Promise<VkTurnStatus>,
  onStatus: (s: VkTurnStatus) => void,
  pollMs = 1500,
  maxWaitMs = 16 * 60 * 1000,
  signal?: AbortSignal,
): Promise<void> {
  const deadline = Date.now() + maxWaitMs
  while (Date.now() < deadline) {
    if (signal?.aborted) return
    if (pollMs > 0) {
      await new Promise<void>((r) => {
        const t = setTimeout(r, pollMs)
        signal?.addEventListener('abort', () => { clearTimeout(t); r() }, { once: true })
      })
    }
    if (signal?.aborted) return
    let st: VkTurnStatus
    try {
      st = await fetchStatus()
    } catch {
      continue // роутер мог на секунду не ответить — продолжаем ждать
    }
    if (signal?.aborted) return
    onStatus(st)
    if (st.install?.running) continue
    if (st.install?.error) throw new Error(`Не удалось скачать компонент: ${st.install.error}`)
    if (st.installed) return
    throw new Error('Компонент не установился — попробуйте ещё раз')
  }
  throw new Error('Компонент скачивается слишком долго — проверьте интернет на роутере и попробуйте ещё раз')
}

/** Интервал опроса статуса во время установки компонента (в тестах уменьшается). */
export const vkTurnTiming = { installPollMs: 1500 }

export const badgeStyle = { fontSize: 13, padding: '4px 10px', whiteSpace: 'nowrap' as const }

export const POWER_STEPS = [5, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100] as const

export function normalizePower(requested: number, threadsLimit?: number | null): number {
  const cap = threadsLimit && threadsLimit >= 5 ? Math.min(100, threadsLimit) : 100
  const clamped = Math.max(5, Math.min(cap, Math.round(requested)))
  let best = 5
  let bestDiff = Math.abs(clamped - 5)
  for (const step of POWER_STEPS) {
    if (step > cap) break
    const diff = Math.abs(clamped - step)
    if (diff <= bestDiff) {
      best = step
      bestDiff = diff
    }
  }
  return best
}

export function formatSpeed(bps?: number | null): string {
  const b = Number(bps) || 0
  if (b < 1024) return `${b} Б/с`
  if (b < 1024 ** 2) return `${(b / 1024).toFixed(1)} КБ/с`
  return `${(b / 1024 ** 2).toFixed(2)} МБ/с`
}

export interface ParsedVkAuthInput {
  ok: boolean
  token?: string
  userId?: number
  silentToken?: boolean
  error?: string
}

/**
 * Умный клиентский разбор OAuth-редиректа VK или прямого токена:
 * - проверяет домен vk.ru / vk.com;
 * - приоритет фрагмента # над query ?;
 * - распознаёт промежуточный silent_token с понятной подсказкой.
 */
export function parseVkAuthInput(raw: string): ParsedVkAuthInput {
  const input = raw.trim()
  if (!input) {
    return { ok: false, error: 'Вставьте итоговую ссылку blank.html или токен доступа VK.' }
  }

  if (/^https?:\/\//i.test(input)) {
    let parsed: URL
    try {
      parsed = new URL(input)
    } catch {
      return { ok: false, error: 'Некорректный формат ссылки.' }
    }
    const host = parsed.hostname.toLowerCase()
    const isVk =
      host === 'vk.ru' ||
      host.endsWith('.vk.ru') ||
      host === 'vk.com' ||
      host.endsWith('.vk.com')
    if (!isVk) {
      return {
        ok: false,
        error: `Ссылка не принадлежит ВКонтакте (получен домен ${host}). Ожидается адрес на vk.ru или vk.com.`,
      }
    }

    const params = new Map<string, string>()
    const readPairs = (part: string) => {
      const clean = part.replace(/^[#?]+/, '')
      if (!clean) return
      for (const seg of clean.split('&')) {
        const eq = seg.indexOf('=')
        if (eq <= 0) continue
        const k = seg.slice(0, eq)
        const v = seg.slice(eq + 1)
        try {
          params.set(decodeURIComponent(k), decodeURIComponent(v))
        } catch {
          params.set(k, v)
        }
      }
    }
    readPairs(parsed.search)
    readPairs(parsed.hash)

    const token = params.get('access_token')?.trim()
    const uidRaw = params.get('user_id')?.trim()
    const userId = uidRaw && /^\d+$/.test(uidRaw) ? parseInt(uidRaw, 10) : undefined
    const hasSilent =
      params.has('silent_token') ||
      (params.get('payload') || '').includes('silent_token') ||
      (params.get('type') || '').includes('silent_token') ||
      parsed.hash.includes('silent_token')

    if (token) {
      return { ok: true, token, userId }
    }
    if (hasSilent) {
      return {
        ok: false,
        silentToken: true,
        error:
          'VK вернул промежуточный silent_token вместо access_token. Откройте ссылку авторизации заново и скопируйте итоговый адрес страницы blank.html.',
      }
    }
    const errCode = params.get('error') || params.get('error_code')
    if (errCode) {
      const desc = (params.get('error_description') || params.get('error_msg') || 'авторизация отклонена').replace(/\+/g, ' ')
      return { ok: false, error: `VK вернул ошибку (${errCode}): ${desc}` }
    }
    return {
      ok: false,
      error: 'В ссылке не найден access_token. Убедитесь, что скопировали полный адрес после перенаправления на blank.html.',
    }
  }

  if (input.includes('silent_token') && !input.includes('access_token=')) {
    return {
      ok: false,
      silentToken: true,
      error:
        'Получен промежуточный silent_token вместо access_token. Повторите вход через кнопку «Войти через VK».',
    }
  }

  const parsed = parseVkRedirectFragment(input)
  if (parsed?.token) {
    return { ok: true, token: parsed.token, userId: parsed.userId }
  }
  return {
    ok: false,
    error: 'Не удалось найти токен VK. Вставьте полный URL страницы blank.html или сам токен vk1.a.…',
  }
}

export function phaseMeta(phase?: string): { label: string; color: string; bg: string } {
  switch (phase) {
    case 'connected':
      return { label: 'Подключён', color: '#22c55e', bg: 'rgba(34,197,94,0.14)' }
    case 'degraded':
      return { label: 'Частично', color: '#eab308', bg: 'rgba(234,179,8,0.14)' }
    case 'starting':
    case 'connecting':
    case 'reconnecting':
    case 'authorizing':
    case 'solving_captcha':
      return { label: 'Подключение…', color: '#38bdf8', bg: 'rgba(56,189,248,0.14)' }
    case 'auth_required':
      return { label: 'Нужен вход VK', color: '#f59e0b', bg: 'rgba(245,158,11,0.16)' }
    case 'not_installed':
      return { label: 'Ядро не установлено', color: '#f97316', bg: 'rgba(249,115,22,0.14)' }
    case 'captcha_required':
      return { label: 'Нужна капча VK', color: '#f59e0b', bg: 'rgba(245,158,11,0.16)' }
    case 'link_invalid':
      return { label: 'Неверная ссылка', color: '#ef4444', bg: 'rgba(239,68,68,0.14)' }
    case 'auth_failed':
      return { label: 'Ошибка пароля', color: '#ef4444', bg: 'rgba(239,68,68,0.14)' }
    case 'server_unreachable':
    case 'crashed':
    case 'backoff':
      return { label: 'Нет связи', color: '#ef4444', bg: 'rgba(239,68,68,0.14)' }
    case 'stopping':
      return { label: 'Остановка…', color: '#94a3b8', bg: 'rgba(148,163,184,0.14)' }
    default:
      return { label: 'Выключен', color: '#94a3b8', bg: 'rgba(148,163,184,0.12)' }
  }
}

export function errMessage(err: unknown, fallback: string): string {
  return err instanceof Error && err.message ? err.message : fallback
}

export function resolveEffectiveAuthMode(status: VkTurnStatus | null): VkTurnAuthMode {
  if (status?.auth_mode === 'profile_token' && status?.has_profile_token) return 'profile_token'
  if (status?.auth_mode === 'manual') return 'manual'
  if (status?.auth_mode === 'oauth') return 'oauth'
  if (status?.has_profile_token) return 'profile_token'
  if (status?.has_token) return 'oauth'
  return 'manual'
}

