#!/usr/bin/env bash
# Build and bundle clauderust for all platforms.
# Run from the workspace root: ./scripts/bundle-all.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "${SCRIPT_DIR}/.."

VERSION=$(cargo metadata --no-deps --format-version 1 | python3 -c "import sys,json; print(json.load(sys.stdin)['packages'][0]['version'])" 2>/dev/null || grep '^version' Cargo.toml | head -1 | sed 's/.*= *"//' | tr -d '"')

echo "=========================================="
echo "  clauderust v${VERSION} — full bundle"
echo "=========================================="
echo ""

FAILED=()

run_step() {
  local name="$1"
  local script="$2"
  echo ""
  echo "──────────────────────────────────────────"
  echo "  ${name}"
  echo "──────────────────────────────────────────"
  if bash "${script}"; then
    echo "  [OK] ${name}"
  else
    echo "  [FAIL] ${name}"
    FAILED+=("${name}")
  fi
}

run_step "macOS (universal: arm64 + x86_64)" "${SCRIPT_DIR}/bundle-mac.sh"
run_step "Linux (static musl: x86_64 + aarch64)" "${SCRIPT_DIR}/bundle-linux.sh"
run_step "Windows (x86_64 + aarch64)" "${SCRIPT_DIR}/bundle-windows.sh"

echo ""
echo "=========================================="
echo "  Summary"
echo "=========================================="
echo ""

if [ ${#FAILED[@]} -eq 0 ]; then
  echo "  All platforms built successfully."
else
  echo "  Failed platforms:"
  for f in "${FAILED[@]}"; do
    echo "    - ${f}"
  done
fi

echo ""
echo "  Artifacts:"
find dist/ -name "*.tar.gz" -o -name "*.zip" 2>/dev/null | sort | while read -r f; do
  printf "    %-55s  %s\n" "${f}" "$(shasum -a 256 "${f}" | awk '{print $1}' | cut -c1-16)..."
done

echo ""
echo "  dist/"
ls -lhR dist/ 2>/dev/null || true
