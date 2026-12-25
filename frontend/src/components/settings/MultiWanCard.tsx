import { useCallback, useEffect, useRef, useState } from 'react'
import { apiGet, apiPost } from '../../api'
import {
  AutoTuneStatus,
  MultiWanChannelConfig,
  MultiWanStatus,
  MultiWanWeightMode,
} from '../../types'
import { HelpTip } from '../ui/HelpTip'
import { ToggleSwitch } from '../ui/ToggleSwitch'

interface Props {
  notify: (msg: string, error?: boolean) => void
}

const KIND_ICON: Record<string, string> = {
  modem: '📶',
  wisp: '📡',
  ethernet: '🔌',
}

const KIND_LABEL: Record<string, string> = {
  modem: 'USB-модем',
  wisp: 'WISP Wi-Fi',
  ethernet: 'Ethernet',
}

function stateBadge(
  state: string,
  flapping: boolean,
  probeReason?: string | null,
): { text: string; color: string; bg: string } {
  if (flapping || state === 'quarantine') {
    return { text: '🟡 Нестабилен', color: '#fbbf24', bg: 'rgba(251, 191, 36, 0.14)' }
  }
  switch (state) {
    case 'online':
      return { text: '🟢 Активен', color: '#34d399', bg: 'rgba(52, 211, 153, 0.14)' }
    case 'standby':
      return { text: '🟡 Резерв', color: '#fbbf24', bg: 'rgba(251, 191, 36, 0.14)' }
    default:
      if (probeReason === 'captive_or_tls_reset') {
        return { text: '🔴 Заглушка оператора (нет TLS)', color: '#f87171', bg: 'rgba(248, 113, 113, 0.14)' }
      }
      if (probeReason === 'timeout') {
        return { text: '🔴 Нет ответа (таймаут)', color: '#f87171', bg: 'rgba(248, 113, 113, 0.14)' }
      }
      return { text: '🔴 Нет интернета', color: '#f87171', bg: 'rgba(248, 113, 113, 0.14)' }
  }
}

export function MultiWanCard({ notify }: Props) {
  const [mw, setMw] = useState<MultiWanStatus | null>(null)
  const [busy, setBusy] = useState(false)
  const [probing, setProbing] = useState(false)
  const [weightDrafts, setWeightDrafts] = useState<Record<string, number>>({})
  const weightTimerRef = useRef<number | null>(null)
  const [autoTune, setAutoTune] = useState<AutoTuneStatus | null>(null)
  const [autoApply, setAutoApply] = useState(true)
  const [allowCreateVkLinks, setAllowCreateVkLinks] = useState(true)
  const [autoTuneBusy, setAutoTuneBusy] = useState(false)

  useEffect(() => () => {
    if (weightTimerRef.current !== null) {
      window.clearTimeout(weightTimerRef.current)
    }
  }, [])

  const statusInFlightRef = useRef(false)
  const autoTuneInFlightRef = useRef(false)
  const mountedRef = useRef(true)

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
    }
  }, [])

  const loadStatus = useCallback(async (isBackground = false) => {
    if (isBackground && document.hidden) return
    if (statusInFlightRef.current) return
    statusInFlightRef.current = true
    try {
      const data = await apiGet<MultiWanStatus>('multiwan/status')
      if (mountedRef.current) setMw(data)
    } catch {
      // Игнорируем временный сбой опроса
    } finally {
      statusInFlightRef.current = false
    }
  }, [])

  const loadAutoTune = useCallback(async (isBackground = false) => {
    if (isBackground && document.hidden) return
    if (autoTuneInFlightRef.current) return
    autoTuneInFlightRef.current = true
    try {
      const data = await apiGet<AutoTuneStatus>('multiwan/autotune/status')
      if (mountedRef.current) setAutoTune(data)
    } catch {
      // Игнорируем временный сбой опроса
    } finally {
      autoTuneInFlightRef.current = false
    }
  }, [])

  useEffect(() => {
    void loadStatus(false)
    void loadAutoTune(false)
    const timer = window.setInterval(() => void loadStatus(true), 4000)
    return () => window.clearInterval(timer)
  }, [loadStatus, loadAutoTune])

  useEffect(() => {
    if (!autoTune?.running) return
    const timer = window.setInterval(() => {
      void loadAutoTune(true)
    }, 1000)
    return () => window.clearInterval(timer)
  }, [autoTune?.running, loadAutoTune])

  const startAutoTune = async () => {
    setAutoTuneBusy(true)
    try {
      const st = await apiPost<AutoTuneStatus>('multiwan/autotune/start', {
        auto_apply: autoApply,
        allow_create_vk_links: allowCreateVkLinks,
        test_direct: true,
        test_vkturn: true,
        duration_secs: 8,
      })
      setAutoTune(st)
      notify('Авто-разгон Multi-WAN запущен')
    } catch (err) {
      notify(err instanceof Error ? err.message : 'Не удалось запустить авто-разгон', true)
    } finally {
      setAutoTuneBusy(false)
    }
  }

  const cancelAutoTune = async () => {
    setAutoTuneBusy(true)
    try {
      const st = await apiPost<AutoTuneStatus>('multiwan/autotune/cancel', {})
      setAutoTune(st)
      notify('Остановка теста… настройки будут откачены')
    } catch (err) {
      notify(err instanceof Error ? err.message : 'Ошибка остановки теста', true)
    } finally {
      setAutoTuneBusy(false)
    }
  }

  const applyAutoTune = async () => {
    setAutoTuneBusy(true)
    try {
      const st = await apiPost<AutoTuneStatus>('multiwan/autotune/apply', {})
      setAutoTune(st)
      await loadStatus()
      notify('Оптимальные настройки Multi-WAN применены')
    } catch (err) {
      notify(err instanceof Error ? err.message : 'Ошибка применения оптимума', true)
    } finally {
      setAutoTuneBusy(false)
    }
  }

  const saveConfig = async (payload: {
    enabled?: boolean
    mode?: MultiWanWeightMode
    single_ip_subscriptions?: boolean
    channels?: MultiWanChannelConfig[]
  }) => {
    setBusy(true)
    try {
      const updated = await apiPost<MultiWanStatus>('multiwan/config', payload)
      setMw(updated)
      notify('Настройки Multi-WAN применены')
    } catch (err) {
      notify(err instanceof Error ? err.message : 'Ошибка сохранения Multi-WAN', true)
    } finally {
      setBusy(false)
    }
  }

  const runProbe = async () => {
    setProbing(true)
    try {
      const updated = await apiPost<MultiWanStatus>('multiwan/test-probe', {})
      setMw(updated)
      notify('Проверка каналов Multi-WAN завершена')
    } catch (err) {
      notify(err instanceof Error ? err.message : 'Ошибка проверки каналов', true)
    } finally {
      setProbing(false)
    }
  }

  const updateChannel = (rciId: string, patch: Partial<MultiWanChannelConfig>) => {
    if (!mw) return
    const next: MultiWanChannelConfig[] = mw.channels.map((ch) => ({
      rci_id: ch.rci_id,
      weight: ch.rci_id === rciId && patch.weight !== undefined
        ? patch.weight
        : (weightDrafts[ch.rci_id] ?? ch.manual_weight),
      enabled: ch.rci_id === rciId && patch.enabled !== undefined ? patch.enabled : ch.enabled,
    }))
    void saveConfig({ channels: next })
  }

  const handleWeightSliderChange = (rciId: string, weight: number) => {
    setWeightDrafts((prev) => ({ ...prev, [rciId]: weight }))
    if (weightTimerRef.current !== null) {
      window.clearTimeout(weightTimerRef.current)
    }
    weightTimerRef.current = window.setTimeout(() => {
      weightTimerRef.current = null
      updateChannel(rciId, { weight })
    }, 300)
  }

  const enabled = mw?.enabled ?? false
  const mode = mw?.mode ?? 'auto'
  const singleIp = mw?.single_ip_subscriptions ?? false
  const channels = mw?.channels ?? []

  return (
    <section className="card" data-testid="multiwan-settings-card">
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 12, flexWrap: 'wrap', marginBottom: 12 }}>
        <div>
          <h2 style={{ margin: 0 }}>🌐 Multi-WAN — Суммирование и Хотсвап</h2>
          <div className="muted" style={{ fontSize: 12, marginTop: 4 }}>
            Объединяет скорость нескольких модемов и WISP-каналов для VK-туннеля, Mihomo, Direct и Zapret.
          </div>
        </div>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          <button
            type="button"
            className="btn"
            disabled={probing}
            onClick={runProbe}
            data-testid="multiwan-probe-btn"
          >
            {probing ? '⏳ Проверка…' : '🩺 Проверить каналы'}
          </button>
          <button
            type="button"
            className={enabled ? 'btn btn-primary' : 'btn'}
            disabled={busy}
            onClick={() => void saveConfig({ enabled: !enabled })}
            data-testid="multiwan-toggle-btn"
          >
            {enabled ? '🟢 Включено' : '⚪ Выключено'}
          </button>
        </div>
      </div>

      <div style={{ display: 'flex', gap: 12, flexWrap: 'wrap', alignItems: 'center', marginBottom: 14 }}>
        <div style={{ display: 'flex', gap: 6, alignItems: 'center' }}>
          <span className="muted" style={{ fontSize: 12, display: 'inline-flex', alignItems: 'center', gap: 4 }}>
            Веса каналов:
            <HelpTip text="Автоматически: балансировка по скорости и пингу каналов. Вручную: задайте процентное распределение трафика между WAN-интерфейсами." />
          </span>
          <button
            type="button"
            className={mode === 'auto' ? 'btn btn-primary' : 'btn'}
            disabled={busy}
            onClick={() => void saveConfig({ mode: 'auto' })}
            data-testid="multiwan-mode-auto"
          >
            ⚡ Автоматически
          </button>
          <button
            type="button"
            className={mode === 'manual' ? 'btn btn-primary' : 'btn'}
            disabled={busy}
            onClick={() => void saveConfig({ mode: 'manual' })}
            data-testid="multiwan-mode-manual"
          >
            🎛️ Вручную (%)
          </button>
        </div>

        <div style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
          <ToggleSwitch
            checked={singleIp}
            disabled={busy}
            onChange={(checked) => void saveConfig({ single_ip_subscriptions: checked })}
            label="Защита платных подписок от бана за 2 IP"
            testId="multiwan-single-ip-toggle"
            size="sm"
          />
          <span style={{ fontSize: 13 }}>🛡️ Защита платных подписок от бана за 2 IP</span>
          <HelpTip text="При включении трафик к серверам подписок идёт строго через один основной WAN, чтобы провайдеры не блокировали аккаунт за одновременный вход с двух IP." />
        </div>
      </div>

      {mw?.gateway_collision_warning && (
        <div
          data-testid="multiwan-collision-warning"
          style={{
            background: 'rgba(251, 191, 36, 0.14)',
            border: '1px solid rgba(251, 191, 36, 0.45)',
            color: '#fbbf24',
            borderRadius: 8,
            padding: '8px 12px',
            fontSize: 12.5,
            marginBottom: 12,
          }}
        >
          ⚠️ {mw.gateway_collision_warning}
        </div>
      )}

      {mw?.last_error && (
        <div style={{ color: '#f87171', fontSize: 12, marginBottom: 10 }}>
          Ошибка Multi-WAN: {mw.last_error}
        </div>
      )}

      {channels.length === 0 ? (
        <div className="muted" style={{ fontSize: 13, padding: '10px 0' }}>
          Внешние WAN-каналы не обнаружены. Подключите USB-модем, WISP Wi-Fi или Ethernet WAN.
        </div>
      ) : (
        <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
          {channels.map((ch) => {
            const badge = stateBadge(ch.state, ch.flapping, ch.probe_reason)
            return (
              <div
                key={ch.rci_id}
                data-testid={`multiwan-channel-${ch.linux_iface}`}
                style={{
                  border: '1px solid var(--border)',
                  borderRadius: 10,
                  padding: '10px 12px',
                  display: 'flex',
                  flexDirection: 'column',
                  gap: 8,
                  background: 'var(--bg-elevated, rgba(255,255,255,0.02))',
                }}
              >
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 8 }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
                    <ToggleSwitch
                      checked={ch.enabled}
                      disabled={busy}
                      onChange={(checked) => updateChannel(ch.rci_id, { enabled: checked })}
                      title="Участвует в Multi-WAN"
                      size="sm"
                    />
                    <span style={{ fontWeight: 600 }}>
                      {KIND_ICON[ch.kind] ?? '🌐'} {ch.name}
                    </span>
                    <span className="muted" style={{ fontSize: 12 }}>
                      {KIND_LABEL[ch.kind] ?? ch.kind} · {ch.linux_iface} · {ch.ipv4}
                    </span>
                  </div>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexShrink: 0, flexWrap: 'wrap' }}>
                    <span
                      className="badge"
                      data-testid={`multiwan-state-badge-${ch.linux_iface}`}
                      style={{ color: badge.color, background: badge.bg, borderColor: 'transparent', whiteSpace: 'nowrap' }}
                    >
                      {badge.text}
                    </span>
                    {ch.vk_excluded && ch.state === 'online' && (
                      <span
                        className="badge"
                        data-testid={`multiwan-vk-excluded-${ch.linux_iface}`}
                        style={{
                          color: '#fbbf24',
                          background: 'rgba(251, 191, 36, 0.14)',
                          borderColor: 'rgba(251, 191, 36, 0.35)',
                          whiteSpace: 'nowrap',
                        }}
                      >
                        ⚠️ VK-туннель: 0 потоков (UDP заблокирован)
                      </span>
                    )}
                    <span className="badge" style={{ fontWeight: 600, whiteSpace: 'nowrap' }}>
                      Доля: {ch.effective_weight}%
                    </span>
                  </div>
                </div>

                {(ch.flapping || ch.state === 'quarantine') && (
                  <div
                    data-testid={`multiwan-flapping-warning-${ch.linux_iface}`}
                    style={{
                      background: 'rgba(251, 191, 36, 0.12)',
                      border: '1px solid rgba(251, 191, 36, 0.35)',
                      color: '#fbbf24',
                      borderRadius: 6,
                      padding: '6px 10px',
                      fontSize: 12,
                    }}
                  >
                    ⚠️ Канал часто обрывается — проверьте питание USB-хаба или уровень сигнала
                  </div>
                )}

                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 12, fontSize: 12 }}>
                  <span className="muted">
                    ↓ {ch.rx_mbps.toFixed(2)} Мбит/с · ↑ {ch.tx_mbps.toFixed(2)} Мбит/с
                    {ch.rtt_ms != null ? ` · RTT ${ch.rtt_ms} мс` : ''}
                    {ch.loss_pct > 0 ? ` · Потери ${ch.loss_pct}%` : ''}
                    {enabled && ch.vk_streams != null && !ch.vk_excluded ? ` · VK: ${ch.vk_streams} пот.` : ''}
                  </span>

                  {mode === 'manual' && (
                    <label style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                      <span className="muted">
                        {(() => {
                          const w = weightDrafts[ch.rci_id] ?? ch.manual_weight
                          return `Вес: ${w === 0 ? 'Резерв (0%)' : `${w}%`}`
                        })()}
                      </span>
                      <input
                        type="range"
                        min={0}
                        max={100}
                        step={5}
                        value={weightDrafts[ch.rci_id] ?? ch.manual_weight}
                        disabled={busy}
                        onChange={(e) => handleWeightSliderChange(ch.rci_id, Number(e.target.value))}
                        data-testid={`multiwan-weight-${ch.linux_iface}`}
                      />
                    </label>
                  )}
                </div>
              </div>
            )
          })}
        </div>
      )}

      <div
        data-testid="multiwan-autotune-panel"
        style={{
          marginTop: 14,
          padding: 12,
          borderRadius: 10,
          border: '1px solid var(--border-color, rgba(255,255,255,0.1))',
          background: 'rgba(139, 92, 246, 0.06)',
          display: 'flex',
          flexDirection: 'column',
          gap: 10,
        }}
      >
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 10, flexWrap: 'wrap' }}>
          <div>
            <div style={{ fontWeight: 600, fontSize: 13 }}>
              🚀 Авто-разгон и тест максимума скорости
            </div>
            <div className="muted" style={{ fontSize: 12, marginTop: 2 }}>
              Замеряет каждый модем, подбирает веса и наращивает ссылки/потоки VK-туннеля пока есть запас CPU.
            </div>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexShrink: 0 }}>
            {autoTune?.running ? (
              <button
                type="button"
                className="btn btn-sm"
                data-testid="multiwan-autotune-cancel-btn"
                disabled={autoTuneBusy}
                onClick={cancelAutoTune}
                style={{ background: 'rgba(248, 113, 113, 0.2)', color: '#f87171', borderColor: 'rgba(248, 113, 113, 0.45)', whiteSpace: 'nowrap' }}
              >
                ⏹ Остановить
              </button>
            ) : (
              <button
                type="button"
                className="btn btn-primary btn-sm"
                data-testid="multiwan-autotune-start-btn"
                disabled={autoTuneBusy || channels.length === 0}
                onClick={startAutoTune}
                style={{ whiteSpace: 'nowrap' }}
              >
                🚀 Выжать максимум
              </button>
            )}
          </div>
        </div>

        <div style={{ display: 'flex', gap: 14, flexWrap: 'wrap', fontSize: 12 }}>
          <label style={{ display: 'flex', alignItems: 'center', gap: 6, cursor: 'pointer' }}>
            <input
              type="checkbox"
              checked={autoApply}
              disabled={autoTune?.running}
              onChange={(e) => setAutoApply(e.target.checked)}
              data-testid="multiwan-autotune-autoapply"
            />
            <span>Применять лучший профиль автоматически</span>
          </label>
          <label style={{ display: 'flex', alignItems: 'center', gap: 6, cursor: 'pointer' }}>
            <input
              type="checkbox"
              checked={allowCreateVkLinks}
              disabled={autoTune?.running}
              onChange={(e) => setAllowCreateVkLinks(e.target.checked)}
              data-testid="multiwan-autotune-vklinks"
            />
            <span>Добавлять ссылки звонков VK при запасе CPU (до 6 шт)</span>
          </label>
        </div>

        {autoTune && (autoTune.running || autoTune.stage !== 'idle') && (
          <div data-testid="multiwan-autotune-progress" style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 8, fontSize: 12 }}>
              <span style={{ fontWeight: 500 }}>
                {autoTune.running ? '⏳ ' : autoTune.stage === 'done' ? '✅ ' : autoTune.stage === 'cancelled' ? '⏹ ' : '⚠️ '}
                {autoTune.current_step_label || 'Выполняется тест…'}
              </span>
              <span className="muted" style={{ whiteSpace: 'nowrap', fontVariantNumeric: 'tabular-nums' }}>
                {autoTune.progress_pct}% · ⏱ {autoTune.elapsed_secs} с
              </span>
            </div>

            <div
              role="progressbar"
              aria-valuenow={autoTune.progress_pct}
              aria-valuemin={0}
              aria-valuemax={100}
              style={{
                width: '100%',
                height: 8,
                borderRadius: 999,
                background: 'rgba(255,255,255,0.1)',
                overflow: 'hidden',
              }}
            >
              <div
                style={{
                  width: `${Math.max(autoTune.running ? 4 : 0, Math.min(100, autoTune.progress_pct))}%`,
                  height: '100%',
                  borderRadius: 999,
                  background:
                    autoTune.stage === 'error'
                      ? '#f87171'
                      : autoTune.stage === 'done'
                        ? '#34d399'
                        : 'linear-gradient(90deg, #8b5cf6, #38bdf8)',
                  transition: 'width 0.35s ease',
                }}
              />
            </div>

            {autoTune.error && (
              <div style={{ fontSize: 12, color: '#f87171' }}>
                ❌ {autoTune.error}
              </div>
            )}

            {(autoTune.per_wan?.length ?? 0) > 0 && (
              <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                {(autoTune.per_wan || []).map((w) => (
                  <div
                    key={w.rci_id}
                    style={{
                      padding: '6px 10px',
                      borderRadius: 8,
                      background: 'rgba(255,255,255,0.04)',
                      border: '1px solid rgba(255,255,255,0.08)',
                      fontSize: 12,
                    }}
                  >
                    <strong>{w.name}</strong> ({w.linux_iface}):{' '}
                    <span style={{ color: '#38bdf8', fontWeight: 600 }}>{w.max_mbps.toFixed(1)} Мбит/с</span>
                    {w.recommended_weight > 0 ? ` · вес ${w.recommended_weight}%` : ''}
                  </div>
                ))}
                {autoTune.direct_result && (
                  <div
                    style={{
                      padding: '6px 10px',
                      borderRadius: 8,
                      background: 'rgba(52, 211, 153, 0.1)',
                      border: '1px solid rgba(52, 211, 153, 0.3)',
                      fontSize: 12,
                    }}
                  >
                    <strong>Direct сумма:</strong>{' '}
                    <span style={{ color: '#34d399', fontWeight: 600 }}>
                      {autoTune.direct_result.total_mbps.toFixed(1)} Мбит/с
                    </span>{' '}
                    ({autoTune.direct_result.efficiency_pct.toFixed(0)}%, CPU {autoTune.direct_result.cpu_max_core_pct.toFixed(0)}%)
                  </div>
                )}
              </div>
            )}

            {(autoTune.vk_steps?.length ?? 0) > 0 && (
              <div style={{ overflowX: 'auto' }}>
                <table style={{ width: '100%', borderCollapse: 'collapse', fontSize: 12 }}>
                  <thead>
                    <tr className="muted" style={{ textAlign: 'left', borderBottom: '1px solid rgba(255,255,255,0.08)' }}>
                      <th style={{ padding: '4px 6px' }}>Ступень VK</th>
                      <th style={{ padding: '4px 6px' }}>csq0</th>
                      <th style={{ padding: '4px 6px' }}>WAN сумма</th>
                      <th style={{ padding: '4px 6px' }}>CPU max</th>
                    </tr>
                  </thead>
                  <tbody>
                    {autoTune.vk_steps.map((s, idx) => (
                      <tr
                        key={`${s.label}-${idx}`}
                        style={{
                          background: s.is_best ? 'rgba(52, 211, 153, 0.12)' : 'transparent',
                          fontWeight: s.is_best ? 600 : 400,
                        }}
                      >
                        <td style={{ padding: '4px 6px', whiteSpace: 'nowrap' }}>
                          {s.is_best ? '🏆 ' : ''}{s.label}
                        </td>
                        <td style={{ padding: '4px 6px', whiteSpace: 'nowrap', color: s.is_best ? '#34d399' : undefined }}>
                          {s.csq0_mbps.toFixed(1)} Мбит/с
                        </td>
                        <td style={{ padding: '4px 6px', whiteSpace: 'nowrap' }}>
                          {s.wan_sum_mbps.toFixed(1)} Мбит/с
                        </td>
                        <td style={{ padding: '4px 6px', whiteSpace: 'nowrap' }}>
                          {s.cpu_max_core_pct.toFixed(0)}%
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}

            {autoTune.recommendation && !autoTune.running && (
              <div
                style={{
                  display: 'flex',
                  justifyContent: 'space-between',
                  alignItems: 'center',
                  gap: 10,
                  flexWrap: 'wrap',
                  padding: '8px 10px',
                  borderRadius: 8,
                  background: 'rgba(52, 211, 153, 0.1)',
                  border: '1px solid rgba(52, 211, 153, 0.35)',
                  fontSize: 12,
                }}
              >
                <span>{autoTune.recommendation.summary}</span>
                {autoTune.applied ? (
                  <span className="badge" style={{ color: '#34d399', background: 'rgba(52,211,153,0.16)', borderColor: 'transparent', whiteSpace: 'nowrap' }}>
                    ✅ Оптимум применён
                  </span>
                ) : (
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    data-testid="multiwan-autotune-apply-btn"
                    disabled={autoTuneBusy}
                    onClick={applyAutoTune}
                    style={{ whiteSpace: 'nowrap' }}
                  >
                    ⚡ Применить оптимум
                  </button>
                )}
              </div>
            )}

            {(autoTune.log_lines?.length ?? 0) > 0 && (
              <div
                className="muted"
                style={{
                  fontSize: 11,
                  fontFamily: 'monospace',
                  maxHeight: 84,
                  overflowY: 'auto',
                  padding: '6px 8px',
                  borderRadius: 6,
                  background: 'rgba(0,0,0,0.22)',
                  lineHeight: 1.4,
                }}
              >
                {autoTune.log_lines.slice(-6).map((line, i) => (
                  <div key={i}>{line}</div>
                ))}
              </div>
            )}
          </div>
        )}
      </div>
    </section>
  )
}
