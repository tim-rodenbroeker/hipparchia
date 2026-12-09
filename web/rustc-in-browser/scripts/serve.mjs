#!/usr/bin/env node
// Minimal static HTTP server for the rustc-in-browser demo.
// Serves web/rustc-in-browser/public at / and web/rustc-in-browser/dist at /dist/.
// Supports Brotli/Gzip content encoding (cached in memory) to mirror real static
// CDN delivery. Deliberately omits COOP/COEP headers to verify the single-threaded
// toolchain does not require SharedArrayBuffer.

import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const EXP_DIR = path.resolve(__dirname, "..");
const PUBLIC_DIR = path.join(EXP_DIR, "public");
const DIST_DIR = path.join(EXP_DIR, "dist");

const PORT = Number(process.env.PORT || 4173);
const HOST = process.env.HOST || "127.0.0.1";

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".wasm": "application/wasm",
  ".bundle": "application/octet-stream",
  ".svg": "image/svg+xml",
};

const COMPRESSIBLE = new Set([".wasm", ".bundle", ".js", ".mjs", ".html", ".css", ".json"]);
const compressedCache = new Map();

function resolveRequestPath(urlPath) {
  const clean = decodeURIComponent(urlPath.split("?")[0]);
  if (clean.startsWith("/dist/")) {
    const rel = clean.slice("/dist/".length);
    const full = path.resolve(DIST_DIR, rel);
    if (!full.startsWith(DIST_DIR + path.sep)) return null;
    return full;
  }
  const rel = clean === "/" ? "index.html" : clean.replace(/^\/+/, "");
  const full = path.resolve(PUBLIC_DIR, rel);
  if (!full.startsWith(PUBLIC_DIR + path.sep) && full !== PUBLIC_DIR) return null;
  return full;
}

function getCompressed(filePath, mtimeMs, enc) {
  const key = `${filePath}:${mtimeMs}:${enc}`;
  const hit = compressedCache.get(key);
  if (hit) return hit;
  const raw = fs.readFileSync(filePath);
  const out =
    enc === "br"
      ? zlib.brotliCompressSync(raw, {
          params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 6 },
        })
      : zlib.gzipSync(raw, { level: 6 });
  compressedCache.set(key, out);
  return out;
}

const server = http.createServer((req, res) => {
  const filePath = resolveRequestPath(req.url || "/");
  if (!filePath || !fs.existsSync(filePath) || fs.statSync(filePath).isDirectory()) {
    res.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Not found");
    return;
  }

  const stat = fs.statSync(filePath);
  const ext = path.extname(filePath);
  const mime = MIME[ext] || "application/octet-stream";
  const accept = String(req.headers["accept-encoding"] || "");
  const headers = {
    "Content-Type": mime,
    "Cache-Control": "no-cache",
    Vary: "Accept-Encoding",
  };

  if (COMPRESSIBLE.has(ext) && stat.size > 1024) {
    if (accept.includes("br")) {
      const body = getCompressed(filePath, stat.mtimeMs, "br");
      headers["Content-Encoding"] = "br";
      headers["Content-Length"] = String(body.length);
      res.writeHead(200, headers);
      res.end(body);
      return;
    }
    if (accept.includes("gzip")) {
      const body = getCompressed(filePath, stat.mtimeMs, "gzip");
      headers["Content-Encoding"] = "gzip";
      headers["Content-Length"] = String(body.length);
      res.writeHead(200, headers);
      res.end(body);
      return;
    }
  }

  headers["Content-Length"] = String(stat.size);
  res.writeHead(200, headers);
  fs.createReadStream(filePath).pipe(res);
});

server.listen(PORT, HOST, () => {
  console.log(`Hipparchia rustc-in-browser demo listening at http://${HOST}:${PORT}`);
});
