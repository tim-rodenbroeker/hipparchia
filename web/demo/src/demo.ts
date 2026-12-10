import {
  WebSketchRunner,
  type PreloadedImage,
  type RenderedFrame,
} from "../../pkg/dist/index.js";

interface DemoSketch {
  id: string;
  label: string;
  wasmUrl: string;
  sourcePath: string;
  images?: Array<{ path: string; url: string }>;
}

const DEMO_SKETCHES: DemoSketch[] = [
  {
    id: "circular_spiral",
    label: "circular_spiral.rs",
    wasmUrl: "./sketches/circular_spiral.wasm",
    sourcePath: "examples/circular_spiral.rs",
  },
  {
    id: "dither",
    label: "dither.rs",
    wasmUrl: "./sketches/dither.wasm",
    sourcePath: "examples/dither.rs",
  },
  {
    id: "ref_highlight",
    label: "ref_highlight.rs",
    wasmUrl: "./sketches/ref_highlight.wasm",
    sourcePath: "examples/ref_highlight.rs",
  },
  {
    id: "invert_circle",
    label: "invert_circle.rs",
    wasmUrl: "./sketches/invert_circle.wasm",
    sourcePath: "examples/invert_circle.rs",
  },
  {
    id: "ref_image",
    label: "ref_image.rs",
    wasmUrl: "./sketches/ref_image.wasm",
    sourcePath: "examples/ref_image.rs",
    images: [
      {
        path: "examples/img/hipparchia.png",
        url: "./img/hipparchia.png",
      },
    ],
  },
];

const canvas = document.getElementById("hipparchia-canvas") as HTMLCanvasElement;
const ctx2d = canvas.getContext("2d")!;
ctx2d.imageSmoothingEnabled = false;
const sketchButtonsEl = document.getElementById("sketch-buttons")!;
const fileInput = document.getElementById("wasm-file-input") as HTMLInputElement;
const backendBadge = document.getElementById("backend-badge")!;
const sizeBadge = document.getElementById("size-badge")!;
const btnPlay = document.getElementById("btn-play") as HTMLButtonElement;
const btnStep = document.getElementById("btn-step") as HTMLButtonElement;
const btnRestart = document.getElementById("btn-restart") as HTMLButtonElement;
const selectZoom = document.getElementById("select-zoom") as HTMLSelectElement;
const selectBackend = document.getElementById("select-backend") as HTMLSelectElement;
const telemetryEl = document.getElementById("telemetry")!;
const btnExportGif = document.getElementById("btn-export-gif") as HTMLButtonElement;
const gifDownload = document.getElementById("gif-download") as HTMLAnchorElement;
const exportStatusEl = document.getElementById("export-status")!;
const gifPreviewWrap = document.getElementById("gif-preview-wrap")!;
const gifPreviewImg = document.getElementById("gif-preview") as HTMLImageElement;
const logEl = document.getElementById("sketch-log")!;

let runner: WebSketchRunner | null = null;
let currentSketchLabel = "";
let currentWasmBytes: Uint8Array | null = null;
let currentImages: PreloadedImage[] = [];
let lastFrame: RenderedFrame | null = null;
let playing = true;
let rafId: number | null = null;
let lastTickMs = 0;
let accumulatorMs = 0;
let stepInFlight = false;
let gifObjectUrl: string | null = null;
let activeSketchId = DEMO_SKETCHES[0].id;
const logs: string[] = [];

function appendLog(line: string): void {
  logs.push(line);
  if (logs.length > 200) {
    logs.shift();
  }
  logEl.textContent = logs.join("\n");
  logEl.scrollTop = logEl.scrollHeight;
}

function applyZoom(): void {
  const factor = Number(selectZoom.value) || 4;
  const w = runner ? runner.width : 128;
  const h = runner ? runner.height : 128;
  canvas.style.width = `${w * factor}px`;
  canvas.style.height = `${h * factor}px`;
}

function presentFrame(frame: RenderedFrame): void {
  lastFrame = frame;
  if (canvas.width !== frame.width || canvas.height !== frame.height) {
    canvas.width = frame.width;
    canvas.height = frame.height;
    ctx2d.imageSmoothingEnabled = false;
    applyZoom();
  }
  ctx2d.imageSmoothingEnabled = false;
  const copy = new Uint8ClampedArray(frame.rgba.length);
  copy.set(frame.rgba);
  const imgData = new ImageData(copy, frame.width, frame.height);
  ctx2d.putImageData(imgData, 0, 0);
  updateHud();
}

function updateHud(): void {
  if (!runner) {
    telemetryEl.textContent = "No sketch loaded.";
    return;
  }
  const backend = runner.backendName;
  backendBadge.textContent = `backend: ${backend}`;
  backendBadge.className = `badge ${backend}`;
  sizeBadge.textContent = `${runner.width}×${runner.height}`;

  const durText = runner.duration !== undefined ? ` / ${runner.duration}` : "";
  const wasmKb = currentWasmBytes
    ? `${(currentWasmBytes.byteLength / 1024).toFixed(1)} KB wasm`
    : "";
  const state = runner.shouldExit
    ? "finished"
    : playing
      ? "playing"
      : "paused";
  telemetryEl.textContent = `${currentSketchLabel} · frame ${runner.frameCount}${durText} · ${runner.targetFps} fps · ${state} · ${wasmKb}`;
  btnPlay.textContent = playing ? "Pause" : "Play";
}

function stopLoop(): void {
  if (rafId !== null) {
    cancelAnimationFrame(rafId);
    rafId = null;
  }
}

async function stepOnce(): Promise<void> {
  if (!runner || stepInFlight) {
    return;
  }
  stepInFlight = true;
  try {
    const frame = await runner.step();
    presentFrame(frame);
    for (const line of runner.takeLogs()) {
      appendLog(`[sketch] ${line}`);
    }
    if (runner.shouldExit) {
      playing = false;
      updateHud();
    }
  } catch (err) {
    playing = false;
    appendLog(`[error] ${String(err)}`);
    updateHud();
  } finally {
    stepInFlight = false;
  }
}

function tick(nowMs: number): void {
  if (!playing || !runner) {
    rafId = null;
    return;
  }
  const intervalMs = 1000 / Math.max(1, runner.targetFps);
  if (lastTickMs === 0) {
    lastTickMs = nowMs;
  }
  const dt = Math.min(nowMs - lastTickMs, intervalMs * 4);
  lastTickMs = nowMs;
  accumulatorMs += dt;

  if (accumulatorMs >= intervalMs && !stepInFlight) {
    accumulatorMs %= intervalMs;
    void stepOnce();
  }

  rafId = requestAnimationFrame(tick);
}

function startLoop(): void {
  stopLoop();
  lastTickMs = 0;
  accumulatorMs = 0;
  if (playing && runner) {
    rafId = requestAnimationFrame(tick);
  }
}

function clearGifPreview(): void {
  if (gifObjectUrl) {
    URL.revokeObjectURL(gifObjectUrl);
    gifObjectUrl = null;
  }
  gifDownload.classList.add("hidden");
  gifPreviewWrap.classList.add("hidden");
  exportStatusEl.textContent = "";
  exportStatusEl.className = "export-status";
}

async function loadWasmBytes(
  label: string,
  wasmBytes: Uint8Array,
  images: PreloadedImage[],
): Promise<void> {
  stopLoop();
  clearGifPreview();

  if (runner) {
    runner.dispose();
    runner = null;
  }

  currentSketchLabel = label;
  currentWasmBytes = wasmBytes;
  currentImages = images;
  const preferWebGpu = selectBackend.value !== "cpu";

  telemetryEl.textContent = `Loading ${label}…`;
  try {
    runner = await WebSketchRunner.load(wasmBytes, {
      preferWebGpu,
      images,
    });
    for (const line of runner.takeLogs()) {
      appendLog(`[sketch] ${line}`);
    }
    appendLog(
      `Loaded ${label} (${(wasmBytes.byteLength / 1024).toFixed(1)} KB, backend=${runner.backendName}, ${runner.width}x${runner.height})`,
    );
    applyZoom();
    playing = true;
    await stepOnce();
    startLoop();
  } catch (err) {
    appendLog(`[error] Failed to load ${label}: ${String(err)}`);
    telemetryEl.textContent = `Error loading ${label}`;
  }
}

async function loadDemoSketch(sketch: DemoSketch): Promise<void> {
  activeSketchId = sketch.id;
  renderSketchButtons();

  const [wasmRes, ...imgEntries] = await Promise.all([
    fetch(sketch.wasmUrl).then(async (r) => {
      if (!r.ok) {
        throw new Error(`HTTP ${r.status} fetching ${sketch.wasmUrl}`);
      }
      return new Uint8Array(await r.arrayBuffer());
    }),
    ...(sketch.images ?? []).map(async (img) => {
      const r = await fetch(img.url);
      if (!r.ok) {
        throw new Error(`HTTP ${r.status} fetching ${img.url}`);
      }
      return {
        path: img.path,
        bytes: new Uint8Array(await r.arrayBuffer()),
      };
    }),
  ]);

  await loadWasmBytes(sketch.sourcePath, wasmRes, imgEntries);
}

function renderSketchButtons(): void {
  sketchButtonsEl.innerHTML = "";
  for (const sketch of DEMO_SKETCHES) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.textContent = sketch.label;
    if (sketch.id === activeSketchId) {
      btn.classList.add("active");
    }
    btn.addEventListener("click", () => {
      void loadDemoSketch(sketch);
    });
    sketchButtonsEl.appendChild(btn);
  }
}

// Mouse forwarding to the running sketch in canvas coordinates
function updateMouseFromEvent(ev: MouseEvent, pressed: boolean): void {
  if (!runner) return;
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return;
  const x = ((ev.clientX - rect.left) / rect.width) * runner.width;
  const y = ((ev.clientY - rect.top) / rect.height) * runner.height;
  runner.setMouse(x, y, pressed);
}

let pointerDown = false;
canvas.addEventListener("mousedown", (ev) => {
  pointerDown = true;
  updateMouseFromEvent(ev, true);
});
window.addEventListener("mouseup", (ev) => {
  if (pointerDown) {
    pointerDown = false;
    updateMouseFromEvent(ev, false);
  }
});
canvas.addEventListener("mousemove", (ev) => {
  updateMouseFromEvent(ev, pointerDown);
});

btnPlay.addEventListener("click", async () => {
  if (!runner) return;
  if (!playing && runner.shouldExit) {
    await runner.restart();
    await stepOnce();
    playing = true;
    startLoop();
  } else {
    playing = !playing;
    updateHud();
    if (playing) {
      startLoop();
    } else {
      stopLoop();
    }
  }
});

btnStep.addEventListener("click", async () => {
  if (!runner) return;
  playing = false;
  stopLoop();
  await stepOnce();
});

btnRestart.addEventListener("click", async () => {
  if (!runner) return;
  stopLoop();
  await runner.restart();
  playing = true;
  await stepOnce();
  startLoop();
});

selectZoom.addEventListener("change", () => applyZoom());

selectBackend.addEventListener("change", async () => {
  if (currentWasmBytes) {
    await loadWasmBytes(currentSketchLabel, currentWasmBytes, currentImages);
  }
});

fileInput.addEventListener("change", async () => {
  const file = fileInput.files?.[0];
  if (!file) return;
  activeSketchId = "";
  renderSketchButtons();
  const bytes = new Uint8Array(await file.arrayBuffer());
  await loadWasmBytes(file.name, bytes, []);
  fileInput.value = "";
});

btnExportGif.addEventListener("click", async () => {
  if (!runner) return;
  btnExportGif.disabled = true;
  clearGifPreview();
  exportStatusEl.textContent = "Encoding GIF…";
  const t0 = performance.now();
  try {
    const gifBytes = await runner.exportGif({
      onProgress: (done, total) => {
        exportStatusEl.textContent = `Encoding frame ${done} / ${total}…`;
      },
    });
    const elapsed = ((performance.now() - t0) / 1000).toFixed(2);
    const kb = gifBytes.byteLength / 1024;
    const withinBudget = gifBytes.byteLength <= 128 * 1024;
    const blob = new Blob([gifBytes.slice().buffer], { type: "image/gif" });
    gifObjectUrl = URL.createObjectURL(blob);
    gifPreviewImg.src = gifObjectUrl;
    gifPreviewWrap.classList.remove("hidden");
    const baseName =
      currentSketchLabel
        .split("/")
        .pop()
        ?.replace(/\.(rs|wasm)$/i, "") || "sketch";
    gifDownload.href = gifObjectUrl;
    gifDownload.download = `${baseName}.gif`;
    gifDownload.classList.remove("hidden");

    exportStatusEl.textContent = `Exported ${kb.toFixed(1)} KB (${gifBytes.byteLength} B) in ${elapsed}s · ${
      withinBudget ? "within 128 KB budget" : "over 128 KB budget"
    }`;
    exportStatusEl.className = `export-status ${withinBudget ? "ok" : "warn"}`;
    appendLog(
      `Exported ${baseName}.gif (${gifBytes.byteLength} bytes, ${elapsed}s)`,
    );
  } catch (err) {
    exportStatusEl.textContent = `Export failed: ${String(err)}`;
    exportStatusEl.className = "export-status err";
    appendLog(`[error] GIF export failed: ${String(err)}`);
  } finally {
    btnExportGif.disabled = false;
  }
});

// Expose a lightweight verification hook for automated browser-vs-native parity checks.
declare global {
  interface Window {
    __hipparchiaDemo?: {
      listSketches: () => DemoSketch[];
      loadSketchById: (id: string, preferWebGpu?: boolean) => Promise<void>;
      getState: () => {
        backend: string | null;
        width: number;
        height: number;
        frameCount: number;
        sketch: string;
        lastFrameLen: number;
      };
      renderDeterministicFrame: (
        sketchId: string,
        targetFrame: number,
        preferWebGpu: boolean,
      ) => Promise<{
        width: number;
        height: number;
        backend: string;
        frameCount: number;
        rgbaBase64: string;
      }>;
      exportSketchGifBase64: (
        sketchId: string,
        preferWebGpu: boolean,
      ) => Promise<{
        backend: string;
        byteLength: number;
        magic: string;
      }>;
    };
  }
}

function bytesToBase64(bytes: Uint8Array): string {
  let bin = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    bin += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(bin);
}

window.__hipparchiaDemo = {
  listSketches: () => DEMO_SKETCHES,
  loadSketchById: async (id: string, preferWebGpu?: boolean) => {
    if (preferWebGpu !== undefined) {
      selectBackend.value = preferWebGpu ? "auto" : "cpu";
    }
    const sketch = DEMO_SKETCHES.find((s) => s.id === id);
    if (!sketch) {
      throw new Error(`Unknown sketch id: ${id}`);
    }
    await loadDemoSketch(sketch);
  },
  getState: () => ({
    backend: runner ? runner.backendName : null,
    width: runner ? runner.width : 0,
    height: runner ? runner.height : 0,
    frameCount: runner ? runner.frameCount : 0,
    sketch: currentSketchLabel,
    lastFrameLen: lastFrame ? lastFrame.rgba.byteLength : 0,
  }),
  renderDeterministicFrame: async (
    sketchId: string,
    targetFrame: number,
    preferWebGpu: boolean,
  ) => {
    const sketch = DEMO_SKETCHES.find((s) => s.id === sketchId);
    if (!sketch) {
      throw new Error(`Unknown sketch id: ${sketchId}`);
    }
    const wasmBytes = new Uint8Array(
      await (await fetch(sketch.wasmUrl)).arrayBuffer(),
    );
    const images: PreloadedImage[] = await Promise.all(
      (sketch.images ?? []).map(async (img) => ({
        path: img.path,
        bytes: new Uint8Array(await (await fetch(img.url)).arrayBuffer()),
      })),
    );
    const r = await WebSketchRunner.load(wasmBytes, {
      preferWebGpu,
      images,
      randomSeed: 42n,
    });
    try {
      let frame: RenderedFrame | null = null;
      for (let i = 0; i < targetFrame; i++) {
        frame = await r.step();
      }
      if (!frame) {
        throw new Error("targetFrame must be >= 1");
      }
      return {
        width: frame.width,
        height: frame.height,
        backend: r.backendName,
        frameCount: frame.frameCount,
        rgbaBase64: bytesToBase64(frame.rgba),
      };
    } finally {
      r.dispose();
    }
  },
  exportSketchGifBase64: async (sketchId: string, preferWebGpu: boolean) => {
    const sketch = DEMO_SKETCHES.find((s) => s.id === sketchId);
    if (!sketch) {
      throw new Error(`Unknown sketch id: ${sketchId}`);
    }
    const wasmBytes = new Uint8Array(
      await (await fetch(sketch.wasmUrl)).arrayBuffer(),
    );
    const images: PreloadedImage[] = await Promise.all(
      (sketch.images ?? []).map(async (img) => ({
        path: img.path,
        bytes: new Uint8Array(await (await fetch(img.url)).arrayBuffer()),
      })),
    );
    const r = await WebSketchRunner.load(wasmBytes, {
      preferWebGpu,
      images,
      randomSeed: 42n,
    });
    try {
      const gif = await r.exportGif({ randomSeed: 42n });
      const magic = String.fromCharCode(...gif.subarray(0, 6));
      return {
        backend: r.backendName,
        byteLength: gif.byteLength,
        magic,
      };
    } finally {
      r.dispose();
    }
  },
};

renderSketchButtons();
void loadDemoSketch(DEMO_SKETCHES[0]);
