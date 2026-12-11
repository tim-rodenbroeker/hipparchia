// Dedicated Web Worker for local AI Coach inference.
//
// Spawned lazily ONLY after the user opts in to the local Coach.
// Keeps tokenization, WASM runtime work, and WebGPU command submission off the
// main UI/animation thread while reusing the same on-demand Cache API bucket
// as the main thread for offline PWA reloads.
//
// Also paces resource-heavy local model operations inside the worker so they
// never starve the browser's GPU process, compositor, or the live sketch:
// - Serializes Cache API shard writes (avoids 4x parallel ~50 MB spikes)
// - Bounds concurrent WebGPU compute pipeline compilation during load
// - Yields periodically during multi-GB GPU weight upload
// - Caps prefill chunk size and syncs/yields between prefill chunks (both
//   standard models like Qwen/Ministral and artifact models like Gemma 4)
//   without adding overhead to single-token streaming decode.

const WEBLLM_VERSION = "0.2.89";
const WEBLLM_MODULE_URL = `https://cdn.jsdelivr.net/npm/@mlc-ai/web-llm@${WEBLLM_VERSION}/+esm`;
const WEBLLM_RUNTIME_CACHE = "hipparchia-coach-runtime-v1";

export const COACH_WORKER_CACHE_CONCURRENCY = 1;
export const COACH_WORKER_CACHE_YIELD_MS = 4;
export const COACH_WORKER_SHADER_CONCURRENCY = 2;
export const COACH_WORKER_SHADER_YIELD_MS = 4;
export const COACH_WORKER_LOAD_YIELD_INTERVAL_MS = 32;
export const COACH_WORKER_LOAD_YIELD_MS = 8;
export const COACH_WORKER_PREFILL_CHUNK_CAP = 128;
export const COACH_WORKER_PREFILL_YIELD_MS = 8;

function sleepMs(ms: number): Promise<void> {
  if (ms <= 0) return Promise.resolve();
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

export interface AsyncSemaphore {
  run<T>(task: () => Promise<T>): Promise<T>;
}

/**
 * Simple FIFO async semaphore that caps concurrent operations and optionally
 * yields briefly after each completion so heavy I/O or GPU compilation bursts
 * cannot starve the browser compositor or OS.
 */
export function createAsyncSemaphore(
  maxConcurrent: number,
  yieldAfterMs = 0,
): AsyncSemaphore {
  const limit = Math.max(1, Math.floor(maxConcurrent));
  let active = 0;
  const queue: Array<() => void> = [];

  const acquire = (): Promise<void> => {
    if (active < limit) {
      active += 1;
      return Promise.resolve();
    }
    return new Promise<void>((resolve) => {
      queue.push(() => {
        active += 1;
        resolve();
      });
    });
  };

  const release = (): void => {
    active -= 1;
    const next = queue.shift();
    if (next) {
      next();
    }
  };

  return {
    async run<T>(task: () => Promise<T>): Promise<T> {
      await acquire();
      try {
        return await task();
      } finally {
        if (yieldAfterMs > 0) {
          await sleepMs(yieldAfterMs);
        }
        release();
      }
    },
  };
}

export interface WorkerGuardState {
  loadingModel: boolean;
  lastLoadYieldMs: number;
}

export interface WebLlmArtifactChunkLike {
  tokenIds: number[];
  modalityIds: number[];
  embeddings?: unknown;
}

export interface WebLlmPipelineLike {
  __hipparchiaPrefillPatched?: boolean;
  prefillChunkSize?: number;
  artifact?: unknown;
  device?: {
    sync?: () => Promise<void>;
  };
  tvm?: {
    beginScope?: () => void;
    endScope?: () => void;
  };
  embedAndForward?: (tokens: unknown, seqLen: number) => Promise<unknown>;
  getArtifactPrefillChunks?: () => Promise<[WebLlmArtifactChunkLike[], number]>;
  getArtifactTextEmbeddings?: (tokenIds: number[]) => unknown;
  artifactPrefillAndForward?: (
    embeddings: unknown,
    tokenIds: number[],
    modalityIds: number[],
  ) => unknown;
}

export interface WebLlmEngineLike {
  reload?: (...args: unknown[]) => Promise<unknown>;
  loadedModelIdToPipeline?: Map<string, WebLlmPipelineLike>;
}

export interface PrefillPatchOptions {
  chunkCap?: number;
  yieldMs?: number;
  sleep?: (ms: number) => Promise<void>;
}

/**
 * Patches loaded WebLLM pipelines inside the worker so long prompts are
 * prefilled in smaller chunks with a GPU sync and brief yield between chunks.
 * Leaves single-token streaming decode untouched.
 */
export function patchLoadedPipelinesForResponsivePrefill(
  engine: WebLlmEngineLike | null | undefined,
  opts?: PrefillPatchOptions,
): number {
  const map = engine?.loadedModelIdToPipeline;
  if (!map || typeof map.values !== "function") {
    return 0;
  }
  const chunkCap = Math.max(16, Math.floor(opts?.chunkCap ?? COACH_WORKER_PREFILL_CHUNK_CAP));
  const yieldMs = Math.max(0, Math.floor(opts?.yieldMs ?? COACH_WORKER_PREFILL_YIELD_MS));
  const wait = opts?.sleep ?? sleepMs;

  let patchedCount = 0;
  for (const pipe of map.values()) {
    if (!pipe || pipe.__hipparchiaPrefillPatched) {
      continue;
    }
    pipe.__hipparchiaPrefillPatched = true;

    if (typeof pipe.prefillChunkSize === "number" && pipe.prefillChunkSize > chunkCap) {
      pipe.prefillChunkSize = chunkCap;
    }

    // Standard LLM path (Qwen, Ministral, SmolLM2, Llama):
    // forwardPrefill awaits embedAndForward(chunk, chunkLen) for every chunk.
    // Single-token decode calls embedAndForward([[tok]], 1), which we leave unpaced.
    if (typeof pipe.embedAndForward === "function") {
      const origEmbed = pipe.embedAndForward.bind(pipe);
      pipe.embedAndForward = async (tokens: unknown, seqLen: number): Promise<unknown> => {
        const res = await origEmbed(tokens, seqLen);
        if (seqLen > 1 && pipe.device && typeof pipe.device.sync === "function") {
          await pipe.device.sync();
          if (yieldMs > 0) {
            await wait(yieldMs);
          }
        }
        return res;
      };
    }

    // Artifact LLM path (Gemma 4 with mlc-model-manifest.json):
    // forwardPrefill awaits getArtifactPrefillChunks() and then runs all returned
    // chunks synchronously via artifactPrefillAndForward(). Pre-running chunks
    // 0..N-2 inside getArtifactPrefillChunks() with nested TVM scopes + device.sync()
    // + brief yields keeps GPU submissions short and yields to the compositor,
    // while returning [lastChunk] lets forwardPrefill finish the final chunk and
    // detach its logits identically.
    if (
      pipe.artifact !== undefined &&
      typeof pipe.getArtifactPrefillChunks === "function" &&
      typeof pipe.artifactPrefillAndForward === "function" &&
      typeof pipe.getArtifactTextEmbeddings === "function" &&
      pipe.tvm &&
      typeof pipe.tvm.beginScope === "function" &&
      typeof pipe.tvm.endScope === "function" &&
      pipe.device &&
      typeof pipe.device.sync === "function"
    ) {
      const origGetChunks = pipe.getArtifactPrefillChunks.bind(pipe);
      const getTextEmbeddings = pipe.getArtifactTextEmbeddings.bind(pipe);
      const runArtifactChunk = pipe.artifactPrefillAndForward.bind(pipe);
      const beginScope = pipe.tvm.beginScope.bind(pipe.tvm);
      const endScope = pipe.tvm.endScope.bind(pipe.tvm);
      const syncDevice = pipe.device.sync.bind(pipe.device);

      pipe.getArtifactPrefillChunks = async (): Promise<[WebLlmArtifactChunkLike[], number]> => {
        const [chunks, totalLen] = await origGetChunks();
        if (!Array.isArray(chunks) || chunks.length <= 1) {
          return [chunks, totalLen];
        }
        for (let i = 0; i < chunks.length - 1; i++) {
          const chunk = chunks[i];
          beginScope();
          try {
            const emb =
              chunk.embeddings !== undefined && chunk.embeddings !== null
                ? chunk.embeddings
                : getTextEmbeddings(chunk.tokenIds);
            runArtifactChunk(emb, chunk.tokenIds, chunk.modalityIds);
          } finally {
            endScope();
          }
          await syncDevice();
          if (yieldMs > 0) {
            await wait(yieldMs);
          }
        }
        return [[chunks[chunks.length - 1]], totalLen];
      };
    }

    patchedCount += 1;
  }
  return patchedCount;
}

let workerGuardsInstalled = false;

/**
 * Installs worker-scoped pacing guards on Cache API shard writes, WebGPU shader
 * pipeline compilation, and GPU weight upload syncs during model load.
 * Safe to call once inside the dedicated worker; never runs on the main thread.
 */
function installWorkerResourceGuards(state: WorkerGuardState): void {
  if (workerGuardsInstalled) return;
  workerGuardsInstalled = true;

  // 1. Serialize Cache.prototype.add inside this worker so WebLLM's 4-way
  // parallel shard fetcher doesn't hold 4x ~50 MB buffers and hammer disk I/O
  // simultaneously during initial model download.
  try {
    if (typeof Cache !== "undefined" && typeof Cache.prototype?.add === "function") {
      const origAdd = Cache.prototype.add;
      const cacheSem = createAsyncSemaphore(
        COACH_WORKER_CACHE_CONCURRENCY,
        COACH_WORKER_CACHE_YIELD_MS,
      );
      Cache.prototype.add = function patchedCacheAdd(
        this: Cache,
        request: RequestInfo | URL,
      ): Promise<void> {
        return cacheSem.run(() => origAdd.call(this, request));
      };
    }
  } catch {
    // Ignore if Cache.prototype.add is non-writable in this browser.
  }

  // 2. Cap concurrent WebGPU compute pipeline compilations so WebLLM's
  // asyncLoadWebGPUPipelines() does not flood Chrome's GPU process with
  // dozens of simultaneous Metal/Vulkan shader compiles.
  try {
    const gpuDeviceCtor = (
      globalThis as unknown as {
        GPUDevice?: {
          prototype?: {
            createComputePipelineAsync?: (descriptor: unknown) => Promise<unknown>;
          };
        };
      }
    ).GPUDevice;
    if (
      gpuDeviceCtor?.prototype &&
      typeof gpuDeviceCtor.prototype.createComputePipelineAsync === "function"
    ) {
      const origCreate = gpuDeviceCtor.prototype.createComputePipelineAsync;
      const shaderSem = createAsyncSemaphore(
        COACH_WORKER_SHADER_CONCURRENCY,
        COACH_WORKER_SHADER_YIELD_MS,
      );
      gpuDeviceCtor.prototype.createComputePipelineAsync = function patchedCreateComputePipelineAsync(
        this: unknown,
        descriptor: unknown,
      ): Promise<unknown> {
        return shaderSem.run(() => origCreate.call(this, descriptor));
      };
    }
  } catch {
    // Ignore if GPUDevice.prototype is unavailable or non-writable.
  }

  // 3. During model load ONLY, periodically yield briefly after GPU weight
  // upload syncs so multi-GB tensor copies don't starve the OS compositor.
  // Once loading finishes, passes straight through with zero overhead.
  try {
    const gpuQueueCtor = (
      globalThis as unknown as {
        GPUQueue?: {
          prototype?: {
            onSubmittedWorkDone?: () => Promise<void>;
          };
        };
      }
    ).GPUQueue;
    if (
      gpuQueueCtor?.prototype &&
      typeof gpuQueueCtor.prototype.onSubmittedWorkDone === "function"
    ) {
      const origDone = gpuQueueCtor.prototype.onSubmittedWorkDone;
      gpuQueueCtor.prototype.onSubmittedWorkDone = function patchedOnSubmittedWorkDone(
        this: unknown,
      ): Promise<void> {
        const p = origDone.call(this);
        if (!state.loadingModel) {
          return p;
        }
        return p.then(async () => {
          const now = typeof performance !== "undefined" ? performance.now() : Date.now();
          if (now - state.lastLoadYieldMs >= COACH_WORKER_LOAD_YIELD_INTERVAL_MS) {
            state.lastLoadYieldMs = now;
            await sleepMs(COACH_WORKER_LOAD_YIELD_MS);
          }
        });
      };
    }
  } catch {
    // Ignore if GPUQueue.prototype is unavailable or non-writable.
  }
}

interface WorkerHandlerLike {
  engine?: WebLlmEngineLike;
  onmessage(event: MessageEvent): void;
}

interface WorkerWebLlmModule {
  WebWorkerMLCEngineHandler: new () => WorkerHandlerLike;
}

const guardState: WorkerGuardState = {
  loadingModel: false,
  lastLoadYieldMs: 0,
};

let handlerPromise: Promise<WorkerHandlerLike> | null = null;
let readyHandler: WorkerHandlerLike | null = null;
const pendingEvents: MessageEvent[] = [];

async function loadWebLlmInWorker(): Promise<WorkerWebLlmModule> {
  let mod: unknown;
  if (
    typeof caches !== "undefined" &&
    typeof URL !== "undefined" &&
    typeof URL.createObjectURL === "function"
  ) {
    try {
      const cache = await caches.open(WEBLLM_RUNTIME_CACHE);
      let resp = await cache.match(WEBLLM_MODULE_URL);
      if (!resp) {
        const fetched = await fetch(WEBLLM_MODULE_URL, { mode: "cors" });
        if (!fetched.ok) {
          throw new Error(`HTTP ${fetched.status} loading WebLLM runtime`);
        }
        await cache.put(WEBLLM_MODULE_URL, fetched.clone());
        resp = fetched;
      }
      const source = await resp.text();
      const blob = new Blob([source], { type: "text/javascript" });
      const blobUrl = URL.createObjectURL(blob);
      try {
        mod = await import(/* @vite-ignore */ blobUrl);
      } finally {
        URL.revokeObjectURL(blobUrl);
      }
    } catch {
      mod = await import(/* @vite-ignore */ WEBLLM_MODULE_URL);
    }
  } else {
    mod = await import(/* @vite-ignore */ WEBLLM_MODULE_URL);
  }
  return mod as WorkerWebLlmModule;
}

function wrapHandlerEngine(handler: WorkerHandlerLike): void {
  const engine = handler.engine;
  if (!engine || typeof engine.reload !== "function") {
    return;
  }
  const origReload = engine.reload.bind(engine);
  engine.reload = async (...args: unknown[]): Promise<unknown> => {
    guardState.loadingModel = true;
    guardState.lastLoadYieldMs = typeof performance !== "undefined" ? performance.now() : Date.now();
    try {
      const result = await origReload(...args);
      patchLoadedPipelinesForResponsivePrefill(engine);
      return result;
    } finally {
      guardState.loadingModel = false;
    }
  };
}

function ensureHandler(): Promise<WorkerHandlerLike> {
  if (!handlerPromise) {
    installWorkerResourceGuards(guardState);
    handlerPromise = loadWebLlmInWorker().then((webllm) => {
      const handler = new webllm.WebWorkerMLCEngineHandler();
      wrapHandlerEngine(handler);
      readyHandler = handler;
      while (pendingEvents.length > 0) {
        const next = pendingEvents.shift();
        if (next) {
          handler.onmessage(next);
        }
      }
      return handler;
    });
  }
  return handlerPromise;
}

interface WorkerSelfScope {
  onmessage: ((event: MessageEvent) => void) | null;
  postMessage(message: unknown): void;
}

if (
  typeof self !== "undefined" &&
  typeof window === "undefined" &&
  typeof (self as unknown as { postMessage?: unknown }).postMessage === "function"
) {
  const workerScope = self as unknown as WorkerSelfScope;

  workerScope.onmessage = (event: MessageEvent): void => {
    if (readyHandler) {
      readyHandler.onmessage(event);
      return;
    }
    pendingEvents.push(event);
    void ensureHandler().catch((err) => {
      const data = event.data as { uuid?: string } | null;
      workerScope.postMessage({
        kind: "return",
        uuid: data?.uuid ?? "",
        content: null,
        error: err instanceof Error ? err.message : String(err),
      });
    });
  };
}
