#!/usr/bin/env bash
# VPS Agent installer (supports both systemd and non-systemd environments) - run via:
#   curl -fsSL https://your-server.example.com/agent/install.sh | bash -s -- --server https://your-server.example.com --code XXXX-XXXX [--name my-vps]
set -euo pipefail

SERVER=""
CODE=""
NAME=""
UNINSTALL=0

while [ $# -gt 0 ]; do
  case "$1" in
    --server) SERVER="$2"; shift 2 ;;
    --code) CODE="$2"; shift 2 ;;
    --name) NAME="$2"; shift 2 ;;
    --uninstall) UNINSTALL=1; shift ;;
    *) echo "unknown argument: $1" >&2; exit 1 ;;
  esac
done

HAS_SYSTEMD=0
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  HAS_SYSTEMD=1
fi

stop_nosystemd_agent() {
  if [ -f /var/run/mesh-agent.pid ]; then
    OLD_PID=$(cat /var/run/mesh-agent.pid 2>/dev/null || true)
    if [ -n "$OLD_PID" ] && kill -0 "$OLD_PID" 2>/dev/null; then
      kill "$OLD_PID" 2>/dev/null || true
      sleep 1
      kill -9 "$OLD_PID" 2>/dev/null || true
    fi
    rm -f /var/run/mesh-agent.pid
  fi
  if command -v pkill >/dev/null 2>&1; then
    pkill -f '/usr/local/bin/mesh-agent' 2>/dev/null || true
  fi
}

if [ "$UNINSTALL" = "1" ]; then
  if [ "$HAS_SYSTEMD" = "1" ]; then
    systemctl disable --now mesh-agent >/dev/null 2>&1 || true
    rm -f /etc/systemd/system/mesh-agent.service
    systemctl daemon-reload >/dev/null 2>&1 || true
  fi
  stop_nosystemd_agent
  rm -f /usr/local/bin/mesh-agent /usr/local/bin/mesh-agent-run /etc/mesh-agent/agent.json /var/log/mesh-agent.log
  echo ">> vps agent removed"
  exit 0
fi

# Upgrade mode: if a config already exists and no --code was given, keep the
# existing identity (node id + token) and just replace the binary.
UPGRADE=0
if [ -f /etc/mesh-agent/agent.json ] && [ -z "$CODE" ]; then
  UPGRADE=1
  echo ">> existing agent config found - upgrading in place (identity preserved)"
fi
if [ "$UPGRADE" = "1" ] && [ -z "$SERVER" ]; then
  SERVER=$(sed -n 's/.*"server"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' /etc/mesh-agent/agent.json | head -1)
fi

if [ "$UPGRADE" != "1" ]; then
  [ -n "$SERVER" ] || { echo "usage: install.sh --server URL --code CODE [--name NAME]" >&2; exit 1; }
  [ -n "$CODE" ] || { echo "usage: install.sh --server URL --code CODE [--name NAME]" >&2; exit 1; }
fi
[ "$(id -u)" = "0" ] || { echo "must run as root" >&2; exit 1; }

download_file() {
  local url="$1"
  local dest="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url" -o "$dest" < /dev/null
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$dest" "$url" < /dev/null
  else
    echo "curl or wget is required" >&2
    exit 1
  fi
}

case "$(uname -m)" in
  x86_64|amd64) SLUG="mesh-agent-linux-x64" ;;
  aarch64|arm64) SLUG="mesh-agent-linux-arm64" ;;
  *) echo "unsupported architecture: $(uname -m)" >&2; exit 1 ;;
esac

echo ">> downloading agent ($SLUG) from ${SERVER:-manager} ..."
# download to temp + atomic rename so upgrading a running agent works (no ETXTBSY)
download_file "$SERVER/agent/download/$SLUG" /usr/local/bin/mesh-agent.new
chmod 755 /usr/local/bin/mesh-agent.new
mv -f /usr/local/bin/mesh-agent.new /usr/local/bin/mesh-agent

mkdir -p /etc/mesh-agent
if [ "$UPGRADE" = "1" ]; then
  : # keep existing /etc/mesh-agent/agent.json (node id + token preserved)
elif [ -n "$NAME" ]; then
  # escape for safe JSON embedding
  NAME_JSON=$(printf '%s' "$NAME" | tr -d '\000-\037' | sed 's/\\/\\\\/g; s/"/\\"/g')
  cat > /etc/mesh-agent/agent.json <<EOF
{"server":"$SERVER","code":"$CODE","name":"$NAME_JSON"}
EOF
else
  cat > /etc/mesh-agent/agent.json <<EOF
{"server":"$SERVER","code":"$CODE"}
EOF
fi
chmod 600 /etc/mesh-agent/agent.json

if [ "$HAS_SYSTEMD" = "1" ]; then
  cat > /etc/systemd/system/mesh-agent.service <<'EOF'
[Unit]
Description=VPS Agent (AshCode)
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/usr/local/bin/mesh-agent run --config /etc/mesh-agent/agent.json
Restart=always
RestartSec=5
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
EOF

  systemctl daemon-reload
  if [ "$UPGRADE" = "1" ]; then
    systemctl restart mesh-agent < /dev/null || systemctl enable --now mesh-agent < /dev/null
  else
    systemctl enable --now mesh-agent < /dev/null
  fi

  sleep 2
  echo ">> installed (systemd). service status:"
  systemctl --no-pager --lines=3 status mesh-agent || true
else
  echo ">> systemd not detected — installing background supervisor (no-systemctl mode)"
  stop_nosystemd_agent

  cat > /usr/local/bin/mesh-agent-run <<'EOF'
#!/usr/bin/env sh
while true; do
  /usr/local/bin/mesh-agent run --config /etc/mesh-agent/agent.json
  sleep 5
done
EOF
  chmod 755 /usr/local/bin/mesh-agent-run

  mkdir -p /var/log /var/run
  nohup /usr/local/bin/mesh-agent-run >/var/log/mesh-agent.log 2>&1 </dev/null &
  echo $! > /var/run/mesh-agent.pid

  sleep 2
  if kill -0 "$(cat /var/run/mesh-agent.pid)" 2>/dev/null; then
    echo ">> installed (no-systemd). running with PID $(cat /var/run/mesh-agent.pid), logs: /var/log/mesh-agent.log"
  else
    echo ">> failed to start mesh-agent; check /var/log/mesh-agent.log" >&2
    exit 1
  fi
fi

echo ">> done. The VPS should appear in the manager panel now."
