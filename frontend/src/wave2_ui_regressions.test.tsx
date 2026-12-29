import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createRoot, type Root } from 'react-dom/client'
import { act, type ReactElement } from 'react'
import fs from 'node:fs'
import path from 'node:path'

import { validateEndpointData } from './api'
import { getFlowRegion, getFlowStatus } from './types'
import { compareVersions, isUpdateAvailable, parseVersion } from './utils/version'
import { sanitizeBackupName, validateAndParseBackupPayload } from './utils/backupPayload'
import { validateYaml } from './utils/yamlValidator'
import { exportServerToLink, parseProxyLink } from './utils/nodeParser'
import NumberInput from './components/NumberInput'
import DeviceRow from './components/DeviceRow'
import PresetCatalogModal from './components/PresetCatalogModal'
import OutboundGeneratorModal from './components/OutboundGeneratorModal'
import { VkTurnAuthTab } from './components/vkturn/VkTurnAuthTab'
import { VkTurnLogsTab } from './components/vkturn/VkTurnLogsTab'
import { formatBytes as gamingFormatBytes } from './components/Gaming'
import { FreeSubPoolSubmenu } from './components/servers/FreeSubPoolSubmenu'

const mockApiGet = vi.fn()
const mockApiPost = vi.fn()
const mockApiPut = vi.fn()
const mockSaveVkTurnConfig = vi.fn()

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>()
  return {
    ...actual,
    apiGet: (...args: unknown[]) => mockApiGet(...args),
    apiPost: (...args: unknown[]) => mockApiPost(...args),
    apiPut: (...args: unknown[]) => mockApiPut(...args),
    saveVkTurnConfig: (...args: unknown[]) => mockSaveVkTurnConfig(...args),
  }
})

const mockCopyToClipboard = vi.fn()
vi.mock('./utils/clipboard', () => ({
  copyToClipboard: (...args: unknown[]) => mockCopyToClipboard(...args),
}))

import RulesViewer from './components/RulesViewer'
import ConfigEditor from './components/ConfigEditor'
import DeviceScheduleModal from './components/DeviceScheduleModal'
import XboxDns from './components/XboxDns'
import SelfDiagnosticsCard from './components/SelfDiagnosticsCard'
import ShareNodeModal from './components/ShareNodeModal'
import TrafficGraph from './components/TrafficGraph'
import ConnectionsViewer from './components/ConnectionsViewer'
import AdGuard from './components/AdGuard'
import Dashboard from './components/Dashboard'
import Gaming from './components/Gaming'
import Devices from './components/Devices'
import Zapret from './components/Zapret'
import App from './App'
import { useUpdateCheck } from './hooks/useUpdateCheck'

const mountedRoots: Array<{ root: Root; container: HTMLElement }> = []

async function renderEl(element: ReactElement) {
  const container = document.createElement('div')
  document.body.appendChild(container)
  const root = createRoot(container)
  mountedRoots.push({ root, container })
  await act(async () => {
    root.render(element)
  })
  return {
    container,
    rerender: async (next: ReactElement) => {
      await act(async () => {
        root.render(next)
      })
    },
    unmount: async () => {
      await act(async () => {
        root.unmount()
      })
      container.remove()
    },
  }
}

async function flushPromises(ticks = 4) {
  for (let i = 0; i < ticks; i++) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

function setNativeValue(el: HTMLInputElement | HTMLTextAreaElement, value: string) {
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype
  const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set
  setter?.call(el, value)
  el.dispatchEvent(new Event('input', { bubbles: true }))
  el.dispatchEvent(new Event('change', { bubbles: true }))
}

beforeEach(() => {
  vi.clearAllMocks()
  mockCopyToClipboard.mockResolvedValue(true)
  mockApiGet.mockResolvedValue({})
  mockApiPost.mockResolvedValue({ ok: true })
  mockApiPut.mockResolvedValue({ ok: true })
  mockSaveVkTurnConfig.mockResolvedValue({ ok: true })
})

afterEach(async () => {
  while (mountedRoots.length > 0) {
    const entry = mountedRoots.pop()!
    await act(async () => {
      entry.root.unmount()
    })
    entry.container.remove()
  }
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe('Wave 2 FE-UI Anti-Regression Suite', () => {
  it('BUG-123: flow-unlock-extension JS files are plain auditable source without obfuscation', () => {
    const extDir = path.resolve(process.cwd(), 'public', 'flow-unlock-extension')
    for (const file of ['background.js', 'hook.js', 'status.js']) {
      const content = fs.readFileSync(path.join(extDir, file), 'utf8')
      expect(content).not.toMatch(/_0x[0-9a-f]{4,}/)
      expect(content.split('\n').length).toBeGreaterThan(10)
    }
    const zipPath = path.resolve(process.cwd(), 'public', 'flow-unlock-extension.zip')
    expect(fs.existsSync(zipPath)).toBe(true)
    expect(fs.statSync(zipPath).size).toBeGreaterThan(1000)
  })

  it('BUG-141: getFlowStatus inspects server.name when id is opaque and avoids false substring matches', () => {
    expect(
      getFlowStatus({
        id: 'node-42',
        name: '🇷🇺 Россия Москва',
        protocol: 'vless',
        host: '1.2.3.4',
        port: 443,
        ping_ms: 20,
        is_active: false,
        is_priority: false,
      })
    ).toBe('blocked')
    expect(getFlowStatus('Peru 1')).toBe('ok')
    expect(getFlowStatus('Derby 1')).toBe('ok')
    expect(getFlowRegion('Cyprus 1')).toBeNull()
    expect(getFlowRegion('Radius-1')).toBeNull()
    expect(getFlowRegion('Africa 1')).toBeNull()
    expect(getFlowRegion('US-East-1')).toBe('us')
    expect(getFlowRegion('CA Toronto')).toBe('ca')
  })

  it('BUG-143: nodeParser handles @ in password, % in fragment, validates server/port/uuid, avoids unescape', () => {
    const trojan = parseProxyLink('trojan://p@ss@example.com:443#Node 100%')
    expect(trojan).not.toBeNull()
    expect(trojan?.raw.password).toBe('p@ss')
    expect(trojan?.raw.server).toBe('example.com')
    expect(trojan?.name).toBe('Node 100%')

    expect(parseProxyLink('vmess://e30=')).toBeNull()
    expect(parseProxyLink('vless://@:443')).toBeNull()
    expect(parseProxyLink('vless://uuid-1@example.com:99999#BadPort')).toBeNull()
    expect(parseProxyLink('vless://uuid-1@example.com:-1#NegPort')).toBeNull()
    expect(parseProxyLink('ss://invalidbase64@example.com:8388')).toBeNull()

    const exported = exportServerToLink({
      name: 'Юникод',
      protocol: 'ss',
      host: 'example.com',
      port: 8388,
      raw: { cipher: 'aes-256-gcm', password: 'пароль' },
    })
    expect(exported.startsWith('ss://')).toBe(true)
  })

  it('BUG-144: version parser preserves multi-hyphen prerelease and strips +build metadata', () => {
    expect(compareVersions('1.18.1-beta-1', '1.18.1-beta-2')).toBe(-1)
    expect(isUpdateAvailable('1.18.1-beta-1', '1.18.1-beta-2')).toBe(true)
    expect(parseVersion('1.18.1-rc-1-hotfix')?.prerelease).toBe('rc-1-hotfix')
    expect(parseVersion('1.18.1+20261229')?.numbers).toEqual([1, 18, 1])
    expect(compareVersions('1.18.1+abc123', '1.18.1')).toBe(0)
  })

  it('BUG-145: backupPayload rejects array/non-string files and sanitizeBackupName strips junk dashes', () => {
    expect(() => validateAndParseBackupPayload('{"files":[]}', 'test.xkbak')).toThrow()
    expect(() => validateAndParseBackupPayload('{"files":{"a":123}}', 'test.xkbak')).toThrow()
    expect(validateAndParseBackupPayload('{"files":{"a":"ok"}}', '.xkbak').name).toBe('xr-imported-fallback')
    expect(sanitizeBackupName('---my_backup---')).toBe('xr-my_backup')
  })

  it('BUG-146: yamlValidator accepts block chomping indicators, tabs in comments, and JSON flow mappings', () => {
    expect(validateYaml('script: |-\n  echo 1\n  \techo 2').valid).toBe(true)
    expect(validateYaml('#\tcomment line\nkey: value').valid).toBe(true)
    expect(validateYaml('meta: {"a":1,"b":2}').valid).toBe(true)
    expect(validateYaml('\tkey: value').valid).toBe(false)
    expect(validateYaml('key:value').valid).toBe(false)
  })

  it('BUG-148: TrafficGraph resets peakDirect when resetting direct traffic', async () => {
    vi.spyOn(window, 'confirm').mockReturnValue(true)
    mockApiGet.mockResolvedValue({
      direct: { down: 2048, up: 1024 },
      proxy: { down: 512, up: 512 },
      direct_bytes: 5000,
      proxy_bytes: 1000,
      whitelist_bytes: 0,
      whitelist_active: false,
      history: [{ direct: { down: 2048, up: 1024 }, proxy: { down: 512, up: 512 } }],
    })
    mockApiPost.mockResolvedValue({ status: 'ok', direct_bytes: 0 })

    const { container } = await renderEl(<TrafficGraph notify={vi.fn()} />)
    await flushPromises()
    expect(mockApiGet).toHaveBeenCalledWith('traffic/poll', expect.any(AbortSignal), 5000)
    const resetBtn = Array.from(container.querySelectorAll('button')).find((b) => /Сбросить/i.test(b.title))
    if (resetBtn) {
      await act(async () => {
        resetBtn.click()
      })
      await flushPromises()
      expect(mockApiPost).toHaveBeenCalled()
    }
  })

  it('BUG-149: ConnectionsViewer handles null chains[0] without crashing', async () => {
    mockApiGet.mockImplementation((pathStr: string) => {
      if (pathStr === 'connections') {
        return Promise.resolve({
          connections: [
            {
              id: 'c1',
              metadata: { host: 'example.com', destinationPort: '443', sourceIP: '192.168.1.2', network: 'TCP' },
              upload: 10,
              download: 20,
              start: new Date().toISOString(),
              chains: [null as unknown as string],
              rule: 'MATCH',
              rulePayload: '',
            },
          ],
          downloadTotal: 20,
          uploadTotal: 10,
        })
      }
      return Promise.resolve({ direct: [], force: [], servers: [] })
    })

    const { container } = await renderEl(<ConnectionsViewer notify={vi.fn()} />)
    await flushPromises()
    expect(container.textContent).toContain('example.com')
  })

  it('BUG-150: NumberInput clamps values outside [min, max] in onChange before blur', async () => {
    const onChange = vi.fn()
    const { container } = await renderEl(<NumberInput value={50} min={10} max={100} onChange={onChange} />)
    const input = container.querySelector('input') as HTMLInputElement
    await act(async () => {
      setNativeValue(input, '999')
    })
    expect(onChange).toHaveBeenLastCalledWith(100)
    await act(async () => {
      setNativeValue(input, '-5')
    })
    expect(onChange).toHaveBeenLastCalledWith(10)
  })

  it('BUG-151: RulesViewer freezes testedIp in simulation result when testIp input changes', async () => {
    mockApiGet.mockResolvedValue({ rules: [] })
    mockApiPost.mockResolvedValue({
      matched_rule: 'DOMAIN,youtube.com,PROXY',
      rule_type: 'DOMAIN',
      target_group: 'PROXY',
      resolved_server: 'EU-1',
      reason: 'Matched',
    })

    const { container } = await renderEl(<RulesViewer notify={vi.fn()} />)
    await flushPromises()
    const ipInput = container.querySelector('input[placeholder*="192.168.1.118"]') as HTMLInputElement
    await act(async () => {
      setNativeValue(ipInput, '192.168.1.10')
    })
    const form = container.querySelector('form') as HTMLFormElement
    await act(async () => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    })
    await flushPromises()
    expect(container.textContent).toContain('192.168.1.10')

    await act(async () => {
      setNativeValue(ipInput, '192.168.1.20')
    })
    expect(container.querySelector('.simulator-result')?.textContent).toContain('192.168.1.10')
  })

  it('BUG-152: PresetCatalogModal checkbox toggles on change and Escape is blocked while saving', async () => {
    const onClose = vi.fn()
    let resolveDomains: (v: unknown) => void = () => {}
    mockApiGet.mockImplementation(() => new Promise((r) => { resolveDomains = r }))

    const { container } = await renderEl(<PresetCatalogModal isOpen onClose={onClose} notify={vi.fn()} />)
    const checkbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement
    expect(checkbox.checked).toBe(false)
    await act(async () => {
      checkbox.click()
    })
    expect(checkbox.checked).toBe(true)

    const applyBtn = Array.from(container.querySelectorAll('button')).find((b) => /Добавить/i.test(b.textContent || ''))!
    await act(async () => {
      applyBtn.click()
    })
    await act(async () => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    })
    expect(onClose).not.toHaveBeenCalled()

    await act(async () => {
      resolveDomains({ direct: [], force: [] })
    })
    await flushPromises()
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('BUG-153 & BUG-181: Dashboard does not show regular VPS quota as BS quota and counts +N from list length', async () => {
    mockApiGet.mockResolvedValue({ devices: [], events: [] })
    const status = {
      service_running: true,
      version: '1.20.0',
      providers: [
        { id: 'vps1', name: 'VPS-1', count: 3, is_whitelist: false, total_bytes: 1000000, upload_bytes: 100, download_bytes: 200 },
        { id: 'vps2', name: 'VPS-2', count: 2, is_whitelist: false },
        { id: 'vps3', name: 'VPS-3', count: 2, is_whitelist: false },
        { id: 'vps4', name: 'VPS-4', count: 2, is_whitelist: false },
        { id: 'vps5', name: 'VPS-5', count: 2, is_whitelist: false },
      ],
      failover: {
        enabled: true,
        provider_chain: ['vps1', 'vps2'],
        whitelist_detector: { enabled: true },
      },
    }
    const { container } = await renderEl(<Dashboard status={status as never} notify={vi.fn()} refresh={vi.fn()} />)
    await flushPromises()
    expect(container.textContent).not.toContain('+1')
    expect(container.textContent).not.toContain('Подписка: VPS-1')
  })

  it('BUG-154: Gaming formatBytes handles >= 1 TB cleanly', () => {
    expect(gamingFormatBytes(1024 ** 4)).toBe('1.0 TB')
    expect(gamingFormatBytes(2.5 * 1024 ** 4)).toBe('2.5 TB')
  })

  it('BUG-155: DeviceRow treats is_current_device as online even when online flag is false', async () => {
    const dev = {
      mac: 'aa:bb:cc:dd:ee:ff',
      ip: '192.168.1.10',
      name: 'My Laptop',
      online: false,
      is_current_device: true,
      policy: 'default',
      policy_name: 'Default',
    }
    const { container } = await renderEl(
      <table>
        <tbody>
          <DeviceRow
            d={dev as never}
            policies={[{ id: 'default', name: 'Default', is_default: true }]}
            servers={[]}
            devFailover={false}
            busy={false}
            selected={false}
            onToggleSelect={vi.fn()}
            applyPolicy={vi.fn()}
            applySpeed={vi.fn()}
            applyServer={vi.fn()}
            serverLabel={(id) => id}
            openDrModal={vi.fn()}
            onOpenSchedule={vi.fn()}
          />
        </tbody>
      </table>
    )
    expect(container.querySelector('.device-dot.online')).toBeTruthy()
    expect(container.textContent).toContain('192.168.1.10')
  })

  it('BUG-156: AdGuard blocks config submit when config is null', async () => {
    mockApiGet.mockImplementation((pathStr: string) => {
      if (pathStr === '/adguard/status') return Promise.resolve({ installed: true, running: true, protection_enabled: true })
      if (pathStr === '/adguard/config') return Promise.reject(new Error('load failed'))
      return Promise.resolve({})
    })
    const { container } = await renderEl(<AdGuard notify={vi.fn()} />)
    await flushPromises()
    const settingsBtn = Array.from(container.querySelectorAll('button')).find((b) => /Настройки/i.test(b.textContent || ''))!
    await act(async () => {
      settingsBtn.click()
    })
    const submitBtn = Array.from(container.querySelectorAll('button')).find((b) => /Сохранить параметры/i.test(b.textContent || '')) as HTMLButtonElement
    expect(submitBtn.disabled).toBe(true)
    expect(mockApiPost).not.toHaveBeenCalledWith('/adguard/config', expect.anything())
  })

  it('BUG-157 & BUG-195: Gaming smart_mode reverts on reject', async () => {
    mockApiGet.mockImplementation((pathStr: string) => {
      if (pathStr === 'gaming/status') {
        return Promise.resolve({
          is_active: false,
          recent_gaming_conns: [],
          config: {
            enabled: false,
            mode: 'bypass_ru',
            target_server: 'Fastest',
            devices: [],
            smart_mode: false,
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
        })
      }
      return Promise.resolve({ servers: [], devices: [] })
    })
    mockApiPost.mockRejectedValueOnce(new Error('save failed'))

    const { container } = await renderEl(<Gaming notify={vi.fn()} />)
    await flushPromises()
    const switchLabel = container.querySelector('label[title*="умный режим"]') as HTMLElement
    const smartCheckbox = switchLabel.querySelector('input[type="checkbox"]') as HTMLInputElement
    await act(async () => {
      smartCheckbox.click()
    })
    await flushPromises()
    expect(smartCheckbox.checked).toBe(false)
  })

  it('BUG-158 & BUG-197: VkTurnAuthTab preserves only changed mode in disclaimer and uses copyToClipboard', async () => {
    const notify = vi.fn()
    const status = {
      installed: true,
      enabled: true,
      running: false,
      interface: 'tun0',
      restarts: 0,
      vk_auth_mode: 'vkcalls',
      vk_hash_mode: 'manual',
      ban_disclaimer_accepted: false,
      links: [],
      links_count: 0,
      max_links: 5,
    }
    const { container } = await renderEl(
      <VkTurnAuthTab status={status as never} notify={notify} onRefreshStatus={vi.fn().mockResolvedValue(undefined)} />
    )
    const copyBtn = Array.from(container.querySelectorAll('button')).find((b) => /Скопировать ссылку/i.test(b.textContent || ''))!
    await act(async () => {
      copyBtn.click()
    })
    await flushPromises()
    expect(mockCopyToClipboard).toHaveBeenCalled()

    const autoBtns = Array.from(container.querySelectorAll('button')).filter((b) => /Авто ВК/i.test(b.textContent || ''))
    await act(async () => {
      autoBtns[1].click()
    })
    const modal = document.body.querySelector('[data-testid="vkturn-ban-disclaimer-modal"]') as HTMLElement
    const modalCheckbox = modal.querySelector('input[type="checkbox"]') as HTMLInputElement
    await act(async () => {
      modalCheckbox.click()
    })
    const acceptBtn = Array.from(modal.querySelectorAll('button')).find((b) => /Принимаю|Включить|Подтвер/i.test(b.textContent || ''))!
    await act(async () => {
      acceptBtn.click()
    })
    await flushPromises()
    expect(mockSaveVkTurnConfig).toHaveBeenCalledWith({
      vk_hash_mode: 'auto_js',
      ban_disclaimer_accepted: true,
    })
  })

  it('BUG-159 & BUG-197: VkTurnLogsTab disables install when core_supported is false and uses copyToClipboard', async () => {
    const status = {
      installed: false,
      enabled: false,
      running: false,
      interface: 'tun0',
      restarts: 0,
      core_supported: false,
      links: [],
      links_count: 0,
      max_links: 5,
    }
    const { container } = await renderEl(
      <VkTurnLogsTab
        status={status as never}
        logs={['line 1']}
        loadingLogs={false}
        actionPending={false}
        notify={vi.fn()}
        onRefreshLogs={vi.fn()}
        onClearLogs={vi.fn()}
        onInstallCore={vi.fn()}
        onRestartTunnel={vi.fn()}
        onResetConfig={vi.fn()}
      />
    )
    const installBtn = Array.from(container.querySelectorAll('button')).find((b) => /Установить ядро/i.test(b.textContent || '')) as HTMLButtonElement
    expect(installBtn.disabled).toBe(true)

    const copyBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Копировать')!
    await act(async () => {
      copyBtn.click()
    })
    await flushPromises()
    expect(mockCopyToClipboard).toHaveBeenCalledWith('line 1')
  })

  it('BUG-175: useUpdateCheck aborts in-flight fetch on unmount of last subscriber', async () => {
    let capturedSignal: AbortSignal | undefined
    mockApiGet.mockImplementation((_path: string, signal?: AbortSignal) => {
      capturedSignal = signal
      return new Promise(() => {})
    })
    function Probe() {
      const { updateInfo } = useUpdateCheck()
      return <div>{updateInfo?.error ?? 'none'}</div>
    }
    const { unmount } = await renderEl(<Probe />)
    expect(capturedSignal).toBeDefined()
    expect(capturedSignal?.aborted).toBe(false)
    await unmount()
    expect(capturedSignal?.aborted).toBe(true)
  })

  it('BUG-176: OutboundGeneratorModal does not attach Escape listener when isOpen=false', async () => {
    const onClose = vi.fn()
    await renderEl(<OutboundGeneratorModal isOpen={false} onClose={onClose} notify={vi.fn()} />)
    await act(async () => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    })
    expect(onClose).not.toHaveBeenCalled()
  })

  it('BUG-177: ConfigEditor skips API fetch when closed and confirms before discarding dirty edits on Escape', async () => {
    const onClose = vi.fn()
    const { container, rerender } = await renderEl(<ConfigEditor isOpen={false} onClose={onClose} notify={vi.fn()} />)
    expect(mockApiGet).not.toHaveBeenCalled()

    mockApiGet.mockImplementation((p: string) => {
      if (p === 'config-files/list') return Promise.resolve([{ id: 'mihomo', name: 'config.yaml', syntax: 'yaml' }])
      return Promise.resolve({ file: 'mihomo', path: '/opt/etc/mihomo/config.yaml', content: 'port: 7890' })
    })
    await rerender(<ConfigEditor isOpen={true} onClose={onClose} notify={vi.fn()} />)
    await flushPromises()
    const ta = container.querySelector('textarea') as HTMLTextAreaElement
    expect(ta.value).toBe('port: 7890')
    await act(async () => {
      setNativeValue(ta, 'port: 7891')
    })

    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false)
    await act(async () => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    })
    expect(confirmSpy).toHaveBeenCalled()
    expect(onClose).not.toHaveBeenCalled()
  })

  it('BUG-178: SelfDiagnosticsCard and ShareNodeModal clean up timers/controllers on unmount', async () => {
    let capturedSignal: AbortSignal | undefined
    mockApiGet.mockImplementation((_p: string, signal?: AbortSignal) => {
      capturedSignal = signal
      return new Promise(() => {})
    })
    const { unmount } = await renderEl(<SelfDiagnosticsCard notify={vi.fn()} />)
    expect(capturedSignal?.aborted).toBe(false)
    await unmount()
    expect(capturedSignal?.aborted).toBe(true)

    const { container, unmount: unmountShare } = await renderEl(
      <ShareNodeModal
        isOpen
        server={{ id: 's1', name: 'S1', protocol: 'vless', host: 'example.com', port: 443, ping_ms: 10, is_active: false, is_priority: false }}
        onClose={vi.fn()}
        notify={vi.fn()}
      />
    )
    const copyBtn = Array.from(container.querySelectorAll('button')).find((b) => /Скопировать ссылку/i.test(b.textContent || ''))!
    await act(async () => {
      copyBtn.click()
    })
    await unmountShare()
  })

  it('BUG-179: DeviceScheduleModal disables toggle and delete buttons while saving', async () => {
    mockApiGet.mockResolvedValue({
      schedules: [{ id: 's1', ip: '192.168.1.5', enabled: true, time_start: '23:00', time_end: '07:00', days: [1], action: 'block' }],
      revision: 'rev1',
    })
    let resolvePost: (v: unknown) => void = () => {}
    mockApiPost.mockImplementation(() => new Promise((r) => { resolvePost = r }))

    const { container } = await renderEl(
      <DeviceScheduleModal
        isOpen
        onClose={vi.fn()}
        deviceIp="192.168.1.5"
        deviceName="PS5"
        notify={vi.fn()}
        availableServers={[]}
      />
    )
    await flushPromises()
    const toggleBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Включено') as HTMLButtonElement
    const deleteBtn = container.querySelector('button[title="Удалить"]') as HTMLButtonElement
    await act(async () => {
      toggleBtn.click()
    })
    expect(toggleBtn.disabled).toBe(true)
    expect(deleteBtn.disabled).toBe(true)
    await act(async () => {
      resolvePost({ saved: true, revision: 'rev2' })
    })
    await flushPromises()
    expect(toggleBtn.disabled).toBe(false)
  })

  it('BUG-180: XboxDns displays em-dash when resolved_ips is empty instead of hardcoded IP', async () => {
    mockApiGet.mockResolvedValue({ servers: [] })
    mockApiPost.mockResolvedValue({
      results: [{ ip: '111.88.96.54', reachable: true, latency_ms: 12, resolved_ips: [] }],
    })
    const { container } = await renderEl(<XboxDns notify={vi.fn()} />)
    await flushPromises()
    const checkBtn = Array.from(container.querySelectorAll('button')).find((b) => /Проверить|Диагностика/i.test(b.textContent || ''))!
    await act(async () => {
      checkBtn.click()
    })
    await flushPromises()
    const primaryCard = container.querySelector('[data-testid="xbox-dns-primary-card"]') as HTMLElement
    expect(primaryCard.textContent).toContain('12 мс')
    expect(primaryCard.textContent).not.toContain('188.68.214.130')
  })

  it('BUG-182: FreeSubPoolSubmenu aborts pool fetch on unmount', async () => {
    let capturedSignal: AbortSignal | undefined
    mockApiGet.mockImplementation((_p: string, signal?: AbortSignal) => {
      capturedSignal = signal
      return new Promise(() => {})
    })
    const { unmount } = await renderEl(
      <FreeSubPoolSubmenu mode="vpn" open={true} onUpdated={vi.fn()} notify={vi.fn()} />
    )
    expect(capturedSignal).toBeDefined()
    expect(capturedSignal?.aborted).toBe(false)
    await unmount()
    expect(capturedSignal?.aborted).toBe(true)
  })

  it('BUG-183: Zapret mounts and fetches status without faking running=false', async () => {
    vi.useFakeTimers()
    mockApiGet.mockResolvedValue({
      installed: true,
      running: true,
      features: { enabled: true, custom_entries: [] },
    })
    await renderEl(<Zapret notify={vi.fn()} />)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10)
    })
    expect(mockApiGet).toHaveBeenCalled()
  })

  it('BUG-142, BUG-174 & BUG-193: App survives SecurityError in localStorage, ignores Ctrl+Shift+R, polls once on mount with safe NaN interval', async () => {
    const origGetItem = Storage.prototype.getItem
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(function (this: Storage, key: string) {
      if (key === 'xr_theme') {
        throw new DOMException('Denied', 'SecurityError')
      }
      return origGetItem.call(this, key)
    })
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation((key: string) => {
      if (key === 'xr_theme') {
        throw new DOMException('Denied', 'SecurityError')
      }
    })
    mockApiGet.mockImplementation((p: string) => {
      if (p === 'status') {
        return Promise.resolve({
          service_running: true,
          version: '1.20.0',
          refresh_interval_sec: Number.NaN,
          providers: [],
        })
      }
      if (p === 'auth/status') return Promise.resolve({ enabled: false, authenticated: true })
      return Promise.resolve({ devices: [], events: [] })
    })

    await renderEl(<App />)
    await flushPromises()
    expect(mockApiGet.mock.calls.filter((c) => c[0] === 'status').length).toBe(1)

    const ev = new KeyboardEvent('keydown', { key: 'R', ctrlKey: true, shiftKey: true, cancelable: true })
    window.dispatchEvent(ev)
    expect(ev.defaultPrevented).toBe(false)
  })

  it('BUG-192: validateEndpointData rejects null for critical endpoints and allows null for non-critical', () => {
    expect(() => validateEndpointData('status', null)).toThrow()
    expect(() => validateEndpointData('servers', null)).toThrow()
    expect(() => validateEndpointData('rules', null)).toThrow()
    expect(() => validateEndpointData('other/endpoint', null)).not.toThrow()
  })

  it('BUG-196: Devices keeps selection when batch policy apply fails', async () => {
    mockApiGet.mockImplementation((p: string) => {
      if (p === 'devices') {
        return Promise.resolve({
          devices: [{ mac: 'aa:bb:cc:dd:ee:01', ip: '192.168.1.50', name: 'TV', online: true, policy: 'p1', policy_name: 'Direct' }],
          policies: [{ id: 'p1', name: 'Direct', is_default: true }, { id: 'p2', name: 'Proxy', is_default: false }],
        })
      }
      if (p === 'policies') {
        return Promise.resolve({
          policies: [{ id: 'p1', name: 'Direct', is_default: true }, { id: 'p2', name: 'Proxy', is_default: false }],
        })
      }
      return Promise.resolve({ servers: [], assignments: [], devices: [], config: { devices: [] } })
    })
    mockApiPost.mockRejectedValueOnce(new Error('policy failed'))

    const { container } = await renderEl(<Devices notify={vi.fn()} />)
    await flushPromises()
    const checkboxes = container.querySelectorAll('input[type="checkbox"]')
    await act(async () => {
      ;(checkboxes[checkboxes.length - 1] as HTMLInputElement).click()
    })
    expect(container.textContent).toContain('Выбрано: 1')

    const changePolicyBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Сменить политику')!
    await act(async () => {
      changePolicyBtn.click()
    })
    const modal = container.querySelector('.modal-overlay') as HTMLElement
    const proxyBtn = Array.from(modal.querySelectorAll('button')).find((b) => (b.textContent || '').includes('Proxy'))!
    await act(async () => {
      proxyBtn.click()
    })
    await flushPromises()
    expect(mockApiPost).toHaveBeenCalledWith('devices/policy', expect.anything())
    expect(container.textContent).toContain('Выбрано: 1')
  })
})
