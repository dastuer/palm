#!/bin/zsh
# Cross-compile standalone Palm v2 servers for Windows (x86_64) and Linux (x86_64 & aarch64 static musl).
# Outputs release archives into dist/.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(grep -m1 '^version = ' Cargo.toml | sed -E 's/version = "(.*)"/\1/')"
mkdir -p "$ROOT/dist"

echo "Building Palm Server v${VERSION} for Windows & Linux..."

if [[ -d "$ROOT/web" ]] && command -v npm >/dev/null 2>&1; then
  echo "0/3 Building Web PWA v2 (web/dist) for server embedding..."
  if [[ ! -d "$ROOT/web/node_modules" ]]; then
    (cd "$ROOT/web" && npm install --no-audit --no-fund)
  fi
  (cd "$ROOT/web" && npm run build)
fi

echo "1/3 Building Windows x86_64 (x86_64-pc-windows-gnu)..."
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
  cargo build --release -p palm-server --target x86_64-pc-windows-gnu

WIN_STAGE="$(mktemp -d)"
trap 'rm -rf "$WIN_STAGE"' EXIT
cp "$ROOT/target/x86_64-pc-windows-gnu/release/palm-server.exe" "$WIN_STAGE/palm-server.exe"
WIN_ZIP="$ROOT/dist/palm-server-v${VERSION}-windows-x86_64.zip"
rm -f "$WIN_ZIP"
(cd "$WIN_STAGE" && zip -q -r "$WIN_ZIP" palm-server.exe)

echo "2/3 Building Linux x86_64 static (x86_64-unknown-linux-musl)..."
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C link-self-contained=yes -C target-feature=+crt-static" \
  cargo build --release -p palm-server --target x86_64-unknown-linux-musl

LINUX_X64_TAR="$ROOT/dist/palm-server-v${VERSION}-linux-x86_64.tar.gz"
rm -f "$LINUX_X64_TAR"
tar -C "$ROOT/target/x86_64-unknown-linux-musl/release" -czf "$LINUX_X64_TAR" palm-server

echo "3/3 Building Linux aarch64 static (aarch64-unknown-linux-musl)..."
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C link-self-contained=yes -C target-feature=+crt-static" \
  cargo build --release -p palm-server --target aarch64-unknown-linux-musl

LINUX_ARM64_TAR="$ROOT/dist/palm-server-v${VERSION}-linux-aarch64.tar.gz"
rm -f "$LINUX_ARM64_TAR"
tar -C "$ROOT/target/aarch64-unknown-linux-musl/release" -czf "$LINUX_ARM64_TAR" palm-server

echo ""
echo "✅ Built server release archives:"
ls -lh "$WIN_ZIP" "$LINUX_X64_TAR" "$LINUX_ARM64_TAR"
