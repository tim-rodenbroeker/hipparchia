# Self-Hosted WebLLM Models (Gemma 4 E4B & E2B 8K)

The Web Editor's local AI Coach uses [`@mlc-ai/web-llm@0.2.89`](https://www.npmjs.com/package/@mlc-ai/web-llm/v/0.2.89). Its prebuilt catalog caps Gemma 4 E2B at a 4,096-token context window and does not include Gemma 4 E4B. This document records the exact pinned toolchain, commands, and hosting layout used to build **Gemma 4 E4B (8K)** and **Gemma 4 E2B (8K)** for `@mlc-ai/web-llm@0.2.89`, so the models can be reproduced or rebuilt whenever WebLLM updates.

## Hosted Models Configuration

The hosting base URL is configured in a single constant in `web/editor/src/coach.ts`:

```ts
export const SELF_HOSTED_WEBLLM_BASE_URL = "https://huggingface.co/FelixMartinez";
```

This currently resolves to the two public Hugging Face repositories:

- `https://huggingface.co/FelixMartinez/gemma-4-E4B-it-q4f16_1-MLC` (default for new users)
- `https://huggingface.co/FelixMartinez/gemma-4-E2B-it-q4f16_1-8k-MLC` (lighter 8K option, listed right after E4B)

Users who already selected another model keep their saved selection.

To move the models to an organization account or another static host (e.g. Cloudflare R2, S3, or Nginx), update `SELF_HOSTED_WEBLLM_BASE_URL` and rebuild the TypeScript output (`npx tsc -p web/editor/tsconfig.json`). Setting `SELF_HOSTED_WEBLLM_BASE_URL = ""` hides the hosted Gemma 4 entries and falls back to the prebuilt WebLLM default.

### Local Testing Override (localhost only)

On `localhost` / `127.0.0.1` / `[::1]` only, you can point the editor at a local CORS-enabled static server without editing source files:

- Query parameter: `http://127.0.0.1:4174/editor/?coach_models_url=http://127.0.0.1:4199` (`?coach_models_url=off` disables any saved override)
- Or `localStorage`: `localStorage.setItem("hipparchia.webEditor.v1.coachModelsUrl", "http://127.0.0.1:4199")`

Both overrides are ignored outside localhost.

## Hosting Requirements

WebLLM `0.2.89`'s `cleanModelUrl()` always appends `/resolve/main/` to `modelRecord.model` unless the URL already contains `/resolve/<ref>/`. Placing all weight shards, JSON configs, tokenizer files, and the compiled `.wasm` library under `<model_id>/resolve/main/` works identically on both Hugging Face (`SELF_HOSTED_WEBLLM_BASE_URL = "https://huggingface.co/<org>"`) and static object storage / CDNs (Cloudflare R2, S3, Nginx, etc.):

```text
<base_url>/
├── gemma-4-E4B-it-q4f16_1-MLC/
│   └── resolve/main/
│       ├── gemma-4-E4B-it-q4f16_1_cs512-webgpu.wasm
│       ├── mlc-chat-config.json
│       ├── mlc-model-manifest.json
│       ├── tensor-cache.json
│       ├── tokenizer.json
│       ├── tokenizer_config.json
│       └── params_shard_0.bin .. params_shard_139.bin
└── gemma-4-E2B-it-q4f16_1-8k-MLC/
    └── resolve/main/
        ├── gemma-4-E2B-it-q4f16_1_cs512-webgpu.wasm
        ├── mlc-chat-config.json
        ├── mlc-model-manifest.json
        ├── tensor-cache.json
        ├── tokenizer.json
        ├── tokenizer_config.json
        └── params_shard_0.bin .. params_shard_83.bin
```

Required HTTP headers on the static host:

- `Access-Control-Allow-Origin: *` (or the editor origin)
- `Access-Control-Allow-Methods: GET, HEAD, OPTIONS`
- `Content-Type: application/wasm` for `.wasm` files (optional `Accept-Ranges: bytes`)

Artifact footprint (`q4f16_1`, 8K context, `prefill_chunk_size=512`):

| Model | Files | Total Size | `.wasm` Size | Max Storage Buffer |
|---|---:|---:|---:|---:|
| `gemma-4-E4B-it-q4f16_1-MLC` | 147 (140 shards) | 4.15 GiB (4,252 MiB) | 11.83 MiB | 320 MiB (`335544320` B) |
| `gemma-4-E2B-it-q4f16_1-8k-MLC` | 91 (84 shards) | 2.65 GiB (2,712 MiB) | 11.63 MiB | 192 MiB (`201326592` B) |

## Pinned Build Toolchain (for `@mlc-ai/web-llm@0.2.89`)

`@mlc-ai/web-llm@0.2.89` ships `@mlc-ai/web-runtime@0.28.0-dev2` and loads `v0_2_87/base` model libraries from `mlc-ai/binary-mlc-llm-libs`, built from:

- **Apache TVM**: `https://github.com/apache/tvm` @ `e345029cedf0be76a087fcad9c89a97bed4f7204` (with `3rdparty/tvm-tirx` submodule)
- **MLC LLM**: `https://github.com/mlc-ai/mlc-llm` @ `44fd06d04f22c87820e205b0f2b2e5e6a1f6ca85`
- **Emscripten (emsdk)**: `4.0.23`
- **LLVM**: `21.x` with `WebAssembly` and `X86` targets enabled
- **Python**: `3.12` + `apache-tvm-ffi-orcjit==0.1.2`
- **Source weights (Apache-2.0)**:
  - `google/gemma-4-E4B-it` @ `4ecc2ba63bcac23ba4a767fc87025b1450f84c9c`
  - `google/gemma-4-E2B-it` @ `4adf15748de9e1a0097b6274cee9c15836c41c37`

### 1. Build TVM, WebAssembly Runtime, and MLC LLM

Run on Linux (x86_64, 32+ GB RAM recommended):

```bash
# Install compilers, LLVM (with WebAssembly target), CMake, Ninja, Rust, Node.js, and Emscripten 4.0.23
git clone --depth 1 https://github.com/emscripten-core/emsdk.git emsdk
(cd emsdk && ./emsdk install 4.0.23 && ./emsdk activate 4.0.23)
source emsdk/emsdk_env.sh

# Clone pinned TVM and MLC-LLM
git clone https://github.com/apache/tvm.git src/tvm
git -C src/tvm checkout e345029cedf0be76a087fcad9c89a97bed4f7204
git -C src/tvm submodule update --init --recursive 3rdparty/tvm-tirx

git clone https://github.com/mlc-ai/mlc-llm.git src/mlc-llm
git -C src/mlc-llm checkout 44fd06d04f22c87820e205b0f2b2e5e6a1f6ca85
git -C src/mlc-llm submodule update --init --recursive \
  3rdparty/argparse 3rdparty/tokenizers-cpp 3rdparty/stb 3rdparty/xgrammar

# Install Python dependencies
pip install --index-url https://download.pytorch.org/whl/cpu torch
pip install numpy scipy cloudpickle typing-extensions pydantic safetensors \
  transformers huggingface_hub tqdm "ml_dtypes>=0.5.1" psutil decorator \
  attrs tornado packaging pyyaml requests shortuuid sentencepiece tiktoken \
  cython scikit-build-core setuptools-scm fastapi uvicorn openai prompt_toolkit \
  apache-tvm-ffi-orcjit==0.1.2
pip install --no-build-isolation --no-deps src/tvm/3rdparty/tvm-tirx/3rdparty/tvm-ffi

# Build TVM + tvm-tirx with LLVM
cmake -S src/tvm -B build/tvm -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DTVM_TIRX_USE_LLVM="$(which llvm-config)" \
  -DTVM_USE_GTEST=OFF -DTVM_USE_RPC=OFF
ninja -C build/tvm

# Build MLC-LLM Python module
cmake -S src/mlc-llm -B build/mlc-llm -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DTVM_SOURCE_DIR="$(pwd)/src/tvm" \
  -DUSE_LLVM="$(which llvm-config)" \
  -DBUILD_CPP_TEST=OFF
ninja -C build/mlc-llm mlc_llm_module

# Build TVM & MLC WebAssembly bitcode runtimes
(cd src/tvm/web && make)
(cd src/mlc-llm/web && TVM_SOURCE_DIR="$(pwd)/../../tvm" TVM_HOME="$(pwd)/../../tvm" make)
```

### 2. Patch `gemma4_config.py` for E4B (`num_key_value_heads = 2`)

At commit `44fd06d04f22`, `Gemma4TextAttention` already supports general GQA head counts, but `Gemma4TextConfig.__post_init__` has an E2B-only guard (`num_key_value_heads != 1`). Relax line 113 of `src/mlc-llm/python/mlc_llm/model/gemma4/gemma4_config.py`:

```diff
-        if self.num_key_value_heads != 1 or self.num_attention_heads != 8:
+        if self.num_key_value_heads <= 0 or self.num_attention_heads % self.num_key_value_heads != 0:
             raise ValueError("The first Gemma 4 target requires 8 query heads and one KV head")
```

### 3. Convert Weights & Compile WebGPU `.wasm` Libraries

Set the environment pointing to the built libraries:

```bash
export TVM_SOURCE_DIR="$(pwd)/src/tvm"
export TVM_HOME="$TVM_SOURCE_DIR"
export MLC_LLM_SOURCE_DIR="$(pwd)/src/mlc-llm"
export TVM_LIBRARY_PATH="$(pwd)/build/tvm/lib"
export MLC_LLM_LIBRARY_PATH="$(pwd)/build/mlc-llm"
export LD_LIBRARY_PATH="$MLC_LLM_LIBRARY_PATH:$TVM_LIBRARY_PATH:${LD_LIBRARY_PATH:-}"
export PYTHONPATH="$TVM_SOURCE_DIR/3rdparty/tvm-tirx/python:$TVM_SOURCE_DIR/python:$MLC_LLM_SOURCE_DIR/python"
```

Run for **Gemma 4 E4B (8K)** (with `hf/gemma-4-E4B-it` checked out at `4ecc2ba63bcac23ba4a767fc87025b1450f84c9c`):

```bash
OUT="out/gemma-4-E4B-it-q4f16_1-MLC/resolve/main"
python3 -m mlc_llm gen_config hf/gemma-4-E4B-it \
  --quantization q4f16_1 \
  --conv-template gemma4_instruction \
  --context-window-size 8192 \
  --prefill-chunk-size 512 \
  --max-batch-size 1 \
  -o "$OUT"

python3 -m mlc_llm convert_weight hf/gemma-4-E4B-it \
  --quantization q4f16_1 \
  --device cpu \
  -o "$OUT"

python3 -m mlc_llm compile "$OUT/mlc-chat-config.json" \
  --device webgpu \
  -o "$OUT/gemma-4-E4B-it-q4f16_1_cs512-webgpu.wasm"
```

Run the same three commands for **Gemma 4 E2B (8K)** (with `hf/gemma-4-E2B-it` at `4adf15748de9e1a0097b6274cee9c15836c41c37`, outputting to `out/gemma-4-E2B-it-q4f16_1-8k-MLC/resolve/main` and `gemma-4-E2B-it-q4f16_1_cs512-webgpu.wasm`).

Notes on the flags:
- `--conv-template gemma4_instruction`: matches WebLLM's reference Gemma 4 config and runs in non-thinking mode by default (without `<|think|>`).
- `--prefill-chunk-size 512`: matches Gemma 4's strict 512-token local sliding-window attention. `gen_config` keeps package-level `sliding_window_size: -1` so Gemma 4's full-attention layers retain the full 8,192-token context.
- `--max-batch-size 1`: matches single-user browser inference and avoids server-side batching overhead.

## Rebuilding When `@mlc-ai/web-llm` Updates

When bumping `WEBLLM_VERSION` in `web/editor/src/coach.ts` and `web/editor/src/coach_worker.ts`:

1. Check `modelVersion` in `@mlc-ai/web-llm/lib/index.js` (e.g. `v0_2_87/base`).
2. Look up the commit in `mlc-ai/binary-mlc-llm-libs` that added that `web-llm-models/<modelVersion>` folder; its commit message lists the exact `apache/tvm` and `mlc-ai/mlc-llm` commits required for `.wasm` ABI compatibility.
3. Update the pinned SHAs above, rebuild the `.wasm` libraries (and re-run `gen_config` / `convert_weight` if `mlc-model-manifest.json` or `interface_id` changed), upload to the configured host, and verify both models load with an 8K context in Chrome WebGPU.
