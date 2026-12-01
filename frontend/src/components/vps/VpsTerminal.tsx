import { useEffect, useRef, useState } from 'react'
import { useParams } from 'react-router-dom'
import { ArrowLeft } from 'lucide-react'
import { Link } from 'react-router-dom'
import { Terminal } from '@xterm/xterm'
import { FitAddon } from '@xterm/addon-fit'
import '@xterm/xterm/css/xterm.css'
import { toWebSocketUrl } from '@/lib/websocket-url'
import { Button } from '@/components/ui/button'

type TerminalSocketStatus = 'connecting' | 'open' | 'closed'

function b64ToBytes(b64: string): Uint8Array {
  const bin = atob(b64)
  const out = new Uint8Array(bin.length)
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i)
  return out
}

function bytesToB64(bytes: Uint8Array): string {
  let bin = ''
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i])
  return btoa(bin)
}

export function VpsTerminal() {
  const { vpsId = '', nodeId = '' } = useParams()
  const targetNodeId = vpsId || nodeId
  const containerRef = useRef<HTMLDivElement>(null)
  const termRef = useRef<Terminal | null>(null)
  const ptyIdRef = useRef<string>('')
  const [status, setStatus] = useState<TerminalSocketStatus>('connecting')

  useEffect(() => {
    if (!containerRef.current || !targetNodeId) return
    const term = new Terminal({
      cursorBlink: true,
      fontSize: 13,
      fontFamily: 'Menlo, Monaco, "DejaVu Sans Mono", monospace',
      theme: {
        background: '#0d1117',
        foreground: '#e6edf3',
      },
    })
    const fit = new FitAddon()
    term.loadAddon(fit)
    term.open(containerRef.current)
    try {
      fit.fit()
    } catch {
      /* container not measured yet */
    }
    termRef.current = term
    term.writeln('Connecting to VPS...')

    let disposed = false
    let ws: WebSocket | null = null

    const sendResize = () => {
      if (ws && ws.readyState === WebSocket.OPEN && ptyIdRef.current) {
        ws.send(JSON.stringify({ t: 'pty_resize', ptyId: ptyIdRef.current, cols: term.cols, rows: term.rows }))
      }
    }

    const connect = () => {
      if (disposed) return
      const cols = term.cols
      const rows = term.rows
      ws = new WebSocket(
        toWebSocketUrl(
          `/api/nodes/${encodeURIComponent(targetNodeId)}/terminal?cols=${cols}&rows=${rows}`,
        ),
      )

      ws.onopen = () => {
        if (disposed) return
        setStatus('open')
        term.reset()
        term.writeln('Waiting for shell...')
      }

      ws.onmessage = (event) => {
        if (disposed) return
        try {
          const frame = JSON.parse(event.data as string) as { t: string; d?: string; ptyId?: string }
          if (frame.t === 'pty_started' && frame.ptyId) {
            ptyIdRef.current = frame.ptyId
            sendResize()
          } else if (frame.t === 'pty_out' && frame.d) {
            term.write(b64ToBytes(frame.d))
          } else if (frame.t === 'pty_exit') {
            term.writeln('\r\n[session ended]')
            setStatus('closed')
          }
        } catch {
          /* ignore malformed frames */
        }
      }

      ws.onclose = () => {
        if (disposed) return
        setStatus('closed')
        term.writeln('\r\n[disconnected]')
      }
    }

    connect()

    // t61 fix A: refit whenever the container itself resizes (sidebar, panel, zoom),
    // not just on window resize.
    const ro = new ResizeObserver(() => {
      try {
        fit.fit()
      } catch {
        /* noop */
      }
      sendResize()
    })
    ro.observe(containerRef.current)

    const onData = term.onData((data) => {
      if (ws && ws.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify({ t: 'pty_in', ptyId: ptyIdRef.current, d: bytesToB64(new TextEncoder().encode(data)) }))
      }
    })

    const onResize = () => {
      try {
        fit.fit()
      } catch {
        /* noop */
      }
      sendResize()
    }
    window.addEventListener('resize', onResize)

    return () => {
      disposed = true
      ro.disconnect()
      onData.dispose()
      window.removeEventListener('resize', onResize)
      ws?.close()
      term.dispose()
    }
  }, [targetNodeId])

  return (
    <div className="flex h-screen flex-col">
      <div className="flex items-center gap-2 border-b px-3 py-2">
        <Button asChild variant="ghost" size="sm">
          <Link to="/vps">
            <ArrowLeft className="mr-1 h-4 w-4" /> VPS
          </Link>
        </Button>
        <span className="font-mono text-xs text-muted-foreground">{targetNodeId}</span>
        <span className="ml-auto text-xs text-muted-foreground" role="status" aria-atomic="true">
          {status}
        </span>
      </div>
      <div ref={containerRef} className="min-h-0 flex-1 p-1" style={{ background: '#0d1117' }} />
    </div>
  )
}
