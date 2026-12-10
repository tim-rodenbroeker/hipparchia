#!/usr/bin/env bash
# Package Hipparchia Editor as a macOS .app bundle inside a compressed .dmg,
# bundling the pinned minimal Rust wasm32 toolchain and crates/hipparchia-sketch.
#
# Optional signing & notarization via environment variables (GitHub Secrets):
#   Code signing:
#     MACOS_CERT_P12_BASE64   - Base64-encoded Developer ID Application .p12
#     MACOS_CERT_PASSWORD     - Password for the .p12 certificate
#     MACOS_SIGNING_IDENTITY  - Optional explicit codesign identity (auto-detected if omitted)
#   Notarization (choose either App Store Connect API key OR Apple ID):
#     APPLE_API_KEY_P8_BASE64, APPLE_API_KEY_ID, APPLE_API_ISSUER_ID
#     OR
#     APPLE_ID, APPLE_APP_SPECIFIC_PASSWORD, APPLE_TEAM_ID
#
# When signing secrets are absent, produces an ad-hoc/unsigned build cleanly.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PACKAGING_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$PACKAGING_DIR/../../.." && pwd)"

TARGET=""
VERSION=""
BIN_PATH=""
OUT_DIR=""
CACHE_DIR=""
SKIP_DMG=0
SKIP_VERIFY=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --target) TARGET="$2"; shift 2 ;;
        --version) VERSION="$2"; shift 2 ;;
        --bin) BIN_PATH="$2"; shift 2 ;;
        --out-dir) OUT_DIR="$2"; shift 2 ;;
        --cache-dir) CACHE_DIR="$2"; shift 2 ;;
        --skip-dmg) SKIP_DMG=1; shift ;;
        --skip-verify) SKIP_VERIFY=1; shift ;;
        *) echo "Unknown argument: $1" >&2; exit 2 ;;
    esac
done

if [[ -z "$TARGET" ]]; then
    case "$(uname -m)" in
        arm64) TARGET="aarch64-apple-darwin" ;;
        x86_64) TARGET="x86_64-apple-darwin" ;;
        *) echo "Unsupported host arch: $(uname -m)" >&2; exit 1 ;;
    esac
fi

case "$TARGET" in
    aarch64-apple-darwin) ARCH_LABEL="arm64" ;;
    x86_64-apple-darwin) ARCH_LABEL="x86_64" ;;
    *) echo "Unsupported macOS target: $TARGET" >&2; exit 1 ;;
esac

if [[ -z "$VERSION" ]]; then
    VERSION="$(python3 -c 'import tomllib, pathlib; print(tomllib.loads(pathlib.Path("'"$REPO_ROOT"'/crates/hipparchia-editor/Cargo.toml").read_text())["package"]["version"])')"
fi
SHORT_VERSION="${VERSION#v}"
SHORT_VERSION="${SHORT_VERSION%%-*}"

if [[ -z "$OUT_DIR" ]]; then
    OUT_DIR="$REPO_ROOT/target/dist/macos-$ARCH_LABEL"
fi
mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

if [[ -z "$BIN_PATH" ]]; then
    echo "[build] cargo build --release -p hipparchia-editor --target $TARGET"
    cargo build --manifest-path "$REPO_ROOT/Cargo.toml" --release -p hipparchia-editor --target "$TARGET"
    BIN_PATH="$REPO_ROOT/target/$TARGET/release/hipparchia-editor"
fi

if [[ ! -f "$BIN_PATH" ]]; then
    echo "Editor binary not found at $BIN_PATH" >&2
    exit 1
fi

APP_NAME="Hipparchia Editor.app"
APP_DIR="$OUT_DIR/$APP_NAME"
DMG_NAME="Hipparchia-Editor-${VERSION}-macos-${ARCH_LABEL}.dmg"
DMG_PATH="$OUT_DIR/$DMG_NAME"

WORK_TMP="$(mktemp -d "${TMPDIR:-/tmp}/hipparchia-macos-pkg.XXXXXX")"
KEYCHAIN_PATH=""
cleanup() {
    if [[ -n "$KEYCHAIN_PATH" && -f "$KEYCHAIN_PATH" ]]; then
        security delete-keychain "$KEYCHAIN_PATH" >/dev/null 2>&1 || true
    fi
    rm -rf "$WORK_TMP"
}
trap cleanup EXIT

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$BIN_PATH" "$APP_DIR/Contents/MacOS/hipparchia-editor"
chmod 755 "$APP_DIR/Contents/MacOS/hipparchia-editor"

# Render Info.plist
sed \
    -e "s/@VERSION@/${VERSION#v}/g" \
    -e "s/@SHORT_VERSION@/${SHORT_VERSION}/g" \
    "$SCRIPT_DIR/Info.plist.in" > "$APP_DIR/Contents/Info.plist"

# Generate AppIcon.icns
python3 "$PACKAGING_DIR/make_icon.py" --icns "$APP_DIR/Contents/Resources/AppIcon.icns"

# Fetch, verify, and assemble minimal Rust toolchain + crates/hipparchia-sketch.
# Keep the download cache outside the .app bundle so codesign does not treat
# Contents/.toolchain-cache as a nested bundle subcomponent and the raw archives
# are not packaged into the .dmg.
if [[ -z "$CACHE_DIR" ]]; then
    CACHE_DIR="$OUT_DIR/.toolchain-cache"
fi
FETCH_ARGS=(--host "$TARGET" --dest "$APP_DIR/Contents/Resources" --cache-dir "$CACHE_DIR")
python3 "$PACKAGING_DIR/fetch_toolchain.py" "${FETCH_ARGS[@]}"

# Fetch, verify, and assemble bundled llama-server + runtime dylibs + MIT LICENSE.
python3 "$PACKAGING_DIR/fetch_llama.py" --host "$TARGET" --dest "$APP_DIR/Contents/Resources" --cache-dir "$CACHE_DIR"

# Strip extended attributes before signing
xattr -cr "$APP_DIR"

# Determine signing & notarization mode
SIGNING_STATUS="unsigned (ad-hoc)"
NOTARIZATION_STATUS="skipped (unsigned)"
HAS_SIGNING_SECRETS=0
if [[ -n "${MACOS_CERT_P12_BASE64:-}" && -n "${MACOS_CERT_PASSWORD:-}" ]]; then
    HAS_SIGNING_SECRETS=1
fi

sign_macho_inside_out() {
    local identity="$1"
    local hardened="$2" # 1 for Developer ID, 0 for ad-hoc

    local base_flags=(--force --sign "$identity")
    if [[ "$hardened" == "1" ]]; then
        base_flags+=(--options runtime --timestamp)
    fi

    # Collect all Mach-O files under Contents/Resources/toolchain and Contents/Resources/llama
    local dylibs=()
    local bins=()
    while IFS= read -r -d '' f; do
        if file -b "$f" | grep -q "Mach-O"; then
            if [[ "$f" == *.dylib ]]; then
                dylibs+=("$f")
            else
                bins+=("$f")
            fi
        fi
    done < <(find "$APP_DIR/Contents/Resources/toolchain" "$APP_DIR/Contents/Resources/llama" -type f ! -type l -print0)

    echo "[codesign] signing ${#dylibs[@]} dylib(s) and ${#bins[@]} executable(s) inside toolchain & llama..."
    for f in "${dylibs[@]}"; do
        codesign "${base_flags[@]}" "$f"
    done
    for f in "${bins[@]}"; do
        codesign "${base_flags[@]}" "$f"
    done

    echo "[codesign] signing main executable and app bundle..."
    if [[ "$hardened" == "1" ]]; then
        codesign "${base_flags[@]}" --entitlements "$SCRIPT_DIR/entitlements.plist" "$APP_DIR/Contents/MacOS/hipparchia-editor"
        codesign "${base_flags[@]}" --entitlements "$SCRIPT_DIR/entitlements.plist" "$APP_DIR"
    else
        codesign "${base_flags[@]}" "$APP_DIR/Contents/MacOS/hipparchia-editor"
        codesign "${base_flags[@]}" "$APP_DIR"
    fi

    codesign --verify --deep --strict --verbose=2 "$APP_DIR"
}

SIGNING_IDENTITY=""
if [[ "$HAS_SIGNING_SECRETS" == "1" ]]; then
    echo "[codesign] importing Developer ID certificate into temporary keychain..."
    KEYCHAIN_PATH="$WORK_TMP/hipparchia-signing.keychain-db"
    KEYCHAIN_PASS="$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 32 || echo "hipparchia-ephemeral-keychain")"
    CERT_P12="$WORK_TMP/certificate.p12"
    printf '%s' "$MACOS_CERT_P12_BASE64" | base64 --decode > "$CERT_P12"

    security create-keychain -p "$KEYCHAIN_PASS" "$KEYCHAIN_PATH"
    security set-keychain-settings -lut 21600 "$KEYCHAIN_PATH"
    security unlock-keychain -p "$KEYCHAIN_PASS" "$KEYCHAIN_PATH"

    # Prepend temp keychain while preserving existing search list.
    EXISTING_KEYCHAINS=()
    while IFS= read -r kc; do
        kc="${kc#"${kc%%[![:space:]]*}"}"
        kc="${kc%\"}"
        kc="${kc#\"}"
        [[ -n "$kc" ]] && EXISTING_KEYCHAINS+=("$kc")
    done < <(security list-keychains -d user)
    security list-keychains -d user -s "$KEYCHAIN_PATH" "${EXISTING_KEYCHAINS[@]}"

    security import "$CERT_P12" -P "$MACOS_CERT_PASSWORD" -A -t cert -f pkcs12 -k "$KEYCHAIN_PATH"
    security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$KEYCHAIN_PASS" "$KEYCHAIN_PATH" >/dev/null

    if [[ -n "${MACOS_SIGNING_IDENTITY:-}" ]]; then
        SIGNING_IDENTITY="$MACOS_SIGNING_IDENTITY"
    else
        SIGNING_IDENTITY="$(security find-identity -v -p codesigning "$KEYCHAIN_PATH" | awk -F'"' '/Developer ID Application:/ { print $2; exit }')"
    fi

    if [[ -z "$SIGNING_IDENTITY" ]]; then
        echo "Failed to find a 'Developer ID Application' signing identity in imported certificate." >&2
        exit 1
    fi

    echo "[codesign] using identity: $SIGNING_IDENTITY"
    sign_macho_inside_out "$SIGNING_IDENTITY" 1
    SIGNING_STATUS="signed ($SIGNING_IDENTITY, hardened runtime)"
else
    echo "[codesign] MACOS_CERT_P12_BASE64 / MACOS_CERT_PASSWORD not set; applying ad-hoc signature (unsigned build)"
    sign_macho_inside_out "-" 0
fi

# Verify the packaged .app compiles and runs a sketch with PATH stripped of cargo/rustc
if [[ "$SKIP_VERIFY" == "0" ]]; then
    CAN_EXEC=1
    if [[ "$TARGET" == "x86_64-apple-darwin" && "$(uname -m)" == "arm64" ]]; then
        if ! arch -x86_64 /usr/bin/true >/dev/null 2>&1; then
            echo "[verify] Rosetta 2 not installed on this arm64 host; skipping execution smoke test for x86_64 bundle"
            CAN_EXEC=0
        fi
    fi

    if [[ "$CAN_EXEC" == "1" ]]; then
        echo "[verify] running packaged app with stripped PATH (/usr/bin:/bin) and isolated HOME..."
        VERIFY_HOME="$WORK_TMP/verify-home"
        VERIFY_TMP="$WORK_TMP/verify-tmp"
        mkdir -p "$VERIFY_HOME" "$VERIFY_TMP"
        env -i \
            HOME="$VERIFY_HOME" \
            TMPDIR="$VERIFY_TMP" \
            PATH="/usr/bin:/bin" \
            "$APP_DIR/Contents/MacOS/hipparchia-editor" --verify-sketch --require-bundled
    else
        echo "[verify] checking Mach-O architecture of packaged binary:"
        lipo -archs "$APP_DIR/Contents/MacOS/hipparchia-editor"
    fi
fi

# Package into compressed .dmg
if [[ "$SKIP_DMG" == "0" ]]; then
    echo "[dmg] creating $DMG_PATH..."
    DMG_STAGE="$WORK_TMP/dmg-stage"
    mkdir -p "$DMG_STAGE"
    cp -R "$APP_DIR" "$DMG_STAGE/$APP_NAME"
    ln -s /Applications "$DMG_STAGE/Applications"

    rm -f "$DMG_PATH"
    hdiutil create \
        -volname "Hipparchia Editor" \
        -srcfolder "$DMG_STAGE" \
        -ov \
        -format ULMO \
        "$DMG_PATH"

    if [[ "$HAS_SIGNING_SECRETS" == "1" ]]; then
        echo "[codesign] signing DMG..."
        codesign --force --sign "$SIGNING_IDENTITY" --timestamp --verbose=2 "$DMG_PATH"
        codesign --verify --verbose=2 "$DMG_PATH"

        # Notarize if API key or Apple ID credentials are available
        if [[ -n "${APPLE_API_KEY_P8_BASE64:-}" && -n "${APPLE_API_KEY_ID:-}" && -n "${APPLE_API_ISSUER_ID:-}" ]]; then
            echo "[notarize] submitting DMG via App Store Connect API key..."
            API_KEY_FILE="$WORK_TMP/AuthKey.p8"
            printf '%s' "$APPLE_API_KEY_P8_BASE64" | base64 --decode > "$API_KEY_FILE"
            xcrun notarytool submit "$DMG_PATH" \
                --key "$API_KEY_FILE" \
                --key-id "$APPLE_API_KEY_ID" \
                --issuer "$APPLE_API_ISSUER_ID" \
                --wait
            xcrun stapler staple "$DMG_PATH"
            xcrun stapler validate "$DMG_PATH"
            NOTARIZATION_STATUS="notarized and stapled (API key)"
        elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_APP_SPECIFIC_PASSWORD:-}" && -n "${APPLE_TEAM_ID:-}" ]]; then
            echo "[notarize] submitting DMG via Apple ID..."
            xcrun notarytool submit "$DMG_PATH" \
                --apple-id "$APPLE_ID" \
                --password "$APPLE_APP_SPECIFIC_PASSWORD" \
                --team-id "$APPLE_TEAM_ID" \
                --wait
            xcrun stapler staple "$DMG_PATH"
            xcrun stapler validate "$DMG_PATH"
            NOTARIZATION_STATUS="notarized and stapled (Apple ID)"
        else
            echo "[notarize] Apple notarization secrets not set; skipping notarization"
            NOTARIZATION_STATUS="skipped (notarization secrets absent)"
        fi
    fi

    DMG_BYTES="$(stat -f%z "$DMG_PATH")"
    DMG_MIB="$(python3 -c "print(f'{$DMG_BYTES / 1024 / 1024:.2f}')")"
    LLAMA_RAW_MIB="$(python3 -c 'import pathlib, sys; d=dict(l.split("=",1) for l in pathlib.Path(sys.argv[1]).read_text().splitlines() if "=" in l); b=int(d["raw_bytes"]); print(f"{b/1024/1024:.2f}")' "$APP_DIR/Contents/Resources/llama/llama-info.txt")"
    echo "[done] $DMG_PATH (${DMG_MIB} MiB, bundled llama-server ${LLAMA_RAW_MIB} MiB raw)"
    echo "  signing:      $SIGNING_STATUS"
    echo "  notarization: $NOTARIZATION_STATUS"

    if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
        {
            echo "### macOS ($ARCH_LABEL) Package Summary"
            echo "- Artifact: \`$DMG_NAME\` (${DMG_MIB} MiB)"
            echo "- Bundled \`llama-server\`: ${LLAMA_RAW_MIB} MiB uncompressed"
            echo "- Code signing: $SIGNING_STATUS"
            echo "- Notarization: $NOTARIZATION_STATUS"
        } >> "$GITHUB_STEP_SUMMARY"
    fi
fi
