import { useState } from 'react'
import { useSettings } from '@/hooks/useSettings'
import { useVersionCheck } from '@/hooks/useVersionCheck'
import { MANAGER_COLOR_THEME_ID, OPENCODE_THEMES, isColorThemeId } from '@opencode-manager/shared/themes'
import { Loader2, Image as ImageIcon, Palette, RotateCcw, Upload } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { SessionAutomationSettings } from './SessionAutomationSettings'
import { WalkthroughSettings } from './WalkthroughSettings'
import {
  ACCENT_PRESETS,
  clearCustomAccent,
  DEFAULT_CUSTOM_APPEARANCE,
  loadCustomAppearance,
  saveCustomAppearance,
  type CustomAppearance,
} from '@/lib/theme/customAppearance'

export function GeneralSettings() {
  const { preferences, isLoading, updateSettings, isUpdating } = useSettings()
  const { data: versionInfo, isLoading: isVersionLoading } = useVersionCheck()
  const [customApp, setCustomApp] = useState<CustomAppearance>(() => loadCustomAppearance())
  const [bgInput, setBgInput] = useState<string>(() => loadCustomAppearance().backgroundImage ?? '')

  const updateCustomApp = (patch: Partial<CustomAppearance>) => {
    const next = { ...customApp, ...patch }
    setCustomApp(next)
    saveCustomAppearance(next)
  }

  const [uploadingBg, setUploadingBg] = useState(false)

  const handleBgFileUpload = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0]
    if (!file) return
    setUploadingBg(true)
    try {
      const formData = new FormData()
      formData.append('file', file)
      const res = await fetch('/api/settings/background', {
        method: 'POST',
        body: formData,
        credentials: 'include',
      })
      if (res.ok) {
        const data = (await res.json()) as { url?: string }
        if (data.url) {
          setBgInput(data.url)
          updateCustomApp({ backgroundImage: data.url })
        }
      }
    } finally {
      setUploadingBg(false)
    }
  }

  if (isLoading) {
    return (
      <div className="flex items-center justify-center py-12">
        <Loader2 className="h-8 w-8 animate-spin text-muted-foreground" />
      </div>
    )
  }

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-lg font-semibold text-foreground">General Preferences</h2>
        <div className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
          <span>AshCode</span>
          {isVersionLoading ? (
            <Loader2 className="h-3 w-3 animate-spin text-muted-foreground" />
          ) : versionInfo?.currentVersion ? (
            <>
              <span className="text-sm font-mono bg-muted px-2 py-0.5 rounded">
                {versionInfo.currentVersion}
              </span>
              {versionInfo.updateAvailable && versionInfo.latestVersion && (
                <a
                  href={versionInfo.releaseUrl ?? ''}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="text-xs font-medium text-success hover:text-success/80 transition-colors"
                >
                  v{versionInfo.latestVersion} available
                </a>
              )}
            </>
          ) : (
            <span>unknown</span>
          )}
        </div>
      </div>

      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4">
        <div className="min-w-0 space-y-0.5">
          <Label htmlFor="appearance">Appearance</Label>
          <p className="text-sm text-muted-foreground">
            Choose light, dark, or follow your system
          </p>
        </div>
        <Select
          value={preferences?.theme || 'dark'}
          onValueChange={(value) => updateSettings({ theme: value as 'dark' | 'light' | 'system' })}
        >
          <SelectTrigger id="appearance" className="w-full shrink-0 sm:w-40">
            <SelectValue placeholder="Select a theme" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="dark">Dark</SelectItem>
            <SelectItem value="light">Light</SelectItem>
            <SelectItem value="system">System</SelectItem>
          </SelectContent>
        </Select>
      </div>

      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4">
        <div className="min-w-0 space-y-0.5">
          <Label htmlFor="colorTheme">Theme</Label>
          <p className="text-sm text-muted-foreground">
            Use the Manager palette or an OpenCode theme
          </p>
        </div>
        <Select
          value={preferences?.colorTheme ?? MANAGER_COLOR_THEME_ID}
          onValueChange={(value) => {
            if (isColorThemeId(value)) updateSettings({ colorTheme: value })
          }}
        >
          <SelectTrigger id="colorTheme" className="w-full shrink-0 sm:w-40">
            <SelectValue placeholder="Select a theme" />
          </SelectTrigger>
          <SelectContent className="max-h-80">
            <SelectItem value={MANAGER_COLOR_THEME_ID}>Manager</SelectItem>
            {OPENCODE_THEMES.map((theme) => (
              <SelectItem key={theme.id} value={theme.id}>
                {theme.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>

      <div className="divide-y divide-border">
        <div className="flex items-start justify-between gap-4 py-3">
          <div className="min-w-0 space-y-0.5">
            <Label htmlFor="simpleChatMode">Simple chat mode</Label>
            <p className="text-sm text-muted-foreground">
              Show only your messages and the assistant's replies. Hides tool calls, reasoning, diffs, and agent details.
            </p>
          </div>
          <Switch
            id="simpleChatMode"
            checked={preferences?.simpleChatMode ?? false}
            onCheckedChange={(checked) => updateSettings({ simpleChatMode: checked })}
          />
        </div>

        <div className="flex items-start justify-between gap-4 py-3">
          <div className="min-w-0 space-y-0.5">
            <Label htmlFor="autoScroll">Auto-scroll</Label>
            <p className="text-sm text-muted-foreground">
              Automatically scroll to bottom when new messages arrive
            </p>
          </div>
          <Switch
            id="autoScroll"
            checked={preferences?.autoScroll ?? true}
            onCheckedChange={(checked) => updateSettings({ autoScroll: checked })}
          />
        </div>

        {!preferences?.simpleChatMode && (
          <>
            <div className="flex items-start justify-between gap-4 py-3">
              <div className="min-w-0 space-y-0.5">
                <Label htmlFor="showReasoning">Show reasoning</Label>
                <p className="text-sm text-muted-foreground">
                  Display model reasoning and thought process
                </p>
              </div>
              <Switch
                id="showReasoning"
                checked={preferences?.showReasoning ?? true}
                onCheckedChange={(checked) => updateSettings({ showReasoning: checked })}
              />
            </div>

            <div className="flex items-start justify-between gap-4 py-3">
              <div className="min-w-0 space-y-0.5">
                <Label htmlFor="groupToolCalls">Group exploration</Label>
                <p className="text-sm text-muted-foreground">
                  Collapse consecutive reads, searches, and fetches into one summary line
                </p>
              </div>
              <Switch
                id="groupToolCalls"
                checked={preferences?.groupToolCalls ?? true}
                onCheckedChange={(checked) => updateSettings({ groupToolCalls: checked })}
              />
            </div>

            <div className="flex items-start justify-between gap-4 py-3">
              <div className="min-w-0 space-y-0.5">
                <Label htmlFor="expandToolCalls">Expand tool calls</Label>
                <p className="text-sm text-muted-foreground">
                  Automatically expand tool call details by default
                </p>
              </div>
              <Switch
                id="expandToolCalls"
                checked={preferences?.expandToolCalls ?? false}
                onCheckedChange={(checked) => updateSettings({ expandToolCalls: checked })}
              />
            </div>

            <div className="flex items-start justify-between gap-4 py-3">
              <div className="min-w-0 space-y-0.5">
                <Label htmlFor="expandDiffs">Expand diffs</Label>
                <p className="text-sm text-muted-foreground">
                  Show file diffs expanded by default for edit operations
                </p>
              </div>
              <Switch
                id="expandDiffs"
                checked={preferences?.expandDiffs ?? true}
                onCheckedChange={(checked) => updateSettings({ expandDiffs: checked })}
              />
            </div>
          </>
        )}
      </div>

      {isUpdating && (
        <div className="flex items-center gap-2 text-sm text-muted-foreground">
          <Loader2 className="h-4 w-4 animate-spin" />
          <span>Saving...</span>
        </div>
      )}

      {/* Theme & Background Studio */}
      <section className="rounded-xl border border-border bg-card p-5 space-y-5">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Palette className="h-4 w-4 text-primary" />
            <h3 className="text-sm font-semibold text-foreground">Theme &amp; Background Studio</h3>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => {
              setBgInput(DEFAULT_CUSTOM_APPEARANCE.backgroundImage ?? '')
              clearCustomAccent()
              setCustomApp(DEFAULT_CUSTOM_APPEARANCE)
              saveCustomAppearance(DEFAULT_CUSTOM_APPEARANCE)
            }}
            className="h-7 gap-1.5 text-xs text-muted-foreground hover:text-foreground"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset
          </Button>
        </div>

        <div className="flex items-center justify-between gap-4 border-b border-border pb-4">
          <div className="min-w-0 space-y-0.5">
            <Label htmlFor="liquidGlass">Liquid Glass Surfaces</Label>
            <p className="text-xs text-muted-foreground">
              Translucent obsidian glass panels with specular highlights
            </p>
          </div>
          <Switch
            id="liquidGlass"
            checked={customApp.liquidGlass}
            onCheckedChange={(checked) => updateCustomApp({ liquidGlass: checked })}
          />
        </div>

        {/* Custom Accent Color */}
        <div className="space-y-2.5">
          <Label>Custom Accent Color</Label>
          <div className="flex flex-wrap items-center gap-2">
            {ACCENT_PRESETS.map((preset) => {
              const isSelected =
                (preset.color === '' && !customApp.accentColor) ||
                customApp.accentColor?.toLowerCase() === preset.color.toLowerCase()
              return (
                <button
                  key={preset.id}
                  type="button"
                  onClick={() => {
                    if (!preset.color) clearCustomAccent()
                    updateCustomApp({ accentColor: preset.color || null })
                  }}
                  className={`flex items-center gap-2 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition-[transform,border-color,background-color] duration-150 hover:-translate-y-[1px] active:scale-[0.98] ${
                    isSelected
                      ? 'border-primary bg-primary/10 text-foreground'
                      : 'border-border bg-background/60 text-muted-foreground hover:text-foreground'
                  }`}
                >
                  <span
                    className="h-3 w-3 rounded-full border border-border"
                    style={{ backgroundColor: preset.color || 'var(--color-primary)' }}
                  />
                  {preset.label}
                </button>
              )
            })}
            <label className="flex items-center gap-2 rounded-lg border border-border bg-background/60 px-2.5 py-1.5 text-xs text-muted-foreground cursor-pointer hover:text-foreground">
              <input
                type="color"
                value={customApp.accentColor || '#3b82f6'}
                onChange={(e) => updateCustomApp({ accentColor: e.target.value })}
                className="h-4 w-4 cursor-pointer rounded border-0 bg-transparent p-0"
              />
              <span>Custom</span>
            </label>
          </div>
        </div>

        {/* Custom Background Picture */}
        <div className="space-y-3 border-t border-border pt-4">
          <div className="flex items-center gap-2">
            <ImageIcon className="h-4 w-4 text-primary" />
            <Label htmlFor="bgImageInput">Background Picture</Label>
          </div>
          <div className="flex flex-col sm:flex-row gap-2">
            <Input
              id="bgImageInput"
              value={bgInput}
              onChange={(e) => setBgInput(e.target.value)}
              placeholder="Paste image URL (.png, .jpg, .webp)…"
              className="flex-1"
            />
            <div className="flex items-center gap-2">
              <Button
                type="button"
                variant="secondary"
                size="sm"
                onClick={() => updateCustomApp({ backgroundImage: bgInput.trim() || null })}
              >
                Apply URL
              </Button>
              {customApp.backgroundImage && (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    setBgInput('')
                    updateCustomApp({ backgroundImage: null })
                  }}
                >
                  Clear
                </Button>
              )}
              <label className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md border border-border bg-background px-3 text-xs font-medium text-foreground hover:bg-accent transition-colors">
                <Upload className="h-3.5 w-3.5" />
                {uploadingBg ? 'Uploading…' : 'Upload Picture'}
                <input
                  type="file"
                  accept="image/png,image/jpeg,image/webp"
                  onChange={handleBgFileUpload}
                  className="sr-only"
                />
              </label>
            </div>
          </div>

          {customApp.backgroundImage && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-4 pt-2">
              <div className="space-y-1.5">
                <div className="flex justify-between text-xs text-muted-foreground">
                  <span>Background Blur</span>
                  <span className="font-mono">{customApp.backgroundBlur}px</span>
                </div>
                <input
                  type="range"
                  min={0}
                  max={24}
                  value={customApp.backgroundBlur}
                  onChange={(e) => updateCustomApp({ backgroundBlur: Number(e.target.value) })}
                  className="w-full accent-primary"
                />
              </div>

              <div className="space-y-1.5">
                <div className="flex justify-between text-xs text-muted-foreground">
                  <span>Overlay Dimmer (Readability)</span>
                  <span className="font-mono">{customApp.backgroundDim}%</span>
                </div>
                <input
                  type="range"
                  min={20}
                  max={95}
                  value={customApp.backgroundDim}
                  onChange={(e) => updateCustomApp({ backgroundDim: Number(e.target.value) })}
                  className="w-full accent-primary"
                />
              </div>
            </div>
          )}
        </div>
      </section>

      <SessionAutomationSettings />

      <WalkthroughSettings />
    </div>
  )
}
