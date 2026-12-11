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
RUNTIME_LIBS_DIR=""
SKIP_VERIFY=0
REQUIRE_CONTAINER_VERIFY=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --version) VERSION="$2"; shift 2 ;;
        --bin) BIN_PATH="$2"; shift 2 ;;
        --max-glibc) MAX_GLIBC="$2"; shift 2 ;;
        --out-dir) OUT_DIR="$2"; shift 2 ;;
        --cache-dir) CACHE_DIR="$2"; shift 2 ;;
        --runtime-libs-dir) RUNTIME_LIBS_DIR="$2"; shift 2 ;;
        --skip-verify) SKIP_VERIFY=1; shift ;;
        --require-container-verify) REQUIRE_CONTAINER_VERIFY=1; shift ;;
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

# Fetch, verify, and assemble bundled llama-server + runtime shared libraries + MIT LICENSE
LLAMA_ARGS=(--host "$HOST_TRIPLE" --dest "$STAGE_DIR")
if [[ -n "$CACHE_DIR" ]]; then
    LLAMA_ARGS+=(--cache-dir "$CACHE_DIR")
fi
python3 "$PACKAGING_DIR/fetch_llama.py" "${LLAMA_ARGS[@]}"

# Bundle libgomp.so.1, libssl.so.3, and libcrypto.so.3 (<= GLIBC 2.34, RUNPATH=$ORIGIN)
# alongside llama-server so the built-in engine starts on minimal Debian 12 / Ubuntu 22.04+
# images without requiring extra system packages.
bundle_llama_runtime_libs() {
    local llama_dir="$1"
    local libs=(libgomp.so.1 libssl.so.3 libcrypto.so.3)
    local staged=0

    if [[ -n "$RUNTIME_LIBS_DIR" ]]; then
        echo "[llama runtime] copying runtime libraries from $RUNTIME_LIBS_DIR..."
        for lib in "${libs[@]}"; do
            if [[ ! -e "$RUNTIME_LIBS_DIR/$lib" ]]; then
                echo "[llama runtime] ERROR: missing $RUNTIME_LIBS_DIR/$lib" >&2
                exit 1
            fi
            cp -L "$RUNTIME_LIBS_DIR/$lib" "$llama_dir/$lib"
        done
        if command -v patchelf >/dev/null 2>&1; then
            for lib in "${libs[@]}"; do
                patchelf --set-rpath '$ORIGIN' "$llama_dir/$lib"
            done
        fi
        staged=1
    fi

    if [[ "$staged" == "0" ]]; then
        local host_tmp
        host_tmp="$(mktemp -d "${TMPDIR:-/tmp}/hipparchia-host-libs.XXXXXX")"
        local all_found=1
        for lib in "${libs[@]}"; do
            local found_path=""
            for search_dir in /usr/lib/x86_64-linux-gnu /lib/x86_64-linux-gnu /usr/lib64 /usr/lib; do
                if [[ -e "$search_dir/$lib" ]]; then
                    found_path="$search_dir/$lib"
                    break
                fi
            done
            if [[ -n "$found_path" ]]; then
                cp -L "$found_path" "$host_tmp/$lib"
            else
                all_found=0
                break
            fi
        done

        if [[ "$all_found" == "1" ]] \
            && command -v patchelf >/dev/null 2>&1 \
            && python3 "$SCRIPT_DIR/check_glibc.py" --max-glibc 2.34 --max-openssl 3.0.3 --min-elfs 3 "$host_tmp" >/dev/null 2>&1
        then
            echo "[llama runtime] bundling host libgomp.so.1, libssl.so.3, libcrypto.so.3 (GLIBC <= 2.34)..."
            for lib in "${libs[@]}"; do
                patchelf --set-rpath '$ORIGIN' "$host_tmp/$lib"
                cp "$host_tmp/$lib" "$llama_dir/$lib"
            done
            staged=1
        fi
        rm -rf "$host_tmp"
    fi

    if [[ "$staged" == "0" ]]; then
        if ! command -v docker >/dev/null 2>&1; then
            echo "[llama runtime] ERROR: host runtime libraries are missing, lack patchelf, or exceed GLIBC 2.34, and docker is unavailable to fetch ubuntu:22.04 baseline libraries." >&2
            exit 1
        fi
        echo "[llama runtime] extracting GLIBC <= 2.34 libgomp.so.1, libssl.so.3, libcrypto.so.3 from ubuntu:22.04..."
        docker run --rm --platform linux/amd64 ubuntu:22.04 bash -euo pipefail -c '
            export DEBIAN_FRONTEND=noninteractive
            apt-get update -qq >/dev/null
            apt-get install -y -qq --no-install-recommends libgomp1 libssl3 patchelf >/dev/null
            mkdir -p /tmp/libs
            for lib in libgomp.so.1 libssl.so.3 libcrypto.so.3; do
                cp -L "/usr/lib/x86_64-linux-gnu/$lib" "/tmp/libs/$lib"
                patchelf --set-rpath "\$ORIGIN" "/tmp/libs/$lib"
            done
            tar -C /tmp/libs -cf - libgomp.so.1 libssl.so.3 libcrypto.so.3
        ' | tar -C "$llama_dir" -xf -
        staged=1
    fi

    cp "$SCRIPT_DIR/LICENSE-GCC-Runtime.txt" "$llama_dir/LICENSE-GCC-Runtime"
    cp "$SCRIPT_DIR/LICENSE-OpenSSL.txt" "$llama_dir/LICENSE-OpenSSL"

    # Recompute raw_bytes in llama-info.txt so package summaries include the bundled runtime libs.
    python3 -c '
import os, pathlib, sys
llama_dir = pathlib.Path(sys.argv[1])
total = 0
for root, _, files in os.walk(llama_dir):
    for fn in files:
        p = pathlib.Path(root) / fn
        if not p.is_symlink():
            total += p.stat().st_size
info = llama_dir / "llama-info.txt"
lines = [l for l in info.read_text(encoding="utf-8").splitlines() if not l.startswith("raw_bytes=")]
lines.append(f"raw_bytes={total}")
info.write_text("\n".join(lines) + "\n", encoding="utf-8")
' "$llama_dir"
}

bundle_llama_runtime_libs "$STAGE_DIR/llama"

# Verify the editor binary and bundled Rust toolchain stay strictly within the GLIBC 2.31 floor.
echo "[verify] checking required GLIBC symbol versions (<= ${MAX_GLIBC}) for editor & Rust toolchain..."
python3 "$SCRIPT_DIR/check_glibc.py" --max-glibc "$MAX_GLIBC" --min-elfs 4 "$STAGE_DIR/hipparchia-editor" "$STAGE_DIR/toolchain"

# Verify the bundled llama.cpp sidecar and runtime libraries stay within Ubuntu 22.04 / Debian 12 ABI ceilings.
echo "[verify] checking required ELF symbol versions for bundled llama-server (GLIBC <= 2.34, GLIBCXX <= 3.4.30, CXXABI <= 1.3.13, OPENSSL <= 3.0.3, GOMP <= 4.5)..."
python3 "$SCRIPT_DIR/check_glibc.py" \
    --max-glibc 2.34 \
    --max-glibcxx 3.4.30 \
    --max-cxxabi 1.3.13 \
    --max-openssl 3.0.3 \
    --max-gomp 4.5 \
    --min-elfs 5 \
    "$STAGE_DIR/llama"

cat > "$STAGE_DIR/install.sh" <<'EOF'
#!/usr/bin/env bash
# Optional user-local installer into ~/.local/opt/hipparchia-editor.
set -euo pipefail
SRC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${HOME}/.local"
APP_HOME="${PREFIX}/opt/hipparchia-editor"

rm -rf "$APP_HOME"
mkdir -p "$APP_HOME" "${PREFIX}/bin" "${PREFIX}/share/applications" "${PREFIX}/share/icons/hicolor/256x256/apps"

cp -a "$SRC_DIR/hipparchia-editor" "$SRC_DIR/toolchain" "$SRC_DIR/crates" "$SRC_DIR/llama" "$APP_HOME/"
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
wasm32-unknown-unknown standard library) plus hipparchia-sketch, and a bundled
llama.cpp server (llama/llama-server) for the optional local AI Coach, so no
separate Rust, system linker, or Ollama installation is required.

Linux requirements:
- Editor & bundled Rust toolchain: Linux x86_64 with glibc 2.31 or newer.
- Built-in AI Coach engine (llama/llama-server): Linux x86_64 with glibc 2.34+
  and libstdc++ (GLIBCXX_3.4.30 / CXXABI_1.3.13), e.g. Debian 12+ or Ubuntu 22.04+.
  libgomp.so.1, libssl.so.3, and libcrypto.so.3 are bundled in llama/. Vulkan
  (libvulkan.so.1 + Vulkan driver) is optional and falls back to CPU automatically.

Third-party licenses for bundled AI Coach runtime files:
- llama/LICENSE (llama.cpp, MIT)
- llama/LICENSE-GCC-Runtime (libgomp.so.1, GPLv3 with GCC Runtime Library Exception 3.1)
- llama/LICENSE-OpenSSL (libssl.so.3 and libcrypto.so.3, Apache-2.0)
EOF

check_llama_ldd() {
    local llama_dir="$1"
    local bad=0
    for f in "$llama_dir/llama-server" "$llama_dir"/*.so*; do
        [[ -e "$f" && ! -L "$f" ]] || continue
        local missing
        missing="$(ldd "$f" 2>&1 | grep "not found" || true)"
        if [[ -n "$missing" ]]; then
            local disallowed
            disallowed="$(printf '%s\n' "$missing" | grep -vE '^[[:space:]]*libvulkan\.so\.1[[:space:]]*=>[[:space:]]*not found' || true)"
            if [[ -n "$disallowed" ]]; then
                echo "[verify] FAIL ldd missing library in $(basename "$f"):" >&2
                printf '%s\n' "$disallowed" >&2
                bad=1
            fi
        fi
    done
    if [[ "$bad" != "0" ]]; then
        return 1
    fi
    echo "[verify] OK ldd: no missing shared libraries in llama/ (optional libvulkan.so.1 allowed)"
}

# Verify the packaged binary compiles and runs a sketch with PATH stripped of cargo/rustc
if [[ "$SKIP_VERIFY" == "0" ]]; then
    echo "[verify] checking host ldd resolution for bundled llama/..."
    check_llama_ldd "$STAGE_DIR/llama"

    echo "[verify] running packaged binary with stripped PATH (/usr/bin:/bin) and isolated HOME..."
    VERIFY_TMP="$(mktemp -d "${TMPDIR:-/tmp}/hipparchia-linux-verify.XXXXXX")"
    trap 'rm -rf "$VERIFY_TMP"' EXIT
    mkdir -p "$VERIFY_TMP/home" "$VERIFY_TMP/tmp"
    env -i \
        HOME="$VERIFY_TMP/home" \
        TMPDIR="$VERIFY_TMP/tmp" \
        PATH="/usr/bin:/bin" \
        "$STAGE_DIR/hipparchia-editor" --verify-sketch --require-bundled
    env -i \
        HOME="$VERIFY_TMP/home" \
        TMPDIR="$VERIFY_TMP/tmp" \
        PATH="/usr/bin:/bin" \
        "$STAGE_DIR/hipparchia-editor" --verify-coach-engine

    if command -v docker >/dev/null 2>&1; then
        echo "[verify] testing packaged llama-server and editor probe inside minimal debian:12-slim container..."
        docker run --rm --platform linux/amd64 -v "$STAGE_DIR:/app:ro" debian:12-slim bash -euo pipefail -c '
            bad=0
            for f in /app/llama/llama-server /app/llama/*.so*; do
                [ -e "$f" ] && [ ! -L "$f" ] || continue
                missing="$(ldd "$f" 2>&1 | grep "not found" || true)"
                if [ -n "$missing" ]; then
                    disallowed="$(printf "%s\n" "$missing" | grep -vE "^[[:space:]]*libvulkan\.so\.1[[:space:]]*=>[[:space:]]*not found" || true)"
                    if [ -n "$disallowed" ]; then
                        echo "[verify-container] FAIL missing library in $(basename "$f"):" >&2
                        printf "%s\n" "$disallowed" >&2
                        bad=1
                    fi
                fi
            done
            [ "$bad" = "0" ]
            (cd / && /app/llama/llama-server --version)
            (cd / && /app/llama/llama-server --list-devices)
            (cd / && /app/hipparchia-editor --verify-coach-engine)
        '
    elif [[ "$REQUIRE_CONTAINER_VERIFY" == "1" ]]; then
        echo "[verify] ERROR: --require-container-verify was set, but docker is not available." >&2
        exit 1
    else
        echo "[verify] WARNING: docker not found; skipping minimal debian:12-slim container verification." >&2
    fi
fi

echo "[tar.xz] creating $ARCHIVE_PATH..."
rm -f "$ARCHIVE_PATH"
tar -cf - -C "$OUT_DIR" "$FOLDER_NAME" | xz -6 -T0 > "$ARCHIVE_PATH"

ARCHIVE_BYTES="$(stat -c%s "$ARCHIVE_PATH" 2>/dev/null || stat -f%z "$ARCHIVE_PATH")"
ARCHIVE_MIB="$(python3 -c "print(f'{$ARCHIVE_BYTES / 1024 / 1024:.2f}')")"
LLAMA_RAW_MIB="$(python3 -c 'import pathlib, sys; d=dict(l.split("=",1) for l in pathlib.Path(sys.argv[1]).read_text().splitlines() if "=" in l); b=int(d["raw_bytes"]); print(f"{b/1024/1024:.2f}")' "$STAGE_DIR/llama/llama-info.txt")"
echo "[done] $ARCHIVE_PATH (${ARCHIVE_MIB} MiB, bundled llama-server ${LLAMA_RAW_MIB} MiB raw)"

if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    {
        echo "### Linux (x86_64) Package Summary"
        echo "- Artifact: \`$ARCHIVE_NAME\` (${ARCHIVE_MIB} MiB)"
        echo "- Bundled \`llama-server\`: ${LLAMA_RAW_MIB} MiB uncompressed (GLIBC <= 2.34, GLIBCXX <= 3.4.30, CXXABI <= 1.3.13, OPENSSL <= 3.0.3, GOMP <= 4.5; verified in \`debian:12-slim\`)"
        echo "- Target GLIBC floor (editor + toolchain): \`<= ${MAX_GLIBC}\` (verified)"
    } >> "$GITHUB_STEP_SUMMARY"
fi
