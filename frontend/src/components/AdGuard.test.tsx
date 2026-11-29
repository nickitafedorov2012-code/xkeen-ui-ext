import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { createRoot } from 'react-dom/client'
import { act } from 'react'
import AdGuard from './AdGuard'

vi.mock('../api', () => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiDelete: vi.fn(),
}))

import { apiGet, apiPost } from '../api'

function setupApiMocks(overrides?: {
  status?: Record<string, unknown>
  config?: Record<string, unknown>
  diagnostics?: Record<string, unknown>
}) {
  vi.mocked(apiGet).mockImplementation(async (path: string) => {
    if (path.includes('/adguard/status')) {
      return {
        installed: true,
        running: true,
        protection_enabled: true,
        dns_port: 5353,
        http_port: 3000,
        version: 'v0.107.0',
        ...overrides?.status,
      } as never
    }
    if (path.includes('/adguard/health')) {
      return { ok: true, latency_ms: 5 } as never
    }
    if (path.includes('/adguard/overview')) {
      return {
        num_dns_queries: 100,
        num_blocked_filtering: 10,
        avg_processing_time: 1.2,
        top_queried_domains: [],
        top_blocked_domains: [],
        top_clients: [],
        dns_queries_series: [],
        blocked_series: [],
      } as never
    }
    if (path.includes('/adguard/config')) {
      return {
        enabled: true,
        host: '127.0.0.1',
        http_port: 3000,
        dns_port: 5353,
        integration_mode: 'managed',
        upstream_dns: ['tls://1.1.1.1'],
        failsafe_rollback: false,
        config_path: '/opt/etc/AdGuardHome.yaml',
        ...overrides?.config,
      } as never
    }
    if (path.includes('/adguard/diagnostics')) {
      return {
        port_3000_status: 'active',
        iptables_redirect_active: false,
        detected_service_path: '/opt/etc/init.d/S99adguard',
        detected_config_path: '/opt/etc/AdGuardHome.yaml',
        recommendations: [],
        ...overrides?.diagnostics,
      } as never
    }
    return {} as never
  })
}

describe('AdGuard (AUD-18)', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.clearAllMocks()
  })

  afterEach(() => {
    act(() => {
      root?.unmount()
    })
    container?.remove()
    container = null
    root = null
  })

  it('shows warning instead of ВКЛ 🟢 when iptables redirect is inactive and reflects real watchdog state', async () => {
    setupApiMocks({
      status: { running: true, protection_enabled: true },
      config: { failsafe_rollback: false },
      diagnostics: { iptables_redirect_active: false },
    })

    const notify = vi.fn()
    await act(async () => {
      root?.render(<AdGuard notify={notify} />)
      await Promise.resolve()
      await Promise.resolve()
      await Promise.resolve()
    })

    const dupBtn = container?.querySelector('[data-testid="adguard-duplicated-btn"]')
    expect(dupBtn?.textContent).not.toContain('ВКЛ 🟢')
    expect(dupBtn?.textContent).toContain('НЕТ IPTABLES')

    // Switch to diagnostics tab to verify watchdog badge is not hardcoded Активен
    const diagTab = Array.from(container?.querySelectorAll('button') || []).find((b) =>
      b.textContent?.includes('Диагностика')
    ) as HTMLButtonElement
    await act(async () => {
      diagTab.click()
    })
    const watchdogBadge = container?.querySelector('[data-testid="adguard-watchdog-badge"]')
    expect(watchdogBadge?.textContent).toBe('Отключен')
  })

  it('shows error and never shows ВКЛ 🟢 when protection toggle fails', async () => {
    setupApiMocks({
      status: { running: true, protection_enabled: false },
      diagnostics: { iptables_redirect_active: true },
    })
    vi.mocked(apiPost).mockRejectedValueOnce(new Error('iptables failed'))

    const notify = vi.fn()
    await act(async () => {
      root?.render(<AdGuard notify={notify} />)
      await Promise.resolve()
      await Promise.resolve()
      await Promise.resolve()
    })

    const toggleBtn = container?.querySelector('[data-testid="adguard-protection-toggle"]') as HTMLButtonElement
    await act(async () => {
      toggleBtn.click()
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(notify).toHaveBeenCalledWith(expect.stringContaining('iptables failed'), true)
    expect(container?.querySelector('[data-testid="adguard-duplicated-btn"]')?.textContent).not.toContain('ВКЛ 🟢')
  })

  it('validates DNS port range 1..65535 before saving settings', async () => {
    setupApiMocks()
    const notify = vi.fn()
    await act(async () => {
      root?.render(<AdGuard notify={notify} />)
      await Promise.resolve()
      await Promise.resolve()
      await Promise.resolve()
    })

    const settingsTab = Array.from(container?.querySelectorAll('button') || []).find((b) =>
      b.textContent?.includes('Настройки')
    ) as HTMLButtonElement
    await act(async () => {
      settingsTab.click()
    })

    const portInput = container?.querySelector('[data-testid="adguard-dns-port-input"]') as HTMLInputElement
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set
      setter?.call(portInput, '70000')
      portInput.dispatchEvent(new Event('input', { bubbles: true }))
      portInput.dispatchEvent(new Event('change', { bubbles: true }))
    })

    const form = portInput.closest('form') as HTMLFormElement
    await act(async () => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    })

    expect(notify).toHaveBeenCalledWith('DNS порт должен быть в диапазоне от 1 до 65535', true)
    expect(apiPost).not.toHaveBeenCalledWith('/adguard/config', expect.anything())
  })
})
