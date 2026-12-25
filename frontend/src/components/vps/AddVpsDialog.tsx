import { useEffect, useRef, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, Copy, Loader2, Server, Terminal as TerminalIcon } from 'lucide-react'
import { Link } from 'react-router-dom'
import { createEnrollCode, listVps, type EnrollCodeResponse } from '@/api/vps'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'

interface AddVpsDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
}

function CopyButton({ text, label }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <Button
      type="button"
      variant="outline"
      size="sm"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text)
          setCopied(true)
          setTimeout(() => setCopied(false), 1500)
        } catch {
          /* clipboard unavailable */
        }
      }}
    >
      {copied ? <Check className="h-4 w-4" /> : <Copy className="h-4 w-4" />}
      {label ? <span className="ml-1">{copied ? 'Copied' : label}</span> : null}
    </Button>
  )
}

function shellSingleQuote(value: string): string {
  return `'${value.replace(/'/g, `'\\''`)}'`
}

function withName(command: string, name: string): string {
  const trimmed = name.trim()
  if (!trimmed) return command
  return `${command} --name ${shellSingleQuote(trimmed)}`
}

export function AddVpsDialog({ open, onOpenChange }: AddVpsDialogProps) {
  const queryClient = useQueryClient()
  const [enroll, setEnroll] = useState<EnrollCodeResponse | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [vpsName, setVpsName] = useState('')
  const createdAtRef = useRef<number>(Date.now())
  const [connectedVps, setConnectedVps] = useState<{ name: string; id: string } | null>(null)

  useEffect(() => {
    if (!open) {
      setEnroll(null)
      setError(null)
      setVpsName('')
      setConnectedVps(null)
      createdAtRef.current = Date.now()
      return
    }
    let cancelled = false
    createEnrollCode()
      .then((res) => {
        if (!cancelled) {
          // enroll codes expire in 15 minutes; sync to server clock to avoid skew
          createdAtRef.current = res.expiresAt - 15 * 60 * 1000
          setEnroll(res)
        }
      })
      .catch(() => {
        if (!cancelled) setError('Could not create an enrollment code. Is the server reachable?')
      })
    return () => {
      cancelled = true
    }
  }, [open])

  // poll while the dialog is open so we can flip to "connected"
  const { data: vpsList } = useQuery({
    queryKey: ['vps-list-poll'],
    queryFn: listVps,
    enabled: open && enroll !== null && connectedVps === null,
    refetchInterval: 2500,
  })

  useEffect(() => {
    if (!open || !vpsList || connectedVps) return
    const fresh = vpsList.find((n) => n.createdAt >= createdAtRef.current && n.status === 'online')
    if (fresh) {
      setConnectedVps({ name: fresh.name || fresh.hostname, id: fresh.id })
      void queryClient.invalidateQueries({ queryKey: ['vps-list'] })
    }
  }, [vpsList, open, connectedVps, queryClient])

  const finalCommand = enroll ? withName(enroll.command, vpsName) : ''

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>Add a VPS</DialogTitle>
          <DialogDescription>
            Run this one command as root on the machine you want to attach. It works even when the VPS has
            no public IP - the agent dials out to the manager.
          </DialogDescription>
        </DialogHeader>

        {error ? <div className="text-sm text-red-500">{error}</div> : null}

        {!enroll && !error ? (
          <div className="flex items-center gap-2 py-6 text-sm text-muted-foreground">
            <Loader2 className="h-4 w-4 animate-spin" /> Generating enrollment code...
          </div>
        ) : null}

        {enroll && !connectedVps ? (
          <div className="space-y-4">
            <div className="space-y-1.5">
              <label htmlFor="vps-name" className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
                Name <span className="font-normal normal-case">(optional)</span>
              </label>
              <Input
                id="vps-name"
                placeholder="e.g. web-1, blog-server, backup-box"
                value={vpsName}
                maxLength={64}
                onChange={(e) => setVpsName(e.target.value)}
                className="h-9"
              />
              <p className="text-xs text-muted-foreground">Shown in the list. If empty, the machine&apos;s hostname is used.</p>
            </div>

            <div className="flex items-center justify-between rounded-lg border bg-muted/40 px-4 py-3">
              <div>
                <div className="text-xs uppercase tracking-wide text-muted-foreground">Enrollment code</div>
                <div className="font-mono text-2xl font-bold tracking-widest">{enroll.code}</div>
                <div className="text-xs text-muted-foreground">Single use, expires in 15 minutes</div>
              </div>
              <CopyButton text={enroll.code} />
            </div>

            <div className="space-y-2">
              <div className="text-xs uppercase tracking-wide text-muted-foreground">Install command</div>
              <div className="rounded-lg border bg-muted/40 p-3">
                <code className="block break-all font-mono text-xs">{finalCommand}</code>
              </div>
              <CopyButton text={finalCommand} label="Copy command" />
            </div>

            <div className="flex items-center gap-2 py-2 text-sm text-muted-foreground" role="status" aria-atomic="true">
              <Loader2 className="h-4 w-4 animate-spin" /> Waiting for the machine to dial in...
            </div>
          </div>
        ) : null}

        {connectedVps ? (
          <div className="space-y-4 py-2">
            <div className="flex items-center gap-3 rounded-lg border border-green-500/40 bg-green-500/10 px-4 py-3">
              <Server className="h-5 w-5 text-green-600" />
              <div>
                <div className="font-medium text-green-700 dark:text-green-400">{connectedVps.name} is online</div>
                <div className="text-xs text-muted-foreground">Attached and connected to the manager</div>
              </div>
            </div>
            <div className="flex justify-end gap-2">
              <Button asChild variant="outline">
                <Link to={`/vps/${connectedVps.id}/terminal`}>
                  <TerminalIcon className="mr-1 h-4 w-4" /> Open terminal
                </Link>
              </Button>
              <Button onClick={() => onOpenChange(false)}>Done</Button>
            </div>
          </div>
        ) : null}
      </DialogContent>
    </Dialog>
  )
}
