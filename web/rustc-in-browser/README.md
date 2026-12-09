# Hipparchia — In-Browser Rust Compiler Experiment (`rustc-in-browser`)

An isolated proof-of-concept that compiles single-file Hipparchia Rust sketches
(using `std` + `hipparchia-sketch`, zero external dependencies) directly to
`wasm32-unknown-unknown` modules **entirely inside the browser**, with no build
server, no `SharedArrayBuffer`, and no COOP/COEP headers.

> **Status:** Working proof + honest feasibility report. Not yet wired into the
> web editor. Large toolchain binaries are **not committed to git** — they are
> fetched and built reproducibly by [`scripts/build-artifacts.sh`](scripts/build-artifacts.sh).

---

## Architecture & Options Researched

| Option Evaluated | Verdict | Why |
| --- | --- | --- |
| **Cranelift-backed `rustc.wasm` (`AngelOnFira/rust@riw-wasm20`) + pure-Rust `riwl` wasm linker** | **Selected** | Real `rustc` (`1.96.0-dev`, Cranelift `0.130.0` + `clif2wasm`) compiled to single-threaded `wasm32-wasip1` (14.2 MB Brotli). Emits relocatable `wasm32-unknown-unknown` `.o` objects in ~80 ms warm. Paired with `riwl` compiled to a 100 KB Brotli `wasm32-unknown-unknown` static linker that caches parsed `std` + `hipparchia-sketch` `.rlib`s in memory and links in ~2.5 ms. |
| LLVM-backed `rustc` in WebAssembly | Rejected | LLVM + `rustc` exceeds hundreds of MB of Wasm and multi-GB memory; requires Wasm threads / `SharedArrayBuffer`. |
| `wasm-ld` / `rust-lld` in WebAssembly (YoWASP / Emscripten) | Rejected as primary linker | ~15–20 MB extra download and re-reads all `.rlib` archives from virtual FS on every link, whereas `riwl_wasm.wasm` is 100 KB Brotli and links against a persistent in-memory `StaticPool` in ~2.5 ms. |
| Miri / Rust interpreter in Wasm | Rejected | Does not emit a runnable `.wasm` module compatible with `hipparchia-host` or the Phase-4 browser core. |

### Pipeline Inside the Web Worker (`public/worker.js`)

1. **Startup (once per tab, cached by HTTP cache):**
   - Fetch `dist/rustc.wasm`, `dist/sysroot.bundle`, and `dist/riwl_wasm.wasm` in parallel.
   - `WebAssembly.compile` both compiler and linker modules.
   - Unpack `sysroot.bundle` (`HPBR1` container):
     - Mount trimmed `wasm32-unknown-unknown` `.rmeta` files + precompiled `libhipparchia_sketch.rlib` into an in-memory WASI VFS (`@bjorn3/browser_wasi_shim`).
     - Load `allocator_shim.o`, `libhipparchia_sketch.rlib`, and trimmed `std` `.rlib` archives **once** into `riwl_wasm.wasm`'s persistent `StaticPool`.
2. **Per-sketch compile (user clicks *Compile to .wasm* or presses `⌘/Ctrl+Enter`):**
   - Instantiate a fresh `rustc.wasm` with `CLIF2WASM_OBJECT=1` and run:
     ```text
     rustc --sysroot /sysroot --edition 2021 --crate-type bin \
           --target wasm32-unknown-unknown -Cpanic=abort --emit=obj \
           --extern hipparchia=/hipparchia/libhipparchia_sketch.rlib \
           /work/<sketch>.rs -o /work/sketch.o
     ```
   - Pass the emitted relocatable object `sketch.o` (~51–56 KB) into `riwl_wasm.wasm` (`link_sketch_object`), exporting `main`, `hp_setup`, `hp_draw` and `memory` with `allow_undefined: false` (all imports must come from `"hipparchia"`).
   - Return the final `.wasm` binary (~434–438 KB) to the main thread for download and browser `WebAssembly.validate` + smoke execution.

---

## Pinned Versions & Rebuilding Artifacts

All upstream artifacts are pinned by URL and SHA-256 inside
[`scripts/build-artifacts.sh`](scripts/build-artifacts.sh):

| Component | Pinned Version / Source | SHA-256 | License |
| --- | --- | --- | --- |
| `rustc.wasm` | `rustc 1.96.0-dev` (Cranelift `0.130.0` + `clif2wasm`), `AngelOnFira/rust@riw-wasm20` commit `cc6954e02cb99b83a66805a51717c6920915113a` (upstream base `e6b64a2f`), release [`AngelOnFira/wasm-rustc@artifacts-test-7`](https://github.com/AngelOnFira/wasm-rustc/releases/tag/artifacts-test-7) | `a96f6d53afff3c95d6387def27f6ddb53a02575679dc6c981d60797c32dcd022` (`rustc-wasm.tar.zst`) | MIT OR Apache-2.0 (`rustc` / Cranelift) + MIT (`clif2wasm`) |
| `rust-std` (`wasm32-unknown-unknown`) | Official `rust-std-nightly-2026-04-02-wasm32-unknown-unknown.tar.xz` (commit `7e46c5f6f`, matching `rustc_metadata` schema) | `ab3b0ef853d797f78bd262c4fe4ff4f97ce46ff3e432fb9f438e76fe5034b759` | MIT OR Apache-2.0 |
| `@bjorn3/browser_wasi_shim` | `0.4.2` (npm tarball) | `9c0281520d0e99f027ec7c1c79b4036c0f8168ed9bf98aba19db4737a1333782` | MIT OR Apache-2.0 |
| `riwl_wasm.wasm` | Built locally from [`linker/`](linker/) (adapted from `riwl` in `AngelOnFira/rust@riw-wasm20`) | Built from source | MIT (`linker/LICENSE-RIWL`), deps `wasmparser`/`anyhow` (Apache-2.0 / MIT) |

### Requirements

- `curl`, `tar`, `zstd`, `xz`, `python3`, `node` (>= 20)
- `cargo` with the `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`)

### Build & Run Locally

```bash
# 1. Download pinned artifacts, precompile hipparchia-sketch.rlib, build riwl_wasm.wasm, pack sysroot.bundle
./web/rustc-in-browser/scripts/build-artifacts.sh

# 2. Serve the demo (supports Brotli/Gzip, intentionally omits COOP/COEP)
node ./web/rustc-in-browser/scripts/serve.mjs
# Open http://127.0.0.1:4173/
```

> Tip: Set `CARGO_TARGET_DIR` (e.g. `CARGO_TARGET_DIR=$HOME/Library/Caches/hipparchia-shared-target`)
> before running `build-artifacts.sh` or `verify` to keep Cargo build outputs out
> of per-worktree `target/` directories.

### Native Frame-Parity Verification (`hipparchia-host`)

Because the Phase-4 web runtime (`fm/hipparchia-web`) is not yet on `main`,
produced `.wasm` binaries are verified natively through `hipparchia-host`
(Wasmtime + wgpu/Metal) and compared pixel-for-pixel against desktop `rustc`:

```bash
cargo test --manifest-path web/rustc-in-browser/verify/Cargo.toml -- --nocapture
```

You can also compile any single sketch from the CLI using the exact same
`dist/{rustc.wasm,sysroot.bundle,riwl_wasm.wasm}` artifacts and verify a
downloaded `.wasm` file directly:

```bash
node ./web/rustc-in-browser/scripts/compile-cli.mjs examples/rectangle.rs /tmp/rectangle.wasm
cargo run --manifest-path web/rustc-in-browser/verify/Cargo.toml -- --verify-wasm rectangle /tmp/rectangle.wasm 3
```

---

## Measurements (Measured on Apple M4 Pro, 24 GB RAM, macOS 26.2, Chrome 158)

### 1. First Download Size

Verified both offline (`dist/manifest.json`) and live in Chrome DevTools Network
panel (`Content-Encoding: br` from `serve.mjs`):

| Asset | Uncompressed | Gzip (`-9`) | Brotli (`q=6`) | Zstd (`-19`) |
| --- | ---: | ---: | ---: | ---: |
| `dist/rustc.wasm` | 87.87 MB | 19.85 MB | 14.22 MB | 12.21 MB |
| `dist/sysroot.bundle` | 84.71 MB | 28.58 MB | 23.25 MB | 22.31 MB |
| `dist/riwl_wasm.wasm` | 0.35 MB | 0.11 MB | 0.10 MB | 0.10 MB |
| **Wasm + Sysroot Total** | **172.94 MB** | **48.54 MB** | **37.56 MB** | **34.62 MB** |
| App JS/HTML + `browser_wasi_shim` JS | ~0.07 MB | ~0.02 MB | ~0.02 MB | ~0.02 MB |

### 2. Initialization & Compile Times in Chrome

- **Worker startup (local loopback, Brotli):** **402–498 ms** total
  (`downloadMs` 336–403 ms, `WebAssembly.compile` 45–57 ms, sysroot unpack +
  `riwl` StaticPool init 21–39 ms). On real-world broadband, first-load time is
  dominated by the **37.56 MB Brotli** download (~3 s on 100 Mbps, ~15 s on
  20 Mbps), after which browser caching eliminates the download.
- **Cold vs Warm compile + link times:**

| Sketch | Lines | Run | `rustc.wasm` | `riwl_wasm` | **Total** | `.o` size | `.wasm` size |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |
| `rectangle.rs` (small) | 29 | Cold (1st) | 376.1 ms | 5.2 ms | **381.8 ms** | 51.1 KB | 433.6 KB |
| `rectangle.rs` (small) | 29 | Warm (3 runs) | 77.9–87.5 ms | 2.8–3.4 ms | **81.1–91.0 ms** (med 83.1 ms) | 51.1 KB | 433.6 KB |
| `grid_modulo.rs` (larger) | 88 | Cold (1st) | 355.6 ms | 5.0 ms | **361.0 ms** | 55.7 KB | 436.0 KB |
| `grid_modulo.rs` (larger) | 88 | Warm (4 runs) | 76.2–87.8 ms | 2.4–2.8 ms | **78.6–90.5 ms** (med 87.9 ms) | 55.7 KB | 436.0 KB |
| `transform.rs` | 39 | Warm | 77.6 ms | 3.0 ms | **80.9 ms** | 51.5 KB | 437.9 KB |
| `circular_spiral.rs` | 55 | Warm | 81.4 ms | 2.6 ms | **84.1 ms** | 54.0 KB | 434.6 KB |
| `scenes.rs` | 77 | Warm | 92.3 ms | 2.6 ms | **95.2 ms** | 55.0 KB | 435.9 KB |
| `dither.rs` | 37 | Warm | 93.4 ms | 2.6 ms | **96.1 ms** | 53.1 KB | 434.8 KB |
| Type error (`E0308`) | 10 | Warm | 37.3–39.5 ms | 0.0 ms | **37.3–39.7 ms** | — | — |

Cold runs (~360–380 ms) reflect V8 tiering up `rustc.wasm` from Liftoff to
TurboFan on the first invocation; every subsequent compile in the same Worker
completes in **~80–95 ms** (faster than a typical desktop `cargo build` invocation).

### 3. Memory Usage in Chrome

| Measurement | Size | Notes |
| --- | ---: | --- |
| `rustc.wasm` linear memory (per compile) | **82.0 MiB** (85.98 MB) | Fresh instance per compile; eligible for GC immediately after `.o` extraction. Error path uses ~76.4 MiB. |
| `riwl_wasm.wasm` linear memory (persistent) | **8.56 MiB** (8.98 MB) | Holds pre-parsed `std` + `hipparchia-sketch` `StaticPool`. |
| Main-thread JS heap (`usedJSHeapSize`) | **~7.7 MB** | UI + smoke-test runner only. |
| Chrome renderer + Worker process RSS | **~518 MiB steady** / **~765–796 MiB peak** | Measured via `ps` on macOS during load + compile (includes V8 JIT code for 88 MB `rustc.wasm` + 85 MB sysroot bundle + active 82 MiB linear memory). |
| Compiled sketch guest memory | **1.15 MB** (18 Wasm pages) | Includes 1 MiB stack (`stack_size: 1 << 20`). |

### 4. Browser Requirements

- **WASI shim:** `@bjorn3/browser_wasi_shim@0.4.2` (pure JS, no polyfill extensions).
- **COOP / COEP / `SharedArrayBuffer`:** **Not required.** Verified with `self.crossOriginIsolated === false` — works on any standard static host (GitHub Pages, Netlify, Cloudflare Pages, S3) without cross-origin isolation restrictions.
- **Threads:** **Not required.** Single-threaded Wasm inside a standard ES Module Web Worker (`new Worker("./worker.js", { type: "module" })`).
- **Browser APIs:** Standard WebAssembly MVP, `BigInt`, ES Module Workers, Fetch Streams, `Blob`/`URL.createObjectURL`.

### 5. Parity Verification Results

- **Byte-for-byte determinism:** Every one of the 6 examples compiled in Chrome
  produced the exact same SHA-256 as `scripts/compile-cli.mjs`.
- **Pixel-for-pixel rendering parity (`hipparchia-host` vs desktop `rustc 1.96.0`):**
  - `rectangle` (3 frames): **0 differing pixels, max channel delta = 0**
  - `transform` (5 frames): **0 differing pixels, max channel delta = 0**
  - `dither` (5 frames): **0 differing pixels, max channel delta = 0**
  - `circular_spiral` (3 frames): **0 differing pixels, max channel delta = 0**
  - `scenes` (5 frames): **0 differing pixels, max channel delta = 0**
- **Browser ABI check:** Every produced `.wasm` passes `WebAssembly.validate`,
  exports `[memory, main, hp_setup, hp_draw]`, imports strictly from
  `"hipparchia"` (40 functions, 0 WASI/env imports), and executes `main()` +
  `hp_setup()` + `hp_draw()` with zero traps.

### 6. Disk Usage

- **Committed in git (`web/rustc-in-browser/`):** ~240 KB of source/scripts (no binaries, no Git LFS).
- **Local generated artifacts (`cache/` + `dist/`, gitignored):** 202 MB total (37 MB download cache + 165 MB uncompressed `dist/`).
- **Per-copy Cargo `target/` directories:** 0 B when `CARGO_TARGET_DIR` is set to a shared cache directory.

---

## Main Risks & Honest Caveats

1. **Experimental upstream compiler fork (`AngelOnFira/rust@riw-wasm20`):**
   `rustc.wasm` comes from a community fork's pre-release artifact (`artifacts-test-7`), not an official `rust-lang` release channel. For production use, Hipparchia should mirror the pinned 16 MB `rustc-wasm.tar.zst` (or build the fork in Hipparchia's own CI) until upstream `rustc_codegen_cranelift` supports `wasm32` object emission + `wasm32-wasip1` host builds natively.
2. **Sysroot metadata/hash pinning:**
   `scripts/build-artifacts.sh` patches two byte-level invariants in official `nightly-2026-04-02` `rust-std` archives (the `rustc 1.96.0-dev` version header and the 13-byte `___rustc` allocator symbol hash). Bumping `rustc.wasm` requires pairing it with a `rust-std` nightly that shares the exact `rustc_metadata` schema (or compiling `std` from source with `rustc.wasm`).
3. **Custom static linker (`riwl`) surface area:**
   `riwl` (~1,500 LOC) is much smaller and faster than `wasm-ld`, and handles all Hipparchia sketches + `std`, but exotic Rust features (inline asm, unusual relocations, LTO, debuginfo, C FFI) may hit unimplemented edges in `clif2wasm` or `riwl`.
4. **Unoptimized guest codegen & binary size:**
   `clif2wasm` emits unoptimized code (~434 KB per sketch, mostly `std` panic/formatting machinery linked in). This is negligible for 128×128 Hipparchia sketches, though CPU-heavy inner loops will run slower than LLVM `-O` builds.
5. **First-visit download & mobile memory:**
   **37.56 MB Brotli** is fine on desktop broadband (especially with immutable CDN caching + Cache API / IndexedDB), and **~520–800 MiB renderer RSS** is fine on desktop browsers, but mobile Safari / low-RAM phones may evict or OOM the tab.
6. **Single-file + precompiled crates only:**
   Because there is no Cargo resolver or proc-macro runner in the browser, sketches are limited to `std` + `hipparchia-sketch` (and any other crates we explicitly precompile into `sysroot.bundle`). This fits Hipparchia's single-file sketch model well, but rules out arbitrary crates.io dependencies.
