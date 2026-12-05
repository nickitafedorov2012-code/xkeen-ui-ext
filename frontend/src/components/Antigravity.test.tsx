import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import Antigravity from './Antigravity'
import * as api from '../api'

// @ts-ignore
globalThis.IS_REACT_ACT_ENVIRONMENT = true

const mockAntigravityStatus = {
  enabled: true,
  mode: 'auto',
  proxy_port: 53129,
  proxy_running: true,
  health_check_interval: 120,
  own_proxy: '',
  current_route: 'Mihomo',
  google_reachable: true,
  last_check: '2026-11-14T08:00:00Z',
  events: [],
}

describe('Antigravity page (Google Flow removed)', () => {
  let container: HTMLDivElement
  let root: ReturnType<typeof createRoot>

  beforeEach(() => {
    localStorage.clear()
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
  })

  afterEach(async () => {
    await act(async () => {
      root.unmount()
    })
    container.remove()
    vi.restoreAllMocks()
    localStorage.clear()
  })

  it('renders Antigravity bypass section and completely omits Google Flow & Gemini Labs', async () => {
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path === 'antigravity/status') return mockAntigravityStatus as any
      return {} as any
    })

    await act(async () => {
      root.render(<Antigravity notify={() => {}} />)
    })
    await act(async () => {
      await Promise.resolve()
      await Promise.resolve()
    })

    const text = container.textContent || ''
    expect(text).toContain('Google Antigravity & Cloud Code Bypass')
    expect(text).not.toContain('Google Flow & Gemini Labs')
    expect(text).not.toContain('Починка Flow')
    expect(text).not.toContain('flow.google.com')
  })
})
