import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { createRoot, type Root } from 'react-dom/client'
import { act } from 'react'
import type { VkTurnStatus } from '../types'

const mockApi = vi.hoisted(() => ({
  getVkTurnStatus: vi.fn(),
  getVkTurnLogs: vi.fn(),
  saveVkTurnConfig: vi.fn(),
  vkTurnAction: vi.fn(),
  saveVkTurnAuth: vi.fn(),
  logoutVkTurnAuth: vi.fn(),
  saveVkTurnProfile: vi.fn(),
  selectVkTurnProfile: vi.fn(),
  deleteVkTurnProfile: vi.fn(),
  importVkTurnSubscription: vi.fn(),
  refreshVkTurnSubscription: vi.fn(),
  deleteVkTurnSubscription: vi.fn(),
  resetVkTurnDeviceId: vi.fn(),
  checkVkTurnLinks: vi.fn(),
  testVkTurnSubnets: vi.fn(),
}))

vi.mock('../api', () => mockApi)

import VkTurn, {
  VK_AUTH_URL,
  formatTraffic,
  installProgressText,
  waitForCoreInstall,
  vkTurnTiming,
} from './VkTurn'
import {
  formatSpeed,
  normalizePower,
  parseVkAuthInput,
} from './vkturn/vkturnHelpers'

function makeStatus(overrides: Partial<VkTurnStatus> = {}): VkTurnStatus {
  return {
    installed: true,
    core_version: 'focsq-core-30bcdcb',
    core_update_required: false,
    core_upstream: 'luminescq/focsq',
    phase: 'connected',
    pid: 1234,
    connected_streams: 20,
    target_streams: 20,
    bytes_up: 1024 * 512,
    bytes_down: 1024 * 1024 * 12,
    traffic_rx_bps: 4096,
    traffic_tx_bps: 1024,
    links_count: 0,
    links: [],
    max_links: 6,
    restarts: 0,
    last_error: null,
    enabled: true,
    peer: '10.0.0.1:46000',
    has_password: true,
    has_token: true,
    vk_token_present: true,
    vk_token: 'vk1.a.***',
    vk_user_id: 777111,
    vk_user_name: 'VK ID 777111',
    vk_token_verified: true,
    vk_auth_mode: 'vkcalls',
    vk_hash_mode: 'auto_api',
    device_id: '11111111-2222-4333-8444-555555555555',
    ban_disclaimer_accepted: false,
    allow_hash_redistribution: false,
    exact_workers: false,
    extra_threads: false,
    active_profile_id: 'prof-1',
    profiles: [
      {
        id: 'prof-1',
        name: 'Германия DE-1',
        peer: '10.0.0.1:46000',
        has_password: true,
        power: 20,
        threads_limit: 40,
        has_token: false,
        subscription_url: 'https://sub.example.com/v1/sub',
      },
      {
        id: 'prof-2',
        name: 'Нидерланды NL-1',
        peer: '10.0.0.2:46000',
        has_password: true,
        power: 30,
        threads_limit: null,
        has_token: true,
        subscription_url: null,
      },
    ],
    subscriptions: [
      {
        id: 'sub-1',
        url: 'https://sub.example.com/v1/sub',
        title: 'Основная подписка',
        last_updated: 1700000000,
        node_count: 1,
        auto_apply_hashes: false,
      },
    ],
    allow_insecure_http_sub: false,
    tunnel_ready: true,
    tunnel_ip: '10.66.67.2',
    interface: 'csq0',
    default_port: 46000,
    turn_transport: 'auto',
    active_transport: 'udp',
    obfs_mode: 'audio',
    srtp_mode: 'auto',
    fingerprint: 'chrome',
    turn_subnet: '',
    custom_turn_ips: '',
    client_ids: [],
    domain_routing: false,
    exclude_ru_zones: false,
    template_domains: false,
    domain_whitelist: false,
    direct_domains: '',
    ip_routing: false,
    ip_whitelist: false,
    direct_ips: '',
    ...overrides,
  }
}

const inputSetter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!
const textareaSetter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!

async function setInputValue(el: HTMLInputElement | HTMLTextAreaElement, value: string) {
  await act(async () => {
    if (el instanceof HTMLTextAreaElement) {
      textareaSetter.call(el, value)
    } else {
      inputSetter.call(el, value)
    }
    el.dispatchEvent(new Event('input', { bubbles: true }))
  })
}

describe('vkturnHelpers', () => {
  it('parses VK OAuth URL with fragment priority, silent_token diagnostics and foreign host rejection', () => {
    const ok = parseVkAuthInput(
      'https://oauth.vk.ru/blank.html?access_token=vk1.a.Query&user_id=1#access_token=vk1.a.Frag&user_id=42',
    )
    expect(ok.ok).toBe(true)
    expect(ok.token).toBe('vk1.a.Frag')
    expect(ok.userId).toBe(42)

    const silent = parseVkAuthInput('https://id.vk.ru/auth#silent_token=xyz&type=silent_token')
    expect(silent.ok).toBe(false)
    expect(silent.silentToken).toBe(true)
    expect(silent.error).toContain('silent_token')

    const foreign = parseVkAuthInput('https://evil.example/blank.html#access_token=vk1.a.Bad')
    expect(foreign.ok).toBe(false)
    expect(foreign.error).toContain('не принадлежит ВКонтакте')
  })

  it('normalizes worker power to 5 or multiples of 10 clamped to threads_limit', () => {
    expect(normalizePower(1, null)).toBe(5)
    expect(normalizePower(14, null)).toBe(10)
    expect(normalizePower(16, null)).toBe(20)
    expect(normalizePower(80, 30)).toBe(30)
    expect(normalizePower(120, null)).toBe(100)
  })

  it('formats traffic, speed and install progress', () => {
    expect(formatTraffic(2048)).toContain('2.0 КБ')
    expect(formatSpeed(4096)).toContain('4.0 КБ/с')
    expect(installProgressText({ running: true, downloaded: 5 * 1024 * 1024, total: 10 * 1024 * 1024 })).toContain('50%')
  })

  it('waitForCoreInstall resolves when installed becomes true', async () => {
    const onStatus = vi.fn()
    const fetchStatus = vi
      .fn()
      .mockResolvedValueOnce(makeStatus({ installed: false, install: { running: true, downloaded: 100, total: 200 } }))
      .mockResolvedValueOnce(makeStatus({ installed: true, install: { running: false, downloaded: 200, total: 200 } }))
    await waitForCoreInstall(fetchStatus, onStatus, 0, 5000)
    expect(onStatus).toHaveBeenCalledTimes(2)
  })
})

describe('VkTurn 4-tab UI (focsq)', () => {
  let container: HTMLDivElement
  let root: Root
  let notify: ReturnType<typeof vi.fn>
  const originalInstallPollMs = vkTurnTiming.installPollMs

  beforeEach(() => {
    vi.clearAllMocks()
    localStorage.clear()
    vkTurnTiming.installPollMs = 0
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    notify = vi.fn()

    mockApi.getVkTurnStatus.mockResolvedValue(makeStatus())
    mockApi.getVkTurnLogs.mockResolvedValue({ lines: ['[INFO] focsq ready', '[WARN] test warning'] })
    mockApi.saveVkTurnConfig.mockResolvedValue({ success: true })
    mockApi.vkTurnAction.mockResolvedValue({ success: true, delay_ms: 45 })
    mockApi.saveVkTurnAuth.mockResolvedValue({ success: true, user_id: 777111 })
    mockApi.logoutVkTurnAuth.mockResolvedValue({ success: true })
    mockApi.saveVkTurnProfile.mockResolvedValue({ success: true })
    mockApi.selectVkTurnProfile.mockResolvedValue({ success: true })
    mockApi.deleteVkTurnProfile.mockResolvedValue({ success: true })
    mockApi.importVkTurnSubscription.mockResolvedValue({ success: true })
    mockApi.refreshVkTurnSubscription.mockResolvedValue({ success: true })
    mockApi.deleteVkTurnSubscription.mockResolvedValue({ success: true })
    mockApi.resetVkTurnDeviceId.mockResolvedValue({ success: true, device_id: 'aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee' })
    mockApi.checkVkTurnLinks.mockResolvedValue({ success: true, ok: true, valid_count: 1, invalid_count: 0, unavailable_count: 0, total: 1 })
  })

  afterEach(async () => {
    vkTurnTiming.installPollMs = originalInstallPollMs
    await act(async () => {
      root.unmount()
    })
    container.remove()
  })

  async function renderVkTurn(statusOverride?: Partial<VkTurnStatus>) {
    if (statusOverride) {
      mockApi.getVkTurnStatus.mockResolvedValue(makeStatus(statusOverride))
    }
    await act(async () => {
      root.render(<VkTurn notify={notify} />)
    })
  }

  it('renders pinned header with live metrics, core update button when required, and defaults to Profiles tab', async () => {
    await renderVkTurn({ core_update_required: true })
    expect(container.querySelector('[data-testid="vkturn-header"]')).not.toBeNull()
    expect(container.querySelector('[data-testid="vkturn-phase-badge"]')?.textContent).toBe('Подключён')
    expect(container.querySelector('[data-testid="vkturn-header-install-btn"]')?.textContent).toContain('Обновить ядро focsq')
    expect(container.querySelector('[data-testid="vkturn-tab-profiles"]')).not.toBeNull()
    expect(container.textContent).toContain('20 / 20')
    expect(container.textContent).toContain('4.0 КБ/с')
    expect(container.textContent).toContain('Германия DE-1')
  })

  it('auto-focuses Auth tab when phase is auth_required', async () => {
    await renderVkTurn({ phase: 'auth_required', tunnel_ready: false })
    expect(container.querySelector('[data-testid="vkturn-auth-required-banner"]')).not.toBeNull()
    expect(container.querySelector('[data-testid="vkturn-tab-auth"]')).not.toBeNull()
  })

  it('collapses OAuth form when logged in, expands on toggle, shows QR SVG, silent_token diagnostic, and BanDisclaimerModal', async () => {
    await renderVkTurn()
    const authTabBtn = container.querySelector('[data-testid="vkturn-subtab-auth"]') as HTMLButtonElement
    await act(async () => {
      authTabBtn.click()
    })

    // Collapsed by default when logged in and token is valid
    expect(container.querySelector('[data-testid="vkturn-oauth-qr"]')).toBeNull()
    expect(container.querySelector('[data-testid="vkturn-oauth-input"]')).toBeNull()
    expect(container.querySelector('[data-testid="vkturn-auth-account-status"]')?.textContent).toContain('✓ VK ID 777111')

    // Expand form via "Обновить токен"
    const toggleBtn = container.querySelector('[data-testid="vkturn-toggle-token-form"]') as HTMLButtonElement
    expect(toggleBtn).not.toBeNull()
    await act(async () => {
      toggleBtn.click()
    })

    // QR code rendered via local generateQrSvg
    const qrImg = container.querySelector('[data-testid="vkturn-oauth-qr"] img') as HTMLImageElement
    expect(qrImg).not.toBeNull()
    expect(qrImg.src.startsWith('data:image/svg+xml')).toBe(true)
    expect(VK_AUTH_URL).toContain('oauth.vk.ru')

    // silent_token diagnostic & .input class
    const oauthInput = container.querySelector('[data-testid="vkturn-oauth-input"]') as HTMLTextAreaElement
    expect(oauthInput.className).toContain('input')
    await setInputValue(oauthInput, 'https://id.vk.ru/auth#silent_token=bad123')
    expect(container.querySelector('[data-testid="vkturn-oauth-diagnostic"]')?.textContent).toContain('silent_token')

    // Legacy auth mode button sends "legacy" (not invalid "captcha")
    const legacyBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent === 'Legacy (старый)')!
    expect(legacyBtn).not.toBeNull()
    await act(async () => {
      legacyBtn.click()
    })
    expect(mockApi.saveVkTurnConfig).toHaveBeenCalledWith({ vk_auth_mode: 'legacy' })

    // Click "Авто ВК" -> opens BanDisclaimerModal
    const autoVkBtn = Array.from(container.querySelectorAll('button')).find((b) =>
      b.textContent?.startsWith('Авто ВК'),
    )!
    await act(async () => {
      autoVkBtn.click()
    })
    const modal = container.querySelector('[data-testid="vkturn-ban-disclaimer-modal"]')
    expect(modal).not.toBeNull()

    const acceptBtn = Array.from(modal!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Принять и включить Авто ВК'),
    ) as HTMLButtonElement
    expect(acceptBtn.disabled).toBe(true)

    const checkbox = modal!.querySelector('input[type="checkbox"]') as HTMLInputElement
    await act(async () => {
      checkbox.click()
    })
    expect(acceptBtn.disabled).toBe(false)

    await act(async () => {
      acceptBtn.click()
    })
    expect(mockApi.saveVkTurnConfig).toHaveBeenCalledWith({
      vk_auth_mode: 'auto_js',
      ban_disclaimer_accepted: true,
    })
  })

  it('clamps power options to active profile threads_limit in Core Settings tab and keeps core routing collapsed by default', async () => {
    await renderVkTurn()
    const coreTabBtn = container.querySelector('[data-testid="vkturn-subtab-core"]') as HTMLButtonElement
    await act(async () => {
      coreTabBtn.click()
    })

    expect(container.querySelector('[data-testid="vkturn-tab-core"]')).not.toBeNull()
    // Active profile has threads_limit=40 -> button "40" exists, "50" does not
    const stepButtons = Array.from(container.querySelectorAll('[data-testid="vkturn-tab-core"] button')).map(
      (b) => b.textContent?.trim(),
    )
    expect(stepButtons).toContain('40')
    expect(stepButtons).not.toContain('50')

    // Core routing spoiler collapsed by default
    expect(container.textContent).not.toContain('Доменная маршрутизация')
    const spoilerBtn = Array.from(container.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Внутренняя маршрутизация ядра focsq'),
    )!
    await act(async () => {
      spoilerBtn.click()
    })
    expect(container.textContent).toContain('Mihomo')
    expect(container.textContent).toContain('Доменная маршрутизация')
  })

  it('renders Logs & Core tab and filters logs', async () => {
    await renderVkTurn()
    const logsTabBtn = container.querySelector('[data-testid="vkturn-subtab-logs"]') as HTMLButtonElement
    await act(async () => {
      logsTabBtn.click()
    })

    expect(container.querySelector('[data-testid="vkturn-tab-logs"]')).not.toBeNull()
    expect(container.querySelector('[data-testid="vkturn-logs-pre"]')?.textContent).toContain('focsq ready')

    const filterInput = container.querySelector('input[placeholder="Фильтр по логам…"]') as HTMLInputElement
    await setInputValue(filterInput, 'warning')
    const preText = container.querySelector('[data-testid="vkturn-logs-pre"]')?.textContent || ''
    expect(preText).toContain('test warning')
    expect(preText).not.toContain('focsq ready')
  })

  it('allows manual subscription refresh and HTTP toggle confirmation', async () => {
    await renderVkTurn()
    const refreshAllBtn = Array.from(container.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Обновить все'),
    )!
    await act(async () => {
      refreshAllBtn.click()
    })
    expect(mockApi.refreshVkTurnSubscription).toHaveBeenCalledWith('all')

    const httpCheckbox = Array.from(container.querySelectorAll('label'))
      .find((l) => l.textContent?.includes('Разрешить HTTP для подписок'))!
      .querySelector('input') as HTMLInputElement
    await act(async () => {
      httpCheckbox.click()
    })
    expect(container.textContent).toContain('Разрешить незашифрованный HTTP?')
  })

  it('replaces green VK badges with amber warning and auto-expands OAuth form on auth_required', async () => {
    await renderVkTurn(makeStatus({ phase: 'auth_required', vk_token_present: true, has_token: true }))
    const headerBadge = container.querySelector('[data-testid="vkturn-token-badge"]')
    expect(headerBadge?.textContent).toContain('Токен VK устарел')
    expect(headerBadge?.textContent).not.toContain('VK подключён')

    const authTabBtn = container.querySelector('[data-testid="vkturn-subtab-auth"]') as HTMLButtonElement
    await act(async () => {
      authTabBtn.click()
    })
    const accountStatus = container.querySelector('[data-testid="vkturn-auth-account-status"]')
    expect(accountStatus?.textContent).toContain('Токен VK устарел')
    expect(accountStatus?.textContent).not.toContain('✓')
    // Form and QR auto-expanded without toggle click
    expect(container.querySelector('[data-testid="vkturn-oauth-input"]')).not.toBeNull()
    expect(container.querySelector('[data-testid="vkturn-oauth-qr"]')).not.toBeNull()
  })

  it('applies .input class to all text/password inputs and textareas across VK-tunnel tabs', async () => {
    await renderVkTurn(makeStatus({ vk_hash_mode: 'manual', links: ['https://vk.com/call/join/abc'], links_count: 1 }))

    // Profiles tab
    const profileInputs = container.querySelectorAll('input[type="text"], input[type="password"], textarea')
    expect(profileInputs.length).toBeGreaterThan(0)
    profileInputs.forEach((el) => expect(el.className).toContain('input'))

    // Auth tab (manual link input)
    await act(async () => {
      ;(container.querySelector('[data-testid="vkturn-subtab-auth"]') as HTMLButtonElement).click()
    })
    const authInputs = container.querySelectorAll('input[type="text"], input[type="password"], textarea')
    expect(authInputs.length).toBeGreaterThan(0)
    authInputs.forEach((el) => expect(el.className).toContain('input'))

    // Core settings tab
    await act(async () => {
      ;(container.querySelector('[data-testid="vkturn-subtab-core"]') as HTMLButtonElement).click()
    })
    const coreInputs = container.querySelectorAll('input[type="text"], input[type="password"], textarea')
    expect(coreInputs.length).toBeGreaterThan(0)
    coreInputs.forEach((el) => expect(el.className).toContain('input'))

    // Logs tab
    await act(async () => {
      ;(container.querySelector('[data-testid="vkturn-subtab-logs"]') as HTMLButtonElement).click()
    })
    const logInputs = container.querySelectorAll('input[type="text"], input[type="password"], textarea')
    expect(logInputs.length).toBeGreaterThan(0)
    logInputs.forEach((el) => expect(el.className).toContain('input'))
  })

  it('shows unsupported architecture banner and disables install/toggle buttons when core_supported is false', async () => {
    await renderVkTurn(
      makeStatus({
        arch: 'mipsel',
        core_supported: false,
        unsupported_reason: 'Ядро VK-туннеля (focsq / csqtt) доступно только на роутерах с процессором ARM64 (текущая архитектура: mipsel)',
        installed: false,
        enabled: false,
        phase: 'not_installed',
      }),
    )

    const banner = container.querySelector('[data-testid="vkturn-unsupported-arch-banner"]')
    expect(banner).not.toBeNull()
    expect(banner?.textContent).toContain('mipsel')
    expect(banner?.textContent).toContain('ARM64')

    const installBtn = container.querySelector('[data-testid="vkturn-header-install-btn"]') as HTMLButtonElement
    expect(installBtn).not.toBeNull()
    expect(installBtn.disabled).toBe(true)

    const toggleBtn = container.querySelector('[data-testid="vkturn-toggle-btn"]') as HTMLButtonElement
    expect(toggleBtn).not.toBeNull()
    expect(toggleBtn.disabled).toBe(true)
  })

  it('aborts core install polling promptly when AbortSignal triggers (L-07)', async () => {
    const ac = new AbortController()
    let calls = 0
    const poll = vi.fn(async () => {
      calls += 1
      if (calls === 1) {
        ac.abort()
      }
      return makeStatus({
        installed: false,
        install: { running: true, downloaded: 1024, total: 10240, error: null },
      })
    })
    await expect(
      waitForCoreInstall(poll as any, () => {}, 10, 10000, ac.signal),
    ).resolves.toBeUndefined()
    expect(calls).toBe(1)
  })

  it('shows >50 workers warning, saves idle_auto_scale and probes TURN subnets in core tab', async () => {
    mockApi.testVkTurnSubnets.mockResolvedValue({
      success: true,
      best_subnet_id: '95_163_34_0_24',
      results: [
        { id: '95_163_34_0_24', title: '95.163.34.0/24', cidr: '95.163.34.0/24', tested_ip: '95.163.34.48', ok: true, rtt_ms: 42 },
      ],
    })
    await renderVkTurn(makeStatus({ active_profile_id: 'prof-2', target_streams: 20, links_count: 1 }))

    const coreTabBtn = container.querySelector('[data-testid="vkturn-subtab-core"]') as HTMLButtonElement
    await act(async () => {
      coreTabBtn.click()
    })

    // Select 60 workers -> shows >50 workers warning
    const btn60 = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === '60') as HTMLButtonElement
    await act(async () => {
      btn60.click()
    })
    const warn = container.querySelector('[data-testid="vkturn-workers-warning"]')
    expect(warn).not.toBeNull()
    expect(warn?.textContent).toContain('50')

    // Enable idle_auto_scale
    const idleCheckbox = Array.from(container.querySelectorAll('label'))
      .find((l) => l.textContent?.includes('Снижать потоки в простое'))!
      .querySelector('input') as HTMLInputElement
    await act(async () => {
      idleCheckbox.click()
    })

    // Probe TURN subnets
    const probeBtn = container.querySelector('[data-testid="vkturn-test-subnets-btn"]') as HTMLButtonElement
    await act(async () => {
      probeBtn.click()
    })
    expect(mockApi.testVkTurnSubnets).toHaveBeenCalled()
    expect(container.querySelector('[data-testid="vkturn-subnet-results"]')?.textContent).toContain('42 мс')

    // Save core config includes idle_auto_scale: true
    const saveBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.includes('Сохранить настройки ядра')) as HTMLButtonElement
    await act(async () => {
      saveBtn.click()
    })
    expect(mockApi.saveVkTurnConfig).toHaveBeenCalledWith(expect.objectContaining({ idle_auto_scale: true, streams: 60 }))
  })

  it('shows 48h account ban warning on API 18 and TCP shaping hint when tcp_shaping_suspect is set', async () => {
    await renderVkTurn(
      makeStatus({
        phase: 'auth_required',
        error_reason: 'account_banned',
        last_error: 'Аккаунт VK заблокирован или заморожен (API 18). Не входите в аккаунт 48 часов, используйте другой прогретый аккаунт.',
        tcp_shaping_suspect: true,
        gooby_enabled: false,
      }),
    )
    expect(container.querySelector('[data-testid="vkturn-auth-required-banner"]')?.textContent).toContain('48 часов')
    expect(container.querySelector('[data-testid="vkturn-tcp-shaping-banner"]')?.textContent).toContain('Gooby')
  })
})
