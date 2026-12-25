import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { WhitelistClassifierModal, type DetectedWhitelistResult } from './WhitelistClassifierModal'

declare global {
  var IS_REACT_ACT_ENVIRONMENT: boolean | undefined
}
globalThis.IS_REACT_ACT_ENVIRONMENT = true

describe('WhitelistClassifierModal', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
  })

  afterEach(() => {
    if (root && container) {
      act(() => {
        root!.unmount()
      })
      container.remove()
    }
  })

  it('returns null when closed or detected is null', async () => {
    await act(async () => {
      root!.render(
        <WhitelistClassifierModal
          open={false}
          detected={{ detectedServerIds: [], detectedProviderIds: [], details: [] }}
          applying={false}
          onClose={vi.fn()}
          onApply={vi.fn()}
        />
      )
    })
    expect(container!.innerHTML).toBe('')

    await act(async () => {
      root!.render(
        <WhitelistClassifierModal
          open={true}
          detected={null}
          applying={false}
          onClose={vi.fn()}
          onApply={vi.fn()}
        />
      )
    })
    expect(container!.innerHTML).toBe('')
  })

  it('renders empty state and disables apply button when no items detected', async () => {
    const onClose = vi.fn()
    const onApply = vi.fn()
    const empty: DetectedWhitelistResult = {
      detectedServerIds: [],
      detectedProviderIds: [],
      details: [],
    }

    await act(async () => {
      root!.render(
        <WhitelistClassifierModal
          open={true}
          detected={empty}
          applying={false}
          onClose={onClose}
          onApply={onApply}
          modalTestId="detector-classifier-modal"
          applyBtnTestId="detector-apply-classifier-btn"
        />
      )
    })

    const modal = container!.querySelector('[data-testid="detector-classifier-modal"]')
    expect(modal).not.toBeNull()
    expect(modal!.textContent).toContain('Теги белых списков не обнаружены')

    const applyBtn = container!.querySelector('[data-testid="detector-apply-classifier-btn"]') as HTMLButtonElement
    expect(applyBtn).not.toBeNull()
    expect(applyBtn.disabled).toBe(true)
  })

  it('renders detected servers and providers and triggers onApply / onClose', async () => {
    const onClose = vi.fn()
    const onApply = vi.fn()
    const detected: DetectedWhitelistResult = {
      detectedServerIds: ['srv-1'],
      detectedProviderIds: ['prov-1'],
      details: [
        { id: 'prov-1', name: 'Подписка [WL]', reason: 'Подписка БС (по данным сервера)', type: 'provider' },
        { id: 'srv-1', name: 'Москва [БС]', reason: 'Сервер БС (по данным сервера)', type: 'server' },
      ],
    }

    await act(async () => {
      root!.render(
        <WhitelistClassifierModal
          open={true}
          detected={detected}
          applying={false}
          onClose={onClose}
          onApply={onApply}
        />
      )
    })

    const modal = container!.querySelector('[data-testid="whitelist-classifier-modal"]')
    expect(modal).not.toBeNull()
    expect(modal!.textContent).toContain('Подписка [WL]')
    expect(modal!.textContent).toContain('Москва [БС]')

    const applyBtn = container!.querySelector('[data-testid="whitelist-apply-classifier-btn"]') as HTMLButtonElement
    expect(applyBtn.disabled).toBe(false)
    expect(applyBtn.textContent).toContain('Применить в 1 клик (2)')

    await act(async () => {
      applyBtn.click()
    })
    expect(onApply).toHaveBeenCalledTimes(1)

    const backdrop = container!.querySelector('.modal-backdrop') as HTMLElement
    await act(async () => {
      backdrop.click()
    })
    expect(onClose).toHaveBeenCalledTimes(1)
  })
})
