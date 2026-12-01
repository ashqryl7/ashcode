# Rewrite Progress & Handoff Checklist

## Completed
- [x] **VPS Backup:** Full consistent backup at `/root/backups/opencode-manager-20261201-174107/` on `opencode-vps` (SQLite online backup, `.env`, `systemd/`, `mesh-agent/`, `opencode-manager-src.tar.gz`).
- [x] **VPS Toolchain:** Installed Rust `1.100.1` (`rustc` + `cargo`) on `opencode-vps`.
- [x] **Full-Parity Rust Backend (`crates/server`):**
  - [x] `src/config.rs`, `src/crypto.rs` (AES-256-GCM + scrypt secret decryption), `src/db.rs` (full `opencode.db` schema parity)
  - [x] `src/auth.rs`: BetterAuth-compatible `opencode.session_token` cookies, `scrypt` password verification, `sign-in/email`, `sign-up/email`, `sign-out`, `get-session`, `change-password`, `passkey` list/delete, `/api/auth-info/config`, `/api/auth-info/me`, rate limiting
  - [x] `src/opencode.rs`: OpenCode Supervisor, streaming HTTP+WebSocket proxy (`/api/opencode/*`, `/api/opencode-proxy/*`), and V2 SSE Aggregator (`/api/sse/stream`, `/subscribe`, `/unsubscribe`, `/visibility`, `/status`)
  - [x] `src/routes/repos.rs`: Full repos CRUD, discover, order, siblings, workspaces/worktrees, git status/batch/diff/log/commit/branches/stash/integrate/reset, ZIP download, project config, assistant mode
  - [x] `src/routes/files.rs`: File tree/content/chunked/raw/download/upload/patch/rename/delete, ignored paths, ZIP download, filesystem browse, SSH host-key endpoints
  - [x] `src/routes/terminal.rs`: `portable-pty` terminal REST + WebSocket (`\x00{"cursor":N}` framing, scrollback replay, `1000`/`4404` close codes)
  - [x] `src/routes/settings.rs`: Preferences, `opencode.json`/`opencode.jsonc` JSONC bundle, `AGENTS.md`, directory files (`agents`/`commands`), skills, providers, OAuth, MCP OAuth, server auth, manager token
  - [x] `src/routes/workflows.rs`: Global & repo schedules, prompt templates, session pins, session permission modes, session goals, multi-runs, change walkthroughs, notifications, log ring buffer, preview, TTS/STT
  - [x] `src/routes/mesh.rs`: Mesh hub (`/api/nodes/*` + `/agent/*` WebSocket relay)
  - [x] `src/frontend.rs`: Embeds full `frontend/dist` via `rust-embed`
- [x] **Real `opencode-manager` Web GUI + `design-taste-frontend` Polish (`frontend/` & `shared/`):**
  - [x] Imported full `frontend/` and `shared/` from `/root/opencode-manager`
  - [x] Fixed missing `--color-ring` and `--color-popover-foreground` tokens in `index.css`
  - [x] Added GPU-composited Radix overlay `animate-in`/`animate-out` keyframes, `.ocm-panel-enter`, `.ocm-card-enter`, and `prefers-reduced-motion` support
  - [x] Fixed `useAutoScroll.ts` listener thrashing during token streaming and memoized `TextPart.tsx`
  - [x] Fixed `VpsTerminal.tsx` `/nodes/:nodeId/terminal` route param bug, `DesktopSidebar.tsx` top alignment & active state, `RepoCard.tsx` padding & lift, `button.tsx` / `back-button.tsx` / `icon-toggle-button.tsx` crisp transitions, and `Login.tsx` entrance
- [x] **VPS Build & Live Tunnel Preview:**
  - [x] Compiled `frontend/dist` and `/root/opencode-manager-rs/target/release/opencode-manager`
  - [x] Running on `127.0.0.1:3456` with `cloudflared` tunnel (`https://beverages-portion-brussels-priced.trycloudflare.com`), `~45.6 MB` RSS

## Next
- [ ] Cut over `opencode-manager.service` on port `3001` to the Rust binary once user verifies the preview.
