#!/usr/bin/env bash
# AshCode Universal Installer
# Automatically installs missing dependencies (Node.js, pnpm, Rust, OpenCode, build tools),
# clones & builds AshCode, and configures systemd or a non-systemd background runner.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/ashqryl7/ashcode/main/install.sh | bash
set -euo pipefail

REPO_URL="${ASHCODE_REPO:-https://github.com/ashqryl7/ashcode.git}"
INSTALL_DIR="${ASHCODE_DIR:-$HOME/ashcode}"

SUDO=""
if [ "$(id -u)" != "0" ] && command -v sudo >/dev/null 2>&1; then
  SUDO="sudo"
fi

install_sys_packages() {
  local pkgs=("$@")
  if command -v apt-get >/dev/null 2>&1; then
    $SUDO apt-get update -qq
    DEBIAN_FRONTEND=noninteractive $SUDO apt-get install -y -qq "${pkgs[@]}"
  elif command -v dnf >/dev/null 2>&1; then
    $SUDO dnf install -y -q "${pkgs[@]}"
  elif command -v yum >/dev/null 2>&1; then
    $SUDO yum install -y -q "${pkgs[@]}"
  elif command -v apk >/dev/null 2>&1; then
    $SUDO apk add --no-cache "${pkgs[@]}"
  elif command -v pacman >/dev/null 2>&1; then
    $SUDO pacman -Sy --noconfirm "${pkgs[@]}"
  fi
}

echo ">> [1/6] Checking base system tools..."
NEED_BASE=0
for cmd in git curl cc pkg-config; do
  command -v "$cmd" >/dev/null 2>&1 || NEED_BASE=1
done
if [ "$NEED_BASE" = "1" ]; then
  echo ">> Installing base build tools (git, curl, compiler, openssl headers)..."
  if command -v apt-get >/dev/null 2>&1; then
    install_sys_packages git curl ca-certificates build-essential pkg-config libssl-dev openssl
  elif command -v dnf >/dev/null 2>&1 || command -v yum >/dev/null 2>&1; then
    install_sys_packages git curl ca-certificates gcc gcc-c++ make pkgconfig openssl-devel openssl
  elif command -v apk >/dev/null 2>&1; then
    install_sys_packages git curl ca-certificates build-base pkgconfig openssl-dev openssl bash
  elif command -v pacman >/dev/null 2>&1; then
    install_sys_packages git curl ca-certificates base-devel pkgconf openssl
  fi
fi

echo ">> [2/6] Checking Node.js & pnpm..."
NEED_NODE=1
if command -v node >/dev/null 2>&1; then
  NODE_MAJOR=$(node -v | sed 's/^v\([0-9]*\).*/\1/')
  if [ "${NODE_MAJOR:-0}" -ge 20 ]; then
    NEED_NODE=0
  fi
fi

if [ "$NEED_NODE" = "1" ]; then
  echo ">> Installing Node.js 22 LTS..."
  if command -v apt-get >/dev/null 2>&1; then
    curl -fsSL https://deb.nodesource.com/setup_22.x | $SUDO bash -
    $SUDO apt-get install -y -qq nodejs
  elif command -v dnf >/dev/null 2>&1; then
    curl -fsSL https://rpm.nodesource.com/setup_22.x | $SUDO bash -
    $SUDO dnf install -y -q nodejs
  elif command -v apk >/dev/null 2>&1; then
    install_sys_packages nodejs npm
  elif command -v pacman >/dev/null 2>&1; then
    install_sys_packages nodejs npm
  else
    echo "Error: Unsupported package manager for automatic Node.js install. Please install Node.js 20+." >&2
    exit 1
  fi
fi

if ! command -v pnpm >/dev/null 2>&1; then
  echo ">> Installing pnpm..."
  if command -v corepack >/dev/null 2>&1; then
    $SUDO corepack enable >/dev/null 2>&1 || true
    corepack prepare pnpm@latest --activate >/dev/null 2>&1 || npm install -g pnpm
  else
    $SUDO npm install -g pnpm
  fi
fi

echo ">> [3/6] Checking Rust toolchain..."
if ! command -v cargo >/dev/null 2>&1; then
  echo ">> Installing Rust via rustup..."
  curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
fi
if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091
  . "$HOME/.cargo/env"
fi
if ! cargo --version >/dev/null 2>&1; then
  echo ">> Configuring default Rust stable toolchain..."
  rustup toolchain install stable --profile minimal || true
  rustup default stable || true
fi
if ! cargo --version >/dev/null 2>&1; then
  export RUSTUP_TOOLCHAIN=stable
fi
cargo --version

echo ">> [4/6] Checking OpenCode CLI..."
if ! command -v opencode >/dev/null 2>&1; then
  echo ">> Installing OpenCode CLI..."
  curl -fsSL https://opencode.ai/install | bash || $SUDO npm install -g opencode-ai@latest || true
  export PATH="$HOME/.opencode/bin:$HOME/.local/bin:$PATH"
fi

echo ">> [5/6] Cloning/updating AshCode in $INSTALL_DIR..."
if [ -d "$INSTALL_DIR/.git" ]; then
  git -C "$INSTALL_DIR" pull --ff-only
else
  git clone --depth 1 "$REPO_URL" "$INSTALL_DIR"
fi

cd "$INSTALL_DIR"

echo ">> [6/6] Building frontend & Rust single binary..."
pnpm install
pnpm --filter frontend build
cargo build --release

echo ">> Building VPS mesh agent binaries..."
if ! command -v bun >/dev/null 2>&1; then
  export BUN_INSTALL="$HOME/.bun"
  curl -fsSL https://bun.sh/install | bash || true
  export PATH="$BUN_INSTALL/bin:$PATH"
fi
if command -v bun >/dev/null 2>&1 && [ -f "$INSTALL_DIR/mesh-agent/agent.ts" ]; then
  mkdir -p "$INSTALL_DIR/data/mesh-agent"
  bun build --compile --target=bun-linux-x64 "$INSTALL_DIR/mesh-agent/agent.ts" --outfile "$INSTALL_DIR/data/mesh-agent/mesh-agent-linux-x64" || true
  bun build --compile --target=bun-linux-arm64 "$INSTALL_DIR/mesh-agent/agent.ts" --outfile "$INSTALL_DIR/data/mesh-agent/mesh-agent-linux-arm64" || true
  cp "$INSTALL_DIR/crates/server/assets/mesh-install.sh" "$INSTALL_DIR/data/mesh-agent/install.sh" || true
  chmod 755 "$INSTALL_DIR/data/mesh-agent"/mesh-agent-linux-* 2>/dev/null || true
fi

mkdir -p "$INSTALL_DIR/data" "$INSTALL_DIR/workspace"

if [ ! -f "$INSTALL_DIR/.env" ]; then
  SECRET=$(openssl rand -hex 32 2>/dev/null || head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')
  cat > "$INSTALL_DIR/.env" <<EOF
HOST=0.0.0.0
PORT=3001
DATABASE_PATH=$INSTALL_DIR/data/opencode.db
WORKSPACE_PATH=$INSTALL_DIR/workspace
OPENCODE_HOST=127.0.0.1
OPENCODE_SERVER_PORT=5551
OPENCODE_MANAGE_PROCESS=true
AUTH_SECRET=$SECRET
ASHCODE_AUTO_UPDATE=true
ASHCODE_UPDATE_INTERVAL_SECS=1800
EOF
  chmod 600 "$INSTALL_DIR/.env"
  echo ">> Created $INSTALL_DIR/.env"
fi

BIN_PATH="$INSTALL_DIR/target/release/opencode-manager"

if [ "$(id -u)" = "0" ] && command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  cat > /etc/systemd/system/ashcode.service <<EOF
[Unit]
Description=AshCode Server
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
WorkingDirectory=$INSTALL_DIR
EnvironmentFile=$INSTALL_DIR/.env
Environment=PATH=$HOME/.cargo/bin:$HOME/.opencode/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
ExecStart=$BIN_PATH
Restart=always
RestartSec=3

[Install]
WantedBy=multi-user.target
EOF
  systemctl daemon-reload
  systemctl enable --now ashcode.service
  echo ">> AshCode installed and started via systemd (ashcode.service) on http://0.0.0.0:3001"
else
  cat > "$INSTALL_DIR/ashcode-run" <<EOF
#!/usr/bin/env sh
set -a
. "$INSTALL_DIR/.env"
set +a
export PATH="$HOME/.cargo/bin:$HOME/.opencode/bin:\$PATH"
while true; do
  "$BIN_PATH"
  sleep 3
done
EOF
  chmod 755 "$INSTALL_DIR/ashcode-run"
  if [ -f "$INSTALL_DIR/ashcode.pid" ]; then
    OLD_PID=$(cat "$INSTALL_DIR/ashcode.pid" 2>/dev/null || true)
    [ -n "$OLD_PID" ] && kill "$OLD_PID" 2>/dev/null || true
  fi
  nohup "$INSTALL_DIR/ashcode-run" >"$INSTALL_DIR/ashcode.log" 2>&1 </dev/null &
  echo $! > "$INSTALL_DIR/ashcode.pid"
  echo ">> AshCode installed and started in background (PID $(cat "$INSTALL_DIR/ashcode.pid"), logs: $INSTALL_DIR/ashcode.log) on http://0.0.0.0:3001"
fi
