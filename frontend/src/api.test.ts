import { describe, it, expect, vi, afterEach } from 'vitest'
import { apiGet, apiPost, validateEndpointData } from './api'

describe('api.ts hardening', () => {
  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
  })

  it('validates payloads for status, routing, zapret/status and adguard/status', () => {
    expect(() => validateEndpointData('status', { version: '1.16.10', available: false })).not.toThrow()
    expect(() => validateEndpointData('status', { bad: true })).toThrow()

    expect(() => validateEndpointData('routing', { mode: 'rule' })).not.toThrow()
    expect(() => validateEndpointData('routing', [])).toThrow()

    expect(() => validateEndpointData('zapret/status', { installed: true, running: false })).not.toThrow()
    expect(() => validateEndpointData('zapret/status', {})).toThrow()

    expect(() => validateEndpointData('adguard/status', { installed: true, running: true })).not.toThrow()
    expect(() => validateEndpointData('adguard/status', 'oops')).toThrow()
  })

  it('aborts request when caller AbortSignal is aborted without throwing timeout message', async () => {
    const controller = new AbortController()
    const fetchMock = vi.fn((_url: string, init?: RequestInit) => {
      return new Promise<Response>((_resolve, reject) => {
        init?.signal?.addEventListener('abort', () => {
          reject(new DOMException('The operation was aborted', 'AbortError'))
        })
      })
    })
    vi.stubGlobal('fetch', fetchMock)

    const p = apiGet('/status', controller.signal)
    controller.abort()

    await expect(p).rejects.toMatchObject({ name: 'AbortError' })
  })

  it('includes endpoint path when response envelope lacks success:true and error message (regression #13)', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      new Response(JSON.stringify({ active: false, servers: [] }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      })
    )
    vi.stubGlobal('fetch', fetchMock)

    await expect(apiGet('xbox-dns/status')).rejects.toThrow(
      'Ошибка API (/api/xbox-dns/status): некорректный статус ответа'
    )
  })

  it('uses actual timeoutMs in timeout error message instead of hardcoded 30s (regression #13)', async () => {
    vi.useFakeTimers()
    const fetchMock = vi.fn((_url: string, init?: RequestInit) => {
      return new Promise<Response>((_resolve, reject) => {
        init?.signal?.addEventListener('abort', () => {
          reject(new DOMException('The operation was aborted', 'AbortError'))
        })
      })
    })
    vi.stubGlobal('fetch', fetchMock)

    const p = apiPost('gaming/toggle', { enabled: true }, undefined, 12000)
    const expectation = expect(p).rejects.toThrow('Роутер не ответил за 12 сек.')
    await vi.advanceTimersByTimeAsync(12000)
    await expectation
  })

  it('does not deduplicate POST calls when AbortSignal is provided (abort isolation)', async () => {
    const controllerA = new AbortController()
    const controllerB = new AbortController()
    let callCount = 0

    const fetchMock = vi.fn((_url: string, init?: RequestInit) => {
      callCount += 1
      const currentCall = callCount
      return new Promise<Response>((resolve, reject) => {
        if (init?.signal) {
          init.signal.addEventListener('abort', () => {
            reject(new DOMException('The operation was aborted', 'AbortError'))
          })
        }
        if (currentCall === 2) {
          setTimeout(() => {
            resolve(
              new Response(JSON.stringify({ success: true, data: { ok: true, id: 2 } }), {
                status: 200,
                headers: { 'Content-Type': 'application/json' },
              })
            )
          }, 10)
        }
      })
    })
    vi.stubGlobal('fetch', fetchMock)

    const pA = apiPost<{ ok: boolean; id: number }>('servers/ping', { id: 's1' }, controllerA.signal)
    const pB = apiPost<{ ok: boolean; id: number }>('servers/ping', { id: 's1' }, controllerB.signal)

    // Отмена первого вызывающего не должна отменять второй независимый запрос
    controllerA.abort()

    await expect(pA).rejects.toMatchObject({ name: 'AbortError' })
    await expect(pB).resolves.toEqual({ ok: true, id: 2 })
    expect(fetchMock).toHaveBeenCalledTimes(2)
  })
})
