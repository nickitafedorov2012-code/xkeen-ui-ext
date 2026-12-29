import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import TaskManager, { isKernelThread } from './TaskManager'
import * as api from '../api'
import type { TaskManagerSnapshot } from '../types'

// @ts-ignore
globalThis.IS_REACT_ACT_ENVIRONMENT = true

const mockSnapshot: TaskManagerSnapshot = {
  resources: {
    cpu_total_percent: 15.4,
    cpu_cores: [
      { core_id: 1, usage_percent: 20.2 },
      { core_id: 2, usage_percent: 10.6 },
    ],
    memory_total_kb: 512000,
    memory_used_kb: 198000,
    memory_free_kb: 45000,
    memory_buffers_kb: 25000,
    memory_cached_kb: 244000,
    memory_available_kb: 314000,
    memory_percent: 38.7,
    swap_total_kb: 0,
    swap_used_kb: 0,
    load_avg_1m: 0.35,
    load_avg_5m: 0.25,
    load_avg_15m: 0.15,
    uptime_seconds: 172800,
    tasks_total: 4,
    tasks_running: 1,
    tasks_sleeping: 3,
  },
  processes: [
    {
      pid: 1,
      ppid: 0,
      name: 'ndm',
      cmdline: '/usr/sbin/ndm',
      user: 'root',
      state: 'S',
      cpu_percent: 0.5,
      mem_percent: 5.2,
      mem_rss_kb: 26624,
      threads: 12,
      category: 'keenetic',
      protected: true,
    },
    {
      pid: 200,
      ppid: 1,
      name: 'xkeen-route',
      cmdline: '/opt/sbin/xkeen-route',
      user: 'root',
      state: 'S',
      cpu_percent: 1.1,
      mem_percent: 1.8,
      mem_rss_kb: 9216,
      threads: 6,
      category: 'xkeen',
      protected: true,
    },
    {
      pid: 300,
      ppid: 1,
      name: 'mihomo',
      cmdline: '/opt/sbin/mihomo -d /opt/etc/mihomo',
      user: 'root',
      state: 'R',
      cpu_percent: 12.5,
      mem_percent: 30.1,
      mem_rss_kb: 154112,
      threads: 18,
      category: 'xkeen',
      protected: false,
    },
    {
      pid: 400,
      ppid: 1,
      name: 'nfqws',
      cmdline: '/opt/sbin/nfqws --qnum=200',
      user: 'root',
      state: 'S',
      cpu_percent: 0.4,
      mem_percent: 0.8,
      mem_rss_kb: 4096,
      threads: 2,
      category: 'zapret',
      protected: false,
    },
  ],
}

describe('TaskManager (htop-shell) Component', () => {
  let container: HTMLDivElement
  let root: ReturnType<typeof createRoot>
  const notify = vi.fn()

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'system/processes') {
        return Promise.resolve(mockSnapshot)
      }
      return Promise.reject(new Error(`Unknown path: ${path}`))
    })
  })

  afterEach(async () => {
    await act(async () => {
      root.unmount()
    })
    vi.useRealTimers()
    vi.restoreAllMocks()
    if (container.parentNode) {
      document.body.removeChild(container)
    }
  })

  it('renders CPU and RAM gauge bars and system statistics correctly', async () => {
    await act(async () => {
      root.render(<TaskManager notify={notify} />)
    })

    expect(container.innerHTML).toContain('Диспетчер задач')
    expect(container.innerHTML).toContain('htop-shell')
    // CPU Total
    expect(container.innerHTML).toContain('15.4%')
    // CPU Cores
    expect(container.innerHTML).toContain('Ядро 1')
    expect(container.innerHTML).toContain('20.2%')
    expect(container.innerHTML).toContain('Ядро 2')
    expect(container.innerHTML).toContain('10.6%')
    // RAM
    expect(container.innerHTML).toContain('193 МБ')
    expect(container.innerHTML).toContain('38.7%')
    // Uptime
    expect(container.innerHTML).toContain('2 дн.')
  })

  it('displays process list with appropriate category badges and protects PID 1', async () => {
    await act(async () => {
      root.render(<TaskManager notify={notify} />)
    })

    // Process names
    expect(container.innerHTML).toContain('ndm')
    expect(container.innerHTML).toContain('xkeen-route')
    expect(container.innerHTML).toContain('mihomo')
    expect(container.innerHTML).toContain('nfqws')

    // Category tags
    expect(container.innerHTML).toContain('KEENETIC')
    expect(container.innerHTML).toContain('XKEEN')
    expect(container.innerHTML).toContain('ZAPRET')

    // Protection check
    expect(container.innerHTML).toContain('🛡 Защищён')
    // Non-protected mihomo and nfqws should have kill/term buttons
    expect(container.innerHTML).toContain('🛑 Term')
    expect(container.innerHTML).toContain('⚡ Kill')
  })

  it('filters processes by category when filter pill is clicked', async () => {
    await act(async () => {
      root.render(<TaskManager notify={notify} />)
    })

    // Find and click Zapret button
    const buttons = Array.from(container.querySelectorAll('button'))
    const zapretBtn = buttons.find((b) => b.textContent?.includes('Zapret'))
    expect(zapretBtn).toBeDefined()

    await act(async () => {
      zapretBtn?.click()
    })

    // Should only show nfqws in tbody
    const tbody = container.querySelector('tbody')
    expect(tbody?.innerHTML).toContain('nfqws')
    expect(tbody?.innerHTML).not.toContain('mihomo')
    expect(tbody?.innerHTML).not.toContain('ndm')
  })

  it('searches processes by name or PID', async () => {
    await act(async () => {
      root.render(<TaskManager notify={notify} />)
    })

    const searchInput = container.querySelector('input[type="text"]') as HTMLInputElement
    expect(searchInput).not.toBeNull()

    await act(async () => {
      // Trigger React controlled input onChange via native setter BEFORE dispatching input
      const nativeInputValueSetter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set
      nativeInputValueSetter?.call(searchInput, 'mihomo')
      searchInput.dispatchEvent(new Event('input', { bubbles: true }))
    })

    const tbody = container.querySelector('tbody')
    expect(tbody).not.toBeNull()
    expect(tbody!.innerHTML).toContain('mihomo')
    expect(tbody!.innerHTML).not.toContain('ndm')
    expect(tbody!.innerHTML).not.toContain('nfqws')
    expect(tbody!.innerHTML).not.toContain('xkeen-route')
  })

  it('opens confirmation modal when Kill button is clicked on a non-protected process', async () => {
    await act(async () => {
      root.render(<TaskManager notify={notify} />)
    })

    // Click ⚡ Kill on nfqws or mihomo
    const killButtons = Array.from(container.querySelectorAll('button')).filter((b) => b.textContent?.includes('Kill'))
    expect(killButtons.length).toBeGreaterThan(0)

    await act(async () => {
      killButtons[0].click()
    })

    // Modal should be open
    expect(container.innerHTML).toContain('Подтвердить завершение')
    expect(container.innerHTML).toContain('SIGKILL')
  })

  it('hides Linux kernel threads by default and disables Term/Kill when shown', async () => {
    const snapshotWithKernel: TaskManagerSnapshot = {
      ...mockSnapshot,
      processes: [
        ...mockSnapshot.processes,
        {
          pid: 12,
          ppid: 2,
          name: 'kworker/0:1',
          cmdline: '[kworker/0:1]',
          user: 'root',
          state: 'S',
          cpu_percent: 0.1,
          mem_percent: 0,
          mem_rss_kb: 0,
          threads: 1,
          category: 'system',
          protected: false,
        },
        {
          pid: 15,
          ppid: 2,
          name: 'bioset',
          cmdline: '[bioset]',
          user: 'root',
          state: 'S',
          cpu_percent: 0,
          mem_percent: 0,
          mem_rss_kb: 0,
          threads: 1,
          category: 'system',
          protected: false,
        },
        {
          pid: 18,
          ppid: 1,
          name: 'kswapd0',
          cmdline: 'kswapd0',
          user: 'root',
          state: 'S',
          cpu_percent: 0,
          mem_percent: 0,
          mem_rss_kb: 0,
          threads: 1,
          category: 'system',
          protected: false,
        },
      ],
    }

    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'system/processes') return Promise.resolve(snapshotWithKernel)
      return Promise.reject(new Error(`Unknown path: ${path}`))
    })

    await act(async () => {
      root.render(<TaskManager notify={notify} />)
    })

    const toggle = container.querySelector('[data-testid="task-manager-show-kernel-threads"]') as HTMLInputElement
    expect(toggle).not.toBeNull()
    expect(toggle.checked).toBe(false)
    expect(container.textContent).toContain('Показать системные потоки ядра')

    const tbody = container.querySelector('tbody')
    expect(tbody?.textContent).not.toContain('kworker/0:1')
    expect(tbody?.textContent).not.toContain('bioset')
    expect(tbody?.textContent).not.toContain('kswapd0')
    expect(tbody?.textContent).toContain('mihomo')

    // Enable "Показать системные потоки ядра"
    await act(async () => {
      toggle.click()
    })

    expect(toggle.checked).toBe(true)
    expect(tbody?.textContent).toContain('kworker/0:1')
    expect(tbody?.textContent).toContain('bioset')
    expect(tbody?.textContent).toContain('kswapd0')

    // Term/Kill buttons on kernel threads MUST be disabled even when shown
    for (const pid of [12, 15, 18]) {
      const termBtn = container.querySelector(`[data-testid="task-term-btn-${pid}"]`) as HTMLButtonElement
      const killBtn = container.querySelector(`[data-testid="task-kill-btn-${pid}"]`) as HTMLButtonElement
      expect(termBtn).not.toBeNull()
      expect(killBtn).not.toBeNull()
      expect(termBtn.disabled).toBe(true)
      expect(killBtn.disabled).toBe(true)
    }

    // Normal non-protected process still has enabled Term/Kill
    const mihomoKillBtn = container.querySelector('[data-testid="task-kill-btn-300"]') as HTMLButtonElement
    expect(mihomoKillBtn.disabled).toBe(false)
  })

  it('isKernelThread accurately identifies kernel threads and ignores userland daemons', () => {
    const base = { user: 'root', state: 'S', cpu_percent: 0, mem_percent: 0, mem_rss_kb: 0, threads: 1, category: 'system' as const, protected: false }
    expect(isKernelThread({ ...base, pid: 10, ppid: 2, name: 'migration/0', cmdline: '[migration/0]' })).toBe(true)
    expect(isKernelThread({ ...base, pid: 11, ppid: 1, name: 'ksoftirqd/1', cmdline: 'ksoftirqd/1' })).toBe(true)
    expect(isKernelThread({ ...base, pid: 12, ppid: 1, name: 'rcu_sched', cmdline: '[rcu_sched]' })).toBe(true)
    expect(isKernelThread({ ...base, pid: 13, ppid: 1, name: 'khungtaskd', cmdline: 'khungtaskd' })).toBe(true)
    expect(isKernelThread({ ...base, pid: 14, ppid: 1, name: 'oom_reaper', cmdline: 'oom_reaper' })).toBe(true)
    expect(isKernelThread({ ...base, pid: 300, ppid: 1, name: 'mihomo', cmdline: '/opt/sbin/mihomo' })).toBe(false)
    expect(isKernelThread({ ...base, pid: 400, ppid: 1, name: 'nfqws2', cmdline: '/opt/sbin/nfqws2' })).toBe(false)
    expect(isKernelThread({ ...base, pid: 1, ppid: 0, name: 'ndm', cmdline: '/usr/sbin/ndm' })).toBe(false)
  })
})
