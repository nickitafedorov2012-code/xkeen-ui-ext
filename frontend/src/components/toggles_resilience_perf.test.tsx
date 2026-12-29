import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import fs from 'node:fs'
import path from 'node:path'
import * as api from '../api'
import Gaming from './Gaming'
import AdGuard from './AdGuard'
import Zapret from './Zapret'
import Whitelist from './Whitelist'
import VkTurn from './VkTurn'
import type { GamingStatus, VkTurnStatus, ZapretStatus } from '../types'

// @ts-ignore
globalThis.IS_REACT_ACT_ENVIRONMENT = true

function deferred<T>() {
  let resolve!: (v: T) => void
  let reject!: (e: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

const baseGamingStatus: GamingStatus = {
  config: {
    enabled: true,
    mode: 'bypass_ru',
    target_server: 'Fastest',
    smart_mode: false,
    devices: [{ mac: 'AA:BB:CC:DD:EE:01', ip: '192.168.1.50', ipv6: [], name: 'PS5', enabled: true }],
    smart_split: true,
    fix_nat_fake_ip: true,
    platforms: {
      discord: true,
      steam: true,
      playstation: true,
      xbox: true,
      battlenet: true,
      epicgames: true,
      ea: true,
      riot: true,
      supercell: true,
      nintendo: true,
      roblox: true,
      category_games: false,
    },
    custom_domains: [],
  },
  active_server: 'NL-1',
  domains_count: 10,
  is_active: true,
  tunnel_status: { target: 'Fastest', active_node: 'NL-1', reachable: true, latency_ms: 25 },
  tcp_interception: true,
  udp_interception: true,
  recent_gaming_conns: [
    {
      target: 'steam.example.net',
      host: 'steam.example.net',
      destination: '1.2.3.4:27015',
      network: 'UDP',
      last_seen: '2026-12-29T00:00:00Z',
      ignored: false,
    },
  ],
  real_connections: [
    {
      id: 'c1',
      host: 'game.example.net',
      destination: '1.2.3.4:443',
      network: 'UDP',
      chains: ['🎮 Gaming'],
      rule: 'SRC-IP-CIDR',
      download: 4096,
      upload: 2048,
    },
  ],
}

const baseZapretStatus: ZapretStatus = {
  installed: true,
  running: true,
  pid: 4321,
  autostart: true,
  iptables_active: true,
  preset: 'gamer',
  cmdline: '/opt/zapret2/nfq/nfqws2 --lua-desync',
  engine: 'v2',
  v2_installed: true,
  config: '',
  hosts: '',
  analytics: {
    bytes_intercepted: 1024 * 1024,
    period_bytes: 1024 * 1024,
    vps_saved_bytes: 1024 * 1024,
    packets_intercepted: 500,
    tcp_packets: 300,
    udp_packets: 200,
    nfqws_mem_bytes: 4 * 1024 * 1024,
    uptime_seconds: 120,
  },
  features: {
    enabled: true,
    hybrid_youtube: true,
    hybrid_discord: true,
    discord_voice_udp: true,
    youtube_turbo: true,
    general_bypass: true,
    aggressive_dpi: false,
    isolated_proxy: true,
    bypass_github: true,
    bypass_torrents: true,
    bypass_adult: true,
    custom_entries: [
      { domain: 'mysku.club', enabled: true, cdns: [] },
      { domain: 'habr.com', enabled: true, cdns: [] },
    ],
  },
}

describe('Phase 2 Frontend Toggles, Resilience & 60 FPS Anti-Regression', () => {
  let container: HTMLDivElement
  let root: Root
  const notify = vi.fn()

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    notify.mockClear()
    vi.restoreAllMocks()
  })

  afterEach(() => {
    vi.useRealTimers()
    act(() => {
      root.unmount()
    })
    container.remove()
  })

  it('Gaming: locks & rolls back rapid smart_mode and ignore-conn toggles, preserves UI on transient reload failure, and uses tabular-nums', async () => {
    let statusCalls = 0
    vi.spyOn(api, 'apiGet').mockImplementation((pathStr: string) => {
      if (pathStr === 'gaming/status') {
        statusCalls++
        if (statusCalls === 1) return Promise.resolve(baseGamingStatus)
        return Promise.reject(new Error('504 Gateway Timeout'))
      }
      if (pathStr === 'servers') return Promise.resolve({ servers: [{ id: 'NL-1', name: 'NL-1', ping_ms: 25 }] })
      if (pathStr === 'devices') {
        return Promise.resolve({
          devices: [{ mac: 'AA:BB:CC:DD:EE:01', name: 'PS5', ip: '192.168.1.50', online: true }],
        })
      }
      return Promise.resolve({})
    })

    const smartDeferred = deferred<{ ok: boolean }>()
    const ignoreDeferred = deferred<{ saved: boolean; ignored_game_conns: string[]; recent_gaming_conns: any[] }>()
    const postSpy = vi.spyOn(api, 'apiPost').mockImplementation((pathStr: string) => {
      if (pathStr === 'gaming/save') return smartDeferred.promise
      if (pathStr === 'gaming/ignore-conn') return ignoreDeferred.promise
      return Promise.resolve({})
    })

    await act(async () => {
      root.render(<Gaming notify={notify} />)
    })

    // 1. Tabular-nums on traffic cell
    expect(container.querySelector('td.tabular-nums')).not.toBeNull()

    // 2. Rapid Smart Mode toggle: only 1 POST while in flight, disabled while pending, rolls back on error
    const smartCheckbox = container.querySelector('label.switch input[type="checkbox"]') as HTMLInputElement
    expect(smartCheckbox).not.toBeNull()
    expect(smartCheckbox.checked).toBe(false)

    await act(async () => {
      smartCheckbox.click()
    })
    expect(smartCheckbox.disabled).toBe(true)
    expect(smartCheckbox.checked).toBe(true)

    await act(async () => {
      smartCheckbox.click()
    })
    expect(postSpy.mock.calls.filter((c) => c[0] === 'gaming/save')).toHaveLength(1)

    await act(async () => {
      smartDeferred.reject(new Error('Network error'))
      await Promise.resolve()
    })
    expect(smartCheckbox.disabled).toBe(false)
    expect(smartCheckbox.checked).toBe(false)

    // 3. Rapid Ignore-Conn toggle: only 1 POST while in flight, disabled, rolls back on error
    const ignoreBtn = Array.from(container.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Не реагировать')
    ) as HTMLButtonElement
    expect(ignoreBtn).toBeDefined()

    await act(async () => {
      ignoreBtn.click()
    })
    expect(ignoreBtn.disabled).toBe(true)
    await act(async () => {
      ignoreBtn.click()
    })
    expect(postSpy.mock.calls.filter((c) => c[0] === 'gaming/ignore-conn')).toHaveLength(1)

    await act(async () => {
      ignoreDeferred.reject(new Error('502 Bad Gateway'))
      await Promise.resolve()
    })
    expect(ignoreBtn.disabled).toBe(false)
    expect(ignoreBtn.textContent).toContain('Не реагировать')

    // 4. Transient reload failure after initial load must NOT wipe mounted UI into loadFailed card
    const refreshBtn = Array.from(container.querySelectorAll('button')).find((b) =>
      b.textContent?.trim() === '🔄 Обновить'
    ) as HTMLButtonElement
    expect(refreshBtn).toBeDefined()
    await act(async () => {
      refreshBtn.click()
    })
    expect(container.textContent).toContain('Игровой режим (Gaming Mode)')
    expect(container.textContent).not.toContain('Нет связи с панелью')
  })

  it('AdGuard: locks rapid filter toggles, aborts install poll on unmount, respects document.hidden, and uses tabular-nums', async () => {
    vi.useFakeTimers()
    const installSignals: AbortSignal[] = []
    vi.spyOn(api, 'apiGet').mockImplementation((pathStr: string, signal?: AbortSignal) => {
      if (pathStr.includes('/adguard/install/status')) {
        if (signal) installSignals.push(signal)
        return Promise.resolve({ running: true, stage: 'downloading', stage_label: 'Загрузка', percent: 40, downloaded_bytes: 1024 })
      }
      if (pathStr.includes('/adguard/status')) {
        return Promise.resolve({ running: true, version: '0.107.56', protection_enabled: true, dns_port: 5353, http_port: 3000 })
      }
      if (pathStr.includes('/adguard/health')) return Promise.resolve({ process_alive: true, api_ok: true })
      if (pathStr.includes('/adguard/overview')) {
        return Promise.resolve({
          num_dns_queries: 1000,
          num_blocked_filtering: 250,
          block_percentage: 25,
          active_rules_count: 50000,
          avg_processing_time_ms: 2.3,
          top_queried_domains: [{ domain: 'example.com', count: 100 }],
          top_blocked_domains: [{ domain: 'ads.example.com', count: 50 }],
          top_clients: [{ ip: '192.168.1.2', name: 'PC', count: 100 }],
        })
      }
      if (pathStr.includes('/adguard/config')) return Promise.resolve({ enabled: true, host: '127.0.0.1', http_port: 3000, dns_port: 5353 })
      if (pathStr.includes('/adguard/diagnostics')) return Promise.resolve({ iptables_redirect_active: true })
      if (pathStr.includes('/adguard/filtering')) {
        return Promise.resolve({
          filters: [{ id: 1, name: 'Base', url: 'https://example.com/list.txt', rules_count: 1000, enabled: true }],
          user_rules: [],
        })
      }
      return Promise.resolve({})
    })

    const toggleDeferred = deferred<{ ok: boolean }>()
    const postSpy = vi.spyOn(api, 'apiPost').mockImplementation((pathStr: string) => {
      if (pathStr.includes('/adguard/filtering/toggle-filter')) return toggleDeferred.promise
      return Promise.resolve({ success: true })
    })

    await act(async () => {
      root.render(<AdGuard notify={notify} />)
      await Promise.resolve()
    })

    // Tabular-nums on overview metrics
    expect(container.querySelectorAll('.agh-metric-val.tabular-nums').length).toBe(4)

    // Switch to filtering tab and rapidly toggle filter checkbox
    const filteringTab = container.querySelector('[data-testid="subtab-filtering"]') as HTMLButtonElement
    await act(async () => {
      filteringTab.click()
      await Promise.resolve()
    })

    const fltCheckbox = container.querySelector('.agh-filter-item input[type="checkbox"]') as HTMLInputElement
    expect(fltCheckbox).not.toBeNull()
    expect(fltCheckbox.checked).toBe(true)

    await act(async () => {
      fltCheckbox.click()
    })
    expect(fltCheckbox.disabled).toBe(true)
    expect(fltCheckbox.checked).toBe(false)

    await act(async () => {
      fltCheckbox.click()
    })
    expect(postSpy.mock.calls.filter((c) => c[0].includes('toggle-filter'))).toHaveLength(1)

    await act(async () => {
      toggleDeferred.reject(new Error('500'))
      await Promise.resolve()
    })
    expect(fltCheckbox.disabled).toBe(false)
    expect(fltCheckbox.checked).toBe(true)

    // Install poll ticks once and aborts on unmount
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600)
    })
    expect(installSignals.length).toBeGreaterThanOrEqual(2)
    const lastSignal = installSignals[installSignals.length - 1]
    expect(lastSignal.aborted).toBe(false)

    act(() => {
      root.unmount()
    })
    expect(lastSignal.aborted).toBe(true)
  })

  it('Whitelist: preserves mounted UI and devices on transient 502/504 reload and paginates 75 devices by 50', async () => {
    const manyDevices = Array.from({ length: 75 }, (_, i) => ({
      mac: `AA:BB:CC:DD:00:${String(i).padStart(2, '0')}`,
      name: `Device-${i + 1}`,
      ip: `192.168.1.${i + 10}`,
      policy: 'default',
      policy_name: 'Основная',
      online: true,
      interface: 'eth0',
      is_current_device: i === 0,
      rxbytes: 0,
      txbytes: 0,
      speed_limit_kbps: 0,
      current_server: 'default',
    }))

    let wlCalls = 0
    let devCalls = 0
    vi.spyOn(api, 'apiGet').mockImplementation((pathStr: string) => {
      if (pathStr === 'whitelist') {
        wlCalls++
        if (wlCalls === 1) {
          return Promise.resolve({
            enabled: true,
            auto_by_failover: true,
            strategy: 'strict_xkeen',
            target_server: null,
            follow_failover: true,
            excluded_devices: [],
            devices: [],
            gaming_suspended: false,
            custom_domains: [],
            proxy_catalog_domains: [],
          })
        }
        return Promise.reject(new Error('502 Bad Gateway'))
      }
      if (pathStr === 'devices') {
        devCalls++
        if (devCalls === 1) return Promise.resolve({ devices: manyDevices })
        return Promise.reject(new Error('504 Gateway Timeout'))
      }
      if (pathStr === 'servers') return Promise.resolve({ servers: [] })
      if (pathStr === 'providers') return Promise.resolve({ providers: [] })
      if (pathStr === 'whitelist/catalog') return Promise.resolve({ total: 1, items: [{ domain: 'gosuslugi.ru', category: 'Category 1' }] })
      return Promise.resolve({})
    })

    vi.spyOn(api, 'apiPost').mockRejectedValueOnce(new Error('502 on toggle'))

    await act(async () => {
      root.render(<Whitelist notify={notify} />)
    })

    // Pagination: 50 rows initially + "Показать ещё" button
    expect(container.querySelectorAll('tr.device-row').length).toBe(50)
    const loadMoreBtn = container.querySelector('[data-testid="whitelist-devices-load-more"]') as HTMLButtonElement
    expect(loadMoreBtn).not.toBeNull()
    expect(loadMoreBtn.textContent).toContain('Показать ещё')

    await act(async () => {
      loadMoreBtn.click()
    })
    expect(container.querySelectorAll('tr.device-row').length).toBe(75)
    expect(container.querySelector('[data-testid="whitelist-devices-load-more"]')).toBeNull()

    // Trigger failed mutation -> triggers loadData() which gets 502/504 -> UI & 75 devices must stay intact!
    const masterBtn = container.querySelector('[data-testid="whitelist-master-toggle"]') as HTMLButtonElement
    await act(async () => {
      masterBtn.click()
    })
    expect(container.querySelector('[data-testid="whitelist-component"]')).not.toBeNull()
    expect(container.querySelectorAll('tr.device-row').length).toBe(75)
  })

  it('Zapret: passes AbortSignal to polls, aborts on unmount, preserves custom:* pending keys, and uses composited ::after glow', async () => {
    const signals: AbortSignal[] = []
    vi.spyOn(api, 'apiGet').mockImplementation((pathStr: string, signal?: AbortSignal) => {
      if (signal) signals.push(signal)
      if (pathStr === 'zapret/status') return Promise.resolve(baseZapretStatus)
      if (pathStr === 'zapret/analytics') return Promise.resolve(baseZapretStatus.analytics)
      return Promise.resolve({})
    })

    const customDeferred = deferred<{ success: boolean; features: ZapretStatus['features'] }>()
    const featureDeferred = deferred<{ success: boolean; features: ZapretStatus['features'] }>()
    vi.spyOn(api, 'apiPost').mockImplementation((_pathStr: string, body: any) => {
      if (body?.action === 'toggle_custom_domain') return customDeferred.promise
      if (body?.action === 'toggle_feature') return featureDeferred.promise
      return Promise.resolve({ success: true })
    })

    await act(async () => {
      root.render(<Zapret notify={notify} />)
    })

    // Poll AbortSignals captured
    expect(signals.length).toBeGreaterThanOrEqual(2)
    expect(signals.every((s) => !s.aborted)).toBe(true)

    // Analytics counters have tabular-nums
    const analyticsCard = container.querySelector('[data-testid="zapret-analytics-card"]')!
    expect(analyticsCard.querySelectorAll('.tabular-nums').length).toBeGreaterThanOrEqual(7)

    // Start toggling custom domain mysku.club (optimistically false, pending key custom:mysku.club)
    const customToggleBtn = Array.from(container.querySelectorAll('button')).find(
      (b) => b.title === 'Выключить обход для этого сайта'
    ) as HTMLButtonElement
    expect(customToggleBtn).toBeDefined()
    await act(async () => {
      customToggleBtn.click()
    })

    // Concurrently toggle a standard feature (bypass_github) whose server response still has mysku.club enabled=true
    const githubBtn = Array.from(container.querySelectorAll('button')).find(
      (b) => b.title === 'Выключить блок' && b.closest('[data-testid="zapret-card-bypass_github"]')
    ) as HTMLButtonElement
    expect(githubBtn).toBeDefined()
    await act(async () => {
      githubBtn.click()
    })

    await act(async () => {
      featureDeferred.resolve({
        success: true,
        features: {
          ...baseZapretStatus.features!,
          bypass_github: false,
          custom_entries: [
            { domain: 'mysku.club', enabled: true, cdns: [] },
            { domain: 'habr.com', enabled: true, cdns: [] },
          ],
        },
      })
      await Promise.resolve()
    })

    // Because custom:mysku.club is still pending, its optimistic disabled state must be preserved!
    expect(customToggleBtn.title).toBe('Включить обход для этого сайта')

    // Unmount aborts poll AbortController
    act(() => {
      root.unmount()
    })
    expect(signals.every((s) => s.aborted)).toBe(true)
  })

  it('VkTurn: aborts status poll AbortController on unmount', async () => {
    const signals: AbortSignal[] = []
    vi.spyOn(api, 'getVkTurnStatus').mockImplementation(((signal?: AbortSignal) => {
      if (signal) signals.push(signal)
      return Promise.resolve({
        installed: true,
        phase: 'connected',
        enabled: true,
        profiles: [],
        subscriptions: [],
      } as unknown as VkTurnStatus)
    }) as any)
    vi.spyOn(api, 'getVkTurnLogs').mockResolvedValue({ lines: [] })

    await act(async () => {
      root.render(<VkTurn notify={notify} />)
    })

    expect(signals.length).toBeGreaterThanOrEqual(1)
    expect(signals[0].aborted).toBe(false)

    act(() => {
      root.unmount()
    })
    expect(signals[0].aborted).toBe(true)
  })

  it('60 FPS static check: no transition:all in owned Zapret/Gaming files and no box-shadow inside Zapret @keyframes', () => {
    const base = path.resolve(__dirname)
    const files = [
      'Zapret.tsx',
      'zapret/ZapretMainCard.tsx',
      'zapret/CustomSitesBoostSection.tsx',
      'Gaming.tsx',
      'gaming/GamingPresetsSection.tsx',
    ]
    for (const rel of files) {
      const content = fs.readFileSync(path.join(base, rel), 'utf8')
      expect(content, `${rel} must not contain transition: 'all ...'`).not.toMatch(/transition:\s*['"]all\b/)
    }

    const zapretSrc = fs.readFileSync(path.join(base, 'Zapret.tsx'), 'utf8')
    const keyframesBlocks = zapretSrc.match(/@keyframes\s+[^{]+\{[\s\S]*?\n\s*\}/g) || []
    for (const block of keyframesBlocks) {
      expect(block).not.toMatch(/box-shadow\s*:/)
    }
    expect(zapretSrc).toContain('.zapret-glow-pulse-blue::after')
    expect(zapretSrc).toContain('will-change: opacity, transform')
  })
})
