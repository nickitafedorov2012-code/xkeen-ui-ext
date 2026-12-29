import fs from 'node:fs'
import path from 'node:path'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest'
import * as api from './api'
import Servers from './components/Servers'
import { ActiveServerBanner } from './components/servers/ActiveServerBanner'
import LogsViewer from './components/LogsViewer'
import ConnectionsViewer from './components/ConnectionsViewer'
import RulesViewer from './components/RulesViewer'
import TaskManager from './components/TaskManager'
import Devices from './components/Devices'
import type { DeviceInfo, ServerInfo, TaskManagerSnapshot } from './types'

declare global {
  var IS_REACT_ACT_ENVIRONMENT: boolean | undefined
}
globalThis.IS_REACT_ACT_ENVIRONMENT = true

const REPO_ROOT = path.resolve(__dirname, '../..')

function readRepoFile(relPath: string): string {
  return fs.readFileSync(path.join(REPO_ROOT, relPath), 'utf8')
}

describe('Phase 2 Lists, Resilience & 60 FPS CSS Anti-Regression', () => {
  let container: HTMLDivElement
  let root: ReturnType<typeof createRoot>
  const notify = vi.fn()

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.restoreAllMocks()
    notify.mockClear()
  })

  afterEach(async () => {
    await act(async () => {
      root.unmount()
    })
    vi.useRealTimers()
    vi.unstubAllGlobals()
    if (container.parentNode) container.remove()
  })

  it('ActiveServerBanner gates tunnel traffic strictly on liveTraffic.whitelist_active and uses tabular-nums', async () => {
    const wlServer: ServerInfo = {
      id: 'nl-wl',
      name: 'NL-WL',
      protocol: 'VLESS',
      host: '1.2.3.4',
      port: 443,
      ping_ms: 42,
      is_active: true,
      is_priority: false,
      is_whitelist: true,
    }

    // Even when server has is_whitelist=true, if liveTraffic.whitelist_active is false, must show proxy speed (not 0)
    await act(async () => {
      root.render(
        <ActiveServerBanner
          activeServer={wlServer}
          status={null}
          providers={[]}
          providerColorMap={new Map()}
          failoverChain={[]}
          pingHistory={[40, 44, 42]}
          jitterVal={2}
          jitterMeasuring={false}
          liveTraffic={{
            whitelist_active: false,
            proxy: { down: 2048, up: 1024 },
            whitelist: { down: 0, up: 0 },
          }}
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

    expect(container.textContent).toContain('2.0 КБ/с')
    expect(container.textContent).toContain('1.0 КБ/с')
    expect(container.querySelectorAll('.tabular-nums').length).toBeGreaterThanOrEqual(3)

    // When whitelist_active is true, must show whitelist speed
    await act(async () => {
      root.render(
        <ActiveServerBanner
          activeServer={wlServer}
          status={null}
          providers={[]}
          providerColorMap={new Map()}
          failoverChain={[]}
          pingHistory={[40, 44, 42]}
          jitterVal={2}
          jitterMeasuring={false}
          liveTraffic={{
            whitelist_active: true,
            proxy: { down: 100, up: 50 },
            whitelist: { down: 5120, up: 2560 },
          }}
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

    expect(container.textContent).toContain('5.0 КБ/с')
    expect(container.textContent).toContain('2.5 КБ/с')
  })

  it('Servers locks rapid toggleWhitelist clicks, disables connect while switching, and preserves ignored on partial 502', async () => {
    let resolveWl!: () => void
    let resolveSwitch!: (val: { message: string }) => void
    let ignoreShouldFail = false

    const serversData: ServerInfo[] = [
      { id: 's1', name: 'Node 1', protocol: 'VLESS', host: '1.1.1.1', port: 443, ping_ms: 30, is_active: true, is_priority: false, is_whitelist: false },
      { id: 's2', name: 'Node 2', protocol: 'VLESS', host: '2.2.2.2', port: 443, ping_ms: 50, is_active: false, is_priority: false, is_whitelist: false },
      { id: 's3', name: 'Node 3', protocol: 'VLESS', host: '3.3.3.3', port: 443, ping_ms: 70, is_active: false, is_priority: false, is_whitelist: false },
    ]

    vi.spyOn(api, 'apiGet').mockImplementation(async (p: string) => {
      if (p === 'servers') return { servers: serversData }
      if (p === 'providers') return { providers: [] }
      if (p === 'ignore') {
        if (ignoreShouldFail) throw new Error('502 Bad Gateway')
        return { servers: ['s3'] }
      }
      if (p === 'traffic/poll') return { proxy: { down: 0, up: 0 }, whitelist_active: false }
      return {}
    })

    const postSpy = vi.spyOn(api, 'apiPost').mockImplementation((p: string) => {
      if (p === 'servers/whitelist') {
        return new Promise((res) => {
          resolveWl = () => res({})
        })
      }
      if (p === 'servers/switch') {
        return new Promise((res) => {
          resolveSwitch = res
        })
      }
      return Promise.resolve({})
    })

    await act(async () => {
      root.render(<Servers notify={notify} />)
    })

    // s3 is ignored initially
    expect(container.textContent).not.toContain('Node 3')

    // Partial 502 on ignore reload must preserve ignored=['s3']
    ignoreShouldFail = true
    await act(async () => {
      window.dispatchEvent(new CustomEvent('xr:refresh-status'))
    })
    expect(container.textContent).not.toContain('Node 3')

    // Rapid clicks on whitelist button for s2 must only fire 1 POST
    const wlBtns = Array.from(container.querySelectorAll('button.btn-whitelist')) as HTMLButtonElement[]
    const s2WlBtn = wlBtns[wlBtns.length - 1]
    expect(s2WlBtn).toBeDefined()

    await act(async () => {
      s2WlBtn.click()
      s2WlBtn.click()
      s2WlBtn.click()
    })

    expect(postSpy.mock.calls.filter(([p]) => p === 'servers/whitelist').length).toBe(1)
    expect(s2WlBtn.disabled).toBe(true)

    await act(async () => {
      resolveWl()
    })
    expect(s2WlBtn.disabled).toBe(false)

    // Clicking Connect on s2 disables regular Connect buttons while switching
    const connectBtn = container.querySelector('button.btn-connect') as HTMLButtonElement
    expect(connectBtn).not.toBeNull()
    expect(connectBtn.disabled).toBe(false)

    await act(async () => {
      connectBtn.click()
    })
    expect(connectBtn.disabled).toBe(true)

    await act(async () => {
      resolveSwitch({ message: 'Switched' })
    })
    expect(connectBtn.disabled).toBe(false)
  })

  it('LogsViewer shows WS disconnect badge, fetches HTTP catch-up logs?lines=100 on reconnect, and nulls onclose on unmount', async () => {
    vi.useFakeTimers()
    const sockets: Array<{
      onopen: (() => void) | null
      onmessage: ((e: { data: string }) => void) | null
      onerror: (() => void) | null
      onclose: (() => void) | null
      readyState: number
      close: ReturnType<typeof vi.fn>
    }> = []

    class MockWS {
      static OPEN = 1
      static CONNECTING = 0
      static CLOSED = 3
      readyState = 1
      onopen: (() => void) | null = null
      onmessage: ((e: { data: string }) => void) | null = null
      onerror: (() => void) | null = null
      onclose: (() => void) | null = null
      close = vi.fn(() => {
        this.readyState = 3
      })
      constructor() {
        sockets.push(this)
      }
    }
    vi.stubGlobal('WebSocket', MockWS)

    const getSpy = vi.spyOn(api, 'apiGet').mockImplementation(async (p: string) => {
      if (p === 'logs?lines=300') return { text: 'INFO initial line' }
      if (p === 'logs?lines=100') return { text: 'INFO missed line during outage' }
      return { text: '' }
    })

    await act(async () => {
      root.render(<LogsViewer notify={notify} />)
    })

    expect(sockets.length).toBe(1)
    const firstWs = sockets[0]

    // Simulate WS close -> reconnecting badge appears
    await act(async () => {
      firstWs.onclose?.()
    })
    const badge = container.querySelector('[data-testid="logs-ws-status"]')
    expect(badge).not.toBeNull()
    expect(badge?.textContent).toContain('Переподключение')

    // Advance reconnect timer -> second WS opens -> HTTP catch-up logs?lines=100 runs
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3100)
    })
    expect(sockets.length).toBe(2)

    await act(async () => {
      sockets[1].onopen?.()
    })

    expect(getSpy.mock.calls.some(([p]) => p === 'logs?lines=100')).toBe(true)
    expect(container.querySelector('[data-testid="logs-ws-status"]')).toBeNull()
    expect(container.textContent).toContain('missed line during outage')

    // Unmount must null onclose before close()
    const secondWs = sockets[1]
    await act(async () => {
      root.unmount()
    })
    expect(secondWs.onclose).toBeNull()
    expect(secondWs.close).toHaveBeenCalled()
  })

  it('ConnectionsViewer passes AbortSignal, shows stale badge on poll failure, and paginates >50 rows', async () => {
    vi.useFakeTimers()
    let failPoll = false
    let capturedSignal: AbortSignal | undefined

    const manyConns = Array.from({ length: 65 }, (_, i) => ({
      id: `conn-${i}`,
      metadata: {
        network: 'tcp',
        type: 'HTTPS',
        sourceIP: '192.168.1.10',
        destinationIP: '1.1.1.1',
        sourcePort: String(10000 + i),
        destinationPort: '443',
        host: `host${i}.example.com`,
      },
      upload: 100 + i,
      download: 200 + i,
      start: new Date().toISOString(),
      chains: ['PROXY'],
      rule: 'MATCH',
      rulePayload: '',
    }))

    vi.spyOn(api, 'apiGet').mockImplementation(async (p: string, signal?: AbortSignal) => {
      if (p === 'connections') {
        capturedSignal = signal
        if (failPoll) throw new Error('504 Gateway Timeout')
        return { connections: manyConns, downloadTotal: 10000, uploadTotal: 5000 }
      }
      if (p === 'devices') return { devices: [] }
      if (p === 'domains') return { direct: [], force: [] }
      return {}
    })

    await act(async () => {
      root.render(<ConnectionsViewer notify={notify} />)
    })

    expect(capturedSignal).toBeInstanceOf(AbortSignal)
    // Paginated to 50 rows initially
    expect(container.querySelectorAll('tbody tr').length).toBe(50)
    const showMore = container.querySelector('[data-testid="connections-show-more-btn"]') as HTMLButtonElement
    expect(showMore).not.toBeNull()

    await act(async () => {
      showMore.click()
    })
    expect(container.querySelectorAll('tbody tr').length).toBe(65)

    // Background poll fails -> stale badge shown
    failPoll = true
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2600)
    })
    expect(container.querySelector('[data-testid="connections-stale-badge"]')).not.toBeNull()

    // Recovery clears stale badge
    failPoll = false
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2600)
    })
    expect(container.querySelector('[data-testid="connections-stale-badge"]')).toBeNull()
  })

  it('RulesViewer passes AbortSignal and paginates >100 rules', async () => {
    let capturedSignal: AbortSignal | undefined
    const manyRules = Array.from({ length: 130 }, (_, i) => ({
      type: 'DOMAIN-SUFFIX',
      payload: `rule${i}.example.com`,
      proxy: 'PROXY',
    }))

    vi.spyOn(api, 'apiGet').mockImplementation(async (p: string, signal?: AbortSignal) => {
      if (p === 'rules') {
        capturedSignal = signal
        return { rules: manyRules }
      }
      return {}
    })

    await act(async () => {
      root.render(<RulesViewer notify={notify} />)
    })

    expect(capturedSignal).toBeInstanceOf(AbortSignal)
    expect(container.querySelectorAll('tbody tr').length).toBe(100)
    const showMore = container.querySelector('[data-testid="rules-show-more-btn"]') as HTMLButtonElement
    expect(showMore).not.toBeNull()

    await act(async () => {
      showMore.click()
    })
    expect(container.querySelectorAll('tbody tr').length).toBe(130)
  })

  it('TaskManager passes AbortSignal to system/processes poll and aborts on unmount', async () => {
    let capturedSignal: AbortSignal | undefined
    const snap: TaskManagerSnapshot = {
      resources: {
        cpu_total_percent: 10,
        cpu_cores: [{ core_id: 1, usage_percent: 10 }],
        memory_total_kb: 512000,
        memory_used_kb: 100000,
        memory_free_kb: 200000,
        memory_buffers_kb: 10000,
        memory_cached_kb: 100000,
        memory_available_kb: 300000,
        memory_percent: 20,
        swap_total_kb: 0,
        swap_used_kb: 0,
        load_avg_1m: 0.1,
        load_avg_5m: 0.1,
        load_avg_15m: 0.1,
        uptime_seconds: 3600,
        tasks_total: 1,
        tasks_running: 1,
        tasks_sleeping: 0,
      },
      processes: [],
    }

    vi.spyOn(api, 'apiGet').mockImplementation((p: string, signal?: AbortSignal) => {
      if (p === 'system/processes') {
        capturedSignal = signal
        return new Promise((res) => setTimeout(() => res(snap), 5000))
      }
      return Promise.resolve({})
    })

    await act(async () => {
      root.render(<TaskManager notify={notify} />)
    })

    expect(capturedSignal).toBeInstanceOf(AbortSignal)
    expect(capturedSignal?.aborted).toBe(false)

    await act(async () => {
      root.unmount()
    })
    expect(capturedSignal?.aborted).toBe(true)
  })

  it('Devices paginates >50 online devices and DeviceRow renders no duplicate hidden select', async () => {
    const manyDevices: DeviceInfo[] = Array.from({ length: 60 }, (_, i) => ({
      mac: `AA:BB:CC:DD:EE:${String(i).padStart(2, '0')}`,
      name: `Device ${i}`,
      ip: `192.168.1.${10 + i}`,
      policy: 'default',
      policy_name: 'Основная',
      online: true,
      interface: 'eth0',
      is_current_device: i === 0,
      rxbytes: 1000,
      txbytes: 500,
      speed_limit_kbps: 0,
      current_server: 'default',
    }))

    vi.spyOn(api, 'apiGet').mockImplementation(async (p: string) => {
      if (p === 'devices') return { devices: manyDevices, policies: [{ id: 'default', name: 'Основная' }] }
      if (p === 'servers') return { servers: [{ id: 'nl1', name: 'NL 1', protocol: 'VLESS', host: '1.1.1.1', port: 443, ping_ms: 20, is_active: true }] }
      if (p === 'routing') return { assignments: [] }
      if (p === 'device-routing') return { devices: {}, failover: false }
      if (p === 'devices/traffic') return { devices: {}, download_total: 0, upload_total: 0 }
      if (p === 'zapret/status') return { enabled: true, device_mode: 'all_except_excluded', excluded_devices: [], included_devices: [] }
      if (p === 'gaming/status') return { enabled: false, devices: [] }
      if (p === 'whitelist') return { enabled: false, devices: [], providers: [] }
      return {}
    })

    await act(async () => {
      root.render(<Devices notify={notify} />)
    })

    const rows = container.querySelectorAll('tbody tr.device-row')
    expect(rows.length).toBe(50)
    // Each row must have exactly 2 <select class="device-select"> (policy + server), not 3
    expect(rows[0].querySelectorAll('select.device-select').length).toBe(2)

    const showMore = container.querySelector('[data-testid="devices-show-more-online"]') as HTMLButtonElement
    expect(showMore).not.toBeNull()

    await act(async () => {
      showMore.click()
    })
    expect(container.querySelectorAll('tbody tr.device-row').length).toBe(60)
  })

  it('CSS files use composited 60 FPS animations and tabular-nums/min-width for CLS stability', () => {
    const baseHeader = readRepoFile('frontend/src/styles/base-header.css')
    const statusPulse = baseHeader.match(/@keyframes status-pulse-degraded\s*\{[\s\S]*?\n\}/)?.[0] || ''
    expect(statusPulse).toContain('opacity')
    expect(statusPulse).not.toContain('box-shadow')
    expect(statusPulse).not.toContain('border-color')

    const shimmer = baseHeader.match(/@keyframes shimmer\s*\{[\s\S]*?\n\}/)?.[0] || ''
    expect(shimmer).toContain('translateX')
    expect(shimmer).not.toContain('background-position')

    expect(baseHeader).not.toMatch(/transition:\s*width\b/)
    expect(baseHeader).not.toMatch(/transition:\s*height\b/)

    const tiles = readRepoFile('frontend/src/styles/telemetry-graph-tiles.css')
    expect(tiles).toMatch(/\.traffic-badge\s+\.badge-val\s*\{[\s\S]*?min-width:\s*72px;/)

    const styles = readRepoFile('frontend/src/styles.css')
    expect(styles).toMatch(/\.ping\s*\{[\s\S]*?min-width:\s*50px;[\s\S]*?font-variant-numeric:\s*tabular-nums;/)
    expect(styles).not.toMatch(/transition:\s*grid-template-rows\b/)

    const deviceRow = readRepoFile('frontend/src/components/DeviceRow.tsx')
    expect(deviceRow).not.toContain("transition: 'all ")
  })
})
