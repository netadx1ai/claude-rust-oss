#!/usr/bin/env bash
# Bundle clauderust for Linux (x86_64-musl + aarch64-musl — fully static binaries)
# Uses cargo-zigbuild for cross-compilation with musl libc (no glibc dependency).
# Requires: cargo-zigbuild + zig  (brew install zig && cargo install cargo-zigbuild)
set -euo pipefail

BINARY="clauderust"
DIST="dist/linux"
VERSION=$(cargo metadata --no-deps --format-version 1 | python3 -c "import sys,json; print(json.load(sys.stdin)['packages'][0]['version'])" 2>/dev/null || grep '^version' Cargo.toml | head -1 | sed 's/.*= *"//' | tr -d '"')

# ── targets ──────────────────────────────────────────────────────────────────
declare -A TARGETS=(
  ["x86_64"]="x86_64-unknown-linux-musl"
  ["aarch64"]="aarch64-unknown-linux-musl"
)

echo "==> Building clauderust v${VERSION} for Linux (static musl)"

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

  out_bin="target/${target}/release/${BINARY}"
  dist_bin="${DIST}/${BINARY}-${arch}"
  cp "${out_bin}" "${dist_bin}"

  echo "    -> ${dist_bin}"
  file "${dist_bin}"
  ls -lh "${dist_bin}"

  # ── archive ─────────────────────────────────────────────────────────────────
  ARCHIVE="${DIST}/${BINARY}-v${VERSION}-linux-${arch}.tar.gz"
  tar -czf "${ARCHIVE}" -C "${DIST}" "${BINARY}-${arch}"
  echo "    -> ${ARCHIVE}"
  shasum -a 256 "${ARCHIVE}" | tee "${ARCHIVE}.sha256"
done

echo ""
echo "==> Done. Output: ${DIST}/"
ls -lh "${DIST}/"
