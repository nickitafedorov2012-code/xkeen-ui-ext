import { useEffect, useRef, useState } from 'react'
import { HelpTip } from '../ui/HelpTip'
import type { VkTurnProfile, VkTurnStatus } from '../../types'
import { saveVkTurnConfig, testVkTurnSubnets, type VkTurnSubnetProbeResult } from '../../api'
import { errMessage, normalizePower, POWER_STEPS } from './vkturnHelpers'

interface VkTurnCoreSettingsTabProps {
  status: VkTurnStatus
  activeProfile: VkTurnProfile | null
  notify: (msg: string, error?: boolean) => void
  onRefreshStatus: () => Promise<void>
}

export function VkTurnCoreSettingsTab({
  status,
  activeProfile,
  notify,
  onRefreshStatus,
}: VkTurnCoreSettingsTabProps) {
  const threadsLimit = activeProfile?.threads_limit ?? null
  const availableSteps = POWER_STEPS.filter((s) => !threadsLimit || s <= threadsLimit)

  const [power, setPower] = useState<number>(() =>
    normalizePower(activeProfile?.power ?? status.target_streams ?? 20, threadsLimit)
  )
  const [exactWorkers, setExactWorkers] = useState(Boolean(status.exact_workers))
  const [allowHashRedist, setAllowHashRedist] = useState(Boolean(status.allow_hash_redistribution))
  const [extraThreads, setExtraThreads] = useState(Boolean(status.extra_threads))
  const [turnTransport, setTurnTransport] = useState<string>(status.turn_transport || 'auto')
  const [obfsMode, setObfsMode] = useState(status.obfs_mode || 'audio')
  const [srtpMode, setSrtpMode] = useState(status.srtp_mode || 'auto')
  const [fingerprint, setFingerprint] = useState(status.fingerprint || 'chrome')
  const [turnSubnet, setTurnSubnet] = useState(status.turn_subnet || '')
  const [customTurnIps, setCustomTurnIps] = useState(status.custom_turn_ips || '')
  const [clientIds, setClientIds] = useState((status.client_ids || []).join(', '))
  const [idleAutoScale, setIdleAutoScale] = useState(Boolean(status.idle_auto_scale))
  const [goobyEnabled, setGoobyEnabled] = useState(Boolean(status.gooby_enabled))
  const [goobyStrategy, setGoobyStrategy] = useState(status.gooby_strategy || 'current')
  const [testingSubnets, setTestingSubnets] = useState(false)
  const [subnetResults, setSubnetResults] = useState<VkTurnSubnetProbeResult[]>([])
  const [bestSubnetId, setBestSubnetId] = useState<string | null>(null)

  // Внутренняя маршрутизация ядра focsq (свёрнута по умолчанию)
  const [coreRoutingOpen, setCoreRoutingOpen] = useState(false)
  const [domainRouting, setDomainRouting] = useState(Boolean(status.domain_routing))
  const [excludeRuZones, setExcludeRuZones] = useState(Boolean(status.exclude_ru_zones))
  const [templateDomains, setTemplateDomains] = useState(Boolean(status.template_domains))
  const [domainWhitelist, setDomainWhitelist] = useState(Boolean(status.domain_whitelist))
  const [directDomains, setDirectDomains] = useState(status.direct_domains || '')
  const [ipRouting, setIpRouting] = useState(Boolean(status.ip_routing))
  const [ipWhitelist, setIpWhitelist] = useState(Boolean(status.ip_whitelist))
  const [directIps, setDirectIps] = useState(status.direct_ips || '')

  const [saving, setSaving] = useState(false)
  const [dirty, setDirty] = useState(false)
  const lastProfileIdRef = useRef<string | null>(activeProfile?.id ?? null)

  const markDirty = () => {
    setDirty(true)
  }

  useEffect(() => {
    const profileChanged = lastProfileIdRef.current !== (activeProfile?.id ?? null)
    if (profileChanged) {
      lastProfileIdRef.current = activeProfile?.id ?? null
      setDirty(false)
    }
    if (dirty && !profileChanged) return

    setPower(normalizePower(activeProfile?.power ?? status.target_streams ?? 20, activeProfile?.threads_limit))
    setExactWorkers(Boolean(status.exact_workers))
    setAllowHashRedist(Boolean(status.allow_hash_redistribution))
    setExtraThreads(Boolean(status.extra_threads))
    setTurnTransport(status.turn_transport || 'auto')
    setObfsMode(status.obfs_mode || 'audio')
    setSrtpMode(status.srtp_mode || 'auto')
    setFingerprint(status.fingerprint || 'chrome')
    setTurnSubnet(status.turn_subnet || '')
    setCustomTurnIps(status.custom_turn_ips || '')
    setClientIds((status.client_ids || []).join(', '))
    setIdleAutoScale(Boolean(status.idle_auto_scale))
    setGoobyEnabled(Boolean(status.gooby_enabled))
    setGoobyStrategy(status.gooby_strategy || 'current')
    setDomainRouting(Boolean(status.domain_routing))
    setExcludeRuZones(Boolean(status.exclude_ru_zones))
    setTemplateDomains(Boolean(status.template_domains))
    setDomainWhitelist(Boolean(status.domain_whitelist))
    setDirectDomains(status.direct_domains || '')
    setIpRouting(Boolean(status.ip_routing))
    setIpWhitelist(Boolean(status.ip_whitelist))
    setDirectIps(status.direct_ips || '')
  }, [dirty, activeProfile?.id, activeProfile?.power, activeProfile?.threads_limit, status])

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault()
    setSaving(true)
    try {
      const parsedClientIds = clientIds
        .split(/[\s,;]+/)
        .map((s) => s.trim())
        .filter(Boolean)

      await saveVkTurnConfig({
        streams: power,
        exact_workers: exactWorkers,
        allow_hash_redistribution: allowHashRedist,
        extra_threads: extraThreads,
        idle_auto_scale: idleAutoScale,
        gooby_enabled: goobyEnabled,
        gooby_strategy: goobyStrategy,
        turn_transport: turnTransport,
        obfs_mode: obfsMode,
        srtp_mode: srtpMode,
        fingerprint,
        turn_subnet: turnSubnet,
        custom_turn_ips: customTurnIps,
        client_ids: parsedClientIds,
        domain_routing: domainRouting,
        exclude_ru_zones: excludeRuZones,
        template_domains: templateDomains,
        domain_whitelist: domainWhitelist,
        direct_domains: directDomains,
        ip_routing: ipRouting,
        ip_whitelist: ipWhitelist,
        direct_ips: directIps,
      })
      notify('Настройки ядра focsq сохранены')
      setDirty(false)
      await onRefreshStatus()
    } catch (err) {
      notify(errMessage(err, 'Не удалось сохранить настройки ядра'), true)
    } finally {
      setSaving(false)
    }
  }

  const handleTestSubnets = async () => {
    setTestingSubnets(true)
    try {
      const res = await testVkTurnSubnets()
      setSubnetResults(res.results || [])
      setBestSubnetId(res.best_subnet_id ?? null)
      const okCount = (res.results || []).filter((r) => r.ok).length
      notify(
        okCount > 0
          ? `Проверка подсетей завершена: доступно ${okCount} из ${(res.results || []).length}`
          : 'Ни одна подсеть TURN не ответила на пробу',
        okCount === 0,
      )
    } catch (err) {
      notify(errMessage(err, 'Не удалось проверить подсети TURN'), true)
    } finally {
      setTestingSubnets(false)
    }
  }

  const linksCount = Math.max(status.links_count || 1, 1)
  const overFiftyWarning = power > 50
  const perLinkWarning = status.vk_auth_mode !== 'vk_teams' && status.vk_hash_mode !== 'auto_js' && power > linksCount * 10

  return (
    <form
      data-testid="vkturn-tab-core"
      onSubmit={handleSave}
      style={{ display: 'flex', flexDirection: 'column', gap: 14 }}
    >
      {/* Блок 1: Потоки и производительность */}
      <div className="card" style={{ padding: 16, display: 'flex', flexDirection: 'column', gap: 12 }}>
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: 8 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
            <h3 style={{ margin: 0, fontSize: 15 }}>Потоки и воркеры</h3>
            <HelpTip text="Мощность хранится индивидуально в текущем профиле и ограничивается лимитом провайдера (threadsLimit). Для роутера обычно оптимально 10–30 потоков." />
          </div>
          {activeProfile && (
            <span style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
              Профиль: <strong>{activeProfile.name}</strong>
              {threadsLimit ? ` · лимит ${threadsLimit}` : ''}
            </span>
          )}
        </div>

        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
          {availableSteps.map((step) => (
            <button
              key={step}
              type="button"
              className={power === step ? 'btn btn-primary' : 'btn btn-secondary'}
              style={{ fontSize: 12.5, padding: '5px 11px', minWidth: 44 }}
              onClick={() => {
                markDirty()
                setPower(step)
              }}
            >
              {step}
            </button>
          ))}
        </div>

        {(overFiftyWarning || perLinkWarning) && (
          <div
            data-testid="vkturn-workers-warning"
            style={{
              padding: '8px 12px',
              borderRadius: 8,
              background: 'rgba(245, 158, 11, 0.1)',
              border: '1px solid rgba(245, 158, 11, 0.35)',
              fontSize: 12.5,
              color: '#fcd34d',
              lineHeight: 1.45,
            }}
          >
            ⚠️ {overFiftyWarning
              ? 'Выбрано больше 50 потоков: эмпирический потолок VK ~50 потоков, на роутере 24/7 рекомендуется 10–20 потоков для защиты аккаунта.'
              : `Выбрано больше 10 потоков на 1 ссылку (${power} / ${linksCount}): возможны ошибки квоты STUN 486 — добавьте запасные ссылки или снизьте потоки.`}
          </div>
        )}

        <div style={{ display: 'flex', flexDirection: 'column', gap: 8, paddingTop: 4 }}>
          <label style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 13, cursor: 'pointer' }}>
            <input type="checkbox" checked={idleAutoScale} onChange={(e) => { markDirty(); setIdleAutoScale(e.target.checked) }} />
            <span>Снижать потоки в простое до 4 (<code>SCALE_WORKERS</code>)</span>
          </label>
          <label style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 13, cursor: 'pointer' }}>
            <input type="checkbox" checked={exactWorkers} onChange={(e) => { markDirty(); setExactWorkers(e.target.checked) }} />
            <span>Точное число воркеров (<code>--exact-workers</code>)</span>
          </label>
          <label style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 13, cursor: 'pointer' }}>
            <input
              type="checkbox"
              checked={allowHashRedist}
              onChange={(e) => { markDirty(); setAllowHashRedist(e.target.checked) }}
            />
            <span>Перераспределять воркеры при нехватке хешей (<code>--allow-hash-redistribution</code>)</span>
          </label>
          <label style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 13, cursor: 'pointer' }}>
            <input type="checkbox" checked={extraThreads} onChange={(e) => { markDirty(); setExtraThreads(e.target.checked) }} />
            <span>Дополнительные потоки рантайма (<code>--runtime-threads</code>)</span>
          </label>
        </div>
      </div>

      {/* Блок 2: Транспорт, обфускация, SRTP, TURN */}
      <div className="card" style={{ padding: 16, display: 'flex', flexDirection: 'column', gap: 12 }}>
        <h3 style={{ margin: 0, fontSize: 15 }}>Транспорт и маскировка</h3>

        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))', gap: 12 }}>
          <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
            <span>Транспорт TURN</span>
            <select value={turnTransport} onChange={(e) => { markDirty(); setTurnTransport(e.target.value) }}>
              <option value="auto">Авто (UDP → TCP)</option>
              <option value="udp">Только UDP</option>
              <option value="tcp">Только TCP</option>
            </select>
          </label>

          <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
            <span>Обфускация (obfs)</span>
            <select value={obfsMode} onChange={(e) => { markDirty(); setObfsMode(e.target.value) }}>
              <option value="audio">Audio (по умолчанию)</option>
              <option value="video">Video</option>
              <option value="unified">Unified</option>
            </select>
          </label>

          <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
            <span>Режим SRTP</span>
            <select value={srtpMode} onChange={(e) => { markDirty(); setSrtpMode(e.target.value) }}>
              <option value="auto">Авто</option>
              <option value="dtls-srtp">DTLS-SRTP</option>
              <option value="wrap-srtp">WRAP-SRTP</option>
            </select>
          </label>

          <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
            <span>TLS-отпечаток</span>
            <select value={fingerprint} onChange={(e) => { markDirty(); setFingerprint(e.target.value) }}>
              <option value="chrome">Chrome</option>
              <option value="firefox">Firefox</option>
              <option value="safari">Safari</option>
              <option value="edge">Edge</option>
              <option value="opera">Opera</option>
            </select>
          </label>
        </div>

        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: 12 }}>
          <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
            <span>Подсеть TURN VK</span>
            <select value={turnSubnet} onChange={(e) => { markDirty(); setTurnSubnet(e.target.value) }}>
              <option value="">Автовыбор (все подсети)</option>
              {(status.turn_subnets || []).map((s) => (
                <option key={s.id} value={s.id}>
                  {s.title} ({s.cidr})
                </option>
              ))}
            </select>
          </label>

          <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
            <span>Свои IP TURN (через запятую)</span>
            <input
              type="text"
              className="input"
              value={customTurnIps}
              onChange={(e) => { markDirty(); setCustomTurnIps(e.target.value) }}
              placeholder="95.163.34.143, 95.163.34.144"
              style={{ width: '100%', boxSizing: 'border-box' }}
            />
          </label>

          <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12.5 }}>
            <span>VK Client IDs (через запятую)</span>
            <input
              type="text"
              className="input"
              value={clientIds}
              onChange={(e) => { markDirty(); setClientIds(e.target.value) }}
              placeholder="По умолчанию встроенные"
              style={{ width: '100%', boxSizing: 'border-box' }}
            />
          </label>
        </div>

        <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 10 }}>
          <button
            type="button"
            className="btn btn-secondary"
            data-testid="vkturn-test-subnets-btn"
            disabled={testingSubnets}
            onClick={handleTestSubnets}
            style={{ fontSize: 12.5, padding: '5px 12px' }}
          >
            {testingSubnets ? 'Проверяю подсети…' : 'Проверить TURN-подсети'}
          </button>
          {turnTransport !== 'udp' && (
            <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 10 }}>
              <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 12.5, cursor: 'pointer' }}>
                <input
                  type="checkbox"
                  checked={goobyEnabled}
                  onChange={(e) => { markDirty(); setGoobyEnabled(e.target.checked) }}
                />
                <span>Включить Gooby (DPI-обход TCP)</span>
              </label>
              {goobyEnabled && (
                <select
                  aria-label="Стратегия Gooby"
                  value={goobyStrategy}
                  onChange={(e) => { markDirty(); setGoobyStrategy(e.target.value) }}
                  style={{ fontSize: 12.5, padding: '4px 8px' }}
                >
                  <option value="current">current</option>
                  <option value="gentle">gentle</option>
                  <option value="extended">extended</option>
                </select>
              )}
            </div>
          )}
        </div>

        {subnetResults.length > 0 && (
          <div
            data-testid="vkturn-subnet-results"
            style={{
              display: 'grid',
              gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))',
              gap: 8,
            }}
          >
            {subnetResults.map((r) => {
              const isBest = bestSubnetId === r.id
              return (
                <button
                  key={r.id}
                  type="button"
                  className={turnSubnet === r.id ? 'btn btn-primary' : 'btn btn-secondary'}
                  onClick={() => { markDirty(); setTurnSubnet(r.id) }}
                  style={{
                    textAlign: 'left',
                    padding: '7px 10px',
                    fontSize: 12,
                    border: isBest ? '1px solid #22c55e' : undefined,
                  }}
                >
                  <div style={{ fontWeight: 600 }}>
                    {r.title} {isBest ? '★' : ''}
                  </div>
                  <div style={{ fontSize: 11.5, opacity: 0.85 }}>
                    {r.ok && r.rtt_ms !== null ? `RTT: ${r.rtt_ms} мс (${r.tested_ip})` : 'Не отвечает'}
                  </div>
                </button>
              )
            })}
          </div>
        )}
      </div>

      {/* Блок 3: Свёрнутый спойлер внутренней маршрутизации ядра focsq */}
      <div className="card" style={{ padding: 14 }}>
        <button
          type="button"
          onClick={() => setCoreRoutingOpen((v) => !v)}
          style={{
            width: '100%',
            background: 'transparent',
            border: 'none',
            color: 'var(--text-primary)',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            cursor: 'pointer',
            padding: 0,
            fontSize: 14,
            fontWeight: 600,
          }}
        >
          <span>⚙️ Внутренняя маршрутизация ядра focsq (для опытных)</span>
          <span>{coreRoutingOpen ? '▲' : '▼'}</span>
        </button>

        {coreRoutingOpen && (
          <div style={{ marginTop: 12, display: 'flex', flexDirection: 'column', gap: 10 }}>
            <div
              style={{
                padding: '8px 12px',
                borderRadius: 8,
                background: 'rgba(245, 158, 11, 0.1)',
                border: '1px solid rgba(245, 158, 11, 0.35)',
                fontSize: 12.5,
                color: '#fcd34d',
              }}
            >
              ⚠️ На роутере XKeen Route маршрутизацией трафика уже управляет <strong>Mihomo</strong>. Включайте
              внутренние фильтры ядра <code>focsq</code> только если точно знаете, зачем вам двойная фильтрация.
            </div>

            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 14 }}>
              <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13 }}>
                <input type="checkbox" checked={domainRouting} onChange={(e) => { markDirty(); setDomainRouting(e.target.checked) }} />
                Доменная маршрутизация
              </label>
              <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13 }}>
                <input type="checkbox" checked={excludeRuZones} onChange={(e) => { markDirty(); setExcludeRuZones(e.target.checked) }} />
                Исключать зоны .ru/.рф
              </label>
              <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13 }}>
                <input type="checkbox" checked={templateDomains} onChange={(e) => { markDirty(); setTemplateDomains(e.target.checked) }} />
                Шаблонные домены
              </label>
              <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13 }}>
                <input type="checkbox" checked={domainWhitelist} onChange={(e) => { markDirty(); setDomainWhitelist(e.target.checked) }} />
                Режим белого списка доменов
              </label>
            </div>

            <textarea
              className="input"
              rows={2}
              value={directDomains}
              onChange={(e) => { markDirty(); setDirectDomains(e.target.value) }}
              placeholder="Домены для direct/whitelist (по одному на строку или через запятую)"
              style={{ width: '100%', boxSizing: 'border-box', fontFamily: 'monospace', fontSize: 12 }}
            />

            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 14 }}>
              <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13 }}>
                <input type="checkbox" checked={ipRouting} onChange={(e) => { markDirty(); setIpRouting(e.target.checked) }} />
                IP-маршрутизация
              </label>
              <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13 }}>
                <input type="checkbox" checked={ipWhitelist} onChange={(e) => { markDirty(); setIpWhitelist(e.target.checked) }} />
                Режим белого списка IP
              </label>
            </div>

            <textarea
              className="input"
              rows={2}
              value={directIps}
              onChange={(e) => { markDirty(); setDirectIps(e.target.value) }}
              placeholder="IP/CIDR для direct/whitelist (например 192.168.0.0/16)"
              style={{ width: '100%', boxSizing: 'border-box', fontFamily: 'monospace', fontSize: 12 }}
            />
          </div>
        )}
      </div>

      <div>
        <button type="submit" className="btn btn-primary" disabled={saving}>
          {saving ? 'Сохраняю…' : 'Сохранить настройки ядра'}
        </button>
      </div>
    </form>
  )
}
