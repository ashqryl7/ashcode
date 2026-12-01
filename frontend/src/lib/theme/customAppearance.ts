export interface CustomAppearance {
  liquidGlass: boolean
  accentColor: string | null
  backgroundImage: string | null
  backgroundBlur: number
  backgroundDim: number
}

export const CUSTOM_APPEARANCE_STORAGE_KEY = 'ocm-custom-appearance'
export const CUSTOM_APPEARANCE_EVENT = 'ocm-custom-appearance-change'

export const DEFAULT_CUSTOM_APPEARANCE: CustomAppearance = {
  liquidGlass: true,
  accentColor: '#8ab4f8',
  backgroundImage: '/backgrounds/noir-rain.jpg',
  backgroundBlur: 3,
  backgroundDim: 52,
}

export const ACCENT_PRESETS: Array<{ id: string; label: string; color: string }> = [
  { id: 'noir-rain', label: 'Noir Rain', color: '#8ab4f8' },
  { id: 'default', label: 'Theme Default', color: '' },
  { id: 'emerald', label: 'Emerald', color: '#34d399' },
  { id: 'cyan', label: 'Ice Cyan', color: '#22d3ee' },
  { id: 'amber', label: 'Amber', color: '#fbbf24' },
  { id: 'rose', label: 'Crimson', color: '#fb7185' },
]

export function loadCustomAppearance(): CustomAppearance {
  try {
    const raw = localStorage.getItem(CUSTOM_APPEARANCE_STORAGE_KEY)
    if (!raw) return DEFAULT_CUSTOM_APPEARANCE
    const parsed = JSON.parse(raw) as Partial<CustomAppearance>
    return {
      liquidGlass: typeof parsed.liquidGlass === 'boolean' ? parsed.liquidGlass : true,
      accentColor:
        parsed.accentColor === null
          ? null
          : typeof parsed.accentColor === 'string' && parsed.accentColor
            ? parsed.accentColor
            : DEFAULT_CUSTOM_APPEARANCE.accentColor,
      backgroundImage:
        parsed.backgroundImage === null
          ? null
          : typeof parsed.backgroundImage === 'string' && parsed.backgroundImage.trim()
            ? parsed.backgroundImage.trim()
            : DEFAULT_CUSTOM_APPEARANCE.backgroundImage,
      backgroundBlur:
        typeof parsed.backgroundBlur === 'number'
          ? Math.max(0, Math.min(24, parsed.backgroundBlur))
          : DEFAULT_CUSTOM_APPEARANCE.backgroundBlur,
      backgroundDim:
        typeof parsed.backgroundDim === 'number'
          ? Math.max(20, Math.min(95, parsed.backgroundDim))
          : DEFAULT_CUSTOM_APPEARANCE.backgroundDim,
    }
  } catch {
    return DEFAULT_CUSTOM_APPEARANCE
  }
}

export function saveCustomAppearance(next: CustomAppearance): void {
  try {
    localStorage.setItem(CUSTOM_APPEARANCE_STORAGE_KEY, JSON.stringify(next))
  } catch {
    // ignore quota errors
  }
  applyCustomAppearance(next)
  window.dispatchEvent(new CustomEvent(CUSTOM_APPEARANCE_EVENT, { detail: next }))
}

export function clearCustomAccent(): void {
  const root = document.documentElement
  for (const prop of [
    '--color-primary',
    '--color-primary-hover',
    '--color-ring',
    '--color-highlight',
    '--color-info',
    '--color-agent-build',
    '--color-accent',
    '--color-border',
  ]) {
    root.style.removeProperty(prop)
  }
}

export function applyCustomAppearance(cfg: CustomAppearance): void {
  const root = document.documentElement

  if (cfg.liquidGlass) {
    root.setAttribute('data-liquid-glass', 'true')
    root.style.setProperty('--color-background', '#050608')
    root.style.setProperty('--color-background-gradient', '#07090d')
    root.style.setProperty('--color-card', 'rgba(12, 15, 22, 0.52)')
    root.style.setProperty('--color-card-hover', 'rgba(22, 27, 40, 0.66)')
    root.style.setProperty('--color-muted', 'rgba(14, 18, 28, 0.50)')
    root.style.setProperty('--color-popover', 'rgba(10, 13, 20, 0.84)')
    root.style.setProperty('--color-input', 'rgba(16, 20, 30, 0.58)')
  } else {
    root.removeAttribute('data-liquid-glass')
  }

  if (cfg.accentColor) {
    const c = cfg.accentColor
    root.style.setProperty('--color-primary', c)
    root.style.setProperty('--color-primary-hover', `color-mix(in oklab, ${c} 82%, white)`)
    root.style.setProperty('--color-ring', c)
    root.style.setProperty('--color-highlight', c)
    root.style.setProperty('--color-info', c)
    root.style.setProperty('--color-agent-build', c)
    root.style.setProperty('--color-accent', `color-mix(in oklab, ${c} 18%, rgba(12, 15, 22, 0.65))`)
    root.style.setProperty('--color-border', `color-mix(in oklab, ${c} 24%, rgba(255, 255, 255, 0.14))`)
  }

  if (cfg.backgroundImage) {
    const safeUrl = cfg.backgroundImage.replace(/"/g, '%22')
    root.style.setProperty('--ocm-bg-image', `url("${safeUrl}")`)
    root.style.setProperty('--ocm-bg-blur', `${cfg.backgroundBlur}px`)
    root.style.setProperty('--ocm-bg-dim', `${cfg.backgroundDim}%`)
    root.setAttribute('data-custom-bg', 'true')
  } else {
    root.style.removeProperty('--ocm-bg-image')
    root.style.removeProperty('--ocm-bg-blur')
    root.style.removeProperty('--ocm-bg-dim')
    root.removeAttribute('data-custom-bg')
  }
}
