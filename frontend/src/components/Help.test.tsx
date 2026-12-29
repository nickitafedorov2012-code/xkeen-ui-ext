import { describe, it, expect, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import Help from './Help'

describe('Help component', () => {
  let container: HTMLDivElement
  let root: Root

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
  })

  afterEach(() => {
    act(() => {
      root.unmount()
    })
    container.remove()
  })

  it('does not contain outdated v1.9.60 or hardcoded country examples', () => {
    act(() => {
      root.render(<Help status={null} />)
    })
    const text = container.textContent || ''
    expect(text).not.toContain('v1.9.60')
    expect(text).not.toContain('1.17.2')
    expect(text).toContain('Установленная версия: —')
    expect(text).not.toContain('Германия')
    expect(text).not.toContain('Нидерланды')
    expect(text).not.toContain('Финляндия')
  })

  it('renders all required hotkeys and new sections', () => {
    act(() => {
      root.render(<Help status={null} />)
    })
    const text = container.textContent || ''
    expect(text).toContain('Ctrl/Cmd + ,')
    expect(text).toContain('Ctrl/Cmd + F')
    expect(text).toContain('Esc')
    expect(text).toContain('Ctrl/Cmd + K')
    expect(text).toContain('Ctrl/Cmd + P')
    expect(text).toContain('Alt + R')
    expect(text).toContain('Ctrl/Cmd + S')
    expect(text).toContain('Google AI')
    expect(text).toContain('Multi-WAN')
    expect(text).toContain('Fake-IP')
    expect(text).toContain('XKeen Route Lite')

    const vkChip = container.querySelector('[data-testid="help-chip-vkturn"]') as HTMLButtonElement
    expect(vkChip).not.toBeNull()
    act(() => {
      vkChip.click()
    })
    expect(container.textContent).toContain('VK-туннель (csqtt://)')
  })
})
