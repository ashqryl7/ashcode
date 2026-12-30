#!/usr/bin/env bash
# Builds the standalone VPS mesh agent binaries for Linux x64 and arm64.
# Requires Bun (https://bun.sh). Outputs to data/mesh-agent/ by default.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="${1:-$ROOT_DIR/data/mesh-agent}"
SRC="$ROOT_DIR/mesh-agent/agent.ts"

mkdir -p "$OUT_DIR"
bun build --compile --target=bun-linux-x64 "$SRC" --outfile "$OUT_DIR/mesh-agent-linux-x64"
if ! bun build --compile --target=bun-linux-arm64 "$SRC" --outfile "$OUT_DIR/mesh-agent-linux-arm64"; then
  echo ">> arm64 cross-compile failed; downloading bun aarch64 runtime via curl..."
  BUN_VERSION="$(bun --version)"
  TMP_DIR="$(mktemp -d)"
  curl -4 -fsSL --http1.1 --retry 5 --retry-all-errors \
    -o "$TMP_DIR/bun-aarch64.zip" \
    "https://github.com/oven-sh/bun/releases/download/bun-v${BUN_VERSION}/bun-linux-aarch64.zip"
  unzip -q "$TMP_DIR/bun-aarch64.zip" -d "$TMP_DIR/extract"
  bun build --compile --target=bun-linux-arm64 \
    --compile-executable-path="$TMP_DIR/extract/bun-linux-aarch64/bun" \
    "$SRC" --outfile "$OUT_DIR/mesh-agent-linux-arm64"
  rm -rf "$TMP_DIR"
fi
cp "$ROOT_DIR/crates/server/assets/mesh-install.sh" "$OUT_DIR/install.sh"
chmod 755 "$OUT_DIR/mesh-agent-linux-x64" "$OUT_DIR/mesh-agent-linux-arm64" "$OUT_DIR/install.sh"
echo ">> mesh agent binaries written to $OUT_DIR"
