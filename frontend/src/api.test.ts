import { describe, it, expect, vi, afterEach } from 'vitest'
import { apiDelete, apiGet, apiPost, apiPut, enqueueApiMutation, validateEndpointData } from './api'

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

  it('serializes rapid toggles via enqueueApiMutation in click order even when earlier calls reject', async () => {
    const order: string[] = []
    let releaseFirst!: () => void

    const p1 = enqueueApiMutation('toggle:key', () => {
      order.push('start:1')
      return new Promise<string>((resolve) => {
        releaseFirst = () => {
          order.push('end:1')
          resolve('first')
        }
      })
    })
    const p2 = enqueueApiMutation('toggle:key', async () => {
      order.push('run:2:fail')
      throw new Error('boom')
    })
    const p3 = enqueueApiMutation('toggle:key', async () => {
      order.push('run:3:ok')
      return 'third'
    })

    await Promise.resolve()
    // Вторая и третья мутации не должны запускаться до завершения первой
    expect(order).toEqual(['start:1'])

    releaseFirst()
    await expect(p1).resolves.toBe('first')
    await expect(p2).rejects.toThrow('boom')
    await expect(p3).resolves.toBe('third')
    expect(order).toEqual(['start:1', 'end:1', 'run:2:fail', 'run:3:ok'])
  })

  it('supports signal and timeoutMs on apiGet, apiPut, and apiDelete', async () => {
    vi.useFakeTimers()
    const signals: Array<AbortSignal | null | undefined> = []
    vi.stubGlobal(
      'fetch',
      vi.fn((_url: string, init?: RequestInit) => {
        signals.push(init?.signal)
        return new Promise<Response>((_resolve, reject) => {
          init?.signal?.addEventListener('abort', () => {
            reject(new DOMException('The operation was aborted', 'AbortError'))
          })
        })
      }),
    )

    const externalController = new AbortController()
    const getP = apiGet('status', externalController.signal, 2500)
    const putP = apiPut('settings', { ok: true }, undefined, 1500)
    const delP = apiDelete('servers/1', undefined, undefined, 1000)

    expect(signals).toHaveLength(3)
    expect(signals.every((s) => s instanceof AbortSignal)).toBe(true)

    vi.advanceTimersByTime(1000)
    await expect(delP).rejects.toThrow('Роутер не ответил за 1 сек. Результат запроса пока неизвестен.')

    vi.advanceTimersByTime(500)
    await expect(putP).rejects.toThrow('Роутер не ответил за 2 сек. Результат запроса пока неизвестен.')

    externalController.abort()
    await expect(getP).rejects.toMatchObject({ name: 'AbortError' })
  })
})
