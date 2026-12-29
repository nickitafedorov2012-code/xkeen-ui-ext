import { useEffect, useState } from 'react'
import { apiGet } from '../api'
import { IconShield, IconRefresh } from './ui/Icons'
import { getErrorMessage } from '../utils/errorMessage'

interface DeviceNode {
  ip: string
  mac: string
  name: string
  policy_id: string
  xkeen_server: string
  active: boolean
}

interface PolicyNode {
  id: string
  name: string
  description?: string
  is_main?: boolean
  is_default?: boolean
}

interface ServerNode {
  id: string
  name: string
  is_active: boolean
  ping_ms?: number
  protocol?: string
}

interface PoliciesMapResponse {
  devices: DeviceNode[]
  policies: PolicyNode[]
  servers: ServerNode[]
}

interface PoliciesMapProps {
  notify: (msg: string, error?: boolean) => void
}

export default function PoliciesMap({ notify }: PoliciesMapProps) {
  const [data, setData] = useState<PoliciesMapResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [selectedDeviceIp, setSelectedDeviceIp] = useState<string | null>(null)

  const loadData = async () => {
    setLoading(true)
    try {
      const res = await apiGet<PoliciesMapResponse>('policies/map')
      const safeDevices = Array.isArray(res?.devices) ? res.devices : []
      const safePolicies = Array.isArray(res?.policies) ? res.policies : []
      const safeServers = Array.isArray(res?.servers) ? res.servers : []
      setData({ devices: safeDevices, policies: safePolicies, servers: safeServers })
      if (safeDevices.length > 0 && !selectedDeviceIp) {
        setSelectedDeviceIp(safeDevices[0].ip)
      }
    } catch (e: unknown) {
      notify('Ошибка загрузки карты политик: ' + getErrorMessage(e), true)
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    loadData()
  }, [])

  const safeDevices = Array.isArray(data?.devices) ? data.devices : []
  const safePolicies = Array.isArray(data?.policies) ? data.policies : []

  // UI-04: Всегда брать актуальный объект устройства из свежих данных data.devices по IP
  const selectedDevice = safeDevices.find((d) => d.ip === selectedDeviceIp) || safeDevices[0] || null

  if (loading || !data) {
    return <div className="card loading-placeholder">⏳ Построение карты политик роутера…</div>
  }

  const activeServerName = selectedDevice?.xkeen_server || 'По умолчанию (Основной прокси)'

  return (
    <div className="policies-map-view">
      <div className="section-header">
        <div>
          <h2>🗺️ Визуальная карта маршрутизации Keenetic</h2>
          <p className="muted">
            Наглядная топология трафика: Домашнее устройство ➔ Политика KeeneticOS ➔ Назначенный сервер XKeen / DIRECT.
          </p>
        </div>
        <button className="btn btn-sm btn-secondary" onClick={loadData} style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
          <IconRefresh size={14} />
          <span>Обновить карту</span>
        </button>
      </div>

      <div className="map-columns-container">
        {/* Колонка 1: Устройства */}
        <div className="map-column">
          <div className="map-column-header">
            <h4>📱 Устройства ({safeDevices.length})</h4>
            <span className="muted">Кликните для выбора</span>
          </div>
          <div className="map-nodes-list">
            {safeDevices.map((d) => {
              const isSelected = selectedDevice?.ip === d.ip
              return (
                <div
                  key={d.ip}
                  className={`map-node device-node ${isSelected ? 'selected' : ''}`}
                  onClick={() => setSelectedDeviceIp(d.ip)}
                >
                  <div className="node-title">
                    <span className="node-icon">{d.active ? '🟢' : '⚪'}</span>
                    <strong>{d.name || d.ip}</strong>
                  </div>
                  <div className="node-sub muted">
                    <code>{d.ip}</code> • {d.mac}
                  </div>
                  {d.xkeen_server && (
                    <div className="node-badge-server">🛰 {d.xkeen_server}</div>
                  )}
                </div>
              )
            })}
          </div>
        </div>

        {/* Колонка 2: Политики Keenetic */}
        <div className="map-column">
          <div className="map-column-header">
            <h4>🛡️ Политики KeeneticOS ({safePolicies.length})</h4>
            <span className="muted">Шлюзы провайдеров</span>
          </div>
          <div className="map-nodes-list">
            {safePolicies.map((p) => {
              const isLinked = selectedDevice?.policy_id === p.id
              const cleanPolicyName = (p.name || '').replace(/^[\p{Emoji}\uFE0F\u200D\s]+/u, '').trim() || p.name
              return (
                <div
                  key={p.id}
                  className={`map-node policy-node ${isLinked ? 'linked' : ''}`}
                >
                  <div className="node-title">
                    <IconShield size={14} className="node-icon" />
                    <strong>{cleanPolicyName}</strong>
                    {(p.is_main || p.is_default) && <span className="badge-main">Main</span>}
                  </div>
                  <div className="node-sub muted">{p.description || `ID: ${p.id}`}</div>
                  {isLinked && (
                    <div className="link-indicator">
                      ✔ Назначена для {selectedDevice?.name || selectedDevice?.ip}
                    </div>
                  )}
                </div>
              )
            })}
          </div>
        </div>

        {/* Колонка 3: Выходные узлы XKeen */}
        <div className="map-column">
          <div className="map-column-header">
            <h4>🛰️ Выходной сервер / Прокси</h4>
            <span className="muted">Mihomo Core</span>
          </div>
          <div className="map-nodes-list">
            <div className={`map-node server-node ${selectedDevice?.xkeen_server ? 'active-target' : ''}`}>
              <div className="node-title">
                <span className="node-icon">🌐</span>
                <strong>{activeServerName}</strong>
              </div>
              <div className="node-sub muted">
                {selectedDevice ? (
                  <span>
                    Трафик <strong>{selectedDevice.name || selectedDevice.ip}</strong> выходит через этот узел.
                  </span>
                ) : (
                  'Выберите устройство'
                )}
              </div>
            </div>

            <div className="card-note">
              💡 <em>Совет:</em> Индивидуальные серверы настраиваются во вкладке <strong>«📱 Устройства»</strong>.
            </div>
          </div>
        </div>
      </div>
    </div>
  )
}
