import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import Dashboard from './Dashboard'
import * as api from '../api'
import type { StatusInfo } from '../types'
import { makeStatusInfo } from '../test/fixtures'

const baseStatus: StatusInfo = makeStatusInfo()

describe('Dashboard Component — Failover Card 10-Point Audit & Tier Modernization', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null
  const notifyMock = vi.fn()
  const refreshMock = vi.fn().mockResolvedValue(undefined)

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.restoreAllMocks()
    notifyMock.mockClear()
    refreshMock.mockClear()

    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'failover/events') return { events: [] }
      if (path === 'devices') return { devices: [] }
      if (path === '/adguard/status') return { running: false, protection_enabled: false }
      return {}
    })
  })

  afterEach(() => {
    if (root && container) {
      act(() => {
        root!.unmount()
      })
      container.remove()
    }
  })

  it('renders Active Server Tier 1 (VPS) badge and eradicates duplicate status text', async () => {
    await act(async () => {
      root!.render(<Dashboard status={baseStatus} notify={notifyMock} refresh={refreshMock} />)
    })

    const badge = container?.querySelector('[data-testid="failover-tier-badge"]')
    expect(badge).toBeTruthy()
    expect(badge?.textContent).toContain('Tier 1 (VPS)')

    // Duplicate text badge "🟢 включён" / "⚪ выключен" must NOT be in the card header
    const cardHeader = container?.querySelector('.card h2')?.parentElement
    expect(cardHeader?.textContent).not.toContain('🟢 включён')
    expect(cardHeader?.textContent).not.toContain('⚪ выключен')
  })

  it('renders Active Server Tier 2 (БС) badge with warning styling when on backup node', async () => {
    const tier2Status: StatusInfo = {
      ...baseStatus,
      failover: {
        ...baseStatus.failover,
        active_tier: 2,
        whitelist_episode_bytes: 14500000,
      },
    }

    await act(async () => {
      root!.render(<Dashboard status={tier2Status} notify={notifyMock} refresh={refreshMock} />)
    })

    const badge = container?.querySelector('[data-testid="failover-tier-badge"]')
    expect(badge).toBeTruthy()
    expect(badge?.textContent).toContain('Tier 2 (БС)')

    // Check honest Whitelist episode traffic row
    const wlTraffic = container?.querySelector('[data-testid="dashboard-whitelist-traffic"]')
    expect(wlTraffic).toBeTruthy()
    expect(wlTraffic?.textContent).toContain('13.8 МБ за сессию')
  })

  it('toggles Smart Failover switch and dispatches apiPut to settings', async () => {
    const putSpy = vi.spyOn(api, 'apiPut').mockResolvedValue({ success: true })

    await act(async () => {
      root!.render(<Dashboard status={baseStatus} notify={notifyMock} refresh={refreshMock} />)
    })

    const toggle = container?.querySelector('[data-testid="dashboard-smart-failover-toggle"]') as HTMLButtonElement
    expect(toggle).toBeTruthy()
    expect(toggle.getAttribute('role')).toBe('switch')
    expect(toggle.getAttribute('aria-checked')).toBe('true')

    await act(async () => {
      toggle.click()
    })

    expect(putSpy).toHaveBeenCalledWith('settings', {
      failover: { smart_failover_enabled: false },
    })
  })

  it('eradicates generic reserves counter and fake (10 мин) zombie counter', async () => {
    const zombieStatus: StatusInfo = {
      ...baseStatus,
      failover: {
        ...baseStatus.failover,
        zombie_servers: ['srv_zombie_1', 'srv_zombie_2'],
      },
    }

    await act(async () => {
      root!.render(<Dashboard status={zombieStatus} notify={notifyMock} refresh={refreshMock} />)
    })

    const text = container?.textContent || ''

    // 1. Generic counter row "Резервы: X сервер(ов)" must be absent
    expect(text).not.toContain('сервер(ов)')

    // 2. Fake "(10 мин)" must be completely absent from zombie counter
    expect(text).not.toContain('(10 мин)')

    // 3. Clean zombie badge present (without emoji)
    const zombieCount = container?.querySelector('[data-testid="dashboard-zombie-count"]')
    expect(zombieCount).toBeTruthy()
    expect(zombieCount?.textContent).toContain('2 в карантине')
    expect(zombieCount?.textContent).not.toContain('🧟')
  })

  it('does not render Whitelist episode traffic row when on Tier 1 with 0 bytes', async () => {
    await act(async () => {
      root!.render(<Dashboard status={baseStatus} notify={notifyMock} refresh={refreshMock} />)
    })

    const wlTraffic = container?.querySelector('[data-testid="dashboard-whitelist-traffic"]')
    expect(wlTraffic).toBeNull()
  })

  it('renders Whitelist Detector widget with honest cards, 1-click toggle, manual check and classifier modal', async () => {
    const detectorStatus: StatusInfo = {
      ...baseStatus,
      failover: {
        ...baseStatus.failover,
        whitelist_detector: {
          enabled: true,
          monitored_provider: 'Geodema',
          target_bs_provider: 'BS-Special',
          threshold_mode: 'percent',
          trigger_offline_percent: 80,
          trigger_offline_count: 75,
          max_acceptable_ping_ms: 450,
          exit_offline_percent: 45,
          exit_offline_count: 48,
          check_interval_mins: 10,
          auto_restore_vps: true,
          exclude_ru_nodes: false,
        },
        whitelist_detector_status: {
          state: 'Normal',
          monitored_provider: 'Geodema',
          total_nodes: 50,
          offline_nodes: 5,
          online_nodes: 45,
          offline_percent: 10,
          last_checked: '2026-11-01 23:00',
          last_event: null,
          check_interval_mins: 10,
        },
      },
    }

    const checkSpy = vi.spyOn(api, 'runWhitelistDetectorCheck').mockResolvedValue({
      message: 'Детектор БС: статус Normal, оффлайн 10% (5/50 узлов)',
    })

    await act(async () => {
      root!.render(<Dashboard status={detectorStatus} notify={notifyMock} refresh={refreshMock} />)
    })

    // 1. Widget is rendered
    const widget = container?.querySelector('[data-testid="dashboard-whitelist-detector-widget"]')
    expect(widget).toBeTruthy()

    // 2. Toggle switch in header
    const toggleBtn = container?.querySelector('[data-testid="detector-toggle-btn"]') as HTMLButtonElement
    expect(toggleBtn).toBeTruthy()
    expect(toggleBtn.getAttribute('role')).toBe('switch')
    expect(toggleBtn.getAttribute('aria-checked')).toBe('true')

    // 3. Honest interval card shows minutes (10 мин), not 15s
    const intervalCard = container?.querySelector('[data-testid="card-detector-interval"]')
    expect(intervalCard?.textContent).toContain('10 мин')
    expect(intervalCard?.textContent).not.toContain('15 сек')

    // 4. Foreign health card shows nodes and percent
    const healthCard = container?.querySelector('[data-testid="card-foreign-servers-health"]')
    expect(healthCard?.textContent).toContain('45 из 50 онлайн (10% оффлайн')

    // 4b. When monitored_total_nodes > total_nodes, verifies slice format
    const detectorWithSlice: StatusInfo = {
      ...detectorStatus,
      failover: {
        ...detectorStatus.failover,
        whitelist_detector_status: {
          ...detectorStatus.failover.whitelist_detector_status!,
          total_nodes: 24,
          monitored_total_nodes: 95,
          online_nodes: 22,
          offline_percent: 8,
        },
      },
    }
    await act(async () => {
      root!.render(<Dashboard status={detectorWithSlice} notify={notifyMock} refresh={refreshMock} />)
    })
    const healthCardSlice = container?.querySelector('[data-testid="card-foreign-servers-health"]')
    expect(healthCardSlice?.textContent).toContain('22 из 24 онлайн (срез из 95 узлов, 8% оффлайн)')

    // 5. Check now button triggers runWhitelistDetectorCheck
    const checkBtn = container?.querySelector('[data-testid="detector-check-now-btn"]') as HTMLButtonElement
    expect(checkBtn).toBeTruthy()
    await act(async () => {
      checkBtn.click()
    })
    expect(checkSpy).toHaveBeenCalled()

    // 6. Open Classifier modal
    const classifyBtn = container?.querySelector('[data-testid="detector-classify-modal-btn"]') as HTMLButtonElement
    expect(classifyBtn).toBeTruthy()
    await act(async () => {
      classifyBtn.click()
    })
    const modal = container?.querySelector('[data-testid="detector-classifier-modal"]')
    expect(modal).toBeTruthy()
    expect(modal?.textContent).toContain('Автоопределение серверов и подписок БС')
  })

  it('does not flip AdGuard toggle state and notifies error when /adguard/protection rejects', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'failover/events') return { events: [] }
      if (path === 'devices') return { devices: [] }
      if (path === '/adguard/status') return { running: true, protection_enabled: false }
      return {}
    })
    const postSpy = vi.spyOn(api, 'apiPost').mockRejectedValue(new Error('iptables failed'))

    await act(async () => {
      root!.render(
        <Dashboard status={{ ...baseStatus, adblock_enabled: false }} notify={notifyMock} refresh={refreshMock} />,
      )
    })

    const aghBtn = container?.querySelector('[data-testid="dashboard-adguard-btn"]') as HTMLButtonElement
    expect(aghBtn).toBeTruthy()
    expect(aghBtn.getAttribute('role')).toBe('switch')
    expect(aghBtn.getAttribute('aria-checked')).toBe('false')

    await act(async () => {
      aghBtn.click()
    })

    expect(postSpy).toHaveBeenCalledWith('adblock/toggle', { enabled: true })
    expect(notifyMock).toHaveBeenCalledWith('Ошибка переключения AdGuard: iptables failed', true)
    expect(aghBtn.getAttribute('aria-checked')).toBe('false')
  })

  it('shows monitoring-paused banner in Failover events log when failover.enabled is false (never green active banner)', async () => {
    const disabledFailoverStatus: StatusInfo = {
      ...baseStatus,
      failover: {
        ...baseStatus.failover,
        enabled: false,
      },
    }

    await act(async () => {
      root!.render(<Dashboard status={disabledFailoverStatus} notify={notifyMock} refresh={refreshMock} />)
    })

    const banner = container?.querySelector('[data-testid="failover-events-empty-banner"]')
    expect(banner).toBeTruthy()
    expect(banner?.className).toContain('paused')
    expect(banner?.textContent).toContain('Автоматический мониторинг выключен')
    expect(banner?.textContent).not.toContain('Автоматический мониторинг активен')
  })

  it('renders CTA buttons in empty active server card and omits RCI from top info strip', async () => {
    const switchTabMock = vi.fn()
    const emptyServerStatus: StatusInfo = {
      ...baseStatus,
      active_server: null,
      rci: { host: '127.0.0.1', port: 79 },
    }

    await act(async () => {
      root!.render(
        <Dashboard status={emptyServerStatus} notify={notifyMock} refresh={refreshMock} onSwitchTab={switchTabMock} />
      )
    })

    const emptyCard = container?.querySelector('[data-testid="dashboard-empty-server"]')
    expect(emptyCard).toBeTruthy()
    expect(emptyCard?.textContent).toContain('Выбрать сервер')

    const strip = container?.querySelector('.dash-info-strip')
    expect(strip?.textContent).not.toContain('RCI 127.0.0.1:79')
  })

  it('records only genuine ping samples in history without fabricating 12 fake points (Zero Fake Metrics)', async () => {
    localStorage.clear()
    sessionStorage.clear()

    const freshStatus: StatusInfo = {
      ...baseStatus,
      active_server: {
        ...baseStatus.active_server,
        id: 'srv_honest_ping',
        name: 'Honest Ping Node',
        ping_ms: 42,
      },
    }

    await act(async () => {
      root!.render(<Dashboard status={freshStatus} notify={notifyMock} refresh={refreshMock} />)
    })

    const raw = localStorage.getItem('xr_dash_pings_srv_honest_ping')
    expect(raw).not.toBeNull()
    const parsed = JSON.parse(raw!) as Array<{ ms: number; ok: boolean }>
    expect(parsed).toEqual([{ ms: 42, ok: true }])
    expect(parsed.length).toBe(1)

    // Второй реальный замер добавляется честно
    const secondStatus: StatusInfo = {
      ...freshStatus,
      active_server: {
        ...freshStatus.active_server!,
        ping_ms: 55,
      },
    }
    await act(async () => {
      root!.render(<Dashboard status={secondStatus} notify={notifyMock} refresh={refreshMock} />)
    })

    const parsedAfter = JSON.parse(localStorage.getItem('xr_dash_pings_srv_honest_ping')!) as Array<{ ms: number; ok: boolean }>
    expect(parsedAfter).toEqual([
      { ms: 42, ok: true },
      { ms: 55, ok: true },
    ])
  })

  it('keeps smart failover toggle disabled until refresh resolves to prevent rapid-click stale race', async () => {
    let resolvePut!: (v: unknown) => void
    let resolveRefresh!: () => void
    const putSpy = vi.spyOn(api, 'apiPut').mockImplementation(
      () => new Promise((resolve) => { resolvePut = resolve }),
    )
    const pendingRefresh = vi.fn(
      () => new Promise<void>((resolve) => { resolveRefresh = resolve }),
    )

    await act(async () => {
      root!.render(<Dashboard status={baseStatus} notify={notifyMock} refresh={pendingRefresh} />)
    })

    const toggle = container?.querySelector('[data-testid="dashboard-smart-failover-toggle"]') as HTMLButtonElement
    expect(toggle.disabled).toBe(false)

    // Первый клик запускает apiPut; повторный быстрый клик не должен отправлять второй запрос
    await act(async () => {
      toggle.click()
      toggle.click()
    })
    expect(putSpy).toHaveBeenCalledTimes(1)
    expect(toggle.disabled).toBe(true)

    await act(async () => {
      resolvePut({ success: true })
      await Promise.resolve()
      await Promise.resolve()
    })

    // Пока refresh() не завершился, переключатель остаётся заблокированным
    expect(pendingRefresh).toHaveBeenCalledTimes(1)
    expect(toggle.disabled).toBe(true)

    await act(async () => {
      resolveRefresh()
      await Promise.resolve()
    })
    expect(toggle.disabled).toBe(false)
  })

  it('does not show false-green AdGuard active state when /adguard/diagnostics fails', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'failover/events') return { events: [] }
      if (path === 'devices') return { devices: [] }
      if (path === '/adguard/status') return { running: true, protection_enabled: true }
      if (path === '/adguard/diagnostics') return Promise.reject(new Error('504 Gateway Timeout'))
      return {}
    })

    await act(async () => {
      root!.render(<Dashboard status={{ ...baseStatus, adblock_enabled: true }} notify={notifyMock} refresh={refreshMock} />)
    })

    const aghBtn = container?.querySelector('[data-testid="dashboard-adguard-btn"]') as HTMLButtonElement
    expect(aghBtn).toBeTruthy()
    expect(aghBtn.getAttribute('aria-checked')).toBe('false')
  })

  it('aborts in-flight dashboard polling AbortSignals on unmount', async () => {
    const signals: AbortSignal[] = []
    vi.spyOn(api, 'apiGet').mockImplementation((_path: string, signal?: AbortSignal) => {
      if (signal) signals.push(signal)
      return new Promise(() => {})
    })

    await act(async () => {
      root!.render(<Dashboard status={baseStatus} notify={notifyMock} refresh={refreshMock} />)
    })

    expect(signals.length).toBeGreaterThan(0)
    expect(signals.every((s) => !s.aborted)).toBe(true)

    await act(async () => {
      root!.unmount()
    })
    root = null
    expect(signals.every((s) => s.aborted)).toBe(true)
  })
})
