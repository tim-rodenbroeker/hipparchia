// Main-thread controller for the Hipparchia rustc-in-browser demo page.

const els = {
  exampleSelect: document.getElementById("example-select"),
  errorSnippetBtn: document.getElementById("error-snippet-btn"),
  compileBtn: document.getElementById("compile-btn"),
  downloadBtn: document.getElementById("download-btn"),
  code: document.getElementById("code"),
  statusPill: document.getElementById("status-pill"),
  progressBar: document.getElementById("progress-bar"),
  progressWrap: document.getElementById("progress-wrap"),
  progressLabel: document.getElementById("progress-label"),
  metricsGrid: document.getElementById("metrics-grid"),
  diagnostics: document.getElementById("diagnostics"),
  verifyBox: document.getElementById("verify-box"),
  toolchainInfo: document.getElementById("toolchain-info"),
};

let worker = null;
let ready = false;
let compiling = false;
let nextJobId = 1;
let lastWasmBytes = null;
let lastFilename = "sketch.wasm";
let examples = [];
let pendingResolvers = new Map();
let initTimings = null;
let manifestData = null;

function fmtBytes(n) {
  if (n >= 1e6) return `${(n / 1e6).toFixed(2)} MB`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)} KB`;
  return `${n} B`;
}

function fmtMs(ms) {
  return `${ms.toFixed(1)} ms`;
}

function setStatus(text, kind = "idle") {
  els.statusPill.textContent = text;
  els.statusPill.dataset.kind = kind;
}

// Smoke-verify the produced wasm32-unknown-unknown module directly in the browser:
// checks WebAssembly.compile, import modules, exports, and runs main() + hp_setup() + hp_draw()
// against a recording "hipparchia" import stub to verify zero traps & valid ABI.
async function smokeVerifyWasm(wasmBytes) {
  const valid = WebAssembly.validate(wasmBytes);
  const mod = await WebAssembly.compile(wasmBytes);
  const imports = WebAssembly.Module.imports(mod);
  const exports = WebAssembly.Module.exports(mod);
  const importModules = [...new Set(imports.map((i) => i.module))];

  const calls = [];
  let memory = null;
  const dec = new TextDecoder();
  const readStr = (ptr, len) => {
    if (!memory) return "";
    return dec.decode(new Uint8Array(memory.buffer, ptr, len));
  };

  let canvasW = 128;
  let canvasH = 128;
  const hostObj = { hipparchia: {} };
  for (const imp of imports) {
    if (imp.module !== "hipparchia") {
      throw new Error(`Unexpected wasm import module "${imp.module}" (symbol ${imp.name})`);
    }
    hostObj.hipparchia[imp.name] = (...args) => {
      if (imp.name === "hp_set_sketch_name" || imp.name === "hp_panic" || imp.name === "hp_println") {
        calls.push(`${imp.name}(${JSON.stringify(readStr(args[0], args[1]))})`);
        return 0;
      }
      if (imp.name === "hp_size") {
        canvasW = Math.min(128, args[0] || 128);
        canvasH = Math.min(128, args[1] || 128);
      }
      if (imp.name === "hp_width") return canvasW;
      if (imp.name === "hp_height") return canvasH;
      if (imp.name === "hp_frame_count") return 1n;
      if (imp.name === "hp_mouse_x" || imp.name === "hp_mouse_y") return 0.0;
      if (imp.name === "hp_mouse_pressed") return 0;
      if (imp.name === "hp_random_seed") return 42n;
      if (imp.name === "hp_is_recording_gif") return 0;
      if (imp.name === "hp_save_gif_to") return 0;
      if (calls.length < 24) {
        const fmt = args.map((a) => (typeof a === "bigint" ? `${a}n` : Number.isInteger(a) ? String(a) : a.toFixed(2))).join(", ");
        calls.push(`${imp.name}(${fmt})`);
      }
      return 0;
    };
  }

  const inst = new WebAssembly.Instance(mod, hostObj);
  memory = inst.exports.memory;
  if (typeof inst.exports.main === "function") inst.exports.main();
  if (typeof inst.exports.hp_setup === "function") inst.exports.hp_setup();
  if (typeof inst.exports.hp_draw === "function") inst.exports.hp_draw();

  return {
    valid,
    importCount: imports.length,
    importModules,
    exports: exports.map((e) => `${e.name} (${e.kind})`),
    totalHostCalls: calls.length,
    sampleCalls: calls.slice(0, 12),
    memoryPages: memory ? memory.buffer.byteLength / 65536 : 0,
  };
}

function renderMetrics(res) {
  const items = [
    ["Total", fmtMs(res.totalMs)],
    ["rustc.wasm", fmtMs(res.compileMs)],
    ["riwl_wasm link", fmtMs(res.linkMs)],
    ["Run type", res.cold ? "Cold (1st)" : "Warm"],
    ["Output .wasm", res.ok ? fmtBytes(res.wasmSize) : "—"],
    ["Object .o", res.objSize ? fmtBytes(res.objSize) : "—"],
  ];
  els.metricsGrid.innerHTML = items
    .map(
      ([k, v]) =>
        `<div class="metric"><div class="metric-label">${k}</div><div class="metric-value">${v}</div></div>`,
    )
    .join("");
}

function escapeHtml(s) {
  return s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
}

function compileSource(source, filename = "sketch.rs") {
  if (!ready) return Promise.reject(new Error("Toolchain not ready yet"));
  if (compiling) return Promise.reject(new Error("Compile already in progress"));
  compiling = true;
  els.compileBtn.disabled = true;
  els.downloadBtn.disabled = true;
  setStatus("Compiling...", "working");
  els.diagnostics.textContent = "Running rustc.wasm (--target wasm32-unknown-unknown --emit=obj) + riwl_wasm.wasm...";
  els.verifyBox.innerHTML = "";

  const id = nextJobId++;
  return new Promise((resolve, reject) => {
    pendingResolvers.set(id, { resolve, reject, filename });
    worker.postMessage({ type: "compile", id, source, filename });
  });
}

async function onWorkerMessage(ev) {
  const msg = ev.data;
  if (msg.type === "progress") {
    const pct = msg.total > 0 ? Math.min(100, (msg.received / msg.total) * 100) : 0;
    els.progressBar.style.width = `${pct.toFixed(1)}%`;
    els.progressLabel.textContent = msg.total
      ? `${msg.phase} (${fmtBytes(msg.received)} / ${fmtBytes(msg.total)})`
      : msg.phase;
    return;
  }

  if (msg.type === "ready") {
    ready = true;
    initTimings = msg.timings;
    manifestData = msg.manifest;
    els.progressWrap.hidden = true;
    els.compileBtn.disabled = false;
    setStatus(`Ready (${fmtMs(msg.timings.totalInitMs)} init)`, "ok");
    const sabNote = typeof SharedArrayBuffer === "undefined" ? "no SharedArrayBuffer" : "SharedArrayBuffer not used";
    const totals = msg.manifest?.totals;
    els.toolchainInfo.textContent =
      `${msg.bundleInfo.rustcVersion} (Cranelift + riwl) • target: ${msg.bundleInfo.target} • ` +
      (totals ? `assets: ${fmtBytes(totals.raw)} raw / ${fmtBytes(totals.brotli)} br / ${fmtBytes(totals.gzip)} gz • ` : "") +
      `crossOriginIsolated=${self.crossOriginIsolated} (${sabNote})`;
    window.__hipparchiaReady = true;
    return;
  }

  if (msg.type === "result") {
    compiling = false;
    els.compileBtn.disabled = false;
    const pending = pendingResolvers.get(msg.id);
    pendingResolvers.delete(msg.id);

    renderMetrics(msg);
    const diagText = [msg.stderr, msg.stdout].filter(Boolean).join("\n").trim();

    if (msg.ok) {
      lastWasmBytes = msg.wasmBytes;
      const base = (pending?.filename || "sketch.rs").replace(/\.rs$/, "");
      lastFilename = `${base}.wasm`;
      els.downloadBtn.disabled = false;
      setStatus(`Compiled in ${fmtMs(msg.totalMs)}`, "ok");
      els.diagnostics.textContent = diagText || "(no warnings or errors)";
      els.verifyBox.hidden = false;

      try {
        const verify = await smokeVerifyWasm(msg.wasmBytes);
        els.verifyBox.innerHTML =
          `<div class="verify-ok"><strong>Browser WebAssembly verification passed</strong> — ` +
          `valid=${verify.valid}, exports=[${escapeHtml(verify.exports.join(", "))}], ` +
          `imports=${verify.importCount} from [${escapeHtml(verify.importModules.join(", "))}] (0 WASI/env), ` +
          `guest memory=${verify.memoryPages} pages (${verify.memoryPages * 64} KB).</div>` +
          `<div class="verify-calls"><strong>Frame 1 host trace:</strong> <code>${escapeHtml(verify.sampleCalls.join(" → "))}</code></div>`;
        if (pending) pending.resolve({ ...msg, verify });
      } catch (err) {
        els.verifyBox.innerHTML = `<div class="verify-err">Browser instantiate verification failed: ${escapeHtml(String(err))}</div>`;
        if (pending) pending.resolve({ ...msg, verifyError: String(err) });
      }
    } else {
      lastWasmBytes = null;
      els.downloadBtn.disabled = true;
      setStatus(`Failed (${fmtMs(msg.totalMs)})`, "err");
      els.diagnostics.textContent = diagText || "Compilation failed with no diagnostic output.";
      els.verifyBox.innerHTML = "";
      els.verifyBox.hidden = true;
      if (pending) pending.resolve(msg);
    }
    return;
  }

  if (msg.type === "error") {
    compiling = false;
    els.compileBtn.disabled = !ready;
    setStatus("Worker error", "err");
    els.diagnostics.textContent = msg.message;
    if (msg.id && pendingResolvers.has(msg.id)) {
      const { reject } = pendingResolvers.get(msg.id);
      pendingResolvers.delete(msg.id);
      reject(new Error(msg.message));
    }
  }
}

async function boot() {
  // Load examples
  try {
    const resp = await fetch("./dist/examples.json");
    if (resp.ok) {
      examples = await resp.json();
      els.exampleSelect.innerHTML = examples
        .map((ex, i) => `<option value="${i}">${escapeHtml(ex.label)}</option>`)
        .join("");
      if (examples.length > 0) {
        els.code.value = examples[0].source;
      }
    }
  } catch (err) {
    console.warn("Could not load examples.json:", err);
  }

  els.exampleSelect.addEventListener("change", () => {
    const ex = examples[Number(els.exampleSelect.value)];
    if (ex) els.code.value = ex.source;
  });

  els.errorSnippetBtn.addEventListener("click", () => {
    els.code.value = [
      "use hipparchia::prelude::*;",
      "",
      "struct Broken;",
      "impl Sketch for Broken {",
      "    fn draw(&mut self, h: &mut Context) {",
      '        h.background("not_a_u8"); // intentional type error',
      "    }",
      "}",
      "fn main() { hipparchia::run(Broken); }",
      "",
    ].join("\n");
  });

  els.code.addEventListener("keydown", (ev) => {
    if ((ev.metaKey || ev.ctrlKey) && ev.key === "Enter") {
      ev.preventDefault();
      if (ready && !compiling) triggerCompileFromUI();
    } else if (ev.key === "Tab") {
      ev.preventDefault();
      const start = els.code.selectionStart;
      const end = els.code.selectionEnd;
      els.code.value = els.code.value.slice(0, start) + "    " + els.code.value.slice(end);
      els.code.selectionStart = els.code.selectionEnd = start + 4;
    }
  });

  els.compileBtn.addEventListener("click", triggerCompileFromUI);
  els.downloadBtn.addEventListener("click", () => {
    if (!lastWasmBytes) return;
    const blob = new Blob([lastWasmBytes], { type: "application/wasm" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = lastFilename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  });

  // Start compiler Web Worker
  setStatus("Loading toolchain...", "working");
  worker = new Worker("./worker.js", { type: "module" });
  worker.onmessage = onWorkerMessage;
  worker.onerror = (err) => {
    setStatus("Worker failed", "err");
    els.diagnostics.textContent = err.message || String(err);
  };
  worker.postMessage({ type: "init" });
}

function triggerCompileFromUI() {
  const ex = examples[Number(els.exampleSelect.value)];
  const filename = ex ? ex.filename : "sketch.rs";
  compileSource(els.code.value, filename).catch((err) => {
    els.diagnostics.textContent = String(err);
  });
}

// Programmatic hook used by automated Chrome benchmarking & verification
window.__hipparchiaDemo = {
  isReady: () => ready,
  getExamples: () => examples,
  getInitTimings: () => initTimings,
  getManifest: () => manifestData,
  selectExample: (id) => {
    const idx = examples.findIndex((e) => e.id === id);
    if (idx < 0) throw new Error(`Unknown example: ${id}`);
    els.exampleSelect.value = String(idx);
    els.code.value = examples[idx].source;
    return examples[idx];
  },
  compileCurrent: async () => {
    const ex = examples[Number(els.exampleSelect.value)];
    const filename = ex ? ex.filename : "sketch.rs";
    const res = await compileSource(els.code.value, filename);
    return {
      ok: res.ok,
      cold: res.cold,
      compileMs: res.compileMs,
      linkMs: res.linkMs,
      totalMs: res.totalMs,
      objSize: res.objSize,
      wasmSize: res.wasmSize,
      rustcMemBytes: res.rustcMemBytes,
      linkerMemBytes: res.linkerMemBytes,
      verify: res.verify,
      stderr: res.stderr,
    };
  },
  getLastWasmBase64: () => {
    if (!lastWasmBytes) return null;
    let bin = "";
    const chunk = 0x8000;
    for (let i = 0; i < lastWasmBytes.length; i += chunk) {
      bin += String.fromCharCode(...lastWasmBytes.subarray(i, i + chunk));
    }
    return btoa(bin);
  },
};

boot();
