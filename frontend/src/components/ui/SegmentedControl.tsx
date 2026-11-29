import React from 'react'

export interface SegmentedOption {
  value: string
  label: React.ReactNode
  badge?: React.ReactNode
  disabled?: boolean
  title?: string
}

export interface SegmentedControlProps {
  options: SegmentedOption[]
  value: string
  onChange: (value: string) => void
  size?: 'sm' | 'md'
  fullWidth?: boolean
  className?: string
}

export function SegmentedControl({
  options,
  value,
  onChange,
  size = 'md',
  fullWidth = false,
  className,
}: SegmentedControlProps) {
  const classes = [
    'hig-segmented',
    size === 'sm' ? 'hig-segmented--sm' : '',
    fullWidth ? 'hig-segmented--full' : '',
    className ?? '',
  ]
    .filter(Boolean)
    .join(' ')

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
    const enabled = options.filter((opt) => !opt.disabled)
    if (enabled.length === 0) return
    const idx = enabled.findIndex((opt) => opt.value === value)
    const dir = e.key === 'ArrowRight' ? 1 : -1
    const nextIdx = idx === -1 ? 0 : (idx + dir + enabled.length) % enabled.length
    e.preventDefault()
    onChange(enabled[nextIdx].value)
  }

  return (
    <div className={classes} role="radiogroup" onKeyDown={handleKeyDown}>
      {options.map((opt) => {
        const active = opt.value === value
        return (
          <button
            key={opt.value}
            type="button"
            role="radio"
            aria-checked={active}
            disabled={opt.disabled}
            title={opt.title}
            className={`hig-segmented-item${active ? ' is-active' : ''}`}
            onClick={() => {
              if (!opt.disabled && opt.value !== value) {
                onChange(opt.value)
              }
            }}
          >
            <span>{opt.label}</span>
            {opt.badge !== undefined && opt.badge !== null && (
              <span className="hig-segmented-badge">{opt.badge}</span>
            )}
          </button>
        )
      })}
    </div>
  )
}

export default SegmentedControl
