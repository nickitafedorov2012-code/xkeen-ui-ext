import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { createRoot } from 'react-dom/client'
import { act } from 'react'
import AdGuard from './AdGuard'
import * as api from '../api'

vi.mock('../api', () => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
}))

const mockStatus = {
  running: true,
  version: '0.107.56',
  protection_enabled: true,
  dns_addresses: ['127.0.0.1', '192.168.1.1'],
  dns_port: 53,
  http_port: 3000,
  language: 'ru',
  start_time: 1720000000,
}

const mockHealth = {
  process_alive: true,
  api_ok: true,
  api_latency_ms: 5,
  dns_listener_ok: true,
  loop_risk: false,
  version: '0.107.56',
  protection_enabled: true,
}

const mockOverview = {
  running: true,
  protection_enabled: true,
  num_dns_queries: 12450,
  num_blocked_filtering: 3210,
  num_replaced_safebrowsing: 12,
  num_replaced_parental: 0,
  num_replaced_safesearch: 45,
  avg_processing_time_ms: 4.2,
  block_percentage: 25.8,
  active_rules_count: 85400,
  top_queried_domains: [
    { domain: 'google.com', count: 1200 },
    { domain: 'apple.com', count: 850 },
  ],
  top_blocked_domains: [
    { domain: 'adservice.google.com', count: 450 },
    { domain: 'telemetry.microsoft.com', count: 320 },
  ],
  top_clients: [
    { ip: '192.168.1.100', name: 'Work PC', count: 4200 },
    { ip: '192.168.1.105', name: 'Phone', count: 2100 },
  ],
}

const mockConfig = {
  enabled: true,
  host: '127.0.0.1',
  http_port: 3000,
  dns_port: 53,
  username: '',
  password: '',
  integration_mode: 'managed' as const,
  upstream_dns: ['tls://1.1.1.1', 'tls://8.8.8.8'],
  failsafe_rollback: true,
  config_path: '/opt/etc/AdGuardHome.yaml',
}

const mockDiagnostics = {
  port_53_status: 'active',
  port_3000_status: 'active',
  dnsmasq_redirect_active: true,
  iptables_redirect_active: true,
  detected_service_path: '/opt/etc/init.d/S99adguardhome',
  detected_config_path: '/opt/etc/AdGuardHome.yaml',
  loop_risk: false,
  recommendations: ['Система работает в штатном режиме.'],
}

describe('AdGuard Component — Dashboard, Query Log, Filtering & Rewrites', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null
  const notifyMock = vi.fn()

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.clearAllMocks()

    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path.includes('/adguard/status')) return Promise.resolve(mockStatus)
      if (path.includes('/adguard/health')) return Promise.resolve(mockHealth)
      if (path.includes('/adguard/overview')) return Promise.resolve(mockOverview)
      if (path.includes('/adguard/config')) return Promise.resolve(mockConfig)
      if (path.includes('/adguard/diagnostics')) return Promise.resolve(mockDiagnostics)
      if (path.includes('/adguard/query-log')) {
        return Promise.resolve({
          data: [
            {
              timestamp: '2026-09-29T20:00:00Z',
              client_ip: '192.168.1.100',
              client_name: 'Work PC',
              question_name: 'adservice.google.com',
              question_type: 'A',
              status: 'Filtered',
              elapsed_ms: 1.5,
              reason: 'FilteredBlockList',
              rule: '||google.com^',
              answer: ['0.0.0.0'],
            },
          ],
        })
      }
      if (path.includes('/adguard/filtering')) {
        return Promise.resolve({
          filters: [
            {
              id: 1,
              name: 'AdGuard Base',
              url: 'https://adguard.com/filters.txt',
              rules_count: 50000,
              enabled: true,
            },
          ],
          user_rules: ['||badsite.com^', '@@||goodsite.com^'],
        })
      }
      if (path.includes('/adguard/rewrites')) {
        return Promise.resolve([
          { domain: 'router.lan', answer: '192.168.1.1' },
          { domain: '*.local', answer: '192.168.1.200' },
        ])
      }
      return Promise.resolve({})
    })

    vi.spyOn(api, 'apiPost').mockResolvedValue({ success: true })
  })

  afterEach(() => {
    act(() => {
      root?.unmount()
    })
    container?.remove()
    container = null
    root = null
    vi.restoreAllMocks()
    notifyMock.mockReset()
  })

  it('renders AdGuard Home banner, version badge, and overview statistics', async () => {
    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
    })

    expect(container?.querySelector('[data-testid="adguard-view"]')).not.toBeNull()
    expect(container?.textContent).toContain('AdGuard Home')
    expect(container?.textContent).toContain('v0.107.56')
    expect(container?.textContent).toContain('Защита включена')
    expect(container?.textContent).toMatch(/12[\s\u00A0,]450/) // DNS queries
    expect(container?.textContent).toMatch(/3[\s\u00A0,]210/) // Blocked queries
    expect(container?.textContent).toContain('25.8%') // Percentage
    expect(container?.textContent).toContain('4.2 мс') // Processing time
  })

  it('toggles protection when protection switch is clicked', async () => {
    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
    })

    const toggleBtn = container?.querySelector('[data-testid="adguard-protection-toggle"]') as HTMLButtonElement
    expect(toggleBtn).not.toBeNull()

    await act(async () => {
      toggleBtn.click()
    })

    expect(api.apiPost).toHaveBeenCalledWith('/adguard/protection', { enabled: false })
    expect(api.apiPost).not.toHaveBeenCalledWith('adblock/toggle', expect.anything())
  })

  it('switches to Query Log tab and displays DNS query items', async () => {
    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
    })

    const queryLogTabBtn = Array.from(container?.querySelectorAll('button') || []).find((b) =>
      b.textContent?.includes('Журнал запросов')
    ) as HTMLButtonElement
    expect(queryLogTabBtn).toBeDefined()

    await act(async () => {
      queryLogTabBtn.click()
    })

    expect(container?.textContent).toContain('adservice.google.com')
    expect(container?.textContent).toContain('192.168.1.100')
    expect(container?.textContent).toContain('Блокировка')
  })

  it('switches to Rewrites tab and displays DNS rewrites table', async () => {
    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
    })

    const rewritesTabBtn = Array.from(container?.querySelectorAll('button') || []).find((b) =>
      b.textContent?.includes('DNS Переопределения')
    ) as HTMLButtonElement
    expect(rewritesTabBtn).toBeDefined()

    await act(async () => {
      rewritesTabBtn.click()
    })

    expect(container?.textContent).toContain('router.lan')
    expect(container?.textContent).toContain('192.168.1.1')
    expect(container?.textContent).toContain('*.local')
  })

  it('switches to Diagnostics tab and displays port statuses', async () => {
    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
    })

    const diagTabBtn = Array.from(container?.querySelectorAll('button') || []).find((b) =>
      b.textContent?.includes('Диагностика и сеть')
    ) as HTMLButtonElement
    expect(diagTabBtn).toBeDefined()

    await act(async () => {
      diagTabBtn.click()
    })

    expect(container?.textContent).toContain('Порт 53 (DNS UDP Listener)')
    expect(container?.textContent).toContain('Открыт и отвечает')
    expect(container?.textContent).toContain('Порт 3000 (Веб-интерфейс)')
  })

  it('triggers start service action when service action button is clicked in stopped state', async () => {
    // Мокаем остановленный сервис
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path.includes('/adguard/status')) return Promise.resolve({ ...mockStatus, running: false })
      if (path.includes('/adguard/health')) return Promise.resolve({ ...mockHealth, process_alive: false })
      if (path.includes('/adguard/overview')) return Promise.resolve({ ...mockOverview, running: false })
      if (path.includes('/adguard/config')) return Promise.resolve(mockConfig)
      if (path.includes('/adguard/diagnostics')) return Promise.resolve(mockDiagnostics)
      return Promise.resolve({})
    })

    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
    })

    const startBtn = container?.querySelector('[data-testid="adguard-service-action-btn"]') as HTMLButtonElement
    expect(startBtn).not.toBeNull()
    expect(startBtn.textContent).toContain('Запуск')

    await act(async () => {
      startBtn.click()
    })

    expect(api.apiPost).toHaveBeenCalledWith('/adguard/service', { action: 'start' })
  })

  it('renders install button and banner when AdGuard Home is not installed, and triggers install', async () => {
    // Мокаем неустановленный сервис (нет путей, нет версии, running: false)
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path.includes('/adguard/status')) return Promise.resolve({ running: false })
      if (path.includes('/adguard/health')) return Promise.resolve({ process_alive: false })
      if (path.includes('/adguard/overview')) return Promise.resolve({ running: false })
      if (path.includes('/adguard/config')) return Promise.resolve(mockConfig)
      if (path.includes('/adguard/diagnostics')) return Promise.resolve({
        port_53_status: 'inactive',
        port_3000_status: 'inactive',
        dnsmasq_redirect_active: false,
        iptables_redirect_active: false,
        detected_service_path: null,
        detected_config_path: null,
        loop_risk: false,
        recommendations: [],
      })
      return Promise.resolve({})
    })

    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
    })

    expect(container?.textContent).toContain('Не установлен')
    expect(container?.textContent).toContain('AdGuard Home не установлен на роутере')

    const installBtn = container?.querySelector('[data-testid="adguard-install-btn"]') as HTMLButtonElement
    expect(installBtn).not.toBeNull()
    expect(installBtn.textContent).toContain('Установить AGH')

    await act(async () => {
      installBtn.click()
    })

    expect(api.apiPost).toHaveBeenCalledWith('/adguard/install')
  })
  it('bug 133: saving integration settings sends only changed fields, never enabled/dns_port snapshot', async () => {
    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
    })
    const settingsTab = container?.querySelector('[data-testid="subtab-settings"]') as HTMLButtonElement
    await act(async () => {
      settingsTab.click()
    })
    const form = container?.querySelector('form') as HTMLFormElement
    const hostInput = form.querySelector('input[type="text"]') as HTMLInputElement
    expect(hostInput.value).toBe('127.0.0.1')
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!
    await act(async () => {
      setter.call(hostInput, '10.0.0.5')
      hostInput.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await act(async () => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    })
    const calls = vi.mocked(api.apiPost).mock.calls.filter((c) => c[0] === '/adguard/config')
    expect(calls).toHaveLength(1)
    expect(calls[0][1]).toEqual({ host: '10.0.0.5' })
  })
  it('bug 134: quick block posts fresh server rules plus the new rule, never the unsaved editor text', async () => {
    // Баг 134: «Заблокировать» в журнале отправлял весь текст редактора — несохранённые правки и устаревший
    // список; правила, добавленные в веб-UI AdGuard Home после загрузки, стирались; при ошибке поле не откатывалось.
    let serverRules = ['||badsite.com^', '@@||goodsite.com^']
    const baseGet = vi.mocked(api.apiGet).getMockImplementation()!
    vi.mocked(api.apiGet).mockImplementation((path: string) => {
      if (path.includes('/adguard/query-log')) {
        return Promise.resolve({
          data: [
            { timestamp: '2026-09-29T20:00:00Z', client_ip: '192.168.1.100', question_name: 'ok.example', question_type: 'A', status: 'NotFilteredNotFound', elapsed_ms: 1 },
            { timestamp: '2026-09-29T20:00:01Z', client_ip: '192.168.1.100', question_name: 'fail.example', question_type: 'A', status: 'NotFilteredNotFound', elapsed_ms: 1 },
          ],
        })
      }
      if (path.includes('/adguard/filtering')) return Promise.resolve({ filters: [], user_rules: serverRules })
      return baseGet(path)
    })
    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
    })
    await act(async () => {
      ;(container?.querySelector('[data-testid="subtab-filtering"]') as HTMLButtonElement).click()
    })
    const editor = container?.querySelector('textarea.agh-rules-editor') as HTMLTextAreaElement
    expect(editor.value).toBe('||badsite.com^\n@@||goodsite.com^')
    const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!
    await act(async () => {
      setter.call(editor, '||badsite.com^\n@@||goodsite.com^\n||draft.example^')
      editor.dispatchEvent(new Event('input', { bubbles: true }))
    })
    // Пока пользователь редактировал, в веб-UI AGH добавили правило
    serverRules = ['||badsite.com^', '@@||goodsite.com^', '||fromweb.example^']
    await act(async () => {
      ;(container?.querySelector('[data-testid="subtab-querylog"]') as HTMLButtonElement).click()
    })
    const blockBtns = () =>
      Array.from(container?.querySelectorAll('button') || []).filter((b) => b.textContent?.trim() === 'Заблокировать')
    expect(blockBtns()).toHaveLength(2)
    await act(async () => {
      blockBtns()[0].click()
    })
    const calls = vi.mocked(api.apiPost).mock.calls.filter((c) => c[0] === '/adguard/filtering/rules')
    expect(calls).toHaveLength(1)
    expect(calls[0][1]).toEqual({ rules: ['||badsite.com^', '@@||goodsite.com^', '||fromweb.example^', '||ok.example^'] })
    // Ошибка сохранения не меняет редактор
    serverRules = ['||badsite.com^', '@@||goodsite.com^', '||fromweb.example^', '||ok.example^']
    vi.mocked(api.apiPost).mockRejectedValueOnce(new Error('boom'))
    const editorBefore = editor.value
    await act(async () => {
      blockBtns()[1].click()
    })
    expect(editor.value).toBe(editorBefore)
    expect(editor.value).not.toContain('fail.example')
  })

  it('anti-regression (AUD-18): shows warning instead of ВКЛ 🟢 when iptables redirect is inactive and reflects real watchdog state', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path.includes('/adguard/status')) return Promise.resolve({ ...mockStatus, running: true, protection_enabled: true })
      if (path.includes('/adguard/health')) return Promise.resolve(mockHealth)
      if (path.includes('/adguard/overview')) return Promise.resolve(mockOverview)
      if (path.includes('/adguard/config')) return Promise.resolve({ ...mockConfig, failsafe_rollback: false })
      if (path.includes('/adguard/diagnostics')) return Promise.resolve({ ...mockDiagnostics, iptables_redirect_active: false })
      return Promise.resolve({})
    })

    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(container?.querySelector('[data-testid="adguard-duplicated-btn"]')).toBeNull()
    const toggleBtn = container?.querySelector('[data-testid="adguard-protection-toggle"]')
    expect(toggleBtn?.textContent).not.toContain('Защита включена')
    expect(toggleBtn?.textContent).toContain('НЕТ IPTABLES')

    const diagTabBtn = Array.from(container?.querySelectorAll('button') || []).find((b) =>
      b.textContent?.includes('Диагностика и сеть')
    ) as HTMLButtonElement
    await act(async () => {
      diagTabBtn.click()
    })
    const watchdogBadge = container?.querySelector('[data-testid="adguard-watchdog-badge"]')
    expect(watchdogBadge?.textContent).toBe('Отключен')
  })

  it('anti-regression (AUD-18): shows error and never shows ВКЛ 🟢 when protection toggle fails', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path.includes('/adguard/status')) return Promise.resolve({ ...mockStatus, running: true, protection_enabled: false })
      if (path.includes('/adguard/health')) return Promise.resolve(mockHealth)
      if (path.includes('/adguard/overview')) return Promise.resolve(mockOverview)
      if (path.includes('/adguard/config')) return Promise.resolve(mockConfig)
      if (path.includes('/adguard/diagnostics')) return Promise.resolve(mockDiagnostics)
      return Promise.resolve({})
    })
    vi.spyOn(api, 'apiPost').mockRejectedValueOnce(new Error('iptables failed'))

    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    const toggleBtn = container?.querySelector('[data-testid="adguard-protection-toggle"]') as HTMLButtonElement
    await act(async () => {
      toggleBtn.click()
      await Promise.resolve()
    })

    expect(notifyMock).toHaveBeenCalledWith(expect.stringContaining('iptables failed'), true)
    expect(container?.querySelector('[data-testid="adguard-protection-toggle"]')?.textContent).not.toContain('Защита включена')
  })

  it('anti-regression (AUD-18): validates DNS port range 1..65535 before saving settings', async () => {
    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    const settingsTab = container?.querySelector('[data-testid="subtab-settings"]') as HTMLButtonElement
    await act(async () => {
      settingsTab.click()
    })

    const portInput = container?.querySelector('[data-testid="adguard-dns-port-input"]') as HTMLInputElement
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!
    await act(async () => {
      setter.call(portInput, '70000')
      portInput.dispatchEvent(new Event('input', { bubbles: true }))
      portInput.dispatchEvent(new Event('change', { bubbles: true }))
    })

    const form = portInput.closest('form') as HTMLFormElement
    await act(async () => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    })

    expect(notifyMock).toHaveBeenCalledWith('DNS порт должен быть в диапазоне от 1 до 65535', true)
    expect(api.apiPost).not.toHaveBeenCalledWith('/adguard/config', expect.anything())
  })

  it('hides duplicate toggle button and hides dead Веб-панель AGH link when uninstalled', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path.includes('/adguard/status')) {
        return Promise.resolve({ running: false, protection_enabled: false })
      }
      if (path.includes('/adguard/health')) return Promise.resolve({ ok: true })
      if (path.includes('/adguard/overview')) return Promise.resolve(mockOverview)
      if (path.includes('/adguard/config')) return Promise.resolve(mockConfig)
      if (path.includes('/adguard/diagnostics')) {
        return Promise.resolve({
          ...mockDiagnostics,
          detected_service_path: '',
          detected_config_path: '',
        })
      }
      return Promise.resolve({})
    })

    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(container?.querySelector('[data-testid="adguard-duplicated-btn"]')).toBeNull()
    expect(container?.textContent).not.toContain('Веб-панель AGH')
    expect(container?.querySelector('[data-testid="adguard-install-btn"]')).not.toBeNull()
  })

  it('renders AdGuard install progress bar with percentage and byte stats while running', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path.includes('/adguard/install/status')) {
        return Promise.resolve({
          running: true,
          stage: 'downloading',
          stage_label: 'Скачивание (CDN static.adguard.com, Прокси :7890): 7.5 / 15.0 МБ · 512 КБ/с',
          percent: 42,
          downloaded_bytes: 7_864_320,
          total_bytes: 15_728_640,
          speed_bps: 524_288,
          source_label: 'CDN static.adguard.com',
          route: 'Прокси :7890',
          output: null,
          error: null,
        })
      }
      if (path.includes('/adguard/status')) {
        return Promise.resolve({ running: false, protection_enabled: false })
      }
      if (path.includes('/adguard/health')) return Promise.resolve({ ok: true })
      if (path.includes('/adguard/overview')) return Promise.resolve(mockOverview)
      if (path.includes('/adguard/config')) return Promise.resolve(mockConfig)
      if (path.includes('/adguard/diagnostics')) {
        return Promise.resolve({
          ...mockDiagnostics,
          detected_service_path: '',
          detected_config_path: '',
        })
      }
      return Promise.resolve({})
    })

    await act(async () => {
      root!.render(<AdGuard notify={notifyMock} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    const box = container?.querySelector('[data-testid="adguard-install-progress"]')
    expect(box).not.toBeNull()
    expect(box?.textContent).toContain('42%')
    expect(box?.textContent).toContain('CDN static.adguard.com')
    const fill = container?.querySelector('[data-testid="adguard-install-progress-fill"]') as HTMLElement
    expect(fill).not.toBeNull()
    expect(fill.style.width).toBe('42%')
  })
})
