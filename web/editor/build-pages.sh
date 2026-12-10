#!/usr/bin/env bash
# Build and stage the Hipparchia Web Editor (and its web/pkg runtime + in-browser
# rustc compiler artifacts) into a static site output directory alongside Hugo's
# docs output for GitHub Pages deployment.
#
# Layout written into <out-dir>:
#   <out-dir>/pkg/{dist,wasm}/...
#   <out-dir>/web-editor/{index.html,style.css,manifest.webmanifest,sw.js,icons/,dist/,examples/img/,rustc/}
#
# Usage:
#   ./web/editor/build-pages.sh [--out-dir <dir>] [--skip-rustc-build]
#
# Environment:
#   CARGO_TARGET_DIR   Optional shared Cargo target dir
#   BUILD_CACHE_DIR    Optional cache dir for pinned rustc-in-browser downloads

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
WEB_DIR="$(cd "${SCRIPT_DIR}/.." && pwd -P)"
REPO_ROOT="$(cd "${WEB_DIR}/.." && pwd -P)"

OUT_DIR="${REPO_ROOT}/docs/public"
SKIP_RUSTC_BUILD=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --out-dir)
      OUT_DIR="$2"
      shift 2
      ;;
    --skip-rustc-build)
      SKIP_RUSTC_BUILD=1
      shift
      ;;
    -h|--help)
      echo "Usage: $0 [--out-dir <dir>] [--skip-rustc-build]"
      exit 0
      ;;
    *)
      echo "Unknown argument: $1" >&2
      exit 1
      ;;
  esac
done

mkdir -p "${OUT_DIR}"
OUT_DIR="$(cd "${OUT_DIR}" && pwd -P)"
EDITOR_OUT="${OUT_DIR}/web-editor"
PKG_OUT="${OUT_DIR}/pkg"
RUSTC_DIST="${WEB_DIR}/rustc-in-browser/dist"

echo "==> 1. Building crates/hipparchia-wasm with wasm-pack into ${PKG_OUT}/wasm"
rm -rf "${PKG_OUT}" "${EDITOR_OUT}"
mkdir -p "${PKG_OUT}/wasm" "${PKG_OUT}/dist" "${EDITOR_OUT}/dist"

# Preserve the wasm `target_features` custom section (root Cargo.toml sets
# strip = "symbols") so wasm-bindgen detects enabled features and wasm-opt
# validates bulk-memory instructions before stripping debug info itself.
CARGO_PROFILE_RELEASE_STRIP=none wasm-pack build "${REPO_ROOT}/crates/hipparchia-wasm" \
  --target web \
  --release \
  --out-dir "${PKG_OUT}/wasm" \
  --out-name hipparchia_wasm
rm -f "${PKG_OUT}/wasm/.gitignore" \
      "${PKG_OUT}/wasm/package.json" \
      "${PKG_OUT}/wasm/"*.d.ts

echo "==> 2. Syncing templates & completion catalogues and compiling web/pkg and web/editor TypeScript"
node "${SCRIPT_DIR}/sync-templates.mjs"
node "${REPO_ROOT}/scripts/generate-completions.mjs"

npx --yes --package=typescript tsc \
  -p "${WEB_DIR}/tsconfig.json" \
  --declaration false \
  --outDir "${PKG_OUT}/dist"

npx --yes --package=typescript tsc \
  -p "${SCRIPT_DIR}/tsconfig.json" \
  --outDir "${EDITOR_OUT}/dist"

if [[ "${SKIP_RUSTC_BUILD}" -eq 0 ]]; then
  echo "==> 3. Building in-browser rustc artifacts"
  "${WEB_DIR}/rustc-in-browser/scripts/build-artifacts.sh"
else
  echo "==> 3. Reusing existing in-browser rustc artifacts in ${RUSTC_DIST}"
fi

echo "==> 4. Staging static editor, icons, example image, and rustc worker/artifacts"
cp "${SCRIPT_DIR}/index.html" "${EDITOR_OUT}/index.html"
cp "${SCRIPT_DIR}/style.css" "${EDITOR_OUT}/style.css"
cp "${SCRIPT_DIR}/manifest.webmanifest" "${EDITOR_OUT}/manifest.webmanifest"

mkdir -p "${EDITOR_OUT}/icons"
cp "${SCRIPT_DIR}/icons/"*.png "${EDITOR_OUT}/icons/"

mkdir -p "${EDITOR_OUT}/examples/img"
cp "${REPO_ROOT}/examples/img/hipparchia.png" "${EDITOR_OUT}/examples/img/hipparchia.png"

mkdir -p "${OUT_DIR}/fonts"
cp "${REPO_ROOT}/crates/hipparchia-editor/assets/fonts/Hack-Regular.ttf" "${OUT_DIR}/fonts/Hack-Regular.ttf"

mkdir -p "${EDITOR_OUT}/rustc/dist/vendor/browser_wasi_shim"
cp "${WEB_DIR}/rustc-in-browser/public/worker.js" "${EDITOR_OUT}/rustc/worker.js"
cp "${RUSTC_DIST}/manifest.json" "${EDITOR_OUT}/rustc/dist/manifest.json"
cp "${RUSTC_DIST}/examples.json" "${EDITOR_OUT}/rustc/dist/examples.json"
cp "${RUSTC_DIST}/rustc.wasm" "${EDITOR_OUT}/rustc/dist/rustc.wasm"
cp "${RUSTC_DIST}/sysroot.bundle" "${EDITOR_OUT}/rustc/dist/sysroot.bundle"
cp "${RUSTC_DIST}/riwl_wasm.wasm" "${EDITOR_OUT}/rustc/dist/riwl_wasm.wasm"
cp "${RUSTC_DIST}/vendor/browser_wasi_shim/"*.js "${EDITOR_OUT}/rustc/dist/vendor/browser_wasi_shim/"
cp "${RUSTC_DIST}/vendor/browser_wasi_shim/LICENSE-"* "${EDITOR_OUT}/rustc/dist/vendor/browser_wasi_shim/" 2>/dev/null || true

echo "==> 5. Stamping build cache versions into ${EDITOR_OUT}/sw.js"
python3 - "${SCRIPT_DIR}/sw.js" "${OUT_DIR}" "${EDITOR_OUT}" "${PKG_OUT}" <<'PY'
import hashlib
import json
import os
import sys
from pathlib import Path

sw_src_path, out_dir_s, editor_out_s, pkg_out_s = sys.argv[1:5]
out_dir = Path(out_dir_s)
editor_out = Path(editor_out_s)
pkg_out = Path(pkg_out_s)

sw_src = Path(sw_src_path).read_text(encoding="utf-8")

# 1. Toolchain version: hash of rustc.wasm + sysroot.bundle SHA-256 digests.
manifest = json.loads((editor_out / "rustc" / "dist" / "manifest.json").read_text(encoding="utf-8"))
tc_hash = hashlib.sha256()
for name in ("rustc.wasm", "sysroot.bundle"):
    tc_hash.update(name.encode("utf-8"))
    tc_hash.update(manifest["assets"][name]["sha256"].encode("utf-8"))
toolchain_version = tc_hash.hexdigest()[:12]

# 2. Shell version: content hash of every staged pkg/ and web-editor/ file
#    except sw.js itself and the two large toolchain blobs.
large_rel = {
    Path("rustc/dist/rustc.wasm"),
    Path("rustc/dist/sysroot.bundle"),
}
shell_hash = hashlib.sha256()
for base in (pkg_out, editor_out):
    for path in sorted(base.rglob("*")):
        if not path.is_file():
            continue
        if base == editor_out:
            rel = path.relative_to(editor_out)
            if rel in large_rel or rel == Path("sw.js"):
                continue
        rel_key = path.relative_to(out_dir).as_posix()
        shell_hash.update(rel_key.encode("utf-8"))
        shell_hash.update(b"\0")
        shell_hash.update(path.read_bytes())
        shell_hash.update(b"\0")
hack_font = out_dir / "fonts" / "Hack-Regular.ttf"
if hack_font.is_file():
    shell_hash.update(b"fonts/Hack-Regular.ttf\0")
    shell_hash.update(hack_font.read_bytes())
    shell_hash.update(b"\0")
shell_version = shell_hash.hexdigest()[:12]

# 3. Discover any additional JS files in web-editor/dist or browser_wasi_shim
#    so future modules are automatically precached without editing sw.js.
extra_assets = []
for sub in ("dist", "rustc/dist/vendor/browser_wasi_shim"):
    sub_dir = editor_out / sub
    if sub_dir.is_dir():
        for path in sorted(sub_dir.rglob("*.js")):
            rel_url = "./" + path.relative_to(editor_out).as_posix()
            if f'"{rel_url}"' not in sw_src:
                extra_assets.append(rel_url)

placeholders = (
    ("__HIPPARCHIA_SHELL_VERSION__", shell_version),
    ("__HIPPARCHIA_TOOLCHAIN_VERSION__", toolchain_version),
    ("/*__HIPPARCHIA_EXTRA_SHELL_ASSETS__*/ []", json.dumps(extra_assets)),
)
stamped = sw_src
for needle, value in placeholders:
    if needle not in stamped:
        raise SystemExit(f"ERROR: missing placeholder {needle!r} in {sw_src_path}")
    stamped = stamped.replace(needle, value, 1)

(editor_out / "sw.js").write_text(stamped, encoding="utf-8")
print(f"  shell cache version:     {shell_version}")
print(f"  toolchain cache version: {toolchain_version}")
if extra_assets:
    print(f"  extra precached assets:  {extra_assets}")

# 4. Report published artifact sizes against GitHub Pages limits.
all_files = [(p.stat().st_size, p.relative_to(out_dir).as_posix()) for p in out_dir.rglob("*") if p.is_file()]
total_bytes = sum(sz for sz, _ in all_files)
editor_bytes = sum(
    sz
    for sz, rel in all_files
    if rel.startswith("web-editor/") or rel.startswith("pkg/") or rel == "fonts/Hack-Regular.ttf"
)
docs_bytes = total_bytes - editor_bytes
all_files.sort(reverse=True)

print("\n=== Published Site Size Summary ===")
print(f"  Total site ({out_dir}): {total_bytes / 1e6:.2f} MB ({total_bytes:,} bytes; {len(all_files)} files)")
print(f"  Web editor + pkg:       {editor_bytes / 1e6:.2f} MB")
print(f"  Docs (other files):     {docs_bytes / 1e6:.2f} MB")
print("  Largest files:")
for sz, rel in all_files[:5]:
    print(f"    {sz / 1e6:7.2f} MB  {rel}")
PY

echo "==> Staged web editor into ${EDITOR_OUT}"
