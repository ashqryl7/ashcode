import { useState } from 'react'
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import { api, RepoRecord } from '@/lib/api'
import {
  FolderGit2,
  GitBranch,
  Plus,
  RefreshCw,
  Trash2,
  ArrowUpRight,
  Search,
  FolderOpen,
} from 'lucide-react'

interface ReposViewProps {
  onOpenRepo: (repo: RepoRecord) => void
}

export function ReposView({ onOpenRepo }: ReposViewProps) {
  const qc = useQueryClient()
  const [showAdd, setShowAdd] = useState(false)
  const [repoUrl, setRepoUrl] = useState('')
  const [localPath, setLocalPath] = useState('')
  const [branch, setBranch] = useState('')
  const [error, setError] = useState<string | null>(null)

  const { data: repos = [], isLoading } = useQuery({
    queryKey: ['repos'],
    queryFn: api.listRepos,
  })

  const createMut = useMutation({
    mutationFn: () =>
      api.createRepo({
        repoUrl: repoUrl.trim() || undefined,
        localPath: localPath.trim() || undefined,
        branch: branch.trim() || undefined,
      }),
    onSuccess: (repo) => {
      qc.invalidateQueries({ queryKey: ['repos'] })
      setShowAdd(false)
      setRepoUrl('')
      setLocalPath('')
      setBranch('')
      setError(null)
      onOpenRepo(repo)
    },
    onError: (err) => setError(err instanceof Error ? err.message : 'Failed to add repo'),
  })

  const discoverMut = useMutation({
    mutationFn: api.discoverRepos,
    onSuccess: () => qc.invalidateQueries({ queryKey: ['repos'] }),
  })

  const deleteMut = useMutation({
    mutationFn: api.deleteRepo,
    onSuccess: () => qc.invalidateQueries({ queryKey: ['repos'] }),
  })

  const pullMut = useMutation({
    mutationFn: api.pullRepo,
    onSuccess: () => qc.invalidateQueries({ queryKey: ['repos'] }),
  })

  return (
    <div className="p-6 max-w-6xl mx-auto">
      <div className="flex flex-wrap items-center justify-between gap-4 mb-6">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#f4f5f7]">Repositories</h1>
          <p className="text-[13px] text-[#9aa1b0] mt-0.5">
            Manage cloned and local workspaces on your VPS.
          </p>
        </div>

        <div className="flex items-center gap-2.5">
          <button
            onClick={() => discoverMut.mutate()}
            disabled={discoverMut.isPending}
            className="flex items-center gap-1.5 rounded-lg border border-[#232732] bg-[#111318] hover:bg-[#1d212a] px-3 py-2 text-[13px] text-[#f4f5f7] transition"
          >
            <Search className="w-3.5 h-3.5 text-[#9aa1b0]" />
            {discoverMut.isPending ? 'Scanning...' : 'Discover'}
          </button>

          <button
            onClick={() => setShowAdd((v) => !v)}
            className="flex items-center gap-1.5 rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-[13px] font-medium text-white transition"
          >
            <Plus className="w-4 h-4" />
            Add Repository
          </button>
        </div>
      </div>

      {showAdd && (
        <div className="mb-6 rounded-xl border border-[#232732] bg-[#111318] p-5">
          <h3 className="text-[14px] font-medium text-[#f4f5f7] mb-3">
            Clone Git URL or Register Local Directory
          </h3>
          {error && (
            <div className="mb-3 rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-[12px] text-red-300">
              {error}
            </div>
          )}
          <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
            <input
              type="text"
              value={repoUrl}
              onChange={(e) => setRepoUrl(e.target.value)}
              placeholder="https://github.com/user/repo.git"
              className="rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] placeholder-[#646c7d] focus:border-blue-500 focus:outline-none"
            />
            <input
              type="text"
              value={localPath}
              onChange={(e) => setLocalPath(e.target.value)}
              placeholder="Or local path: /root/projects/app"
              className="rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] placeholder-[#646c7d] focus:border-blue-500 focus:outline-none"
            />
            <input
              type="text"
              value={branch}
              onChange={(e) => setBranch(e.target.value)}
              placeholder="Branch (optional)"
              className="rounded-lg border border-[#232732] bg-[#0a0b0e] px-3 py-2 text-[13px] text-[#f4f5f7] placeholder-[#646c7d] focus:border-blue-500 focus:outline-none"
            />
          </div>
          <div className="flex justify-end gap-2 mt-4">
            <button
              onClick={() => setShowAdd(false)}
              className="rounded-lg border border-[#232732] px-3 py-1.5 text-[12px] text-[#9aa1b0] hover:text-[#f4f5f7]"
            >
              Cancel
            </button>
            <button
              onClick={() => createMut.mutate()}
              disabled={createMut.isPending}
              className="rounded-lg bg-blue-600 hover:bg-blue-500 disabled:opacity-50 px-3.5 py-1.5 text-[12px] font-medium text-white"
            >
              {createMut.isPending ? 'Adding...' : 'Create'}
            </button>
          </div>
        </div>
      )}

      {isLoading ? (
        <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
          {[1, 2, 3].map((i) => (
            <div
              key={i}
              className="h-36 rounded-xl border border-[#232732] bg-[#111318] animate-pulse"
            />
          ))}
        </div>
      ) : repos.length === 0 ? (
        <div className="rounded-xl border border-dashed border-[#232732] bg-[#111318]/50 p-12 text-center">
          <FolderOpen className="w-8 h-8 text-[#646c7d] mx-auto mb-3" />
          <p className="text-[14px] font-medium text-[#f4f5f7]">No repositories yet</p>
          <p className="text-[13px] text-[#9aa1b0] mt-1">
            Clone a repository, register a local path, or click Discover to scan your workspace.
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
          {repos.map((repo) => {
            const title =
              repo.name || repo.localPath.split('/').filter(Boolean).pop() || 'Repository'
            return (
              <div
                key={repo.id}
                className="group rounded-xl border border-[#232732] bg-[#111318] hover:border-[#353b4b] hover:-translate-y-[1px] transition p-4 flex flex-col justify-between"
              >
                <div>
                  <div className="flex items-start justify-between gap-2">
                    <div className="flex items-center gap-2.5 min-w-0">
                      <div className="h-8 w-8 rounded-lg bg-[#171a21] border border-[#232732] flex items-center justify-center text-blue-400 shrink-0">
                        <FolderGit2 className="w-4 h-4" />
                      </div>
                      <div className="min-w-0">
                        <h3 className="text-[14px] font-medium text-[#f4f5f7] truncate">
                          {title}
                        </h3>
                        <p className="text-[11px] font-mono text-[#646c7d] truncate">
                          {repo.localPath}
                        </p>
                      </div>
                    </div>
                  </div>

                  <div className="flex items-center gap-2 mt-3.5">
                    {repo.branch && (
                      <span className="inline-flex items-center gap-1 rounded-md bg-[#171a21] border border-[#232732] px-2 py-0.5 text-[11px] font-mono text-[#9aa1b0]">
                        <GitBranch className="w-3 h-3 text-emerald-400" />
                        {repo.branch}
                      </span>
                    )}
                    <span className="inline-flex items-center rounded-md bg-emerald-500/10 border border-emerald-500/20 px-2 py-0.5 text-[11px] text-emerald-400">
                      {repo.cloneStatus}
                    </span>
                  </div>
                </div>

                <div className="flex items-center justify-between gap-2 mt-4 pt-3 border-t border-[#232732]">
                  <div className="flex items-center gap-1">
                    {!repo.isLocal && (
                      <button
                        onClick={() => pullMut.mutate(repo.id)}
                        title="Git pull"
                        className="p-1.5 rounded-md text-[#9aa1b0] hover:text-[#f4f5f7] hover:bg-[#1d212a] transition"
                      >
                        <RefreshCw className="w-3.5 h-3.5" />
                      </button>
                    )}
                    <button
                      onClick={() => deleteMut.mutate(repo.id)}
                      title="Remove from list"
                      className="p-1.5 rounded-md text-[#9aa1b0] hover:text-red-400 hover:bg-red-500/10 transition"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>

                  <button
                    onClick={() => onOpenRepo(repo)}
                    className="flex items-center gap-1 rounded-md bg-[#171a21] hover:bg-blue-600 border border-[#232732] hover:border-blue-500 px-2.5 py-1.5 text-[12px] font-medium text-[#f4f5f7] transition"
                  >
                    Open
                    <ArrowUpRight className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
