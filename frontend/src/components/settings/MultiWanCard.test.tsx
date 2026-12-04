import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { createRoot } from 'react-dom/client'
import { act } from 'react'
import { MultiWanCard } from './MultiWanCard'

vi.mock('../../api', () => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
}))

import { apiGet, apiPost } from '../../api'

const sampleStatus = {
  enabled: true,
  mode: 'manual',
  single_ip_subscriptions: true,
  active_count: 2,
  total_rx_mbps: 42.5,
  total_tx_mbps: 11.2,
  wan_marks_spec: '0x10000000:60@192.168.10.22,0x20000000:40@192.168.2.52',
  last_reconcile_ts: 1700000000,
  last_error: null,
  channels: [
    {
      rci_id: 'WifiMaster0/WifiStation0',
      name: 'Modem-1',
      kind: 'wisp',
      linux_iface: 'apcli0',
      ipv4: '192.168.10.22',
      gateway: '192.168.10.1',
      slot: 0,
      table_id: 180,
      fwmark_hex: '0x10000000',
      enabled: true,
      state: 'online',
      flapping: false,
      rx_mbps: 25.0,
      tx_mbps: 6.0,
      rtt_ms: 28,
      loss_pct: 0,
      manual_weight: 60,
      effective_weight: 60,
    },
    {
      rci_id: 'WifiMaster1/WifiStation0',
      name: 'Modem-2',
      kind: 'wisp',
      linux_iface: 'apcli1',
      ipv4: '192.168.2.52',
      gateway: '192.168.2.1',
      slot: 1,
      table_id: 181,
      fwmark_hex: '0x20000000',
      enabled: true,
      state: 'standby',
      flapping: false,
      rx_mbps: 17.5,
      tx_mbps: 5.2,
      rtt_ms: 35,
      loss_pct: 0,
      manual_weight: 0,
      effective_weight: 0,
    },
  ],
}

const idleAutoTune = {
  running: false,
  generation: 0,
  stage: 'idle',
  progress_pct: 0,
  current_step_label: '',
  started_ts: 0,
  finished_ts: null,
  elapsed_secs: 0,
  auto_apply: true,
  applied: false,
  log_lines: [],
  per_wan: [],
  direct_result: null,
  vk_steps: [],
  recommendation: null,
  error: null,
}

describe('MultiWanCard', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.clearAllMocks()
    vi.mocked(apiGet).mockImplementation(async (path: string) => {
      if (path === 'multiwan/autotune/status') return idleAutoTune as never
      return sampleStatus as never
    })
    vi.mocked(apiPost).mockResolvedValue(sampleStatus as never)
  })

  afterEach(() => {
    act(() => {
      root?.unmount()
    })
    container?.remove()
    container = null
    root = null
  })

  it('renders channels, weights, standby badge, collision/flapping warnings, and toggles mode', async () => {
    vi.mocked(apiGet).mockResolvedValueOnce({
      ...sampleStatus,
      gateway_collision_warning: 'Обнаружена коллизия адресов модемов: совпадает шлюз 192.168.8.1',
      channels: [
        sampleStatus.channels[0],
        {
          ...sampleStatus.channels[1],
          state: 'quarantine',
          flapping: true,
        },
      ],
    } as never)

    const notify = vi.fn()
    await act(async () => {
      root?.render(<MultiWanCard notify={notify} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(container?.querySelector('[data-testid="multiwan-channel-apcli0"]')).toBeTruthy()
    expect(container?.querySelector('[data-testid="multiwan-channel-apcli1"]')).toBeTruthy()
    expect(container?.textContent).toContain('⚡ Автоматически')
    expect(container?.textContent).toContain('🎛️ Вручную (%)')
    expect(container?.textContent).toContain('🟢 Активен')
    expect(container?.textContent).toContain('🟡 Нестабилен')
    expect(container?.textContent).toContain('🛡️ Защита платных подписок от бана за 2 IP')
    expect(container?.textContent).toContain('Доля: 60%')
    expect(container?.querySelector('[data-testid="multiwan-collision-warning"]')?.textContent).toContain('192.168.8.1')
    expect(container?.querySelector('[data-testid="multiwan-flapping-warning-apcli1"]')?.textContent).toContain(
      'Канал часто обрывается — проверьте питание USB-хаба или уровень сигнала'
    )

    const autoBtn = container?.querySelector('[data-testid="multiwan-mode-auto"]') as HTMLButtonElement
    await act(async () => {
      autoBtn.click()
      await Promise.resolve()
    })
    expect(apiPost).toHaveBeenCalledWith('multiwan/config', { mode: 'auto' })
  })

  it('calls notify with error=true on failure and debounces weight slider (AUD-33)', async () => {
    vi.useFakeTimers()
    const notify = vi.fn()
    await act(async () => {
      root?.render(<MultiWanCard notify={notify} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    // 1. Slider debounce
    const slider = container?.querySelector('[data-testid="multiwan-weight-apcli0"]') as HTMLInputElement
    expect(slider).toBeTruthy()
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set
      setter?.call(slider, '80')
      slider.dispatchEvent(new Event('input', { bubbles: true }))
      slider.dispatchEvent(new Event('change', { bubbles: true }))
      setter?.call(slider, '75')
      slider.dispatchEvent(new Event('input', { bubbles: true }))
      slider.dispatchEvent(new Event('change', { bubbles: true }))
    })
    expect(apiPost).not.toHaveBeenCalled()

    await act(async () => {
      vi.advanceTimersByTime(350)
      await Promise.resolve()
    })
    expect(apiPost).toHaveBeenCalledTimes(1)

    // 2. Error toast passes true (not false)
    vi.mocked(apiPost).mockRejectedValueOnce(new Error('save failed'))
    const toggleBtn = container?.querySelector('[data-testid="multiwan-toggle-btn"]') as HTMLButtonElement
    await act(async () => {
      toggleBtn.click()
      await Promise.resolve()
      await Promise.resolve()
    })
    expect(notify).toHaveBeenCalledWith('save failed', true)
    vi.useRealTimers()
  })

  it('renders captive portal TLS failure and VK UDP blocked diagnostics', async () => {
    vi.mocked(apiGet).mockResolvedValueOnce({
      ...sampleStatus,
      channels: [
        {
          ...sampleStatus.channels[0],
          state: 'online',
          vk_excluded: true,
          vk_streams: 0,
          probe_reason: 'vk_udp_blocked',
        },
        {
          ...sampleStatus.channels[1],
          state: 'offline',
          flapping: false,
          rtt_ms: null,
          loss_pct: 100,
          effective_weight: 0,
          probe_reason: 'captive_or_tls_reset',
        },
      ],
    } as never)

    await act(async () => {
      root?.render(<MultiWanCard notify={vi.fn()} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(container?.querySelector('[data-testid="multiwan-vk-excluded-apcli0"]')?.textContent).toContain(
      'VK-туннель: 0 потоков (UDP заблокирован)'
    )
    expect(container?.querySelector('[data-testid="multiwan-state-badge-apcli1"]')?.textContent).toContain(
      'Заглушка оператора (нет TLS)'
    )
  })

  it('starts autotune with auto_apply=true, shows live progress bar and VK ladder results', async () => {
    const runningState = {
      ...idleAutoTune,
      running: true,
      generation: 1,
      stage: 'vk_ladder',
      progress_pct: 64,
      elapsed_secs: 28,
      current_step_label: 'VK-туннель: замер 3 ссыл. / 60 потоков (8 с)…',
      log_lines: ['Этап 1: тест канала Modem-1', 'Этап 3: адаптивный разгон VK-туннеля'],
      per_wan: [
        {
          rci_id: 'WifiMaster0/WifiStation0',
          name: 'Modem-1',
          linux_iface: 'apcli0',
          max_mbps: 30.2,
          cpu_max_core_pct: 42,
          recommended_weight: 35,
        },
      ],
      vk_steps: [
        {
          label: 'База (1 ссыл. / 40 пот.)',
          links_count: 1,
          streams: 40,
          extra_threads: false,
          allow_hash_redistribution: false,
          connected_streams: 40,
          csq0_mbps: 21.9,
          wan_sum_mbps: 23.9,
          per_wan_mbps: {},
          cpu_avg_pct: 70,
          cpu_max_core_pct: 71,
          rx_drops: 0,
          tx_drops: 0,
          is_baseline: true,
          is_best: false,
        },
        {
          label: '3 ссыл. / 60 пот.',
          links_count: 3,
          streams: 60,
          extra_threads: false,
          allow_hash_redistribution: false,
          connected_streams: 60,
          csq0_mbps: 71.9,
          wan_sum_mbps: 83.8,
          per_wan_mbps: {},
          cpu_avg_pct: 97,
          cpu_max_core_pct: 98,
          rx_drops: 0,
          tx_drops: 0,
          is_baseline: false,
          is_best: true,
        },
      ],
    }

    vi.mocked(apiPost).mockResolvedValueOnce(runningState as never)
    const notify = vi.fn()
    await act(async () => {
      root?.render(<MultiWanCard notify={notify} />)
      await Promise.resolve()
      await Promise.resolve()
    })

    const startBtn = container?.querySelector('[data-testid="multiwan-autotune-start-btn"]') as HTMLButtonElement
    expect(startBtn).toBeTruthy()
    await act(async () => {
      startBtn.click()
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(apiPost).toHaveBeenCalledWith('multiwan/autotune/start', {
      auto_apply: true,
      allow_create_vk_links: true,
      test_direct: true,
      test_vkturn: true,
      duration_secs: 8,
    })
    expect(container?.querySelector('[role="progressbar"]')?.getAttribute('aria-valuenow')).toBe('64')
    expect(container?.textContent).toContain('64% · ⏱ 28 с')
    expect(container?.textContent).toContain('71.9 Мбит/с')
    expect(container?.querySelector('[data-testid="multiwan-autotune-cancel-btn"]')).toBeTruthy()
  })
})
