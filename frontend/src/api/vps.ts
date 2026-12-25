import { fetchWrapper, fetchWrapperVoid } from './fetchWrapper'
import { API_BASE_URL } from '@/config'

export interface VpsMetrics {
  load?: number
  memTotal?: number
  memFree?: number
  diskTotal?: number
  diskFree?: number
  uptime?: number
  cores?: number
  hostname?: string
  platform?: string
  arch?: string
  version?: string
}

export interface Vps {
  id: string
  name: string
  hostname: string
  platform: string
  arch: string
  agentVersion: string
  status: 'online' | 'offline'
  lastSeen: number
  createdAt: number
  metrics?: VpsMetrics
}

export interface EnrollCodeResponse {
  success: boolean
  code: string
  expiresAt: number
  server: string
  command: string
}

export interface VpsExecResult {
  id: string
  code: number | null
  stdout: string
  stderr: string
  durationMs: number
  timedOut: boolean
}

export interface FsEntry {
  name: string
  dir: boolean
  size: number
  mtime: number
}

export interface UploadFileResult {
  name: string
  path: string
  ok: boolean
  error?: string
  size?: number
}

interface VpsListResponse {
  success: boolean
  nodes: Vps[]
}

interface VpsFsListResponse {
  success: boolean
  path: string
  entries: FsEntry[]
}

interface VpsUploadResponse {
  success: boolean
  results: UploadFileResult[]
}

export async function listVps(): Promise<Vps[]> {
  const res = await fetchWrapper(`${API_BASE_URL}/api/nodes`) as VpsListResponse
  return res.nodes
}

export async function createEnrollCode(): Promise<EnrollCodeResponse> {
  return fetchWrapper(`${API_BASE_URL}/api/nodes/enroll-code`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({}),
  }) as Promise<EnrollCodeResponse>
}

export async function execOnVps(vpsId: string, command: string, timeoutMs?: number): Promise<VpsExecResult> {
  const res = await fetchWrapper(`${API_BASE_URL}/api/nodes/${vpsId}/exec`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(timeoutMs ? { command, timeoutMs } : { command }),
    timeout: (timeoutMs ?? 120000) + 5000,
  }) as { success: boolean; result: VpsExecResult }
  return res.result
}

export async function renameVps(vpsId: string, name: string): Promise<void> {
  return fetchWrapperVoid(`${API_BASE_URL}/api/nodes/${vpsId}/rename`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ name }),
  })
}

export async function revokeVps(vpsId: string): Promise<void> {
  return fetchWrapperVoid(`${API_BASE_URL}/api/nodes/${vpsId}/revoke`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({}),
  })
}

export async function listVpsPath(vpsId: string, path: string): Promise<VpsFsListResponse> {
  return fetchWrapper(`${API_BASE_URL}/api/nodes/${vpsId}/fs/list`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path }),
  }) as Promise<VpsFsListResponse>
}

export async function mkdirVpsPath(vpsId: string, path: string): Promise<void> {
  return fetchWrapperVoid(`${API_BASE_URL}/api/nodes/${vpsId}/fs/mkdir`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path }),
  })
}

export async function deleteVpsPath(vpsId: string, path: string): Promise<void> {
  return fetchWrapperVoid(`${API_BASE_URL}/api/nodes/${vpsId}/fs/delete`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path }),
  })
}

/** XHR upload with progress - avoids the fetch wrapper's 30s timeout. */
export function uploadVpsFile(
  vpsId: string,
  destDir: string,
  file: File,
  onProgress?: (pct: number) => void,
): Promise<UploadFileResult> {
  return new Promise((resolve) => {
    const form = new FormData()
    form.append('path', destDir)
    form.append('files', file)
    const xhr = new XMLHttpRequest()
    xhr.open('POST', `${API_BASE_URL}/api/nodes/${vpsId}/upload`)
    xhr.withCredentials = true
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable && onProgress) onProgress(Math.round((e.loaded / e.total) * 100))
    }
    xhr.onload = () => {
      try {
        const res = JSON.parse(xhr.responseText) as VpsUploadResponse & { error?: string; message?: string }
        const first = res.results?.[0]
        if (xhr.status >= 200 && xhr.status < 300 && res.success && first?.ok) {
          resolve({ name: file.name, path: first.path, ok: true, size: first.size })
        } else {
          resolve({
            name: file.name,
            path: first?.path ?? destDir,
            ok: false,
            error: first?.error ?? res.error ?? res.message ?? `upload failed (HTTP ${xhr.status})`,
          })
        }
      } catch {
        resolve({ name: file.name, path: destDir, ok: false, error: `upload failed (HTTP ${xhr.status})` })
      }
    }
    xhr.onerror = () => resolve({ name: file.name, path: destDir, ok: false, error: 'network error during upload' })
    xhr.send(form)
  })
}

export function vpsDownloadUrl(vpsId: string, path: string): string {
  return `${API_BASE_URL}/api/nodes/${vpsId}/download?path=${encodeURIComponent(path)}`
}
