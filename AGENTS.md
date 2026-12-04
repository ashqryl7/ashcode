# OpenCode Manager (Rust Rewrite) — Agent Handoff & Guidelines

This repository is a complete, high-performance Rust + redesigned React rewrite of `opencode-manager` (originally Bun + Hono + React at `/root/opencode-manager` on the VPS).

## Environment & Workflow
- **Backend (`crates/server`):** Rust (`axum`, `tokio`, `sqlx` with SQLite, `reqwest` for AI/OpenCode HTTP+SSE+WS proxy, `portable-pty` for interactive terminals, `tower-http` for compression/CORS/security headers, `rust-embed` to serve the built frontend in a single static binary).
- **Build:** `pnpm --filter frontend build && cargo build --release`

## Architecture
- **Backend (`crates/server`):** Rust (`axum`, `tokio`, `sqlx` with SQLite, `reqwest` for AI/OpenCode HTTP+SSE+WS proxy, `portable-pty` for interactive terminals, `tower-http` for compression/CORS/security headers, `rust-embed` to serve the built frontend in a single static binary).
- **Database Compatibility:** Uses the existing SQLite schema from `opencode.db` (`user`, `session`, `account`, `repos`, `repo_settings`, `user_preferences`, `schedule_jobs`, `schedule_runs`, `session_pins`, `session_goals`, `session_permission_modes`, `multi_runs`, `multi_run_entries`, `multi_run_fusions`, `change_walkthroughs`, `mesh_nodes`, `mesh_audit`, `app_secrets`, `trusted_ssh_hosts`, `push_subscriptions`).
- **Frontend (`frontend/`):** React + TypeScript + Vite + Tailwind CSS, redesigned following `design-taste-frontend` principles (cohesive design tokens, crisp typography, equal edges, zero clutter, real-time SSE/WS updates, dark/light theme).

## Build & Verify
- Build frontend: `pnpm --filter frontend build`
- Build release binary: `cargo build --release`
- Check progress & remaining tasks: read `PROGRESS.md`.
