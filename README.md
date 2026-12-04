# AshCode

**AshCode** is a high-performance, self-hosted AI coding workspace and multi-VPS manager built with a **Rust (`axum` + `tokio` + `sqlx`)** backend and a **React + TypeScript + Tailwind CSS** Liquid Glass UI, packaged into a single static binary.

## Features

- **Single Static Binary:** Embeds the built React frontend directly into the Rust binary via `rust-embed` with zero runtime Node/Bun dependency.
- **OpenCode Supervisor & Streaming Proxy:** Supervises `opencode serve`, proxies HTTP/WebSocket traffic, and aggregates V2 SSE streams for real-time token streaming.
- **Liquid Glass Noir UI:** Frosted glass panels, customizable accent themes, custom background pictures (`.png`/`.jpg`/`.webp`), smooth streaming animations, and Antigravity-style collapsible reasoning previews.
- **Live Telemetry & Alerts:** Real-time context window usage bar, token/sec (TPS) speed meter, session cost tracking, synthesized completion chime, and native browser notifications.
- **Multi-VPS Mesh Hub:** Attach any Linux VPS or container (with or without `systemd`/`systemctl`) using a one-line enroll command — works behind NAT without a public IP, with live metrics, quick commands, file browser, and interactive PTY terminal.
- **Git, Files & Schedules:** Multi-repo management, worktrees, diff viewer, file browser/editor, interactive PTY terminals, scheduled agent jobs, and BetterAuth-compatible SQLite authentication.

## Architecture

- **`crates/server`**: Rust backend (`axum`, `tokio`, `sqlx` SQLite, `reqwest`, `portable-pty`, `tower-http`, `rust-embed`)
- **`frontend/`**: React 19 + TypeScript + Vite + Tailwind CSS
- **`shared/`**: Shared TypeScript types and schemas

## Quick Start

### Prerequisites
- Rust toolchain (`rustc` / `cargo`)
- Node.js + `pnpm`
- `opencode` CLI installed on the host

### Build & Run

```bash
# 1. Install JS dependencies & build the frontend
pnpm install
pnpm --filter frontend build

# 2. Build the single release binary (embeds frontend/dist)
cargo build --release

# 3. Run
./target/release/opencode-manager
```

### Environment Variables

Configure via `.env` or environment variables:
- `HOST` (default `0.0.0.0`)
- `PORT` (default `3001`)
- `DATABASE_PATH` (path to SQLite database)
- `WORKSPACE_PATH` (root directory for repositories and assistant workspace)

## License

MIT License — see [LICENSE](LICENSE).
