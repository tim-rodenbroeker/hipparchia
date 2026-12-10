#!/usr/bin/env bash
# Build any missing web runtime, editor TypeScript, or in-browser rustc
# artifacts (reusing web/build.sh and web/rustc-in-browser/scripts/build-artifacts.sh)
# and serve the Hipparchia Web Editor on a single localhost port.
#
# Usage:
#   ./web/editor/run.sh [--rebuild]
#   PORT=4174 HOST=127.0.0.1 ./web/editor/run.sh

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
WEB_DIR="$(cd "${SCRIPT_DIR}/.." && pwd -P)"
REPO_ROOT="$(cd "${WEB_DIR}/.." && pwd -P)"
RUSTC_DIST="${WEB_DIR}/rustc-in-browser/dist"

REBUILD=0
for arg in "$@"; do
  case "$arg" in
    --rebuild) REBUILD=1 ;;
    -h|--help)
      echo "Usage: $0 [--rebuild]"
      echo "Env:   HOST=127.0.0.1 PORT=4174 CARGO_TARGET_DIR=<dir>"
      exit 0
      ;;
    *)
      echo "Unknown argument: $arg" >&2
      exit 1
      ;;
  esac
done

# 1. Ensure web/pkg runtime outputs exist (reuses web/build.sh).
if [[ "$REBUILD" -eq 1 ]] || \
   [[ ! -f "${WEB_DIR}/pkg/wasm/hipparchia_wasm_bg.wasm" ]] || \
   [[ ! -f "${WEB_DIR}/pkg/dist/index.js" ]]; then
  echo "==> Building web/pkg runtime via web/build.sh"
  "${WEB_DIR}/build.sh"
fi

# 2. Ensure templates & completion catalogues are synced, then compile TypeScript.
node "${SCRIPT_DIR}/sync-templates.mjs"
node "${REPO_ROOT}/scripts/generate-completions.mjs"

NEEDS_TSC=0
if [[ "$REBUILD" -eq 1 ]]; then
  NEEDS_TSC=1
else
  for src_file in "${SCRIPT_DIR}"/src/*.ts; do
    base="$(basename "${src_file}" .ts)"
    dist_file="${SCRIPT_DIR}/dist/${base}.js"
    if [[ ! -f "${dist_file}" ]] || [[ "${src_file}" -nt "${dist_file}" ]]; then
      NEEDS_TSC=1
      break
    fi
  done
fi

if [[ "$NEEDS_TSC" -eq 1 ]]; then
  echo "==> Compiling web/editor TypeScript"
  npx --yes --package=typescript tsc -p "${SCRIPT_DIR}/tsconfig.json"
fi

# 3. Ensure in-browser rustc artifacts exist (reuses build-artifacts.sh; stays gitignored).
if [[ "$REBUILD" -eq 1 ]] || \
   [[ ! -f "${RUSTC_DIST}/rustc.wasm" ]] || \
   [[ ! -f "${RUSTC_DIST}/sysroot.bundle" ]] || \
   [[ ! -f "${RUSTC_DIST}/riwl_wasm.wasm" ]] || \
   [[ ! -f "${RUSTC_DIST}/examples.json" ]] || \
   [[ ! -f "${RUSTC_DIST}/manifest.json" ]] || \
   [[ ! -f "${RUSTC_DIST}/vendor/browser_wasi_shim/index.js" ]]; then
  echo "==> Building in-browser rustc artifacts via web/rustc-in-browser/scripts/build-artifacts.sh"
  "${WEB_DIR}/rustc-in-browser/scripts/build-artifacts.sh"
fi

echo "==> Starting Hipparchia Web Editor server..."
exec node "${SCRIPT_DIR}/serve.mjs"
