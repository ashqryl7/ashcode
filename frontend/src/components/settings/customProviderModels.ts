import type { DiscoveredModel } from '@/api/types/settings'

export type { DiscoveredModel }

export interface CustomModelEntry {
  name?: string
  modelID?: string
  limit?: { context?: number; output?: number }
  capabilities?: Record<string, unknown>
  variants?: Array<Record<string, unknown>>
  [key: string]: unknown
}

export interface NormalizedModelRef {
  key: string
  modelID?: string
}

export function prettyModelName(id: string): string {
  const tail = id.includes('/') ? id.slice(id.lastIndexOf('/') + 1) : id
  return tail.replace(/[-_]+/g, ' ').trim() || id
}

/** OpenCode uses the map key as the picker model ID and `modelID` as the ID sent to the provider. */
export function normalizeModelRef(providerId: string, rawId: string): NormalizedModelRef {
  const id = rawId.trim()
  const pid = providerId.trim()
  const prefix = pid ? `${pid}/` : ''
  if (prefix && id.startsWith(prefix) && id.length > prefix.length) {
    return { key: id.slice(prefix.length), modelID: id }
  }
  return { key: id }
}

function variantKey(value: unknown): string {
  if (value && typeof value === 'object' && 'id' in value) {
    const id = (value as { id?: unknown }).id
    if (typeof id === 'string' || typeof id === 'number') return String(id)
  }
  return JSON.stringify(value)
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === 'object' && !Array.isArray(value)
}

function mergeCapabilities(
  existing: Record<string, unknown> | undefined,
  incoming: Record<string, unknown> | undefined,
): Record<string, unknown> | undefined {
  if (!incoming) return existing
  const merged: Record<string, unknown> = isPlainObject(existing) ? { ...existing } : {}
  for (const [key, value] of Object.entries(incoming)) {
    if (merged[key] === undefined) {
      merged[key] = value
      continue
    }
    if (key === 'reasoning' && isPlainObject(merged[key]) && isPlainObject(value)) {
      const reasoning: Record<string, unknown> = { ...(merged[key] as Record<string, unknown>) }
      for (const [rKey, rValue] of Object.entries(value)) {
        if (reasoning[rKey] === undefined) reasoning[rKey] = rValue
      }
      merged[key] = reasoning
    }
  }
  return merged
}

function mergeVariants(
  existing: Array<Record<string, unknown>> | undefined,
  incoming: Array<Record<string, unknown>> | undefined,
): Array<Record<string, unknown>> | undefined {
  if (!incoming?.length) return existing
  const merged = Array.isArray(existing) ? [...existing] : []
  const seen = new Set(merged.map(variantKey))
  for (const variant of incoming) {
    const key = variantKey(variant)
    if (!seen.has(key)) {
      merged.push(variant)
      seen.add(key)
    }
  }
  return merged
}

/**
 * Builds the OpenCode v2 `providers.<id>.models` map from selected discovered IDs.
 * Metadata from the gateway is saved so custom providers get accurate limits and reasoning
 * variants; provider-prefixed IDs are mapped to bare picker keys with `modelID` preserved
 * so OpenCode's built-in catalog entries are overridden instead of duplicated.
 */
export function buildProviderModels(
  selected: Iterable<string>,
  providerId: string,
  prevModels: Record<string, CustomModelEntry>,
  metaById: Record<string, DiscoveredModel>,
): Record<string, CustomModelEntry> {
  const models: Record<string, CustomModelEntry> = {}
  for (const rawId of selected) {
    const id = rawId.trim()
    if (!id) continue
    const { key, modelID } = normalizeModelRef(providerId, id)
    const pid = providerId.trim()
    const prev = prevModels[key] ?? prevModels[id]
    const entry: CustomModelEntry =
      prev && typeof prev === 'object' && Object.keys(prev).length > 0 ? { ...prev } : {}
    const savedModelID = typeof entry.modelID === 'string' ? entry.modelID : undefined
    const meta =
      metaById[id] ??
      metaById[key] ??
      (pid ? metaById[`${pid}/${key}`] : undefined) ??
      (savedModelID ? metaById[savedModelID] : undefined)

    if (meta) {
      if (meta.name && !entry.name) entry.name = meta.name
      if (meta.limit && !entry.limit) entry.limit = meta.limit
      const capabilities = mergeCapabilities(entry.capabilities, meta.capabilities)
      if (capabilities) entry.capabilities = capabilities
      const variants = mergeVariants(entry.variants, meta.variants)
      if (variants?.length) entry.variants = variants
    }
    if (modelID && !entry.modelID) entry.modelID = modelID
    if (!entry.name) entry.name = meta?.name || prettyModelName(id)
    models[key] = entry
  }
  return models
}
