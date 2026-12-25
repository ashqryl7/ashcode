import { useCallback, useEffect, useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { formatDistanceToNow } from 'date-fns'
import {
  ArrowUp,
  CheckCircle2,
  Download,
  File as FileIcon,
  FileText,
  Folder,
  FolderPlus,
  Home,
  Loader2,
  RefreshCw,
  Trash2,
  Upload,
  XCircle,
} from 'lucide-react'
import { deleteVpsPath, listVpsPath, mkdirVpsPath, uploadVpsFile, vpsDownloadUrl, type FsEntry, type Vps } from '@/api/vps'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'

interface VpsFilesDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  vps: Vps
}

interface UploadItem {
  id: number
  name: string
  pct: number
  status: 'uploading' | 'done' | 'error'
  error?: string
}

function humanSize(n: number): string {
  if (n <= 0) return '-'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let v = n
  let i = 0
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return `${v >= 10 || i === 0 ? Math.round(v) : v.toFixed(1)} ${units[i]}`
}

function parentPath(p: string): string {
  const trimmed = p.replace(/\/+$/, '')
  const idx = trimmed.lastIndexOf('/')
  if (idx <= 0) return '/'
  return trimmed.slice(0, idx)
}

function joinPath(dir: string, name: string): string {
  return `${dir.replace(/\/+$/, '')}/${name}`
}

function pathSegments(p: string): Array<{ label: string; path: string }> {
  const segments = [{ label: '/', path: '/' }]
  let acc = ''
  for (const part of p.split('/').filter(Boolean)) {
    acc += `/${part}`
    segments.push({ label: part, path: acc })
  }
  return segments
}

function agentVersionAtLeast(version: string, want: string): boolean {
  const parse = (v: string) => v.split('.').map((x) => parseInt(x, 10) || 0)
  const [a1, a2, a3] = parse(version)
  const [b1, b2, b3] = parse(want)
  if (a1 !== b1) return a1 > b1
  if (a2 !== b2) return a2 > b2
  return a3 >= b3
}

let uploadSeq = 0

export function VpsFilesDialog({ open, onOpenChange, vps }: VpsFilesDialogProps) {
  const queryClient = useQueryClient()
  const [path, setPath] = useState('/')
  const [uploads, setUploads] = useState<UploadItem[]>([])
  const [mkdirName, setMkdirName] = useState('')
  const [mkdirOpen, setMkdirOpen] = useState(false)
  const [dragOver, setDragOver] = useState(false)
  const [actionError, setActionError] = useState<string | null>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)

  useEffect(() => {
    if (open) {
      setPath('/')
      setUploads([])
      setActionError(null)
      setMkdirOpen(false)
      setMkdirName('')
    }
  }, [open])

  const { data, isLoading, error, refetch, isFetching } = useQuery({
    queryKey: ['vps-fs', vps.id, path],
    queryFn: () => listVpsPath(vps.id, path),
    enabled: open && vps.status === 'online',
    retry: false,
  })

  const entries: FsEntry[] = data?.entries ?? []

  const refresh = useCallback(() => {
    void queryClient.invalidateQueries({ queryKey: ['vps-fs', vps.id, path] })
  }, [queryClient, vps.id, path])

  const mkdirMutation = useMutation({
    mutationFn: (name: string) => mkdirVpsPath(vps.id, joinPath(path, name)),
    onSuccess: () => {
      setMkdirOpen(false)
      setMkdirName('')
      refresh()
    },
    onError: (e: Error) => setActionError(e.message),
  })

  const deleteMutation = useMutation({
    mutationFn: (target: string) => deleteVpsPath(vps.id, target),
    onSuccess: refresh,
    onError: (e: Error) => setActionError(e.message),
  })

  const uploadFiles = useCallback(
    async (files: File[]) => {
      if (files.length === 0) return
      setActionError(null)
      for (const file of files) {
        const id = ++uploadSeq
        setUploads((prev) => [...prev, { id, name: file.name, pct: 0, status: 'uploading' }])
        const res = await uploadVpsFile(vps.id, path, file, (pct) => {
          setUploads((prev) => prev.map((u) => (u.id === id ? { ...u, pct } : u)))
        })
        setUploads((prev) =>
          prev.map((u) =>
            u.id === id ? (res.ok ? { ...u, pct: 100, status: 'done' } : { ...u, status: 'error', error: res.error }) : u,
          ),
        )
      }
      refresh()
    },
    [vps.id, path, refresh],
  )

  const online = vps.status === 'online'

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        className="flex max-h-[85vh] flex-col sm:max-w-3xl"
        onDragOver={(e) => {
          if (!online) return
          e.preventDefault()
          setDragOver(true)
        }}
        onDragLeave={() => setDragOver(false)}
        onDrop={(e) => {
          if (!online) return
          e.preventDefault()
          setDragOver(false)
          const files = Array.from(e.dataTransfer.files)
          void uploadFiles(files)
        }}
      >
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <Folder className="h-4 w-4" /> Files - {vps.name}
          </DialogTitle>
          <DialogDescription>
            Browse, upload and manage files on this machine. Drop files anywhere here to upload.
          </DialogDescription>
        </DialogHeader>

        {!online ? (
          <div className="rounded-lg border border-amber-500/40 bg-amber-500/10 px-4 py-3 text-sm text-amber-600 dark:text-amber-400">
            This VPS is offline right now. Files are available once the agent reconnects.
          </div>
        ) : vps.agentVersion && !agentVersionAtLeast(vps.agentVersion, '0.2.0') ? (
          <div className="space-y-2 rounded-lg border border-amber-500/40 bg-amber-500/10 px-4 py-3 text-sm text-amber-600 dark:text-amber-400">
            <div>
              This machine runs agent {vps.agentVersion} - file browsing needs agent 0.2+. Everything else (terminal, commands) keeps working.
            </div>
            <code className="block break-all rounded bg-background/60 px-2 py-1 font-mono text-xs">
              curl -fsSL {window.location.origin}/agent/install.sh | bash -s -- --server {window.location.origin}
            </code>
            <div className="text-xs opacity-80">Run that once as root on the machine to upgrade the agent in place (identity is kept).</div>
          </div>
        ) : (
          <>
            {/* toolbar: breadcrumb + actions */}
            <div className="flex flex-wrap items-center gap-2">
              <div className="flex min-w-0 flex-1 flex-wrap items-center gap-0.5 rounded-lg border bg-muted/40 px-2 py-1.5 font-mono text-xs">
                {pathSegments(path).map((seg, i) => (
                  <span key={seg.path} className="flex items-center gap-0.5">
                    {i > 0 ? <span className="text-muted-foreground/50">/</span> : null}
                    <button
                      className="rounded px-1 py-0.5 hover:bg-muted hover:text-foreground"
                      onClick={() => setPath(seg.path)}
                      title={seg.path}
                    >
                      {i === 0 ? <Home className="inline h-3 w-3" /> : seg.label}
                    </button>
                  </span>
                ))}
                {isFetching ? <Loader2 className="ml-1 h-3 w-3 animate-spin text-muted-foreground" /> : null}
              </div>
              {path !== '/' ? (
                <Button variant="outline" size="sm" onClick={() => setPath(parentPath(path))} title="Parent directory">
                  <ArrowUp className="h-4 w-4" />
                </Button>
              ) : null}
              <Button variant="outline" size="sm" onClick={() => void refetch()} title="Refresh">
                <RefreshCw className="h-4 w-4" />
              </Button>
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  setMkdirOpen((v) => !v)
                  setActionError(null)
                }}
                disabled={mkdirMutation.isPending}
                title="New folder"
              >
                <FolderPlus className="mr-1 h-4 w-4" /> Folder
              </Button>
              <Button size="sm" onClick={() => fileInputRef.current?.click()} title="Upload files">
                <Upload className="mr-1 h-4 w-4" /> Upload
              </Button>
              <input
                ref={fileInputRef}
                type="file"
                multiple
                className="hidden"
                onChange={(e) => {
                  const files = Array.from(e.target.files ?? [])
                  e.target.value = ''
                  void uploadFiles(files)
                }}
              />
            </div>

            {mkdirOpen ? (
              <div className="flex items-center gap-2">
                <Input
                  autoFocus
                  placeholder="new-folder-name"
                  value={mkdirName}
                  maxLength={255}
                  onChange={(e) => setMkdirName(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && mkdirName.trim()) mkdirMutation.mutate(mkdirName.trim())
                    if (e.key === 'Escape') setMkdirOpen(false)
                  }}
                  className="h-8 text-xs"
                />
                <Button size="sm" onClick={() => mkdirName.trim() && mkdirMutation.mutate(mkdirName.trim())} disabled={!mkdirName.trim() || mkdirMutation.isPending}>
                  {mkdirMutation.isPending ? <Loader2 className="h-4 w-4 animate-spin" /> : 'Create'}
                </Button>
              </div>
            ) : null}

            {actionError ? (
              <div className="rounded-lg border border-red-500/40 bg-red-500/10 px-3 py-2 text-xs text-red-600 dark:text-red-400">
                {actionError}
              </div>
            ) : null}

            {/* file list */}
            <div className="min-h-[220px] flex-1 overflow-y-auto rounded-lg border">
              {isLoading ? (
                <div className="flex items-center gap-2 p-6 text-sm text-muted-foreground">
                  <Loader2 className="h-4 w-4 animate-spin" /> Listing {path}...
                </div>
              ) : error ? (
                <div className="p-6 text-sm text-red-500">{(error as Error).message || 'Could not list this directory.'}</div>
              ) : entries.length === 0 ? (
                <div className="p-8 text-center text-sm text-muted-foreground">
                  This directory is empty. Drop files here or click Upload.
                </div>
              ) : (
                <table className="w-full text-sm">
                  <thead>
                    <tr className="border-b bg-muted/40 text-left text-xs uppercase tracking-wide text-muted-foreground">
                      <th className="px-3 py-2 font-medium">Name</th>
                      <th className="px-3 py-2 text-right font-medium">Size</th>
                      <th className="hidden px-3 py-2 font-medium sm:table-cell">Modified</th>
                      <th className="px-3 py-2 text-right font-medium">Actions</th>
                    </tr>
                  </thead>
                  <tbody>
                    {entries.map((e) => {
                      const full = joinPath(path, e.name)
                      return (
                        <tr key={e.name} className="border-b last:border-0 hover:bg-muted/30">
                          <td className="max-w-0 px-3 py-1.5">
                            <button
                              className="flex w-full items-center gap-2 text-left"
                              onClick={() => e.dir && setPath(full)}
                              title={e.dir ? `Open ${full}` : full}
                            >
                              {e.dir ? (
                                <Folder className="h-4 w-4 shrink-0 text-sky-500" />
                              ) : /\.(txt|md|log|conf|json|ya?ml|env|sh|py|js|ts|html|css|ini|toml)$/i.test(e.name) ? (
                                <FileText className="h-4 w-4 shrink-0 text-muted-foreground" />
                              ) : (
                                <FileIcon className="h-4 w-4 shrink-0 text-muted-foreground" />
                              )}
                              <span className={`truncate ${e.dir ? 'font-medium' : ''}`}>{e.name}</span>
                            </button>
                          </td>
                          <td className="px-3 py-1.5 text-right font-mono text-xs tabular-nums text-muted-foreground">
                            {e.dir ? '-' : humanSize(e.size)}
                          </td>
                          <td className="hidden px-3 py-1.5 text-xs text-muted-foreground sm:table-cell">
                            {e.mtime ? formatDistanceToNow(new Date(e.mtime), { addSuffix: true }) : '-'}
                          </td>
                          <td className="whitespace-nowrap px-3 py-1.5 text-right">
                            {!e.dir ? (
                              <a
                                href={vpsDownloadUrl(vps.id, full)}
                                className="inline-block rounded p-1 text-muted-foreground hover:text-foreground"
                                title="Download"
                              >
                                <Download className="h-3.5 w-3.5" />
                              </a>
                            ) : null}
                            <button
                              className="inline-block rounded p-1 text-red-500/70 hover:text-red-600"
                              title="Delete"
                              onClick={() => {
                                if (confirm(`Delete ${e.dir ? 'folder' : 'file'} "${e.name}"${e.dir ? ' and everything inside it' : ''}? This cannot be undone.`)) {
                                  setActionError(null)
                                  deleteMutation.mutate(full)
                                }
                              }}
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          </td>
                        </tr>
                      )
                    })}
                  </tbody>
                </table>
              )}
            </div>

            {/* upload queue */}
            {uploads.length > 0 ? (
              <div className="space-y-1 rounded-lg border bg-muted/30 p-2" role="status" aria-atomic="true">
                {uploads.slice(-6).map((u) => (
                  <div key={u.id} className="flex items-center gap-2 text-xs">
                    {u.status === 'uploading' ? (
                      <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-muted-foreground" />
                    ) : u.status === 'done' ? (
                      <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-green-600" />
                    ) : (
                      <XCircle className="h-3.5 w-3.5 shrink-0 text-red-500" />
                    )}
                    <span className="min-w-0 flex-1 truncate font-mono">{u.name}</span>
                    {u.status === 'uploading' ? (
                      <div className="flex w-28 items-center gap-1.5">
                        <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-muted">
                          <div className="h-full rounded-full bg-primary transition-all" style={{ width: `${u.pct}%` }} />
                        </div>
                        <span className="w-8 text-right tabular-nums text-muted-foreground">{u.pct}%</span>
                      </div>
                    ) : u.status === 'done' ? (
                      <span className="text-green-600">uploaded</span>
                    ) : (
                      <span className="max-w-40 truncate text-red-500" title={u.error}>
                        {u.error ?? 'failed'}
                      </span>
                    )}
                    <button
                      className="text-muted-foreground/50 hover:text-foreground"
                      onClick={() => setUploads((prev) => prev.filter((x) => x.id !== u.id))}
                      title="Dismiss"
                    >
                      ×
                    </button>
                  </div>
                ))}
              </div>
            ) : null}

            {dragOver ? (
              <div className="pointer-events-none absolute inset-0 flex items-center justify-center rounded-lg border-2 border-dashed border-primary bg-background/80 text-sm font-medium">
                Drop files to upload to {path}
              </div>
            ) : null}
          </>
        )}
      </DialogContent>
    </Dialog>
  )
}
