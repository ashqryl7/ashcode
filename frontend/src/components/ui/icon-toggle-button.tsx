import type { ReactNode } from 'react'

interface IconToggleButtonProps {
  active: boolean
  label: string
  disabled?: boolean
  onClick: () => void
  children: ReactNode
}

export function getIconToggleButtonClassName(active: boolean): string {
  return `p-2 rounded-lg transition-[transform,color,background-color,border-color] duration-150 ease-out active:scale-95 hover:-translate-y-[1px] shadow-sm border disabled:opacity-50 disabled:cursor-not-allowed disabled:active:scale-100 disabled:hover:translate-y-0 ${
    active
      ? 'bg-highlight hover:bg-highlight/90 text-highlight-foreground border-highlight'
      : 'bg-muted hover:bg-muted-foreground/20 text-muted-foreground hover:text-foreground border-border'
  }`
}

export function IconToggleButton({ active, label, disabled = false, onClick, children }: IconToggleButtonProps) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      aria-pressed={active}
      aria-label={label}
      title={label}
      className={getIconToggleButtonClassName(active)}
    >
      {children}
    </button>
  )
}
