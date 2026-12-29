import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { createRoot } from 'react-dom/client'
import { act } from 'react'
import { MultiWanWidget } from './MultiWanWidget'

vi.mock('../api', () => ({
  apiGet: vi.fn(),
}))

import { apiGet } from '../api'
import { makeMultiWanChannel, makeMultiWanStatus } from '../test/fixtures'

const mockedApiGet = vi.mocked<(path: string, signal?: AbortSignal, timeoutMs?: number) => Promise<unknown>>(apiGet)

describe('MultiWanWidget', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.clearAllMocks()
    mockedApiGet.mockResolvedValue(makeMultiWanStatus())
  })

  afterEach(() => {
    act(() => {
      root?.unmount()
    })
    container?.remove()
    container = null
    root = null
  })

  it('renders aggregate speed, per-channel speeds/pings, and Hot-Swap banner on failover', async () => {
    mockedApiGet.mockResolvedValueOnce(
      makeMultiWanStatus({
        active_count: 1,
        total_rx_mbps: 30.0,
        total_tx_mbps: 7.0,
        wan_marks_spec: '0x10000000:100',
        channels: [
          makeMultiWanChannel({ effective_weight: 100 }),
          makeMultiWanChannel({
            rci_id: 'WifiMaster1/WifiStation0',
            name: 'Modem-2',
            linux_iface: 'apcli1',
            ipv4: '192.168.2.52',
            gateway: '192.168.2.1',
            slot: 1,
            table_id: 181,
            fwmark_hex: '0x20000000',
            state: 'offline',
            rx_mbps: 0.0,
            tx_mbps: 0.0,
            rtt_ms: null,
            loss_pct: 100,
            effective_weight: 0,
          }),
        ],
      })
    )

    await act(async () => {
      root?.render(<MultiWanWidget onSwitchTab={vi.fn()} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(container?.querySelector('[data-testid="multiwan-dashboard-widget"]')).toBeTruthy()
    expect(container?.textContent).toContain('Активно каналов: 1')
    expect(container?.textContent).toContain('Modem-1 (apcli0): 100% · ↓ 30.0 ↑ 7.0 Мбит/с · 24 мс')
    expect(container?.querySelector('[data-testid="multiwan-hotswap-banner"]')?.textContent).toContain('Hot-Swap активен')
  })

  it('renders captive portal and vk_excluded notes in channel badges', async () => {
    mockedApiGet.mockResolvedValueOnce(
      makeMultiWanStatus({
        active_count: 1,
        total_rx_mbps: 15.0,
        total_tx_mbps: 3.0,
        wan_marks_spec: '0x10000000:100',
        channels: [
          makeMultiWanChannel({
            rci_id: 'UsbQmi0',
            name: 'Modem-1',
            kind: 'modem',
            linux_iface: 'cdc_br0',
            ipv4: '192.168.8.139',
            gateway: '192.168.8.1',
            rx_mbps: 15.0,
            tx_mbps: 3.0,
            rtt_ms: 40,
            effective_weight: 100,
            vk_excluded: true,
            vk_streams: 0,
          }),
          makeMultiWanChannel({
            rci_id: 'CdcEthernet0',
            name: 'Modem-2',
            kind: 'modem',
            linux_iface: 'cdc_br1',
            ipv4: '192.168.9.100',
            gateway: '192.168.9.1',
            slot: 1,
            table_id: 181,
            fwmark_hex: '0x20000000',
            state: 'offline',
            rx_mbps: 0.0,
            tx_mbps: 0.0,
            rtt_ms: null,
            loss_pct: 100,
            effective_weight: 0,
            probe_reason: 'captive_or_tls_reset',
          }),
        ],
      })
    )

    await act(async () => {
      root?.render(<MultiWanWidget onSwitchTab={vi.fn()} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(container?.querySelector('[data-testid="multiwan-widget-channel-cdc_br0"]')?.textContent).toContain(
      'VK: 0 пот.'
    )
    expect(container?.querySelector('[data-testid="multiwan-widget-channel-cdc_br1"]')?.textContent).toContain(
      'Заглушка оператора'
    )
    expect(container?.querySelector('[data-testid="multiwan-widget-channel-cdc_br0"]')?.className).toContain('tabular-nums')
  })

  it('skips polling when document.hidden, prevents in-flight overlap, and aborts on unmount', async () => {
    vi.useFakeTimers()
    const hiddenSpy = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true)
    const signals: AbortSignal[] = []
    mockedApiGet.mockImplementation((_path: string, signal?: AbortSignal) => {
      if (signal) signals.push(signal)
      return new Promise(() => {})
    })

    try {
      await act(async () => {
        root?.render(<MultiWanWidget onSwitchTab={vi.fn()} />)
      })
      expect(apiGet).not.toHaveBeenCalled()

      hiddenSpy.mockReturnValue(false)
      await act(async () => {
        vi.advanceTimersByTime(4000)
      })
      expect(apiGet).toHaveBeenCalledTimes(1)

      // Пока первый запрос не завершился, следующий интервал не запускает второй
      await act(async () => {
        vi.advanceTimersByTime(4000)
      })
      expect(apiGet).toHaveBeenCalledTimes(1)
      expect(signals[0]?.aborted).toBe(false)

      await act(async () => {
        root?.unmount()
      })
      root = null
      expect(signals[0]?.aborted).toBe(true)
    } finally {
      vi.useRealTimers()
    }
  })
})
