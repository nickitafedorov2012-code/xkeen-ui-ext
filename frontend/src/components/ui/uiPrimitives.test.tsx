import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { HelpTip } from './HelpTip'
import { ToggleSwitch } from './ToggleSwitch'
import { SegmentedControl } from './SegmentedControl'
import {
  IconRefresh,
  IconStop,
  IconSettings,
  IconEdit,
  IconHelp,
  IconSun,
  IconMoon,
  IconPlus,
  IconTrash,
  IconCheck,
  IconAlert,
  IconShield,
  IconServer,
  IconDevices,
  IconZap,
  IconGamepad,
  IconSparkles,
  IconActivity,
  IconRoute,
  IconStethoscope,
  IconLock,
  IconEye,
  IconEyeOff,
  IconCopy,
  IconQrCode,
  IconChevronDown,
  IconClock,
  IconSliders,
  IconSearch,
  IconInfo,
} from './Icons'

// @ts-ignore
globalThis.IS_REACT_ACT_ENVIRONMENT = true

describe('UI HIG Primitives', () => {
  let container: HTMLDivElement
  let root: ReturnType<typeof createRoot>

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    Object.defineProperty(window, 'innerWidth', { value: 1440, writable: true, configurable: true })
    Object.defineProperty(window, 'innerHeight', { value: 900, writable: true, configurable: true })
  })

  afterEach(() => {
    act(() => {
      root.unmount()
    })
    container.remove()
    vi.restoreAllMocks()
  })

  describe('HelpTip', () => {
    it('renders button, opens Portal tooltip in document.body on click, and closes on Escape', () => {
      act(() => {
        root.render(<HelpTip text="Пояснение к настройке" label="Справка по Multi-WAN" />)
      })

      const btn = container.querySelector('button.hig-helptip-btn') as HTMLButtonElement
      expect(btn).not.toBeNull()
      expect(btn.getAttribute('aria-label')).toBe('Справка по Multi-WAN')
      expect(btn.getAttribute('aria-expanded')).toBe('false')
      expect(document.body.querySelector('[role="tooltip"]')).toBeNull()

      act(() => {
        btn.click()
      })

      const tooltip = document.body.querySelector('[role="tooltip"].hig-helptip-popover') as HTMLElement
      expect(tooltip).not.toBeNull()
      expect(tooltip.textContent).toBe('Пояснение к настройке')
      expect(tooltip.parentElement).toBe(document.body)
      expect(btn.getAttribute('aria-expanded')).toBe('true')

      act(() => {
        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
      })

      expect(document.body.querySelector('[role="tooltip"]')).toBeNull()
      expect(btn.getAttribute('aria-expanded')).toBe('false')
    })

    it('closes on outside mousedown and toggles cleanly on mobile <= 640px', () => {
      Object.defineProperty(window, 'innerWidth', { value: 390, writable: true, configurable: true })

      act(() => {
        root.render(<HelpTip text="Мобильная подсказка" />)
      })

      const btn = container.querySelector('button.hig-helptip-btn') as HTMLButtonElement

      act(() => {
        btn.click()
      })
      expect(document.body.querySelector('[role="tooltip"]')).not.toBeNull()

      // Clicking outside closes it
      act(() => {
        document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }))
      })
      expect(document.body.querySelector('[role="tooltip"]')).toBeNull()

      // Toggle open then closed via button tap on mobile
      act(() => {
        btn.click()
      })
      expect(document.body.querySelector('[role="tooltip"]')).not.toBeNull()

      act(() => {
        btn.click()
      })
      expect(document.body.querySelector('[role="tooltip"]')).toBeNull()
    })

    it('auto-flips placement to bottom when trigger is near top of viewport', () => {
      act(() => {
        root.render(<HelpTip text="Подсказка у верхнего края" />)
      })

      const btn = container.querySelector('button.hig-helptip-btn') as HTMLButtonElement
      vi.spyOn(btn, 'getBoundingClientRect').mockReturnValue({
        top: 12,
        bottom: 28,
        left: 200,
        right: 216,
        width: 16,
        height: 16,
        x: 200,
        y: 12,
        toJSON: () => ({}),
      })

      act(() => {
        btn.click()
      })

      const tooltip = document.body.querySelector('[role="tooltip"]') as HTMLElement
      expect(tooltip).not.toBeNull()
      expect(tooltip.getAttribute('data-placement')).toBe('bottom')
      expect(parseFloat(tooltip.style.top)).toBeGreaterThanOrEqual(28)
      expect(parseFloat(tooltip.style.left)).toBeGreaterThanOrEqual(8)
    })
  })

  describe('ToggleSwitch', () => {
    it('renders accessible role="switch" without × or ✓ glyphs and toggles state', () => {
      const onChange = vi.fn()

      act(() => {
        root.render(
          <ToggleSwitch
            checked={false}
            onChange={onChange}
            label="Включить фильтр"
            testId="adguard-switch"
            size="sm"
          />,
        )
      })

      const sw = container.querySelector('[data-testid="adguard-switch"]') as HTMLButtonElement
      expect(sw).not.toBeNull()
      expect(sw.getAttribute('role')).toBe('switch')
      expect(sw.getAttribute('aria-checked')).toBe('false')
      expect(sw.getAttribute('aria-label')).toBe('Включить фильтр')
      expect(sw.className).toContain('hig-switch--sm')
      expect(sw.querySelector('.hig-switch-track')).not.toBeNull()
      expect(sw.querySelector('.hig-switch-thumb')).not.toBeNull()
      expect(sw.textContent).toBe('')
      expect(sw.textContent).not.toContain('×')
      expect(sw.textContent).not.toContain('✓')

      act(() => {
        sw.click()
      })
      expect(onChange).toHaveBeenCalledWith(true)

      act(() => {
        root.render(
          <ToggleSwitch
            checked={true}
            onChange={onChange}
            label="Включить фильтр"
            testId="adguard-switch"
          />,
        )
      })
      expect(sw.getAttribute('aria-checked')).toBe('true')
      act(() => {
        sw.click()
      })
      expect(onChange).toHaveBeenCalledWith(false)
    })

    it('does not call onChange when disabled', () => {
      const onChange = vi.fn()
      act(() => {
        root.render(<ToggleSwitch checked={false} onChange={onChange} disabled label="Locked" />)
      })

      const sw = container.querySelector('button[role="switch"]') as HTMLButtonElement
      expect(sw.disabled).toBe(true)
      act(() => {
        sw.click()
      })
      expect(onChange).not.toHaveBeenCalled()
    })
  })

  describe('SegmentedControl', () => {
    it('renders options, marks active item, shows badges, and switches on click', () => {
      const onChange = vi.fn()
      act(() => {
        root.render(
          <SegmentedControl
            size="sm"
            fullWidth
            value="online"
            onChange={onChange}
            options={[
              { value: 'online', label: 'Онлайн', badge: 5 },
              { value: 'offline', label: 'Оффлайн', badge: 2 },
              { value: 'locked', label: 'Архив', disabled: true },
            ]}
          />,
        )
      })

      const group = container.querySelector('.hig-segmented') as HTMLElement
      expect(group.className).toContain('hig-segmented--sm')
      expect(group.className).toContain('hig-segmented--full')

      const items = Array.from(container.querySelectorAll('button.hig-segmented-item')) as HTMLButtonElement[]
      expect(items).toHaveLength(3)
      expect(items[0].className).toContain('is-active')
      expect(items[0].getAttribute('aria-checked')).toBe('true')
      expect(items[0].querySelector('.hig-segmented-badge')?.textContent).toBe('5')
      expect(items[1].className).not.toContain('is-active')

      act(() => {
        items[1].click()
      })
      expect(onChange).toHaveBeenCalledWith('offline')

      act(() => {
        items[2].click()
      })
      expect(onChange).toHaveBeenCalledTimes(1)
    })
  })

  describe('Icons', () => {
    it('exports monochrome SVG icons with strokeWidth=1.75 and currentColor', () => {
      const allIcons = [
        IconRefresh,
        IconStop,
        IconSettings,
        IconEdit,
        IconHelp,
        IconSun,
        IconMoon,
        IconPlus,
        IconTrash,
        IconCheck,
        IconAlert,
        IconShield,
        IconServer,
        IconDevices,
        IconZap,
        IconGamepad,
        IconSparkles,
        IconActivity,
        IconRoute,
        IconStethoscope,
        IconLock,
        IconEye,
        IconEyeOff,
        IconCopy,
        IconQrCode,
        IconChevronDown,
        IconClock,
        IconSliders,
        IconSearch,
        IconInfo,
      ]

      act(() => {
        root.render(
          <div>
            {allIcons.map((IconComp, idx) => (
              <IconComp key={idx} size={18} />
            ))}
          </div>,
        )
      })

      const svgs = Array.from(container.querySelectorAll('svg.hig-icon'))
      expect(svgs).toHaveLength(allIcons.length)
      for (const svg of svgs) {
        expect(svg.getAttribute('stroke')).toBe('currentColor')
        expect(svg.getAttribute('fill')).toBe('none')
        expect(svg.getAttribute('stroke-width')).toBe('1.75')
        expect(svg.getAttribute('width')).toBe('18')
      }
    })
  })
})
