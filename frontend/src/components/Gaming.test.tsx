import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import Gaming from './Gaming'
import * as api from '../api'
import type { GamingStatus } from '../types'

// @ts-ignore
globalThis.IS_REACT_ACT_ENVIRONMENT = true

const mockStatus: GamingStatus = {
  config: {
    enabled: true,
    mode: 'compatibility',
    target_server: 'Fastest',
    devices: [
      {
        mac: '00:11:22:33:44:55',
        ip: '192.168.2.115',
        ipv6: ['2001:db8::10'],
        name: 'Gaming-PC',
        enabled: true,
      },
    ],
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
    custom_domains: ['mygame.net'],
  },
  active_server: 'Finland-Fastest',
  domains_count: 35,
  is_active: true,
  tunnel_status: {
    target: 'Fastest',
    active_node: 'Finland-Fastest',
    reachable: true,
    latency_ms: 38,
  },
  tcp_interception: true,
  udp_interception: true,
  ipv6_status: {
    supported: true,
    active: true,
    addresses: ['2001:db8::10'],
  },
  active_device: {
    mac: '00:11:22:33:44:55',
    ip: '192.168.2.115',
    ipv6: ['2001:db8::10'],
    name: 'Gaming-PC',
    enabled: true,
  },
  real_connections: [
    {
      id: 'conn-1',
      host: 'valve102.steamserver.net',
      destination: '162.254.192.1:27015',
      network: 'UDP',
      chains: ['🎮 Gaming', 'Finland-Fastest'],
      rule: 'SRC-IP-CIDR',
      download: 1048576,
      upload: 524288,
    },
    {
      id: 'conn-2',
      host: 'discord.media',
      destination: '66.22.244.1:50001',
      network: 'UDP',
      chains: ['🎮 Gaming'],
      rule: 'SRC-IP-CIDR',
      download: 2097152,
      upload: 1048576,
    },
  ],
}

describe('Gaming Component', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.restoreAllMocks()
  })

  afterEach(() => {
    if (root && container) {
      act(() => {
        root!.unmount()
      })
      container.remove()
    }
  })

  it('renders Gaming component with active status, platforms, and server selector', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') {
        return Promise.resolve(mockStatus)
      }
      if (path === 'servers') {
        return Promise.resolve({
          proxies: [
            { id: 'Finland-Fastest', name: 'Finland VLESS', ping_ms: 38 },
            { id: 'Germany-Node', name: 'Germany Shadowsocks', ping_ms: 55 },
          ],
        })
      }
      if (path === 'devices') {
        return Promise.resolve({
          devices: [
            {
              mac: '00:11:22:33:44:55',
              name: 'Gaming-PC',
              ip: '192.168.2.115',
              ipv6: ['2001:db8::10'],
              policy: 'default',
              policy_name: 'Политика по умолчанию',
              online: true,
              interface: 'Bridge0',
              is_current_device: true,
              rxbytes: 0,
              txbytes: 0,
              speed_limit_kbps: 0,
              current_server: 'Finland-Fastest',
            },
          ],
        })
      }
      return Promise.reject(new Error('not mocked'))
    })

    const notify = vi.fn()

    await act(async () => {
      root!.render(<Gaming notify={notify} />)
    })

    expect(container?.innerHTML).toContain('Игровой режим (Gaming Mode)')
    expect(container?.innerHTML).toContain('АКТИВЕН')
    expect(container?.innerHTML).toContain('Discord')
    expect(container?.innerHTML).toContain('Steam')
    expect(container?.innerHTML).toContain('Xbox Live &amp; Game Pass')
    expect(container?.innerHTML).toContain('Fix 0x80a40401')
    expect(container?.innerHTML).toContain('Supercell / Brawl Stars')
    expect(container?.innerHTML).toContain('PlayStation Network (PSN)')
    expect(container?.innerHTML).toContain('Battle.net / Blizzard')
    expect(container?.innerHTML).toContain('EA App / Origin')
    expect(container?.innerHTML).toContain('Finland-Fastest')
  })

  it('calls apiPost when toggling gaming mode', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') {
        return Promise.resolve(mockStatus)
      }
      if (path === 'servers') {
        return Promise.resolve({ proxies: [] })
      }
      if (path === 'devices') {
        return Promise.resolve({ devices: [] })
      }
      return Promise.reject(new Error('not mocked'))
    })

    const postSpy = vi.spyOn(api, 'apiPost').mockResolvedValue({ enabled: false })
    const notify = vi.fn()

    await act(async () => {
      root!.render(<Gaming notify={notify} />)
    })

    const toggleBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Выключить')
    )
    expect(toggleBtn).toBeDefined()

    await act(async () => {
      toggleBtn?.click()
    })

    expect(postSpy).toHaveBeenCalledWith('gaming/toggle', {
      enabled: false,
      mode: 'compatibility',
      device_mac: '00:11:22:33:44:55',
      device_ip: '192.168.2.115',
      device_name: 'Gaming-PC',
      target_server: 'Fastest',
    })
    expect(notify).toHaveBeenCalledWith('⚪ Игровой режим выключен')
  })

  it('runs ping test when ping button is clicked', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') {
        return Promise.resolve(mockStatus)
      }
      if (path === 'servers') {
        return Promise.resolve({ proxies: [] })
      }
      if (path === 'devices') {
        return Promise.resolve({ devices: [] })
      }
      return Promise.reject(new Error('not mocked'))
    })

    const pingSpy = vi.spyOn(api, 'apiPost').mockImplementation((path: string) => {
      if (path === 'gaming/ping') {
        return Promise.resolve({
          results: [
            { name: 'Steam', host: 'steamcommunity.com', ping_ms: 32, available: true },
            { name: 'Discord', host: 'discord.com', ping_ms: 28, available: true },
          ],
        })
      }
      return Promise.resolve({})
    })

    const notify = vi.fn()

    await act(async () => {
      root!.render(<Gaming notify={notify} />)
    })

    const pingBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Замерить пинг')
    )
    expect(pingBtn).toBeDefined()

    await act(async () => {
      pingBtn?.click()
    })

    expect(pingSpy).toHaveBeenCalledWith('gaming/ping', {})
    expect(container?.innerHTML).toContain('steamcommunity.com')
    expect(container?.innerHTML).toContain('32 ms')
  })

  it('renders "Включить совместимость" button when disabled and passes device_mac to toggle', async () => {
    const disabledStatus: GamingStatus = {
      ...mockStatus,
      config: {
        ...mockStatus.config,
        enabled: false,
        mode: 'compatibility',
        devices: [],
      },
      active_device: null,
      is_active: false,
    }

    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') return Promise.resolve(disabledStatus)
      if (path === 'servers') return Promise.resolve({ proxies: [] })
      if (path === 'devices') {
        return Promise.resolve({
          devices: [
            {
              mac: 'aa:bb:cc:dd:ee:ff',
              name: 'My-Console',
              ip: '192.168.2.200',
              policy: 'default',
              policy_name: '',
              online: true,
              interface: 'br0',
              is_current_device: true,
              rxbytes: 0,
              txbytes: 0,
              speed_limit_kbps: 0,
              current_server: '',
            },
          ],
        })
      }
      return Promise.reject(new Error('not mocked'))
    })

    const postSpy = vi.spyOn(api, 'apiPost').mockResolvedValue({ enabled: true })
    const notify = vi.fn()

    await act(async () => {
      root!.render(<Gaming notify={notify} />)
    })

    const enableCompatBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Включить совместимость')
    )
    expect(enableCompatBtn).toBeDefined()

    await act(async () => {
      enableCompatBtn?.click()
    })

    expect(postSpy).toHaveBeenCalledWith('gaming/toggle', {
      enabled: true,
      mode: 'compatibility',
      device_mac: 'aa:bb:cc:dd:ee:ff',
      device_ip: '192.168.2.200',
      device_name: 'My-Console',
      target_server: 'Fastest',
    })
  })

  it('displays warning that known services mode does not cover unknown games', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') return Promise.resolve(mockStatus)
      if (path === 'servers') return Promise.resolve({ proxies: [] })
      if (path === 'devices') return Promise.resolve({ devices: [] })
      return Promise.reject(new Error('not mocked'))
    })

    await act(async () => {
      root!.render(<Gaming notify={vi.fn()} />)
    })

    expect(container?.innerHTML).toContain('не охватывает неизвестные игры')
    expect(container?.innerHTML).toContain('category-games')
  })

  it('displays verified TCP/UDP interception, IPv6, and real connections through Mihomo', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') return Promise.resolve(mockStatus)
      if (path === 'servers') return Promise.resolve({ proxies: [] })
      if (path === 'devices') return Promise.resolve({ devices: [] })
      return Promise.reject(new Error('not mocked'))
    })

    await act(async () => {
      root!.render(<Gaming notify={vi.fn()} />)
    })

    expect(container?.innerHTML).toContain('TCP: ✓ OK')
    expect(container?.innerHTML).toContain('UDP: ✓ OK')
    expect(container?.innerHTML).toContain('IPv6 маршрут')
    expect(container?.innerHTML).toContain('valve102.steamserver.net')
    expect(container?.innerHTML).toContain('discord.media')
  })

  it('does NOT consider mode active just because button was pressed if unverified', async () => {
    const unverifiedStatus: GamingStatus = {
      ...mockStatus,
      config: {
        ...mockStatus.config,
        enabled: true,
      },
      is_active: false,
      verification_error: 'Игровой туннель недоступен или не отвечает на запросы',
    }

    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') return Promise.resolve(unverifiedStatus)
      if (path === 'servers') return Promise.resolve({ proxies: [] })
      if (path === 'devices') return Promise.resolve({ devices: [] })
      return Promise.reject(new Error('not mocked'))
    })

    await act(async () => {
      root!.render(<Gaming notify={vi.fn()} />)
    })

    expect(container?.innerHTML).toContain('МАРШРУТ НЕ ПОДТВЕРЖДЕН')
    expect(container?.innerHTML).toContain('Игровой туннель недоступен или не отвечает на запросы')
    expect(container?.innerHTML).not.toContain('🟢 АКТИВЕН')
  })

  it('activates known services mode from additional settings button', async () => {
    const disabledStatus: GamingStatus = {
      ...mockStatus,
      config: {
        ...mockStatus.config,
        enabled: false,
        mode: 'compatibility',
        devices: [],
      },
      active_device: null,
      is_active: false,
    }

    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') return Promise.resolve(disabledStatus)
      if (path === 'servers') return Promise.resolve({ proxies: [] })
      if (path === 'devices') {
        return Promise.resolve({
          devices: [
            {
              mac: 'aa:bb:cc:dd:ee:ff',
              name: 'My-Console',
              ip: '192.168.2.200',
              policy: 'default',
              policy_name: '',
              online: true,
              interface: 'br0',
              is_current_device: true,
              rxbytes: 0,
              txbytes: 0,
              speed_limit_kbps: 0,
              current_server: '',
            },
          ],
        })
      }
      return Promise.reject(new Error('not mocked'))
    })

    const postSpy = vi.spyOn(api, 'apiPost').mockResolvedValue({ enabled: true })

    await act(async () => {
      root!.render(<Gaming notify={vi.fn()} />)
    })

    const enableKnownBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Включить режим известных сервисов')
    )
    expect(enableKnownBtn).toBeDefined()

    await act(async () => {
      enableKnownBtn?.click()
    })

    expect(postSpy).toHaveBeenCalledWith('gaming/toggle', {
      enabled: true,
      mode: 'known_services',
      device_mac: 'aa:bb:cc:dd:ee:ff',
      device_ip: '192.168.2.200',
      device_name: 'My-Console',
      target_server: 'Fastest',
    })
  })

  it('activates currently selected preset when main button is clicked', async () => {
    const bypassStatus: GamingStatus = {
      ...mockStatus,
      config: {
        ...mockStatus.config,
        enabled: false,
        mode: 'bypass_ru',
        devices: [],
      },
      active_device: null,
      is_active: false,
    }

    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') return Promise.resolve(bypassStatus)
      if (path === 'servers') return Promise.resolve({ proxies: [] })
      if (path === 'devices') {
        return Promise.resolve({
          devices: [
            {
              mac: '11:22:33:44:55:66',
              name: 'Gaming-Rig',
              ip: '192.168.2.205',
              policy: 'default',
              policy_name: '',
              online: true,
              interface: 'br0',
              is_current_device: true,
              rxbytes: 0,
              txbytes: 0,
              speed_limit_kbps: 0,
              current_server: '',
            },
          ],
        })
      }
      return Promise.reject(new Error('not mocked'))
    })

    const postSpy = vi.spyOn(api, 'apiPost').mockResolvedValue({ enabled: true })

    await act(async () => {
      root!.render(<Gaming notify={vi.fn()} />)
    })

    const mainBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Включить игровой режим')
    )
    expect(mainBtn).toBeDefined()

    await act(async () => {
      mainBtn?.click()
    })

    expect(postSpy).toHaveBeenCalledWith('gaming/toggle', {
      enabled: true,
      mode: 'bypass_ru',
      device_mac: '11:22:33:44:55:66',
      device_ip: '192.168.2.205',
      device_name: 'Gaming-Rig',
      target_server: 'Fastest',
    })
  })

  it('supports multiple devices selection and saving per-device custom servers', async () => {
    const multiDeviceStatus: GamingStatus = {
      ...mockStatus,
      config: {
        ...mockStatus.config,
        enabled: true,
        mode: 'bypass_ru',
        devices: [
          {
            mac: '00:11:22:33:44:55',
            name: 'PC-1',
            ip: '192.168.2.10',
            enabled: true,
            server: 'Germany-Node',
          },
          {
            mac: 'aa:bb:cc:dd:ee:ff',
            name: 'PS5-Console',
            ip: '192.168.2.20',
            enabled: true,
            server: undefined, // uses default
          },
        ],
      },
      is_active: true,
    }

    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') return Promise.resolve(multiDeviceStatus)
      if (path === 'servers') {
        return Promise.resolve({
          proxies: [
            { id: 'Finland-Fastest', name: 'Finland VLESS', ping_ms: 38 },
            { id: 'Germany-Node', name: 'Germany Shadowsocks', ping_ms: 55 },
          ],
        })
      }
      if (path === 'devices') {
        return Promise.resolve({
          devices: [
            {
              mac: '00:11:22:33:44:55',
              name: 'PC-1',
              ip: '192.168.2.10',
              policy: 'default',
              policy_name: '',
              online: true,
              interface: 'br0',
              is_current_device: true,
              rxbytes: 0,
              txbytes: 0,
              speed_limit_kbps: 0,
              current_server: '',
            },
            {
              mac: 'aa:bb:cc:dd:ee:ff',
              name: 'PS5-Console',
              ip: '192.168.2.20',
              policy: 'default',
              policy_name: '',
              online: true,
              interface: 'br0',
              is_current_device: false,
              rxbytes: 0,
              txbytes: 0,
              speed_limit_kbps: 0,
              current_server: '',
            },
          ],
        })
      }
      return Promise.reject(new Error('not mocked'))
    })

    const saveSpy = vi.spyOn(api, 'apiPost').mockResolvedValue({ success: true })

    await act(async () => {
      root!.render(<Gaming notify={vi.fn()} />)
    })

    // Verify both devices rendered
    expect(container?.innerHTML).toContain('PC-1')
    expect(container?.innerHTML).toContain('PS5-Console')
    expect(container?.innerHTML).toContain('2 активно')

    // Find save button and click
    const saveBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить и применить')
    )
    expect(saveBtn).toBeDefined()

    await act(async () => {
      saveBtn?.click()
    })

    expect(saveSpy).toHaveBeenCalledWith('gaming/save', {
      gaming: expect.objectContaining({
        mode: 'bypass_ru',
        devices: expect.arrayContaining([
          expect.objectContaining({ mac: '00:11:22:33:44:55', server: 'Germany-Node' }),
          expect.objectContaining({ mac: 'aa:bb:cc:dd:ee:ff' }),
        ]),
      }),
    })
  })

  it('bug 6: gaming toggle sends only changed field', async () => {
    const baseStatus: GamingStatus = {
      ...mockStatus,
      config: {
        ...mockStatus.config,
        smart_mode: false,
        ignored_game_conns: ['1.2.3.4:5678'],
      },
      recent_gaming_conns: [
        {
          host: 'game.example.com',
          destination: '9.9.9.9:7777',
          network: 'UDP',
          last_seen: 'только что',
          ignored: false,
        },
      ],
    }

    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') return Promise.resolve(baseStatus)
      if (path === 'servers') return Promise.resolve({ proxies: [] })
      if (path === 'devices') return Promise.resolve({ devices: [] })
      return Promise.reject(new Error('not mocked'))
    })

    const postSpy = vi.spyOn(api, 'apiPost').mockImplementation((path: string) => {
      if (path === 'gaming/ignore-conn') {
        return Promise.resolve({
          saved: true,
          ignored_game_conns: ['1.2.3.4:5678', 'game.example.com'],
          recent_gaming_conns: [
            {
              host: 'game.example.com',
              destination: '9.9.9.9:7777',
              network: 'UDP',
              last_seen: 'только что',
              ignored: true,
            },
          ],
        })
      }
      if (path === 'gaming/save') {
        return Promise.resolve({
          saved: true,
          config: {
            ...baseStatus.config,
            smart_mode: true,
            ignored_game_conns: ['1.2.3.4:5678', 'game.example.com'],
          },
        })
      }
      return Promise.resolve({ saved: true })
    })

    await act(async () => {
      root!.render(<Gaming notify={vi.fn()} />)
    })

    // 1. Toggle smart mode -> must send ONLY { smart_mode: true }, not full cfg snapshot
    const smartCheckbox = container!.querySelector('input[type="checkbox"][checked]') === null
      ? Array.from(container!.querySelectorAll('input[type="checkbox"]')).find((el) =>
          (el.closest('label.switch') !== null)
        ) as HTMLInputElement | undefined
      : undefined
    const switchInput = container!.querySelector('label.switch input[type="checkbox"]') as HTMLInputElement | null
    expect(switchInput || smartCheckbox).toBeTruthy()

    await act(async () => {
      ;(switchInput || smartCheckbox)!.click()
    })

    expect(postSpy).toHaveBeenCalledTimes(1)
    const [callPath, callBody] = postSpy.mock.calls[0]
    expect(callPath).toBe('gaming/save')
    expect(callBody).toEqual({ smart_mode: true })
    expect(Object.keys(callBody as Record<string, unknown>)).toEqual(['smart_mode'])

    // 2. Click "Не реагировать" and then click "Сохранить и применить" -> ignored_game_conns must NOT be reverted or overwritten
    postSpy.mockClear()
    const ignoreBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Не реагировать')
    )
    expect(ignoreBtn).toBeDefined()
    await act(async () => {
      ignoreBtn!.click()
    })
    expect(postSpy).toHaveBeenCalledWith('gaming/ignore-conn', {
      target: 'game.example.com',
      remove: false,
    })

    postSpy.mockClear()
    const saveBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить и применить')
    )
    expect(saveBtn).toBeDefined()
    await act(async () => {
      saveBtn!.click()
    })

    expect(postSpy).toHaveBeenCalledTimes(1)
    const [savePath, saveBody] = postSpy.mock.calls[0]
    expect(savePath).toBe('gaming/save')
    expect(saveBody).not.toHaveProperty('ignored_game_conns')
    expect(saveBody).not.toHaveProperty('gaming_suspended')
    expect((saveBody as { gaming?: Record<string, unknown> })?.gaming).not.toHaveProperty('enabled')

    const saveBar = container!.querySelector('[data-testid="gaming-save-bar"]') as HTMLElement | null
    expect(saveBar).not.toBeNull()
    expect(saveBar?.style.position).not.toBe('sticky')
    expect(saveBar?.style.background).not.toContain('rgba(15, 23, 42')
  })

  it('shows clear notification instead of sending invalid toggle payload when no devices exist in compatibility mode (regression #13)', async () => {
    const emptyStatus: GamingStatus = {
      ...mockStatus,
      is_active: false,
      active_device: null,
      config: {
        ...mockStatus.config,
        enabled: false,
        mode: 'compatibility',
        devices: [],
      },
    }
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'gaming/status') return Promise.resolve(emptyStatus)
      if (path === 'servers') return Promise.resolve({ proxies: [] })
      if (path === 'devices') return Promise.resolve({ devices: [] })
      if (path === 'xbox-dns/status') return Promise.resolve({ active: false, servers: [] })
      return Promise.resolve({})
    })

    const postSpy = vi.spyOn(api, 'apiPost').mockResolvedValue({ enabled: true })
    const notify = vi.fn()

    await act(async () => {
      root!.render(<Gaming notify={notify} />)
    })

    const enableBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Включить')
    )
    expect(enableBtn).toBeDefined()

    await act(async () => {
      enableBtn!.click()
    })

    expect(postSpy).not.toHaveBeenCalled()
    expect(notify).toHaveBeenCalledWith(
      expect.stringContaining('Выберите хотя бы одно устройство'),
      true
    )
  })
})
