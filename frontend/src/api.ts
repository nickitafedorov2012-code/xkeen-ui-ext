export interface ApiEnvelope<T> {
  success: boolean
  data?: T
  error?: string
  auth_required?: boolean
}

export function getWsUrl(path: string): string {
  const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:'
  return `${protocol}//${window.location.host}/api/${path.replace(/^\//, '')}`
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

/**
 * UI-08: Валидация структуры полезной нагрузки (data payload) для критических эндпоинтов API.
 * Защищает UI от скрытых ошибок при нарушении контрактов данных даже при success === true.
 */
export function validateEndpointData(cleanPath: string, data: unknown): void {
  const base = cleanPath.split('?')[0].replace(/^\/+|\/+$/g, '')
  if (data === undefined) {
    throw new Error(`Эндпоинт /api/${base} вернул некорректный ответ (отсутствует поле data)`)
  }
  if (base === 'config-files/read') {
    if (!isRecord(data) || typeof data.content !== 'string') {
      throw new Error(`Некорректная структура данных в ответе /api/${base}: отсутствует обязательное поле content`)
    }
  } else if (base === 'servers') {
    if (!Array.isArray(data) && (!isRecord(data) || !Array.isArray(data.servers))) {
      throw new Error(`Некорректная структура данных в ответе /api/${base}: отсутствует список серверов`)
    }
  } else if (base === 'diagnostics/health') {
    if (!isRecord(data) || !Array.isArray(data.checks)) {
      throw new Error(`Некорректная структура данных в ответе /api/${base}: отсутствует массив проверок checks`)
    }
  } else if (base === 'rules') {
    if (!isRecord(data) || !Array.isArray(data.rules)) {
      throw new Error(`Некорректная структура данных в ответе /api/${base}: отсутствует массив правил rules`)
    }
  } else if (base === 'antigravity/status') {
    if (!isRecord(data) || typeof data.enabled !== 'boolean') {
      throw new Error(`Некорректная структура данных в ответе /api/${base}: некорректный статус Antigravity`)
    }
  } else if (base === 'status') {
    if (!isRecord(data) || (typeof data.version !== 'string' && typeof data.service_running !== 'boolean')) {
      throw new Error(`Некорректная структура данных в ответе /api/${base}: некорректный статус панели`)
    }
  } else if (base === 'routing') {
    if (!isRecord(data)) {
      throw new Error(`Некорректная структура данных в ответе /api/${base}: ожидается объект маршрутизации`)
    }
  } else if (base === 'zapret/status') {
    if (!isRecord(data) || (typeof data.running !== 'boolean' && typeof data.installed !== 'boolean')) {
      throw new Error(`Некорректная структура данных в ответе /api/${base}: некорректный статус Zapret`)
    }
  } else if (base === 'adguard/status') {
    if (!isRecord(data) || (typeof data.running !== 'boolean' && typeof data.installed !== 'boolean')) {
      throw new Error(`Некорректная структура данных в ответе /api/${base}: некорректный статус AdGuard`)
    }
  }
}

const inflightPosts = new Map<string, Promise<unknown>>()

function getInflightPostKey(cleanPath: string, options: RequestInit): string | null {
  const method = (options.method ?? 'GET').toUpperCase()
  if (method !== 'POST') return null
  // Запросы с внешним signal или нестроковым телом (FormData и т.п.) не дедуплицируем:
  // отмена одного вызывающего не должна отклонять чужой запрос.
  if (options.signal) return null
  if (options.body !== undefined && options.body !== null && typeof options.body !== 'string') return null
  const body = typeof options.body === 'string' ? options.body : ''
  return `${method}:${cleanPath}:${body}`
}

async function apiFetch<T>(path: string, options: RequestInit & { timeoutMs?: number } = {}): Promise<T> {
  const cleanPath = path.replace(/^\/+/, '')
  const inflightKey = getInflightPostKey(cleanPath, options)
  if (inflightKey) {
    const existing = inflightPosts.get(inflightKey)
    if (existing) {
      return existing as Promise<T>
    }
  }

  const run = (async (): Promise<T> => {
    const headers = new Headers(options.headers || {})
    if (!headers.has('X-Requested-With')) {
      headers.set('X-Requested-With', 'XMLHttpRequest')
    }
    // FE-02: зависший бэкенд раньше означал вечный pending — добавляем таймаут 30с
    // + объединяем внешний options.signal для отмены при смене вкладки
    const controller = new AbortController()
    let timedOut = false
    const callerSignal = options.signal
    const onCallerAbort = () => controller.abort()
    if (callerSignal) {
      if (callerSignal.aborted) {
        controller.abort()
      } else {
        callerSignal.addEventListener('abort', onCallerAbort, { once: true })
      }
    }
    const effectiveTimeoutMs = options.timeoutMs ?? 30000
    const abortTimer = setTimeout(() => {
      timedOut = true
      controller.abort()
    }, effectiveTimeoutMs)
    try {
      const res = await fetch(`/api/${cleanPath}`, {
        credentials: 'same-origin',
        ...options,
        headers,
        signal: controller.signal,
      })
      if (res.status === 401) {
        window.dispatchEvent(new CustomEvent('xr:auth-required'))
      }
      if (res.status === 204) {
        return {} as T
      }
      const ct = (res.headers?.get?.('content-type') || '').toLowerCase()
      if (ct && !ct.includes('application/json') && !ct.includes('text/json')) {
        if (res.ok) {
          throw new Error(`Эндпоинт /api/${cleanPath} недоступен на текущей версии бэкенда`)
        }
        throw new Error(`HTTP ${res.status}: ${res.statusText || 'Ошибка сервера'}`)
      }
      let env: ApiEnvelope<T>
      try {
        env = await res.json()
      } catch {
        if (res.ok) {
          throw new Error(`Эндпоинт /api/${cleanPath} вернул некорректный ответ`)
        }
        throw new Error(`HTTP ${res.status}: ${res.statusText || 'Ошибка сервера'}`)
      }
      const serverError = typeof env?.error === 'string' && env.error ? env.error : undefined
      if (res.status < 200 || res.status >= 300) {
        throw new Error(serverError || `HTTP ${res.status}: ${res.statusText || 'Ошибка сервера'}`)
      }
      if (!env || env.success !== true) {
        throw new Error(serverError || `Ошибка API (/api/${cleanPath}): некорректный статус ответа`)
      }

      // UI-08: Runtime validation полезной нагрузки критических ответов
      validateEndpointData(cleanPath, env.data)

      return env.data as T
    } catch (err) {
      if (controller.signal.aborted && timedOut) {
        const timeoutSec = Math.max(1, Math.round(effectiveTimeoutMs / 1000))
        const message = `Роутер не ответил за ${timeoutSec} сек.`
        const method = options.method?.toUpperCase() ?? 'GET'
        throw new Error(method === 'GET' ? message : `${message} Результат запроса пока неизвестен.`)
      }
      throw err
    } finally {
      clearTimeout(abortTimer)
      if (callerSignal) {
        callerSignal.removeEventListener('abort', onCallerAbort)
      }
      if (inflightKey) {
        inflightPosts.delete(inflightKey)
      }
    }
  })()

  if (inflightKey) {
    inflightPosts.set(inflightKey, run)
  }

  return run
}

export async function apiGet<T>(path: string, signal?: AbortSignal, timeoutMs?: number): Promise<T> {
  if (!signal && timeoutMs === undefined) {
    return apiFetch<T>(path)
  }
  return apiFetch<T>(path, {
    ...(signal ? { signal } : {}),
    ...(timeoutMs !== undefined ? { timeoutMs } : {}),
  })
}

export async function apiPost<T>(
  path: string,
  body?: unknown,
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<T> {
  return apiFetch<T>(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body ?? {}),
    signal,
    timeoutMs,
  })
}

export async function apiPut<T>(
  path: string,
  body: unknown,
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<T> {
  return apiFetch<T>(path, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
    ...(signal ? { signal } : {}),
    ...(timeoutMs !== undefined ? { timeoutMs } : {}),
  })
}

export async function apiDelete<T>(
  path: string,
  body?: unknown,
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<T> {
  return apiFetch<T>(path, {
    method: 'DELETE',
    ...(body !== undefined
      ? {
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(body),
        }
      : {}),
    ...(signal ? { signal } : {}),
    ...(timeoutMs !== undefined ? { timeoutMs } : {}),
  })
}

const mutationQueues = new Map<string, Promise<unknown>>()

/**
 * Сериализует мутации для одного логического ключа ресурса (например, `settings:failover`),
 * чтобы быстрые последовательные клики (true -> false -> true) выполнялись строго в порядке нажатий
 * и не могли разрешиться на сервере в обратном порядке.
 */
export function enqueueApiMutation<T>(key: string, task: () => Promise<T>): Promise<T> {
  const prev = mutationQueues.get(key) ?? Promise.resolve()
  const run = prev.then(() => task(), () => task())
  const tracked = run.then(
    () => undefined,
    () => undefined,
  ).finally(() => {
    if (mutationQueues.get(key) === tracked) {
      mutationQueues.delete(key)
    }
  })
  mutationQueues.set(key, tracked)
  return run
}

/**
 * Ручной запуск проверки детектора белых списков
 */
export async function runWhitelistDetectorCheck(): Promise<{ message: string }> {
  return apiPost<{ message: string }>('failover/whitelist-detector/check', {})
}

/**
 * Локальное определение и классификация серверов и подписок белых списков.
 * Использует признак is_whitelist от бэкенда; не дублирует проверку тегов на фронтенде.
 */
export function detectWhitelistServers(
  servers: Array<{ id: string; name: string; provider?: string; is_whitelist?: boolean }>,
  providers: Array<{ id: string; name: string; is_whitelist?: boolean }>
): {
  detectedServerIds: string[]
  detectedProviderIds: string[]
  details: Array<{ id: string; name: string; reason: string; type: 'server' | 'provider' }>
} {
  const detectedServerIds: string[] = []
  const detectedProviderIds: string[] = []
  const details: Array<{ id: string; name: string; reason: string; type: 'server' | 'provider' }> = []

  for (const prov of providers) {
    if (prov.is_whitelist) {
      if (!detectedProviderIds.includes(prov.id)) {
        detectedProviderIds.push(prov.id)
        details.push({
          id: prov.id,
          name: prov.name,
          reason: 'Подписка БС (по данным сервера)',
          type: 'provider',
        })
      }
    }
  }

  for (const srv of servers) {
    if (srv.is_whitelist) {
      if (!detectedServerIds.includes(srv.id)) {
        detectedServerIds.push(srv.id)
        details.push({
          id: srv.id,
          name: srv.name,
          reason: 'Сервер БС (по данным сервера)',
          type: 'server',
        })
      }
    }
  }

  return { detectedServerIds, detectedProviderIds, details }
}

/**
 * Применение определенных БС узлов и подписок в 1 клик
 */
export async function applyDetectedWhitelistServers(
  serverIds: string[],
  providerIds: string[],
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{ whitelist_servers: string[]; whitelist_providers: string[] }> {
  let resServers: string[] = []
  let resProviders: string[] = []

  if (serverIds.length > 0) {
    // Маршрут бэкенда — /api/servers/whitelist (раньше слали в несуществующий whitelist/servers)
    const srvRes = await apiPost<{ whitelist_servers: string[]; whitelist_providers: string[] }>(
      'servers/whitelist',
      // Баг 98: найденные узлы добавляются к ручным пометкам, а не заменяют их
      { add_servers: serverIds },
      signal,
      timeoutMs,
    )
    resServers = srvRes.whitelist_servers || serverIds
    if (srvRes.whitelist_providers) resProviders = srvRes.whitelist_providers
  }

  if (providerIds.length > 0) {
    const provRes = await apiPost<{ whitelist_servers: string[]; whitelist_providers: string[] }>(
      'whitelist/providers',
      { add_providers: providerIds },
      signal,
      timeoutMs,
    )
    resProviders = provRes.whitelist_providers || providerIds
    if (provRes.whitelist_servers) resServers = provRes.whitelist_servers
  }

  return { whitelist_servers: resServers, whitelist_providers: resProviders }
}

// ============================================================================
// VK-туннель (VK-turn) API
// ============================================================================

export async function getVkTurnStatus(
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<import('./types').VkTurnStatus> {
  return apiGet<import('./types').VkTurnStatus>('vkturn/status', signal, timeoutMs)
}

export async function getVkTurnLogs(
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{ lines: string[] }> {
  return apiGet<{ lines: string[] }>('vkturn/logs', signal, timeoutMs)
}

export async function decryptCsqttProfile(
  link: string,
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{ link: string }> {
  return apiPost<{ link: string }>('vkturn/decrypt-profile', { link }, signal, timeoutMs)
}

export async function saveVkTurnConfig(
  payload: import('./types').VkTurnConfigPayload,
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{ success: boolean; message?: string }> {
  return apiPost<{ success: boolean; message?: string }>('vkturn/config', payload, signal, timeoutMs)
}

export async function vkTurnAction(
  action: string,
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<import('./types').VkTurnActionResponse> {
  return apiPost<import('./types').VkTurnActionResponse>('vkturn/action', { action }, signal, timeoutMs)
}

export async function saveVkTurnAuth(
  payload: {
    token?: string
    access_token?: string
    url?: string
    user_id?: number
    auth_mode?: string
  },
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{ success: boolean; user_id?: number; user_name?: string; message?: string }> {
  return apiPost<{ success: boolean; user_id?: number; user_name?: string; message?: string }>(
    'vkturn/auth/save',
    payload,
    signal,
    timeoutMs,
  )
}

export async function logoutVkTurnAuth(
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{ success: boolean; message?: string }> {
  return apiPost<{ success: boolean; message?: string }>('vkturn/auth/logout', {}, signal, timeoutMs)
}

export async function saveVkTurnProfile(
  payload: {
    id?: string
    name?: string
    csqtt_link?: string
    peer?: string
    password?: string
    power?: number
    threads_limit?: number
    token?: string
    select?: boolean
    apply_hashes?: boolean
    auto_connect?: boolean
    cert_fingerprint?: string
  },
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{
  success: boolean
  profile?: import('./types').VkTurnProfile
  active_profile_id?: string
  auto_started?: boolean
  auto_start_hint?: string | null
  message?: string
}> {
  return apiPost('vkturn/profiles', payload, signal, timeoutMs)
}

export async function selectVkTurnProfile(
  id: string,
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{ success: boolean; active_profile_id?: string; message?: string }> {
  return apiPost('vkturn/profiles/select', { id }, signal, timeoutMs)
}

export async function deleteVkTurnProfile(
  id: string,
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{ success: boolean; active_switched?: boolean; stopped_no_profiles?: boolean; message?: string }> {
  return apiDelete(`vkturn/profiles/${encodeURIComponent(id)}`, undefined, signal, timeoutMs)
}

export async function importVkTurnSubscription(
  payload: {
    url: string
    auto_apply_hashes?: boolean
    auto_connect?: boolean
  },
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{
  success: boolean
  summary?: import('./types').VkTurnSubscriptionSummary
  auto_started?: boolean
  auto_start_hint?: string | null
  message?: string
}> {
  return apiPost('vkturn/subscriptions/import', payload, signal, timeoutMs)
}

export async function refreshVkTurnSubscription(
  id: string,
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{
  success: boolean
  summaries?: import('./types').VkTurnSubscriptionSummary[]
  errors?: Array<{ id: string; title: string; error: string }>
  message?: string
}> {
  return apiPost(`vkturn/subscriptions/${encodeURIComponent(id)}/refresh`, {}, signal, timeoutMs)
}

export async function deleteVkTurnSubscription(
  id: string,
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{
  success: boolean
  summary?: { removed_nodes: number; active_switched: boolean; stopped_no_profiles: boolean }
  message?: string
}> {
  return apiDelete(`vkturn/subscriptions/${encodeURIComponent(id)}`, undefined, signal, timeoutMs)
}

export async function resetVkTurnDeviceId(
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{
  success: boolean
  device_id?: string
  message?: string
}> {
  return apiPost('vkturn/device-id/reset', {}, signal, timeoutMs)
}

export async function checkVkTurnLinks(
  links?: string[],
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{
  success: boolean
  ok: boolean
  valid_count: number
  invalid_count: number
  unavailable_count: number
  total: number
  message?: string
}> {
  return apiPost('vkturn/check-links', links ? { links } : {}, signal, timeoutMs)
}

export interface VkTurnSubnetProbeResult {
  id: string
  title: string
  cidr: string
  tested_ip: string
  ok: boolean
  rtt_ms: number | null
}

export async function testVkTurnSubnets(
  signal?: AbortSignal,
  timeoutMs?: number,
): Promise<{
  success: boolean
  best_subnet_id?: string | null
  results: VkTurnSubnetProbeResult[]
}> {
  return apiPost('vkturn/test-subnets', {}, signal, timeoutMs)
}

