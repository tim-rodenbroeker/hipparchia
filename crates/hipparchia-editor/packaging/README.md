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
- **Windows (`.zip`)**:
  - `hipparchia-editor.exe`
  - `toolchain/`
  - `crates/hipparchia-sketch/`
  - `llama/` (`llama-server.exe`, runtime `.dll`s, `LICENSE`, and `LICENSE-LLVM-OpenMP`)
- **Linux (`.tar.xz`)**:
  - `hipparchia-editor`
  - `toolchain/`
  - `crates/hipparchia-sketch/`
  - `llama/` (`llama-server`, runtime `.so`s, and `LICENSE`)
  - `install.sh` (optional user-local install into `~/.local/opt/hipparchia-editor`)

`src/toolchain.rs`, `src/compiler.rs`, and `src/coach_sidecar.rs` automatically discover bundled assets before falling back to system `PATH` / `~/.cargo/bin` (for Rust) or external localhost servers (for Coach), and isolate `CARGO_HOME` + pass `--offline` so host Rust setups and offline environments never interfere with bundled builds.

## Bundled `llama-server`

Each release archive also bundles a minimal `llama-server` pinned in [`llama-manifest.toml`](llama-manifest.toml) and assembled by [`fetch_llama.py`](fetch_llama.py) with SHA-256 verification and `llama.cpp`'s MIT `LICENSE`. Unused CLI tools (`llama-cli`, `llama-connect`, `llama-bench`, etc.) are excluded. On macOS, all bundled Mach-O binaries and `.dylib` files inside `Contents/Resources/llama/` are signed inside-out alongside the app.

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
