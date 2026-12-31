export interface DiscoveredModel {
  id: string
  name?: string
  limit?: { context?: number; output?: number }
  capabilities?: Record<string, unknown>
  variants?: Array<Record<string, unknown>>
}

export interface CustomModelEntry {
  name?: string
  modelID?: string
  limit?: { context?: number; output?: number }
  capabilities?: Record<string, unknown>
  variants?: Array<Record<string, unknown>>
  [key: string]: unknown
}

export function normalizeModelRef(_providerId: string, rawId: string): { key: string; modelID?: string } {
  return { key: rawId }
}

export function buildProviderModels(
  _selected: Iterable<string>,
  _providerId: string,
  _prevModels: Record<string, CustomModelEntry>,
  _metaById: Record<string, DiscoveredModel>,
): Record<string, CustomModelEntry> {
  return {}
}
