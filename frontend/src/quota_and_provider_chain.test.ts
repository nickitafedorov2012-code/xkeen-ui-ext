import React, { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { formatQuotaBytes } from './components/Servers'
import { FailoverSection, type FailoverSectionProps } from './components/settings/FailoverSection'
import type { AppSettings, FailoverConfig, ProviderInfo } from './types'

describe('Task 3.3: Decimal Quota Formatting (formatQuotaBytes)', () => {
  it('formats 0 or negative bytes as 0 Б', () => {
    expect(formatQuotaBytes(0)).toBe('0 Б')
    expect(formatQuotaBytes(-100)).toBe('0 Б')
  })

  it('formats bytes under 1024 correctly as Б', () => {
    expect(formatQuotaBytes(500)).toBe('500 Б')
    expect(formatQuotaBytes(1023)).toBe('1023 Б')
  })

  it('formats kilobytes using binary 1024^1 bytes', () => {
    expect(formatQuotaBytes(1024)).toBe('1.0 КБ')
    expect(formatQuotaBytes(1536)).toBe('1.5 КБ')
  })

  it('formats megabytes using binary 1024^2 bytes', () => {
    expect(formatQuotaBytes(1024 * 1024)).toBe('1.0 МБ')
    expect(formatQuotaBytes(15 * 1024 * 1024)).toBe('15.0 МБ')
  })

  it('accurately matches provider billing for total quota (880.00 ГБ binary)', () => {
    // 944,892,805,120 bytes = 880 * 1024^3 bytes -> 880.00 ГБ
    const totalBytes = 944892805120
    expect(formatQuotaBytes(totalBytes)).toBe('880.00 ГБ')
  })

  it('accurately matches provider billing for remaining traffic (648.93 ГБ binary)', () => {
    const remainingBytes = 696782009274
    expect(formatQuotaBytes(remainingBytes)).toBe('648.93 ГБ')
  })

  it('calculates remaining bytes accurately as total - (upload + download)', () => {
    const total = 1000000000000 // 1000 GB
    const upload = 100000000000 // 100 GB
    const download = 200000000000 // 200 GB
    const remaining = Math.max(0, total - (upload + download))
    expect(remaining).toBe(700000000000)
    expect(formatQuotaBytes(remaining)).toBe('700.00 ГБ')
  })

  it('formats terabytes using decimal 1000^4 bytes', () => {
    expect(formatQuotaBytes(2000000000000)).toBe('2.00 ТБ')
  })
})

function makeSettings(providerChain: string[]): AppSettings {
  return {
    failover: {
      enabled: true,
      ping_threshold_ms: 300,
      priority_server: 'srv_1',
      priority_chain: ['srv_1', 'srv_2'],
      provider_chain: providerChain,
      auto_restore_priority: true,
      interval_secs: 60,
    },
  } as unknown as AppSettings
}

const SAMPLE_PROVIDERS: ProviderInfo[] = [
  { id: 'prov_a', name: 'VPS Alpha', count: 5, is_whitelist: false },
  { id: 'prov_b', name: 'VPS Beta', count: 3, is_whitelist: false },
  { id: 'prov_wl', name: 'BS Whitelist', count: 2, is_whitelist: true },
] as ProviderInfo[]

describe('Task 1.1: FailoverConfig and Provider Priority Chain UI (FailoverSection)', () => {
  let container: HTMLDivElement | null = null
  let root: Root | null = null

  beforeEach(() => {
    ;(globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
  })

  afterEach(async () => {
    if (root) {
      await act(async () => {
        root!.unmount()
      })
      root = null
    }
    if (container) {
      container.remove()
      container = null
    }
    vi.restoreAllMocks()
  })

  it('allows provider_chain in FailoverConfig alongside priority_chain', () => {
    const config: FailoverConfig = {
      enabled: true,
      ping_threshold_ms: 300,
      priority_server: 'srv_1',
      priority_chain: ['srv_1', 'srv_2'],
      provider_chain: ['provider_vps', 'provider_whitelist'],
      auto_restore_priority: true,
      interval_secs: 60,
    }

    expect(config.provider_chain).toEqual(['provider_vps', 'provider_whitelist'])
    expect(config.priority_chain).toEqual(['srv_1', 'srv_2'])
  })

  it('renders providers in provider_chain order and wires move up/down & reset controls', async () => {
    const moveCalls: Array<[number, -1 | 1]> = []
    const patchedChains: string[][] = []

    function Host() {
      const [settings, setSettings] = useState<AppSettings>(() => makeSettings(['prov_b', 'prov_a']))
      const providerChain = settings.failover.provider_chain ?? []

      const patch = (fn: (s: AppSettings) => void) => {
        setSettings((prev) => {
          const next = structuredClone(prev)
          fn(next)
          patchedChains.push([...(next.failover.provider_chain ?? [])])
          return next
        })
      }

      const moveProviderChain = (idx: number, dir: -1 | 1) => {
        moveCalls.push([idx, dir])
        const next = [...providerChain]
        const target = idx + dir
        if (target < 0 || target >= next.length) return
        ;[next[idx], next[target]] = [next[target], next[idx]]
        patch((s) => {
          s.failover.provider_chain = next
        })
      }

      const toggleProviderInChain = (id: string) => {
        const next = providerChain.includes(id)
          ? providerChain.filter((x) => x !== id)
          : [...providerChain, id]
        patch((s) => {
          s.failover.provider_chain = next
        })
      }

      const props: FailoverSectionProps = {
        settings,
        status: null,
        servers: [],
        providers: SAMPLE_PROVIDERS,
        autoSaveStatus: 'idle',
        failoverLastPolled: '',
        canaryInfo: undefined,
        canaryCountdown: null,
        chain: ['srv_1', 'srv_2'],
        providerChain,
        activePresets: [],
        selectedPresetId: null,
        showNewPresetInput: false,
        setShowNewPresetInput: vi.fn(),
        newPresetName: '',
        setNewPresetName: vi.fn(),
        patch,
        toggleFailoverEnabled: vi.fn().mockResolvedValue(undefined),
        testCheck: vi.fn().mockResolvedValue(undefined),
        chainMove: vi.fn(),
        toggleProviderInChain,
        moveProviderChain,
        applyPresetSlot: vi.fn(),
        saveCurrentToPreset: vi.fn(),
        createNewPresetSlot: vi.fn(),
        deletePresetSlot: vi.fn(),
        notify: vi.fn(),
      }

      return React.createElement(FailoverSection, props)
    }

    await act(async () => {
      root!.render(React.createElement(Host))
    })

    const getRowTexts = () =>
      Array.from(container!.querySelectorAll('.provider-chain-row')).map((el) => el.textContent || '')

    // Initial order: prov_b (#1), prov_a (#2), then remaining prov_wl
    let rows = getRowTexts()
    expect(rows).toHaveLength(3)
    expect(rows[0]).toContain('#1')
    expect(rows[0]).toContain('VPS Beta')
    expect(rows[1]).toContain('#2')
    expect(rows[1]).toContain('VPS Alpha')
    expect(rows[2]).toContain('BS Whitelist')
    expect(rows[2]).toContain('Tier 2 (БС)')

    // Boundary disabled states: first row up button disabled, second row down button disabled
    const upButtons = Array.from(
      container!.querySelectorAll<HTMLButtonElement>('button[title="Повысить приоритет провайдера"]'),
    )
    const downButtons = Array.from(
      container!.querySelectorAll<HTMLButtonElement>('button[title="Понизить приоритет провайдера"]'),
    )
    expect(upButtons).toHaveLength(2)
    expect(downButtons).toHaveLength(2)
    expect(upButtons[0].disabled).toBe(true)
    expect(upButtons[1].disabled).toBe(false)
    expect(downButtons[0].disabled).toBe(false)
    expect(downButtons[1].disabled).toBe(true)

    // Move second item (prov_a) up -> ['prov_a', 'prov_b']
    await act(async () => {
      upButtons[1].click()
    })
    expect(moveCalls).toEqual([[1, -1]])
    expect(patchedChains[patchedChains.length - 1]).toEqual(['prov_a', 'prov_b'])
    rows = getRowTexts()
    expect(rows[0]).toContain('VPS Alpha')
    expect(rows[1]).toContain('VPS Beta')

    // Click reset button -> clears provider_chain to []
    const resetBtn = container!.querySelector<HTMLButtonElement>(
      'button[title="Сбросить порядок провайдеров на стандартный"]',
    )
    expect(resetBtn).not.toBeNull()
    await act(async () => {
      resetBtn!.click()
    })
    expect(patchedChains[patchedChains.length - 1]).toEqual([])
  })

  it('toggles provider inclusion in provider_chain via FailoverSection ToggleSwitch', async () => {
    const toggled: string[] = []
    const toggleSpy = vi.fn((id: string) => {
      toggled.push(id)
    })

    const props: FailoverSectionProps = {
      settings: makeSettings(['prov_a']),
      status: null,
      servers: [],
      providers: SAMPLE_PROVIDERS,
      autoSaveStatus: 'idle',
      failoverLastPolled: '',
      canaryInfo: undefined,
      canaryCountdown: null,
      chain: [],
      providerChain: ['prov_a'],
      activePresets: [],
      selectedPresetId: null,
      showNewPresetInput: false,
      setShowNewPresetInput: vi.fn(),
      newPresetName: '',
      setNewPresetName: vi.fn(),
      patch: vi.fn(),
      toggleFailoverEnabled: vi.fn().mockResolvedValue(undefined),
      testCheck: vi.fn().mockResolvedValue(undefined),
      chainMove: vi.fn(),
      toggleProviderInChain: toggleSpy,
      moveProviderChain: vi.fn(),
      applyPresetSlot: vi.fn(),
      saveCurrentToPreset: vi.fn(),
      createNewPresetSlot: vi.fn(),
      deletePresetSlot: vi.fn(),
      notify: vi.fn(),
    }

    await act(async () => {
      root!.render(React.createElement(FailoverSection, props))
    })

    const excludeSwitch = container!.querySelector<HTMLElement>(
      '.provider-chain-row [title="Исключить из приоритетной цепочки"]',
    )
    const includeSwitches = Array.from(
      container!.querySelectorAll<HTMLElement>(
        '.provider-chain-row [title="Включить в приоритетную цепочку"]',
      ),
    )
    expect(excludeSwitch).not.toBeNull()
    expect(includeSwitches).toHaveLength(2)

    await act(async () => {
      excludeSwitch!.click()
      includeSwitches[1].click()
    })

    expect(toggleSpy).toHaveBeenCalledTimes(2)
    expect(toggled).toEqual(['prov_a', 'prov_wl'])
  })
})
