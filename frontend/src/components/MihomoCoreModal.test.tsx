import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import MihomoCoreModal, { isNewerMihomoVersion } from './MihomoCoreModal'
import * as api from '../api'

// @ts-ignore
globalThis.IS_REACT_ACT_ENVIRONMENT = true

describe('isNewerMihomoVersion (R52)', () => {
  it('detects genuine newer stable versions', () => {
    expect(isNewerMihomoVersion('v1.19.2', 'v1.19.1')).toBe(true)
    expect(isNewerMihomoVersion('v1.20.0', 'Mihomo Meta v1.19.9')).toBe(true)
  })

  it('never offers a downgrade when current > latest', () => {
    expect(isNewerMihomoVersion('v1.19.2', 'v1.20.0')).toBe(false)
    expect(isNewerMihomoVersion('v1.19.2', 'v1.19.2')).toBe(false)
  })

  it('handles alpha vs stable channels cleanly', () => {
    expect(isNewerMihomoVersion('v1.19.2', 'v1.19.2-alpha')).toBe(true)
    expect(isNewerMihomoVersion('v1.19.2-alpha', 'v1.19.2')).toBe(false)
    expect(isNewerMihomoVersion('Prerelease-Alpha', 'v1.19.2')).toBe(false)
  })
})

describe('MihomoCoreModal fallback version when releases fetch fails', () => {
  let container: HTMLDivElement
  let root: ReturnType<typeof createRoot>

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.restoreAllMocks()
  })

  afterEach(() => {
    act(() => {
      root.unmount()
    })
    container.remove()
  })

  it('falls back to /api/status mihomo_version when mihomo/releases fails and never stays stuck on Определяется…', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation((path: string) => {
      if (path === 'mihomo/releases') {
        return Promise.reject(new Error('GitHub unreachable'))
      }
      if (path === 'status') {
        return Promise.resolve({ mihomo_version: 'v1.19.34' })
      }
      return Promise.resolve({})
    })

    const notify = vi.fn()
    await act(async () => {
      root.render(<MihomoCoreModal isOpen={true} onClose={() => {}} notify={notify} />)
    })
    await act(async () => {
      await Promise.resolve()
    })

    const curEl = container.querySelector('[data-testid="mihomo-current-version"]')
    expect(curEl?.textContent).toBe('v1.19.34')
    expect(container.textContent).not.toContain('Определяется…')
    expect(container.textContent).toContain('GitHub unreachable')
  })

  it('shows passed currentVersion prop immediately even when releases fetch fails', async () => {
    vi.spyOn(api, 'apiGet').mockRejectedValue(new Error('Network timeout'))
    const notify = vi.fn()

    await act(async () => {
      root.render(
        <MihomoCoreModal isOpen={true} onClose={() => {}} notify={notify} currentVersion="v1.19.34" />
      )
    })
    await act(async () => {
      await Promise.resolve()
    })

    const curEl = container.querySelector('[data-testid="mihomo-current-version"]')
    expect(curEl?.textContent).toBe('v1.19.34')
    expect(container.textContent).not.toContain('Определяется…')
  })

  it('shows Не определена instead of Определяется… if both releases and status fail without version', async () => {
    vi.spyOn(api, 'apiGet').mockRejectedValue(new Error('Offline'))
    const notify = vi.fn()

    await act(async () => {
      root.render(<MihomoCoreModal isOpen={true} onClose={() => {}} notify={notify} />)
    })
    await act(async () => {
      await Promise.resolve()
    })

    const curEl = container.querySelector('[data-testid="mihomo-current-version"]')
    expect(curEl?.textContent).toBe('Не определена')
    expect(container.textContent).not.toContain('Определяется…')
  })
})
