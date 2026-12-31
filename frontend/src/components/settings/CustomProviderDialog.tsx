import { useEffect, useMemo, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import { Loader2, Plus, RefreshCw, Search } from 'lucide-react'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Checkbox } from '@/components/ui/checkbox'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { settingsApi } from '@/api/settings'
import type { DiscoveredModel } from '@/api/types/settings'
import { getOpenCodeApiErrorMessage } from '@/lib/opencode-errors'
import { invalidateConfigCaches, invalidateProviderCaches } from '@/lib/queryInvalidation'
import { useOpenCodeConfigFile } from '@/hooks/useOpenCodeConfigFile'
import { buildProviderModels, normalizeModelRef, type CustomModelEntry } from './customProviderModels'

/** t86: opencode v2 custom-provider schema - `providers` (plural) section:
 *  { name, package: "aisdk:@ai-sdk/openai-compatible", settings: { baseURL, apiKey }, models } */
interface ProviderSettingsV2 {
  baseURL?: string
  apiKey?: string
  [key: string]: unknown
}

interface CustomProviderEntry {
  name?: string
  package?: string
  settings?: ProviderSettingsV2
  models?: Record<string, CustomModelEntry>
  [key: string]: unknown
}

interface ConfigContent {
  providers?: Record<string, CustomProviderEntry>
  [key: string]: unknown
}

const OPENAI_COMPAT_PACKAGE = 'aisdk:@ai-sdk/openai-compatible'

const PRESETS: Array<{ id: string; label: string; baseUrl: string }> = [
  { id: 'nvidia-nim', label: 'NVIDIA NIM', baseUrl: 'https://integrate.api.nvidia.com/v1' },
  { id: 'openrouter', label: 'OpenRouter', baseUrl: 'https://openrouter.ai/api/v1' },
  { id: 'groq', label: 'Groq', baseUrl: 'https://api.groq.com/openai/v1' },
  { id: 'deepseek', label: 'DeepSeek', baseUrl: 'https://api.deepseek.com/v1' },
  { id: 'together', label: 'Together AI', baseUrl: 'https://api.together.xyz/v1' },
  { id: 'ollama', label: 'Ollama (local)', baseUrl: 'http://127.0.0.1:11434/v1' },
  { id: 'vllm', label: 'vLLM (local)', baseUrl: 'http://127.0.0.1:8000/v1' },
  { id: 'custom', label: 'Custom endpoint', baseUrl: '' },
]

function slugify(value: string): string {
  return value.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '')
}

function isValidBaseUrl(value: string): boolean {
  if (!/^https?:\/\//i.test(value)) return false
  try {
    const parsed = new URL(value)
    return Boolean(parsed.hostname)
  } catch {
    return false
  }
}

interface CustomProviderDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  editingId: string | null
}

export function CustomProviderDialog({ open, onOpenChange, editingId }: CustomProviderDialogProps) {
  const queryClient = useQueryClient()
  const { data: configFile } = useOpenCodeConfigFile(open)

  const [preset, setPreset] = useState('custom')
  const [name, setName] = useState('')
  const [id, setId] = useState('')
  const [idTouched, setIdTouched] = useState(false)
  const [baseUrl, setBaseUrl] = useState('')
  const [apiKey, setApiKey] = useState('')
  const [existingKey, setExistingKey] = useState('')
  const [discovered, setDiscovered] = useState<string[]>([])
  const [selected, setSelected] = useState<Set<string>>(new Set())
  const [manual, setManual] = useState('')
  const [search, setSearch] = useState('')
  const [discovering, setDiscovering] = useState(false)
  const [discoverError, setDiscoverError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [existingModelCount, setExistingModelCount] = useState(0)
  const [modelMeta, setModelMeta] = useState<Record<string, DiscoveredModel>>({})

  const initializedRef = useRef<string | null>(null)
  useEffect(() => {
    if (!open) {
      initializedRef.current = null
      return
    }
    if (!configFile) return
    const initKey = `${editingId ?? 'new'}:${configFile.revision ?? ''}`
    if (initializedRef.current?.startsWith(`${editingId ?? 'new'}:`)) return
    initializedRef.current = initKey
    const providerMap = ((configFile.content as ConfigContent | undefined))?.providers ?? {}
    const entry = editingId ? providerMap[editingId] : undefined
    setPreset('custom')
    setName(entry?.name ?? editingId ?? '')
    setId(editingId ?? '')
    setIdTouched(Boolean(editingId))
    const url = entry?.settings?.baseURL ?? ''
    setBaseUrl(url)
    const key = entry?.settings?.apiKey ?? ''
    setExistingKey(key)
    setApiKey('')
    setExistingModelCount(Object.keys(entry?.models ?? {}).length)
    setModelMeta({})
    const existingModels = Object.keys(entry?.models ?? {}).sort()
    setDiscovered(existingModels)
    setSelected(new Set(existingModels))
    setManual('')
    setSearch('')
    setDiscoverError(null)
    const match = PRESETS.find((p) => p.baseUrl !== '' && p.baseUrl === url)
    if (match) setPreset(match.id)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, editingId, configFile])

  const handleNameChange = (value: string) => {
    setName(value)
    if (!idTouched) setId(slugify(value))
  }

  const handleDiscover = async () => {
    if (!baseUrl.trim()) {
      toast.error('Enter a base URL first')
      return
    }
    if (!isValidBaseUrl(baseUrl.trim())) {
      toast.error('Base URL must start with http:// or https://')
      return
    }
    setDiscovering(true)
    setDiscoverError(null)
    try {
      const key = apiKey.trim() || existingKey || undefined
      const result = await settingsApi.discoverOpenCodeModels(baseUrl.trim(), key)
      const items = result.items?.length
        ? result.items
        : (result.models ?? []).map((id) => ({ id }))
      const models = items.map((item) => item.id).filter(Boolean)
      if (items.length > 0) {
        setModelMeta((prev) => {
          const next = { ...prev }
          for (const item of items) next[item.id] = item
          return next
        })
      }
      setDiscovered((prev) => {
        const providerId = id.trim()
        const seen = new Set(prev.map((model) => normalizeModelRef(providerId, model).key))
        const next = [...prev]
        for (const model of models) {
          const key = normalizeModelRef(providerId, model).key
          if (!seen.has(key)) {
            next.push(model)
            seen.add(key)
          }
        }
        return next
      })
      if (editingId) {
        if (models.length === 0) {
          setDiscoverError('Endpoint returned no models. Add model IDs manually below.')
          toast.info('No models discovered - add model IDs manually below')
        } else {
          toast.success(`Found ${models.length} model${models.length === 1 ? '' : 's'} - check the ones to add`)
        }
      } else {
        setSelected(new Set(models))
        if (models.length === 0) {
          setDiscoverError('Endpoint returned no models. Add model IDs manually below.')
          toast.info('No models discovered - add model IDs manually below')
        } else {
          toast.success(`Discovered ${models.length} model${models.length === 1 ? '' : 's'}`)
        }
      }
    } catch (error) {
      const msg = getOpenCodeApiErrorMessage(error, 'Could not discover models')
      setDiscoverError(msg)
      toast.error(msg)
    } finally {
      setDiscovering(false)
    }
  }

  const visibleModels = useMemo(() => {
    const q = search.trim().toLowerCase()
    if (!q) return discovered
    return discovered.filter((m) => m.toLowerCase().includes(q))
  }, [discovered, search])

  const toggleModel = (model: string) => {
    setSelected((prev) => {
      const next = new Set(prev)
      if (next.has(model)) next.delete(model)
      else next.add(model)
      return next
    })
  }

  const addManual = () => {
    const parts = manual.split(',').map((s) => s.trim()).filter(Boolean)
    if (parts.length === 0) return
    setSelected((prev) => {
      const next = new Set(prev)
      parts.forEach((p) => next.add(p))
      return next
    })
    setDiscovered((prev) => {
      const next = [...prev]
      parts.forEach((p) => {
        if (!next.includes(p)) next.push(p)
      })
      return next
    })
    setManual('')
  }

  const duplicateId = Boolean(
    !editingId &&
      id.trim() &&
      configFile &&
      Boolean((configFile.content as ConfigContent | undefined)?.providers?.[id.trim()]),
  )

  const canSave = Boolean(
    id.trim() &&
      /^[a-z0-9-]+$/.test(id.trim()) &&
      baseUrl.trim() &&
      isValidBaseUrl(baseUrl.trim()) &&
      configFile &&
      !saving &&
      !duplicateId,
  )

  const handleSave = async () => {
    if (!configFile || !canSave) return
    setSaving(true)
    try {
      const content = JSON.parse(JSON.stringify(configFile.content)) as ConfigContent
      const providersMap = { ...(content.providers ?? {}) }
      const prevEntry = providersMap[id] ?? {}
      const entry: CustomProviderEntry = { ...prevEntry }
      entry.name = name.trim() || id
      if (!entry.package) entry.package = OPENAI_COMPAT_PACKAGE
      const baseURL = baseUrl.trim().replace(/\/+$/, '')
      entry.settings = { ...(entry.settings ?? {}), baseURL }
      const nextKey = apiKey.trim()
      if (nextKey) {
        entry.settings.apiKey = nextKey
      } else if (!editingId) {
        delete entry.settings.apiKey
      }
      // Preserve previous model metadata and merge gateway metadata discovered above.
      entry.models = buildProviderModels(selected, id.trim(), prevEntry.models ?? {}, modelMeta)
      content.providers = { ...providersMap, [id]: entry }
      await settingsApi.updateOpenCodeConfig({ content, expectedRevision: configFile.revision })
      invalidateConfigCaches(queryClient)
      invalidateProviderCaches(queryClient)
      toast.success(
        editingId
          ? `Provider ${id} updated - ${selected.size} model${selected.size === 1 ? '' : 's'}`
          : `Provider ${id} added with ${selected.size} model${selected.size === 1 ? '' : 's'}`,
      )
      onOpenChange(false)
    } catch (error) {
      toast.error(getOpenCodeApiErrorMessage(error, 'Could not save provider'))
    } finally {
      setSaving(false)
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-2xl grid-cols-1 max-h-[85dvh] overflow-y-auto overflow-x-hidden">
        <DialogHeader>
          <DialogTitle>{editingId ? 'Edit Custom Provider' : 'Add Custom Provider'}</DialogTitle>
          <DialogDescription>
            {editingId
              ? 'Update the endpoint or API key. Existing models stay checked - uncheck one to remove it.'
              : 'Connect any OpenAI-compatible endpoint. Discovered models become selectable in every model picker.'}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4">
          <div className="space-y-1.5">
            <Label htmlFor="cp-preset">Preset</Label>
            <Select
              value={preset}
              onValueChange={(v) => {
                setPreset(v)
                const p = PRESETS.find((x) => x.id === v)
                if (p && p.baseUrl) setBaseUrl(p.baseUrl)
              }}
            >
              <SelectTrigger id="cp-preset">
                <SelectValue placeholder="Choose a preset" />
              </SelectTrigger>
              <SelectContent>
                {PRESETS.map((p) => (
                  <SelectItem key={p.id} value={p.id}>
                    {p.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>

          <div className="grid gap-4 sm:grid-cols-2">
            <div className="space-y-1.5">
              <Label htmlFor="cp-name">Display name</Label>
              <Input
                id="cp-name"
                value={name}
                onChange={(e) => handleNameChange(e.target.value)}
                placeholder="My Provider"
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="cp-id">Provider ID</Label>
              <Input
                id="cp-id"
                value={id}
                onChange={(e) => {
                  setId(e.target.value)
                  setIdTouched(true)
                }}
                placeholder="my-provider"
                disabled={Boolean(editingId)}
                className="font-mono"
              />
              <p className="text-xs text-muted-foreground">
                Lowercase letters, numbers, hyphens.
                {duplicateId && <span className="block text-destructive">A provider with this ID already exists.</span>}
              </p>
            </div>
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="cp-url">Base URL</Label>
            <Input
              id="cp-url"
              value={baseUrl}
              onChange={(e) => setBaseUrl(e.target.value)}
              placeholder="https://api.example.com/v1"
              className="font-mono"
            />
            {baseUrl.trim() !== '' && !isValidBaseUrl(baseUrl.trim()) && (
              <p className="text-xs text-destructive">Must be a valid http(s) URL, e.g. https://api.example.com/v1</p>
            )}
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="cp-key">API key</Label>
            <Input
              id="cp-key"
              type="password"
              value={apiKey}
              onChange={(e) => setApiKey(e.target.value)}
              placeholder={existingKey ? 'Saved - leave blank to keep current key' : 'Optional for local servers'}
            />
          </div>

          <div className="rounded-lg border border-border bg-muted/30 p-3 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="min-w-0">
                <p className="text-sm font-medium">Models</p>
                <p className="text-xs text-muted-foreground">
                  {editingId
                    ? `${existingModelCount} existing model${existingModelCount === 1 ? '' : 's'} kept unless unchecked`
                    : 'Discover from the endpoint or add model IDs manually. You can also save the provider and add models later.'}
                </p>
              </div>
              <Button
                type="button"
                size="sm"
                variant="outline"
                onClick={handleDiscover}
                disabled={discovering || !baseUrl.trim() || !isValidBaseUrl(baseUrl.trim())}
                aria-busy={discovering}
              >
                {discovering ? (
                  <Loader2 className="h-3.5 w-3.5 mr-1 animate-spin" />
                ) : (
                  <RefreshCw className="h-3.5 w-3.5 mr-1" />
                )}
                {discovering ? 'Discovering...' : 'Discover'}
              </Button>
            </div>

            {discovered.length > 0 && (
              <div className="space-y-2">
                <div className="relative">
                  <Search className="absolute left-2.5 top-2.5 h-4 w-4 text-muted-foreground" />
                  <Input
                    value={search}
                    onChange={(e) => setSearch(e.target.value)}
                    placeholder="Filter models"
                    className="pl-8"
                  />
                </div>
                <div className="max-h-48 overflow-y-auto rounded-md border border-border bg-background divide-y divide-border/60">
                  {visibleModels.map((m) => (
                    <label
                      key={m}
                      className="flex items-center gap-2.5 px-3 py-2 text-sm cursor-pointer hover:bg-muted/40"
                    >
                      <Checkbox checked={selected.has(m)} onCheckedChange={() => toggleModel(m)} />
                      <span className="min-w-0 flex-1 truncate font-mono text-xs">{m}</span>
                    </label>
                  ))}
                  {visibleModels.length === 0 && (
                    <p className="px-3 py-2 text-xs text-muted-foreground">No models match the filter.</p>
                  )}
                </div>
                <div className="flex items-center justify-between text-xs text-muted-foreground">
                  <span>{selected.size} selected</span>
                  <button
                    type="button"
                    className="underline hover:text-foreground"
                    onClick={() => setSelected(new Set(discovered))}
                  >
                    Select all
                  </button>
                </div>
              </div>
            )}

            {discovered.length === 0 && !discovering && (
              <p className="text-xs text-muted-foreground">
                No models listed yet. Use Discover, or type model IDs below (comma separated) and press Add.
              </p>
            )}
            {discoverError && (
              <p className="text-xs text-destructive" role="alert">{discoverError}</p>
            )}

            <div className="flex flex-wrap gap-2">
              <Input
                value={manual}
                onChange={(e) => setManual(e.target.value)}
                placeholder="Add model IDs manually (comma separated)"
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault()
                    addManual()
                  }
                }}
                className="font-mono text-xs min-w-0 flex-1"
              />
              <Button type="button" size="sm" variant="secondary" onClick={addManual} disabled={!manual.trim()} className="shrink-0">
                <Plus className="h-3.5 w-3.5 mr-1" />
                Add
              </Button>
            </div>
          </div>
        </div>

        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)} disabled={saving}>
            Cancel
          </Button>
          <Button onClick={handleSave} disabled={!canSave}>
            {saving && <Loader2 className="h-4 w-4 mr-1 animate-spin" />}
            {editingId ? 'Save changes' : 'Add provider'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
