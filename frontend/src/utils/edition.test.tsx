// @vitest-environment happy-dom
import { describe, it, expect, vi, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import Header from '../components/Header'
import Dashboard from '../components/Dashboard'
import { isLiteEdition } from './edition'
import type { StatusInfo } from '../types'

vi.mock('../api', () => ({
  apiGet: vi.fn((path: string) => {
    if (path === 'update/check') return Promise.resolve({ update_available: false, latest: 'v1.17.1', notes: [] })
    if (path === 'mihomo/releases?light=1') return Promise.resolve({ current_version: 'v1.19.34', latest_version: 'v1.19.34' })
    if (path === 'system/metrics') return Promise.resolve({ cpu_percent: 5, memory_used_mb: 120, memory_total_mb: 512 })
    if (path === 'failover/events') return Promise.resolve({ events: [] })
    if (path === 'devices') return Promise.resolve({ devices: [] })
    if (path === 'providers') return Promise.resolve({ providers: [] })
    if (path === 'servers') return Promise.resolve({ servers: [] })
    if (path === 'traffic/poll') return Promise.resolve({})
    return Promise.resolve({})
  }),
  apiPost: vi.fn(() => Promise.resolve({})),
  apiPut: vi.fn(() => Promise.resolve({})),
  runWhitelistDetectorCheck: vi.fn(() => Promise.resolve({})),
  detectWhitelistServers: vi.fn(() => Promise.resolve({})),
  applyDetectedWhitelistServers: vi.fn(() => Promise.resolve({})),
}))

function makeLiteStatus(zapretInstalled = false): StatusInfo {
  return {
    version: 'v1.17.1',
    edition: 'lite',
    flash_safe_mode: true,
    service_running: true,
    service_stopped: false,
    config_path: '/opt/etc/xkeen-route/config.json',
    router: { model: 'KN-1010' },
    mihomo_version: 'v1.19.34',
    zapret: {
      engine: 'v2',
      version: '72.0',
      label: 'Zapret 2',
      installed: zapretInstalled,
      running: false,
      update_available: false,
    },
    active_server: null,
    mihomo: { host: '127.0.0.1', port: 9090 },
    rci: { host: '192.168.1.1', port: 79 },
    failover: {
      enabled: true,
      ping_threshold_ms: 800,
      priority_server: '',
      auto_restore_priority: true,
      interval_secs: 15,
    },
    refresh_interval_sec: 5,
  }
}

describe('Lite edition UI', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null

  afterEach(async () => {
    if (root) {
      await act(async () => {
        root!.unmount()
      })
      root = null
    }
    if (container) {
      container.remove()
      container = null
    }
    vi.useRealTimers()
  })

  it('detects lite edition from status fields', () => {
    expect(isLiteEdition(null)).toBe(false)
    expect(isLiteEdition({ ...makeLiteStatus(), edition: 'full', flash_safe_mode: false })).toBe(false)
    expect(isLiteEdition(makeLiteStatus())).toBe(true)
    expect(isLiteEdition({ ...makeLiteStatus(), edition: 'full', flash_safe_mode: true })).toBe(true)
  })

  it('renders LITE badge in Header and hides uninstalled Zapret pill', async () => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    await act(async () => {
      root!.render(
        <Header
          status={makeLiteStatus(false)}
          notify={vi.fn()}
          refresh={vi.fn().mockResolvedValue(undefined)}
          onSwitchTab={vi.fn()}
        />
      )
    })

    expect(container.querySelector('[data-testid="header-lite-badge"]')?.textContent).toBe('LITE')
    expect(container.querySelector('[data-testid="header-zapret-pill"]')).toBeNull()
  })

  it('hides AdGuard button and Swap banner on Dashboard in Lite mode', async () => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    await act(async () => {
      root!.render(
        <Dashboard
          status={makeLiteStatus(false)}
          notify={vi.fn()}
        />
      )
    })

    expect(container.querySelector('[data-testid="dashboard-adguard-btn"]')).toBeNull()
    expect(container.querySelector('[data-testid="swap-recommendation-banner"]')).toBeNull()
  })
})
