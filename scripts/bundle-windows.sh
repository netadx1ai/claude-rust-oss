#!/usr/bin/env bash
# Bundle clauderust for Windows (x86_64 + aarch64)
# Uses cargo-zigbuild for cross-compilation from macOS/Linux to Windows.
# Requires: cargo-zigbuild + zig  (brew install zig && cargo install cargo-zigbuild)
#
# Note: tokio-tungstenite with native-tls needs extra care on Windows cross-compile.
# If native-tls fails, switch to rustls-tls features in Cargo.toml.
set -euo pipefail

BINARY="clauderust"
DIST="dist/windows"
VERSION=$(cargo metadata --no-deps --format-version 1 | python3 -c "import sys,json; print(json.load(sys.stdin)['packages'][0]['version'])" 2>/dev/null || grep '^version' Cargo.toml | head -1 | sed 's/.*= *"//' | tr -d '"')

# ── targets ──────────────────────────────────────────────────────────────────
declare -A TARGETS=(
  ["x86_64"]="x86_64-pc-windows-gnu"
  ["aarch64"]="aarch64-pc-windows-gnullvm"
)

echo "==> Building clauderust v${VERSION} for Windows"

# ── ensure targets ────────────────────────────────────────────────────────────
for arch in "${!TARGETS[@]}"; do
  rustup target add "${TARGETS[$arch]}" 2>/dev/null || true
done

mkdir -p "${DIST}"

# ── build each target ─────────────────────────────────────────────────────────
for arch in "${!TARGETS[@]}"; do
  target="${TARGETS[$arch]}"
  echo ""
  echo "==> cargo zigbuild --release --target ${target}"
  cargo zigbuild --release --target "${target}" -p claude-cli

  out_bin="target/${target}/release/${BINARY}.exe"
  dist_bin="${DIST}/${BINARY}-${arch}.exe"
  cp "${out_bin}" "${dist_bin}"

  echo "    -> ${dist_bin}"
  file "${dist_bin}"
  ls -lh "${dist_bin}"

  # ── archive ─────────────────────────────────────────────────────────────────
  ARCHIVE="${DIST}/${BINARY}-v${VERSION}-windows-${arch}.zip"
  zip -j "${ARCHIVE}" "${dist_bin}"
  echo "    -> ${ARCHIVE}"
  shasum -a 256 "${ARCHIVE}" | tee "${ARCHIVE}.sha256"
done

echo ""
echo "==> Done. Output: ${DIST}/"
ls -lh "${DIST}/"
