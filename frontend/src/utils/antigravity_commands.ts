export interface CommandLocationEnv {
  hostname?: string
  host?: string
  port?: string
}

const SAFE_HOST_RE = /^(?:[a-zA-Z0-9](?:[a-zA-Z0-9.-]{0,253}[a-zA-Z0-9])?|\[[0-9a-fA-F:]+\])$/
const SAFE_HOST_PORT_RE = /^([a-zA-Z0-9](?:[a-zA-Z0-9.-]{0,253}[a-zA-Z0-9])?|\[[0-9a-fA-F:]+\])(?::(\d{1,5}))?$/

function sanitizeHost(value?: string | null): string | null {
  if (typeof value !== 'string') return null
  const trimmed = value.trim()
  if (!trimmed || !SAFE_HOST_RE.test(trimmed)) return null
  return trimmed
}

function sanitizePortNumber(value?: string | number | null): number | null {
  if (value === undefined || value === null || value === '') return null
  const str = String(value).trim()
  if (!/^\d{1,5}$/.test(str)) return null
  const num = Number(str)
  if (!Number.isInteger(num) || num < 1 || num > 65535) return null
  return num
}

function sanitizeHostPort(value?: string | null): string | null {
  if (typeof value !== 'string') return null
  const trimmed = value.trim()
  const match = SAFE_HOST_PORT_RE.exec(trimmed)
  if (!match) return null
  const host = match[1]
  const portPart = match[2]
  if (portPart !== undefined) {
    const port = sanitizePortNumber(portPart)
    if (port === null) return null
    return `${host}:${port}`
  }
  return host
}

function isLoopbackHost(host: string): boolean {
  const lower = host.toLowerCase()
  return lower === 'localhost' || lower === '127.0.0.1' || lower === '[::1]' || lower === '::1'
}

export function computeAntigravityParams(
  statusRouterIp?: string | null,
  loc?: CommandLocationEnv,
  proxyPort: number = 53129
) {
  const rawHostname = loc?.hostname ?? (typeof window !== 'undefined' ? window.location.hostname : '')
  const rawHost = loc?.host ?? (typeof window !== 'undefined' ? window.location.host : '')
  const rawPort = loc?.port ?? (typeof window !== 'undefined' ? window.location.port : '')

  const safeStatusIp = sanitizeHost(statusRouterIp)
  const safeRawHostname = sanitizeHost(rawHostname)
  const safeRawHost = sanitizeHostPort(rawHost)
  const safeRawPort = sanitizePortNumber(rawPort)
  const safeProxyPort = sanitizePortNumber(proxyPort) ?? 53129

  const routerIp =
    safeStatusIp ||
    (safeRawHostname && !isLoopbackHost(safeRawHostname)
      ? safeRawHostname
      : (safeRawHostname || '192.168.1.1'))

  const hostOnlyFromRawHost = safeRawHost ? safeRawHost.replace(/:\d+$/, '') : null
  const isLocalOrigin = Boolean(
    (safeRawHostname && isLoopbackHost(safeRawHostname)) ||
    (hostOnlyFromRawHost && isLoopbackHost(hostOnlyFromRawHost))
  )

  const patchHost =
    isLocalOrigin && safeStatusIp
      ? `${safeStatusIp}:${safeRawPort ?? 1001}`
      : (safeRawHost || `${routerIp}:${safeRawPort ?? 1001}`)

  const patchCommandPs = `irm http://${patchHost}/patch | iex`
  const patchCommandCmd = `powershell -ExecutionPolicy Bypass -Command "irm http://${patchHost}/patch | iex"`
  const proxyUrl = `http://${routerIp}:${safeProxyPort}`

  return {
    routerIp,
    patchHost,
    patchCommandPs,
    patchCommandCmd,
    proxyUrl,
    envCmd: `set AG_LS_PROXY=${proxyUrl}`,
    envPs: `$env:AG_LS_PROXY="${proxyUrl}"`,
    envSh: `export AG_LS_PROXY="${proxyUrl}"`,
  }
}
