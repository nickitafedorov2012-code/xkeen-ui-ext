export interface ToggleSwitchProps {
  checked: boolean
  onChange: (checked: boolean) => void
  disabled?: boolean
  label?: string
  title?: string
  id?: string
  testId?: string
  size?: 'sm' | 'md'
}

export function ToggleSwitch({
  checked,
  onChange,
  disabled = false,
  label,
  title,
  id,
  testId,
  size = 'md',
}: ToggleSwitchProps) {
  const sizeClass = size === 'sm' ? ' hig-switch--sm' : ''

  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={title ?? label}
      disabled={disabled}
      data-testid={testId}
      className={`hig-switch${sizeClass}`}
      onClick={() => {
        if (!disabled) {
          onChange(!checked)
        }
      }}
    >
      <span className="hig-switch-track" aria-hidden="true">
        <span className="hig-switch-thumb" />
      </span>
    </button>
  )
}

export default ToggleSwitch
