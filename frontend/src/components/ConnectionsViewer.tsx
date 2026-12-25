import { useEffect, useState, useRef, useCallback, useMemo } from 'react'
import { apiGet, apiPost, apiDelete } from '../api'
import { ToggleSwitch } from './ui/ToggleSwitch'
import { HelpTip } from './ui/HelpTip'
import {
  IconActivity,
  IconCheck,
  IconDevices,
  IconPlus,
  IconRefresh,
  IconRoute,
  IconShield,
  IconStop,
  IconTrash,
  IconZap,
} from './ui/Icons'

export interface ConnectionMetadata {
  network: string
  type: string
  sourceIP: string
  sourcePort: string
  destinationIP: string
  destinationPort: string
  host: string
  dnsMode?: string
  processPath?: string
}

export interface ConnectionItem {
  id: string
  metadata: ConnectionMetadata
  upload: number
  download: number
  start: string
  chains: string[]
  rule: string
  rulePayload: string
  isClosed?: boolean
  closedAt?: number
}

interface ConnectionsResponse {
  downloadTotal: number
  uploadTotal: number
  connections: ConnectionItem[]
}

interface ConnectionsViewerProps {
  notify: (msg: string, error?: boolean) => void
}

interface ForceProxyModalState {
  isOpen: boolean
  connectionId?: string
  rawHost: string
  targetDomain: string
  rootDomain: string
  fullHost: string
  clientIp: string
  clientName?: string
  scope: 'global' | 'device'
  closeCurrent: boolean
  submitting: boolean
}

function formatBytes(bytes: number): string {
  if (!bytes || bytes < 0) return '0 B'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`
}

export interface ParsedHostPort {
  host: string
  port: string | null
  isIp: boolean
  ipVersion: 4 | 6 | null
}

function isValidIPv4(s: string): boolean {
  const parts = s.split('.')
  if (parts.length !== 4) return false
  return parts.every((p) => {
    if (!/^\d{1,3}$/.test(p)) return false
    const n = Number(p)
    return n >= 0 && n <= 255
  })
}

function isLikelyIPv6(s: string): boolean {
  if (!s.includes(':')) return false
  const noZone = s.split('%')[0]
  return /^[0-9a-fA-F:]+$/.test(noZone)
}

/**
 * Корректный разбор host[:port], включая IPv4, IPv6 [2a00::1]:443, [2a00::1], bare IPv6 2a00::1
 */
export function parseHostPort(rawHost: string): ParsedHostPort {
  const trimmed = (rawHost || '').trim().toLowerCase()
  if (!trimmed) return { host: '', port: null, isIp: false, ipVersion: null }

  if (trimmed.startsWith('[')) {
    const closeIdx = trimmed.indexOf(']')
    if (closeIdx !== -1) {
      const inner = trimmed.slice(1, closeIdx)
      const rest = trimmed.slice(closeIdx + 1)
      const port = rest.startsWith(':') && /^\d+$/.test(rest.slice(1)) ? rest.slice(1) : null
      const isV6 = isLikelyIPv6(inner)
      return {
        host: inner,
        port,
        isIp: isV6,
        ipVersion: isV6 ? 6 : null,
      }
    }
  }

  const firstColon = trimmed.indexOf(':')
  const lastColon = trimmed.lastIndexOf(':')
  if (firstColon !== -1 && firstColon !== lastColon) {
    // Несколько двоеточий без скобок — голый IPv6 без порта
    const isV6 = isLikelyIPv6(trimmed)
    return { host: trimmed, port: null, isIp: isV6, ipVersion: isV6 ? 6 : null }
  }

  let host = trimmed
  let port: string | null = null
  if (lastColon !== -1) {
    const maybePort = trimmed.slice(lastColon + 1)
    if (/^\d+$/.test(maybePort)) {
      host = trimmed.slice(0, lastColon)
      port = maybePort
    } else if (isLikelyIPv6(trimmed)) {
      return { host: trimmed, port: null, isIp: true, ipVersion: 6 }
    } else {
      host = trimmed.slice(0, lastColon)
    }
  }

  if (isValidIPv4(host)) {
    return { host, port, isIp: true, ipVersion: 4 }
  }
  if (isLikelyIPv6(host)) {
    return { host, port, isIp: true, ipVersion: 6 }
  }

  return { host, port, isIp: false, ipVersion: null }
}

const KNOWN_MULTI_PART_TLDS = new Set([
  // UK
  'co.uk', 'org.uk', 'me.uk', 'ac.uk', 'gov.uk', 'net.uk', 'ltd.uk', 'plc.uk', 'sch.uk',
  // RU / CIS
  'com.ru', 'org.ru', 'net.ru', 'msk.ru', 'spb.ru', 'gov.ru', 'edu.ru', 'pp.ru',
  'com.ua', 'net.ua', 'org.ua', 'kiev.ua', 'kh.ua', 'dp.ua', 'od.ua', 'lviv.ua',
  'com.by', 'gov.by', 'mil.by', 'com.kz', 'org.kz', 'edu.kz', 'gov.kz',
  // Asia-Pacific & others
  'com.au', 'net.au', 'org.au', 'edu.au', 'gov.au', 'asn.au', 'id.au',
  'co.kr', 'or.kr', 'ne.kr', 're.kr', 'pe.kr', 'go.kr', 'ac.kr',
  'com.cn', 'net.cn', 'org.cn', 'gov.cn', 'edu.cn', 'ac.cn',
  'co.jp', 'ne.jp', 'or.jp', 'ac.jp', 'ad.jp', 'ed.jp', 'go.jp', 'gr.jp', 'lg.jp',
  'com.br', 'net.br', 'org.br', 'gov.br', 'edu.br', 'emp.br',
  'com.tr', 'net.tr', 'org.tr', 'gov.tr', 'edu.tr', 'bel.tr', 'web.tr',
  'co.il', 'org.il', 'net.il', 'ac.il', 'gov.il',
  'co.in', 'net.in', 'org.in', 'gov.in', 'ac.in', 'res.in', 'gen.in', 'firm.in', 'ind.in',
  'co.nz', 'net.nz', 'org.nz', 'govt.nz', 'ac.nz',
  'co.za', 'org.za', 'net.za', 'gov.za', 'ac.za',
  'com.sg', 'org.sg', 'net.sg', 'edu.sg', 'gov.sg',
  'com.hk', 'org.hk', 'net.hk', 'edu.hk', 'gov.hk', 'idv.hk',
  'com.tw', 'org.tw', 'net.tw', 'edu.tw', 'gov.tw',
  'com.mx', 'org.mx', 'net.mx', 'edu.mx', 'gob.mx',
  'com.ar', 'org.ar', 'net.ar', 'gob.ar', 'edu.ar',
  'com.pl', 'net.pl', 'org.pl', 'edu.pl', 'gov.pl',
  'co.id', 'or.id', 'web.id', 'go.id', 'ac.id',
  'co.th', 'in.th', 'ac.th', 'go.th', 'or.th', 'net.th',
  'com.vn', 'net.vn', 'org.vn', 'edu.vn', 'gov.vn',
  'com.my', 'net.my', 'org.my', 'edu.my', 'gov.my',
  'com.ph', 'net.ph', 'org.ph', 'gov.ph', 'edu.ph',
  'com.eg', 'edu.eg', 'gov.eg', 'net.eg', 'org.eg',
  'com.sa', 'net.sa', 'org.sa', 'edu.sa', 'gov.sa',
  'co.ae', 'net.ae', 'org.ae', 'gov.ae', 'ac.ae',
  'com.ng', 'org.ng', 'gov.ng', 'edu.ng', 'net.ng',
])

const SHARED_HOSTING_SUFFIXES = [
  'github.io',
  'githubusercontent.com',
  'gitlab.io',
  'pages.dev',
  'workers.dev',
  'cloudfront.net',
  'amazonaws.com',
  's3.amazonaws.com',
  'execute-api.amazonaws.com',
  'appspot.com',
  'web.app',
  'firebaseapp.com',
  'vercel.app',
  'netlify.app',
  'herokuapp.com',
  'azurewebsites.net',
  'cloudapp.azure.com',
  'akamaihd.net',
  'akamaized.net',
  'fastly.net',
  'edgekey.net',
  'edgesuite.net',
  'fly.dev',
  'render.com',
  'onrender.com',
  'railway.app',
  'surge.sh',
  'glitch.me',
  'repl.co',
  'pythonanywhere.com',
  'duckdns.org',
  'no-ip.org',
  'ddns.net',
  'blogspot.com',
  'wordpress.com',
  'tumblr.com',
  'wixsite.com',
  'myshopify.com',
]

/**
 * Вычисляет регистрируемый домен (или полное имя для общих хостингов).
 * Возвращает null для IPv4/IPv6 и пустого ввода.
 */
export function registrableDomain(rawHost: string): string | null {
  const { host, isIp } = parseHostPort(rawHost)
  if (!host || isIp) return null

  const normalized = host.replace(/\.+$/, '')
  if (!normalized) return null

  for (const suffix of SHARED_HOSTING_SUFFIXES) {
    if (normalized === suffix || normalized.endsWith(`.${suffix}`)) {
      return normalized
    }
  }

  const parts = normalized.split('.').filter(Boolean)
  if (parts.length <= 2) return normalized

  const lastTwo = parts.slice(-2).join('.')
  if (KNOWN_MULTI_PART_TLDS.has(lastTwo)) {
    return parts.length >= 3 ? parts.slice(-3).join('.') : normalized
  }

  return lastTwo
}

/**
 * Очистка и извлечение корневого и полного домена из хоста соединения
 */
export function extractCleanDomain(rawHost: string): { host: string; rootDomain: string; isIp: boolean } {
  const { host, isIp } = parseHostPort(rawHost)
  if (!host) return { host: '', rootDomain: '', isIp: false }
  if (isIp) {
    return { host, rootDomain: host, isIp: true }
  }
  const rootDomain = registrableDomain(host) || host
  return { host, rootDomain, isIp: false }
}

export function detectAppFromConn(c: ConnectionItem): { name: string; icon: string; category: string } {
  const host = (c.metadata.host || c.metadata.destinationIP || '').toLowerCase()
  const proc = (c.metadata.processPath || '').toLowerCase()

  if (proc.includes('telegram') || host.includes('telegram') || host.includes('t.me') || host.includes('telesco.pe')) {
    return { name: 'Telegram', icon: '✈️', category: 'Мессенджеры' }
  }
  if (proc.includes('discord') || host.includes('discord') || host.includes('discordapp') || host.includes('discord.gg')) {
    return { name: 'Discord', icon: '💬', category: 'Мессенджеры' }
  }
  if (proc.includes('youtube') || host.includes('youtube') || host.includes('googlevideo') || host.includes('ytimg')) {
    return { name: 'YouTube', icon: '▶️', category: 'Медиа & Видео' }
  }
  if (host.includes('openai') || host.includes('chatgpt') || host.includes('anthropic') || host.includes('claude') || host.includes('gemini') || host.includes('generativelanguage')) {
    return { name: 'AI / ChatGPT & Claude', icon: '🤖', category: 'Искусственный интеллект' }
  }
  if (proc.includes('steam') || host.includes('steam') || host.includes('valve') || host.includes('epicgames') || host.includes('riotgames') || host.includes('playstation') || host.includes('xbox')) {
    return { name: 'Игры & Платформы', icon: '🎮', category: 'Гейминг' }
  }
  if (proc.includes('github') || host.includes('github') || host.includes('gitlab') || host.includes('npmjs') || host.includes('docker')) {
    return { name: 'GitHub & Разработка', icon: '🐙', category: 'Разработка' }
  }
  if (host.includes('netflix') || host.includes('spotify') || host.includes('twitch') || host.includes('tiktok') || host.includes('instagram') || host.includes('facebook') || host.includes('twitter') || host.includes('x.com')) {
    return { name: 'Медиа & Стриминг', icon: '🎬', category: 'Медиа & Видео' }
  }
  if (host.includes('apple') || host.includes('icloud') || host.includes('aaplimg') || host.includes('mzstatic')) {
    return { name: 'Apple Services', icon: '🍎', category: 'Экосистемы' }
  }
  if (host.includes('microsoft') || host.includes('windowsupdate') || host.includes('live.com') || host.includes('office')) {
    return { name: 'Microsoft / Windows', icon: '🪟', category: 'Экосистемы' }
  }
  if (host.includes('google') || host.includes('gstatic') || host.includes('1e100')) {
    return { name: 'Google Services', icon: '🔍', category: 'Поиск & Сервисы' }
  }
  if (host.startsWith('192.168.') || host.startsWith('10.') || host.startsWith('172.16.') || host.includes('keenetic') || host.includes('local')) {
    return { name: 'Локальная сеть / Keenetic', icon: '📡', category: 'LAN' }
  }

  const { rootDomain } = extractCleanDomain(host)
  return { name: rootDomain || host || 'Прочий трафик', icon: '🌐', category: 'Веб-трафик' }
}

export default function ConnectionsViewer({ notify }: ConnectionsViewerProps) {
  const [connections, setConnections] = useState<ConnectionItem[]>([])
  const [closedConnections, setClosedConnections] = useState<ConnectionItem[]>([])
  const [downloadTotal, setDownloadTotal] = useState(0)
  const [uploadTotal, setUploadTotal] = useState(0)
  const [loading, setLoading] = useState(true)
  const [autoRefresh, setAutoRefresh] = useState(true)
  const [search, setSearch] = useState('')
  const [sortBy, setSortBy] = useState<'traffic' | 'download' | 'upload' | 'time'>('traffic')
  const [filterTab, setFilterTab] = useState<'all' | 'active' | 'proxy' | 'direct' | 'closed'>('all')
  const [groupByApp, setGroupByApp] = useState(false)

  // Имена устройств локальной сети (IP -> имя)
  const [deviceNames, setDeviceNames] = useState<Record<string, string>>({})
  // Списки проксируемых и direct доменов
  const [forceDomains, setForceDomains] = useState<string[]>([])
  const [directDomains, setDirectDomains] = useState<string[]>([])

  // Состояние модального окна «Жестко отправить в прокси»
  const [modal, setModal] = useState<ForceProxyModalState>({
    isOpen: false,
    rawHost: '',
    targetDomain: '',
    rootDomain: '',
    fullHost: '',
    clientIp: '',
    clientName: '',
    scope: 'global',
    closeCurrent: true,
    submitting: false,
  })

  const activeRef = useRef(true)
  const prevActiveMapRef = useRef<Map<string, ConnectionItem>>(new Map())

  // Загрузка вспомогательных данных (устройства и списки доменов)
  const loadAuxData = useCallback(async () => {
    try {
      const [devRes, domRes] = await Promise.allSettled([
        apiGet<{ devices: Array<{ ip: string; name: string }> }>('devices'),
        apiGet<{ direct: string[]; force: string[] }>('domains'),
      ])
      if (devRes.status === 'fulfilled' && Array.isArray(devRes.value?.devices)) {
        const map: Record<string, string> = {}
        for (const d of devRes.value.devices) {
          if (d?.ip && d?.name) map[d.ip] = d.name
        }
        setDeviceNames(map)
      }
      if (domRes.status === 'fulfilled' && domRes.value) {
        if (Array.isArray(domRes.value.force)) setForceDomains(domRes.value.force.map((d) => String(d).toLowerCase()))
        if (Array.isArray(domRes.value.direct)) setDirectDomains(domRes.value.direct.map((d) => String(d).toLowerCase()))
      }
    } catch {
      // Игнорируем ошибки фоновой загрузки доп. данных
    }
  }, [])

  useEffect(() => {
    loadAuxData()
  }, [loadAuxData])

  const inFlightRef = useRef(false)

  // Загрузка активных соединений и расчёт истории закрытых (сериализация по inFlightRef защищает prevActiveMapRef)
  const loadData = useCallback(async (isManual = false) => {
    if (!isManual && document.hidden) return
    if (inFlightRef.current) return
    inFlightRef.current = true
    try {
      if (isManual) setLoading(true)
      const res = await apiGet<ConnectionsResponse>('connections')
      if (!activeRef.current) return

      const live = Array.isArray(res?.connections) ? res.connections : []
      setConnections(live)
      setDownloadTotal(res?.downloadTotal || 0)
      setUploadTotal(res?.uploadTotal || 0)

      // Вычисляем только что закрывшиеся соединения
      const currentIds = new Set(live.map((c) => c.id))
      const newlyClosed: ConnectionItem[] = []
      const now = Date.now()

      for (const [id, item] of prevActiveMapRef.current.entries()) {
        if (!currentIds.has(id)) {
          newlyClosed.push({
            ...item,
            isClosed: true,
            closedAt: now,
          })
        }
      }

      if (newlyClosed.length > 0) {
        setClosedConnections((prev) => {
          const merged = [...newlyClosed, ...prev]
          // Ограничиваем историю 150 последними закрытыми сессиями
          return merged.slice(0, 150)
        })
      }

      // Обновляем карту активных ID для следующего цикла
      const nextMap = new Map<string, ConnectionItem>()
      for (const c of live) {
        nextMap.set(c.id, c)
      }
      prevActiveMapRef.current = nextMap
    } catch (e: unknown) {
      if (isManual) {
        const msg = e instanceof Error ? e.message : String(e)
        notify('Ошибка загрузки соединений: ' + msg, true)
      }
    } finally {
      inFlightRef.current = false
      if (isManual && activeRef.current) setLoading(false)
    }
  }, [notify])

  useEffect(() => {
    activeRef.current = true
    void loadData(true)
    let interval: ReturnType<typeof setInterval> | null = null
    if (autoRefresh) {
      interval = setInterval(() => {
        if (document.hidden) return
        void loadData(false)
      }, 2500)
    }
    return () => {
      activeRef.current = false
      if (interval) clearInterval(interval)
    }
  }, [loadData, autoRefresh])

  const handleCloseAll = async () => {
    if (!window.confirm('Закрыть все активные сетевые соединения?')) return
    try {
      await apiDelete('connections')
      notify('Все соединения закрыты')
      loadData(false)
    } catch (e: any) {
      notify('Ошибка закрытия соединений: ' + e.message, true)
    }
  }

  const handleCloseOne = async (id: string) => {
    try {
      await apiDelete(`connections/${encodeURIComponent(id)}`)
      setConnections((prev) => prev.filter((c) => c.id !== id))
      notify('Соединение разорвано')
    } catch (e: any) {
      notify('Ошибка: ' + e.message, true)
    }
  }

  const handleClearClosed = () => {
    setClosedConnections([])
    notify('История завершённых сессий очищена')
  }

  // Открытие модального окна для жесткой отправки в прокси
  const openForceProxyModal = (c?: ConnectionItem) => {
    if (!c) {
      // Ручной ввод
      setModal({
        isOpen: true,
        rawHost: '',
        targetDomain: '',
        rootDomain: '',
        fullHost: '',
        clientIp: '',
        clientName: '',
        scope: 'global',
        closeCurrent: false,
        submitting: false,
      })
      return
    }

    const host = c.metadata.host || c.metadata.destinationIP || ''
    const { host: cleanHost, rootDomain } = extractCleanDomain(host)
    const clientIp = c.metadata.sourceIP || ''
    const clientName = deviceNames[clientIp] || ''

    setModal({
      isOpen: true,
      connectionId: c.id,
      rawHost: host,
      targetDomain: rootDomain || cleanHost,
      rootDomain: rootDomain || cleanHost,
      fullHost: cleanHost,
      clientIp,
      clientName,
      scope: 'global',
      closeCurrent: !c.isClosed,
      submitting: false,
    })
  }

  // Применение принудительного направления в прокси
  const handleForceProxySubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    const domain = modal.targetDomain.trim().toLowerCase()
    if (!domain) {
      notify('Введите домен для направления в прокси', true)
      return
    }

    setModal((prev) => ({ ...prev, submitting: true }))
    try {
      // Баг 136: только атомарный эндпоинт — без запасного read-modify-write `domains` и правил
      // с жёсткой целью. Повтор безопасен: force-add не дублирует уже добавленный домен.
      await apiPost('domains/force-add', {
        domain,
        client_ip: modal.scope === 'device' ? modal.clientIp : undefined,
        close_connection_id: modal.closeCurrent ? modal.connectionId : undefined,
      })

      notify(
        `✓ Домен «${domain}» успешно отправлен жестко в прокси ${
          modal.scope === 'device' ? `для устройства ${modal.clientName || modal.clientIp}` : 'глобально (все устройства)'
        }`
      )

      // Обновляем список force доменов и перезагружаем соединения
      setForceDomains((prev) => (prev.includes(domain) ? prev : [...prev, domain]))
      setModal((prev) => ({ ...prev, isOpen: false, submitting: false }))
      loadData(false)
    } catch (e: any) {
      notify('Ошибка отправки в прокси: ' + e.message, true)
      setModal((prev) => ({ ...prev, submitting: false }))
      // Ответ мог потеряться после применения на сервере — показываем фактические списки
      loadAuxData()
    }
  }

  // 1-клик отправка домена соединения в обход (Direct)
  const handleOneClickDirect = async (c: ConnectionItem) => {
    const rawHost = c.metadata.host || c.metadata.destinationIP || ''
    const { host: cleanHost, isIp } = parseHostPort(rawHost)
    if (!cleanHost || isIp) {
      notify('Направление в обход в 1 клик доступно только для доменных имен', true)
      return
    }
    const domain = registrableDomain(cleanHost) || cleanHost
    if (!domain) return
    try {
      const domRes = await apiGet<{ direct: string[]; force: string[] }>('domains')
      const curDirect = domRes.direct || []
      const curForce = domRes.force || []
      if (!curDirect.some((d) => d.toLowerCase() === domain)) {
        await apiPost('domains', {
          direct: [...curDirect, domain],
          force: curForce.filter((d) => d.toLowerCase() !== domain),
        })
      }
      if (!c.isClosed) {
        await apiDelete(`connections/${encodeURIComponent(c.id)}`).catch((err) => {
          console.warn('Не удалось закрыть соединение после добавления правила:', err)
        })
      }
      setDirectDomains((prev) => (prev.includes(domain) ? prev : [...prev, domain]))
      setForceDomains((prev) => prev.filter((d) => d !== domain))
      notify(`✓ Домен «${domain}» направлен напрямую (Direct)`)
      loadData(false)
    } catch (e: any) {
      notify('Ошибка направления напрямую: ' + e.message, true)
    }
  }

  // Проверка: находится ли домен хоста уже в force_domains
  const isHostAlreadyForced = useCallback(
    (rawHost: string): boolean => {
      if (!rawHost) return false
      const { host, rootDomain } = extractCleanDomain(rawHost)
      return (
        forceDomains.includes(host) ||
        forceDomains.includes(rootDomain) ||
        forceDomains.some((fd) => host.endsWith(`.${fd}`))
      )
    },
    [forceDomains]
  )

  // Проверка: находится ли домен хоста уже в direct_domains
  const isHostAlreadyDirect = useCallback(
    (rawHost: string): boolean => {
      if (!rawHost) return false
      const { host, rootDomain } = extractCleanDomain(rawHost)
      return (
        directDomains.includes(host) ||
        directDomains.includes(rootDomain) ||
        directDomains.some((dd) => host.endsWith(`.${dd}`))
      )
    },
    [directDomains]
  )

  // Объединяем активные и завершённые сессии
  const allConnections = useMemo(() => {
    return [...connections, ...closedConnections]
  }, [connections, closedConnections])

  // Фильтрация по табам и поиску
  const filtered = useMemo(() => {
    return allConnections.filter((c) => {
      if (!c) return false
      // Фильтр по типу таба
      const chains = Array.isArray(c.chains) ? c.chains : []
      const isProxy = chains.length > 0 && String(chains[0] || '').toUpperCase() !== 'DIRECT'
      const isDirect = !isProxy

      if (filterTab === 'active' && c.isClosed) return false
      if (filterTab === 'closed' && !c.isClosed) return false
      if (filterTab === 'proxy' && !isProxy) return false
      if (filterTab === 'direct' && !isDirect) return false

      // Поиск
      if (!search.trim()) return true
      const q = search.toLowerCase()
      const host = (c.metadata?.host || '').toLowerCase()
      const srcIp = (c.metadata?.sourceIP || '').toLowerCase()
      const dstIp = (c.metadata?.destinationIP || '').toLowerCase()
      const devName = (deviceNames[c.metadata?.sourceIP || ''] || '').toLowerCase()
      const rule = (c.rule || '').toLowerCase()
      const chainStr = chains.join(' ').toLowerCase()

      return (
        host.includes(q) ||
        srcIp.includes(q) ||
        dstIp.includes(q) ||
        devName.includes(q) ||
        rule.includes(q) ||
        chainStr.includes(q)
      )
    })
  }, [allConnections, filterTab, search, deviceNames])

  // Сортировка
  const sorted = useMemo(() => {
    const copy = [...filtered]
    copy.sort((a, b) => {
      if (sortBy === 'traffic') return (b.download + b.upload) - (a.download + a.upload)
      if (sortBy === 'download') return b.download - a.download
      if (sortBy === 'upload') return b.upload - a.upload
      const timeA = a.closedAt || new Date(a.start).getTime()
      const timeB = b.closedAt || new Date(b.start).getTime()
      return timeB - timeA
    })
    return copy
  }, [filtered, sortBy])

  // Группировка потоков по приложениям (Live Flow Inspector)
  const groupedApps = useMemo(() => {
    if (!groupByApp) return []
    const map = new Map<string, { app: { name: string; icon: string; category: string }; conns: ConnectionItem[]; download: number; upload: number }>()
    for (const c of sorted) {
      const app = detectAppFromConn(c)
      const existing = map.get(app.name)
      if (existing) {
        existing.conns.push(c)
        existing.download += c.download
        existing.upload += c.upload
      } else {
        map.set(app.name, {
          app,
          conns: [c],
          download: c.download,
          upload: c.upload,
        })
      }
    }
    return Array.from(map.values()).sort((a, b) => (b.download + b.upload) - (a.download + a.upload))
  }, [groupByApp, sorted])

  // Подсчёт количеств для табов
  const counts = useMemo(() => {
    const total = allConnections.length
    const activeCount = connections.length
    const closedCount = closedConnections.length
    const proxyCount = allConnections.filter(
      (c) => c.chains && c.chains.length > 0 && c.chains[0].toUpperCase() !== 'DIRECT'
    ).length
    const directCount = total - proxyCount
    return { total, activeCount, closedCount, proxyCount, directCount }
  }, [allConnections, connections, closedConnections])

  return (
    <div className="connections-view">
      <div className="section-header" style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 12, marginBottom: 16 }}>
        <div>
          <h2 style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
            <IconActivity size={20} />
            Соединения
          </h2>
          <p className="muted" style={{ margin: 0 }}>
            Мониторинг сетевых сессий ядра Mihomo в реальном времени и точечное управление маршрутами.
          </p>
        </div>
      </div>

      {/* Метрики (плитки в 1/4 ширины) */}
      <div className="stats-grid four-col">
        <div className="stat-card">
          <div className="stat-label">Активных сессий</div>
          <div className="stat-value tabular-nums">{connections.length}</div>
          <div className="muted small">Открытых сетевых сокетов</div>
        </div>
        <div className="stat-card">
          <div className="stat-label">Всего скачано (Down)</div>
          <div className="stat-value down-color tabular-nums">{formatBytes(downloadTotal)}</div>
          <div className="muted small">Входящий трафик сессий</div>
        </div>
        <div className="stat-card">
          <div className="stat-label">Всего отдано (Up)</div>
          <div className="stat-value up-color tabular-nums">{formatBytes(uploadTotal)}</div>
          <div className="muted small">Исходящий трафик сессий</div>
        </div>
        <div className="stat-card">
          <div className="stat-label">В таблице</div>
          <div className="stat-value tabular-nums" style={{ color: 'var(--accent)' }}>
            {sorted.length}
          </div>
          <div className="muted small">{search ? 'С учётом поиска' : 'Все соединения'}</div>
        </div>
      </div>

      {/* Панель фильтров и управления */}
      <div className="card toolbar-card">
        {/* Сегментированные вкладки-фильтры */}
        <div className="conn-filter-tabs">
          <button
            type="button"
            className={`conn-tab-btn ${filterTab === 'all' ? 'active' : ''}`}
            onClick={() => setFilterTab('all')}
          >
            <IconActivity size={13} />
            Все соединения <span className="tab-count tabular-nums">{counts.total}</span>
          </button>
          <button
            type="button"
            className={`conn-tab-btn ${filterTab === 'active' ? 'active' : ''}`}
            onClick={() => setFilterTab('active')}
          >
            <span className="conn-dot conn-dot-active" /> Активные <span className="tab-count tabular-nums">{counts.activeCount}</span>
          </button>
          <button
            type="button"
            className={`conn-tab-btn ${filterTab === 'proxy' ? 'active' : ''}`}
            onClick={() => setFilterTab('proxy')}
          >
            <IconZap size={13} />
            Через прокси <span className="tab-count tabular-nums">{counts.proxyCount}</span>
          </button>
          <button
            type="button"
            className={`conn-tab-btn ${filterTab === 'direct' ? 'active' : ''}`}
            onClick={() => setFilterTab('direct')}
          >
            <IconRoute size={13} />
            Прямые (DIRECT) <span className="tab-count tabular-nums">{counts.directCount}</span>
          </button>
          <HelpTip
            text="Принудительно перенаправляет выбранный домен через прокси или напрямую мимо VPN"
            label="О фильтрах прямых и прокси-соединений"
          />
          <button
            type="button"
            className={`conn-tab-btn ${filterTab === 'closed' ? 'active' : ''}`}
            onClick={() => setFilterTab('closed')}
          >
            <span className="conn-dot conn-dot-closed" /> Завершённые <span className="tab-count tabular-nums">{counts.closedCount}</span>
          </button>
        </div>

        <div className="connections-controls">
          <div className="connections-controls-row">
            <input
              type="text"
              className="input-text connections-search"
              placeholder="Поиск по хосту, клиенту (192.168...), назначению или правилу..."
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />

            <div className="controls-group">
              <div className="checkbox-label" style={{ cursor: 'default' }}>
                <ToggleSwitch
                  checked={autoRefresh}
                  onChange={setAutoRefresh}
                  size="sm"
                  label="Автообновление (2.5с)"
                  testId="connections-autorefresh-toggle"
                />
                <span onClick={() => setAutoRefresh((prev) => !prev)} style={{ cursor: 'pointer' }}>
                  Автообновление (2.5с)
                </span>
              </div>

              <select
                className="select editor-select"
                value={sortBy}
                onChange={(e) => {
                  const val = e.target.value
                  if (val === 'traffic' || val === 'download' || val === 'upload' || val === 'time') {
                    setSortBy(val)
                  }
                }}
              >
                <option value="traffic">Сортировка: По объёму трафика (всего)</option>
                <option value="download">Сортировка: По скачиванию</option>
                <option value="upload">Сортировка: По отдаче</option>
                <option value="time">Сортировка: По времени</option>
              </select>
            </div>
          </div>

          <div className="connections-actions-group">
            <button
              type="button"
              className={`btn btn-sm btn-group-apps ${groupByApp ? 'btn-active-app' : 'btn-secondary'}`}
              onClick={() => setGroupByApp((prev) => !prev)}
              title="Инспектор потоков: группировать по приложениям"
              data-testid="connections-group-apps-btn"
              style={{ minWidth: 162, justifyContent: 'center', whiteSpace: 'nowrap' }}
            >
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" style={{ flexShrink: 0 }}>
                <rect x="3" y="3" width="7" height="7" />
                <rect x="14" y="3" width="7" height="7" />
                <rect x="14" y="14" width="7" height="7" />
                <rect x="3" y="14" width="7" height="7" />
              </svg>
              {groupByApp ? 'Группировка: Вкл' : 'По приложениям'}
            </button>
            <div style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
              <button
                type="button"
                className="btn btn-sm btn-subtle-proxy"
                onClick={() => openForceProxyModal()}
                title="Добавить любой домен принудительно в прокси вручную"
              >
                <IconPlus size={13} />
                В прокси по домену
              </button>
              <HelpTip
                text="Принудительно перенаправляет выбранный домен через прокси или напрямую мимо VPN"
                label="О правиле по домену"
              />
            </div>
            <button
              type="button"
              className="btn btn-sm btn-secondary"
              onClick={() => loadData(true)}
              title="Обновить список соединений вручную"
            >
              <IconRefresh size={13} className={loading ? 'spin' : undefined} />
              Обновить
            </button>
            <button
              type="button"
              className="btn btn-sm btn-danger-soft"
              onClick={handleCloseAll}
              disabled={connections.length === 0}
              title="Закрыть все открытые соединения"
            >
              <IconStop size={13} />
              Закрыть все ({connections.length})
            </button>
            {closedConnections.length > 0 && (
              <button
                type="button"
                className="btn btn-sm btn-secondary"
                onClick={handleClearClosed}
                title="Очистить историю завершённых сессий"
              >
                <IconTrash size={13} />
                Очистить завершённые
              </button>
            )}
          </div>
        </div>
      </div>

      {/* Список соединений */}
      {loading && allConnections.length === 0 ? (
        <div className="card loading-placeholder">Загрузка списка соединений…</div>
      ) : sorted.length === 0 ? (
        <div className="card empty-placeholder">
          {search ? 'Соединений по данному запросу не найдено' : 'Подключения в данном разделе отсутствуют'}
        </div>
      ) : groupByApp ? (
        /* РЕЖИМ ГРУППИРОВКИ ПО ПРИЛОЖЕНИЯМ (Live Flow Inspector) */
        <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
          {groupedApps.map(({ app, conns, download, upload }) => (
            <div
              key={app.name}
              className="card"
              style={{
                background: 'rgba(255, 255, 255, 0.02)',
                border: '1px solid var(--border)',
                borderRadius: 10,
                padding: '12px 16px',
              }}
            >
              <div
                style={{
                  display: 'flex',
                  justifyContent: 'space-between',
                  alignItems: 'center',
                  flexWrap: 'wrap',
                  gap: 10,
                  marginBottom: 10,
                  borderBottom: '1px solid rgba(255,255,255,0.06)',
                  paddingBottom: 8,
                }}
              >
                <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                  <span style={{ fontSize: 20 }}>{app.icon}</span>
                  <div>
                    <b style={{ fontSize: 14, color: 'var(--text-bright)' }}>{app.name}</b>
                    <span className="badge" style={{ marginLeft: 8, fontSize: 10, background: 'rgba(255,255,255,0.06)' }}>
                      {app.category}
                    </span>
                    <span className="muted small" style={{ marginLeft: 8, fontSize: 11 }}>
                      {conns.length} сессий
                    </span>
                  </div>
                </div>

                <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap' }}>
                  <span style={{ fontSize: 12, fontFamily: 'monospace', color: '#38bdf8' }}>{formatBytes(download)}</span>
                  <span style={{ fontSize: 12, fontFamily: 'monospace', color: '#a855f7' }}>{formatBytes(upload)}</span>
                  <button
                    type="button"
                    className="btn btn-xs"
                    style={{
                      background: 'rgba(56, 189, 248, 0.15)',
                      color: '#38bdf8',
                      border: '1px solid rgba(56, 189, 248, 0.4)',
                      borderRadius: 6,
                      padding: '3px 8px',
                      fontWeight: 600,
                    }}
                    onClick={() => {
                      if (conns[0]) handleOneClickDirect(conns[0])
                    }}
                    title="Направить домен первого соединения этого приложения напрямую (Direct)"
                  >
                    ⚡ В обход (Direct)
                  </button>
                  <button
                    type="button"
                    className="btn btn-xs btn-force-proxy"
                    style={{ borderRadius: 6, padding: '3px 8px', fontWeight: 600 }}
                    onClick={() => {
                      if (conns[0]) openForceProxyModal(conns[0])
                    }}
                    title="Направить в прокси"
                  >
                    ⚡ В прокси
                  </button>
                </div>
              </div>

              {/* Мини-таблица соединений приложения */}
              <div className="table-responsive">
                <table className="connections-table" style={{ fontSize: 12 }}>
                  <tbody>
                    {conns.map((c) => {
                      const host = c.metadata?.host || c.metadata?.destinationIP || 'Неизвестно'
                      const chains = Array.isArray(c.chains) ? c.chains : []
                      const isProxy = chains.length > 0 && String(chains[0] || '').toUpperCase() !== 'DIRECT'
                      const isForced = isHostAlreadyForced(host)
                      const net = (c.metadata?.network || 'TCP').toLowerCase()
                      return (
                        <tr key={c.id}>
                          <td style={{ width: 60 }}>
                            <span className={`net-badge ${net}`}>{c.metadata?.network || 'TCP'}</span>
                          </td>
                          <td className="host-cell" title={`${host}:${c.metadata?.destinationPort || ''}`}>
                            <span className="host-name">{host}</span>
                            <span className="host-port muted">:{c.metadata?.destinationPort || ''}</span>
                          </td>
                          <td style={{ width: 140 }}>
                            <span className="client-ip">{c.metadata?.sourceIP || '—'}</span>
                          </td>
                          <td style={{ width: 100 }}>
                            <span className="chain-badge">{c.chains?.[0] || 'DIRECT'}</span>
                          </td>
                          <td className="traffic-cell down-color" style={{ width: 90 }}>{formatBytes(c.download)}</td>
                          <td className="traffic-cell up-color" style={{ width: 90 }}>{formatBytes(c.upload)}</td>
                          <td style={{ width: 130, textAlign: 'right' }}>
                            <div style={{ display: 'inline-flex', gap: 6, alignItems: 'center' }}>
                              {isProxy ? (
                                isHostAlreadyDirect(host) ? (
                                  <span
                                    className="badge-already-forced"
                                    style={{
                                      background: 'rgba(56, 189, 248, 0.12)',
                                      color: '#38bdf8',
                                      borderColor: 'rgba(56, 189, 248, 0.35)',
                                      padding: '2px 4px',
                                      fontSize: 10,
                                    }}
                                    title="Уже в обходе (Direct)"
                                  >
                                    ✓ В обход
                                  </span>
                                ) : (
                                  <button
                                    type="button"
                                    className="btn btn-xs"
                                    style={{
                                      background: 'rgba(56, 189, 248, 0.12)',
                                      color: '#38bdf8',
                                      border: '1px solid rgba(56, 189, 248, 0.35)',
                                      padding: '2px 5px',
                                      fontSize: 10,
                                      fontWeight: 600,
                                    }}
                                    disabled={parseHostPort(host).isIp}
                                    title={parseHostPort(host).isIp ? 'Недоступно для IP-адреса без доменного имени' : 'Направить напрямую (Direct)'}
                                    onClick={() => handleOneClickDirect(c)}
                                  >
                                    ⚡ Обход
                                  </button>
                                )
                              ) : isForced ? (
                                <span
                                  className="badge-already-forced"
                                  style={{ padding: '2px 4px', fontSize: 10 }}
                                  title="Уже в прокси"
                                >
                                  ✓ В прокси
                                </span>
                              ) : (
                                <button
                                  type="button"
                                  className="btn btn-xs btn-force-proxy"
                                  style={{ padding: '2px 5px', fontSize: 10 }}
                                  title="Направить в прокси"
                                  onClick={() => openForceProxyModal(c)}
                                >
                                  ⚡ Прокси
                                </button>
                              )}
                              {!c.isClosed && (
                                <button
                                  type="button"
                                  className="btn-icon-danger"
                                  style={{ width: 20, height: 20, fontSize: 10 }}
                                  onClick={() => handleCloseOne(c.id)}
                                >
                                  ✕
                                </button>
                              )}
                            </div>
                          </td>
                        </tr>
                      )
                    })}
                  </tbody>
                </table>
              </div>
            </div>
          ))}
        </div>
      ) : (
        <div className="card table-card">
          <div className="table-responsive">
            <table className="connections-table">
              <thead>
                <tr>
                  <th style={{ width: 70, whiteSpace: 'nowrap' }}>Сеть</th>
                  <th style={{ minWidth: 180 }}>Хост / Назначение</th>
                  <th style={{ minWidth: 120, whiteSpace: 'nowrap' }}>Клиент (IP)</th>
                  <th style={{ minWidth: 140, whiteSpace: 'nowrap' }}>Маршрут / Цепочка</th>
                  <th style={{ minWidth: 110, whiteSpace: 'nowrap' }}>Правило</th>
                  <th
                    style={{ cursor: 'pointer', userSelect: 'none', whiteSpace: 'nowrap' }}
                    onClick={() => setSortBy((prev) => (prev === 'download' ? 'traffic' : 'download'))}
                    title="Сортировка по объёму входящего трафика"
                  >
                    Скачано{sortBy === 'download' ? ' •' : ''}
                  </th>
                  <th
                    style={{ cursor: 'pointer', userSelect: 'none' }}
                    onClick={() => setSortBy((prev) => (prev === 'upload' ? 'traffic' : 'upload'))}
                    title="Сортировка по объёму исходящего трафика"
                  >
                    Отдано{sortBy === 'upload' ? ' •' : ''}
                  </th>
                  <th style={{ width: 160, textAlign: 'center' }}>Действие</th>
                </tr>
              </thead>
              <tbody>
                {sorted.map((c) => {
                  const meta: Partial<ConnectionItem['metadata']> = c.metadata ?? {}
                  const host = meta.host || meta.destinationIP || 'Неизвестно'
                  const client = meta.sourceIP || '—'
                  const clientName = deviceNames[client]
                  const chains = Array.isArray(c.chains) ? c.chains : []
                  const chain = chains.length > 0 ? chains.join(' → ') : 'DIRECT'
                  const isForced = isHostAlreadyForced(host)
                  const isProxy = chains.length > 0 && String(chains[0] ?? '').toUpperCase() !== 'DIRECT'
                  const net = String(meta.network || 'tcp')
                  const destPort = meta.destinationPort || '—'

                  return (
                    <tr key={c.id} className={c.isClosed ? 'conn-row-closed' : ''}>
                      <td>
                        <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                          <span
                            className={`conn-dot ${c.isClosed ? 'conn-dot-closed' : 'conn-dot-active'}`}
                            title={c.isClosed ? 'Сессия завершена' : 'Активная сессия'}
                          />
                          <span className={`net-badge ${net.toLowerCase()}`}>
                            {net}
                          </span>
                        </div>
                      </td>
                      <td className="host-cell" title={`${host}:${destPort}`}>
                        <div className="host-name">{host}</div>
                        <div className="host-port muted">:{destPort}</div>
                      </td>
                      <td>
                        <div className="client-cell">
                          <span className="client-ip">{client}</span>
                          {clientName && <span className="client-device-name">{clientName}</span>}
                        </div>
                      </td>
                      <td>
                        <span className="chain-badge" title={chain}>
                          {c.chains?.[0] || 'DIRECT'}
                        </span>
                      </td>
                      <td>
                        <span className="rule-badge" title={c.rulePayload || c.rule}>
                          {c.rule}
                        </span>
                      </td>
                      <td className="traffic-cell down-color">{formatBytes(c.download)}</td>
                      <td className="traffic-cell up-color">{formatBytes(c.upload)}</td>
                      <td style={{ textAlign: 'center' }}>
                        <div style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                          {isForced ? (
                            <span className="badge-already-forced" title="Домен уже принудительно направляется в прокси">
                              ✓ В прокси
                            </span>
                          ) : (
                            <button
                              type="button"
                              className="btn btn-xs btn-force-proxy"
                              title="Жестко отправить домен этого соединения в прокси"
                              onClick={() => openForceProxyModal(c)}
                            >
                              ⚡ В прокси
                            </button>
                          )}
                          {isProxy && (
                            isHostAlreadyDirect(host) ? (
                              <span
                                className="badge-already-forced"
                                style={{
                                  background: 'rgba(56, 189, 248, 0.15)',
                                  color: '#38bdf8',
                                  borderColor: 'rgba(56, 189, 248, 0.35)',
                                  borderRadius: 4,
                                  padding: '2px 6px',
                                  fontSize: 11,
                                }}
                                title="Домен уже в списке прямого подключения (Direct)"
                              >
                                ✓ В обход
                              </span>
                            ) : (
                              <button
                                type="button"
                                className="btn btn-xs"
                                style={{
                                  background: 'rgba(56, 189, 248, 0.15)',
                                  color: '#38bdf8',
                                  border: '1px solid rgba(56, 189, 248, 0.35)',
                                  borderRadius: 4,
                                  padding: '2px 6px',
                                  fontSize: 11,
                                  fontWeight: 600,
                                }}
                                disabled={parseHostPort(host).isIp}
                                title={parseHostPort(host).isIp ? 'Недоступно для IP-адреса без доменного имени' : 'Направить домен в обход прокси (Direct)'}
                                onClick={() => handleOneClickDirect(c)}
                              >
                                ⚡ В обход
                              </button>
                            )
                          )}
                          {!c.isClosed && (
                            <button
                              type="button"
                              className="btn-icon-danger"
                              title="Разорвать активное соединение"
                              onClick={() => handleCloseOne(c.id)}
                            >
                              ✕
                            </button>
                          )}
                        </div>
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {/* МОДАЛЬНОЕ ОКНО: «ЖЕСТКО ОТПРАВИТЬ СОЕДИНЕНИЕ В ПРОКСИ» */}
      {modal.isOpen && (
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

            <form onSubmit={handleForceProxySubmit} className="modal-body" style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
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
        )}
    </div>
  )
}
