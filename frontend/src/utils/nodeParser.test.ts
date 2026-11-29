import { describe, it, expect, vi, afterEach } from 'vitest'
import { parseProxyLink } from './nodeParser'

describe('nodeParser (AUD-39)', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('logs only scheme and error code in console.warn without leaking raw proxy URI', () => {
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const secretUri = 'vless://secret-uuid-token-xyz123@example.com:443#%ZZ'

    const result = parseProxyLink(secretUri)
    expect(result).toBeNull()
    expect(warnSpy).toHaveBeenCalledTimes(1)

    const loggedMsg = String(warnSpy.mock.calls[0][0])
    expect(loggedMsg).toContain('scheme=vless')
    expect(loggedMsg).not.toContain('secret-uuid-token-xyz123')
    expect(loggedMsg).not.toContain(secretUri)
  })
})
