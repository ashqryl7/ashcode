# Rewrite Progress & Handoff Checklist

## Completed
- [x] **VPS Backup:** Created full consistent backup at `/root/backups/opencode-manager-20261201-174107/` on `opencode-vps`.
- [x] **VPS Toolchain:** Installed Rust `1.100.1` (`rustc` + `cargo`) on `opencode-vps`.
- [x] **Audit:** Mapped `opencode-manager` routes, `opencode v2.1.2` upstream (`127.0.0.1:5551`), `.env` keys, `systemd` services (`opencode-manager.service` on `:3001`, `mesh-agent.service`), and full SQLite schema.

## In Progress
- [ ] **Rust Backend (`crates/server`):**
  - [ ] Config & `.env` loader + `tracing` structured logging
  - [ ] SQLite pool (`sqlx`) + BetterAuth-compatible session/cookie/password auth
  - [ ] Health & system info endpoints
  - [ ] OpenCode Supervisor & HTTP/SSE/WebSocket reverse proxy (`/api/opencode/*`, `/api/opencode-proxy/*`, `/api/sse`)
  - [ ] Repos, Git operations, Worktrees, File browser, Filesystem routes
  - [ ] Interactive PTY Terminal WebSocket (`/api/repos/:id/terminals...`)
  - [ ] Settings, Providers, OAuth, Prompt Templates, Session Pins/Goals/Permission Modes
  - [ ] Schedules runner, Multi-runs, Change walkthroughs, Notifications, Logs, Mesh hub
- [ ] **Redesigned Frontend (`frontend/`):**
  - [ ] Vite + React + Tailwind + Lucide icons + TanStack Query
  - [ ] Design system tokens, typography, layout shell (Sidebar + Topbar + Command Palette)
  - [ ] Login / Setup, Workspace / Repos, Session Chat & Diffs, Terminal, Settings & Providers, Schedules
- [ ] **Verification & Side-by-Side Staging:**
  - [ ] Compile release binary on `opencode-vps` (`/root/opencode-manager-rs`)
  - [ ] Run staging instance on port `3002` against a copy of `opencode.db`
  - [ ] Verify auth, `opencode` proxy/SSE streaming, repos, terminals, and UI
  - [ ] Cut over `opencode-manager.service` when approved
