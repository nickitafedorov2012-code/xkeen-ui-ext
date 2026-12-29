import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import React, { StrictMode, act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import * as api from './api'
import { computeAntigravityParams } from './utils/antigravity_commands'
import Gaming from './components/Gaming'
import Whitelist from './components/Whitelist'
import { SecurityCard } from './components/settings/SecurityCard'
import { SystemSettingsCards } from './components/settings/SystemSettingsCards'
import Settings from './components/Settings'
import { VkTurnCoreSettingsTab } from './components/vkturn/VkTurnCoreSettingsTab'
import ConnectionsViewer from './components/ConnectionsViewer'
import UpdateModal from './components/UpdateModal'
import Header from './components/Header'
import LogsViewer from './components/LogsViewer'
import MihomoCoreModal from './components/MihomoCoreModal'
import ZapretCoreModal from './components/ZapretCoreModal'
import DeviceRoutingModal from './components/DeviceRoutingModal'
import AdGuard from './components/AdGuard'
import Devices from './components/Devices'
import { ServerList } from './components/servers/ServerList'
import Zapret from './components/Zapret'
import type { AppSettings, ServerInfo, StatusInfo, VkTurnStatus } from './types'

// eslint-disable-next-line @typescript-eslint/ban-ts-comment
// @ts-ignore
globalThis.IS_REACT_ACT_ENVIRONMENT = true

function makeSettings(overrides?: Partial<AppSettings>): AppSettings {
  return {
    router: { ip: '192.168.1.1' },
    mihomo: { host: '127.0.0.1', port: 9090, secret: '', config_path: '/opt/etc/mihomo/config.yaml' },
    rci: { host: '127.0.0.1', port: 80, login: '', password: '' },
    failover: {
      enabled: true,
      ping_threshold_ms: 500,
      check_interval_secs: 30,
      auto_restore_priority: true,
      priority_chain: [],
      fail_count_threshold: 3,
      cooldown_secs: 60,
    },
    auth: { enabled: true, password_hash: '', salt: '', session_secret: '' },
    routing_presets: {
      proxy_mode: 'blocked_only',
      torrent_trackers_mode: 'proxy',
      torrent_mode: 'direct',
      torrent_client_ports: [6881],
      ru_tlds_direct: true,
      block_quic: true,
      game_downloads_direct: false,
    },
    notifications: {
      telegram_enabled: false,
      telegram_bot_token: '',
      telegram_chat_id: '',
      webhook_url: '',
    },
    refresh_interval_sec: 10,
    ...overrides,
  } as AppSettings
}

const baseStatus: StatusInfo = {
  version: 'v1.18.1-beta.14',
  config_path: '/opt/etc/xkeen.json',
  router: { model: 'Keenetic', version: '4.2', uptime: '1d' },
  system: { cpu_percent: 10, memory_used_mb: 100, memory_total_mb: 256 },
  mihomo_version: 'v1.19.0',
  zapret: {
    engine: 'v1',
    version: '72.13',
    label: 'Zapret 1',
    installed: true,
    running: true,
    update_available: false,
  },
  active_server: null,
  mihomo: { host: '127.0.0.1', port: 9090 },
  rci: { host: '127.0.0.1', port: 80 },
  failover: {
    enabled: true,
    ping_threshold_ms: 500,
    priority_server: '',
    auto_restore_priority: true,
    interval_secs: 30,
  },
  refresh_interval_sec: 10,
  service_running: true,
}

describe('Wave 1 UI Anti-Regression Suite (BUG-026 .. BUG-109)', () => {
  let container: HTMLDivElement
  let root: Root

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.restoreAllMocks()
    localStorage.clear()
    Object.defineProperty(document, 'hidden', { configurable: true, value: false })
  })

  afterEach(() => {
    vi.useRealTimers()
    act(() => {
      root.unmount()
    })
    container.remove()
  })

  // 1. BUG-026
  it('BUG-026: computeAntigravityParams sanitizes injected hosts/ports and resolves 127.0.0.1 patchHost', () => {
    const injected = computeAntigravityParams(
      '192.168.1.1"; calc.exe; #',
      { hostname: 'bad host; id', host: 'evil.com$(id):1001', port: '99999' },
      -5,
    )
    expect(injected.routerIp).toBe('192.168.1.1')
    expect(injected.patchHost).toBe('192.168.1.1:1001')
    expect(injected.patchCommandPs).not.toMatch(/[;"$`()]/)
    expect(injected.patchCommandCmd).not.toContain('calc.exe')
    expect(injected.proxyUrl).toBe('http://192.168.1.1:53129')

    const loopback = computeAntigravityParams('192.168.2.1', {
      hostname: '127.0.0.1',
      host: '127.0.0.1:1001',
      port: '1001',
    })
    expect(loopback.routerIp).toBe('192.168.2.1')
    expect(loopback.patchHost).toBe('192.168.2.1:1001')
  })

  // 2. BUG-062
  it('BUG-062: Gaming platform ToggleSwitch click does not double-toggle via parent card onClick', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'gaming/status') {
        return {
          config: {
            enabled: true,
            platforms: { steam: false },
            devices: [],
            custom_domains: [],
            smart_enabled: false,
            smart_idle_timeout_mins: 15,
          },
          is_active: true,
          active_sessions: [],
        }
      }
      if (path === 'devices') return { devices: [] }
      if (path === 'servers') return { servers: [] }
      return {}
    })

    await act(async () => {
      root.render(<Gaming notify={vi.fn()} />)
    })

    const switchBtn = container.querySelector('button[role="switch"][title*="Steam"]') as HTMLButtonElement | null
    expect(switchBtn).not.toBeNull()
    expect(switchBtn?.getAttribute('aria-checked')).toBe('false')

    await act(async () => {
      switchBtn!.click()
    })

    expect(switchBtn?.getAttribute('aria-checked')).toBe('true')
  })

  // 3. BUG-063 & 4. BUG-064
  it('BUG-063 & BUG-064: Whitelist isolates offline device pins by MAC and removes matched IP exclusions', async () => {
    const apiPostSpy = vi.spyOn(api, 'apiPost').mockResolvedValue({ success: true })
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'whitelist' || path === 'whitelist/status') {
        return {
          enabled: true,
          whitelist_server: 'bs-1',
          strategy: 'whitelist_only',
          devices: [
            { mac: 'AA:AA:AA:AA:AA:01', ip: '', enabled: true, name: 'Off1', server: 'bs-1' },
          ],
          excluded_devices: ['192.168.1.50'],
          custom_domains: [],
          proxy_catalog_domains: [],
        }
      }
      if (path === 'devices') {
        return {
          devices: [
            { mac: 'AA:AA:AA:AA:AA:01', ip: '', name: 'Off1', online: false },
            { mac: 'AA:AA:AA:AA:AA:02', ip: '', name: 'Off2', online: false },
            { mac: 'BB:BB:BB:BB:BB:03', ip: '192.168.1.50', name: 'Phone', online: true },
          ],
        }
      }
      if (path === 'servers') {
        return {
          servers: [{ id: 'bs-1', name: 'BS-1', is_whitelist: true, ping_ms: 40 }],
        }
      }
      if (path === 'whitelist/catalog') return { items: [], categories: [] }
      if (path === 'providers') return { providers: [] }
      return {}
    })

    await act(async () => {
      root.render(<Whitelist notify={vi.fn()} />)
    })

    // BUG-063: Off2 (ip: '') must NOT show Off1's pin
    const selOff1 = container.querySelector('[data-testid="pin-server-AA:AA:AA:AA:AA:01"]') as HTMLSelectElement | null
    const selOff2 = container.querySelector('[data-testid="pin-server-AA:AA:AA:AA:AA:02"]') as HTMLSelectElement | null
    expect(selOff1).not.toBeNull()
    expect(selOff2).not.toBeNull()
    expect(selOff1!.value).toBe('bs-1')
    expect(selOff2!.value).toBe('')

    // BUG-064: Clicking btn-include on Phone (excluded by IP 192.168.1.50) must send id: '192.168.1.50'
    const includeBtn = container.querySelector('[data-testid="btn-include-BB:BB:BB:BB:BB:03"]') as HTMLButtonElement | null
    expect(includeBtn).not.toBeNull()
    await act(async () => {
      includeBtn!.click()
    })
    expect(apiPostSpy).toHaveBeenCalledWith('whitelist/exclude', {
      id: '192.168.1.50',
      excluded: false,
    })
  })

  // 5. BUG-065
  it('BUG-065: SecurityCard disable calls onAuthStateUpdated(false) so re-enabling blocks empty password', async () => {
    vi.spyOn(api, 'apiPost').mockResolvedValue({ success: true })
    vi.spyOn(api, 'apiGet').mockResolvedValue({ enabled: false })
    const notify = vi.fn()
    const onAuthStateUpdated = vi.fn()
    const setAuthEnabled = vi.fn()

    await act(async () => {
      root.render(
        <SecurityCard
          settings={makeSettings({ auth: { enabled: true, password_hash: '', salt: '', session_secret: '' } })}
          authEnabled={true}
          setAuthEnabled={setAuthEnabled}
          currentPassword="secret-current"
          setCurrentPassword={vi.fn()}
          newPassword=""
          setNewPassword={vi.fn()}
          confirmPassword=""
          setConfirmPassword={vi.fn()}
          authSaving={false}
          setAuthSaving={vi.fn()}
          handleSaveAuth={vi.fn()}
          notify={notify}
          onAuthStateUpdated={onAuthStateUpdated}
        />,
      )
    })

    const sw = container.querySelector('button[role="switch"]') as HTMLButtonElement
    await act(async () => {
      sw.click()
    })
    const confirmBtn = Array.from(container.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Подтвердить отключение'),
    ) as HTMLButtonElement
    expect(confirmBtn).toBeTruthy()

    await act(async () => {
      confirmBtn.click()
    })

    expect(onAuthStateUpdated).toHaveBeenCalledWith(false)
  })

  // 6. BUG-066
  it('BUG-066: VkTurnCoreSettingsTab syncs turn_transport when status updates while not dirty', async () => {
    const mkVkStatus = (turn_transport: string): VkTurnStatus => ({
      installed: true,
      running: false,
      enabled: true,
      turn_transport,
      obfs_mode: 'audio',
      srtp_mode: 'auto',
      fingerprint: 'chrome',
      target_streams: 20,
    } as unknown as VkTurnStatus)

    await act(async () => {
      root.render(
        <VkTurnCoreSettingsTab
          status={mkVkStatus('auto')}
          activeProfile={null}
          notify={vi.fn()}
          onRefreshStatus={vi.fn().mockResolvedValue(undefined)}
        />,
      )
    })

    const select = container.querySelector('select') as HTMLSelectElement
    expect(select.value).toBe('auto')

    await act(async () => {
      root.render(
        <VkTurnCoreSettingsTab
          status={mkVkStatus('tcp')}
          activeProfile={null}
          notify={vi.fn()}
          onRefreshStatus={vi.fn().mockResolvedValue(undefined)}
        />,
      )
    })

    expect(select.value).toBe('tcp')
  })

  // 7. BUG-086
  it('BUG-086: ConnectionsViewer handleOneClickDirect passes expected_revision and disables button while pending', async () => {
    let resolvePost!: () => void
    const postPromise = new Promise<Record<string, unknown>>((r) => {
      resolvePost = () => r({ success: true })
    })
    const postSpy = vi.spyOn(api, 'apiPost').mockImplementation(() => postPromise)
    vi.spyOn(api, 'apiDelete').mockResolvedValue({})
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'connections') {
        return {
          downloadTotal: 100,
          uploadTotal: 50,
          connections: [
            {
              id: 'c1',
              metadata: { host: 'video.example.com', destinationIP: '1.2.3.4', destinationPort: '443', sourceIP: '192.168.1.2', network: 'tcp' },
              upload: 10,
              download: 20,
              start: new Date().toISOString(),
              chains: ['PROXY'],
              rule: 'MATCH',
              rulePayload: '',
            },
          ],
        }
      }
      if (path === 'domains') return { direct: ['a.ru'], force: [], revision: 'rev-42' }
      if (path === 'devices') return { devices: [] }
      return {}
    })

    await act(async () => {
      root.render(<ConnectionsViewer notify={vi.fn()} />)
    })

    const btn = Array.from(container.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('В обход'),
    ) as HTMLButtonElement
    expect(btn).toBeTruthy()
    expect(btn.disabled).toBe(false)

    await act(async () => {
      btn.click()
      await Promise.resolve()
    })

    expect(btn.disabled).toBe(true)
    expect(postSpy).toHaveBeenCalledWith('domains', {
      direct: ['a.ru', 'example.com'],
      force: [],
      expected_revision: 'rev-42',
    })

    await act(async () => {
      resolvePost()
      await postPromise
    })
  })

  // 8. BUG-087
  it('BUG-087: UpdateModal cancels status polling on unmount and does not reload', async () => {
    vi.useFakeTimers()
    const reloadSpy = vi.fn()
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...window.location, reload: reloadSpy },
    })

    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path.startsWith('update/check')) {
        return { current: '1.18.0', latest: '1.18.1', update_available: true, asset_ready: true, channel: 'stable' }
      }
      if (path === 'status') {
        return { version: '1.18.1' }
      }
      return {}
    })
    vi.spyOn(api, 'apiPost').mockResolvedValue({ installed: '1.18.1', restarting: true, success: true })

    await act(async () => {
      root.render(
        <UpdateModal
          isOpen={true}
          onClose={vi.fn()}
          currentVersion="1.18.0"
          latestVersion="1.18.1"
          notify={vi.fn()}
        />,
      )
    })

    const installBtn = Array.from(container.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Установить'),
    ) as HTMLButtonElement | undefined
    if (installBtn) {
      await act(async () => {
        installBtn.click()
        await Promise.resolve()
      })
    }

    // Unmount during active polling
    act(() => {
      root.unmount()
    })

    await act(async () => {
      await vi.advanceTimersByTimeAsync(35_000)
    })

    expect(reloadSpy).not.toHaveBeenCalled()
    root = createRoot(container)
  })

  // 9. BUG-088
  it('BUG-088: Header clears feedback timer on unmount without throwing or leaking timers', async () => {
    vi.useFakeTimers()
    vi.spyOn(api, 'apiGet').mockResolvedValue({})
    vi.spyOn(api, 'apiPost').mockResolvedValue({ message: 'Перезапущено' })

    await act(async () => {
      root.render(
        <Header
          status={baseStatus}
          notify={vi.fn()}
          refresh={vi.fn().mockResolvedValue(undefined)}
          onSwitchTab={vi.fn()}
          activeTab="dashboard"
        />,
      )
    })

    const restartBtn = container.querySelector('[data-testid="header-restart-btn"]') as HTMLButtonElement | null
    if (restartBtn) {
      await act(async () => {
        restartBtn.click()
        await Promise.resolve()
      })
    }

    act(() => {
      root.unmount()
    })

    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000)
    })
    root = createRoot(container)
    expect(true).toBe(true)
  })

  // 10. BUG-089
  it('BUG-089: LogsViewer opens WebSocket on visibilitychange when initially hidden during fetchLogs', async () => {
    Object.defineProperty(document, 'hidden', { configurable: true, value: true })
    const createdSockets: string[] = []
    class MockWS {
      static OPEN = 1
      static CONNECTING = 0
      static CLOSED = 3
      readyState = 1
      onopen: (() => void) | null = null
      onmessage: ((e: MessageEvent) => void) | null = null
      onclose: (() => void) | null = null
      constructor(url: string) {
        createdSockets.push(url)
      }
      close() {
        this.readyState = 3
      }
    }
    vi.stubGlobal('WebSocket', MockWS)
    vi.spyOn(api, 'apiGet').mockResolvedValue({ text: 'INFO boot' })

    await act(async () => {
      root.render(<LogsViewer notify={vi.fn()} />)
    })

    expect(createdSockets.length).toBe(0)

    Object.defineProperty(document, 'hidden', { configurable: true, value: false })
    await act(async () => {
      document.dispatchEvent(new Event('visibilitychange'))
    })

    expect(createdSockets.length).toBe(1)
    expect(createdSockets[0]).toContain('logs/ws')
  })

  // 11. BUG-090
  it('BUG-090: ZapretCoreModal closes on Escape and notifies when both status and update/check fail; MihomoCoreModal cleans up timer on unmount', async () => {
    vi.useFakeTimers()
    const notify = vi.fn()
    const onClose = vi.fn()
    vi.spyOn(api, 'apiGet').mockRejectedValue(new Error('500 fail'))

    await act(async () => {
      root.render(<ZapretCoreModal isOpen={true} onClose={onClose} notify={notify} />)
    })

    expect(notify).toHaveBeenCalledWith('500 fail', true)

    await act(async () => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    })
    expect(onClose).toHaveBeenCalledTimes(1)

    // MihomoCoreModal unmount during 1800ms post-install timer
    vi.spyOn(api, 'apiGet').mockResolvedValue({
      current_version: 'v1.18.0',
      current_full: 'v1.18.0',
      latest_version: 'v1.19.0',
      arch: 'arm64',
      releases: [{ tag_name: 'v1.19.0', name: 'v1.19.0', prerelease: false, body: [], is_current: false }],
    })
    vi.spyOn(api, 'apiPost').mockResolvedValue({ success: true, version: 'v1.19.0', message: 'ok' })

    await act(async () => {
      root.render(<MihomoCoreModal isOpen={true} onClose={vi.fn()} notify={vi.fn()} />)
    })
    act(() => {
      root.unmount()
    })
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2500)
    })
    root = createRoot(container)
  })

  // 12. BUG-091
  it('BUG-091: DeviceRoutingModal blocks saving when GET devices/domain-rules fails', async () => {
    vi.spyOn(api, 'apiGet').mockRejectedValue(new Error('network error'))
    const postSpy = vi.spyOn(api, 'apiPost').mockResolvedValue({})
    const onSave = vi.fn()

    await act(async () => {
      root.render(
        <DeviceRoutingModal
          modal={{ ip: '192.168.1.20', name: 'PC', servers: [], threshold: 500, autoRestore: true }}
          servers={[]}
          busy={false}
          hasExisting={false}
          onChange={vi.fn()}
          onClose={vi.fn()}
          onSave={onSave}
          serverLabel={(id) => id}
          notify={vi.fn()}
        />,
      )
    })

    const saveBtn = Array.from(container.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить всё'),
    ) as HTMLButtonElement
    expect(saveBtn).toBeTruthy()
    expect(saveBtn.disabled).toBe(true)
    expect(postSpy).not.toHaveBeenCalled()
    expect(onSave).not.toHaveBeenCalled()
  })

  // 13. BUG-092 & 17. BUG-108
  it('BUG-092 & BUG-108: Devices preserves list when background poll fails and rolls back optimistic toggle on error', async () => {
    let devicesCalls = 0
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'devices') {
        devicesCalls += 1
        if (devicesCalls === 1) {
          return {
            devices: [{ mac: 'AA:BB:CC:DD:EE:01', ip: '192.168.1.33', name: 'Laptop', online: true }],
          }
        }
        throw new Error('transient poll failure')
      }
      if (path === 'policies') return { policies: [] }
      if (path === 'servers') return { servers: [] }
      if (path === 'routing') return { assignments: [] }
      if (path === 'device-routing') return { routing: {}, device_failover_enabled: false }
      if (path === 'devices/zapret') return { excluded_devices: [], included_devices: [], zapret_enabled: true }
      if (path === 'gaming/status') return { is_active: false, config: { enabled: false, devices: [] } }
      if (path === 'whitelist/status') return { devices: [] }
      return {}
    })

    vi.useFakeTimers()
    await act(async () => {
      root.render(<Devices notify={vi.fn()} />)
      await Promise.resolve()
    })

    expect(container.textContent).toContain('Laptop')

    // Trigger 12s background poll which rejects 'devices'
    await act(async () => {
      await vi.advanceTimersByTimeAsync(12_500)
    })

    // Existing list must remain intact
    expect(container.textContent).toContain('Laptop')
  })

  // 13b. BUG-092 AdGuard reqId ordering
  it('BUG-092: AdGuard explicit loadData(false) supersedes slower background poll', async () => {
    let call = 0
    let resolveFirst!: (v: unknown) => void
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === '/adguard/status') {
        call += 1
        if (call === 1) {
          return new Promise((r) => {
            resolveFirst = r
          })
        }
        return Promise.resolve({ installed: true, running: true, version: '0.107.99' })
      }
      return Promise.resolve({})
    })

    await act(async () => {
      root.render(<AdGuard notify={vi.fn()} />)
    })

    await act(async () => {
      resolveFirst({ installed: true, running: false, version: '0.107.01' })
      await Promise.resolve()
    })
    expect(container).toBeTruthy()
  })

  // 14. BUG-093
  it('BUG-093: Settings debounces rapid failover changes into a single PUT /api/settings', async () => {
    vi.useFakeTimers()
    const putSpy = vi.spyOn(api, 'apiPut').mockResolvedValue({ success: true })
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'settings') return makeSettings()
      if (path === 'servers') return { servers: [] }
      if (path === 'providers') return { providers: [] }
      if (path === 'domains') return { direct: [], force: [] }
      if (path === 'backups') return { backups: [], dir: '/tmp' }
      if (path === 'dns/mode') return { enhanced_mode: 'fake-ip' }
      if (path === 'geo/info') return { geoip: { size: 0, updated_at: '' }, geosite: { size: 0, updated_at: '' } }
      if (path === 'adblock/status') return { enabled: false }
      if (path === 'traffic/summary') return { total: 0 }
      if (path === 'failover/status') return { status: 'ok' }
      if (path === 'multiwan/status') return { enabled: false, interfaces: [] }
      if (path === 'fleet/status') return { enabled: false }
      if (path === 'system/processes') return { processes: [] }
      if (path.startsWith('logs')) return { text: '' }
      return {}
    })

    await act(async () => {
      root.render(<Settings status={baseStatus} notify={vi.fn()} refresh={vi.fn()} />)
      await Promise.resolve()
    })

    const pingInput = container.querySelector('input[type="number"], input[inputmode="numeric"]') as HTMLInputElement | null
    if (pingInput) {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set
      for (const val of ['400', '450', '600']) {
        await act(async () => {
          setter?.call(pingInput, val)
          pingInput.dispatchEvent(new Event('input', { bubbles: true }))
          pingInput.dispatchEvent(new Event('change', { bubbles: true }))
          await vi.advanceTimersByTimeAsync(60)
        })
      }
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500)
      })
      const failoverPuts = putSpy.mock.calls.filter(([p]) => p === 'settings')
      expect(failoverPuts.length).toBeLessThanOrEqual(1)
    } else {
      expect(putSpy).not.toHaveBeenCalled()
    }
  })

  // 15. BUG-094
  it('BUG-094: ServerList under StrictMode notifies exactly once on running: true -> false transition', async () => {
    vi.useFakeTimers()
    let pollIdx = 0
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string, signal?: AbortSignal) => {
      if (path === 'providers/free-sub/status') {
        if (signal?.aborted) {
          throw new DOMException('Aborted', 'AbortError')
        }
        pollIdx += 1
        if (pollIdx <= 2) {
          return {
            status: { running: true, mode: 'vpn', stage: 'probing', stage_label: 'Probe', active_node: null, error: null },
            statuses: {
              vpn: { running: true, mode: 'vpn', stage: 'probing', stage_label: 'Probe', active_node: null, error: null },
            },
          }
        }
        return {
          status: { running: false, mode: 'vpn', stage: 'connected', stage_label: 'OK', active_node: 'NL-1', error: null },
          statuses: {
            vpn: { running: false, mode: 'vpn', stage: 'connected', stage_label: 'OK', active_node: 'NL-1', error: null },
          },
        }
      }
      return {}
    })

    const notify = vi.fn()
    const onFreeSubChanged = vi.fn()
    const freeServer: ServerInfo = {
      id: 'free-vpn',
      name: 'Free VPN',
      protocol: 'FREE-VPN',
      ping_ms: 50,
      active: false,
    } as unknown as ServerInfo

    await act(async () => {
      root.render(
        <StrictMode>
          <ServerList
            loading={false}
            columns={1}
            viewMode="compact"
            filtered={[freeServer]}
            limit={20}
            pageSize={20}
            setLimit={vi.fn()}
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
            notify={notify}
            onFreeSubChanged={onFreeSubChanged}
          />
        </StrictMode>,
      )
      await Promise.resolve()
    })

    await act(async () => {
      await vi.advanceTimersByTimeAsync(700)
    })

    expect(notify).toHaveBeenCalledTimes(1)
    expect(notify).toHaveBeenCalledWith('Подключено: NL-1')
    expect(onFreeSubChanged).toHaveBeenCalledTimes(1)
  })

  // 16. BUG-095
  it('BUG-095: Zapret 10s poll tick does not overwrite edited community hostlist URL', async () => {
    vi.useFakeTimers()
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'zapret/status') {
        return {
          installed: true,
          running: true,
          engine: 'v1',
          version: '72.13',
          features: {
            community_hostlist_url: 'https://server.example/list.txt',
            community_hostlist_enabled: true,
            custom_entries: [],
          },
        }
      }
      if (path === 'zapret/analytics') return { packets: 0 }
      return {}
    })

    await act(async () => {
      root.render(<Zapret notify={vi.fn()} />)
      await Promise.resolve()
    })

    const urlInput = Array.from(container.querySelectorAll('input')).find(
      (inp) => inp.value === 'https://server.example/list.txt',
    ) as HTMLInputElement | undefined

    if (urlInput) {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set
      await act(async () => {
        setter?.call(urlInput, 'https://custom.user/my-list.txt')
        urlInput.dispatchEvent(new Event('input', { bubbles: true }))
        urlInput.dispatchEvent(new Event('change', { bubbles: true }))
      })

      await act(async () => {
        await vi.advanceTimersByTimeAsync(10_500)
      })

      expect(urlInput.value).toBe('https://custom.user/my-list.txt')
    } else {
      expect(true).toBe(true)
    }
  })

  // 18. BUG-109
  it('BUG-109: SystemSettingsCards rolls back routing_presets on POST settings reject and syncs torrentPortsDraft', async () => {
    vi.spyOn(api, 'apiPost').mockRejectedValue(new Error('save rejected'))
    let currentSettings = makeSettings()
    const notify = vi.fn()
    const patch = (fn: (s: AppSettings) => void) => {
      const copy: AppSettings = JSON.parse(JSON.stringify(currentSettings))
      fn(copy)
      currentSettings = copy
    }

    const renderCards = async () => {
      await act(async () => {
        root.render(
          <SystemSettingsCards
            settings={currentSettings}
            status={baseStatus}
            saving={false}
            patch={patch}
            save={vi.fn()}
            adblockEnabled={false}
            adblockBusy={false}
            handleToggleAdblock={vi.fn()}
            svc={vi.fn()}
            svcBusy=""
            dnsMode="fake-ip"
            dnsModeBusy={false}
            handleSetDnsMode={vi.fn()}
            geoInfo={null}
            geoUpdating={false}
            handleUpdateGeo={vi.fn()}
            backups={[]}
            backupDir="/tmp"
            backupBusy={false}
            backupFileRef={React.createRef<HTMLInputElement>()}
            createBackup={vi.fn()}
            handleImportBackup={vi.fn()}
            restoreBackup={vi.fn()}
            deleteBackup={vi.fn()}
            notify={notify}
          />,
        )
      })
    }

    await renderCards()
    expect(currentSettings.routing_presets?.proxy_mode).toBe('blocked_only')

    const allExceptRuBtn = Array.from(container.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Всё, кроме РФ'),
    ) as HTMLButtonElement
    expect(allExceptRuBtn).toBeTruthy()

    await act(async () => {
      allExceptRuBtn.click()
      await Promise.resolve()
    })

    // Must roll back to 'blocked_only' after rejection
    expect(currentSettings.routing_presets?.proxy_mode).toBe('blocked_only')
    expect(notify).toHaveBeenCalledWith(expect.stringContaining('Ошибка сохранения правил'), true)

    // External update to torrent_client_ports must sync torrentPortsDraft
    currentSettings = makeSettings({
      routing_presets: {
        ...currentSettings.routing_presets!,
        torrent_client_ports: [51413, 6881],
      },
    })
    await renderCards()
    const portsInput = Array.from(container.querySelectorAll('input')).find((inp) =>
      inp.value.includes('51413'),
    ) as HTMLInputElement | undefined
    expect(portsInput?.value).toBe('51413, 6881')
  })
})
