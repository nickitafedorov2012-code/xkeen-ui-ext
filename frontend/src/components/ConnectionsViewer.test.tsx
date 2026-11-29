import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { createRoot } from 'react-dom/client'
import { act } from 'react'
import ConnectionsViewer from './ConnectionsViewer'
import * as api from '../api'

vi.mock('../api', () => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiDelete: vi.fn(),
}))

describe('ConnectionsViewer — «В прокси»', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null
  const notifyMock = vi.fn()

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.clearAllMocks()
    vi.mocked(api.apiGet).mockImplementation((path: string) => {
      if (path === 'connections') return Promise.resolve({ connections: [], downloadTotal: 0, uploadTotal: 0 })
      if (path === 'devices') return Promise.resolve({ devices: [] })
      if (path === 'domains') return Promise.resolve({ direct: ['keep.example'], force: ['old.example'] })
      if (path === 'devices/domain-rules') return Promise.resolve({ rules: {} })
      return Promise.resolve({})
    })
    vi.mocked(api.apiDelete).mockResolvedValue({})
  })

  afterEach(() => {
    act(() => {
      root?.unmount()
    })
    container?.remove()
    container = null
    root = null
  })

  it('bug 136: force-add failure reports the error and never falls back to read-modify-write of domains', async () => {
    // Баг 136: при любой ошибке force-add (таймаут, когда бэкенд уже применил; ошибка валидации) шёл запасной
    // путь — повторное применение, read-modify-write `domains` (гонка с другими вкладками) и правило с
    // жёсткой целью `PROXY` в обход проверок сервера.
    vi.mocked(api.apiPost).mockImplementation((path: string) => {
      if (path === 'domains/force-add') return Promise.reject(new Error('Некорректный домен'))
      return Promise.resolve({ success: true })
    })
    await act(async () => {
      root!.render(<ConnectionsViewer notify={notifyMock} />)
    })
    const openBtn = Array.from(container?.querySelectorAll('button') || []).find((b) =>
      b.textContent?.includes('В прокси по домену')
    ) as HTMLButtonElement
    await act(async () => {
      openBtn.click()
    })
    const form = container?.querySelector('form') as HTMLFormElement
    const input = form.querySelector('input[type="text"]') as HTMLInputElement
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!
    await act(async () => {
      setter.call(input, 'new.example')
      input.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await act(async () => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    })
    const posted = vi.mocked(api.apiPost).mock.calls.map((c) => c[0])
    expect(posted).toEqual(['domains/force-add'])
    expect(vi.mocked(api.apiGet).mock.calls.map((c) => c[0])).not.toContain('devices/domain-rules')
    expect(notifyMock).toHaveBeenCalledWith(expect.stringContaining('Некорректный домен'), true)
    expect(notifyMock.mock.calls.some((c) => String(c[0]).startsWith('✓'))).toBe(false)
  })

  it('anti-regression (AUD-41): encodes connection id with encodeURIComponent when closing a connection', async () => {
    vi.mocked(api.apiGet).mockImplementation((path: string) => {
      if (path.startsWith('connections')) {
        return Promise.resolve({
          downloadTotal: 1024,
          uploadTotal: 512,
          connections: [
            {
              id: 'conn/with spaces?and#special',
              metadata: {
                network: 'tcp',
                type: 'HTTPS',
                sourceIP: '192.168.1.50',
                sourcePort: '54321',
                destinationIP: '1.1.1.1',
                destinationPort: '443',
                host: 'example.com',
                dnsMode: 'normal',
                processPath: '',
              },
              upload: 100,
              download: 200,
              start: new Date().toISOString(),
              chains: ['DIRECT'],
              rule: 'Match',
              rulePayload: '',
            },
          ],
        })
      }
      if (path === 'devices') return Promise.resolve({ devices: [] })
      if (path === 'domains') return Promise.resolve({ direct: [], force: [] })
      if (path === 'devices/domain-rules') return Promise.resolve({ rules: {} })
      return Promise.resolve({})
    })

    await act(async () => {
      root!.render(<ConnectionsViewer notify={notifyMock} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    const closeBtn = Array.from(container?.querySelectorAll('button') || []).find((b) =>
      b.getAttribute('title')?.includes('Разорвать') || b.textContent?.includes('✕')
    ) as HTMLButtonElement
    expect(closeBtn).toBeTruthy()

    await act(async () => {
      closeBtn.click()
      await Promise.resolve()
    })

    expect(api.apiDelete).toHaveBeenCalledWith(
      `connections/${encodeURIComponent('conn/with spaces?and#special')}`
    )
  })

  it('removes duplicate Diagnostics subtab, uses ToggleSwitch for auto-refresh, and stabilizes group button width', async () => {
    await act(async () => {
      root!.render(<ConnectionsViewer notify={notifyMock} />)
    })

    expect(container?.textContent).not.toContain('Диагностика сети')
    const autoRefreshSwitch = container?.querySelector('[data-testid="connections-autorefresh-toggle"]') as HTMLButtonElement
    expect(autoRefreshSwitch).toBeTruthy()
    expect(autoRefreshSwitch.getAttribute('role')).toBe('switch')
    expect(autoRefreshSwitch.getAttribute('aria-checked')).toBe('true')

    const groupBtn = container?.querySelector('[data-testid="connections-group-apps-btn"]') as HTMLButtonElement
    expect(groupBtn).toBeTruthy()
    expect(groupBtn.className).toContain('btn-group-apps')
    expect(groupBtn.style.minWidth).toBe('162px')
    expect(groupBtn.textContent).toContain('По приложениям')

    await act(async () => {
      groupBtn.click()
    })
    expect(groupBtn.textContent).toContain('Группировка: Вкл')
    expect(groupBtn.style.minWidth).toBe('162px')
  })
})
