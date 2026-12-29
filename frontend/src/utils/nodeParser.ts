/**
 * Утилита парсинга ссылок прокси-нод (VLESS, VMess, Shadowsocks, Trojan, Hysteria2, TUIC)
 * и автоматической конвертации в YAML формат ядра Mihomo (Clash.Meta).
 */

export interface ParsedNodeRaw {
  name: string
  type: string
  server: string
  port: number
  uuid?: string
  password?: string
  cipher?: string
  alterId?: number
  udp?: boolean
  tls?: boolean
  sni?: string
  servername?: string
  flow?: string
  network?: string
  'client-fingerprint'?: string
  'reality-opts'?: { 'public-key': string; 'short-id': string }
  'grpc-opts'?: { 'grpc-service-name': string }
  'ws-opts'?: { path: string; headers?: { Host: string } }
  obfs?: string
  'obfs-password'?: string
  'congestion-controller'?: string
  alpn?: string[]
  [key: string]: unknown
}

export interface ParsedNode {
  name: string
  protocol: string
  yaml: string
  raw: ParsedNodeRaw
}

function safeDecodeURIComponent(str: string): string {
  try {
    return decodeURIComponent(str)
  } catch {
    return str
  }
}

function encodeUtf8Base64(str: string): string {
  const bytes = new TextEncoder().encode(str)
  let binary = ''
  for (let i = 0; i < bytes.length; i++) {
    binary += String.fromCharCode(bytes[i])
  }
  return btoa(binary)
}

function isValidPort(port: number): boolean {
  return Number.isInteger(port) && port >= 1 && port <= 65535
}

function parsePortStrict(portStr: string, defaultPort: number): number | null {
  const trimmed = portStr.trim()
  if (!trimmed) return defaultPort
  if (!/^\d+$/.test(trimmed)) return null
  const port = Number.parseInt(trimmed, 10)
  return isValidPort(port) ? port : null
}

function decodeBase64Safe(str: string): string {
  try {
    const cleaned = str.replace(/-/g, '+').replace(/_/g, '/')
    const padded = cleaned.padEnd(cleaned.length + (4 - (cleaned.length % 4)) % 4, '=')
    return decodeURIComponent(
      Array.prototype.map
        .call(atob(padded), (c: string) => '%' + ('00' + c.charCodeAt(0).toString(16)).slice(-2))
        .join('')
    )
  } catch {
    try {
      return atob(str)
    } catch {
      return ''
    }
  }
}

export function parseProxyLink(rawLink: string): ParsedNode | null {
  const link = rawLink.trim()
  if (!link) return null

  try {
    // 1. VLESS
    if (link.startsWith('vless://')) {
      return parseVless(link)
    }
    // 2. VMESS
    if (link.startsWith('vmess://')) {
      return parseVmess(link)
    }
    // 3. SHADOWSOCKS
    if (link.startsWith('ss://')) {
      return parseShadowsocks(link)
    }
    // 4. TROJAN
    if (link.startsWith('trojan://')) {
      return parseTrojan(link)
    }
    // 5. HYSTERIA2 / HY2
    if (link.startsWith('hysteria2://') || link.startsWith('hy2://')) {
      return parseHysteria2(link)
    }
    // 6. TUIC
    if (link.startsWith('tuic://')) {
      return parseTuic(link)
    }
  } catch (err) {
    const scheme = link.includes('://') ? link.slice(0, link.indexOf('://')) : 'unknown'
    const errCode = err instanceof Error ? err.name : 'ParseError'
    console.warn(`Error parsing proxy link (scheme=${scheme}, error=${errCode})`)
  }

  return null
}

export function parseMultipleLinks(text: string): ParsedNode[] {
  const lines = text.split('\n')
  const results: ParsedNode[] = []

  for (const line of lines) {
    const trimmed = line.trim()
    if (!trimmed || trimmed.startsWith('#') || trimmed.startsWith('//')) continue
    const parsed = parseProxyLink(trimmed)
    if (parsed) {
      results.push(parsed)
    }
  }

  return results
}

/**
 * Безопасный парсинг host:port с поддержкой IPv6 [::1]:port и доменных имен.
 */
function parseHostPort(hostPort: string, defaultPort = 443): { server: string; port: number } {
  const hp = hostPort.trim()
  if (!hp) return { server: '', port: defaultPort }
  const invalid = { server: '', port: 0 }

  // Case 1: Bracketed IPv6, e.g. [2001:db8::1]:8443 or [2001:db8::1]
  if (hp.startsWith('[')) {
    const closeBracketIdx = hp.indexOf(']')
    if (closeBracketIdx !== -1) {
      const server = hp.slice(1, closeBracketIdx)
      const after = hp.slice(closeBracketIdx + 1)
      if (after.startsWith(':')) {
        const port = parsePortStrict(after.slice(1), defaultPort)
        if (port === null) return invalid
        return { server, port }
      }
      return { server, port: defaultPort }
    }
  }

  // Case 2: standard host:port or bare IPv6 without brackets
  const lastColon = hp.lastIndexOf(':')
  if (lastColon === -1) {
    return { server: hp, port: defaultPort }
  }

  const firstColon = hp.indexOf(':')
  if (firstColon !== lastColon) {
    // Multiple colons: likely bare IPv6 without port
    return { server: hp, port: defaultPort }
  }

  const server = hp.slice(0, lastColon)
  const portStr = hp.slice(lastColon + 1)
  const port = parsePortStrict(portStr, defaultPort)
  if (port === null) return invalid
  return { server, port }
}

// -------------------------------------------------------------
// VLESS Parser
// -------------------------------------------------------------
function parseVless(link: string): ParsedNode | null {
  const hashIdx = link.indexOf('#')
  const name = hashIdx !== -1 ? safeDecodeURIComponent(link.slice(hashIdx + 1)) : 'VLESS Node'
  const mainPart = hashIdx !== -1 ? link.slice(8, hashIdx) : link.slice(8)

  const qIdx0 = mainPart.indexOf('?')
  const authority = qIdx0 !== -1 ? mainPart.slice(0, qIdx0) : mainPart
  const atIdx = authority.lastIndexOf('@')
  if (atIdx === -1) return null

  const uuid = mainPart.slice(0, atIdx)
  const rest = mainPart.slice(atIdx + 1)

  const qIdx = rest.indexOf('?')
  const hostPort = qIdx !== -1 ? rest.slice(0, qIdx) : rest
  const queryStr = qIdx !== -1 ? rest.slice(qIdx + 1) : ''

  const { server, port } = parseHostPort(hostPort, 443)
  if (!server || !uuid || !isValidPort(port)) return null

  const params = new URLSearchParams(queryStr)
  const security = params.get('security') || 'none'
  const type = params.get('type') || 'tcp'
  const sni = params.get('sni') || ''
  const pbk = params.get('pbk') || ''
  const sid = params.get('sid') || ''
  const fp = params.get('fp') || 'chrome'
  const flow = params.get('flow') || ''
  const serviceName = params.get('serviceName') || ''
  const path = params.get('path') || ''
  const host = params.get('host') || ''

  const node: ParsedNodeRaw = {
    name,
    type: 'vless',
    server,
    port,
    uuid,
    cipher: 'auto',
    'udp': true,
  }

  if (flow) node['flow'] = flow
  if (security === 'tls' || security === 'reality') {
    node['tls'] = true
    if (sni) node['servername'] = sni
    if (fp) node['client-fingerprint'] = fp
  }
  if (security === 'reality') {
    node['reality-opts'] = {
      'public-key': pbk,
      'short-id': sid,
    }
  }
  if (type === 'grpc') {
    node['network'] = 'grpc'
    node['grpc-opts'] = {
      'grpc-service-name': serviceName,
    }
  } else if (type === 'ws') {
    node['network'] = 'ws'
    node['ws-opts'] = {
      path: path || '/',
      headers: host ? { Host: host } : undefined,
    }
  }

  return {
    name,
    protocol: 'VLESS',
    yaml: objectToYamlNode(node),
    raw: node,
  }
}

// -------------------------------------------------------------
// VMESS Parser
// -------------------------------------------------------------
function parseVmess(link: string): ParsedNode | null {
  const b64 = link.slice(8)
  const jsonStr = decodeBase64Safe(b64)
  if (!jsonStr) return null

  const parsed: unknown = JSON.parse(jsonStr)
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return null
  const obj = parsed as Record<string, string | number | undefined>
  const str = (v: unknown): string => (v === undefined || v === null ? '' : String(v))
  const name = str(obj.ps) || 'VMess Node'
  const server = str(obj.add).trim()
  const portRaw = str(obj.port).trim()
  const port = portRaw === '' ? 443 : /^\d+$/.test(portRaw) ? Number.parseInt(portRaw, 10) : 0
  const uuid = str(obj.id).trim()
  if (!server || !uuid || !isValidPort(port)) return null
  const alterId = parseInt(str(obj.aid), 10) || 0
  const cipher = str(obj.scy) || 'auto'
  const net = str(obj.net) || 'tcp'
  const tls = obj.tls === 'tls'

  const node: ParsedNodeRaw = {
    name,
    type: 'vmess',
    server,
    port,
    uuid,
    alterId,
    cipher,
    'udp': true,
  }

  if (tls) {
    node['tls'] = true
    if (obj.sni) node['servername'] = str(obj.sni)
  }
  if (net === 'ws') {
    node['network'] = 'ws'
    node['ws-opts'] = {
      path: str(obj.path) || '/',
      headers: obj.host ? { Host: str(obj.host) } : undefined,
    }
  } else if (net === 'grpc') {
    node['network'] = 'grpc'
    node['grpc-opts'] = {
      'grpc-service-name': str(obj.path),
    }
  }

  return {
    name,
    protocol: 'VMess',
    yaml: objectToYamlNode(node),
    raw: node,
  }
}

// -------------------------------------------------------------
// Shadowsocks Parser
// -------------------------------------------------------------
function parseShadowsocks(link: string): ParsedNode | null {
  const hashIdx = link.indexOf('#')
  const name = hashIdx !== -1 ? safeDecodeURIComponent(link.slice(hashIdx + 1)) : 'SS Node'
  const mainPart = hashIdx !== -1 ? link.slice(5, hashIdx) : link.slice(5)

  let cipher = ''
  let password = ''
  let server = ''
  let port = 8388

  if (mainPart.includes('@')) {
    const at = mainPart.lastIndexOf('@')
    const userinfo = mainPart.slice(0, at)
    const hostport = mainPart.slice(at + 1)
    const decodedUser = decodeBase64Safe(userinfo) || safeDecodeURIComponent(userinfo)
    const colonIdx = decodedUser.indexOf(':')
    if (colonIdx === -1) return null
    cipher = decodedUser.slice(0, colonIdx)
    password = decodedUser.slice(colonIdx + 1)
    const cleanHp = hostport.split('?')[0].split('/')[0]
    const hp = parseHostPort(cleanHp, 8388)
    server = hp.server
    port = hp.port
  } else {
    const decoded = decodeBase64Safe(mainPart)
    if (decoded.includes('@')) {
      const at = decoded.lastIndexOf('@')
      const userinfo = decoded.slice(0, at)
      const hostport = decoded.slice(at + 1)
      const colonIdx = userinfo.indexOf(':')
      if (colonIdx === -1) return null
      cipher = userinfo.slice(0, colonIdx)
      password = userinfo.slice(colonIdx + 1)
      const cleanHp = hostport.split('?')[0].split('/')[0]
      const hp = parseHostPort(cleanHp, 8388)
      server = hp.server
      port = hp.port
    }
  }

  if (!server || !cipher || !isValidPort(port)) return null

  const node: ParsedNodeRaw = {
    name,
    type: 'ss',
    server,
    port,
    cipher,
    password,
    'udp': true,
  }

  return {
    name,
    protocol: 'Shadowsocks',
    yaml: objectToYamlNode(node),
    raw: node,
  }
}

// -------------------------------------------------------------
// Trojan Parser
// -------------------------------------------------------------
function parseTrojan(link: string): ParsedNode | null {
  const hashIdx = link.indexOf('#')
  const name = hashIdx !== -1 ? safeDecodeURIComponent(link.slice(hashIdx + 1)) : 'Trojan Node'
  const mainPart = hashIdx !== -1 ? link.slice(9, hashIdx) : link.slice(9)

  const qIdx0 = mainPart.indexOf('?')
  const atIdx = (qIdx0 !== -1 ? mainPart.slice(0, qIdx0) : mainPart).lastIndexOf('@')
  if (atIdx === -1) return null

  const password = safeDecodeURIComponent(mainPart.slice(0, atIdx))
  const rest = mainPart.slice(atIdx + 1)
  const qIdx = rest.indexOf('?')
  const hostPort = qIdx !== -1 ? rest.slice(0, qIdx) : rest
  const queryStr = qIdx !== -1 ? rest.slice(qIdx + 1) : ''

  const { server, port } = parseHostPort(hostPort, 443)
  if (!server || !isValidPort(port)) return null
  const params = new URLSearchParams(queryStr)
  const sni = params.get('sni') || params.get('peer') || ''

  const node: ParsedNodeRaw = {
    name,
    type: 'trojan',
    server,
    port,
    password,
    'udp': true,
  }
  if (sni) node['sni'] = sni

  return {
    name,
    protocol: 'Trojan',
    yaml: objectToYamlNode(node),
    raw: node,
  }
}

// -------------------------------------------------------------
// Hysteria2 Parser
// -------------------------------------------------------------
function parseHysteria2(link: string): ParsedNode | null {
  const prefix = link.startsWith('hy2://') ? 'hy2://' : 'hysteria2://'
  const hashIdx = link.indexOf('#')
  const name = hashIdx !== -1 ? safeDecodeURIComponent(link.slice(hashIdx + 1)) : 'Hysteria2 Node'
  const mainPart = hashIdx !== -1 ? link.slice(prefix.length, hashIdx) : link.slice(prefix.length)

  const qIdx0 = mainPart.indexOf('?')
  const atIdx = (qIdx0 !== -1 ? mainPart.slice(0, qIdx0) : mainPart).lastIndexOf('@')
  if (atIdx === -1) return null

  const auth = safeDecodeURIComponent(mainPart.slice(0, atIdx))
  const rest = mainPart.slice(atIdx + 1)
  const qIdx = rest.indexOf('?')
  const hostPort = qIdx !== -1 ? rest.slice(0, qIdx) : rest
  const queryStr = qIdx !== -1 ? rest.slice(qIdx + 1) : ''

  const { server, port } = parseHostPort(hostPort, 443)
  if (!server || !isValidPort(port)) return null
  const params = new URLSearchParams(queryStr)
  const sni = params.get('sni') || ''
  const obfs = params.get('obfs') || ''
  const obfsPassword = params.get('obfs-password') || ''

  const node: ParsedNodeRaw = {
    name,
    type: 'hysteria2',
    server,
    port,
    password: auth,
  }
  if (sni) node['sni'] = sni
  if (obfs) {
    node['obfs'] = obfs
    if (obfsPassword) node['obfs-password'] = obfsPassword
  }

  return {
    name,
    protocol: 'Hysteria2',
    yaml: objectToYamlNode(node),
    raw: node,
  }
}

// -------------------------------------------------------------
// TUIC Parser
// -------------------------------------------------------------
function parseTuic(link: string): ParsedNode | null {
  const hashIdx = link.indexOf('#')
  const name = hashIdx !== -1 ? safeDecodeURIComponent(link.slice(hashIdx + 1)) : 'TUIC Node'
  const mainPart = hashIdx !== -1 ? link.slice(7, hashIdx) : link.slice(7)

  const qIdx0 = mainPart.indexOf('?')
  const atIdx = (qIdx0 !== -1 ? mainPart.slice(0, qIdx0) : mainPart).lastIndexOf('@')
  if (atIdx === -1) return null

  const userpass = mainPart.slice(0, atIdx)
  const rest = mainPart.slice(atIdx + 1)
  const qIdx = rest.indexOf('?')
  const hostPort = qIdx !== -1 ? rest.slice(0, qIdx) : rest
  const queryStr = qIdx !== -1 ? rest.slice(qIdx + 1) : ''

  const colonIdx = userpass.indexOf(':')
  const uuid = safeDecodeURIComponent(colonIdx !== -1 ? userpass.slice(0, colonIdx) : userpass)
  const password = safeDecodeURIComponent(colonIdx !== -1 ? userpass.slice(colonIdx + 1) : '')
  const { server, port } = parseHostPort(hostPort, 443)
  if (!server || !uuid || !isValidPort(port)) return null
  const params = new URLSearchParams(queryStr)
  const sni = params.get('sni') || ''
  const congestion = params.get('congestion_control') || 'bbr'
  const alpn = params.get('alpn') || ''

  const node: ParsedNodeRaw = {
    name,
    type: 'tuic',
    server,
    port,
    uuid,
    password: password || '',
    'congestion-controller': congestion,
  }
  if (sni) node['sni'] = sni
  if (alpn) {
    node['alpn'] = alpn.split(',').map((s) => s.trim()).filter(Boolean)
  }

  return {
    name,
    protocol: 'TUIC',
    yaml: objectToYamlNode(node),
    raw: node,
  }
}

// -------------------------------------------------------------
// YAML Formatter
// -------------------------------------------------------------
function objectToYamlNode(obj: Record<string, unknown>): string {
  const lines: string[] = []
  const keys = Object.keys(obj)

  lines.push(`  - name: ${JSON.stringify(String(obj.name))}`)
  for (const k of keys) {
    if (k === 'name') continue
    const val = obj[k]
    if (val === undefined || val === null) continue

    if (typeof val === 'object' && !Array.isArray(val)) {
      lines.push(`    ${k}:`)
      const valRec = val as Record<string, unknown>
      for (const subk of Object.keys(valRec)) {
        const subval = valRec[subk]
        if (subval !== undefined && subval !== null) {
          if (typeof subval === 'object') {
            lines.push(`      ${subk}:`)
            const subRec = subval as Record<string, unknown>
            for (const h of Object.keys(subRec)) {
              lines.push(`        ${h}: ${JSON.stringify(String(subRec[h]))}`)
            }
          } else {
            lines.push(`      ${subk}: ${JSON.stringify(String(subval))}`)
          }
        }
      }
    } else if (Array.isArray(val)) {
      lines.push(`    ${k}: [${val.map((v) => JSON.stringify(String(v))).join(', ')}]`)
    } else if (typeof val === 'boolean' || typeof val === 'number') {
      lines.push(`    ${k}: ${val}`)
    } else {
      lines.push(`    ${k}: ${JSON.stringify(String(val))}`)
    }
  }

  return lines.join('\n')
}

/**
 * Экспорт параметров сервера в стандартную URI-ссылку подключения (VLESS, VMess, SS, Trojan, Hysteria2, TUIC)
 */
export function exportServerToLink(server: {
  name: string
  protocol: string
  host: string
  port: number
  resolved_ip?: string | null
  raw?: Record<string, unknown>
}): string {
  const name = encodeURIComponent(server.name)
  const raw: Record<string, unknown> = server.raw || {}
  const asStr = (v: unknown): string => (v === undefined || v === null ? '' : String(v))
  const asObj = (v: unknown): Record<string, unknown> | undefined =>
    typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : undefined
  let rawHost = (server.host || '').trim()
  if (/[^\x21-\x7E]|\s/.test(rawHost)) {
    if (raw.server && !/[^\x21-\x7E]|\s/.test(asStr(raw.server).trim())) {
      rawHost = asStr(raw.server).trim()
    } else if (server.resolved_ip && !/[^\x21-\x7E]|\s/.test(server.resolved_ip.trim())) {
      rawHost = server.resolved_ip.trim()
    } else if (raw.servername && !/[^\x21-\x7E]|\s/.test(asStr(raw.servername).trim())) {
      rawHost = asStr(raw.servername).trim()
    } else if (raw.sni && !/[^\x21-\x7E]|\s/.test(asStr(raw.sni).trim())) {
      rawHost = asStr(raw.sni).trim()
    } else {
      rawHost = '127.0.0.1'
    }
  }
  const host = rawHost.includes(':') && !rawHost.startsWith('[') ? `[${rawHost}]` : rawHost
  const port = Number(server.port) > 0 ? Number(server.port) : (Number(raw.port) || 443)
  const proto = (server.protocol || '').toLowerCase()
  const rawType = asStr(raw.type).toLowerCase()

  if (proto === 'vless' || rawType === 'vless') {
    const uuid = asStr(raw.uuid) || '00000000-0000-0000-0000-000000000000'
    const realityOpts = asObj(raw['reality-opts'])
    const wsOpts = asObj(raw['ws-opts'])
    const wsHeaders = asObj(wsOpts?.headers)
    const grpcOpts = asObj(raw['grpc-opts'])
    const security = raw.tls ? (realityOpts ? 'reality' : 'tls') : (asStr(raw.security) || 'none')
    const sni = asStr(raw.servername) || asStr(raw.sni)
    const flow = asStr(raw.flow)
    const network = asStr(raw.network) || 'tcp'
    const pbk = asStr(realityOpts?.['public-key'])
    const sid = asStr(realityOpts?.['short-id'])
    const fp = asStr(raw['client-fingerprint']) || 'chrome'

    let query = `security=${security}&type=${network}`
    if (sni) query += `&sni=${encodeURIComponent(sni)}`
    if (flow) query += `&flow=${encodeURIComponent(flow)}`
    if (pbk) query += `&pbk=${encodeURIComponent(pbk)}`
    if (sid) query += `&sid=${encodeURIComponent(sid)}`
    if (fp) query += `&fp=${encodeURIComponent(fp)}`

    if (network === 'ws' || wsOpts) {
      const wsPath = asStr(wsOpts?.path)
      const wsHost = asStr(wsHeaders?.Host) || asStr(wsHeaders?.host) || asStr(wsOpts?.host)
      if (wsPath) query += `&path=${encodeURIComponent(wsPath)}`
      if (wsHost) query += `&host=${encodeURIComponent(wsHost)}`
    } else if (network === 'grpc' || grpcOpts) {
      const grpcServiceName = asStr(grpcOpts?.['grpc-service-name']) || asStr(grpcOpts?.serviceName)
      if (grpcServiceName) query += `&serviceName=${encodeURIComponent(grpcServiceName)}`
    }

    return `vless://${uuid}@${host}:${port}?${query}#${name}`
  }

  if (proto === 'vmess' || rawType === 'vmess') {
    const wsOpts = asObj(raw['ws-opts'])
    const vmessObj = {
      v: '2',
      ps: server.name,
      add: host,
      port: port,
      id: asStr(raw.uuid) || '00000000-0000-0000-0000-000000000000',
      aid: raw.alterId !== undefined && raw.alterId !== null ? raw.alterId : '0',
      net: asStr(raw.network) || 'tcp',
      type: 'none',
      host: asStr(raw.servername) || asStr(raw.sni),
      path: asStr(wsOpts?.path),
      tls: raw.tls ? 'tls' : '',
    }
    return `vmess://${encodeUtf8Base64(JSON.stringify(vmessObj))}`
  }

  if (proto === 'shadowsocks' || proto === 'ss' || rawType === 'ss') {
    const cipher = asStr(raw.cipher) || 'chacha20-ietf-poly1305'
    const password = asStr(raw.password) || 'password'
    const userinfo = encodeUtf8Base64(`${cipher}:${password}`)
    return `ss://${userinfo}@${host}:${port}#${name}`
  }

  if (proto === 'trojan' || rawType === 'trojan') {
    const password = asStr(raw.password) || 'password'
    const sni = asStr(raw.servername) || asStr(raw.sni)
    return `trojan://${encodeURIComponent(password)}@${host}:${port}?security=tls&sni=${encodeURIComponent(sni)}#${name}`
  }

  if (proto === 'hysteria2' || proto === 'hy2' || rawType === 'hysteria2') {
    const auth = asStr(raw.password) || asStr(raw.auth)
    const sni = asStr(raw.servername) || asStr(raw.sni)
    const params = new URLSearchParams()
    if (sni) params.set('sni', sni)
    if (raw.obfs) params.set('obfs', asStr(raw.obfs))
    if (raw['obfs-password']) params.set('obfs-password', asStr(raw['obfs-password']))
    return `hysteria2://${encodeURIComponent(auth)}@${host}:${port}?${params.toString()}#${name}`
  }

  if (proto === 'tuic' || rawType === 'tuic') {
    const uuid = asStr(raw.uuid)
    const password = asStr(raw.password)
    const sni = asStr(raw.servername) || asStr(raw.sni)
    const congestion = asStr(raw['congestion-controller']) || asStr(raw.congestion_control) || 'bbr'
    const alpn = Array.isArray(raw.alpn) ? raw.alpn.map((a) => asStr(a)).join(',') : asStr(raw.alpn)
    const userinfo = password ? `${encodeURIComponent(uuid)}:${encodeURIComponent(password)}` : encodeURIComponent(uuid)
    const params = new URLSearchParams()
    if (congestion) params.set('congestion_control', congestion)
    if (alpn) params.set('alpn', alpn)
    if (sni) params.set('sni', sni)
    const qs = params.toString() ? `?${params.toString()}` : ''
    return `tuic://${userinfo}@${host}:${port}${qs}#${name}`
  }

  return `${proto}://${host}:${port}#${name}`
}

