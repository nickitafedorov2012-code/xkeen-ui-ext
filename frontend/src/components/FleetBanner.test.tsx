import { describe, it, expect, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import FleetBanner from './FleetBanner'
import FleetSettingsCard from './settings/FleetSettingsCard'
import type { FleetStatus } from '../types'

const baseStatus: FleetStatus = {
  enabled: true,
  sealed: true,
  managed_usb_profile: false,
  client_id: '0123456789abcdef0123456789abcdef',
  manifest_urls: ['https://disk.yandex.ru/d/abc/manifest.json'],
  trusted_key_ids: ['k1'],
  managed_providers: ['main_sub'],
  last_version: 2,
  last_ok_at: 1765000000,
  last_checked_at: 1765000000,
  last_error: null,
  client_status: 'active',
  client_message: null,
  support_phone: '+7 (901) 800-52-90',
  applied_binaries: {},
  bad_versions: [],
  poll_min_minutes: 15,
  poll_max_minutes: 30,
}

const FORBIDDEN_WORDS = [
  'vpn',
  'впн',
  'обход блокировок',
  'обход ограничений',
  'белые списки',
  'блокировки ркн',
  'запрещённые сайты',
  'сервисное обслуживание',
]

describe('FleetBanner', () => {
  let container: HTMLDivElement
  let root: Root

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
  })

  afterEach(() => {
    act(() => {
      root.unmount()
    })
    container.remove()
  })

  it('hides banner when client_status is active', () => {
    act(() => {
      root.render(<FleetBanner initialStatus={baseStatus} />)
    })
    expect(container.querySelector('[data-testid="fleet-paused-banner"]')).toBeNull()
  })

  it('renders compliant payment notice when client_status is paused_unpaid', () => {
    act(() => {
      root.render(
        <FleetBanner
          initialStatus={{
            ...baseStatus,
            client_status: 'paused_unpaid',
            client_message: null,
          }}
        />
      )
    })
    const banner = container.querySelector('[data-testid="fleet-paused-banner"]')
    expect(banner).not.toBeNull()
    const text = (banner?.textContent || '').toLowerCase()
    expect(text).toContain('подписка приостановлена')
    expect(text).toContain('+7 (901) 800-52-90')
    for (const word of FORBIDDEN_WORDS) {
      expect(text).not.toContain(word)
    }
  })

  it('FleetSettingsCard complies with FZ-281 wording and read-only seal mode', async () => {
    const origFetch = globalThis.fetch
    globalThis.fetch = (async () => ({
      ok: true,
      json: async () => ({ success: true, data: baseStatus }),
    })) as unknown as typeof fetch
    try {
      await act(async () => {
        root.render(<FleetSettingsCard notify={() => {}} />)
      })
      const card = container.querySelector('[data-testid="fleet-settings-card"]')
      expect(card).not.toBeNull()
      expect(card?.querySelector('[data-testid="fleet-sealed-badge"]')).not.toBeNull()
      const text = (card?.textContent || '').toLowerCase()
      for (const word of FORBIDDEN_WORDS) {
        expect(text).not.toContain(word)
      }
    } finally {
      globalThis.fetch = origFetch
    }
  })
})
