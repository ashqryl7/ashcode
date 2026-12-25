import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { formatDistanceToNow } from 'date-fns'
import {
  Check,
  Files,
  HardDrive,
  Loader2,
  MemoryStick,
  Pencil,
  Plus,
  RefreshCw,
  Server,
  Terminal as TerminalIcon,
  Trash2,
  X,
} from 'lucide-react'
import { Link } from 'react-router-dom'
import { execOnVps, listVps, renameVps, revokeVps, type Vps, type VpsExecResult } from '@/api/vps'
import { AddVpsDialog } from '@/components/vps/AddVpsDialog'
import { VpsFilesDialog } from '@/components/vps/VpsFiles'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { showToast } from '@/lib/toast'

function statusDotClass(vps: Vps): string {
  return vps.status === 'online'
    ? 'bg-green-500 shadow-[0_0_6px_rgba(34,197,94,0.8)]'
    : 'bg-muted-foreground/40'
}

function humanBytes(n: number | undefined): string | null {
  if (n === undefined || !Number.isFinite(n) || n <= 0) return null
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let v = n
  let i = 0
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return `${v >= 10 || i === 0 ? Math.round(v) : v.toFixed(1)} ${units[i]}`
}

function humanUptime(seconds: number | undefined): string | null {
  if (seconds === undefined || !Number.isFinite(seconds) || seconds <= 0) return null
  const d = Math.floor(seconds / 86400)
  const h = Math.floor((seconds % 86400) / 3600)
  const m = Math.floor((seconds % 3600) / 60)
  if (d > 0) return `up ${d}d ${h}h`
  if (h > 0) return `up ${h}h ${m}m`
  return `up ${m}m`
}

function MetricChip({ icon, text, warn }: { icon?: React.ReactNode; text: string; warn?: boolean }) {
  return (
    <span
      className={`inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[11px] tabular-nums ${
        warn ? 'border-amber-500/40 bg-amber-500/10 text-amber-600 dark:text-amber-400' : 'text-muted-foreground'
      }`}
    >
      {icon}
      {text}
    </span>
  )
}

function VpsCard({ vps }: { vps: Vps }) {
  const queryClient = useQueryClient()
  const [command, setCommand] = useState('')
  const [result, setResult] = useState<VpsExecResult | null>(null)
  const [execError, setExecError] = useState<string | null>(null)
  const [editing, setEditing] = useState(false)
  const [draftName, setDraftName] = useState(vps.name)
  const [filesOpen, setFilesOpen] = useState(false)

  const execMutation = useMutation({
    mutationFn: () => execOnVps(vps.id, command),
    onSuccess: (r) => {
      setExecError(null)
      setResult(r)
    },
    onError: (err) => {
      const msg = err instanceof Error ? err.message : 'Command execution failed'
      setExecError(msg)
      showToast.error(msg)
    },
  })
  const revokeMutation = useMutation({
    mutationFn: () => revokeVps(vps.id),
    onError: (err) => {
      showToast.error(err instanceof Error ? err.message : 'Failed to remove VPS')
    },
    onSettled: () => void queryClient.invalidateQueries({ queryKey: ['vps-list'] }),
  })
  const renameMutation = useMutation({
    mutationFn: (name: string) => renameVps(vps.id, name),
    onSuccess: () => {
      queryClient.setQueryData<Vps[]>(['vps-list'], (old) =>
        old ? old.map((n) => (n.id === vps.id ? { ...n, name: draftName } : n)) : old,
      )
      setEditing(false)
    },
    onError: (err) => {
      showToast.error(err instanceof Error ? err.message : 'Failed to rename VPS')
    },
  })

  const online = vps.status === 'online'
  const memTotal = vps.metrics?.memTotal
  const memFree = vps.metrics?.memFree
  const memPct = memTotal != null && memFree != null && memTotal > 0 ? Math.round((1 - memFree / memTotal) * 100) : null
  const diskTotal = vps.metrics?.diskTotal
  const diskFree = vps.metrics?.diskFree
  const diskPct = diskTotal != null && diskFree != null && diskTotal > 0 ? Math.round((1 - diskFree / diskTotal) * 100) : null
  const load = typeof vps.metrics?.load === 'number' ? vps.metrics.load.toFixed(2) : null
  const uptime = humanUptime(vps.metrics?.uptime)
  const ramTotal = humanBytes(memTotal)
  const diskTotalStr = humanBytes(diskTotal)

  const startEdit = () => {
    setDraftName(vps.name)
    setEditing(true)
  }
  const submitRename = () => {
    const trimmed = draftName.trim()
    if (!trimmed || trimmed === vps.name) {
      setEditing(false)
      return
    }
    renameMutation.mutate(trimmed)
  }

  return (
    <div className="group/vps rounded-xl border bg-card p-4 shadow-sm">
      <div className="flex flex-wrap items-center gap-3">
        <span className={`inline-block h-2.5 w-2.5 shrink-0 rounded-full ${statusDotClass(vps)}`} />
        <HardDrive className="h-4 w-4 shrink-0 text-muted-foreground" />
        <div className="min-w-0 flex-1">
          {editing ? (
            <div className="flex items-center gap-1.5">
              <Input
                autoFocus
                value={draftName}
                maxLength={64}
                onChange={(e) => setDraftName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') submitRename()
                  if (e.key === 'Escape') setEditing(false)
                }}
                className="h-7 w-48 text-sm"
                aria-label="VPS name"
              />
              <Button size="icon" variant="ghost" className="h-7 w-7" onClick={submitRename} disabled={renameMutation.isPending} title="Save name">
                {renameMutation.isPending ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Check className="h-3.5 w-3.5" />}
              </Button>
              <Button size="icon" variant="ghost" className="h-7 w-7" onClick={() => setEditing(false)} title="Cancel">
                <X className="h-3.5 w-3.5" />
              </Button>
            </div>
          ) : (
            <div className="flex items-center gap-2">
              <span className="truncate font-medium">{vps.name}</span>
              <button
                onClick={startEdit}
                className="rounded p-0.5 text-muted-foreground/40 transition hover:text-foreground focus:text-foreground"
                title="Rename"
                aria-label="Rename VPS"
              >
                <Pencil className="h-3.5 w-3.5" />
              </button>
              <Badge variant="outline" className="font-mono text-[10px] uppercase">
                {vps.status}
              </Badge>
            </div>
          )}
          <div className="mt-0.5 truncate text-xs text-muted-foreground">
            {vps.hostname !== vps.name ? `${vps.hostname} · ` : ''}
            {[vps.platform, vps.arch, vps.metrics?.cores ? `${vps.metrics.cores} cores` : null, `agent ${vps.agentVersion}`]
              .filter(Boolean)
              .join(' · ')}
          </div>
        </div>
        <div className="flex items-center gap-1.5">
          <Button asChild variant="outline" size="sm">
            <Link to={`/vps/${vps.id}/terminal`}>
              <TerminalIcon className="mr-1 h-4 w-4" /> Terminal
            </Link>
          </Button>
          <Button variant="outline" size="sm" onClick={() => setFilesOpen(true)} disabled={!online} title={online ? 'Browse files' : 'VPS is offline'}>
            <Files className="mr-1 h-4 w-4" /> Files
          </Button>
          <Button
            variant="ghost"
            size="sm"
            className="text-red-500 hover:text-red-600"
            onClick={() => {
              if (confirm(`Remove ${vps.name}? The agent on that machine will stop connecting and its saved token stops working.`)) {
                revokeMutation.mutate()
              }
            }}
            title="Remove VPS"
          >
            <Trash2 className="h-4 w-4" />
          </Button>
        </div>
      </div>

      <div className="mt-2.5 flex flex-wrap items-center gap-1.5" role="status" aria-atomic="true">
        {memPct !== null ? (
          <MetricChip
            icon={<MemoryStick className="h-3 w-3" />}
            text={`mem ${memPct}%${ramTotal ? ` of ${ramTotal}` : ''}`}
            warn={memPct >= 90}
          />
        ) : null}
        {diskPct !== null ? (
          <MetricChip icon={<HardDrive className="h-3 w-3" />} text={`disk ${diskPct}%${diskTotalStr ? ` of ${diskTotalStr}` : ''}`} warn={diskPct >= 90} />
        ) : null}
        {load ? <MetricChip text={`load ${load}`} /> : null}
        {uptime ? <MetricChip text={uptime} /> : null}
        {!online ? <MetricChip text={`last seen ${formatDistanceToNow(new Date(vps.lastSeen), { addSuffix: true })}`} /> : null}
      </div>

      <div className="mt-3 flex gap-2">
        <Input
          placeholder={online ? 'Run a quick command...' : 'VPS is offline'}
          value={command}
          disabled={!online}
          onChange={(e) => setCommand(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && command.trim() && online) execMutation.mutate()
          }}
          className="h-9 font-mono text-xs"
        />
        <Button size="sm" disabled={!online || !command.trim() || execMutation.isPending} onClick={() => execMutation.mutate()}>
          {execMutation.isPending ? <Loader2 className="h-4 w-4 animate-spin" /> : 'Run'}
        </Button>
      </div>

      {execError ? (
        <div className="mt-3 rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive">
          {execError}
        </div>
      ) : null}

      {result ? (
        <div className="mt-3 rounded-lg border bg-muted/40 p-3">
          <div className="mb-1.5 flex items-center justify-between text-[11px] text-muted-foreground">
            <span className={result.code === 0 ? 'text-success font-medium' : 'text-destructive font-medium'}>
              {result.timedOut ? 'Timed out' : `exit ${result.code ?? '?'}`}
            </span>
            <span>{result.durationMs}ms</span>
          </div>
          <pre className="max-h-64 overflow-auto font-mono text-xs whitespace-pre-wrap">
            {result.timedOut
              ? 'Command timed out.'
              : [result.stdout, result.stderr].filter(Boolean).join('\n') || '(no output)'}
          </pre>
        </div>
      ) : null}

      <VpsFilesDialog open={filesOpen} onOpenChange={setFilesOpen} vps={vps} />
    </div>
  )
}

export function VpsPage() {
  const [addOpen, setAddOpen] = useState(false)
  const { data: vpsList, isLoading, refetch, dataUpdatedAt } = useQuery({
    queryKey: ['vps-list'],
    queryFn: listVps,
    refetchInterval: 5000,
  })

  return (
    <div className="h-full w-full overflow-y-auto pb-[calc(env(safe-area-inset-bottom)+72px)] sm:pb-6">
    <div className="ocm-route-enter mx-auto w-full max-w-4xl space-y-4 p-4">
      <div className="flex items-center justify-between">
        <div>
          <h1 className="text-xl font-semibold">VPS</h1>
          <p className="text-sm text-muted-foreground">
            Your machines for hosting sites, apps and services. Attach any VPS with one command - works even without a public IP.
          </p>
        </div>
        <div className="flex items-center gap-2">
          <Button variant="ghost" size="icon" onClick={() => void refetch()} title="Refresh">
            <RefreshCw className="h-4 w-4" />
          </Button>
          <Button onClick={() => setAddOpen(true)}>
            <Plus className="mr-1 h-4 w-4" /> Add VPS
          </Button>
        </div>
      </div>

      {isLoading ? (
        <div className="flex items-center gap-2 py-10 text-sm text-muted-foreground">
          <Loader2 className="h-4 w-4 animate-spin" /> Loading VPS machines...
        </div>
      ) : null}

      {vpsList && vpsList.length === 0 ? (
        <div className="rounded-xl border border-dashed p-10 text-center">
          <Server className="mx-auto h-8 w-8 text-muted-foreground" />
          <div className="mt-2 font-medium">No VPS attached yet</div>
          <div className="mt-1 text-sm text-muted-foreground">
            Click Add VPS, then run the one-line command on any machine - even one behind NAT with no public IP.
          </div>
        </div>
      ) : null}

      <div className="space-y-3">
        {vpsList?.map((n) => <VpsCard key={n.id} vps={n} />)}
      </div>

      <div className="pt-2 text-right text-[10px] text-muted-foreground/60">
        updated {dataUpdatedAt ? new Date(dataUpdatedAt).toLocaleTimeString() : '-'}
      </div>

      <AddVpsDialog open={addOpen} onOpenChange={setAddOpen} />
    </div>
    </div>
  )
}
