#!/usr/bin/env -S node --no-warnings
// Headless CLI mirror of public/worker.js: compiles a single-file Hipparchia
// sketch to wasm32-unknown-unknown using the exact same dist/rustc.wasm,
// dist/sysroot.bundle, and dist/riwl_wasm.wasm binaries that run in the browser.
//
// Usage: node scripts/compile-cli.mjs <input.rs> <output.wasm>

import { WASI } from "node:wasi";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const DIST_DIR = path.resolve(__dirname, "..", "dist");

const [inputPath, outputPath] = process.argv.slice(2);
if (!inputPath || !outputPath) {
  console.error("Usage: compile-cli.mjs <input.rs> <output.wasm>");
  process.exit(2);
}

const textDecoder = new TextDecoder();
const textEncoder = new TextEncoder();

function parseBundle(bytes) {
  const magic = textDecoder.decode(bytes.subarray(0, 6));
  if (magic !== "HPBR1\n") throw new Error(`Invalid bundle magic: ${magic}`);
  const indexLen = new DataView(bytes.buffer, bytes.byteOffset + 6, 4).getUint32(0, true);
  const index = JSON.parse(textDecoder.decode(bytes.subarray(10, 10 + indexLen)));
  const base = 10 + indexLen;
  return index.files.map((f) => ({
    path: f.p,
    bytes: bytes.subarray(base + f.o, base + f.o + f.l),
  }));
}

const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "hipparchia-wasm-cli-"));
try {
  const sysrootDir = path.join(tmpDir, "sysroot");
  const hipparchiaDir = path.join(tmpDir, "hipparchia");
  const workDir = path.join(tmpDir, "work");
  fs.mkdirSync(workDir, { recursive: true });
  fs.mkdirSync(hipparchiaDir, { recursive: true });

  const entries = parseBundle(fs.readFileSync(path.join(DIST_DIR, "sysroot.bundle")));
  for (const e of entries) {
    if (e.path.startsWith("rmeta/")) {
      const dst = path.join(sysrootDir, e.path.slice("rmeta/".length));
      fs.mkdirSync(path.dirname(dst), { recursive: true });
      fs.writeFileSync(dst, e.bytes);
    } else if (e.path === "hipparchia/libhipparchia_sketch.rlib") {
      fs.writeFileSync(path.join(hipparchiaDir, "libhipparchia_sketch.rlib"), e.bytes);
    }
  }

  const srcName = path.basename(inputPath);
  fs.copyFileSync(inputPath, path.join(workDir, srcName));

  // 1. Compile sketch -> relocatable wasm32-unknown-unknown object via rustc.wasm
  const rustcMod = await WebAssembly.compile(fs.readFileSync(path.join(DIST_DIR, "rustc.wasm")));
  const wasi = new WASI({
    version: "preview1",
    args: [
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
      `/work/${srcName}`,
      "-o",
      "/work/sketch.o",
    ],
    env: { CLIF2WASM_OBJECT: "1" },
    preopens: {
      "/sysroot": sysrootDir,
      "/hipparchia": hipparchiaDir,
      "/work": workDir,
    },
  });
  const rustcInst = new WebAssembly.Instance(rustcMod, wasi.getImportObject());
  const rc = wasi.start(rustcInst);
  if (rc !== 0) process.exit(rc);

  // 2. Link via riwl_wasm.wasm
  const linkerMod = await WebAssembly.compile(fs.readFileSync(path.join(DIST_DIR, "riwl_wasm.wasm")));
  const linker = new WebAssembly.Instance(linkerMod).exports;
  const writeBuf = (bytes) => {
    const ptr = linker.alloc(bytes.length);
    new Uint8Array(linker.memory.buffer, ptr, bytes.length).set(bytes);
    return [ptr, bytes.length];
  };
  const readErr = () =>
    textDecoder.decode(new Uint8Array(linker.memory.buffer, linker.err_ptr(), linker.err_len()));

  linker.reset_static_pool();
  for (const e of entries) {
    if (e.path === "link/allocator_shim.o") {
      const [np, nl] = writeBuf(textEncoder.encode("allocator_shim.o"));
      const [dp, dl] = writeBuf(e.bytes);
      const r = linker.add_static_object(np, nl, dp, dl);
      linker.dealloc(np, nl);
      linker.dealloc(dp, dl);
      if (r !== 0) throw new Error(readErr());
    } else if (e.path === "hipparchia/libhipparchia_sketch.rlib" || e.path.startsWith("link/")) {
      const name = e.path.split("/").pop();
      const [np, nl] = writeBuf(textEncoder.encode(name));
      const [dp, dl] = writeBuf(e.bytes);
      const r = linker.add_static_archive(np, nl, dp, dl);
      linker.dealloc(np, nl);
      linker.dealloc(dp, dl);
      if (r !== 0) throw new Error(readErr());
    }
  }

  const objBytes = fs.readFileSync(path.join(workDir, "sketch.o"));
  const [op, ol] = writeBuf(objBytes);
  const linkRc = linker.link_sketch_object(op, ol);
  linker.dealloc(op, ol);
  if (linkRc !== 0) {
    console.error("riwl_wasm error:", readErr());
    process.exit(1);
  }
  const wasmOut = new Uint8Array(linker.memory.buffer, linker.out_ptr(), linker.out_len()).slice();
  fs.mkdirSync(path.dirname(path.resolve(outputPath)), { recursive: true });
  fs.writeFileSync(outputPath, wasmOut);
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}
