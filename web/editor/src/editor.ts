import {
  loadSketch,
  type PreloadedImage,
  type RenderedFrame,
  type WebSketchRunner,
} from "../../pkg/dist/index.js";
import {
  lineColToOffset,
  offsetToLineCol,
  parseRustcDiagnostics,
  type CompilerDiagnostic,
} from "./diagnostics.js";

interface ExampleEntry {
  id: string;
  label: string;
  filename: string;
  source: string;
}

interface WorkerProgressMsg {
  type: "progress";
  received: number;
  total: number;
  phase: string;
}

interface WorkerReadyMsg {
  type: "ready";
  manifest: {
    totals?: { raw: number; brotli?: number; gzip?: number };
  } | null;
  bundleInfo?: {
    rustcVersion?: string;
    target?: string;
  };
  timings: {
    downloadMs: number;
    wasmCompileMs: number;
    poolInitMs: number;
    totalInitMs: number;
  };
}

interface WorkerResultMsg {
  type: "result";
  id: number;
  ok: boolean;
  cold: boolean;
  compileMs: number;
  linkMs: number;
  totalMs: number;
  objSize?: number;
  wasmSize?: number;
  stdout: string;
  stderr: string;
  wasmBytes?: Uint8Array;
}

interface WorkerErrorMsg {
  type: "error";
  id: number | null;
  message: string;
}

type WorkerMsg =
  | WorkerProgressMsg
  | WorkerReadyMsg
  | WorkerResultMsg
  | WorkerErrorMsg;

const STORAGE_PREFIX = "hipparchia.web.editor.v1";
const AUTO_COMPILE_DEBOUNCE_MS = 550;
const LINE_HEIGHT_PX = 20;
const MAX_SKETCH_LOGS = 120;

const exampleSelect = document.getElementById("example-select") as HTMLSelectElement;
const btnReset = document.getElementById("btn-reset") as HTMLButtonElement;
const btnCompile = document.getElementById("btn-compile") as HTMLButtonElement;
const btnAuto = document.getElementById("btn-auto") as HTMLButtonElement;
const btnOutput = document.getElementById("btn-output") as HTMLButtonElement;
const btnTheme = document.getElementById("btn-theme") as HTMLButtonElement;

const paneCode = document.getElementById("pane-code") as HTMLElement;
const paneRender = document.getElementById("pane-render") as HTMLElement;
const paneOutput = document.getElementById("pane-output") as HTMLElement;

const codePaneTitle = document.getElementById("code-pane-title") as HTMLElement;
const codeGutter = document.getElementById("code-gutter") as HTMLElement;
const codeHighlights = document.getElementById("code-highlights") as HTMLElement;
const codeEl = document.getElementById("code") as HTMLTextAreaElement;

const renderPaneMeta = document.getElementById("render-pane-meta") as HTMLElement;
const btnPlay = document.getElementById("btn-play") as HTMLButtonElement;
const btnRestart = document.getElementById("btn-restart") as HTMLButtonElement;
const btnStep = document.getElementById("btn-step") as HTMLButtonElement;
const btnLoop = document.getElementById("btn-loop") as HTMLButtonElement;
const selectZoom = document.getElementById("select-zoom") as HTMLSelectElement;
const selectBackend = document.getElementById("select-backend") as HTMLSelectElement;
const canvas = document.getElementById("hipparchia-canvas") as HTMLCanvasElement;
const ctx2d = canvas.getContext("2d")!;
const renderOverlay = document.getElementById("render-overlay") as HTMLElement;
const renderNotice = document.getElementById("render-notice") as HTMLElement;

const outputSummary = document.getElementById("output-summary") as HTMLElement;
const btnClearOutput = document.getElementById("btn-clear-output") as HTMLButtonElement;
const diagListEl = document.getElementById("diag-list") as HTMLUListElement;
const outputRawEl = document.getElementById("output-raw") as HTMLPreElement;

const statusBuild = document.getElementById("status-build") as HTMLElement;
const statusPlayback = document.getElementById("status-playback") as HTMLElement;
const statusCursor = document.getElementById("status-cursor") as HTMLElement;
const statusFrame = document.getElementById("status-frame") as HTMLElement;
const statusCanvas = document.getElementById("status-canvas") as HTMLElement;
const statusBackend = document.getElementById("status-backend") as HTMLElement;

let worker: Worker | null = null;
let toolchainReady = false;
let compiling = false;
let pendingCompile = false;
let nextJobId = 1;
let activeJobId = 0;
let autoCompile = true;
let debounceTimer: number | null = null;
let outputOpen = true;

let examples: ExampleEntry[] = [];
let activeExample: ExampleEntry | null = null;
let lastSubmittedSource: string | null = null;
let lastGoodWasmBytes: Uint8Array | null = null;
let lastGoodCompileMs = 0;
let lastCompileOk: boolean | null = null;
let lastCompileStatusText = "LOADING TOOLCHAIN...";
let currentDiagnostics: CompilerDiagnostic[] = [];
let jumpHighlightLine: number | null = null;
let runtimeError: string | null = null;
let sketchLogs: string[] = [];
let preloadedImages: PreloadedImage[] = [];

let runner: WebSketchRunner | null = null;
let lastFrame: RenderedFrame | null = null;
let playing = true;
let loopPlayback = true;
let rafId: number | null = null;
let lastTickMs = 0;
let accumulatorMs = 0;
let stepInFlight = false;
let pointerDown = false;
let swapGeneration = 0;

function fmtBytes(n: number): string {
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)} MB`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)} KB`;
  return `${n} B`;
}

function fmtMs(ms: number): string {
  return `${Math.round(ms)}ms`;
}

function storageGet(key: string): string | null {
  try {
    return window.localStorage.getItem(`${STORAGE_PREFIX}.${key}`);
  } catch {
    return null;
  }
}

function storageSet(key: string, value: string): void {
  try {
    window.localStorage.setItem(`${STORAGE_PREFIX}.${key}`, value);
  } catch {
    // Ignore quota/private-mode errors.
  }
}

function storageRemove(key: string): void {
  try {
    window.localStorage.removeItem(`${STORAGE_PREFIX}.${key}`);
  } catch {
    // Ignore storage errors.
  }
}

function setFocusedPane(which: "code" | "render" | "output"): void {
  paneCode.classList.toggle("is-focused", which === "code");
  paneRender.classList.toggle("is-focused", which === "render");
  paneOutput.classList.toggle("is-focused", which === "output");
}

function applyTheme(theme: "dark" | "light"): void {
  document.documentElement.dataset.theme = theme;
  storageSet("theme", theme);
}

function toggleTheme(): void {
  const cur = document.documentElement.dataset.theme === "light" ? "light" : "dark";
  applyTheme(cur === "dark" ? "light" : "dark");
}

function setOutputOpen(open: boolean): void {
  outputOpen = open;
  paneOutput.classList.toggle("is-hidden", !open);
  updateTopBarButtons();
}

function isSourceModifiedFromExample(): boolean {
  if (!activeExample) return false;
  return codeEl.value !== activeExample.source;
}

function isSourceDirtySinceCompile(): boolean {
  if (lastSubmittedSource === null) return false;
  return codeEl.value !== lastSubmittedSource;
}

function updateTopBarButtons(): void {
  const dirty = isSourceDirtySinceCompile();
  btnCompile.disabled = !toolchainReady;
  btnCompile.textContent = compiling ? "[COMPILING]" : dirty ? "[SAVE*]" : "[SAVE]";
  btnCompile.classList.toggle("is-dirty", dirty && !compiling);

  btnAuto.textContent = autoCompile ? "[AUTO:ON]" : "[AUTO:OFF]";

  const hasErr = lastCompileOk === false || runtimeError !== null;
  btnOutput.textContent = hasErr ? "[OUTPUT*]" : "[OUTPUT]";
  btnOutput.classList.toggle("is-alert", hasErr);

  const fname = activeExample ? activeExample.filename : "sketch.rs";
  const modMark = isSourceModifiedFromExample() ? "*" : "";
  codePaneTitle.textContent = `[1: CODE -- ${fname}${modMark}]`;
}

function updateCursorReadout(): void {
  const pos = offsetToLineCol(codeEl.value, codeEl.selectionStart ?? 0);
  statusCursor.textContent = `LN ${pos.line} COL ${pos.col}`;
}

function updateCodeDecorations(): void {
  const lines = codeEl.value.split("\n");
  const lineCount = Math.max(1, lines.length);

  // Map 1-based line number -> highest severity + combined messages
  const lineDiag = new Map<
    number,
    { severity: "error" | "warning"; messages: string[] }
  >();
  for (const d of currentDiagnostics) {
    const existing = lineDiag.get(d.line);
    const label = `${d.code ? `[${d.code}] ` : ""}${d.message} (${d.line}:${d.col})`;
    if (!existing) {
      lineDiag.set(d.line, { severity: d.severity, messages: [label] });
    } else {
      if (d.severity === "error") existing.severity = "error";
      existing.messages.push(label);
    }
  }

  const gutterFrag = document.createDocumentFragment();
  const hlFrag = document.createDocumentFragment();

  for (let ln = 1; ln <= lineCount; ln++) {
    const info = lineDiag.get(ln);
    const isJump = jumpHighlightLine === ln;

    const gRow = document.createElement("div");
    gRow.className = "gutter-row";
    if (info?.severity === "error") gRow.classList.add("is-error");
    else if (info?.severity === "warning") gRow.classList.add("is-warning");
    if (isJump) gRow.classList.add("is-jump");
    if (info) gRow.title = info.messages.join("\n");

    const badge = document.createElement("span");
    badge.className = "gutter-badge";
    if (info?.severity === "error") {
      badge.classList.add("is-error");
      badge.textContent = "[E]";
    } else if (info?.severity === "warning") {
      badge.classList.add("is-warning");
      badge.textContent = "[W]";
    } else {
      badge.textContent = "   ";
    }

    const num = document.createElement("span");
    num.className = "gutter-num";
    num.textContent = String(ln);

    gRow.append(badge, num);
    gutterFrag.appendChild(gRow);

    const hRow = document.createElement("div");
    hRow.className = "hl-row";
    if (info?.severity === "error") hRow.classList.add("is-error");
    else if (info?.severity === "warning") hRow.classList.add("is-warning");
    else if (isJump) hRow.classList.add("is-jump");
    hlFrag.appendChild(hRow);
  }

  // Vim-style `~` tildes on visible empty rows below EOF (matches desktop editor)
  const visibleRows = Math.ceil(codeEl.clientHeight / LINE_HEIGHT_PX) + 2;
  const tildeCount = Math.max(0, visibleRows - lineCount);
  for (let i = 0; i < tildeCount; i++) {
    const tRow = document.createElement("div");
    tRow.className = "gutter-tilde";
    tRow.textContent = "~";
    gutterFrag.appendChild(tRow);
  }

  codeGutter.replaceChildren(gutterFrag);
  codeHighlights.replaceChildren(hlFrag);
  syncCodeScroll();
}

function syncCodeScroll(): void {
  codeGutter.scrollTop = codeEl.scrollTop;
  codeHighlights.scrollTop = codeEl.scrollTop;
}

function jumpToLineCol(line: number, col: number): void {
  const offset = lineColToOffset(codeEl.value, line, col);
  jumpHighlightLine = line;
  setFocusedPane("code");
  codeEl.focus();
  codeEl.setSelectionRange(offset, offset);

  const targetScrollTop = Math.max(
    0,
    (line - 1) * LINE_HEIGHT_PX - codeEl.clientHeight / 3,
  );
  codeEl.scrollTop = targetScrollTop;
  updateCodeDecorations();
  updateCursorReadout();
}

function renderOutputPane(rawCompilerText: string, hasError: boolean): void {
  diagListEl.replaceChildren();
  for (const diag of currentDiagnostics) {
    const li = document.createElement("li");
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "diag-item";
    btn.title = `Jump to ${diag.file}:${diag.line}:${diag.col}`;

    const tag = document.createElement("span");
    tag.className = "diag-tag";
    tag.textContent = diag.severity === "error" ? "[E]" : "[W]";

    const loc = document.createElement("span");
    loc.className = "diag-loc";
    loc.textContent = `${diag.file}:${diag.line}:${diag.col}`;

    const msg = document.createElement("span");
    msg.className = "diag-msg";
    msg.textContent = `${diag.code ? `[${diag.code}] ` : ""}${diag.message}`;

    btn.append(tag, loc, msg);
    btn.addEventListener("click", () => jumpToLineCol(diag.line, diag.col));
    li.appendChild(btn);
    diagListEl.appendChild(li);
  }

  const sections: string[] = [];
  if (runtimeError) {
    sections.push(`RUNTIME ERROR:\n${runtimeError}`);
  }
  if (rawCompilerText.trim()) {
    sections.push(rawCompilerText.trim());
  } else if (lastCompileOk === true && !runtimeError) {
    sections.push("Build succeeded with no warnings.");
  }
  if (sketchLogs.length > 0) {
    sections.push(
      `--- SKETCH STDOUT ---\n${sketchLogs.join("\n")}`,
    );
  }

  outputRawEl.textContent = sections.join("\n\n");
  outputRawEl.classList.toggle("has-error", hasError || runtimeError !== null);
}

function applyZoom(): void {
  const factor = Number(selectZoom.value) || 4;
  const w = runner ? runner.width : 128;
  const h = runner ? runner.height : 128;
  canvas.style.width = `${w * factor}px`;
  canvas.style.height = `${h * factor}px`;
}

function updatePlaybackHud(): void {
  const hasRunner = runner !== null;
  btnPlay.disabled = !hasRunner;
  btnRestart.disabled = !hasRunner;
  btnStep.disabled = !hasRunner || playing;
  btnPlay.textContent = playing ? "[PAUSE]" : "[PLAY]";
  btnLoop.textContent = loopPlayback ? "[LOOP:ON]" : "[LOOP:OFF]";

  const loopText = loopPlayback ? "LOOP:ON" : "LOOP:OFF";
  if (!runner) {
    renderPaneMeta.textContent = "128x128 | IDLE";
    statusPlayback.textContent = `IDLE ${loopText}`;
    statusFrame.textContent = "FRAME 0";
    statusCanvas.textContent = "128x128";
    statusBackend.textContent = "---";
    return;
  }

  const backendUpper = runner.backendName.toUpperCase();
  const durPart = runner.duration !== undefined ? `/${runner.duration}` : "";
  const stateLabel =
    !playing && runner.shouldExit && !loopPlayback
      ? "DONE"
      : playing
        ? "PLAY"
        : "PAUSED";

  renderPaneMeta.textContent = `${runner.width}x${runner.height} | ${backendUpper} | ${runner.targetFps} FPS`;
  statusPlayback.textContent = `${stateLabel} ${loopText}`;
  statusFrame.textContent = `FRAME ${runner.frameCount}${durPart}`;
  statusCanvas.textContent = `${runner.width}x${runner.height}`;
  statusBackend.textContent = backendUpper;
}

function updateStatusBarBuild(): void {
  statusBuild.textContent = lastCompileStatusText;
}

function presentFrame(frame: RenderedFrame): void {
  lastFrame = frame;
  if (canvas.width !== frame.width || canvas.height !== frame.height) {
    canvas.width = frame.width;
    canvas.height = frame.height;
    applyZoom();
  }
  const copy = new Uint8ClampedArray(frame.rgba.length);
  copy.set(frame.rgba);
  ctx2d.putImageData(new ImageData(copy, frame.width, frame.height), 0, 0);
  renderOverlay.hidden = true;
  updatePlaybackHud();
}

function stopLoop(): void {
  if (rafId !== null) {
    cancelAnimationFrame(rafId);
    rafId = null;
  }
}

async function stepOnce(): Promise<void> {
  const active = runner;
  if (!active || stepInFlight) return;
  stepInFlight = true;
  try {
    if (active.shouldExit) {
      if (loopPlayback) {
        await active.restart();
      } else {
        playing = false;
        stopLoop();
        updatePlaybackHud();
        return;
      }
    }

    // Re-check in case a hot-reload swapped the runner while awaiting restart.
    if (runner !== active) return;

    const frame = await active.step();
    if (runner !== active) return;

    presentFrame(frame);
    const logs = active.takeLogs();
    if (logs.length > 0) {
      for (const line of logs) {
        sketchLogs.push(line);
        if (sketchLogs.length > MAX_SKETCH_LOGS) sketchLogs.shift();
      }
      renderOutputPane(lastRawCompilerOutput, lastCompileOk === false);
    }

    if (active.shouldExit && !loopPlayback) {
      playing = false;
      stopLoop();
      updatePlaybackHud();
    }
  } catch (err) {
    playing = false;
    stopLoop();
    runtimeError = String(err);
    setOutputOpen(true);
    renderOutputPane(lastRawCompilerOutput, true);
    updateTopBarButtons();
    updatePlaybackHud();
  } finally {
    stepInFlight = false;
  }
}

function tick(nowMs: number): void {
  if (!playing || !runner || document.hidden) {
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
    accumulatorMs = accumulatorMs % intervalMs;
    void stepOnce();
  }

  rafId = requestAnimationFrame(tick);
}

function startLoop(): void {
  stopLoop();
  lastTickMs = 0;
  accumulatorMs = 0;
  if (playing && runner && !document.hidden) {
    rafId = requestAnimationFrame(tick);
  }
}

async function swapRunningSketch(wasmBytes: Uint8Array): Promise<void> {
  const gen = ++swapGeneration;
  const preferWebGpu = selectBackend.value !== "cpu";

  const candidate = await loadSketch(wasmBytes, {
    preferWebGpu,
    images: preloadedImages,
  });

  // If another hot-reload superseded this load while awaiting WebGPU init, drop it.
  if (gen !== swapGeneration) {
    candidate.dispose();
    return;
  }

  let firstFrame: RenderedFrame;
  try {
    firstFrame = await candidate.step();
  } catch (err) {
    candidate.dispose();
    throw err;
  }

  if (gen !== swapGeneration) {
    candidate.dispose();
    return;
  }

  stopLoop();
  const prev = runner;
  runner = candidate;
  lastGoodWasmBytes = wasmBytes;
  runtimeError = null;
  sketchLogs = [...candidate.takeLogs()];

  if (prev) {
    prev.dispose();
  }

  applyZoom();
  presentFrame(firstFrame);
  renderNotice.hidden = true;
  renderNotice.textContent = "";

  if (candidate.shouldExit && !loopPlayback) {
    playing = false;
  } else {
    playing = true;
  }
  updatePlaybackHud();
  if (playing) {
    startLoop();
  }
}

let lastRawCompilerOutput = "";
let compileWaiters: Array<() => void> = [];

function resolveCompileWaiters(): void {
  if (compiling || pendingCompile) return;
  const list = compileWaiters.splice(0, compileWaiters.length);
  for (const fn of list) fn();
}

function scheduleAutoCompile(): void {
  if (!autoCompile || !toolchainReady) return;
  if (debounceTimer !== null) {
    window.clearTimeout(debounceTimer);
  }
  debounceTimer = window.setTimeout(() => {
    debounceTimer = null;
    if (codeEl.value !== lastSubmittedSource) {
      requestCompile();
    }
  }, AUTO_COMPILE_DEBOUNCE_MS);
}

function requestCompile(): void {
  if (debounceTimer !== null) {
    window.clearTimeout(debounceTimer);
    debounceTimer = null;
  }
  if (!toolchainReady || !worker) return;
  if (compiling) {
    pendingCompile = true;
    return;
  }

  const source = codeEl.value;
  const filename = activeExample ? activeExample.filename : "sketch.rs";
  compiling = true;
  pendingCompile = false;
  lastSubmittedSource = source;
  activeJobId = nextJobId++;
  lastCompileStatusText = "COMPILING...";
  outputSummary.textContent = `COMPILING ${filename}...`;
  updateStatusBarBuild();
  updateTopBarButtons();

  worker.postMessage({
    type: "compile",
    id: activeJobId,
    source,
    filename,
  });
}

async function handleCompileResult(msg: WorkerResultMsg): Promise<void> {
  compiling = false;

  // Discard stale compile if a newer edit is already queued.
  const isStale = msg.id !== activeJobId;
  const rawDiag = [msg.stderr, msg.stdout].filter(Boolean).join("\n").trim();

  if (!isStale) {
    lastRawCompilerOutput = rawDiag;
    currentDiagnostics = parseRustcDiagnostics(msg.stderr || "");
    jumpHighlightLine = null;

    if (msg.ok && msg.wasmBytes) {
      lastCompileOk = true;
      lastGoodCompileMs = msg.totalMs;
      const warnCount = currentDiagnostics.filter((d) => d.severity === "warning").length;
      const warnSuffix = warnCount > 0 ? ` (${warnCount}W)` : "";
      const sizeStr = msg.wasmSize ? fmtBytes(msg.wasmSize) : "";

      try {
        await swapRunningSketch(msg.wasmBytes);
        lastCompileStatusText = `READY ${fmtMs(msg.totalMs)}${warnSuffix}`;
        outputSummary.textContent = `OK ${fmtMs(msg.totalMs)} (rustc ${fmtMs(msg.compileMs)} + link ${fmtMs(msg.linkMs)}) | ${sizeStr}`;
        renderOutputPane(rawDiag, false);
      } catch (err) {
        runtimeError = String(err);
        lastCompileStatusText = "RUNTIME ERR -- PREV RUNNING";
        outputSummary.textContent = `RUNTIME ERROR (${fmtMs(msg.totalMs)})`;
        if (runner) {
          renderNotice.hidden = false;
          renderNotice.textContent = "RUNTIME ERROR -- PREVIOUS SKETCH RUNNING";
        }
        setOutputOpen(true);
        renderOutputPane(rawDiag, true);
      }
    } else {
      lastCompileOk = false;
      const errCount = currentDiagnostics.filter((d) => d.severity === "error").length;
      const countLabel = errCount > 0 ? `${errCount} ERR` : "BUILD ERR";
      const prevSuffix = runner ? " -- PREV RUNNING" : "";
      lastCompileStatusText = `${countLabel} (${fmtMs(msg.totalMs)})${prevSuffix}`;
      outputSummary.textContent = `${countLabel} IN ${fmtMs(msg.totalMs)}${runner ? " | LAST GOOD SKETCH RUNNING" : ""}`;

      if (runner) {
        renderNotice.hidden = false;
        renderNotice.textContent = "COMPILE ERROR -- PREVIOUS SKETCH RUNNING";
      } else {
        renderOverlay.hidden = false;
        renderOverlay.textContent = "COMPILE ERROR\nFIX DIAGNOSTICS IN [3: OUTPUT]";
      }
      setOutputOpen(true);
      renderOutputPane(rawDiag || "Compilation failed with no diagnostic output.", true);
    }

    updateCodeDecorations();
    updateStatusBarBuild();
    updateTopBarButtons();
    updatePlaybackHud();
  }

  if (pendingCompile || codeEl.value !== lastSubmittedSource) {
    pendingCompile = false;
    requestCompile();
  } else {
    resolveCompileWaiters();
  }
}

function onWorkerMessage(ev: MessageEvent<WorkerMsg>): void {
  const msg = ev.data;

  if (msg.type === "progress") {
    const pct =
      msg.total > 0 ? Math.min(100, Math.round((msg.received / msg.total) * 100)) : 0;
    const progressText =
      msg.total > 0
        ? `LOADING TOOLCHAIN ${pct}% (${fmtBytes(msg.received)} / ${fmtBytes(msg.total)})`
        : msg.phase.toUpperCase();
    lastCompileStatusText = progressText;
    outputSummary.textContent = progressText;
    if (!runner) {
      renderOverlay.hidden = false;
      renderOverlay.textContent = `${msg.phase}\n${
        msg.total > 0 ? `${fmtBytes(msg.received)} / ${fmtBytes(msg.total)} (${pct}%)` : ""
      }`;
    }
    updateStatusBarBuild();
    return;
  }

  if (msg.type === "ready") {
    toolchainReady = true;
    const rustcVer = msg.bundleInfo?.rustcVersion ?? "1.96.0-dev";
    lastCompileStatusText = `TOOLCHAIN READY (${fmtMs(msg.timings.totalInitMs)})`;
    outputSummary.textContent = `RUSTC ${rustcVer} READY (${fmtMs(msg.timings.totalInitMs)})`;
    outputRawEl.textContent = `Toolchain initialized in ${fmtMs(msg.timings.totalInitMs)} (download ${fmtMs(msg.timings.downloadMs)}, wasm compile ${fmtMs(msg.timings.wasmCompileMs)}, sysroot ${fmtMs(msg.timings.poolInitMs)}).`;
    updateStatusBarBuild();
    updateTopBarButtons();
    if (codeEl.value.trim().length > 0) {
      requestCompile();
    }
    return;
  }

  if (msg.type === "result") {
    void handleCompileResult(msg);
    return;
  }

  if (msg.type === "error") {
    compiling = false;
    lastCompileOk = false;
    lastCompileStatusText = "WORKER ERROR";
    outputSummary.textContent = "COMPILER WORKER ERROR";
    setOutputOpen(true);
    outputRawEl.textContent = msg.message;
    outputRawEl.classList.add("has-error");
    updateStatusBarBuild();
    updateTopBarButtons();
    resolveCompileWaiters();
  }
}

function selectExampleById(id: string, shouldCompile = true): void {
  const ex = examples.find((e) => e.id === id) ?? examples[0];
  if (!ex) return;
  activeExample = ex;
  exampleSelect.value = ex.id;
  storageSet("activeExample", ex.id);

  const saved = storageGet(`code.${ex.id}`);
  codeEl.value = saved ?? ex.source;
  codeEl.scrollTop = 0;
  codeEl.setSelectionRange(0, 0);
  jumpHighlightLine = null;
  currentDiagnostics = [];
  updateCodeDecorations();
  updateCursorReadout();
  updateTopBarButtons();

  if (shouldCompile && toolchainReady) {
    requestCompile();
  }
}

function resetCurrentExample(): void {
  if (!activeExample) return;
  storageRemove(`code.${activeExample.id}`);
  codeEl.value = activeExample.source;
  codeEl.scrollTop = 0;
  codeEl.setSelectionRange(0, 0);
  jumpHighlightLine = null;
  updateCodeDecorations();
  updateCursorReadout();
  updateTopBarButtons();
  if (toolchainReady) {
    requestCompile();
  }
}

function updateMouseFromEvent(ev: MouseEvent, pressed: boolean): void {
  if (!runner) return;
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return;
  const x = ((ev.clientX - rect.left) / rect.width) * runner.width;
  const y = ((ev.clientY - rect.top) / rect.height) * runner.height;
  runner.setMouse(x, y, pressed);
}

function bindEvents(): void {
  paneCode.addEventListener("pointerdown", () => setFocusedPane("code"));
  paneRender.addEventListener("pointerdown", () => setFocusedPane("render"));
  paneOutput.addEventListener("pointerdown", () => setFocusedPane("output"));
  codeEl.addEventListener("focus", () => setFocusedPane("code"));

  codeEl.addEventListener("input", () => {
    if (activeExample) {
      if (codeEl.value === activeExample.source) {
        storageRemove(`code.${activeExample.id}`);
      } else {
        storageSet(`code.${activeExample.id}`, codeEl.value);
      }
    }
    jumpHighlightLine = null;
    updateCodeDecorations();
    updateCursorReadout();
    updateTopBarButtons();
    scheduleAutoCompile();
  });

  codeEl.addEventListener("scroll", syncCodeScroll);
  codeEl.addEventListener("keyup", updateCursorReadout);
  codeEl.addEventListener("click", updateCursorReadout);

  codeEl.addEventListener("keydown", (ev) => {
    if (ev.key === "Tab") {
      ev.preventDefault();
      const start = codeEl.selectionStart;
      const end = codeEl.selectionEnd;
      codeEl.value = `${codeEl.value.slice(0, start)}    ${codeEl.value.slice(end)}`;
      codeEl.setSelectionRange(start + 4, start + 4);
      codeEl.dispatchEvent(new Event("input"));
    }
  });

  window.addEventListener("keydown", (ev) => {
    const mod = ev.metaKey || ev.ctrlKey;
    if (!mod) return;
    const key = ev.key.toLowerCase();

    if (key === "s" || ev.key === "Enter") {
      ev.preventDefault();
      requestCompile();
    } else if (key === "i") {
      ev.preventDefault();
      toggleTheme();
    } else if (key === "j") {
      ev.preventDefault();
      setOutputOpen(!outputOpen);
    } else if (key === "l") {
      ev.preventDefault();
      loopPlayback = !loopPlayback;
      updatePlaybackHud();
    } else if (key === "p") {
      ev.preventDefault();
      btnPlay.click();
    }
  });

  exampleSelect.addEventListener("change", () => {
    selectExampleById(exampleSelect.value, true);
  });

  btnReset.addEventListener("click", resetCurrentExample);
  btnCompile.addEventListener("click", requestCompile);

  btnAuto.addEventListener("click", () => {
    autoCompile = !autoCompile;
    if (!autoCompile && debounceTimer !== null) {
      window.clearTimeout(debounceTimer);
      debounceTimer = null;
    }
    updateTopBarButtons();
  });

  btnOutput.addEventListener("click", () => setOutputOpen(!outputOpen));
  btnTheme.addEventListener("click", toggleTheme);

  btnClearOutput.addEventListener("click", () => {
    sketchLogs = [];
    lastRawCompilerOutput = "";
    renderOutputPane("", lastCompileOk === false);
  });

  btnPlay.addEventListener("click", async () => {
    if (!runner) return;
    if (!playing && runner.shouldExit) {
      await runner.restart();
      playing = true;
      await stepOnce();
      startLoop();
    } else {
      playing = !playing;
      updatePlaybackHud();
      if (playing) {
        startLoop();
      } else {
        stopLoop();
      }
    }
  });

  btnRestart.addEventListener("click", async () => {
    if (!runner) return;
    stopLoop();
    runtimeError = null;
    sketchLogs = [];
    await runner.restart();
    await stepOnce();
    if (runner && (!runner.shouldExit || loopPlayback)) {
      playing = true;
      startLoop();
    }
    updatePlaybackHud();
  });

  btnStep.addEventListener("click", async () => {
    if (!runner) return;
    playing = false;
    stopLoop();
    await stepOnce();
    updatePlaybackHud();
  });

  btnLoop.addEventListener("click", () => {
    loopPlayback = !loopPlayback;
    updatePlaybackHud();
  });

  selectZoom.addEventListener("change", applyZoom);

  selectBackend.addEventListener("change", () => {
    if (lastGoodWasmBytes) {
      void swapRunningSketch(lastGoodWasmBytes).catch((err) => {
        runtimeError = String(err);
        setOutputOpen(true);
        renderOutputPane(lastRawCompilerOutput, true);
      });
    }
  });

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

  // Permacomputing: zero render loop work when tab is backgrounded.
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      stopLoop();
    } else if (playing && runner) {
      startLoop();
    }
  });

  window.addEventListener("resize", () => updateCodeDecorations());
}

async function preloadDefaultImages(): Promise<void> {
  try {
    const resp = await fetch("../examples/img/hipparchia.png");
    if (resp.ok) {
      const bytes = new Uint8Array(await resp.arrayBuffer());
      preloadedImages = [{ path: "examples/img/hipparchia.png", bytes }];
    }
  } catch {
    // Optional image asset; ignore if unavailable.
  }
}

async function loadExamples(): Promise<void> {
  const resp = await fetch("../rustc/dist/examples.json");
  if (!resp.ok) {
    throw new Error(`HTTP ${resp.status} loading examples.json`);
  }
  examples = (await resp.json()) as ExampleEntry[];
  exampleSelect.replaceChildren();
  for (const ex of examples) {
    const opt = document.createElement("option");
    opt.value = ex.id;
    opt.textContent = ex.filename;
    exampleSelect.appendChild(opt);
  }

  const savedExample = storageGet("activeExample");
  const initialId =
    savedExample && examples.some((e) => e.id === savedExample)
      ? savedExample
      : examples[0]?.id;
  if (initialId) {
    selectExampleById(initialId, false);
  }
}

function waitForIdleCompile(): Promise<void> {
  if (!compiling && !pendingCompile) {
    return Promise.resolve();
  }
  return new Promise((resolve) => {
    compileWaiters.push(resolve);
  });
}

function hashRgba(rgba: Uint8Array): string {
  // Deterministic 32-bit FNV-1a digest for pixel-change verification.
  let h = 0x811c9dc5;
  for (let i = 0; i < rgba.length; i++) {
    h ^= rgba[i];
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h.toString(16).padStart(8, "0");
}

declare global {
  interface Window {
    __hipparchiaEditor?: {
      getState: () => {
        toolchainReady: boolean;
        compiling: boolean;
        lastCompileOk: boolean | null;
        lastGoodCompileMs: number;
        activeExampleId: string | null;
        backend: string | null;
        width: number;
        height: number;
        frameCount: number;
        playing: boolean;
        loopPlayback: boolean;
        diagnostics: CompilerDiagnostic[];
        runtimeError: string | null;
        frameHash: string | null;
        nonBlackPixels: number;
      };
      selectExample: (id: string) => void;
      setCode: (src: string) => void;
      compileNow: () => Promise<void>;
      waitForIdle: () => Promise<void>;
    };
  }
}

window.__hipparchiaEditor = {
  getState: () => {
    let nonBlackPixels = 0;
    if (lastFrame) {
      const d = lastFrame.rgba;
      for (let i = 0; i < d.length; i += 4) {
        if (d[i] > 20 || d[i + 1] > 20 || d[i + 2] > 20) {
          nonBlackPixels += 1;
        }
      }
    }
    return {
      toolchainReady,
      compiling,
      lastCompileOk,
      lastGoodCompileMs,
      activeExampleId: activeExample?.id ?? null,
      backend: runner ? runner.backendName : null,
      width: runner ? runner.width : 0,
      height: runner ? runner.height : 0,
      frameCount: runner ? runner.frameCount : 0,
      playing,
      loopPlayback,
      diagnostics: currentDiagnostics,
      runtimeError,
      frameHash: lastFrame ? hashRgba(lastFrame.rgba) : null,
      nonBlackPixels,
    };
  },
  selectExample: (id: string) => selectExampleById(id, true),
  setCode: (src: string) => {
    codeEl.value = src;
    codeEl.dispatchEvent(new Event("input"));
  },
  compileNow: async () => {
    requestCompile();
    await waitForIdleCompile();
  },
  waitForIdle: waitForIdleCompile,
};

async function boot(): Promise<void> {
  const savedTheme = storageGet("theme");
  if (savedTheme === "light" || savedTheme === "dark") {
    applyTheme(savedTheme);
  }

  bindEvents();
  updateTopBarButtons();
  updatePlaybackHud();
  updateStatusBarBuild();

  await Promise.all([
    preloadDefaultImages(),
    loadExamples().catch((err) => {
      outputSummary.textContent = "FAILED TO LOAD EXAMPLES";
      outputRawEl.textContent = String(err);
      outputRawEl.classList.add("has-error");
    }),
  ]);

  // Reuse the unmodified rustc-in-browser compiler Web Worker.
  worker = new Worker("../rustc/worker.js", { type: "module" });
  worker.onmessage = onWorkerMessage;
  worker.onerror = (ev) => {
    lastCompileStatusText = "WORKER FAILED";
    outputSummary.textContent = "WORKER FAILED";
    outputRawEl.textContent = ev.message || String(ev);
    outputRawEl.classList.add("has-error");
    updateStatusBarBuild();
  };
  worker.postMessage({ type: "init" });
}

void boot();
