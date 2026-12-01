# Rewrite Progress & Handoff Checklist

## Completed
- [x] **VPS Backup:** Full consistent backup at `/root/backups/opencode-manager-20261201-174107/` on `opencode-vps` (SQLite online backup, `.env`, `systemd/`, `mesh-agent/`, `opencode-manager-src.tar.gz`).
- [x] **VPS Toolchain:** Installed Rust `1.100.1` (`rustc` + `cargo`) on `opencode-vps`.
- [x] **Rust Backend (`crates/server`):**
  - [x] Config & `.env` loader + `tracing` structured logging (`src/config.rs`)
  - [x] SQLite pool (`sqlx`) compatible with existing `opencode.db` (`src/db.rs`)
  - [x] BetterAuth-compatible session/cookie/scrypt password auth + rate limiting (`src/auth.rs`)
  - [x] Health & version endpoints (`src/routes/health.rs`)
  - [x] OpenCode Supervisor + zero-copy streaming HTTP/SSE reverse proxy + SSE broadcast aggregator (`src/opencode.rs`)
  - [x] Repos, Git status/diff/log/commit/push, branch switch/create, discover (`src/routes/repos.rs`)
  - [x] File tree, read/write/delete, mkdir, filesystem browse with path traversal guard (`src/routes/files.rs`)
  - [x] Interactive PTY Terminal over WebSocket using `portable-pty` (`src/routes/terminal.rs`)
  - [x] Settings, `opencode.json`, `AGENTS.md`, providers snapshot, prompt templates, session pins, permission modes, schedules (`src/routes/settings.rs`)
  - [x] Embedded static frontend via `rust-embed` (`src/frontend.rs`)
- [x] **Redesigned Frontend (`frontend/`):**
  - [x] Vite + React 19 + Tailwind CSS v4 + Lucide + TanStack Query + xterm.js
  - [x] Obsidian dark design system (`#0a0b0e` canvas, `#111318` panels, `#232732` hairline borders, Inter + JetBrains Mono)
  - [x] Views: `LoginView`, `ReposView`, `WorkspaceView` (File tree + Git + AI Session SSE chat + Code Editor + PTY Terminal), `SchedulesView`, `SettingsView`
- [x] **VPS Build & Side-by-Side Verification:**
  - [x] Built `frontend/dist` and `/root/opencode-manager-rs/target/release/opencode-manager` (`9.1 MB` single binary)
  - [x] Verified on staging port `3002` against `staging.db` + live `opencode v2.1.2` (`:5551`): `HTTP 200` on `/api/health`, `/api/auth-info/config`, `/`, using `~10.4 MB` RSS.

## Next / Optional Cutover & Extensions
- [ ] **Live Cutover (when user confirms):**
  - Run `opencode-manager` Rust binary on port `3001` (with `OPENCODE_MANAGE_PROCESS=true` or supervising `opencode` on `:5551`) via `opencode-manager.service`, keeping `/root/opencode-manager` backed up for instant rollback.
- [ ] **Optional Legacy Feature Parity (if used):**
  - [ ] Background schedule runner loop (`schedule_jobs` execution)
  - [ ] Mesh hub (`/agent`, `/api/nodes`)
  - [ ] Multi-runs, session goals loop, change walkthroughs, TTS/STT, OAuth social providers, preview gateway
