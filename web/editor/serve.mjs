#!/usr/bin/env node
// Single-port static HTTP server for the Hipparchia Web Editor.
// Reuses existing outputs in place without duplicating artifacts:
//   /editor/*        -> web/editor/*
//   /pkg/*           -> web/pkg/*
//   /rustc/dist/*    -> web/rustc-in-browser/dist/*
//   /rustc/*         -> web/rustc-in-browser/public/*
//   /examples/img/*  -> examples/img/*
//   /fonts/*         -> crates/hipparchia-editor/assets/fonts/*
//   /demo/*          -> web/demo/*
//   /                -> 302 redirect to /editor/
//
// Supports Brotli/Gzip content encoding (cached in memory) for large Wasm and
// sysroot assets and omits COOP/COEP headers (not required).

import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const EDITOR_DIR = __dirname;
const WEB_DIR = path.resolve(EDITOR_DIR, "..");
const REPO_ROOT = path.resolve(WEB_DIR, "..");

const PKG_DIR = path.join(WEB_DIR, "pkg");
const DEMO_DIR = path.join(WEB_DIR, "demo");
const RUSTC_PUBLIC_DIR = path.join(WEB_DIR, "rustc-in-browser", "public");
const RUSTC_DIST_DIR = path.join(WEB_DIR, "rustc-in-browser", "dist");
const EXAMPLES_IMG_DIR = path.join(REPO_ROOT, "examples", "img");
const FONTS_DIR = path.join(REPO_ROOT, "crates", "hipparchia-editor", "assets", "fonts");

const PORT = Number(process.env.PORT || 4174);
const HOST = process.env.HOST || "127.0.0.1";

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".webmanifest": "application/manifest+json; charset=utf-8",
  ".wasm": "application/wasm",
  ".bundle": "application/octet-stream",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".ttf": "font/ttf",
};

const COMPRESSIBLE = new Set([
  ".wasm",
  ".bundle",
  ".js",
  ".mjs",
  ".html",
  ".css",
  ".json",
  ".webmanifest",
]);

const compressedCache = new Map();

function safeJoin(rootDir, relPath) {
  const full = path.resolve(rootDir, relPath);
  if (full !== rootDir && !full.startsWith(rootDir + path.sep)) {
    return null;
  }
  return full;
}

function resolveRequestPath(urlPath) {
  const clean = decodeURIComponent(urlPath.split("?")[0]);

  if (clean === "/editor" || clean === "/editor/") {
    return path.join(EDITOR_DIR, "index.html");
  }
  if (clean.startsWith("/editor/rustc/dist/")) {
    return safeJoin(RUSTC_DIST_DIR, clean.slice("/editor/rustc/dist/".length));
  }
  if (clean.startsWith("/editor/rustc/")) {
    return safeJoin(RUSTC_PUBLIC_DIR, clean.slice("/editor/rustc/".length));
  }
  if (clean.startsWith("/editor/examples/img/")) {
    return safeJoin(EXAMPLES_IMG_DIR, clean.slice("/editor/examples/img/".length));
  }
  if (clean.startsWith("/editor/")) {
    return safeJoin(EDITOR_DIR, clean.slice("/editor/".length));
  }
  if (clean.startsWith("/pkg/")) {
    return safeJoin(PKG_DIR, clean.slice("/pkg/".length));
  }
  if (clean.startsWith("/rustc/dist/")) {
    return safeJoin(RUSTC_DIST_DIR, clean.slice("/rustc/dist/".length));
  }
  if (clean.startsWith("/rustc/")) {
    return safeJoin(RUSTC_PUBLIC_DIR, clean.slice("/rustc/".length));
  }
  if (clean.startsWith("/examples/img/")) {
    return safeJoin(EXAMPLES_IMG_DIR, clean.slice("/examples/img/".length));
  }
  if (clean.startsWith("/fonts/")) {
    return safeJoin(FONTS_DIR, clean.slice("/fonts/".length));
  }
  if (clean === "/demo" || clean === "/demo/") {
    return path.join(DEMO_DIR, "index.html");
  }
  if (clean.startsWith("/demo/")) {
    return safeJoin(DEMO_DIR, clean.slice("/demo/".length));
  }
  return null;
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
  const rawUrl = req.url || "/";
  const queryIdx = rawUrl.indexOf("?");
  const cleanPath = queryIdx === -1 ? rawUrl : rawUrl.slice(0, queryIdx);
  const querySuffix = queryIdx === -1 ? "" : rawUrl.slice(queryIdx);

  if (cleanPath === "/" || cleanPath === "/editor") {
    res.writeHead(302, { Location: `/editor/${querySuffix}` });
    res.end();
    return;
  }

  const filePath = resolveRequestPath(rawUrl);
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
  console.log(`Hipparchia Web Editor listening at http://${HOST}:${PORT}/editor/`);
});
