# Hipparchia Editor Packaging & Release

This directory contains the pinned bundled Rust toolchain manifest, fetch/verification tooling, and platform packaging scripts for Hipparchia Editor installers.

## Bundled Toolchain Layout

Each release artifact ships a minimal Rust toolchain pinned in [`toolchain-manifest.toml`](toolchain-manifest.toml):

- `rustc` (with `rust-lld` / `wasm-ld` for `wasm32-unknown-unknown`)
- `cargo`
- `rust-std` for `wasm32-unknown-unknown` only
- `crates/hipparchia-sketch` (17 KB, zero external dependencies) for fast, fully offline sketch builds

Unused developer components (`rustdoc`, debuggers, host sanitizer runtimes, Windows `.pdb` symbols, man pages, HTML copyright dumps, non-wasm linkers) are stripped at packaging time.

### Platform Bundle Layouts

- **macOS (`.app` inside `.dmg`)**:
  - `Hipparchia Editor.app/Contents/MacOS/hipparchia-editor`
  - `Hipparchia Editor.app/Contents/Resources/toolchain/`
  - `Hipparchia Editor.app/Contents/Resources/crates/hipparchia-sketch/`
  - `Hipparchia Editor.app/Contents/Resources/llama/` (`llama-server`, runtime `.dylib`s, and `LICENSE`)
- **Windows (per-user installer `-setup.exe` + portable `-portable.zip`)**:
  - Per-user Inno Setup installer (`Hipparchia-Editor-<version>-windows-x86_64-setup.exe`, default asset): installs to `%LOCALAPPDATA%\Programs\Hipparchia Editor` with no UAC/admin prompt, registers an HKCU uninstaller in Apps & Features, adds a Start Menu shortcut and an optional Desktop shortcut, and preserves user data (`%APPDATA%\hipparchia-editor` and `%LOCALAPPDATA%\hipparchia-editor`) on uninstall unless opted in.
  - Portable ZIP (`Hipparchia-Editor-<version>-windows-x86_64-portable.zip`) and installed directory layout:
    - `hipparchia-editor.exe`
    - `toolchain/`
    - `crates/hipparchia-sketch/`
    - `llama/` (`llama-server.exe`, runtime `.dll`s, `LICENSE`, and `LICENSE-LLVM-OpenMP`)
- **Linux (`.tar.xz`)**:
  - `hipparchia-editor`
  - `toolchain/`
  - `crates/hipparchia-sketch/`
  - `llama/` (`llama-server`, runtime `.so`s including bundled `libgomp.so.1`, `libssl.so.3`, and `libcrypto.so.3`, plus `LICENSE`, `LICENSE-GCC-Runtime`, and `LICENSE-OpenSSL`)
  - `install.sh` (optional user-local install into `~/.local/opt/hipparchia-editor`)
  - `README.txt` (includes Linux runtime requirements and third-party license list)

`src/toolchain.rs`, `src/compiler.rs`, and `src/coach_sidecar.rs` automatically discover bundled assets before falling back to system `PATH` / `~/.cargo/bin` (for Rust) or external localhost servers (for Coach), and isolate `CARGO_HOME` + pass `--offline` so host Rust setups and offline environments never interfere with bundled builds.

## Bundled `llama-server`

Each release archive also bundles a minimal `llama-server` pinned in [`llama-manifest.toml`](llama-manifest.toml) and assembled by [`fetch_llama.py`](fetch_llama.py) with SHA-256 verification and `llama.cpp`'s MIT `LICENSE`. Unused CLI tools (`llama-cli`, `llama-connect`, `llama-bench`, etc.) are excluded. On macOS, all bundled Mach-O binaries and `.dylib` files inside `Contents/Resources/llama/` are signed inside-out alongside the app.

On Linux, `package_linux.sh` also bundles `libgomp.so.1` (GPLv3 + GCC Runtime Library Exception 3.1 in `llama/LICENSE-GCC-Runtime`) and OpenSSL 3.0 (`libssl.so.3`, `libcrypto.so.3`, Apache-2.0 in `llama/LICENSE-OpenSSL`) built at the Ubuntu 22.04 (`GLIBC <= 2.34`) baseline with `RUNPATH=$ORIGIN`. While `hipparchia-editor` and its bundled Rust toolchain target `GLIBC <= 2.31`, the bundled `llama-server` requires `GLIBC >= 2.34` and `libstdc++` `GLIBCXX_3.4.30` / `CXXABI_1.3.13` (Ubuntu 22.04+ / Debian 12+). `package_linux.sh` enforces these symbol ceilings with `check_glibc.py`, verifies `ldd` reports no missing libraries (except optional `libvulkan.so.1`), and verifies `llama-server --version` and `hipparchia-editor --verify-coach-engine` inside a minimal `debian:12-slim` container.

## Local Packaging

### macOS

```bash
bash crates/hipparchia-editor/packaging/macos/package_macos.sh --out-dir /tmp/hipparchia-dist
```

### Linux

```bash
bash crates/hipparchia-editor/packaging/linux/package_linux.sh --out-dir /tmp/hipparchia-dist
```

### Windows (PowerShell)

```powershell
./crates/hipparchia-editor/packaging/windows/package_windows.ps1 -OutDir C:\temp\hipparchia-dist
```

Every packaging script automatically runs the packaged binary with `--verify-sketch --require-bundled` inside a stripped `PATH` environment (no `cargo`, `rustc`, or `rustup`) to prove end-to-end compilation and `wasmtime` execution using only the bundled toolchain.

## macOS Signing & Notarization Secrets

In `.github/workflows/release.yml`, macOS signing and notarization activate automatically when the following GitHub repository secrets are configured:

| Secret | Required for | Description |
| --- | --- | --- |
| `MACOS_CERT_P12_BASE64` | Signing | Base64-encoded Developer ID Application `.p12` certificate |
| `MACOS_CERT_PASSWORD` | Signing | Password for the `.p12` certificate |
| `MACOS_SIGNING_IDENTITY` | Signing (optional) | Explicit `Developer ID Application: ...` identity (auto-detected from `.p12` if omitted) |
| `APPLE_API_KEY_P8_BASE64` | Notarization (API key) | Base64-encoded App Store Connect API `.p8` key |
| `APPLE_API_KEY_ID` | Notarization (API key) | App Store Connect API Key ID |
| `APPLE_API_ISSUER_ID` | Notarization (API key) | App Store Connect Issuer UUID |
| `APPLE_ID` | Notarization (Apple ID alt.) | Apple ID email (used if API key secrets are unset) |
| `APPLE_APP_SPECIFIC_PASSWORD` | Notarization (Apple ID alt.) | App-specific password for `notarytool` |
| `APPLE_TEAM_ID` | Notarization (Apple ID alt.) | 10-character Apple Developer Team ID |

When signing secrets are absent, the workflow produces ad-hoc/unsigned `.dmg` builds cleanly and notes this in the GitHub Actions job summary.

## Windows Authenticode Code Signing (Optional)

By default, `package_windows.ps1` builds an unsigned Inno Setup installer (`Hipparchia-Editor-<version>-windows-x86_64-setup.exe`), so Windows SmartScreen will show an "Unknown publisher" warning until a Windows code-signing certificate (e.g. Authenticode `.pfx` or Azure Trusted Signing) is configured.

To enable installer signing in `package_windows.ps1` and `.github/workflows/release.yml`, set `WINDOWS_SIGNTOOL_CMD` in the Windows packaging job (for example, `signtool.exe sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /f cert.pfx /p <password> $f`); `package_windows.ps1` automatically forwards it to Inno Setup's `SignTool` (`SignedUninstaller=yes`) via `hipparchia-editor.iss`.

## Auto-Update Manifest & Minisign Secrets

In `.github/workflows/release.yml`, `draft-release` runs `generate_update_manifest.py` to generate a signed `latest.json` (`latest.json.minisig`) and per-asset `.minisig` signatures when the following repository secrets are configured:

| Secret | Required for | Description |
| --- | --- | --- |
| `HIPPARCHIA_UPDATE_SIGNING_KEY` | Update signing | Raw or base64-encoded Ed25519 minisign secret key file (`hipparchia-update.key`) |
| `HIPPARCHIA_UPDATE_SIGNING_PASSWORD` | Update signing (optional) | Passphrase protecting `HIPPARCHIA_UPDATE_SIGNING_KEY` (omit if unencrypted) |

The matching Ed25519 public key is embedded as `UPDATE_PUBLIC_KEY` in `crates/hipparchia-editor/src/updater.rs`. Because current Homebrew and other `minisign` 2.x releases generate post-quantum SLH-DSA keys by default — which the updater (`minisign_verify`, Ed25519) cannot verify — generate keys with the `-E` flag (`minisign -G -E -p hipparchia-update.pub -s hipparchia-update.key`) and verify that the second line of `hipparchia-update.pub` starts with `RW` (a key whose second line does not start with `RW` is the wrong kind). When `HIPPARCHIA_UPDATE_SIGNING_KEY` is not set, all platform installers still build and upload, signing is skipped with a warning, and those releases are not installable by the in-app updater. See [`UPDATE_SIGNING.md`](UPDATE_SIGNING.md) for key generation, `gh secret set` commands, and key rotation.
