import { useState } from 'react'
import { apiPost } from '../api'
import type { DeviceInfo, PolicyInfo, PolicySummary } from '../types'
import { IconAlert, IconShield, IconZap } from './ui/Icons'
import { getErrorMessage } from '../utils/errorMessage'

interface Props {
  policySummary?: PolicySummary | null
  matchDirectWithoutZapret?: boolean
  notify: (msg: string, isError?: boolean) => void
  onApplied?: () => void
  compact?: boolean
}

export function findXkeenPolicy(policies: PolicyInfo[]): PolicyInfo | null {
  if (!Array.isArray(policies) || policies.length === 0) return null
  return (
    policies.find((p) => p.id === 'Policy0' || p.id.toLowerCase() === 'xkeen') ||
    policies.find((p) => !p.is_default && p.id !== 'block' && p.name.toLowerCase().includes('xkeen')) ||
    null
  )
}

export function computePolicySummary(policies: PolicyInfo[], devices: DeviceInfo[]): PolicySummary | null {
  const xkeenPol = findXkeenPolicy(policies)
  if (!xkeenPol) return null

  let activeXkeen = 0
  let activeDefault = 0
  let totalActive = 0
  let curInDefault = false
  let curMac: string | null = null
  let curName: string | null = null
  let curIp: string | null = null
  const defaultMacs = new Set<string>()

  for (const d of devices) {
    if (!(d.online || d.is_current_device)) continue
    const pol = (d.policy || '').trim()
    if (pol === 'block') continue
    totalActive += 1
    const isDefault = pol === '' || pol === 'default'
    const mac = (d.mac || '').trim()
    if (isDefault) {
      activeDefault += 1
      if (mac) defaultMacs.add(mac)
      if (d.is_current_device) {
        curInDefault = true
        curMac = mac || null
        curName = d.name?.trim() || null
        curIp = d.ip?.trim() || null
      }
    } else {
      activeXkeen += 1
    }
  }

  return {
    has_xkeen_policy: true,
    xkeen_policy_id: xkeenPol.id,
    xkeen_policy_name: xkeenPol.name,
    active_xkeen_count: activeXkeen,
    active_default_count: activeDefault,
    total_active_count: totalActive,
    current_device_in_default: curInDefault,
    current_device_mac: curMac,
    current_device_name: curName,
    current_device_ip: curIp,
    default_active_macs: Array.from(defaultMacs),
  }
}

export default function PolicyRoutingWarningBanner({
  policySummary,
  matchDirectWithoutZapret,
  notify,
  onApplied,
  compact,
}: Props) {
  const [busyAction, setBusyAction] = useState<'current' | 'all' | 'rules' | null>(null)

  const needsPolicyAttention = Boolean(
    policySummary?.has_xkeen_policy &&
      policySummary.xkeen_policy_id &&
      ((policySummary.active_xkeen_count === 0 && policySummary.active_default_count > 0) ||
        policySummary.current_device_in_default),
  )

  if (!needsPolicyAttention && !matchDirectWithoutZapret) {
    return null
  }

  const moveDevicesToXkeen = async (macs: string[], mode: 'current' | 'all') => {
    const policyId = policySummary?.xkeen_policy_id
    if (!policyId || macs.length === 0 || busyAction) return
    setBusyAction(mode)
    try {
      const res = await apiPost<{ applied?: number; errors?: string[] }>('devices/policy', {
        macs,
        policy_id: policyId,
      })
      const count = res?.applied ?? macs.length
      notify(
        mode === 'current'
          ? 'Текущее устройство переведено в политику xkeen'
          : `Переведено устройств в политику xkeen: ${count}`,
      )
      window.dispatchEvent(new CustomEvent('xr:data-changed'))
      window.dispatchEvent(new CustomEvent('xr:refresh-status'))
      onApplied?.()
    } catch (e: unknown) {
      notify('Ошибка смены политики: ' + getErrorMessage(e), true)
    } finally {
      setBusyAction(null)
    }
  }

  const applyDefaultRules = async () => {
    if (busyAction) return
    setBusyAction('rules')
    try {
      const res = await apiPost<{ message?: string }>('routing/init-default-rules')
      notify(res?.message || 'Базовые правила маршрутизации применены')
      window.dispatchEvent(new CustomEvent('xr:data-changed'))
      window.dispatchEvent(new CustomEvent('xr:refresh-status'))
      onApplied?.()
    } catch (e: unknown) {
      notify('Ошибка применения правил: ' + getErrorMessage(e), true)
    } finally {
      setBusyAction(null)
    }
  }

  const xkeenLabel = policySummary?.xkeen_policy_name || policySummary?.xkeen_policy_id || 'xkeen'
  const allDefaultMacs = policySummary?.default_active_macs || []
  const showCurrentBtn = Boolean(policySummary?.current_device_in_default && policySummary?.current_device_mac)
  const showAllBtn =
    allDefaultMacs.length > 0 &&
    ((policySummary?.active_xkeen_count ?? 0) === 0 || allDefaultMacs.length > 1 || !showCurrentBtn)

  return (
    <>
      {needsPolicyAttention && policySummary && (
        <div
          className="notice-banner"
          data-testid="xkeen-policy-warning-banner"
          style={{
            background: 'rgba(234, 179, 8, 0.1)',
            border: '1px solid #eab308',
            padding: compact ? '8px 12px' : 12,
            borderRadius: 8,
            marginBottom: compact ? 12 : 16,
            display: 'flex',
            justifyContent: 'space-between',
            alignItems: 'center',
            gap: 12,
            flexWrap: 'wrap',
          }}
        >
          <div style={{ flex: '1 1 280px' }}>
            <b style={{ color: '#eab308', fontSize: compact ? 12 : 13, display: 'inline-flex', alignItems: 'center', gap: 6 }}>
              <IconShield size={14} />
              {policySummary.active_xkeen_count === 0
                ? 'Устройства в политике «По умолчанию» — VPN для них не работает'
                : `Это устройство (${policySummary.current_device_name || policySummary.current_device_ip || 'текущее'}) в политике «По умолчанию»`}
            </b>
            <p style={{ margin: '4px 0 0', fontSize: compact ? 11.5 : 12 }} className="muted">
              {policySummary.active_xkeen_count === 0
                ? `На роутере настроена политика «${xkeenLabel}», но ни одно активное устройство в неё не переведено. Устройства в политике «По умолчанию» полностью исключаются из перехвата XKeen.`
                : `На роутере активна политика «${xkeenLabel}», поэтому текущее устройство в политике «По умолчанию» обходит VPN.`}
            </p>
          </div>
          <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
            {showCurrentBtn && policySummary.current_device_mac && (
              <button
                type="button"
                className="btn btn-warning sm"
                disabled={busyAction !== null}
                onClick={() => moveDevicesToXkeen([policySummary.current_device_mac!], 'current')}
                data-testid="move-current-to-xkeen-btn"
                style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
              >
                <IconZap size={13} />
                {busyAction === 'current' ? 'Перевод…' : 'Перевести это устройство в xkeen'}
              </button>
            )}
            {showAllBtn && (
              <button
                type="button"
                className={`btn ${showCurrentBtn ? 'ghost' : 'btn-warning'} sm`}
                disabled={busyAction !== null}
                onClick={() => moveDevicesToXkeen(allDefaultMacs, 'all')}
                data-testid="move-all-to-xkeen-btn"
                style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
              >
                <IconZap size={13} />
                {busyAction === 'all' ? 'Перевод…' : `Перевести все активные в xkeen (${allDefaultMacs.length})`}
              </button>
            )}
          </div>
        </div>
      )}

      {matchDirectWithoutZapret && (
        <div
          className="notice-banner"
          data-testid="match-direct-warning-banner"
          style={{
            background: 'rgba(234, 179, 8, 0.1)',
            border: '1px solid #eab308',
            padding: compact ? '8px 12px' : 12,
            borderRadius: 8,
            marginBottom: compact ? 12 : 16,
            display: 'flex',
            justifyContent: 'space-between',
            alignItems: 'center',
            gap: 12,
            flexWrap: 'wrap',
          }}
        >
          <div style={{ flex: '1 1 280px' }}>
            <b style={{ color: '#eab308', fontSize: compact ? 12 : 13, display: 'inline-flex', alignItems: 'center', gap: 6 }}>
              <IconAlert size={14} />
              В правилах Mihomo указано MATCH,DIRECT при выключенном Zapret
            </b>
            <p style={{ margin: '4px 0 0', fontSize: compact ? 11.5 : 12 }} className="muted">
              Зарубежный трафик идёт напрямую в обход выбранного VPN-сервера. Примените базовый режим (РФ напрямую, остальное через VPN).
            </p>
          </div>
          <button
            type="button"
            className="btn btn-warning sm"
            disabled={busyAction !== null}
            onClick={applyDefaultRules}
            data-testid="init-default-rules-btn"
            style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
          >
            <IconZap size={13} />
            {busyAction === 'rules' ? 'Применение…' : 'Включить базовые правила'}
          </button>
        </div>
      )}
    </>
  )
}
