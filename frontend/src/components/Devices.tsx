import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { apiGet, apiPost } from '../api'
import DeviceRow from './DeviceRow'
import DeviceRoutingModal from './DeviceRoutingModal'
import DeviceScheduleModal from './DeviceScheduleModal'
import PoliciesMap from './PoliciesMap'
import PolicyRoutingWarningBanner, { computePolicySummary } from './PolicyRoutingWarningBanner'
import { HelpTip } from './ui/HelpTip'
import {
  type DeviceInfo,
  type DeviceRoutingEntry,
  type DeviceTraffic,
  type DeviceTrafficResponse,
  type PolicyInfo,
  type PolicySummary,
  type RoutingAssignmentInfo,
  type ServerInfo,
  type WhitelistStatusResponse,
} from '../types'

interface Props {
  notify: (msg: string, isError?: boolean) => void
}

type SortColumn = 'device' | 'ip' | 'policy' | 'speed' | 'traffic' | 'server'

function fmtBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`
}

export default function Devices({ notify }: Props) {
  const [devices, setDevices] = useState<DeviceInfo[]>([])
  const [policies, setPolicies] = useState<PolicyInfo[]>([])
  const [policySummaryFromApi, setPolicySummaryFromApi] = useState<PolicySummary | null>(null)
  const [servers, setServers] = useState<ServerInfo[]>([])
  const [routing, setRouting] = useState<RoutingAssignmentInfo[]>([])
  const [drMap, setDrMap] = useState<Record<string, DeviceRoutingEntry>>({})
  const [devFailover, setDevFailover] = useState(false)
  const [trafficMap, setTrafficMap] = useState<Record<string, DeviceTraffic>>({})
  const [totalDownBytes, setTotalDownBytes] = useState(0)
  const [totalUpBytes, setTotalUpBytes] = useState(0)
  const [filter, setFilter] = useState('')
  const [statusFilter, setStatusFilter] = useState<'all' | 'online' | 'offline'>('all')
  const [offlineExpanded, setOfflineExpanded] = useState(false)
  const DEVICES_PAGE = 50
  const [onlineLimit, setOnlineLimit] = useState(DEVICES_PAGE)
  const [offlineLimit, setOfflineLimit] = useState(DEVICES_PAGE)
  const [selected, setSelected] = useState<Set<string>>(new Set())
  const [excludedZapretDevices, setExcludedZapretDevices] = useState<Set<string>>(new Set())
  const [includedZapretDevices, setIncludedZapretDevices] = useState<Set<string>>(new Set())
  const [zapretDeviceMode, setZapretDeviceMode] = useState<'selected' | 'all_except_excluded'>('all_except_excluded')
  const [zapretGlobalEnabled, setZapretGlobalEnabled] = useState(true)
  const zapretBusyKeysRef = useRef<Set<string>>(new Set())
  const [zapretBusyKeys, setZapretBusyKeys] = useState<Set<string>>(new Set())
  const [loading, setLoading] = useState(true)
  const [busy, setBusy] = useState(false)

  // Периодический опрос трафика (каждые 3 сек с защитой от наложения)
  useEffect(() => {
    let active = true
    let inFlight = false
    const controller = new AbortController()
    const pollTraffic = async () => {
      if (document.hidden || inFlight) return
      inFlight = true
      try {
        const res = await apiGet<DeviceTrafficResponse>('devices/traffic', controller.signal)
        if (active && res) {
          setTrafficMap(res.devices || {})
          setTotalDownBytes(res.download_total || 0)
          setTotalUpBytes(res.upload_total || 0)
        }
      } catch {
        /* опрос трафика не критичен */
      } finally {
        inFlight = false
      }
    }

    void pollTraffic()
    const timer = setInterval(() => void pollTraffic(), 3000)
    return () => {
      active = false
      controller.abort()
      clearInterval(timer)
    }
  }, [])

  // Сортировка колонок
  const [sortCol, setSortCol] = useState<SortColumn | null>(null)
  const [sortAsc, setSortAsc] = useState(true)

  // Модальные окна массовых действий
  const [batchPolicyOpen, setBatchPolicyOpen] = useState(false)
  const [batchServerOpen, setBatchServerOpen] = useState(false)

  // Переключение вида (Таблица / Карта)
  const [activeView, setActiveView] = useState<'table' | 'map'>('table')

  // Модальное окно расписания (⏰)
  const [scheduleTarget, setScheduleTarget] = useState<{ ip: string; name: string } | null>(null)

  // Модальное окно резервирования (⚙ Edit)
  const [drModal, setDrModal] = useState<{
    ip: string
    name: string
    servers: string[]
    threshold: number
    autoRestore: boolean
    followWhitelist?: boolean
  } | null>(null)

  const [gamingDeviceMacs, setGamingDeviceMacs] = useState<Set<string>>(new Set())
  const [whitelistDeviceMacs, setWhitelistDeviceMacs] = useState<Set<string>>(new Set())
  const [whitelistProviders, setWhitelistProviders] = useState<string[]>([])

  const loadInFlightRef = useRef(false)
  const loadReqIdRef = useRef(0)
  const bgAbortRef = useRef<AbortController | null>(null)
  const mountedRef = useRef(true)
  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      bgAbortRef.current?.abort()
      bgAbortRef.current = null
    }
  }, [])

  const load = useCallback(async (isBackground = false) => {
    if (isBackground && document.hidden) return
    if (isBackground && loadInFlightRef.current) return
    if (!isBackground && bgAbortRef.current) {
      bgAbortRef.current.abort()
      bgAbortRef.current = null
    }
    const reqId = ++loadReqIdRef.current
    const controller = new AbortController()
    if (isBackground) {
      bgAbortRef.current = controller
    }
    loadInFlightRef.current = true
    try {
      const [
        devicesRes,
        policiesRes,
        serversRes,
        routingRes,
        drRes,
        zapretDevRes,
        gamingRes,
        whitelistRes,
      ] = await Promise.allSettled([
        apiGet<{ devices: DeviceInfo[]; policy_summary?: PolicySummary | null }>('devices', controller.signal),
        apiGet<{ policies: PolicyInfo[] }>('policies', controller.signal),
        apiGet<{ servers: ServerInfo[]; whitelist_providers?: string[] }>('servers', controller.signal),
        apiGet<{ assignments: RoutingAssignmentInfo[] }>('routing', controller.signal),
        apiGet<{ routing: Record<string, DeviceRoutingEntry>; device_failover_enabled: boolean }>('device-routing', controller.signal),
        apiGet<{
          excluded_devices?: string[]
          included_devices?: string[]
          device_mode?: string
          zapret_enabled?: boolean
        }>('devices/zapret', controller.signal),
        apiGet<{ is_active?: boolean; enabled?: boolean; config?: { enabled?: boolean; devices?: Array<{ mac: string; enabled: boolean }> } }>('gaming/status', controller.signal),
        apiGet<WhitelistStatusResponse>('whitelist/status', controller.signal),
      ])

      if (!mountedRef.current || controller.signal.aborted || reqId !== loadReqIdRef.current) return

      if (devicesRes.status === 'fulfilled' && devicesRes.value) {
        const d = devicesRes.value
        setDevices(Array.isArray(d.devices) ? d.devices : [])
        setPolicySummaryFromApi(d.policy_summary ?? null)
      } else if (!isBackground && devicesRes.status === 'rejected') {
        const err = devicesRes.reason
        notify(err instanceof Error ? err.message : 'Ошибка загрузки устройств', true)
      }

      if (policiesRes.status === 'fulfilled' && policiesRes.value) {
        setPolicies(Array.isArray(policiesRes.value.policies) ? policiesRes.value.policies : [])
      }
      if (serversRes.status === 'fulfilled' && serversRes.value) {
        setServers(Array.isArray(serversRes.value.servers) ? serversRes.value.servers : [])
        setWhitelistProviders(Array.isArray(serversRes.value.whitelist_providers) ? serversRes.value.whitelist_providers : [])
      }
      if (routingRes.status === 'fulfilled' && routingRes.value) {
        setRouting(Array.isArray(routingRes.value.assignments) ? routingRes.value.assignments : [])
      }
      if (drRes.status === 'fulfilled' && drRes.value) {
        setDrMap(drRes.value.routing && typeof drRes.value.routing === 'object' ? drRes.value.routing : {})
        setDevFailover(Boolean(drRes.value.device_failover_enabled))
      }
      if (zapretDevRes.status === 'fulfilled' && zapretDevRes.value) {
        const zDev = zapretDevRes.value
        setExcludedZapretDevices(new Set(Array.isArray(zDev.excluded_devices) ? zDev.excluded_devices : []))
        setIncludedZapretDevices(new Set(Array.isArray(zDev.included_devices) ? zDev.included_devices : []))
        setZapretDeviceMode(zDev.device_mode === 'selected' ? 'selected' : 'all_except_excluded')
        setZapretGlobalEnabled(typeof zDev.zapret_enabled === 'boolean' ? zDev.zapret_enabled : true)
      }
      if (gamingRes.status === 'fulfilled' && gamingRes.value) {
        const gamingData = gamingRes.value
        const macs = new Set<string>()
        const isGamingActive = Boolean(gamingData.is_active ?? gamingData.config?.enabled ?? gamingData.enabled)
        if (isGamingActive && Array.isArray(gamingData.config?.devices)) {
          for (const gd of gamingData.config.devices) {
            if (gd?.enabled && gd.mac) macs.add(gd.mac.toLowerCase())
          }
        }
        setGamingDeviceMacs(macs)
      }
      if (whitelistRes.status === 'fulfilled' || devicesRes.status === 'fulfilled') {
        const whitelistData = whitelistRes.status === 'fulfilled' ? whitelistRes.value : null
        const devicesList = devicesRes.status === 'fulfilled' && Array.isArray(devicesRes.value?.devices)
          ? devicesRes.value.devices
          : null
        const wlMacs = new Set<string>()
        if (whitelistData && Array.isArray(whitelistData.devices)) {
          for (const wd of whitelistData.devices) {
            if (wd?.enabled && wd.mac) wlMacs.add(wd.mac.toLowerCase())
          }
        }
        if (devicesList) {
          for (const dev of devicesList) {
            if (dev.is_whitelist && dev.mac) wlMacs.add(dev.mac.toLowerCase())
          }
        }
        setWhitelistDeviceMacs(wlMacs)
      }
    } catch (e) {
      if (mountedRef.current && !controller.signal.aborted && reqId === loadReqIdRef.current && !isBackground) {
        notify(e instanceof Error ? e.message : 'Ошибка загрузки устройств', true)
      }
    } finally {
      if (bgAbortRef.current === controller) {
        bgAbortRef.current = null
      }
      if (reqId === loadReqIdRef.current) {
        loadInFlightRef.current = false
        if (mountedRef.current) setLoading(false)
      }
    }
  }, [notify])

  useEffect(() => {
    void load(false)
    const onSync = () => void load(false)
    window.addEventListener('xr:data-changed', onSync)
    const devTimer = setInterval(() => void load(true), 12000)
    return () => {
      window.removeEventListener('xr:data-changed', onSync)
      clearInterval(devTimer)
    }
  }, [load])

  const serverByIp = useMemo(() => {
    const m = new Map<string, string>()
    for (const a of routing) m.set(a.ip, a.current_server)
    return m
  }, [routing])

  const individualServers = useMemo(
    () => servers.filter((s) => !s.is_pool && s.id !== 'PROXY' && s.id !== 'GLOBAL' && s.id !== 'Fastest' && s.id !== 'Fallback'),
    [servers]
  )

  const isGamingCompatByIp = useMemo(() => {
    const s = new Set<string>()
    for (const a of routing) {
      if (a.is_gaming) s.add(a.ip)
    }
    return s
  }, [routing])

  // Поиск по имени, IP, MAC
  const q = filter.trim().toLowerCase()
  const matchesSearch = useCallback(
    (d: DeviceInfo) =>
      !q ||
      d.name.toLowerCase().includes(q) ||
      d.ip.includes(q) ||
      d.mac.toLowerCase().includes(q),
    [q],
  )

  const onlineTotal = useMemo(() => devices.filter((d) => d.online || d.is_current_device).length, [devices])
  const offlineTotal = useMemo(() => devices.filter((d) => !d.online && !d.is_current_device).length, [devices])

  const onlineDevices = useMemo(
    () => devices.filter((d) => (d.online || d.is_current_device) && matchesSearch(d)),
    [devices, matchesSearch],
  )
  const offlineDevices = useMemo(
    () => devices.filter((d) => !d.online && !d.is_current_device && matchesSearch(d)),
    [devices, matchesSearch],
  )

  // Функция сортировки
  const sortDevices = useCallback(
    (list: DeviceInfo[]) => {
      if (!sortCol) return list
      return [...list].sort((a, b) => {
        if (sortCol === 'device') {
          return sortAsc ? a.name.localeCompare(b.name) : b.name.localeCompare(a.name)
        }
        if (sortCol === 'ip') {
          const pa = a.ip.split('.').map(Number)
          const pb = b.ip.split('.').map(Number)
          for (let i = 0; i < 4; i++) {
            if ((pa[i] || 0) !== (pb[i] || 0)) {
              return sortAsc ? (pa[i] || 0) - (pb[i] || 0) : (pb[i] || 0) - (pa[i] || 0)
            }
          }
          return 0
        }
        if (sortCol === 'policy') {
          const pa = (a.policy_name || a.policy).toLowerCase()
          const pb = (b.policy_name || b.policy).toLowerCase()
          return sortAsc ? pa.localeCompare(pb) : pb.localeCompare(pa)
        }
        if (sortCol === 'speed') {
          return sortAsc
            ? a.speed_limit_kbps - b.speed_limit_kbps
            : b.speed_limit_kbps - a.speed_limit_kbps
        }
        if (sortCol === 'traffic') {
          const ta = (trafficMap[a.ip]?.download_bytes || 0) + (trafficMap[a.ip]?.upload_bytes || 0)
          const tb = (trafficMap[b.ip]?.download_bytes || 0) + (trafficMap[b.ip]?.upload_bytes || 0)
          return sortAsc ? ta - tb : tb - ta
        }
        if (sortCol === 'server') {
          const sa = (serverByIp.get(a.ip) || '').toLowerCase()
          const sb = (serverByIp.get(b.ip) || '').toLowerCase()
          return sortAsc ? sa.localeCompare(sb) : sb.localeCompare(sa)
        }
        return 0
      })
    },
    [sortCol, sortAsc, serverByIp, trafficMap],
  )

  const sortedOnline = useMemo(() => sortDevices(onlineDevices), [onlineDevices, sortDevices])
  const sortedOffline = useMemo(() => sortDevices(offlineDevices), [offlineDevices, sortDevices])

  // Превью имён в аккордеоне офлайн-устройств
  const offlinePreview = useMemo(() => {
    if (offlineDevices.length === 0) return 'Нет оффлайн устройств'
    const names = offlineDevices.map((d) => d.name)
    if (names.length <= 3) return names.join(', ')
    return `${names.slice(0, 3).join(', ')} и ещё ${names.length - 3}…`
  }, [offlineDevices])

  // Выбор всех устройств в текущем виде
  const visibleDevices = useMemo(() => {
    if (statusFilter === 'online') return sortedOnline
    if (statusFilter === 'offline') return sortedOffline
    return offlineExpanded ? [...sortedOnline, ...sortedOffline] : sortedOnline
  }, [statusFilter, sortedOnline, sortedOffline, offlineExpanded])

  const allVisibleSelected =
    visibleDevices.length > 0 && visibleDevices.every((d) => selected.has(d.mac))

  const toggleSelectAll = (on: boolean) => {
    setSelected((prev) => {
      const next = new Set(prev)
      for (const d of visibleDevices) {
        if (on) next.add(d.mac)
        else next.delete(d.mac)
      }
      return next
    })
  }

  const toggleSelect = useCallback((mac: string, on: boolean) => {
    setSelected((prev) => {
      const next = new Set(prev)
      if (on) next.add(mac)
      else next.delete(mac)
      return next
    })
  }, [])

  const handleSort = (col: SortColumn) => {
    if (sortCol === col) {
      if (sortAsc) setSortAsc(false)
      else {
        setSortCol(null)
        setSortAsc(true)
      }
    } else {
      setSortCol(col)
      setSortAsc(true)
    }
  }

  useEffect(() => {
    setOnlineLimit(DEVICES_PAGE)
    setOfflineLimit(DEVICES_PAGE)
  }, [filter, statusFilter, sortCol, sortAsc])

  const applyPolicy = useCallback(async (macs: string[], policy_id: string): Promise<boolean> => {
    if (!macs.length || !policy_id) return false
    setBusy(true)
    try {
      const data = await apiPost<{ applied: number; errors: string[] }>('devices/policy', { macs, policy_id })
      notify(`Policy applied to ${data.applied} device(s)${data.errors.length ? `, errors: ${data.errors.length}` : ''}`, data.errors.length > 0)
      load()
      return true
    } catch (e) {
      notify(e instanceof Error ? e.message : 'Error applying policy', true)
      return false
    } finally {
      setBusy(false)
    }
  }, [notify, load])

  const applySpeed = useCallback(async (macs: string[], kbps: number) => {
    if (!macs.length) return
    setBusy(true)
    try {
      const data = await apiPost<{ applied: number; errors?: string[] }>('devices/speed', { macs, kbps })
      const errCount = data.errors?.length ?? 0
      notify(`Speed limit applied to ${data.applied} device(s)${errCount ? `, errors: ${errCount}` : ''}`, errCount > 0)
      load()
    } catch (e) {
      notify(e instanceof Error ? e.message : 'Error applying speed', true)
    } finally {
      setBusy(false)
    }
  }, [notify, load])

  const applyServer = useCallback(async (ip: string, name: string, server: string) => {
    setBusy(true)
    try {
      const data = await apiPost<{ applied: number }>('routing', {
        assignments: [{ ip, name, server: server === 'default' ? null : server }],
      })
      notify(`Routing updated (${data.applied})`)
      load()
    } catch (e) {
      notify(e instanceof Error ? e.message : 'Error updating routing', true)
    } finally {
      setBusy(false)
    }
  }, [notify, load])

  const serversById = useMemo(() => {
    const map = new Map<string, ServerInfo>()
    for (const s of servers) map.set(s.id, s)
    return map
  }, [servers])

  const serverLabel = useCallback((id: string) => {
    const s = serversById.get(id)
    if (!s) return id
    return s.ping_ms > 0 ? `${s.name} · ${s.ping_ms} ms` : `${s.name} · —`
  }, [serversById])

  const openDrModal = useCallback((d: DeviceInfo, assigned?: string) => {
    const entry = drMap[d.ip]
    setDrModal({
      ip: d.ip,
      name: d.name,
      servers: entry?.servers?.length ? [...entry.servers] : assigned ? [assigned] : [],
      threshold: entry?.ping_threshold_ms || 300,
      autoRestore: entry?.auto_restore ?? true,
      followWhitelist: entry?.follow_whitelist ?? true,
    })
  }, [drMap])

  const handleOpenSchedule = useCallback((d: DeviceInfo) => {
    setScheduleTarget({ ip: d.ip, name: d.name })
  }, [])

  const saveDr = async () => {
    if (!drModal) return
    setBusy(true)
    try {
      await apiPost('device-routing', {
        ip: drModal.ip,
        name: drModal.name,
        servers: drModal.servers,
        ping_threshold_ms: drModal.threshold,
        auto_restore: drModal.autoRestore,
        follow_whitelist: drModal.followWhitelist ?? true,
      })
      notify(drModal.servers.length ? `Цепочка Failover сохранена: ${drModal.servers.length} серв.` : 'Маршрутизация очищена')
      setDrModal(null)
      load()
    } catch (e) {
      notify(e instanceof Error ? e.message : 'Error saving failover chain', true)
    } finally {
      setBusy(false)
    }
  }

  // Пакетные действия
  const handleBatchPolicyApply = async (policyId: string) => {
    const ok = await applyPolicy([...selected], policyId)
    if (ok) {
      setBatchPolicyOpen(false)
      setSelected(new Set())
    }
  }

  const handleBatchServerApply = async (serverId: string) => {
    setBusy(true)
    try {
      const assignments = [...selected]
        .map((mac) => {
          const d = devices.find((x) => x.mac === mac)
          return {
            ip: d ? d.ip : '',
            name: d ? d.name : '',
            server: serverId === 'default' ? null : serverId,
          }
        })
        .filter((a) => !!a.ip)
      await apiPost('routing', { assignments })
      notify(`Server updated for ${assignments.length} device(s)`)
      setBatchServerOpen(false)
      setSelected(new Set())
      load()
    } catch (e) {
      notify(e instanceof Error ? e.message : 'Error changing server', true)
    } finally {
      setBusy(false)
    }
  }

  const handleBatchDelete = async () => {
    if (!confirm(`Reset custom server routing for ${selected.size} selected device(s)?`)) return
    setBusy(true)
    try {
      const assignments = [...selected]
        .map((mac) => {
          const d = devices.find((x) => x.mac === mac)
          return {
            ip: d ? d.ip : '',
            name: d ? d.name : '',
            server: null,
          }
        })
        .filter((a) => !!a.ip)
      await apiPost('routing', { assignments })
      notify(`Routing reset for ${assignments.length} device(s)`)
      setSelected(new Set())
      load()
    } catch (e) {
      notify(e instanceof Error ? e.message : 'Error resetting routing', true)
    } finally {
      setBusy(false)
    }
  }

  const handleBatchZapret = async (enabled: boolean) => {
    const batchItems = [...selected]
      .map((mac) => {
        const d = devices.find((x) => x.mac === mac)
        return {
          ip: d?.ip || '',
          mac,
          enabled,
        }
      })
      .filter((item) => Boolean(item.ip || item.mac))
    if (batchItems.length === 0) return

    setBusy(true)
    try {
      const res = await apiPost<{
        included_devices?: string[]
        excluded_devices?: string[]
        device_mode?: string
      }>('devices/zapret-toggle', { devices: batchItems })
      if (Array.isArray(res?.included_devices)) {
        setIncludedZapretDevices(new Set(res.included_devices))
      }
      if (Array.isArray(res?.excluded_devices)) {
        setExcludedZapretDevices(new Set(res.excluded_devices))
      }
      if (res?.device_mode === 'selected' || res?.device_mode === 'all_except_excluded') {
        setZapretDeviceMode(res.device_mode)
      }
      notify(
        enabled
          ? `Zapret включен для выбранных устройств (${batchItems.length})`
          : `Zapret выключен для выбранных устройств (${batchItems.length})`,
      )
      setSelected(new Set())
    } catch (e) {
      notify(e instanceof Error ? e.message : 'Ошибка массового переключения Zapret', true)
    } finally {
      setBusy(false)
    }
  }

  const hasDeviceInSet = (set: Set<string>, ip: string, mac: string) =>
    (Boolean(ip) && set.has(ip)) ||
    (Boolean(mac) && (set.has(mac.toUpperCase()) || set.has(mac.toLowerCase())))

  const mutateDeviceSet = (prev: Set<string>, ip: string, mac: string, add: boolean) => {
    const next = new Set(prev)
    if (add) {
      if (ip) next.add(ip)
      if (mac) {
        next.add(mac.toUpperCase())
        next.add(mac.toLowerCase())
      }
    } else {
      if (ip) next.delete(ip)
      if (mac) {
        next.delete(mac.toUpperCase())
        next.delete(mac.toLowerCase())
      }
    }
    return next
  }

  const handleToggleZapret = useCallback(async (ip: string, mac: string, enabled: boolean) => {
    const devKey = (mac || ip).toLowerCase()
    if (!devKey || zapretBusyKeysRef.current.has(devKey)) return

    const wasExcluded = hasDeviceInSet(excludedZapretDevices, ip, mac)
    const wasIncluded = hasDeviceInSet(includedZapretDevices, ip, mac)

    zapretBusyKeysRef.current.add(devKey)
    setZapretBusyKeys((prev) => new Set(prev).add(devKey))
    if (zapretDeviceMode === 'selected') {
      setIncludedZapretDevices((prev) => mutateDeviceSet(prev, ip, mac, enabled))
    } else {
      setExcludedZapretDevices((prev) => mutateDeviceSet(prev, ip, mac, !enabled))
    }

    try {
      await apiPost('devices/zapret-toggle', { ip, mac, enabled })
      notify(
        enabled
          ? `Zapret включен для ${ip || mac}`
          : `Zapret выключен для ${ip || mac}`
      )
    } catch (e) {
      if (zapretDeviceMode === 'selected') {
        setIncludedZapretDevices((prev) => mutateDeviceSet(prev, ip, mac, wasIncluded))
      } else {
        setExcludedZapretDevices((prev) => mutateDeviceSet(prev, ip, mac, wasExcluded))
      }
      notify(e instanceof Error ? e.message : 'Ошибка изменения Zapret для устройства', true)
    } finally {
      zapretBusyKeysRef.current.delete(devKey)
      setZapretBusyKeys((prev) => {
        const next = new Set(prev)
        next.delete(devKey)
        return next
      })
    }
  }, [excludedZapretDevices, includedZapretDevices, zapretDeviceMode, notify])

  const handleToggleGaming = useCallback(async (mac: string, ip: string, enabled: boolean) => {
    const macLower = mac.toLowerCase()
    setGamingDeviceMacs((prev) => {
      const next = new Set(prev)
      if (enabled) {
        next.add(macLower)
      } else {
        next.delete(macLower)
      }
      return next
    })
    setBusy(true)
    try {
      // Баг 135: бэкенду нужен IP — правила Mihomo/iptables игрового режима строятся по нему
      const dev = devices.find((d) => d.mac.toLowerCase() === macLower)
      await apiPost('gaming/toggle', {
        enabled,
        device_mac: mac,
        device_ip: ip || dev?.ip || undefined,
        device_name: dev?.name || undefined,
      })
      notify(enabled ? `🎮 Игровой режим включен для ${ip || mac}` : `⚪ Игровой режим выключен для ${ip || mac}`)
      window.dispatchEvent(new CustomEvent('xr:refresh-status'))
    } catch (e) {
      setGamingDeviceMacs((prev) => {
        const next = new Set(prev)
        if (enabled) {
          next.delete(macLower)
        } else {
          next.add(macLower)
        }
        return next
      })
      notify(e instanceof Error ? e.message : 'Ошибка переключения игрового режима', true)
      await load(false)
    } finally {
      setBusy(false)
    }
  }, [devices, notify, load])

  const handleToggleWhitelist = useCallback(async (ip: string, mac: string, enabled: boolean) => {
    const macLower = mac.toLowerCase()
    setWhitelistDeviceMacs((prev) => {
      const next = new Set(prev)
      if (enabled) {
        next.add(macLower)
      } else {
        next.delete(macLower)
      }
      return next
    })
    setBusy(true)
    try {
      await apiPost('whitelist/device/toggle', {
        ip,
        mac,
        enabled,
      })
      notify(
        enabled
          ? `🛡️ Режим белых списков включен для ${ip || mac}`
          : `⚪ Режим белых списков выключен для ${ip || mac}`
      )
      window.dispatchEvent(new CustomEvent('xr:refresh-status'))
    } catch (e) {
      setWhitelistDeviceMacs((prev) => {
        const next = new Set(prev)
        if (enabled) {
          next.delete(macLower)
        } else {
          next.add(macLower)
        }
        return next
      })
      notify(e instanceof Error ? e.message : 'Ошибка переключения белого списка', true)
      await load(false)
    } finally {
      setBusy(false)
    }
  }, [notify, load])

  const isDeviceZapretActive = (d: DeviceInfo) => {
    if (!zapretGlobalEnabled) return false
    if (zapretDeviceMode === 'selected') {
      return hasDeviceInSet(includedZapretDevices, d.ip, d.mac)
    }
    return !hasDeviceInSet(excludedZapretDevices, d.ip, d.mac)
  }

  const sortIndicator = (col: SortColumn) => {
    if (sortCol !== col) return ' ⇅'
    return sortAsc ? ' ↑' : ' ↓'
  }

  const effectivePolicySummary = useMemo(
    () => policySummaryFromApi ?? computePolicySummary(policies, devices),
    [policySummaryFromApi, policies, devices],
  )

  return (
    <section className="devices-card">
      <PolicyRoutingWarningBanner
        policySummary={effectivePolicySummary}
        notify={notify}
        onApplied={load}
        compact
      />
      <div className="devices-toolbar-wrap">
        <div className="devices-header-bar">
          <div className="devices-view-switcher" style={{ display: 'inline-flex', gap: 4, background: 'rgba(0,0,0,0.25)', padding: 3, borderRadius: 8 }}>
            <button
              type="button"
              className={`btn btn-xs ${activeView === 'table' ? 'btn-primary' : 'btn-secondary'}`}
              onClick={() => setActiveView('table')}
              title="Таблица устройств"
            >
              📋 Таблица
            </button>
            <button
              type="button"
              className={`btn btn-xs ${activeView === 'map' ? 'btn-primary' : 'btn-secondary'}`}
              onClick={() => setActiveView('map')}
              title="Интерактивная карта политик Keenetic"
            >
              🗺️ Карта политик
            </button>
          </div>
        </div>

        {activeView === 'table' && (
          <>
            {/* Верхняя строка управления */}
            <div className="devices-toolbar" data-testid="devices-table-toolbar">
              <div className="devices-search-box">
                <span className="devices-search-icon">🔍</span>
                <input
                  type="text"
                  className="devices-search-input"
                  placeholder="Поиск устройств..."
                  value={filter}
                  onChange={(e) => setFilter(e.target.value)}
                />
              </div>

              <div className="devices-filter-pills">
                <button
                  type="button"
                  className={`devices-pill-btn ${statusFilter === 'online' ? 'active' : ''}`}
                  onClick={() => setStatusFilter('online')}
                >
                  <span className="devices-pill-dot online" />
                  <span>В сети</span>
                  <span className="devices-pill-count tabular-nums">{onlineTotal}</span>
                </button>
                <button
                  type="button"
                  className={`devices-pill-btn ${statusFilter === 'offline' ? 'active' : ''}`}
                  onClick={() => setStatusFilter('offline')}
                >
                  <span className="devices-pill-dot offline" />
                  <span>Не в сети</span>
                  <span className="devices-pill-count tabular-nums">{offlineTotal}</span>
                </button>
                <button
                  type="button"
                  className={`devices-pill-btn ${statusFilter === 'all' ? 'active' : ''}`}
                  onClick={() => setStatusFilter('all')}
                >
                  <span>Все</span>
                  <span className="devices-pill-count tabular-nums">{devices.length}</span>
                </button>
              </div>

              <button
                type="button"
                className="devices-refresh-btn"
                onClick={() => void load()}
                disabled={busy}
              >
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <path d="M21.5 2v6h-6M21.34 15.57a10 10 0 1 1-.57-8.38l5.67-5.67" />
                </svg>
                <span>Обновить</span>
              </button>
            </div>

            {/* Сводка количества и трафика */}
            <div className="devices-summary-text" style={{ display: 'flex', gap: 16, alignItems: 'center', flexWrap: 'wrap' }}>
              <span>{onlineTotal} в сети / {offlineTotal} не в сети из {devices.length} устройств</span>
              {(totalDownBytes > 0 || totalUpBytes > 0) && (
                <span className="tabular-nums" style={{ fontFamily: 'Consolas, monospace', fontSize: 12, color: 'var(--accent)' }}>
                  ⚡ Трафик: ↓ {fmtBytes(totalDownBytes)} · ↑ {fmtBytes(totalUpBytes)}
                </span>
              )}
            </div>
          </>
        )}
      </div>

      {loading ? (
        <div className="devices-table-wrap" data-testid="devices-skeleton">
          <table className="devices-table">
            <thead>
              <tr>
                <th><input type="checkbox" checked={false} readOnly disabled /></th>
                <th>Устройство</th>
                <th>IP</th>
                <th>Политика</th>
                <th>Скорость</th>
                <th>Трафик</th>
                <th>Сервер</th>
                <th style={{ textAlign: 'center' }}>Zapret (DPI)</th>
                <th style={{ textAlign: 'center' }}>Игры 🎮</th>
                <th style={{ textAlign: 'center' }}>БС 🛡️</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {Array.from({ length: 6 }).map((_, i) => (
                <tr key={i} className="device-row">
                  <td><div className="skeleton-shimmer" style={{ width: 16, height: 16 }} /></td>
                  <td><div className="skeleton-shimmer" style={{ width: '80%', height: 16 }} /></td>
                  <td><div className="skeleton-shimmer" style={{ width: 90, height: 16 }} /></td>
                  <td><div className="skeleton-shimmer" style={{ width: 100, height: 24, borderRadius: 6 }} /></td>
                  <td><div className="skeleton-shimmer" style={{ width: 70, height: 24, borderRadius: 6 }} /></td>
                  <td><div className="skeleton-shimmer" style={{ width: 60, height: 16 }} /></td>
                  <td><div className="skeleton-shimmer" style={{ width: 110, height: 24, borderRadius: 6 }} /></td>
                  <td style={{ textAlign: 'center' }}><div className="skeleton-shimmer" style={{ width: 85, height: 24, borderRadius: 6 }} /></td>
                  <td style={{ textAlign: 'center' }}><div className="skeleton-shimmer" style={{ width: 75, height: 24, borderRadius: 6 }} /></td>
                  <td style={{ textAlign: 'center' }}><div className="skeleton-shimmer" style={{ width: 68, height: 24, borderRadius: 6 }} /></td>
                  <td style={{ textAlign: 'center' }}><div className="skeleton-shimmer" style={{ width: 40, height: 24, borderRadius: 6 }} /></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : activeView === 'map' ? (
        <PoliciesMap notify={notify} />
      ) : (
        <div className="devices-table-wrap">
          <table className="devices-table devices-main-table">
            <colgroup>
              <col style={{ width: '30px' }} />
              <col style={{ minWidth: '185px' }} />
              <col style={{ width: '104px' }} />
              <col style={{ width: '116px' }} />
              <col style={{ width: '76px' }} />
              <col style={{ width: '74px' }} />
              <col style={{ width: '155px' }} />
              <col style={{ width: '110px' }} />
              <col style={{ width: '110px' }} />
              <col style={{ width: '96px' }} />
              <col style={{ width: '72px' }} />
            </colgroup>
            <thead>
              <tr>
                <th>
                  <input
                    type="checkbox"
                    checked={Boolean(allVisibleSelected)}
                    onChange={(e) => toggleSelectAll(e.target.checked)}
                  />
                </th>
                <th className="sortable" onClick={() => handleSort('device')}>
                  Устройство{sortIndicator('device')}
                </th>
                <th className="sortable" onClick={() => handleSort('ip')}>
                  IP{sortIndicator('ip')}
                </th>
                <th className="sortable" onClick={() => handleSort('policy')}>
                  <span className="th-inner">
                    Политика{sortIndicator('policy')}
                    <HelpTip text="Профиль маршрутизации KeeneticOS, определяющий, идёт ли трафик устройства через XKeen или напрямую" />
                  </span>
                </th>
                <th className="sortable" onClick={() => handleSort('speed')}>
                  Скорость{sortIndicator('speed')}
                </th>
                <th className="sortable" onClick={() => handleSort('traffic')}>
                  Трафик{sortIndicator('traffic')}
                </th>
                <th className="sortable" onClick={() => handleSort('server')}>
                  Сервер{sortIndicator('server')}
                </th>
                <th style={{ textAlign: 'center' }}>
                  <span className="th-inner" style={{ justifyContent: 'center' }}>
                    Zapret (DPI)
                    <HelpTip text="Персональные правила для устройства: обход DPI (Zapret), игровой маршрут или туннель белых списков" />
                  </span>
                </th>
                <th style={{ textAlign: 'center' }}>Игры 🎮</th>
                <th style={{ textAlign: 'center' }} title="Режим белых списков (БС)">БС 🛡️</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {/* Секция В сети */}
              {(statusFilter === 'all' || statusFilter === 'online') && (
                <>
                  <tr>
                    <td colSpan={11} style={{ padding: '12px 14px 4px', borderBottom: 'none' }}>
                      <span className="devices-group-header online">
                        В сети ({sortedOnline.length})
                      </span>
                    </td>
                  </tr>
                  {sortedOnline.length === 0 && (
                    <tr>
                      <td colSpan={11} className="muted small" style={{ padding: '10px 14px' }}>
                        Нет устройств в сети
                      </td>
                    </tr>
                  )}
                  {sortedOnline.slice(0, onlineLimit).map((d) => (
                    <DeviceRow
                      key={d.mac}
                      d={d}
                      policies={policies}
                      servers={individualServers}
                      assigned={serverByIp.get(d.ip)}
                      drEntry={drMap[d.ip]}
                      devFailover={devFailover}
                      traffic={trafficMap[d.ip]}
                      busy={busy || zapretBusyKeys.has(d.mac.toLowerCase()) || (Boolean(d.ip) && zapretBusyKeys.has(d.ip.toLowerCase()))}
                      selected={selected.has(d.mac)}
                      onToggleSelect={toggleSelect}
                      applyPolicy={applyPolicy}
                      applySpeed={applySpeed}
                      applyServer={applyServer}
                      serverLabel={serverLabel}
                      openDrModal={openDrModal}
                      onOpenSchedule={handleOpenSchedule}
                      zapretActive={isDeviceZapretActive(d)}
                      onToggleZapret={handleToggleZapret}
                      gamingActive={gamingDeviceMacs.has(d.mac.toLowerCase())}
                      onToggleGaming={handleToggleGaming}
                      isGamingCompat={isGamingCompatByIp.has(d.ip)}
                      whitelistActive={whitelistDeviceMacs.has(d.mac.toLowerCase())}
                      onToggleWhitelist={handleToggleWhitelist}
                    />
                  ))}
                  {sortedOnline.length > onlineLimit && (
                    <tr>
                      <td colSpan={11} style={{ textAlign: 'center', padding: '10px 14px' }}>
                        <button
                          type="button"
                          className="btn sm ghost"
                          data-testid="devices-show-more-online"
                          onClick={() => setOnlineLimit((prev) => prev + DEVICES_PAGE)}
                        >
                          Показать ещё {Math.min(DEVICES_PAGE, sortedOnline.length - onlineLimit)} (осталось {sortedOnline.length - onlineLimit})
                        </button>
                      </td>
                    </tr>
                  )}
                </>
              )}

              {/* Секция Offline */}
              {statusFilter === 'all' && (
                <>
                  <tr>
                    <td colSpan={11} style={{ padding: '16px 14px 4px', borderBottom: 'none' }}>
                      <div
                        className="offline-accordion-row"
                        onClick={() => setOfflineExpanded((prev) => !prev)}
                      >
                        <span className={`offline-accordion-chevron ${offlineExpanded ? 'expanded' : ''}`}>
                          ›
                        </span>
                        <div className="offline-accordion-info">
                          <span className="offline-accordion-heading">
                            Не в сети ({sortedOffline.length})
                          </span>
                          {!offlineExpanded && (
                            <span className="offline-accordion-preview">
                              {offlinePreview}
                            </span>
                          )}
                        </div>
                      </div>
                    </td>
                  </tr>
                  {offlineExpanded &&
                    sortedOffline.slice(0, offlineLimit).map((d) => (
                      <DeviceRow
                        key={d.mac}
                        d={d}
                        policies={policies}
                        servers={individualServers}
                        assigned={serverByIp.get(d.ip)}
                        drEntry={drMap[d.ip]}
                        devFailover={devFailover}
                        traffic={trafficMap[d.ip]}
                        busy={busy || zapretBusyKeys.has(d.mac.toLowerCase()) || (Boolean(d.ip) && zapretBusyKeys.has(d.ip.toLowerCase()))}
                        selected={selected.has(d.mac)}
                        onToggleSelect={toggleSelect}
                        applyPolicy={applyPolicy}
                        applySpeed={applySpeed}
                        applyServer={applyServer}
                        serverLabel={serverLabel}
                        openDrModal={openDrModal}
                        onOpenSchedule={handleOpenSchedule}
                        zapretActive={isDeviceZapretActive(d)}
                        onToggleZapret={handleToggleZapret}
                        gamingActive={gamingDeviceMacs.has(d.mac.toLowerCase())}
                        onToggleGaming={handleToggleGaming}
                        isGamingCompat={isGamingCompatByIp.has(d.ip)}
                        whitelistActive={whitelistDeviceMacs.has(d.mac.toLowerCase())}
                        onToggleWhitelist={handleToggleWhitelist}
                      />
                    ))}
                  {offlineExpanded && sortedOffline.length > offlineLimit && (
                    <tr>
                      <td colSpan={11} style={{ textAlign: 'center', padding: '10px 14px' }}>
                        <button
                          type="button"
                          className="btn sm ghost"
                          data-testid="devices-show-more-offline"
                          onClick={() => setOfflineLimit((prev) => prev + DEVICES_PAGE)}
                        >
                          Показать ещё {Math.min(DEVICES_PAGE, sortedOffline.length - offlineLimit)} (осталось {sortedOffline.length - offlineLimit})
                        </button>
                      </td>
                    </tr>
                  )}
                </>
              )}

              {statusFilter === 'offline' && (
                <>
                  <tr>
                    <td colSpan={11} style={{ padding: '12px 14px 4px', borderBottom: 'none' }}>
                      <span className="devices-group-header">
                        Не в сети ({sortedOffline.length})
                      </span>
                    </td>
                  </tr>
                  {sortedOffline.length === 0 && (
                    <tr>
                      <td colSpan={11} className="muted small" style={{ padding: '10px 14px' }}>
                        Нет устройств не в сети
                      </td>
                    </tr>
                  )}
                  {sortedOffline.slice(0, offlineLimit).map((d) => (
                    <DeviceRow
                      key={d.mac}
                      d={d}
                      policies={policies}
                      servers={individualServers}
                      assigned={serverByIp.get(d.ip)}
                      drEntry={drMap[d.ip]}
                      devFailover={devFailover}
                      traffic={trafficMap[d.ip]}
                      busy={busy || zapretBusyKeys.has(d.mac.toLowerCase()) || (Boolean(d.ip) && zapretBusyKeys.has(d.ip.toLowerCase()))}
                      selected={selected.has(d.mac)}
                      onToggleSelect={toggleSelect}
                      applyPolicy={applyPolicy}
                      applySpeed={applySpeed}
                      applyServer={applyServer}
                      serverLabel={serverLabel}
                      openDrModal={openDrModal}
                      onOpenSchedule={handleOpenSchedule}
                      zapretActive={isDeviceZapretActive(d)}
                      onToggleZapret={handleToggleZapret}
                      gamingActive={gamingDeviceMacs.has(d.mac.toLowerCase())}
                      onToggleGaming={handleToggleGaming}
                      isGamingCompat={isGamingCompatByIp.has(d.ip)}
                      whitelistActive={whitelistDeviceMacs.has(d.mac.toLowerCase())}
                      onToggleWhitelist={handleToggleWhitelist}
                    />
                  ))}
                  {sortedOffline.length > offlineLimit && (
                    <tr>
                      <td colSpan={11} style={{ textAlign: 'center', padding: '10px 14px' }}>
                        <button
                          type="button"
                          className="btn sm ghost"
                          data-testid="devices-show-more-offline"
                          onClick={() => setOfflineLimit((prev) => prev + DEVICES_PAGE)}
                        >
                          Показать ещё {Math.min(DEVICES_PAGE, sortedOffline.length - offlineLimit)} (осталось {sortedOffline.length - offlineLimit})
                        </button>
                      </td>
                    </tr>
                  )}
                </>
              )}
            </tbody>
          </table>
        </div>
      )}

      {/* Плавающая нижняя панель действий при выборе устройств */}
      {selected.size > 0 && (
        <div className="floating-batch-bar">
          <span className="floating-batch-text">Выбрано: {selected.size}</span>
          <button
            type="button"
            className="floating-batch-btn"
            disabled={busy}
            onClick={() => setBatchPolicyOpen(true)}
          >
            Сменить политику
          </button>
          <button
            type="button"
            className="floating-batch-btn"
            disabled={busy}
            onClick={() => setBatchServerOpen(true)}
          >
            Сменить сервер
          </button>
          <button
            type="button"
            className="floating-batch-btn"
            disabled={busy}
            onClick={() => handleBatchZapret(true)}
            data-testid="batch-zapret-on-btn"
          >
            Zapret ВКЛ
          </button>
          <button
            type="button"
            className="floating-batch-btn"
            disabled={busy}
            onClick={() => handleBatchZapret(false)}
            data-testid="batch-zapret-off-btn"
          >
            Zapret ВЫКЛ
          </button>
          <button
            type="button"
            className="floating-batch-btn danger"
            disabled={busy}
            onClick={handleBatchDelete}
          >
            Удалить
          </button>
        </div>
      )}

      {/* Модальное окно смены политики для выбранных */}
      {batchPolicyOpen && (
        <div className="modal-overlay" onClick={() => setBatchPolicyOpen(false)}>
          <div className="modal sm" onClick={(e) => e.stopPropagation()}>
            <h2>Сменить политику (выбрано: {selected.size})</h2>
            <div className="modal-list">
              {policies.map((p) => (
                <button
                  key={p.id}
                  className="btn wide"
                  style={{ textAlign: 'left', marginBottom: 4 }}
                  onClick={() => handleBatchPolicyApply(p.id)}
                >
                  {p.name}
                </button>
              ))}
            </div>
            <div className="modal-actions">
              <button className="btn" onClick={() => setBatchPolicyOpen(false)}>Отмена</button>
            </div>
          </div>
        </div>
      )}

      {/* Модальное окно смены сервера для выбранных */}
      {batchServerOpen && (
        <div className="modal-overlay" onClick={() => setBatchServerOpen(false)}>
          <div className="modal sm" onClick={(e) => e.stopPropagation()}>
            <h2>Сменить сервер (выбрано: {selected.size})</h2>
            <div className="modal-list">
              <button
                className="btn wide"
                style={{ textAlign: 'left', marginBottom: 4 }}
                onClick={() => handleBatchServerApply('default')}
              >
                🌐 Общий активный узел
              </button>
              {individualServers.map((s) => (
                <button
                  key={s.id}
                  className="btn wide"
                  style={{ textAlign: 'left', marginBottom: 4 }}
                  onClick={() => handleBatchServerApply(s.id)}
                >
                  {s.name} · {s.ping_ms > 0 ? `${s.ping_ms} мс` : '—'}
                </button>
              ))}
            </div>
            <div className="modal-actions">
              <button className="btn" onClick={() => setBatchServerOpen(false)}>Отмена</button>
            </div>
          </div>
        </div>
      )}

      {/* Модальное окно резервирования и failover устройства */}
      {drModal && (
        <DeviceRoutingModal
          modal={drModal}
          servers={individualServers}
          whitelistProviders={whitelistProviders}
          busy={busy}
          hasExisting={!!drMap[drModal.ip]}
          onChange={setDrModal}
          onClose={() => setDrModal(null)}
          onSave={saveDr}
          serverLabel={serverLabel}
          notify={notify}
        />
      )}

      {/* Модальное окно расписания устройства */}
      {scheduleTarget && (
        <DeviceScheduleModal
          isOpen={true}
          deviceIp={scheduleTarget.ip}
          deviceName={scheduleTarget.name}
          availableServers={individualServers.map((s) => ({ id: s.id, name: s.name }))}
          onClose={() => setScheduleTarget(null)}
          notify={notify}
        />
      )}
    </section>
  )
}
