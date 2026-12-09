#!/usr/bin/env bash
# Package Hipparchia Editor for Linux x86_64 as a self-contained .tar.xz archive
# bundling the pinned minimal Rust wasm32 toolchain and crates/hipparchia-sketch.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PACKAGING_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$PACKAGING_DIR/../../.." && pwd)"

HOST_TRIPLE="x86_64-unknown-linux-gnu"
MAX_GLIBC="2.31"
VERSION=""
BIN_PATH=""
OUT_DIR=""
CACHE_DIR=""
SKIP_VERIFY=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --version) VERSION="$2"; shift 2 ;;
        --bin) BIN_PATH="$2"; shift 2 ;;
        --max-glibc) MAX_GLIBC="$2"; shift 2 ;;
        --out-dir) OUT_DIR="$2"; shift 2 ;;
        --cache-dir) CACHE_DIR="$2"; shift 2 ;;
        --skip-verify) SKIP_VERIFY=1; shift ;;
        *) echo "Unknown argument: $1" >&2; exit 2 ;;
    esac
done

if [[ -z "$VERSION" ]]; then
    VERSION="$(python3 -c 'import tomllib, pathlib; print(tomllib.loads(pathlib.Path("'"$REPO_ROOT"'/crates/hipparchia-editor/Cargo.toml").read_text())["package"]["version"])')"
fi

if [[ -z "$OUT_DIR" ]]; then
    OUT_DIR="$REPO_ROOT/target/dist/linux-x86_64"
fi
mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

if [[ -z "$BIN_PATH" ]]; then
    TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
    if command -v cargo-zigbuild >/dev/null 2>&1; then
        ZIG_TARGET="${HOST_TRIPLE}.${MAX_GLIBC}"
        echo "[build] cargo zigbuild --release -p hipparchia-editor --target $ZIG_TARGET"
        cargo zigbuild --manifest-path "$REPO_ROOT/Cargo.toml" --release -p hipparchia-editor --target "$ZIG_TARGET"
    else
        echo "[build] cargo-zigbuild not found; building with cargo build --release -p hipparchia-editor --target $HOST_TRIPLE" >&2
        cargo build --manifest-path "$REPO_ROOT/Cargo.toml" --release -p hipparchia-editor --target "$HOST_TRIPLE"
    fi
    BIN_PATH="$TARGET_DIR/$HOST_TRIPLE/release/hipparchia-editor"
fi

if [[ ! -f "$BIN_PATH" ]]; then
    echo "Editor binary not found at $BIN_PATH" >&2
    exit 1
fi

FOLDER_NAME="Hipparchia-Editor-${VERSION}-linux-x86_64"
STAGE_DIR="$OUT_DIR/$FOLDER_NAME"
ARCHIVE_NAME="${FOLDER_NAME}.tar.xz"
ARCHIVE_PATH="$OUT_DIR/$ARCHIVE_NAME"

rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR/share/applications" "$STAGE_DIR/share/icons/hicolor/256x256/apps"

cp "$BIN_PATH" "$STAGE_DIR/hipparchia-editor"
chmod 755 "$STAGE_DIR/hipparchia-editor"

cp "$SCRIPT_DIR/hipparchia-editor.desktop" "$STAGE_DIR/share/applications/hipparchia-editor.desktop"
python3 "$PACKAGING_DIR/make_icon.py" \
    --png "$STAGE_DIR/share/icons/hicolor/256x256/apps/hipparchia-editor.png" \
    --png-size 256

# Fetch, verify, and assemble minimal Linux Rust toolchain + crates/hipparchia-sketch
FETCH_ARGS=(--host "$HOST_TRIPLE" --dest "$STAGE_DIR")
if [[ -n "$CACHE_DIR" ]]; then
    FETCH_ARGS+=(--cache-dir "$CACHE_DIR")
fi
python3 "$PACKAGING_DIR/fetch_toolchain.py" "${FETCH_ARGS[@]}"

# Verify every packaged ELF (editor binary + bundled Rust toolchain) stays within the GLIBC ceiling.
echo "[verify] checking required GLIBC symbol versions (<= ${MAX_GLIBC}) across packaged ELFs..."
python3 "$SCRIPT_DIR/check_glibc.py" --max-glibc "$MAX_GLIBC" --min-elfs 4 "$STAGE_DIR"

cat > "$STAGE_DIR/install.sh" <<'EOF'
#!/usr/bin/env bash
# Optional user-local installer into ~/.local/opt/hipparchia-editor.
set -euo pipefail
SRC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${HOME}/.local"
APP_HOME="${PREFIX}/opt/hipparchia-editor"

rm -rf "$APP_HOME"
mkdir -p "$APP_HOME" "${PREFIX}/bin" "${PREFIX}/share/applications" "${PREFIX}/share/icons/hicolor/256x256/apps"

cp -a "$SRC_DIR/hipparchia-editor" "$SRC_DIR/toolchain" "$SRC_DIR/crates" "$APP_HOME/"
ln -sf "$APP_HOME/hipparchia-editor" "${PREFIX}/bin/hipparchia-editor"
cp "$SRC_DIR/share/icons/hicolor/256x256/apps/hipparchia-editor.png" \
    "${PREFIX}/share/icons/hicolor/256x256/apps/hipparchia-editor.png"
sed "s|^Exec=.*|Exec=${APP_HOME}/hipparchia-editor %f|" \
    "$SRC_DIR/share/applications/hipparchia-editor.desktop" \
    > "${PREFIX}/share/applications/hipparchia-editor.desktop"

echo "Installed Hipparchia Editor to ${APP_HOME}"
echo "Launch with: ${PREFIX}/bin/hipparchia-editor"
EOF
chmod 755 "$STAGE_DIR/install.sh"

cat > "$STAGE_DIR/README.txt" <<EOF
Hipparchia Editor ${VERSION} (Linux x86_64)

Run ./hipparchia-editor directly from this directory, or run ./install.sh to
install into ~/.local/opt/hipparchia-editor with a desktop launcher.

This archive includes a self-contained Rust toolchain (rustc, cargo, and the
wasm32-unknown-unknown standard library) plus hipparchia-sketch, so no separate
Rust or system linker installation is required.
EOF

# Verify the packaged binary compiles and runs a sketch with PATH stripped of cargo/rustc
if [[ "$SKIP_VERIFY" == "0" ]]; then
    echo "[verify] running packaged binary with stripped PATH (/usr/bin:/bin) and isolated HOME..."
    VERIFY_TMP="$(mktemp -d "${TMPDIR:-/tmp}/hipparchia-linux-verify.XXXXXX")"
    trap 'rm -rf "$VERIFY_TMP"' EXIT
    mkdir -p "$VERIFY_TMP/home" "$VERIFY_TMP/tmp"
    env -i \
        HOME="$VERIFY_TMP/home" \
        TMPDIR="$VERIFY_TMP/tmp" \
        PATH="/usr/bin:/bin" \
        "$STAGE_DIR/hipparchia-editor" --verify-sketch --require-bundled
fi

echo "[tar.xz] creating $ARCHIVE_PATH..."
rm -f "$ARCHIVE_PATH"
tar -cf - -C "$OUT_DIR" "$FOLDER_NAME" | xz -6 -T0 > "$ARCHIVE_PATH"

ARCHIVE_BYTES="$(stat -c%s "$ARCHIVE_PATH" 2>/dev/null || stat -f%z "$ARCHIVE_PATH")"
ARCHIVE_MIB="$(python3 -c "print(f'{$ARCHIVE_BYTES / 1024 / 1024:.2f}')")"
echo "[done] $ARCHIVE_PATH (${ARCHIVE_MIB} MiB)"

if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    {
        echo "### Linux (x86_64) Package Summary"
        echo "- Artifact: \`$ARCHIVE_NAME\` (${ARCHIVE_MIB} MiB)"
        echo "- Target GLIBC floor: \`<= ${MAX_GLIBC}\` (verified across all packaged ELFs)"
    } >> "$GITHUB_STEP_SUMMARY"
fi
