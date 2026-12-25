#!/usr/bin/env bash
# Builds the standalone VPS mesh agent binaries for Linux x64 and arm64.
# Requires Bun (https://bun.sh). Outputs to data/mesh-agent/ by default.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="${1:-$ROOT_DIR/data/mesh-agent}"
SRC="$ROOT_DIR/mesh-agent/agent.ts"

mkdir -p "$OUT_DIR"
bun build --compile --target=bun-linux-x64 "$SRC" --outfile "$OUT_DIR/mesh-agent-linux-x64"
bun build --compile --target=bun-linux-arm64 "$SRC" --outfile "$OUT_DIR/mesh-agent-linux-arm64"
cp "$ROOT_DIR/crates/server/assets/mesh-install.sh" "$OUT_DIR/install.sh"
chmod 755 "$OUT_DIR/mesh-agent-linux-x64" "$OUT_DIR/mesh-agent-linux-arm64" "$OUT_DIR/install.sh"
echo ">> mesh agent binaries written to $OUT_DIR"
