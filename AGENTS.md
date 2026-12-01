# OpenCode Manager (Rust Rewrite) — Agent Handoff & Guidelines

This repository is a complete, high-performance Rust + redesigned React rewrite of `opencode-manager` (originally Bun + Hono + React at `/root/opencode-manager` on the VPS).

## Environment & Workflow
- **Local Workspace:** `/home/ashqryl/Projects/opencodemanager` (authoring & git)
- **VPS Host Alias:** `opencode-vps` (`52.65.144.178`, user `root`, configured in `~/.ssh/config`)
- **VPS Rust Build & Staging Dir:** `/root/opencode-manager-rs` (all `cargo build` and `pnpm build` commands run on the VPS because the local laptop has limited resources)
- **Live Legacy Service (DO NOT BREAK):** `/root/opencode-manager` running via `opencode-manager.service` on port `3001`, managing `opencode v2.1.2` on `127.0.0.1:5551`.
- **Full VPS Backup:** `/root/backups/opencode-manager-20261201-174107/` (includes `data/opencode.db`, `.env`, `systemd/`, `mesh-agent/`, and `opencode-manager-src.tar.gz`).

## Architecture
- **Backend (`crates/server`):** Rust (`axum`, `tokio`, `sqlx` with SQLite, `reqwest` for AI/OpenCode HTTP+SSE+WS proxy, `portable-pty` for interactive terminals, `tower-http` for compression/CORS/security headers, `rust-embed` to serve the built frontend in a single static binary).
- **Database Compatibility:** Uses the existing SQLite schema from `opencode.db` (`user`, `session`, `account`, `repos`, `repo_settings`, `user_preferences`, `schedule_jobs`, `schedule_runs`, `session_pins`, `session_goals`, `session_permission_modes`, `multi_runs`, `multi_run_entries`, `multi_run_fusions`, `change_walkthroughs`, `mesh_nodes`, `mesh_audit`, `app_secrets`, `trusted_ssh_hosts`, `push_subscriptions`).
- **Frontend (`frontend/`):** React + TypeScript + Vite + Tailwind CSS, redesigned following `design-taste-frontend` principles (cohesive design tokens, crisp typography, equal edges, zero clutter, real-time SSE/WS updates, dark/light theme).

## Build & Sync Commands
- Sync local workspace to VPS:
  `rsync -avz --exclude target --exclude node_modules --exclude .git /home/ashqryl/Projects/opencodemanager/ opencode-vps:/root/opencode-manager-rs/`
- Build on VPS:
  `ssh opencode-vps 'source ~/.cargo/env && cd /root/opencode-manager-rs && cargo build --release'`
- Check progress & remaining tasks: read `PROGRESS.md`.
