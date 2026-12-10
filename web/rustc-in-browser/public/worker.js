// Web Worker running rustc.wasm (Cranelift + clif2wasm, wasm32-wasip1) and
// riwl_wasm.wasm (wasm32-unknown-unknown static linker) entirely off the main
// thread. Single-threaded — requires NO SharedArrayBuffer and NO COOP/COEP.

import {
  ConsoleStdout,
  File,
  OpenFile,
  Directory,
  PreopenDirectory,
  WASI,
} from "./dist/vendor/browser_wasi_shim/index.js";

let rustcModule = null;
let linkerExports = null;
let rmetaFiles = null; // Map<relPath, File>
let hipparchiaRlibFile = null; // File
let compileCount = 0;

const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder();

function parseBundle(bytes) {
  const magic = textDecoder.decode(bytes.subarray(0, 6));
  if (magic !== "HPBR1\n") {
    throw new Error(`Invalid sysroot bundle magic: ${JSON.stringify(magic)}`);
  }
  const indexLen = new DataView(bytes.buffer, bytes.byteOffset + 6, 4).getUint32(0, true);
  const index = JSON.parse(textDecoder.decode(bytes.subarray(10, 10 + indexLen)));
  const base = 10 + indexLen;
  const entries = [];
  for (const f of index.files) {
    entries.push({
      path: f.p,
      bytes: bytes.subarray(base + f.o, base + f.o + f.l),
    });
  }
  return { index, entries };
}

async function fetchWithProgress(url, onChunk) {
  const resp = await fetch(url);
  if (!resp.ok) throw new Error(`HTTP ${resp.status} fetching ${url}`);
  const reader = resp.body.getReader();
  const chunks = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    chunks.push(value);
    total += value.byteLength;
    onChunk(value.byteLength);
  }
  const out = new Uint8Array(total);
  let off = 0;
  for (const c of chunks) {
    out.set(c, off);
    off += c.byteLength;
  }
  return out;
}

function buildSysrootPreopen() {
  const root = new Map();
  const dirFor = (segs) => {
    let cur = root;
    for (const seg of segs) {
      if (!cur.has(seg)) cur.set(seg, new Map());
      cur = cur.get(seg);
    }
    return cur;
  };
  for (const [relPath, file] of rmetaFiles) {
    const segs = relPath.split("/");
    const name = segs.pop();
    dirFor(segs).set(name, file);
  }
  const toDir = (m) =>
    new Directory([...m.entries()].map(([k, v]) => [k, v instanceof Map ? toDir(v) : v]));
  return new PreopenDirectory(
    "/sysroot",
    [...root.entries()].map(([k, v]) => [k, v instanceof Map ? toDir(v) : v]),
  );
}

function linkerWrite(bytes) {
  const ptr = linkerExports.alloc(bytes.length);
  new Uint8Array(linkerExports.memory.buffer, ptr, bytes.length).set(bytes);
  return [ptr, bytes.length];
}

function linkerReadError() {
  const ptr = linkerExports.err_ptr();
  const len = linkerExports.err_len();
  return textDecoder.decode(new Uint8Array(linkerExports.memory.buffer, ptr, len));
}

function initLinkerPool(entries) {
  linkerExports.reset_static_pool();
  for (const { path, bytes } of entries) {
    if (path === "link/allocator_shim.o") {
      const [np, nl] = linkerWrite(textEncoder.encode("allocator_shim.o"));
      const [dp, dl] = linkerWrite(bytes);
      const rc = linkerExports.add_static_object(np, nl, dp, dl);
      linkerExports.dealloc(np, nl);
      linkerExports.dealloc(dp, dl);
      if (rc !== 0) throw new Error(`linker add_static_object: ${linkerReadError()}`);
    } else if (path === "hipparchia/libhipparchia_sketch.rlib" || path.startsWith("link/")) {
      const name = path.split("/").pop();
      const [np, nl] = linkerWrite(textEncoder.encode(name));
      const [dp, dl] = linkerWrite(bytes);
      const rc = linkerExports.add_static_archive(np, nl, dp, dl);
      linkerExports.dealloc(np, nl);
      linkerExports.dealloc(dp, dl);
      if (rc !== 0) throw new Error(`linker add_static_archive(${name}): ${linkerReadError()}`);
    }
  }
}

function makeCaptureStream() {
  const dec = new TextDecoder();
  let text = "";
  const fd = new ConsoleStdout((bytes) => {
    text += dec.decode(bytes, { stream: true });
  });
  return {
    fd,
    finish() {
      text += dec.decode();
      return text;
    },
    get text() {
      return text;
    },
    append(s) {
      text += s;
    },
  };
}

async function handleInit() {
  const t0 = performance.now();
  const manifestResp = await fetch("./dist/manifest.json");
  const manifest = manifestResp.ok ? await manifestResp.json() : null;
  const totalBytes = manifest
    ? manifest.totals.raw
    : 0;

  let received = 0;
  let lastReport = 0;
  const report = (delta, phase) => {
    received += delta;
    const now = performance.now();
    if (now - lastReport > 60 || delta === 0) {
      lastReport = now;
      self.postMessage({ type: "progress", received, total: totalBytes, phase });
    }
  };

  report(0, "Downloading rustc.wasm, sysroot.bundle, and riwl_wasm.wasm...");
  const [rustcBytes, bundleBytes, linkerBytes] = await Promise.all([
    fetchWithProgress("./dist/rustc.wasm", (n) => report(n, "Downloading toolchain...")),
    fetchWithProgress("./dist/sysroot.bundle", (n) => report(n, "Downloading toolchain...")),
    fetchWithProgress("./dist/riwl_wasm.wasm", (n) => report(n, "Downloading toolchain...")),
  ]);
  const downloadMs = performance.now() - t0;

  self.postMessage({
    type: "progress",
    received: totalBytes || received,
    total: totalBytes || received,
    phase: "Compiling rustc.wasm & parsing sysroot...",
  });

  const tCompileWasm0 = performance.now();
  const [rMod, lMod] = await Promise.all([
    WebAssembly.compile(rustcBytes),
    WebAssembly.compile(linkerBytes),
  ]);
  rustcModule = rMod;
  linkerExports = new WebAssembly.Instance(lMod).exports;
  const wasmCompileMs = performance.now() - tCompileWasm0;

  const tSys0 = performance.now();
  const { index, entries } = parseBundle(bundleBytes);
  rmetaFiles = new Map();
  for (const { path, bytes } of entries) {
    if (path.startsWith("rmeta/")) {
      rmetaFiles.set(path.slice("rmeta/".length), new File(bytes.slice()));
    } else if (path === "hipparchia/libhipparchia_sketch.rlib") {
      hipparchiaRlibFile = new File(bytes.slice());
    }
  }
  initLinkerPool(entries);
  const poolInitMs = performance.now() - tSys0;

  self.postMessage({
    type: "ready",
    manifest,
    bundleInfo: index,
    timings: {
      downloadMs,
      wasmCompileMs,
      poolInitMs,
      totalInitMs: performance.now() - t0,
    },
  });
}

function handleCompile(msg) {
  const { id, source, filename = "sketch.rs" } = msg;
  const isCold = compileCount === 0;
  compileCount += 1;

  const tTotal0 = performance.now();
  const stdin = new OpenFile(new File([]));
  const stdout = makeCaptureStream();
  const stderr = makeCaptureStream();

  const srcBytes = textEncoder.encode(source);
  const workDir = new PreopenDirectory("/work", [[filename, new File(srcBytes)]]);
  const sysrootDir = buildSysrootPreopen();
  const hipparchiaDir = new PreopenDirectory("/hipparchia", [
    ["libhipparchia_sketch.rlib", hipparchiaRlibFile],
  ]);

  const args = [
    "rustc",
    "--sysroot",
    "/sysroot",
    "--edition",
    "2021",
    "--crate-type",
    "bin",
    "--target",
    "wasm32-unknown-unknown",
    "-Cpanic=abort",
    "-Coverflow-checks=off",
    "--emit=obj",
    "--color",
    "never",
    "--extern",
    "hipparchia=/hipparchia/libhipparchia_sketch.rlib",
    `/work/${filename}`,
    "-o",
    "/work/sketch.o",
  ];
  const env = ["CLIF2WASM_OBJECT=1"];

  const wasi = new WASI(args, env, [stdin, stdout.fd, stderr.fd, workDir, sysrootDir, hipparchiaDir], {
    debug: false,
  });

  const tCompile0 = performance.now();
  let exitCode = 0;
  let rustcMemBytes = 0;
  try {
    const inst = new WebAssembly.Instance(rustcModule, {
      wasi_snapshot_preview1: wasi.wasiImport,
    });
    try {
      exitCode = wasi.start(inst);
    } finally {
      if (inst.exports.memory) {
        rustcMemBytes = inst.exports.memory.buffer.byteLength;
      }
    }
  } catch (err) {
    // rustc.wasm aborts with unreachable after emitting error diagnostics
    // when compilation fails; capture exitCode = 1 and return diagnostics.
    exitCode = 1;
    if (!stderr.text) {
      stderr.append(`\nCompiler trap: ${err?.message || String(err)}\n`);
    }
  }
  const compileMs = performance.now() - tCompile0;

  const outText = stdout.finish();
  const errText = stderr.finish();

  if (exitCode !== 0) {
    self.postMessage({
      type: "result",
      id,
      ok: false,
      cold: isCold,
      compileMs,
      linkMs: 0,
      totalMs: performance.now() - tTotal0,
      rustcMemBytes,
      linkerMemBytes: linkerExports.memory.buffer.byteLength,
      stdout: outText,
      stderr: errText,
    });
    return;
  }

  const objFile = workDir.dir.contents.get("sketch.o");
  if (!objFile || !objFile.data || objFile.data.byteLength === 0) {
    self.postMessage({
      type: "result",
      id,
      ok: false,
      cold: isCold,
      compileMs,
      linkMs: 0,
      totalMs: performance.now() - tTotal0,
      stdout: outText,
      stderr: `${errText}\nInternal error: rustc.wasm exited 0 but /work/sketch.o was not produced.`,
    });
    return;
  }

  const tLink0 = performance.now();
  const [p, l] = linkerWrite(objFile.data);
  const rc = linkerExports.link_sketch_object(p, l);
  linkerExports.dealloc(p, l);
  const linkMs = performance.now() - tLink0;

  if (rc !== 0) {
    const linkErr = linkerReadError();
    self.postMessage({
      type: "result",
      id,
      ok: false,
      cold: isCold,
      compileMs,
      linkMs,
      totalMs: performance.now() - tTotal0,
      stdout: outText,
      stderr: `${errText}\nriwl_wasm linker error:\n${linkErr}`,
    });
    return;
  }

  const wasmBytes = new Uint8Array(
    linkerExports.memory.buffer,
    linkerExports.out_ptr(),
    linkerExports.out_len(),
  ).slice();

  self.postMessage(
    {
      type: "result",
      id,
      ok: true,
      cold: isCold,
      compileMs,
      linkMs,
      totalMs: performance.now() - tTotal0,
      objSize: objFile.data.byteLength,
      wasmSize: wasmBytes.byteLength,
      rustcMemBytes,
      linkerMemBytes: linkerExports.memory.buffer.byteLength,
      stdout: outText,
      stderr: errText,
      wasmBytes,
    },
    [wasmBytes.buffer],
  );
}

self.onmessage = async (ev) => {
  const msg = ev.data;
  try {
    if (msg.type === "init") {
      await handleInit();
    } else if (msg.type === "compile") {
      handleCompile(msg);
    }
  } catch (err) {
    self.postMessage({
      type: "error",
      id: msg.id ?? null,
      message: err?.stack || err?.message || String(err),
    });
  }
};
