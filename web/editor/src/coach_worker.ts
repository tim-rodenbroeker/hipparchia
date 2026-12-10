// Dedicated Web Worker for local AI Coach inference.
//
// Spawned lazily ONLY after the user opts in to the local Coach.
// Keeps tokenization, WASM runtime work, and WebGPU command submission off the
// main UI/animation thread while reusing the same on-demand Cache API bucket
// as the main thread for offline PWA reloads.

const WEBLLM_VERSION = "0.2.89";
const WEBLLM_MODULE_URL = `https://cdn.jsdelivr.net/npm/@mlc-ai/web-llm@${WEBLLM_VERSION}/+esm`;
const WEBLLM_RUNTIME_CACHE = "hipparchia-coach-runtime-v1";

interface WorkerHandlerLike {
  onmessage(event: MessageEvent): void;
}

interface WorkerWebLlmModule {
  WebWorkerMLCEngineHandler: new () => WorkerHandlerLike;
}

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

function ensureHandler(): Promise<WorkerHandlerLike> {
  if (!handlerPromise) {
    handlerPromise = loadWebLlmInWorker().then((webllm) => {
      const handler = new webllm.WebWorkerMLCEngineHandler();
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
