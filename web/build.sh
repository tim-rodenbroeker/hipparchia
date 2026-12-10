#!/usr/bin/env bash
set -euo pipefail

# Build the hipparchia-wasm npm package, compile TypeScript glue + demo, and
# compile the demo Rust sketches against crates/hipparchia-sketch to wasm32.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd -P)"

echo "==> 1. Building crates/hipparchia-wasm with wasm-pack"
wasm-pack build "${REPO_ROOT}/crates/hipparchia-wasm" \
  --target web \
  --release \
  --out-dir "${REPO_ROOT}/web/pkg/wasm" \
  --out-name hipparchia_wasm

# Keep web/pkg/package.json as the single package manifest and ensure git tracks
# the generated wasm artifacts.
rm -f "${REPO_ROOT}/web/pkg/wasm/.gitignore" "${REPO_ROOT}/web/pkg/wasm/package.json"

echo "==> 2. Syncing editor templates & completion catalogues and compiling TypeScript glue package, demo, and editor"
node "${REPO_ROOT}/web/editor/sync-templates.mjs"
node "${REPO_ROOT}/scripts/generate-completions.mjs"
npx --yes --package=typescript tsc -p "${REPO_ROOT}/web/tsconfig.json"
npx --yes --package=typescript tsc -p "${REPO_ROOT}/web/demo/tsconfig.json"
npx --yes --package=typescript tsc -p "${REPO_ROOT}/web/editor/tsconfig.json"

echo "==> 3. Copying static image assets for demo"
mkdir -p "${REPO_ROOT}/web/demo/img" "${REPO_ROOT}/web/demo/sketches"
cp "${REPO_ROOT}/examples/img/hipparchia.png" "${REPO_ROOT}/web/demo/img/hipparchia.png"

echo "==> 4. Compiling Rust example sketches against crates/hipparchia-sketch (wasm32-unknown-unknown)"
SKETCH_TMP="$(mktemp -d "${TMPDIR:-/tmp}/hipparchia-web-sketches.XXXXXX")"
trap 'rm -rf "${SKETCH_TMP}"' EXIT
SHARED_TARGET="${SKETCH_TMP}/target"

SKETCHES=(
  circular_spiral
  dither
  ref_highlight
  invert_circle
  ref_image
)

for name in "${SKETCHES[@]}"; do
  proj="${SKETCH_TMP}/${name}"
  mkdir -p "${proj}/src"
  cat > "${proj}/Cargo.toml" <<EOF
[workspace]

[package]
name = "${name}"
version = "0.1.0"
edition = "2021"

[dependencies]
hipparchia = { package = "hipparchia-sketch", path = "${REPO_ROOT}/crates/hipparchia-sketch" }

[profile.release]
opt-level = "z"
lto = true
strip = true
EOF
  cp "${REPO_ROOT}/examples/${name}.rs" "${proj}/src/main.rs"
  CARGO_TARGET_DIR="${SHARED_TARGET}" cargo build \
    --manifest-path "${proj}/Cargo.toml" \
    --target wasm32-unknown-unknown \
    --release \
    --quiet
  cp "${SHARED_TARGET}/wasm32-unknown-unknown/release/${name}.wasm" \
     "${REPO_ROOT}/web/demo/sketches/${name}.wasm"
  echo "    built web/demo/sketches/${name}.wasm ($(wc -c < "${REPO_ROOT}/web/demo/sketches/${name}.wasm" | tr -d ' ') bytes)"
done

echo "==> Done! Serve with: python3 -m http.server 8080 --directory web"
