export interface DashPingPoint {
  ms: number
  ok: boolean
}

export function calcJitter(history: number[]): number {
  const valid = history.filter((n) => typeof n === 'number' && Number.isFinite(n) && n >= 0)
  if (valid.length < 2) return 0
  let sum = 0
  for (let i = 1; i < valid.length; i++) {
    sum += Math.abs(valid[i] - valid[i - 1])
  }
  return Math.round(sum / (valid.length - 1))
}

export function getJitterColor(jitter: number, pointsCount: number): string {
  if (pointsCount < 2) return 'var(--muted)'
  if (jitter > 25) return '#ef4444'
  if (jitter > 10) return '#eab308'
  return '#22c55e'
}

const MAX_PING_HISTORY_SERVERS = 20
const MAX_PING_HISTORY_POINTS = 120
const SERVER_PING_PREFIX = 'xr_pings_'
const SERVER_PING_LRU_KEY = 'xr_pings__lru'
const DASH_PING_PREFIX = 'xr_dash_pings_'
const DASH_PING_LRU_KEY = 'xr_dash_pings__lru'

function sanitizePingNumbers(items: unknown[]): number[] {
  const valid = items.filter((v): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0)
  return valid.length > MAX_PING_HISTORY_POINTS ? valid.slice(-MAX_PING_HISTORY_POINTS) : valid
}

function sanitizeDashPingPoints(items: unknown[]): DashPingPoint[] {
  const valid: DashPingPoint[] = []
  for (const item of items) {
    if (typeof item !== 'object' || item === null) continue
    const rec = item as Record<string, unknown>
    if (typeof rec.ms === 'number' && Number.isFinite(rec.ms) && rec.ms >= 0 && typeof rec.ok === 'boolean') {
      valid.push({ ms: rec.ms, ok: rec.ok })
    }
  }
  return valid.length > MAX_PING_HISTORY_POINTS ? valid.slice(-MAX_PING_HISTORY_POINTS) : valid
}

function readLruKeys(storage: Storage, prefix: string, lruKey: string): string[] {
  let keys: string[] = []
  try {
    const raw = storage.getItem(lruKey)
    if (raw) {
      const parsed = JSON.parse(raw)
      if (Array.isArray(parsed)) {
        keys = parsed.filter((item): item is string => typeof item === 'string' && item.length > 0)
      }
    }
  } catch {
    keys = []
  }

  try {
    const seen = new Set(keys)
    for (let i = 0; i < storage.length; i++) {
      const k = storage.key(i)
      if (k && k.startsWith(prefix) && k !== lruKey) {
        const id = k.slice(prefix.length)
        if (id && !seen.has(id)) {
          seen.add(id)
          keys.unshift(id)
        }
      }
    }
  } catch {
    /* ignore storage enumeration errors */
  }
  return keys
}

function recordLruAndEvict(
  serverId: string,
  prefix: string,
  lruKey: string,
  storages: Storage[],
): void {
  const primary = storages[0]
  if (!primary) return
  const next = readLruKeys(primary, prefix, lruKey).filter((id) => id !== serverId)
  next.push(serverId)
  while (next.length > MAX_PING_HISTORY_SERVERS) {
    const oldest = next.shift()
    if (oldest) {
      for (const s of storages) {
        try {
          s.removeItem(`${prefix}${oldest}`)
        } catch {
          /* ignore */
        }
      }
    }
  }
  const serializedLru = JSON.stringify(next)
  for (const s of storages) {
    try {
      s.setItem(lruKey, serializedLru)
    } catch {
      /* ignore */
    }
  }
}

export function loadServerPingHistory(serverId: string): number[] {
  try {
    const raw = sessionStorage.getItem(`${SERVER_PING_PREFIX}${serverId}`)
    if (!raw) return []
    const parsed: unknown = JSON.parse(raw)
    return Array.isArray(parsed) ? sanitizePingNumbers(parsed) : []
  } catch {
    return []
  }
}

export function saveServerPingHistory(serverId: string, history: number[]): void {
  try {
    const sanitized = sanitizePingNumbers(history)
    recordLruAndEvict(serverId, SERVER_PING_PREFIX, SERVER_PING_LRU_KEY, [sessionStorage])
    sessionStorage.setItem(`${SERVER_PING_PREFIX}${serverId}`, JSON.stringify(sanitized))
  } catch {
    // ignore storage errors
  }
}

export function loadDashPingHistory(serverId: string): DashPingPoint[] {
  try {
    const raw =
      localStorage.getItem(`${DASH_PING_PREFIX}${serverId}`) ||
      sessionStorage.getItem(`${DASH_PING_PREFIX}${serverId}`)
    if (!raw) return []
    const parsed: unknown = JSON.parse(raw)
    return Array.isArray(parsed) ? sanitizeDashPingPoints(parsed) : []
  } catch {
    return []
  }
}

export function saveDashPingHistory(serverId: string, history: DashPingPoint[]): void {
  try {
    const sanitized = sanitizeDashPingPoints(history)
    recordLruAndEvict(serverId, DASH_PING_PREFIX, DASH_PING_LRU_KEY, [localStorage])
    localStorage.setItem(`${DASH_PING_PREFIX}${serverId}`, JSON.stringify(sanitized))
  } catch {
    // ignore storage errors
  }
}
