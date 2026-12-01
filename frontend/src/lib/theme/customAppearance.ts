export interface CustomAppearance {
  accentColor: string | null
  backgroundImage: string | null
  backgroundBlur: number
  backgroundDim: number
}

export const CUSTOM_APPEARANCE_STORAGE_KEY = 'ocm-custom-appearance'
export const CUSTOM_APPEARANCE_EVENT = 'ocm-custom-appearance-change'

export const DEFAULT_CUSTOM_APPEARANCE: CustomAppearance = {
  accentColor: null,
  backgroundImage: null,
  backgroundBlur: 8,
  backgroundDim: 78,
}

export const ACCENT_PRESETS: Array<{ id: string; label: string; color: string }> = [
  { id: 'default', label: 'Theme Default', color: '' },
  { id: 'blue', label: 'Electric Blue', color: '#3b82f6' },
  { id: 'emerald', label: 'Emerald', color: '#10b981' },
  { id: 'cyan', label: 'Cyan', color: '#06b6d4' },
  { id: 'amber', label: 'Amber', color: '#f59e0b' },
  { id: 'rose', label: 'Rose', color: '#f43f5e' },
]

export function loadCustomAppearance(): CustomAppearance {
  try {
    const raw = localStorage.getItem(CUSTOM_APPEARANCE_STORAGE_KEY)
    if (!raw) return DEFAULT_CUSTOM_APPEARANCE
    const parsed = JSON.parse(raw) as Partial<CustomAppearance>
    return {
      accentColor: typeof parsed.accentColor === 'string' && parsed.accentColor ? parsed.accentColor : null,
      backgroundImage:
        typeof parsed.backgroundImage === 'string' && parsed.backgroundImage.trim()
          ? parsed.backgroundImage.trim()
          : null,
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
  root.style.removeProperty('--color-primary')
  root.style.removeProperty('--color-primary-hover')
  root.style.removeProperty('--color-ring')
}

export function applyCustomAppearance(cfg: CustomAppearance): void {
  const root = document.documentElement

  if (cfg.accentColor) {
    root.style.setProperty('--color-primary', cfg.accentColor)
    root.style.setProperty('--color-primary-hover', `color-mix(in oklab, ${cfg.accentColor} 85%, black)`)
    root.style.setProperty('--color-ring', cfg.accentColor)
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
