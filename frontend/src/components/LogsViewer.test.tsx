import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import LogsViewer, { isErrorLogLine } from './LogsViewer'
import * as api from '../api'

declare global {
  var IS_REACT_ACT_ENVIRONMENT: boolean | undefined
}
globalThis.IS_REACT_ACT_ENVIRONMENT = true

describe('LogsViewer regression (High #4)', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null
  const notifyMock = vi.fn()

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.restoreAllMocks()
    notifyMock.mockClear()

    // Stub WebSocket so daemon mode doesn't open real sockets in jsdom
    class MockWebSocket {
      onopen: (() => void) | null = null
      onmessage: ((e: { data: string }) => void) | null = null
      onclose: (() => void) | null = null
      close = vi.fn()
    }
    vi.stubGlobal('WebSocket', MockWebSocket)
  })

  afterEach(() => {
    vi.useRealTimers()
    if (root && container) {
      act(() => {
        root!.unmount()
      })
      container.remove()
    }
  })

  it('isErrorLogLine does not false-positive on "server" or "override" and matches real errors', () => {
    expect(isErrorLogLine('INFO connected to server 1.2.3.4')).toBe(false)
    expect(isErrorLogLine('INFO applied dns override successfully')).toBe(false)
    expect(isErrorLogLine('INFO preferred route selected')).toBe(false)

    expect(isErrorLogLine('ERROR failed to dial upstream')).toBe(true)
    expect(isErrorLogLine('level=err msg="connection refused"')).toBe(true)
    expect(isErrorLogLine('[ERR] Mihomo exited with code 1')).toBe(true)
    expect(isErrorLogLine('❌ Не удалось перезапустить службу')).toBe(true)
  })

  it('respects Pause button during Mihomo background polling and uses accurate error counts', async () => {
    vi.useFakeTimers()

    let mihomoCalls = 0
    vi.spyOn(api, 'apiGet').mockImplementation(async (path: string) => {
      if (path.startsWith('logs?')) {
        return { text: 'INFO server started\nINFO override loaded\nERROR real failure' }
      }
      if (path.startsWith('logs/mihomo?')) {
        mihomoCalls += 1
        return { text: `INFO mihomo server tick ${mihomoCalls}\nERROR mihomo fault ${mihomoCalls}` }
      }
      return { text: '' }
    })

    await act(async () => {
      root!.render(<LogsViewer notify={notifyMock} />)
    })

    // В daemon-логах только 1 реальная ошибка (строки с "server" и "override" не считаются ошибками)
    const errPill = container?.querySelector('.logs-pill-error .logs-pill-badge')
    expect(errPill?.textContent).toBe('1')

    // Переключаемся на Mihomo Core
    const mihomoBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Mihomo Core')
    )
    expect(mihomoBtn).toBeTruthy()
    await act(async () => {
      mihomoBtn!.click()
    })

    expect(mihomoCalls).toBe(1)
    expect(container?.textContent).toContain('mihomo server tick 1')

    // Нажимаем "Пауза"
    const pauseBtn = Array.from(container!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Пауза')
    )
    expect(pauseBtn).toBeTruthy()
    await act(async () => {
      pauseBtn!.click()
    })

    // Проматываем несколько интервалов поллинга (3s каждый) — новые запросы не должны уходить
    await act(async () => {
      await vi.advanceTimersByTimeAsync(9500)
    })

    expect(mihomoCalls).toBe(1)
    expect(container?.textContent).toContain('mihomo server tick 1')
    expect(container?.textContent).not.toContain('mihomo server tick 2')
  })
})
