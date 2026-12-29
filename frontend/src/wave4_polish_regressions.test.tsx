import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import fs from 'node:fs'
import path from 'node:path'
import * as api from './api'
import {
  apiDelete,
  apiGet,
  apiPut,
  checkVkTurnLinks,
  deleteVkTurnProfile,
  getVkTurnStatus,
  testVkTurnSubnets,
} from './api'
import {
  fmtBytes,
  fmtSpeed,
  pingClass,
  type AghStatus,
  type DeviceInfo,
} from './types'
import { getSignalBarsInfo } from './utils/serversLayout'
import {
  calcJitter,
  loadDashPingHistory,
  loadServerPingHistory,
  saveDashPingHistory,
} from './utils/jitter'
import { HelpTip } from './components/ui/HelpTip'
import DeviceRow from './components/DeviceRow'
import Settings from './components/Settings'
import AdGuard from './components/AdGuard'
import { MultiWanWidget } from './components/MultiWanWidget'
import {
  makeAppSettings,
  makeStatusInfo,
  makeTaskManagerSnapshot,
} from './test/fixtures'

function walkProductionTsFiles(dir: string, acc: string[] = []): string[] {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name)
    if (entry.isDirectory()) {
      walkProductionTsFiles(full, acc)
    } else if (
      (entry.name.endsWith('.ts') || entry.name.endsWith('.tsx')) &&
      !entry.name.includes('.test.') &&
      !entry.name.endsWith('.d.ts')
    ) {
      acc.push(full)
    }
  }
  return acc
}

describe('Wave 4 Frontend Polish & Hygiene Regressions', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.restoreAllMocks()
    localStorage.clear()
    sessionStorage.clear()
  })

  afterEach(() => {
    if (root) {
      act(() => {
        root?.unmount()
      })
      root = null
    }
    container?.remove()
    container = null
    vi.useRealTimers()
  })

  it('React 18 act environment flag is globally configured in setup.ts', () => {
    expect((globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT).toBe(true)
  })

  it('BUG-202: MultiWanWidget skips polling while document.hidden is true, prevents overlap, and aborts on unmount', async () => {
    vi.useFakeTimers()
    const hiddenSpy = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true)
    const signals: AbortSignal[] = []
    const getSpy = vi.spyOn(api, 'apiGet').mockImplementation((_path, signal) => {
      if (signal) signals.push(signal)
      return new Promise(() => {})
    })

    await act(async () => {
      root?.render(<MultiWanWidget />)
    })
    await act(async () => {
      vi.advanceTimersByTime(12000)
    })
    expect(getSpy).not.toHaveBeenCalled()

    hiddenSpy.mockReturnValue(false)
    await act(async () => {
      vi.advanceTimersByTime(4000)
    })
    expect(getSpy).toHaveBeenCalledTimes(1)
    expect(signals.length).toBe(1)

    // In-flight guard: next 4s tick does not overlap while request is pending
    await act(async () => {
      vi.advanceTimersByTime(4000)
    })
    expect(getSpy).toHaveBeenCalledTimes(1)
    expect(signals[0].aborted).toBe(false)

    await act(async () => {
      root?.unmount()
    })
    root = null
    expect(signals[0].aborted).toBe(true)
  })

  it('BUG-203: DeviceRow SpeedCell clear button prevents mousedown blur race and fires applySpeed once with 0', async () => {
    const applySpeed = vi.fn()
    const device: DeviceInfo = {
      mac: 'AA:BB:CC:DD:EE:FF',
      name: 'Laptop',
      ip: '192.168.1.50',
      policy: 'default',
      policy_name: 'Default',
      online: true,
      interface: 'Bridge0',
      is_current_device: false,
      rxbytes: 0,
      txbytes: 0,
      speed_limit_kbps: 10240,
      current_server: 'default',
    }

    await act(async () => {
      root?.render(
        <table>
          <tbody>
            <DeviceRow
              d={device}
              policies={[{ id: 'default', name: 'Default', is_default: true }]}
              servers={[]}
              devFailover={false}
              busy={false}
              selected={false}
              onToggleSelect={vi.fn()}
              applyPolicy={vi.fn()}
              applySpeed={applySpeed}
              applyServer={vi.fn()}
              serverLabel={(id) => id}
              openDrModal={vi.fn()}
            />
          </tbody>
        </table>,
      )
    })

    const clearBtn = container?.querySelector('.device-speed-clear-btn') as HTMLButtonElement | null
    expect(clearBtn).toBeTruthy()

    const mouseDownEvent = new MouseEvent('mousedown', { bubbles: true, cancelable: true })
    await act(async () => {
      clearBtn!.dispatchEvent(mouseDownEvent)
      clearBtn!.click()
    })

    expect(mouseDownEvent.defaultPrevented).toBe(true)
    expect(applySpeed).toHaveBeenCalledTimes(1)
    expect(applySpeed).toHaveBeenCalledWith(['AA:BB:CC:DD:EE:FF'], 0)
  })

  it('BUG-204: Settings pauses 1.8s status refresh when document.hidden is true', async () => {
    vi.useFakeTimers()
    const hiddenSpy = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true)
    const refreshMock = vi.fn()
    vi.spyOn(api, 'apiGet').mockImplementation(async (p: string) => {
      if (p === 'settings') return makeAppSettings()
      if (p === 'servers') return { servers: [], providers: [] }
      if (p === 'backups') return { backups: [], dir: '/opt/etc/xkeen-route/backups' }
      return {}
    })

    await act(async () => {
      root?.render(<Settings notify={vi.fn()} refresh={refreshMock} />)
    })

    await act(async () => {
      vi.advanceTimersByTime(5400)
    })
    expect(refreshMock).not.toHaveBeenCalled()

    hiddenSpy.mockReturnValue(false)
    await act(async () => {
      vi.advanceTimersByTime(1800)
    })
    expect(refreshMock).toHaveBeenCalledTimes(1)
  })

  it('BUG-208: AghStatus DTO includes iptables_active & watchdog and AdGuard honors iptables_active=false', async () => {
    const aghPayload: AghStatus = {
      running: true,
      version: 'v0.107.52',
      protection_enabled: true,
      dns_addresses: ['127.0.0.1'],
      dns_port: 5353,
      http_port: 3000,
      language: 'ru',
      iptables_active: false,
      watchdog: { enabled: true, adblock_enabled: true, dns_port: 5353 },
    }
    expect(aghPayload.iptables_active).toBe(false)
    expect(aghPayload.watchdog?.dns_port).toBe(5353)

    vi.spyOn(api, 'apiGet').mockImplementation(async (p: string) => {
      if (p.includes('adguard/status')) return aghPayload
      if (p.includes('adguard/diagnostics')) {
        return {
          status: aghPayload,
          health: {
            process_alive: true,
            api_ok: true,
            api_latency_ms: 5,
            dns_listener_ok: true,
            loop_risk: false,
          },
          iptables_redirect_active: false,
          dns_port: 5353,
          warnings: [],
          recommendations: [],
        }
      }
      if (p.includes('adguard/stats')) {
        return {
          num_dns_queries: 0,
          num_blocked_filtering: 0,
          avg_processing_time: 0,
          top_queried_domains: [],
          top_blocked_domains: [],
          top_clients: [],
          dns_queries: [],
          blocked_filtering: [],
        }
      }
      if (p.includes('adguard/config')) {
        return {
          enabled: true,
          host: '127.0.0.1',
          http_port: 3000,
          dns_port: 5353,
          integration_mode: 'managed',
          upstream_dns: [],
          failsafe_rollback: true,
          config_path: '/opt/etc/AdGuardHome/AdGuardHome.yaml',
        }
      }
      return {}
    })
    const postSpy = vi.spyOn(api, 'apiPost').mockResolvedValue({ enabled: true })

    await act(async () => {
      root?.render(<AdGuard notify={vi.fn()} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    const toggleBtn = container?.querySelector('[data-testid="adguard-protection-toggle"]') as HTMLButtonElement | null
    expect(toggleBtn).toBeTruthy()
    await act(async () => {
      toggleBtn!.click()
      await Promise.resolve()
    })
    // Because iptables_active === false, effectiveActive is false -> clicking toggle must enable (true)
    expect(postSpy).toHaveBeenCalledWith('/adguard/protection', { enabled: true })
  })

  it('BUG-209: strict test fixtures build valid DTOs and refactored test files contain zero as any / as never', () => {
    const st = makeStatusInfo()
    expect(st.service_running).toBe(true)
    expect(st.active_server?.id).toBe('srv_main_vps')
    const snap = makeTaskManagerSnapshot()
    expect(snap.resources.memory_total_kb).toBe(102400)
    expect(snap.processes.length).toBe(1)

    const srcDir = path.resolve(__dirname)
    const refactored = [
      'components/Dashboard.test.tsx',
      'ui_ux_regression_fixes.test.tsx',
      'components/ConflictPairs.test.tsx',
      'components/MultiWanWidget.test.tsx',
      'components/settings/MultiWanCard.test.tsx',
      'components/settings/SecurityCard.test.tsx',
      'components/Servers.subscriptions.test.tsx',
    ]
    for (const rel of refactored) {
      const content = fs.readFileSync(path.join(srcDir, rel), 'utf8')
      expect(content, `${rel} should not use as any / as never`).not.toMatch(/\bas\s+(any|never)\b|:\s*any\b/)
    }
  })

  it('BUG-223: formatters, signal bars, calcJitter and ping history sanitize NaN/Infinity/negative values', () => {
    expect(pingClass(Number.NaN)).toBe('ping-none')
    expect(pingClass(Number.POSITIVE_INFINITY)).toBe('ping-none')
    expect(pingClass(-10)).toBe('ping-none')

    expect(fmtBytes(Number.NaN)).toBe('0 Б')
    expect(fmtBytes(-5)).toBe('0 Б')
    expect(fmtBytes(Number.POSITIVE_INFINITY)).toBe('0 Б')

    expect(fmtSpeed(Number.NaN)).toBe('—')
    expect(fmtSpeed(Number.POSITIVE_INFINITY)).toBe('—')
    expect(fmtSpeed(-100)).toBe('—')

    expect(getSignalBarsInfo(Number.NaN)).toEqual({ active: 0, status: 'timeout' })
    expect(getSignalBarsInfo(Number.POSITIVE_INFINITY)).toEqual({ active: 0, status: 'timeout' })
    expect(getSignalBarsInfo(-1)).toEqual({ active: 0, status: 'timeout' })

    expect(calcJitter([10, Number.NaN, 20, Number.POSITIVE_INFINITY, -5])).toBe(10)
    expect(calcJitter([Number.NaN, Number.NaN])).toBe(0)

    sessionStorage.setItem('xr_pings_bad', JSON.stringify([15, null, 'x', -3, 25]))
    expect(loadServerPingHistory('bad')).toEqual([15, 25])

    localStorage.setItem(
      'xr_dash_pings_bad',
      JSON.stringify([{ ms: 40, ok: true }, { ms: 'bad', ok: true }, { ms: -1, ok: false }, { ms: 60, ok: false }]),
    )
    expect(loadDashPingHistory('bad')).toEqual([
      { ms: 40, ok: true },
      { ms: 60, ok: false },
    ])

    const bigHistory = Array.from({ length: 200 }, (_, i) => ({ ms: i + 1, ok: true }))
    saveDashPingHistory('cap_srv', bigHistory)
    expect(loadDashPingHistory('cap_srv').length).toBe(120)
    expect(localStorage.getItem('xr_dash_pings_cap_srv')).not.toBeNull()
    expect(sessionStorage.getItem('xr_dash_pings_cap_srv')).toBeNull()
  })

  it('BUG-224: HelpTip throttles multiple scroll events into a single requestAnimationFrame reposition', async () => {
    const rafCallbacks: FrameRequestCallback[] = []
    const rafSpy = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb)
      return rafCallbacks.length
    })
    const cancelSpy = vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => {})

    await act(async () => {
      root?.render(<HelpTip text="Подсказка теста" />)
    })

    const btn = container?.querySelector('button.hig-helptip-btn') as HTMLButtonElement | null
    expect(btn).toBeTruthy()
    await act(async () => {
      btn!.click()
    })

    rafCallbacks.length = 0
    rafSpy.mockClear()

    await act(async () => {
      window.dispatchEvent(new Event('scroll'))
      window.dispatchEvent(new Event('scroll'))
      window.dispatchEvent(new Event('scroll'))
    })

    expect(rafSpy).toHaveBeenCalledTimes(1)

    await act(async () => {
      rafCallbacks[0]?.(16)
    })

    await act(async () => {
      window.dispatchEvent(new Event('scroll'))
      root?.unmount()
    })
    root = null
    expect(cancelSpy).toHaveBeenCalled()
  })

  it('BUG-228: apiDelete omits Content-Type without body, apiFetch accepts mixed-case Content-Type, and vkturn wrappers forward AbortSignal', async () => {
    const fetchSpy = vi.fn().mockImplementation(async (_url: string, init?: RequestInit) => {
      if (init?.signal?.aborted) {
        throw new DOMException('Aborted', 'AbortError')
      }
      return new Response(JSON.stringify({ success: true, data: { ok: true } }), {
        status: 200,
        headers: { 'Content-Type': 'Application/JSON; charset=utf-8' },
      })
    })
    vi.stubGlobal('fetch', fetchSpy)

    // 1. Mixed-case Content-Type accepted
    const getRes = await apiGet<{ ok: boolean }>('custom/ping')
    expect(getRes.ok).toBe(true)

    // 2. apiDelete without body omits Content-Type
    await apiDelete('custom/item/1')
    const deleteInitNoBody = fetchSpy.mock.calls[1]?.[1] as RequestInit
    const deleteHeadersNoBody = new Headers(deleteInitNoBody.headers)
    expect(deleteHeadersNoBody.has('content-type')).toBe(false)

    // 3. apiDelete with body sets Content-Type
    await apiDelete('custom/item/2', { force: true })
    const deleteInitWithBody = fetchSpy.mock.calls[2]?.[1] as RequestInit
    const deleteHeadersWithBody = new Headers(deleteInitWithBody.headers)
    expect(deleteHeadersWithBody.get('content-type')).toBe('application/json')

    // 4. apiPut, apiDelete, and vkturn/* wrappers forward AbortSignal
    const ctrl = new AbortController()
    ctrl.abort()
    await expect(apiPut('custom/item/3', { x: 1 }, ctrl.signal)).rejects.toThrow()
    await expect(apiDelete('custom/item/3', undefined, ctrl.signal)).rejects.toThrow()
    await expect(getVkTurnStatus(ctrl.signal)).rejects.toThrow()
    await expect(testVkTurnSubnets(ctrl.signal)).rejects.toThrow()
    await expect(checkVkTurnLinks(['https://vk.com/call/join/test'], ctrl.signal)).rejects.toThrow()
    await expect(deleteVkTurnProfile('p1', ctrl.signal)).rejects.toThrow()
  })

  it('Wave 4 hygiene: zero remaining `: any` or `as any` in frontend/src production files', () => {
    const srcDir = path.resolve(__dirname)
    const prodFiles = walkProductionTsFiles(srcDir)
    expect(prodFiles.length).toBeGreaterThan(20)
    const offenders: string[] = []
    const anyRe = /(:\s*any\b|\bas\s+any\b|<any>|,\s*any\b)/
    for (const file of prodFiles) {
      const lines = fs.readFileSync(file, 'utf8').split(/\r?\n/)
      lines.forEach((line, idx) => {
        if (anyRe.test(line)) {
          offenders.push(`${path.relative(srcDir, file)}:${idx + 1}: ${line.trim()}`)
        }
      })
    }
    expect(offenders).toEqual([])
  })
})
