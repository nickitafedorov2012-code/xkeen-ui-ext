import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { createRoot } from 'react-dom/client'
import { act } from 'react'
import ConnectionsViewer from './ConnectionsViewer'

vi.mock('../api', () => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiDelete: vi.fn(),
}))

import { apiGet, apiDelete } from '../api'

describe('ConnectionsViewer (AUD-41)', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.clearAllMocks()
    vi.mocked(apiGet).mockImplementation(async (path: string) => {
      if (path.startsWith('connections')) {
        return {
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
        } as never
      }
      if (path.startsWith('domains')) {
        return { direct: [], force: [] } as never
      }
      return [] as never
    })
    vi.mocked(apiDelete).mockResolvedValue({} as never)
  })

  afterEach(() => {
    act(() => {
      root?.unmount()
    })
    container?.remove()
    container = null
    root = null
  })

  it('encodes connection id with encodeURIComponent when closing a connection', async () => {
    const notify = vi.fn()
    await act(async () => {
      root?.render(<ConnectionsViewer notify={notify} />)
      await Promise.resolve()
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

    expect(apiDelete).toHaveBeenCalledWith(
      `connections/${encodeURIComponent('conn/with spaces?and#special')}`
    )
  })
})
