/* eslint-disable react-refresh/only-export-components */
import { createContext, useContext, useEffect, useState } from 'react'
import { useSettings } from '@/hooks/useSettings'
import { applyColorTheme, getDocumentThemeMode, type ThemeMode } from '@/lib/theme/colorTheme'
import {
  applyCustomAppearance,
  CUSTOM_APPEARANCE_EVENT,
  loadCustomAppearance,
} from '@/lib/theme/customAppearance'

const ThemeContext = createContext<ThemeMode | null>(null)

export function ThemeProvider({ children }: { children: React.ReactNode }) {
  const { preferences } = useSettings()
  const [themeMode, setThemeMode] = useState<ThemeMode>(getDocumentThemeMode)
  const hasPreferences = preferences !== undefined
  const theme = preferences?.theme || 'dark'
  const colorTheme = preferences?.colorTheme

  useEffect(() => {
    if (!hasPreferences) return

    const root = document.documentElement

    const applyTheme = (isDark: boolean) => {
      root.classList.toggle('dark', isDark)
      setThemeMode(isDark ? 'dark' : 'light')
      applyColorTheme(root, colorTheme, isDark)
      applyCustomAppearance(loadCustomAppearance())
    }

    if (theme === 'system') {
      const mediaQuery = window.matchMedia('(prefers-color-scheme: dark)')
      applyTheme(mediaQuery.matches)

      const listener = (event: MediaQueryListEvent) => applyTheme(event.matches)
      mediaQuery.addEventListener('change', listener)
      return () => mediaQuery.removeEventListener('change', listener)
    }

    applyTheme(theme === 'dark')
  }, [hasPreferences, theme, colorTheme])

  useEffect(() => {
    applyCustomAppearance(loadCustomAppearance())
    const onCustomChange = () => applyCustomAppearance(loadCustomAppearance())
    window.addEventListener(CUSTOM_APPEARANCE_EVENT, onCustomChange)
    return () => window.removeEventListener(CUSTOM_APPEARANCE_EVENT, onCustomChange)
  }, [])

  return <ThemeContext.Provider value={themeMode}>{children}</ThemeContext.Provider>
}

export function useThemeMode(): ThemeMode | null {
  return useContext(ThemeContext)
}
