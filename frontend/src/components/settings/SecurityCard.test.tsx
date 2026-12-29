import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { createRoot } from 'react-dom/client'
import { act } from 'react'
import { SecurityCard } from './SecurityCard'

vi.mock('../../api', () => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
}))

import { apiGet, apiPost } from '../../api'
import { makeAppSettings } from '../../test/fixtures'

const mockedApiGet = vi.mocked<(path: string, signal?: AbortSignal, timeoutMs?: number) => Promise<unknown>>(apiGet)
const mockedApiPost = vi.mocked<(path: string, body?: unknown, signal?: AbortSignal, timeoutMs?: number) => Promise<unknown>>(apiPost)

describe('SecurityCard (AUD-18)', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.clearAllMocks()
    mockedApiGet.mockResolvedValue({ enabled: false, authenticated: true })
    mockedApiPost.mockResolvedValue({ saved: true })
  })

  afterEach(() => {
    act(() => {
      root?.unmount()
    })
    container?.remove()
    container = null
    root = null
  })

  it('requires and sends current_password when disabling auth', async () => {
    const notify = vi.fn()
    const refresh = vi.fn()
    const setAuthEnabled = vi.fn()
    const setCurrentPassword = vi.fn()
    const setAuthSaving = vi.fn()

    const renderCard = (currentPassword = '') => {
      root?.render(
        <SecurityCard
          settings={makeAppSettings({ auth: { enabled: true, password_hash: 'x', salt: 'y', session_secret: 'z' } })}
          authEnabled={true}
          setAuthEnabled={setAuthEnabled}
          currentPassword={currentPassword}
          setCurrentPassword={setCurrentPassword}
          newPassword=""
          setNewPassword={vi.fn()}
          confirmPassword=""
          setConfirmPassword={vi.fn()}
          authSaving={false}
          setAuthSaving={setAuthSaving}
          handleSaveAuth={vi.fn()}
          notify={notify}
          refresh={refresh}
        />
      )
    }

    await act(async () => {
      renderCard('')
    })

    const toggle = container?.querySelector('[role="switch"]') as HTMLButtonElement
    await act(async () => {
      toggle.click()
    })

    // Inline confirmation block appears; apiPost must NOT be called yet
    expect(apiPost).not.toHaveBeenCalled()
    const confirmInput = container?.querySelector('input[aria-label="Текущий пароль для отключения"]')
    expect(confirmInput).toBeTruthy()

    // Re-render with currentPassword filled and click confirm
    await act(async () => {
      renderCard('secret123')
    })

    const confirmBtn = Array.from(container?.querySelectorAll('button') || []).find((b) =>
      b.textContent?.includes('Подтвердить отключение')
    ) as HTMLButtonElement
    expect(confirmBtn).toBeTruthy()

    await act(async () => {
      confirmBtn.click()
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(apiPost).toHaveBeenCalledWith('auth/change-password', {
      enabled: false,
      current_password: 'secret123',
      new_password: '',
    })
    expect(apiGet).toHaveBeenCalledWith('auth/status')
    expect(refresh).toHaveBeenCalled()
  })
})
