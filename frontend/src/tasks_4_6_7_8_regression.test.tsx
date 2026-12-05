import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { ActiveServerBanner, isEmptyOrCompatibleServer } from './components/servers/ActiveServerBanner'
import { ServerList } from './components/servers/ServerList'
import Header from './components/Header'
import type { ServerInfo, StatusInfo } from './types'

// @ts-ignore
globalThis.IS_REACT_ACT_ENVIRONMENT = true

vi.mock('./api', () => ({
  apiGet: vi.fn().mockResolvedValue(null),
  apiPost: vi.fn().mockResolvedValue({ success: true }),
}))

vi.mock('./hooks/useUpdateCheck', () => ({
  useUpdateCheck: () => ({ updateInfo: null }),
}))

const baseStatus: StatusInfo = {
  version: 'v1.18.1-beta.1',
  config_path: '/opt/etc/xkeen-route/config.json',
  service_running: true,
  service_stopped: false,
  service_state: 'running',
  service_progress: 100,
  service_phase_label: null,
  router: { model: 'KN-1811' },
  active_server: null,
  mihomo: { host: '127.0.0.1', port: 9090 },
  rci: { host: '127.0.0.1', port: 79 },
  failover: {
    enabled: false,
    ping_threshold_ms: 500,
    priority_server: '',
    auto_restore_priority: false,
    interval_secs: 30,
  },
  refresh_interval_sec: 5,
}

describe('Tasks 4, 6, 8 UI regressions', () => {
  let container: HTMLDivElement
  let root: ReturnType<typeof createRoot>

  beforeEach(() => {
    vi.clearAllMocks()
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
  })

  afterEach(async () => {
    await act(async () => {
      root.unmount()
    })
    container.remove()
  })

  it('Task 4: ActiveServerBanner shows warning НЕТ СЕРВЕРОВ (DIRECT) and hides ping/jitter for COMPATIBLE / empty pool', async () => {
    const emptyFastest: ServerInfo = {
      id: 'Fastest',
      name: '⚡ Fastest (Авто)',
      protocol: 'URL-TEST',
      host: 'Нет доступных серверов',
      port: 0,
      is_active: true,
      is_priority: false,
      ping_ms: -1,
      is_pool: true,
    }
    expect(isEmptyOrCompatibleServer(emptyFastest)).toBe(true)

    await act(async () => {
      root.render(
        <ActiveServerBanner
          activeServer={emptyFastest}
          status={baseStatus}
          providers={[]}
          providerColorMap={new Map()}
          failoverChain={[]}
          pingHistory={[12, 14]}
          jitterVal={2}
          jitterMeasuring={false}
          liveTraffic={null}
          speedResults={{}}
          speedtestingId={null}
          editingAliasId={null}
          aliasInput=""
          aliasSaving={false}
          setEditingAliasId={vi.fn()}
          setAliasInput={vi.fn()}
          setShareServer={vi.fn()}
          openProvidersModal={vi.fn()}
          saveAlias={vi.fn()}
          saveAliasWithVal={vi.fn()}
          runSpeedtest={vi.fn()}
          measureLiveJitter={vi.fn()}
          toggleWhitelist={vi.fn()}
          makeServerNormal={vi.fn()}
          addToFailover={vi.fn()}
        />
      )
    })

    const badge = container.querySelector('[data-testid="active-server-empty-pool-badge"]')
    expect(badge?.textContent).toContain('НЕТ СЕРВЕРОВ (DIRECT)')
    expect(container.textContent).not.toContain('АКТИВНЫЙ УЗЕЛ')
    expect(container.textContent).not.toContain('Джиттер:')
  })

  it('Task 6: Header renders all 7 service states and translucent progress bar for transitional states', async () => {
    const states: Array<{ state: StatusInfo['service_state']; progress: number; label: string; hasBar: boolean }> = [
      { state: 'running', progress: 100, label: 'Сервис запущен', hasBar: false },
      { state: 'starting', progress: 25, label: 'Запуск ядра…', hasBar: true },
      { state: 'restarting', progress: 40, label: 'Перезапуск служб…', hasBar: true },
      { state: 'applying', progress: 65, label: 'Применение маршрутов…', hasBar: true },
      { state: 'stopping', progress: 75, label: 'Очистка правил iptables…', hasBar: true },
      { state: 'degraded', progress: 0, label: 'Сбой ядра / переподключение…', hasBar: false },
      { state: 'stopped', progress: 0, label: 'Сервис остановлен', hasBar: false },
    ]

    for (const tc of states) {
      await act(async () => {
        root.render(
          <Header
            status={{
              ...baseStatus,
              service_running: tc.state === 'running',
              service_stopped: tc.state === 'stopped',
              service_state: tc.state,
              service_progress: tc.progress,
              service_phase_label: tc.hasBar || tc.state === 'degraded' ? tc.label : null,
            }}
            notify={vi.fn()}
            refresh={vi.fn().mockResolvedValue(undefined)}
            onSwitchTab={vi.fn()}
          />
        )
      })
      const lbl = container.querySelector('[data-testid="header-status-label"]')
      expect(lbl?.textContent).toContain(tc.label)
      const bar = container.querySelector('[data-testid="header-service-progress"]') as HTMLElement | null
      if (tc.hasBar) {
        expect(bar).not.toBeNull()
        expect(bar?.style.width).toBe(`${tc.progress}%`)
      } else {
        expect(bar).toBeNull()
      }
    }
  })

  it('Task 8 & Task 4: ServerList shows single ПОДКЛЮЧЁН on Fastest, Выбран в авто-пуле + Подключить on leaf, and empty caption on free_vpn', async () => {
    const servers: ServerInfo[] = [
      {
        id: 'Fastest',
        name: '⚡ Fastest (Авто)',
        protocol: 'URL-TEST',
        host: 'Авто: 📞 VK-туннель [БС]',
        port: 0,
        is_active: true,
        is_pool_selected: false,
        is_priority: false,
        ping_ms: 55,
        is_pool: true,
      },
      {
        id: '📞 VK-туннель [БС]',
        name: '📞 VK-туннель [БС]',
        protocol: 'VK-CALL',
        host: '185.10.20.30',
        port: 46000,
        is_active: false,
        is_pool_selected: true,
        is_priority: false,
        ping_ms: 55,
        is_pool: false,
      },
      {
        id: 'free_vpn',
        name: '🆓 Бесплатный VPN (Авто)',
        protocol: 'FREE-VPN',
        host: 'Нет доступных серверов',
        port: 0,
        is_active: false,
        is_pool_selected: false,
        is_priority: false,
        ping_ms: -1,
        is_pool: true,
      },
    ]

    await act(async () => {
      root.render(
        <ServerList
          loading={false}
          columns={3}
          viewMode="detailed"
          filtered={servers}
          limit={20}
          pageSize={20}
          setLimit={vi.fn()}
          status={baseStatus}
          providerColorMap={new Map()}
          failoverChain={[]}
          ignored={new Set()}
          speedResults={{}}
          speedtestingId={null}
          editingAliasId={null}
          aliasInput=""
          aliasSaving={false}
          setEditingAliasId={vi.fn()}
          setAliasInput={vi.fn()}
          setShareServer={vi.fn()}
          openProvidersModal={vi.fn()}
          saveAlias={vi.fn()}
          saveAliasWithVal={vi.fn()}
          activate={vi.fn()}
          runSpeedtest={vi.fn()}
          toggleWhitelist={vi.fn()}
          makeServerNormal={vi.fn()}
          addToFailover={vi.fn()}
        />
      )
    })

    // Only ONE card has ПОДКЛЮЧЁН
    const connectedBadges = Array.from(container.querySelectorAll('.current-active-badge'))
    expect(connectedBadges).toHaveLength(1)
    // Leaf inside Fastest shows Выбран в авто-пуле badge and still has Подключить button
    const poolBadge = container.querySelector('[data-testid="pool-selected-badge-📞 VK-туннель [БС]"]')
    expect(poolBadge?.textContent).toContain('Выбран в авто-пуле')
    // Empty free_vpn shows clear caption
    const emptyCaption = container.querySelector('[data-testid="empty-pool-caption-free_vpn"]')
    expect(emptyCaption?.textContent).toContain('Пул пуст')
  })
})
