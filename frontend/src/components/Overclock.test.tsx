import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { createRoot, type Root } from 'react-dom/client'
import { act } from 'react'
import Overclock, { type OverclockStatus } from './Overclock'

const mockApiGet = vi.fn()
const mockApiPost = vi.fn()

vi.mock('../api', () => ({
  apiGet: (...args: unknown[]) => mockApiGet(...args),
  apiPost: (...args: unknown[]) => mockApiPost(...args),
}))

const baseStatus: OverclockStatus = {
  supported: true,
  can_apply: true,
  method: 'mt7981_lkm',
  method_label: 'MT7981 ARMPLL (модуль ядра)',
  soc_model: 'Keenetic KN-3811',
  soc_compatible: 'keenetic,kn-3811, mediatek,mt7981',
  arch: 'aarch64',
  kernel_version: '4.9-ndm-5',
  cpu_cores: 2,
  current_freq_mhz: 1300,
  stock_freq_mhz: 1300,
  min_freq_mhz: 1000,
  max_freq_mhz: 1600,
  target_freq_mhz: 1300,
  available_freqs_mhz: [1300, 1400, 1500, 1600],
  cpu_temp_c: 59.8,
  cpu_load_percent: 3,
  thermal_limit_c: 85,
  apply_on_boot: false,
  lkm_installed: true,
  lkm_path: '/opt/lib/modules/mt7981_oc.ko',
  pending_confirm: false,
  confirm_remaining_secs: null,
  last_benchmark: null,
  note: 'Динамическое управление частотой ARMPLL до 1600 МГц.',
}

describe('Overclock tab', () => {
  let container: HTMLDivElement | null = null
  let root: Root | null = null

  beforeEach(() => {
    vi.clearAllMocks()
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
  })

  afterEach(() => {
    act(() => {
      root?.unmount()
    })
    container?.remove()
    container = null
    root = null
  })

  it('renders live CPU telemetry and allows selecting and applying 1600 MHz', async () => {
    mockApiGet.mockResolvedValue(baseStatus)
    mockApiPost.mockResolvedValue({
      applied_freq_mhz: 1600,
      actual_freq_mhz: 1600,
      pending_confirm: true,
      confirm_timeout_secs: 45,
    })
    const notify = vi.fn()

    await act(async () => {
      root!.render(<Overclock notify={notify} />)
    })

    expect(container!.querySelector('[data-testid="oc-current-freq"]')?.textContent).toContain('1300 МГц')
    expect(container!.querySelector('[data-testid="oc-temp"]')?.textContent).toContain('59.8 °C')

    const btn1600 = container!.querySelector('[data-testid="oc-freq-1600"]') as HTMLButtonElement
    expect(btn1600).not.toBeNull()
    await act(async () => {
      btn1600.click()
    })

    const applyBtn = container!.querySelector('[data-testid="oc-apply-btn"]') as HTMLButtonElement
    await act(async () => {
      applyBtn.click()
    })

    expect(mockApiPost).toHaveBeenCalledWith('/overclock/apply', {
      freq_mhz: 1600,
      thermal_limit_c: 85,
      apply_on_boot: false,
    })
    expect(notify).toHaveBeenCalledWith(expect.stringContaining('1600 МГц'))
  })

  it('runs CPU benchmark and displays results table', async () => {
    mockApiGet.mockResolvedValue(baseStatus)
    mockApiPost.mockResolvedValue({
      ops_per_sec: 42.5,
      duration_ms: 5002,
      threads: 2,
      freq_before_mhz: 1300,
      freq_after_mhz: 1300,
      temp_start_c: 60.0,
      temp_peak_c: 65.4,
      temp_end_c: 64.1,
      overheated: false,
      timestamp: '2026-12-26T10:00:00Z',
    })
    const notify = vi.fn()

    await act(async () => {
      root!.render(<Overclock notify={notify} />)
    })

    const benchBtn = container!.querySelector('[data-testid="oc-bench-btn"]') as HTMLButtonElement
    await act(async () => {
      benchBtn.click()
    })

    expect(mockApiPost).toHaveBeenCalledWith('/overclock/benchmark', { duration_secs: 5 })
    expect(container!.textContent).toContain('42.50 M ops/s')
    expect(container!.textContent).toContain('65.4°C')
  })
})
