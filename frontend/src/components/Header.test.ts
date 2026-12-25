import { describe, expect, it } from 'vitest'
import { shouldHighlightZapretPill } from './Header'

describe('Header Zapret pill active/update highlight (Bug 3 regression)', () => {
  it('does not highlight green when Zapret is not installed even if update_available is true', () => {
    expect(
      shouldHighlightZapretPill(
        {
          installed: false,
          running: false,
          engine: 'v2',
          version: 'v1.0.6',
          label: 'Zapret 2 v1.0.6',
          latest_version: 'v1.0.9',
          update_available: true,
        },
        true,
      ),
    ).toBe(false)
  })

  it('does not highlight green when Zapret is installed but not running', () => {
    expect(
      shouldHighlightZapretPill(
        {
          installed: true,
          running: false,
          engine: 'v2',
          version: 'v1.0.6',
          label: 'Zapret 2 v1.0.6',
          latest_version: 'v1.0.9',
          update_available: true,
        },
        null,
      ),
    ).toBe(false)
  })

  it('highlights green only when Zapret is installed, running, and update is available', () => {
    expect(
      shouldHighlightZapretPill(
        {
          installed: true,
          running: true,
          engine: 'v2',
          version: 'v1.0.6',
          label: 'Zapret 2 v1.0.6',
          latest_version: 'v1.0.9',
          update_available: true,
        },
        null,
      ),
    ).toBe(true)

    expect(
      shouldHighlightZapretPill(
        {
          installed: true,
          running: true,
          engine: 'v2',
          version: 'v1.0.9',
          label: 'Zapret 2 v1.0.9',
          latest_version: 'v1.0.9',
          update_available: false,
        },
        false,
      ),
    ).toBe(false)
  })
})
