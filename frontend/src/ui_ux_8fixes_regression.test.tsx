import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import * as api from './api'
import Servers from './components/Servers'
import Dashboard from './components/Dashboard'
import Devices from './components/Devices'
import Gaming from './components/Gaming'
import ShareNodeModal from './components/ShareNodeModal'
import { GamingPresetsSection } from './components/gaming/GamingPresetsSection'
import type { GamingConfig, ServerInfo } from './types'

// @ts-ignore
globalThis.IS_REACT_ACT_ENVIRONMENT = true

describe('UI/UX 8 Fixes Anti-Regression Suite', () => {
  let container: HTMLDivElement
  let root: ReturnType<typeof createRoot>

  beforeEach(() => {
    localStorage.clear()
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
  })

  afterEach(async () => {
    await act(async () => {
      root.unmount()
    })
    container.remove()
    vi.restoreAllMocks()
    localStorage.clear()
  })

  it('Servers: omits Flow filter, Flow OK badges, and "Исправить имена" button', async () => {
    const mockServers: ServerInfo[] = [
      {
        id: 'us-1',
        name: '🇺🇸 US Los Angeles',
        protocol: 'VLESS',
        host: '1.2.3.4',
        ping_ms: 42,
        is_active: true,
        is_pool: false,
      } as ServerInfo,
    ]
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'servers') return { servers: mockServers, failover_chain: [] } as any
      if (path === 'providers') return { providers: [] } as any
      if (path === 'servers/ignore') return { ignored: [] } as any
      if (path === 'traffic') return { down: 0, up: 0 } as any
      return {} as any
    })

    await act(async () => {
      root.render(<Servers notify={vi.fn()} />)
    })
    await act(async () => {
      await Promise.resolve()
      await Promise.resolve()
    })

    const text = container.textContent || ''
    expect(text).not.toContain('Flow OK')
    expect(text).not.toContain('Flow Блок')
    expect(text).not.toContain('🟢 Flow')
    expect(text).not.toContain('✨ Flow')
    expect(text).not.toContain('Исправить имена')
  })

  it('Dashboard: does not duplicate "Ошибка переключения" prefix on AdGuard toggle error', async () => {
    const notifyMock = vi.fn()
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'adguard/status') {
        return { running: false, protection_enabled: false, dns_queries: 0, blocked_filtering: 0, iptables_active: false } as any
      }
      return {} as any
    })
    vi.spyOn(api, 'apiPost').mockImplementation(async (path: string) => {
      if (path === 'adblock/toggle') {
        throw new Error('Ошибка переключения защиты AdGuard: порт 5353 занят')
      }
      return {} as any
    })

    await act(async () => {
      root.render(<Dashboard notify={notifyMock} status={{ adblock_enabled: false } as any} />)
    })
    await act(async () => {
      await Promise.resolve()
      await Promise.resolve()
    })

    const adguardBtn = container.querySelector('[data-testid="dashboard-adguard-btn"]') as HTMLElement | null
    expect(adguardBtn).toBeTruthy()

    await act(async () => {
      adguardBtn!.click()
      await Promise.resolve()
    })

    const errCall = notifyMock.mock.calls.find((c) => c[1] === true)
    expect(errCall).toBeTruthy()
    const msg = String(errCall![0])
    expect(msg).toContain('Ошибка переключения защиты AdGuard: порт 5353 занят')
    expect(msg).not.toContain('Ошибка переключения AdGuard: Ошибка переключения')
  })

  it('GamingPresetsSection: highlights at most one btn-primary when disabled', async () => {
    const cfg: GamingConfig = {
      enabled: false,
      mode: 'bypass_ru',
      devices: [],
      target_server: 'Fastest',
    } as any

    await act(async () => {
      root.render(
        <GamingPresetsSection
          cfg={cfg}
          toggling={false}
          handleModeChange={vi.fn()}
          handleToggle={vi.fn()}
        />
      )
    })

    const primaryBtns = container.querySelectorAll('button.btn-primary')
    const secondaryBtns = container.querySelectorAll('button.btn-secondary')
    expect(primaryBtns.length).toBe(1)
    expect(secondaryBtns.length).toBe(2)
  })

  it('Gaming: replaces bulky ⚪ emoji in disabled status badge and IPv6 row with CSS dot', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'gaming/status') {
        return {
          config: { enabled: false, mode: 'bypass_ru', devices: [], platforms: {}, target_server: 'Fastest' },
          active: false,
          tcp_interception: true,
          udp_interception: true,
          ipv6_status: { active: false },
          connections: [],
        } as any
      }
      if (path === 'devices') return { devices: [] } as any
      if (path === 'servers') return { servers: [] } as any
      return {} as any
    })

    await act(async () => {
      root.render(<Gaming notify={vi.fn()} />)
    })
    await act(async () => {
      await Promise.resolve()
      await Promise.resolve()
    })

    const text = container.textContent || ''
    expect(text).toContain('ОТКЛЮЧЕН')
    expect(text).toContain('Не используется')
    expect(text).not.toContain('⚪')
  })

  it('Devices: colgroup columns Zapret >= 106px, Игры >= 106px, БС >= 92px to prevent button overlap', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'devices') {
        return {
          devices: [
            {
              mac: 'AA:BB:CC:DD:EE:01',
              ip: '192.168.1.50',
              name: 'TestPC',
              online: true,
              policy: 'Policy0',
            },
          ],
          policies: [{ id: 'Policy0', name: 'XKeen' }],
        } as any
      }
      return {} as any
    })

    await act(async () => {
      root.render(<Devices notify={vi.fn()} />)
    })
    await act(async () => {
      await Promise.resolve()
      await Promise.resolve()
    })

    const cols = Array.from(container.querySelectorAll('table.devices-main-table colgroup col'))
    expect(cols.length).toBe(11)
    const parsePx = (el: Element) => parseInt((el as HTMLElement).style.width || '0', 10)
    expect(parsePx(cols[7])).toBeGreaterThanOrEqual(106) // Zapret
    expect(parsePx(cols[8])).toBeGreaterThanOrEqual(106) // Игры
    expect(parsePx(cols[9])).toBeGreaterThanOrEqual(92)  // БС
  })

  it('ShareNodeModal: renders 196x196 QR image without exceeding grid column width', async () => {
    vi.spyOn(api, 'apiGet').mockResolvedValue({
      link: 'vless://00000000-0000-0000-0000-000000000000@1.2.3.4:443#TestNode',
      is_placeholder: true,
    } as any)

    await act(async () => {
      root.render(
        <ShareNodeModal
          isOpen={true}
          server={{ id: 'n1', name: 'TestNode', protocol: 'VLESS', host: '1.2.3.4', ping_ms: 30, is_active: false } as any}
          onClose={vi.fn()}
          notify={vi.fn()}
        />
      )
    })
    await act(async () => {
      await Promise.resolve()
      await Promise.resolve()
    })

    const img = container.querySelector('img.share-qr-img') as HTMLImageElement | null
    expect(img).not.toBeNull()
    expect(img!.getAttribute('width')).toBe('196')
    expect(img!.getAttribute('height')).toBe('196')
  })
})
