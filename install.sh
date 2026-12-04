#!/usr/bin/env bash
# AshCode Installer
# Usage: curl -fsSL https://raw.githubusercontent.com/ashqryl/Ash-Code/main/install.sh | bash
set -euo pipefail

REPO_URL="${ASHCODE_REPO:-https://github.com/ashqryl/Ash-Code.git}"
INSTALL_DIR="${ASHCODE_DIR:-$HOME/ashcode}"

echo ">> Checking prerequisites..."
for cmd in git curl node pnpm cargo; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "Error: '$cmd' is required but not installed." >&2
    exit 1
  fi
done

if [ -d "$INSTALL_DIR/.git" ]; then
  echo ">> Updating existing AshCode checkout in $INSTALL_DIR..."
  git -C "$INSTALL_DIR" pull --ff-only
else
  echo ">> Cloning AshCode into $INSTALL_DIR..."
  git clone --depth 1 "$REPO_URL" "$INSTALL_DIR"
fi

cd "$INSTALL_DIR"

echo ">> Installing JS dependencies & building frontend..."
pnpm install
pnpm --filter frontend build

echo ">> Building AshCode Rust release binary..."
cargo build --release

mkdir -p "$INSTALL_DIR/data" "$INSTALL_DIR/workspace"

if [ ! -f "$INSTALL_DIR/.env" ]; then
  SECRET=$(openssl rand -hex 32 2>/dev/null || head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')
  cat > "$INSTALL_DIR/.env" <<EOF
HOST=0.0.0.0
PORT=3001
DATABASE_PATH=$INSTALL_DIR/data/opencode.db
WORKSPACE_PATH=$INSTALL_DIR/workspace
OPENCODE_HOST=127.0.0.1
OPENCODE_PORT=5551
AUTH_SECRET=$SECRET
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
ExecStart=$BIN_PATH
Restart=always
RestartSec=3

[Install]
WantedBy=multi-user.target
EOF
  systemctl daemon-reload
  systemctl enable --now ashcode.service
  echo ">> AshCode installed and started via systemd (ashcode.service) on port 3001."
else
  echo ""
  echo ">> AshCode built successfully!"
  echo ">> Start it with:"
  echo "   cd $INSTALL_DIR && set -a && . ./.env && set +a && $BIN_PATH"
fi
