<div align="center">
  <img src="frontend/public/icons/ashcode-192.png" alt="AshCode Logo" width="96" height="96" />
  <h1>AshCode</h1>
  <p><strong>A fast, single-binary AI coding workspace &amp; multi-VPS manager powered by Rust and React.</strong></p>

  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="License: MIT" /></a>
    <img src="https://img.shields.io/badge/Backend-Rust%20(Axum%20%2B%20SQLite)-orange.svg" alt="Rust Backend" />
    <img src="https://img.shields.io/badge/Frontend-React%2019%20%2B%20Tailwind-61dafb.svg" alt="React Frontend" />
    <img src="https://img.shields.io/badge/Packaging-Single%20Static%20Binary-success.svg" alt="Single Binary" />
  </p>
</div>

---

**AshCode** is a high-performance, self-hosted web workspace for [OpenCode](https://opencode.ai) and remote Linux VPS management. Built from the ground up with a native **Rust (`axum` + `tokio` + `sqlx`)** backend that embeds the entire **React + TypeScript** frontend into a single static binary, AshCode delivers low memory usage, real-time SSE streaming, interactive PTY terminals, and a Liquid Glass Noir UI.

## Features

- **Single Static Binary:** Embeds `frontend/dist` directly into the Rust executable via `rust-embed` — no Node.js or Bun runtime required in production.
- **OpenCode Supervisor & Streaming Proxy:** Automatically supervises `opencode serve`, proxies HTTP/WebSockets, and aggregates V2 SSE streams for real-time token delivery.
- **Liquid Glass Noir UI:** Frosted glass panels, customizable accent colors, custom background pictures (`.png`, `.jpg`, `.webp`), smooth streaming animations, and Antigravity-style collapsible reasoning previews.
- **Live Telemetry & Alerts:**
  - Real-time **Context Window** usage bar & token percentage
  - Live **Tokens/sec (TPS)** speed indicator
  - Session & per-message **Cost** breakdown
  - Synthesized completion chime & native browser notifications
- **Multi-VPS Mesh Hub:** Attach any Linux VPS or container — **works with or without `systemd`/`systemctl`** and even behind NAT with no public IP — featuring live CPU/RAM/disk/load metrics, quick commands, file browser/upload/download, and interactive PTY terminals.
- **Full Repository & Git Workflow:** Multi-repo management, worktrees, side-by-side diffs, file editor, scheduled agent jobs, and BetterAuth-compatible SQLite authentication (email/password, OAuth, passkeys).

---

## Quick Install

### One-Line Installer (Linux)

```bash
curl -fsSL https://raw.githubusercontent.com/ashqryl7/ashcode/main/install.sh | bash
```

The installer checks prerequisites, clones `Ash-Code`, builds the frontend and Rust release binary, generates a starter `.env`, and sets up a `systemd` service if available (or prints the direct start command on non-systemd systems).

---

## Manual Build from Source

### Prerequisites

- **Rust** (`1.80+` via [rustup](https://rustup.rs))
- **Node.js** (`20+`) & **pnpm** (`9+`)
- **OpenCode CLI** (`opencode`) installed and available in `PATH`

### Steps

```bash
# 1. Clone the repository
git clone https://github.com/ashqryl7/ashcode.git
cd Ash-Code

# 2. Install frontend dependencies and build static assets
pnpm install
pnpm --filter frontend build

# 3. Build the single release binary (embeds frontend/dist)
cargo build --release

# 4. Copy starter environment config and run
cp .env.example .env
./target/release/opencode-manager
```

By default, AshCode listens on `http://0.0.0.0:3001`.

---

## Configuration

Configure AshCode using environment variables or a `.env` file in the working directory (see [`.env.example`](.env.example)):

| Variable | Default | Description |
| --- | --- | --- |
| `HOST` | `0.0.0.0` | Bind address for the HTTP server |
| `PORT` | `3001` | Port for the web UI and API |
| `DATABASE_PATH` | `./data/opencode.db` | Path to the SQLite database file |
| `WORKSPACE_PATH` | `./workspace` | Root directory for cloned repos and assistant workspace |
| `OPENCODE_HOST` | `127.0.0.1` | Host for the managed `opencode serve` process |
| `OPENCODE_SERVER_PORT` | `5551` | Port for the managed `opencode serve` process |
| `OPENCODE_MANAGE_PROCESS` | `true` | Let AshCode spawn and supervise `opencode serve` |
| `AUTH_SECRET` | *(auto-generated)* | Secret used for session signing & encrypted credentials |
| `MESH_PUBLIC_URL` | *(derived from request)* | Public base URL for generated VPS enrollment commands |
| `ASHCODE_AUTO_UPDATE` | `false` | Automatically pull, rebuild, and restart on GitHub `main` updates |
| `ASHCODE_UPDATE_INTERVAL_SECS` | `1800` | Poll interval (in seconds) for GitHub auto-updates |

---

## Multi-VPS Mesh (Systemd & No-Systemctl)

From the **VPS** tab in AshCode, click **Add VPS** to generate a one-line enrollment command. Run it on any Linux machine or container:

- **With `systemd`:** installs and enables `mesh-agent.service` automatically.
- **Without `systemd` (Docker, LXC, Alpine, WSL, etc.):** automatically falls back to a lightweight auto-restarting background supervisor (`/usr/local/bin/mesh-agent-run`) with PID and log tracking.

---

## Architecture

```text
Ash-Code/
├── crates/server/          # Rust backend (Axum, SQLx SQLite, Reqwest proxy, portable-pty, rust-embed)
│   └── assets/             # Embedded VPS mesh installer (systemd + no-systemctl)
├── frontend/               # React 19 + TypeScript + Vite + Tailwind CSS Liquid Glass UI
└── shared/                 # Shared TypeScript schemas, types, and theme palettes
```

---

## License

MIT License — see [LICENSE](LICENSE).
