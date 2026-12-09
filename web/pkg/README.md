# `hipparchia-wasm`

WebAssembly (`wasm-bindgen`) bindings for `hipparchia-core` plus the TypeScript
glue layer (`WebSketchRunner`) that links Rust sketches compiled against
`hipparchia-sketch` (`wasm32-unknown-unknown`) directly to the core running in
the browser.

## Architecture

- **`wasm/`** — `wasm-pack` output (`hipparchia_wasm_bg.wasm`, JS glue, `.d.ts`)
  exposing `HipparchiaCore` (full drawing Context API, WebGPU offscreen
  rasterization with automatic CPU raster fallback, post-process dithering,
  in-memory image registration) and `GifRecorder` (in-memory GIF89a encoding).
- **`dist/`** (compiled from `src/`) — TypeScript glue layer (`WebSketchRunner`,
  `createHipparchiaImports`, `initHipparchia`) implementing the `"hipparchia"`
  Wasm ABI so any `.wasm` sketch built by `hipparchia-editor` / `hipparchia-sketch`
  runs unchanged in the browser.

## Usage

```ts
import { loadSketch } from "hipparchia-wasm";

// `wasmBytes` can come from fetch(), a build server, or in-browser rustc.
const wasmBytes = await fetch("./sketches/circular_spiral.wasm").then((r) =>
  r.arrayBuffer(),
);
const runner = await loadSketch(wasmBytes, { preferWebGpu: true });

// Render one frame (128x128 RGBA8 pixels)
const frame = await runner.step();

// Export an animated GIF in the browser (GIF89a bytes)
const gifBytes = await runner.exportGif();
```

## Rebuilding

From the repository root:

```bash
./web/build.sh
```
