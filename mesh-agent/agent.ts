#!/usr/bin/env bun
/**
 * VPS Agent - dials OUT to opencode-manager and serves exec/pty/fs frames.
 * Works behind NAT: no inbound ports needed.
 * Compiled to a standalone binary with: bun build --compile --target=bun-linux-x64 agent.ts
 */
import { exec } from 'node:child_process'
import { spawn } from 'node:child_process'
import os from 'node:os'
import fs from 'node:fs'
import fsp from 'node:fs/promises'
import path from 'node:path'

const VERSION = '0.2.0'
const STAT_INTERVAL_MS = 20_000
const MAX_OUTPUT = 200 * 1024 // per stream, base64-truncated
const CHUNK = 192 * 1024
const DOWNLOAD_CAP = 128 * 1024 * 1024

interface AgentConfig {
  server: string
  code?: string
  nodeId?: string
  token?: string
  name?: string
}

function loadConfig(configPath: string): AgentConfig {
  const raw = JSON.parse(fs.readFileSync(configPath, 'utf8')) as AgentConfig
  if (!raw.server) throw new Error('config missing server')
  return raw
}

function saveConfig(configPath: string, cfg: AgentConfig): void {
  fs.writeFileSync(configPath, JSON.stringify(cfg, null, 2), { mode: 0o600 })
}

function b64(data: string | Buffer): string {
  return Buffer.from(data).toString('base64')
}

function clip(b64str: string): string {
  // keep frames bounded: 4 base64 chars per 3 bytes
  return b64str.length > Math.ceil((MAX_OUTPUT * 4) / 3) ? b64str.slice(0, Math.ceil((MAX_OUTPUT * 4) / 3)) : b64str
}

/** Guard for fs paths coming from the manager: must be absolute, no tricks. */
function safePath(p: string): string | null {
  if (typeof p !== 'string') return null
  if (!p.startsWith('/') || p.includes('\0') || p.includes('\r') || p.includes('\n')) return null
  return path.normalize(p)
}

interface UploadState {
  ready: Promise<void>
  handle: fsp.FileHandle | null
  written: number
  size: number
}

class MeshAgent {
  private ws: WebSocket | null = null
  private ptys = new Map<string, ReturnType<typeof spawn>>()
  private uploads = new Map<string, UploadState>()
  private backoff = 1000
  private statTimer: ReturnType<typeof setInterval> | null = null
  private disposed = false

  constructor(private readonly configPath: string, private cfg: AgentConfig) {}

  private wsUrl(): string {
    return this.cfg.server.replace(/^http/, 'ws').replace(/\/$/, '') + '/agent/ws'
  }

  start(): void {
    console.log(`vps-agent ${VERSION} dialing ${this.wsUrl()}`)
    this.connect()
  }

  private connect(): void {
    if (this.disposed) return
    let ws: WebSocket
    try {
      ws = new WebSocket(this.wsUrl())
    } catch (err) {
      console.error('connect failed:', err)
      this.scheduleReconnect()
      return
    }
    this.ws = ws

    ws.onopen = () => {
      console.log('ws open, sending hello')
      if (this.cfg.token && this.cfg.nodeId) {
        ws.send(JSON.stringify({
          t: 'hello',
          nodeId: this.cfg.nodeId,
          token: this.cfg.token,
          info: this.info(),
        }))
      } else if (this.cfg.code) {
        ws.send(JSON.stringify({ t: 'hello', code: this.cfg.code, info: this.info() }))
      } else {
        console.error('config has neither token nor code')
        process.exit(1)
      }
    }

    ws.onmessage = (event) => {
      let frame: Record<string, unknown>
      try {
        const data = typeof event.data === 'string' ? event.data : event.data.toString()
        frame = JSON.parse(data) as Record<string, unknown>
      } catch {
        return
      }
      void this.handleFrame(frame)
    }

    ws.onclose = (event) => {
      console.log(`ws closed code=${event.code} reason=${event.reason || '-'}`)
      this.ws = null
      this.stopStats()
      this.cleanupTransfers()
      if (event.code === 4401 || event.code === 4403) {
        console.error('authentication failed or revoked - not reconnecting')
        this.disposed = true
        return
      }
      this.scheduleReconnect()
    }

    ws.onerror = () => {
      try {
        ws.close()
      } catch {
        /* noop */
      }
    }
  }

  private cleanupTransfers(): void {
    for (const [id, up] of this.uploads) {
      try {
        up.handle?.close()
      } catch {
        /* noop */
      }
      this.uploads.delete(id)
    }
  }

  private scheduleReconnect(): void {
    if (this.disposed) return
    const delay = this.backoff
    this.backoff = Math.min(this.backoff * 2, 30_000)
    console.log(`reconnecting in ${delay}ms`)
    setTimeout(() => this.connect(), delay)
  }

  private info(): Record<string, string> {
    const out: Record<string, string> = {
      hostname: os.hostname(),
      platform: os.platform(),
      arch: os.arch(),
      version: VERSION,
    }
    if (this.cfg.name && this.cfg.name.trim()) out.name = this.cfg.name.trim().slice(0, 64)
    return out
  }

  private send(frame: Record<string, unknown>): void {
    try {
      this.ws?.send(JSON.stringify(frame))
    } catch {
      /* socket gone; reconnect handles it */
    }
  }

  private async handleFrame(frame: Record<string, unknown>): Promise<void> {
    const t = frame.t
    if (t === 'enroll_ok') {
      this.cfg.nodeId = String(frame.nodeId)
      this.cfg.token = String(frame.token)
      this.cfg.code = undefined
      try {
        saveConfig(this.configPath, this.cfg)
        console.log(`enrolled as ${this.cfg.nodeId}; token saved`)
      } catch (err) {
        console.error('failed to persist token:', err)
      }
      this.startStats()
      return
    }
    if (t === 'ok') {
      console.log(`authenticated as ${this.cfg.nodeId}`)
      this.backoff = 1000
      this.startStats()
      return
    }
    if (t === 'exec') {
      await this.handleExec(frame)
      return
    }
    if (t === 'fs_list') {
      await this.handleFsList(frame)
      return
    }
    if (t === 'fs_mkdir') {
      await this.handleFsMkdir(frame)
      return
    }
    if (t === 'fs_delete') {
      await this.handleFsDelete(frame)
      return
    }
    if (t === 'upload_begin') {
      this.handleUploadBegin(frame)
      return
    }
    if (t === 'upload_chunk') {
      await this.handleUploadChunk(frame)
      return
    }
    if (t === 'upload_end') {
      await this.handleUploadEnd(frame)
      return
    }
    if (t === 'download_begin') {
      await this.handleDownload(frame)
      return
    }
    if (t === 'download_abort') {
      // nothing to clean per-call; reader loop checks socket liveness
      return
    }
    if (t === 'pty_open') {
      this.handlePtyOpen(frame)
      return
    }
    if (t === 'pty_in') {
      const child = this.ptys.get(String(frame.ptyId))
      if (child?.stdin) {
        child.stdin.write(Buffer.from(String(frame.d ?? ''), 'base64'))
      }
      return
    }
    if (t === 'pty_resize') {
      const child = this.ptys.get(String(frame.ptyId))
      if (child?.stdin) {
        const cols = Number(frame.cols) || 110
        const rows = Number(frame.rows) || 30
        child.stdin.write(`stty rows ${rows} cols ${cols}\n`)
      }
      return
    }
    if (t === 'pty_close') {
      const child = this.ptys.get(String(frame.ptyId))
      if (child) {
        try {
          child.kill('SIGHUP')
        } catch {
          /* noop */
        }
        this.ptys.delete(String(frame.ptyId))
      }
      return
    }
    if (t === 'tunnel_up') {
      // placeholder for the cloudflared preview path (future iteration)
      this.send({ t: 'tunnel_url', id: frame.id, url: null, note: 'tunnels not enabled in agent v0.2' })
      return
    }
  }

  private handleExec(frame: Record<string, unknown>): Promise<void> {
    const id = String(frame.id ?? '')
    const cmd = String(frame.cmd ?? '')
    const timeout = typeof frame.timeout === 'number' ? frame.timeout : 120_000
    return new Promise((resolve) => {
      const started = Date.now()
      exec(cmd, { timeout, maxBuffer: 8 * 1024 * 1024, shell: '/bin/bash' }, (err, stdout, stderr) => {
        const timedOut = Boolean(err && (err as NodeJS.ErrnoException).killed)
        this.send({
          t: 'exec_result',
          id,
          code: err && typeof (err as { code?: number }).code === 'number' ? (err as { code: number }).code : timedOut ? null : 0,
          stdout: clip(b64(String(stdout ?? ''))),
          stderr: clip(b64(String(stderr ?? (err && !timedOut ? String(err.message ?? '') : '')))),
          dur: Date.now() - started,
          timeout: timedOut,
        })
        resolve()
      })
    })
  }

  /* ---------- fs handlers ---------- */

  private async handleFsList(frame: Record<string, unknown>): Promise<void> {
    const id = String(frame.id ?? '')
    const dirPath = safePath(String(frame.path ?? ''))
    if (!id) return
    if (!dirPath) {
      this.send({ t: 'fs_error', id, error: 'invalid path' })
      return
    }
    try {
      const dirents = await fsp.readdir(dirPath, { withFileTypes: true })
      const entries: Array<{ name: string; dir: boolean; size: number; mtime: number }> = []
      for (const de of dirents.slice(0, 2000)) {
        let size = 0
        let mtime = 0
        let isDir = de.isDirectory()
        try {
          const st = await fsp.stat(path.join(dirPath, de.name))
          size = st.size
          mtime = Math.floor(st.mtimeMs)
          isDir = st.isDirectory()
        } catch {
          /* broken symlink etc - keep defaults */
        }
        entries.push({ name: de.name, dir: isDir, size, mtime })
      }
      entries.sort((a, b) => (a.dir === b.dir ? a.name.localeCompare(b.name) : a.dir ? -1 : 1))
      this.send({ t: 'fs_result', id, path: dirPath, entries })
    } catch (err) {
      this.send({ t: 'fs_error', id, error: err instanceof Error ? err.message : 'list failed' })
    }
  }

  private async handleFsMkdir(frame: Record<string, unknown>): Promise<void> {
    const id = String(frame.id ?? '')
    const dirPath = safePath(String(frame.path ?? ''))
    if (!id) return
    if (!dirPath || dirPath === '/') {
      this.send({ t: 'fs_error', id, error: 'invalid path' })
      return
    }
    try {
      await fsp.mkdir(dirPath, { recursive: true })
      this.send({ t: 'fs_ok', id, path: dirPath })
    } catch (err) {
      this.send({ t: 'fs_error', id, error: err instanceof Error ? err.message : 'mkdir failed' })
    }
  }

  private async handleFsDelete(frame: Record<string, unknown>): Promise<void> {
    const id = String(frame.id ?? '')
    const target = safePath(String(frame.path ?? ''))
    if (!id) return
    if (!target || target === '/') {
      this.send({ t: 'fs_error', id, error: 'invalid path' })
      return
    }
    try {
      await fsp.rm(target, { recursive: true, force: true })
      this.send({ t: 'fs_ok', id, path: target })
    } catch (err) {
      this.send({ t: 'fs_error', id, error: err instanceof Error ? err.message : 'delete failed' })
    }
  }

  /* ---------- upload handlers ---------- */

  private handleUploadBegin(frame: Record<string, unknown>): void {
    const id = String(frame.id ?? '')
    const filePath = safePath(String(frame.path ?? ''))
    const size = typeof frame.size === 'number' ? frame.size : 0
    if (!id) return
    if (!filePath) {
      this.send({ t: 'upload_error', id, error: 'invalid path' })
      return
    }
    // Register the state synchronously so chunks that arrive while the file is
    // still opening are awaited (up.ready) instead of dropped.
    let readyResolve!: () => void
    let readyReject!: (err: Error) => void
    const state: UploadState = {
      ready: new Promise((res, rej) => {
        readyResolve = res
        readyReject = rej
      }),
      handle: null,
      written: 0,
      size,
    }
    this.uploads.set(id, state)
    void (async () => {
      try {
        await fsp.mkdir(path.dirname(filePath), { recursive: true })
        state.handle = await fsp.open(filePath, 'w', 0o644)
        readyResolve()
      } catch (err) {
        this.uploads.delete(id)
        readyReject(err instanceof Error ? err : new Error('cannot open file'))
        this.send({ t: 'upload_error', id, error: err instanceof Error ? err.message : 'cannot open file' })
      }
    })()
  }

  private async handleUploadChunk(frame: Record<string, unknown>): Promise<void> {
    const id = String(frame.id ?? '')
    const up = this.uploads.get(id)
    if (!up) return
    try {
      await up.ready
      const buf = Buffer.from(String(frame.d ?? ''), 'base64')
      await up.handle!.write(buf)
      up.written += buf.length
    } catch (err) {
      this.uploads.delete(id)
      try {
        await up.handle?.close()
      } catch {
        /* noop */
      }
      this.send({ t: 'upload_error', id, error: err instanceof Error ? err.message : 'write failed' })
    }
  }

  private async handleUploadEnd(frame: Record<string, unknown>): Promise<void> {
    const id = String(frame.id ?? '')
    const up = this.uploads.get(id)
    if (!up) {
      this.send({ t: 'upload_error', id, error: 'unknown upload' })
      return
    }
    this.uploads.delete(id)
    try {
      await up.ready
      await up.handle!.sync()
      await up.handle!.close()
      this.send({ t: 'upload_done', id, size: up.written })
    } catch (err) {
      try {
        await up.handle?.close()
      } catch {
        /* noop */
      }
      this.send({ t: 'upload_error', id, error: err instanceof Error ? err.message : 'finalize failed' })
    }
  }

  /* ---------- download handler ---------- */

  private async handleDownload(frame: Record<string, unknown>): Promise<void> {
    const id = String(frame.id ?? '')
    const filePath = safePath(String(frame.path ?? ''))
    if (!id || !filePath) {
      if (id) this.send({ t: 'download_error', id, error: 'invalid path' })
      return
    }
    try {
      const st = await fsp.stat(filePath)
      if (st.isDirectory()) {
        this.send({ t: 'download_error', id, error: 'path is a directory' })
        return
      }
      if (st.size > DOWNLOAD_CAP) {
        this.send({ t: 'download_error', id, error: 'file too large (limit 128 MB)' })
        return
      }
      this.send({ t: 'download_meta', id, size: st.size })
      const handle = await fsp.open(filePath, 'r')
      try {
        let position = 0
        while (position < st.size) {
          const length = Math.min(CHUNK, st.size - position)
          const buf = Buffer.alloc(length)
          const { bytesRead } = await handle.read(buf, 0, length, position)
          if (bytesRead === 0) break
          this.send({ t: 'download_chunk', id, d: buf.subarray(0, bytesRead).toString('base64') })
          position += bytesRead
        }
        this.send({ t: 'download_end', id })
      } finally {
        await handle.close()
      }
    } catch (err) {
      this.send({ t: 'download_error', id, error: err instanceof Error ? err.message : 'download failed' })
    }
  }

  /* ---------- pty ---------- */

  private handlePtyOpen(frame: Record<string, unknown>): void {
    const ptyId = String(frame.ptyId ?? '')
    if (!ptyId || this.ptys.has(ptyId)) return
    const cols = Number(frame.cols) || 110
    const rows = Number(frame.rows) || 30
    const child = spawn('script', ['-qfc', 'exec bash -i', '/dev/null'], {
      env: {
        ...process.env,
        TERM: 'xterm-256color',
        LANG: 'C.UTF-8',
        COLUMNS: String(cols),
        LINES: String(rows),
      },
      stdio: ['pipe', 'pipe', 'pipe'],
    })
    this.ptys.set(ptyId, child)
    // best-effort size set inside the shell once it is up
    setTimeout(() => {
      try {
        child.stdin?.write(`stty rows ${rows} cols ${cols}\n`)
      } catch {
        /* noop */
      }
    }, 300)
    this.send({ t: 'pty_started', ptyId })
    child.stdout?.on('data', (chunk: Buffer) => {
      this.send({ t: 'pty_out', ptyId, d: clip(b64(chunk)) })
    })
    child.stderr?.on('data', (chunk: Buffer) => {
      this.send({ t: 'pty_out', ptyId, d: clip(b64(chunk)) })
    })
    child.on('exit', (code) => {
      this.ptys.delete(ptyId)
      this.send({ t: 'pty_exit', ptyId, code: code ?? 0 })
    })
    child.on('error', (err) => {
      this.send({ t: 'pty_out', ptyId, d: b64(`script spawn failed: ${err.message}\r\n`) })
      this.send({ t: 'pty_exit', ptyId, code: 127 })
    })
  }

  /* ---------- stats ---------- */

  private startStats(): void {
    if (this.statTimer) return
    const sendStat = () => {
      const base: Record<string, unknown> = {
        t: 'stat',
        load: os.loadavg()[0],
        memTotal: os.totalmem(),
        memFree: os.freemem(),
        uptime: os.uptime(),
        cores: os.cpus().length,
        ...this.info(),
      }
      this.send(base)
      // disk usage piggy-backed a moment later (cheap, keeps stat frame sync)
      exec('df -Pk / 2>/dev/null | tail -1', { timeout: 5000 }, (_err, stdout) => {
        const parts = String(stdout ?? '').trim().split(/\s+/)
        if (parts.length >= 4) {
          const total = Number(parts[1]) * 1024
          const free = Number(parts[3]) * 1024
          if (Number.isFinite(total) && Number.isFinite(free) && total > 0) {
            this.send({ t: 'stat', diskTotal: total, diskFree: free, load: os.loadavg()[0], memTotal: os.totalmem(), memFree: os.freemem(), uptime: os.uptime(), cores: os.cpus().length, ...this.info() })
          }
        }
      })
    }
    sendStat()
    this.statTimer = setInterval(sendStat, STAT_INTERVAL_MS)
  }

  private stopStats(): void {
    if (this.statTimer) {
      clearInterval(this.statTimer)
      this.statTimer = null
    }
  }
}

// ---- entry ----
const argv = process.argv.slice(2)
if (argv.includes('--version')) {
  console.log(VERSION)
  process.exit(0)
}
const configIdx = argv.indexOf('--config')
const configPath = configIdx >= 0 && argv[configIdx + 1] ? argv[configIdx + 1] : '/etc/mesh-agent/agent.json'
if (path.dirname(configPath) === '/etc/mesh-agent') {
  fs.mkdirSync(path.dirname(configPath), { recursive: true })
}
const cfg = loadConfig(configPath)
new MeshAgent(configPath, cfg).start()
