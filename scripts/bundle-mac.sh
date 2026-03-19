#!/usr/bin/env bash
# Bundle clauderust for macOS (arm64 + x86_64 → universal binary)
set -euo pipefail

BINARY="clauderust"
CRATE="crates/claude-cli"
DIST="dist/mac"
VERSION=$(cargo metadata --no-deps --format-version 1 | python3 -c "import sys,json; print(json.load(sys.stdin)['packages'][0]['version'])" 2>/dev/null || grep '^version' Cargo.toml | head -1 | sed 's/.*= *"//' | tr -d '"')

# ── targets ──────────────────────────────────────────────────────────────────
TARGET_ARM="aarch64-apple-darwin"
TARGET_X86="x86_64-apple-darwin"

echo "==> Building clauderust v${VERSION} for macOS"
echo "    arm64  : ${TARGET_ARM}"
echo "    x86_64 : ${TARGET_X86}"

# ── ensure targets are installed ─────────────────────────────────────────────
rustup target add "${TARGET_ARM}" "${TARGET_X86}" 2>/dev/null || true

# ── build release ─────────────────────────────────────────────────────────────
echo ""
echo "==> cargo build --release --target ${TARGET_ARM}"
cargo build --release --target "${TARGET_ARM}" -p claude-cli

echo ""
echo "==> cargo build --release --target ${TARGET_X86}"
cargo build --release --target "${TARGET_X86}" -p claude-cli

# ── universal binary with lipo ────────────────────────────────────────────────
echo ""
echo "==> Creating universal binary with lipo"
mkdir -p "${DIST}"

lipo -create \
  "target/${TARGET_ARM}/release/${BINARY}" \
  "target/${TARGET_X86}/release/${BINARY}" \
  -output "${DIST}/${BINARY}"

# ── re-sign (lipo invalidates the ad-hoc signature) ──────────────────────────
codesign --force --sign - "${DIST}/${BINARY}"

# ── verify ────────────────────────────────────────────────────────────────────
echo ""
echo "==> Binary info:"
file "${DIST}/${BINARY}"
ls -lh "${DIST}/${BINARY}"

# ── archive ───────────────────────────────────────────────────────────────────
ARCHIVE="${DIST}/${BINARY}-v${VERSION}-macos-universal.tar.gz"
tar -czf "${ARCHIVE}" -C "${DIST}" "${BINARY}"
echo ""
echo "==> Archive: ${ARCHIVE}"
ls -lh "${ARCHIVE}"

# ── checksum ──────────────────────────────────────────────────────────────────
shasum -a 256 "${ARCHIVE}" | tee "${ARCHIVE}.sha256"
# ── install to PATH ──────────────────────────────────────────────────────────
INSTALL_PATH="${HOME}/.cargo/bin/${BINARY}"
cp "${DIST}/${BINARY}" "${INSTALL_PATH}"
codesign --force --sign - "${INSTALL_PATH}"
echo ""
echo "==> Installed: ${INSTALL_PATH}"
"${INSTALL_PATH}" --version
echo ""
echo "==> Done. Output: ${DIST}/"
