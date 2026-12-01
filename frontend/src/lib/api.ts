export interface AuthUser {
  id: string
  name: string
  email: string
  role: string
}

export interface RepoRecord {
  id: number
  repoUrl: string | null
  localPath: string
  branch: string | null
  defaultBranch: string | null
  cloneStatus: string
  clonedAt: number
  lastPulled: number | null
  isWorktree: boolean | null
  isLocal: boolean | null
  lastAccessedAt: number | null
  name: string | null
}

export interface HealthResponse {
  status: string
  timestamp: string
  database: string
  opencode: string
  opencodePort: number
  opencodeVersion: string | null
  opencodeManagerVersion: string
  runtime: string
}

export interface FileNode {
  name: string
  path: string
  isDir: boolean
  size: number
  children?: FileNode[] | null
}

export async function apiFetch<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, {
    credentials: 'include',
    headers: {
      'Content-Type': 'application/json',
      ...(init?.headers ?? {}),
    },
    ...init,
  })

  if (!res.ok) {
    let msg = `Request failed (${res.status})`
    try {
      const data = (await res.json()) as { error?: string }
      if (data.error) msg = data.error
    } catch {
      // ignore non-json
    }
    throw new Error(msg)
  }

  if (res.status === 204) return undefined as T
  return res.json() as Promise<T>
}

export const api = {
  getSession: () => apiFetch<{ user: AuthUser } | null>('/api/auth/get-session'),
  getAuthConfig: () =>
    apiFetch<{ providers: string[]; registrationEnabled: boolean; hasUsers: boolean }>(
      '/api/auth-info/config',
    ),
  signIn: (email: string, password: string) =>
    apiFetch<{ token: string; user: AuthUser }>('/api/auth/sign-in/email', {
      method: 'POST',
      body: JSON.stringify({ email, password }),
    }),
  signUp: (email: string, password: string, name: string) =>
    apiFetch<{ token: string; user: AuthUser }>('/api/auth/sign-up/email', {
      method: 'POST',
      body: JSON.stringify({ email, password, name }),
    }),
  signOut: () => apiFetch<{ success: boolean }>('/api/auth/sign-out', { method: 'POST' }),
  getHealth: () => apiFetch<HealthResponse>('/api/health'),

  listRepos: () => apiFetch<RepoRecord[]>('/api/repos'),
  createRepo: (payload: { repoUrl?: string; localPath?: string; branch?: string; name?: string }) =>
    apiFetch<RepoRecord>('/api/repos', { method: 'POST', body: JSON.stringify(payload) }),
  discoverRepos: () => apiFetch<{ discovered: number }>('/api/repos/discover', { method: 'POST' }),
  deleteRepo: (id: number) => apiFetch<{ success: boolean }>(`/api/repos/${id}`, { method: 'DELETE' }),
  pullRepo: (id: number) =>
    apiFetch<{ success: boolean; output: string }>(`/api/repos/${id}/pull`, { method: 'POST' }),
  gitStatus: (id: number) =>
    apiFetch<{ branch: string; branches: string[]; files: { status: string; path: string }[]; clean: boolean }>(
      `/api/repos/${id}/git/status`,
    ),
  gitDiff: (id: number, path?: string) =>
    apiFetch<{ diff: string }>(`/api/repos/${id}/git/diff${path ? `?path=${encodeURIComponent(path)}` : ''}`),
  gitCommit: (id: number, message: string, addAll = true) =>
    apiFetch<{ success: boolean; output: string }>(`/api/repos/${id}/git/commit`, {
      method: 'POST',
      body: JSON.stringify({ message, add_all: addAll }),
    }),
  gitPush: (id: number) =>
    apiFetch<{ success: boolean; output: string }>(`/api/repos/${id}/git/push`, { method: 'POST' }),
  switchBranch: (id: number, branch: string) =>
    apiFetch<{ success: boolean; branch: string }>(`/api/repos/${id}/branch/switch`, {
      method: 'POST',
      body: JSON.stringify({ branch }),
    }),

  listTree: (root: string, depth = 3) =>
    apiFetch<FileNode[]>(`/api/files/tree?root=${encodeURIComponent(root)}&depth=${depth}`),
  readFile: (path: string, root: string) =>
    apiFetch<{ path: string; content: string; size: number }>(
      `/api/files/content?path=${encodeURIComponent(path)}&root=${encodeURIComponent(root)}`,
    ),
  writeFile: (path: string, content: string, root: string) =>
    apiFetch<{ success: boolean }>('/api/files/content', {
      method: 'PUT',
      body: JSON.stringify({ path, content, root }),
    }),

  listProviders: () => apiFetch<Record<string, unknown>>('/api/settings/providers'),
  getOpenCodeConfig: () => apiFetch<{ path: string; config: Record<string, unknown> }>('/api/settings/opencode-config'),
  updateOpenCodeConfig: (config: Record<string, unknown>) =>
    apiFetch<{ success: boolean }>('/api/settings/opencode-config', {
      method: 'PUT',
      body: JSON.stringify(config),
    }),
  getAgentsMd: () => apiFetch<{ content: string }>('/api/settings/agents-md'),
  updateAgentsMd: (content: string) =>
    apiFetch<{ success: boolean }>('/api/settings/agents-md', {
      method: 'PUT',
      body: JSON.stringify({ content }),
    }),

  listSchedules: () =>
    apiFetch<
      {
        id: number
        repoId: number
        name: string
        enabled: boolean
        intervalMinutes: number | null
        cronExpression: string | null
        prompt: string
        lastRunAt: number | null
      }[]
    >('/api/settings/schedules'),
  createSchedule: (payload: {
    repoId: number
    name: string
    intervalMinutes?: number
    prompt: string
  }) =>
    apiFetch<{ id: number }>('/api/settings/schedules', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  toggleSchedule: (id: number) =>
    apiFetch<{ success: boolean }>(`/api/settings/schedules/${id}/toggle`, { method: 'POST' }),
  deleteSchedule: (id: number) =>
    apiFetch<{ success: boolean }>(`/api/settings/schedules/${id}`, { method: 'DELETE' }),

  listOpenCodeSessions: (directory?: string) =>
    apiFetch<{ id: string; title?: string; directory?: string; time?: { updated?: number } }[]>(
      `/api/opencode/session${directory ? `?directory=${encodeURIComponent(directory)}` : ''}`,
    ),
  createOpenCodeSession: (directory: string, title?: string) =>
    apiFetch<{ id: string; title?: string }>(
      `/api/opencode/session?directory=${encodeURIComponent(directory)}`,
      {
        method: 'POST',
        body: JSON.stringify({ title }),
      },
    ),
  getSessionMessages: (sessionId: string, directory: string) =>
    apiFetch<
      {
        info: { id: string; role: string; time?: { created?: number } }
        parts: { type: string; text?: string; tool?: string; state?: { status?: string } }[]
      }[]
    >(`/api/opencode/session/${sessionId}/message?directory=${encodeURIComponent(directory)}`),
  sendSessionPrompt: (sessionId: string, directory: string, text: string) =>
    apiFetch<unknown>(
      `/api/opencode/session/${sessionId}/prompt_async?directory=${encodeURIComponent(directory)}`,
      {
        method: 'POST',
        body: JSON.stringify({ parts: [{ type: 'text', text }] }),
      },
    ),
  abortSession: (sessionId: string, directory: string) =>
    apiFetch<unknown>(
      `/api/opencode/session/${sessionId}/abort?directory=${encodeURIComponent(directory)}`,
      { method: 'POST' },
    ),
}
