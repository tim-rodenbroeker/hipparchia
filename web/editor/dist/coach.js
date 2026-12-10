// Opt-in local AI Coach for the Hipparchia Web Editor.
//
// - Runs 100% locally in-browser via lazily loaded @mlc-ai/web-llm over WebGPU.
// - Never imports WebLLM or downloads weights until the user explicitly opts in.
// - Model weights are cached lazily by WebLLM (Cache API / IndexedDB) and are
//   never precached by the PWA service worker.
// - Model-agnostic chat messages (no Qwen-specific prompt tokens).
import { COACH_API_CARD, COACH_REFERENCE_DOCS, } from "./coach_catalogue.js";
export const WEBLLM_VERSION = "0.2.89";
export const WEBLLM_MODULE_URL = `https://cdn.jsdelivr.net/npm/@mlc-ai/web-llm@${WEBLLM_VERSION}/+esm`;
export const WEBLLM_RUNTIME_CACHE = "hipparchia-coach-runtime-v1";
/**
 * Editable list of prebuilt `@mlc-ai/web-llm@0.2.89` models.
 * Any model from WebLLM's `prebuiltAppConfig.model_list` can be added here;
 * prompts use standard OpenAI chat messages so each model's own template applies.
 */
export const COACH_WEB_MODELS = [
    {
        id: "Qwen2.5-Coder-1.5B-Instruct-q4f16_1-MLC",
        label: "Qwen2.5-Coder 1.5B",
        downloadMB: 840,
        vramMB: 1630,
        license: "Apache-2.0",
        recommendedRamGB: 8,
        note: "default",
        isDefault: true,
    },
    {
        id: "Qwen2.5-Coder-0.5B-Instruct-q4f16_1-MLC",
        label: "Qwen2.5-Coder 0.5B",
        downloadMB: 276,
        vramMB: 945,
        license: "Apache-2.0",
        recommendedRamGB: 4,
        note: "lightweight",
    },
    {
        id: "Qwen3.5-2B-q4f16_1-MLC",
        label: "Qwen3.5 2B",
        downloadMB: 1030,
        vramMB: 2245,
        license: "Apache-2.0",
        recommendedRamGB: 12,
    },
    {
        id: "SmolLM2-1.7B-Instruct-q4f16_1-MLC",
        label: "SmolLM2 1.7B",
        downloadMB: 1000,
        vramMB: 1774,
        license: "Apache-2.0",
        recommendedRamGB: 8,
    },
    {
        id: "Llama-3.2-1B-Instruct-q4f16_1-MLC",
        label: "Llama 3.2 1B",
        downloadMB: 650,
        vramMB: 879,
        license: "Llama-3.2",
        recommendedRamGB: 4,
    },
];
export function defaultCoachModel() {
    return COACH_WEB_MODELS.find((m) => m.isDefault) ?? COACH_WEB_MODELS[0];
}
export function findCoachModel(id) {
    if (!id)
        return defaultCoachModel();
    return COACH_WEB_MODELS.find((m) => m.id === id) ?? defaultCoachModel();
}
/**
 * Resolves teacher/instructor switch from URL query (`?ai=off`) and saved
 * preference (`ai=off`). When `"off"`, the Coach UI is hidden completely while
 * static API/WGSL autocomplete stays active.
 */
export function parseAiPolicy(search, savedPolicy) {
    try {
        const params = new URLSearchParams(search);
        const param = params.get("ai")?.trim().toLowerCase();
        if (param === "off" || param === "0" || param === "false" || param === "disabled") {
            return "off";
        }
    }
    catch {
        // Ignore malformed query string.
    }
    const saved = savedPolicy?.trim().toLowerCase();
    if (saved === "off" || saved === "0" || saved === "false" || saved === "disabled") {
        return "off";
    }
    return "allowed";
}
export function formatSizeMB(mb) {
    if (mb >= 1000) {
        return `${(mb / 1024).toFixed(2)} GB`;
    }
    return `${Math.round(mb)} MB`;
}
export function formatBytesCompact(bytes) {
    if (bytes >= 1024 * 1024 * 1024) {
        return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
    }
    return `${Math.round(bytes / (1024 * 1024))} MB`;
}
export async function checkStorageForModel(model) {
    const neededBytes = model.downloadMB * 1024 * 1024 * 1.15;
    if (typeof navigator === "undefined" ||
        !navigator.storage ||
        typeof navigator.storage.estimate !== "function") {
        return {
            supported: false,
            usageBytes: 0,
            quotaBytes: 0,
            freeBytes: 0,
            sufficientForModel: true,
            summaryText: "Browser storage estimate unavailable.",
        };
    }
    try {
        const est = await navigator.storage.estimate();
        const usage = est.usage ?? 0;
        const quota = est.quota ?? 0;
        const free = Math.max(0, quota - usage);
        const sufficient = quota === 0 || free >= neededBytes;
        const summaryText = quota > 0
            ? `Storage: ${formatBytesCompact(free)} free (${formatBytesCompact(usage)} used / ${formatBytesCompact(quota)} quota)`
            : "Browser storage quota reported as unknown.";
        return {
            supported: true,
            usageBytes: usage,
            quotaBytes: quota,
            freeBytes: free,
            sufficientForModel: sufficient,
            summaryText,
        };
    }
    catch {
        return {
            supported: false,
            usageBytes: 0,
            quotaBytes: 0,
            freeBytes: 0,
            sufficientForModel: true,
            summaryText: "Could not read browser storage estimate.",
        };
    }
}
/**
 * Feature-detects WebGPU availability (`navigator.gpu.requestAdapter()`).
 * Returns `false` cleanly when WebGPU is absent or blocked.
 */
export async function detectWebGpuSupport() {
    if (typeof navigator === "undefined")
        return false;
    const gpu = navigator.gpu;
    if (!gpu || typeof gpu.requestAdapter !== "function") {
        return false;
    }
    try {
        const adapter = await gpu.requestAdapter();
        return adapter !== null && adapter !== undefined;
    }
    catch {
        return false;
    }
}
// ---------------------------------------------------------------------------
// BM25 reference retrieval & prompt assembly (mirrors desktop coach.rs)
// ---------------------------------------------------------------------------
const STOPWORDS = new Set([
    "the", "and", "for", "with", "that", "this", "from", "into", "your", "have",
    "are", "not", "but", "you", "can", "use", "how", "why", "what", "does",
    "when", "found", "expected", "error", "warning", "help", "note", "line",
    "src", "rs",
]);
function splitCamelCase(word) {
    const parts = [];
    let cur = "";
    let prevLower = false;
    for (let i = 0; i < word.length; i++) {
        const ch = word[i];
        const isUpper = ch >= "A" && ch <= "Z";
        const isLower = ch >= "a" && ch <= "z";
        if (isUpper && prevLower && cur.length > 0) {
            parts.push(cur);
            cur = "";
        }
        prevLower = isLower;
        cur += ch;
    }
    if (cur.length > 0)
        parts.push(cur);
    return parts;
}
export function tokenizeBm25(text) {
    const tokens = [];
    const matches = text.match(/[A-Za-z0-9_]+/g);
    if (!matches)
        return tokens;
    for (const word of matches) {
        const lower = word.toLowerCase();
        if (lower.length >= 2 && !STOPWORDS.has(lower)) {
            tokens.push(lower);
        }
        if (lower.includes("_")) {
            for (const part of lower.split("_")) {
                if (part.length >= 2 && !STOPWORDS.has(part)) {
                    tokens.push(part);
                }
            }
        }
        const camel = splitCamelCase(word);
        if (camel.length > 1) {
            for (const part of camel) {
                const p = part.toLowerCase();
                if (p.length >= 2 && !STOPWORDS.has(p) && p !== lower) {
                    tokens.push(p);
                }
            }
        }
    }
    return tokens;
}
let cachedBm25Index = null;
function getBm25Index() {
    if (cachedBm25Index)
        return cachedBm25Index;
    const docTfs = [];
    const docLens = [];
    const df = new Map();
    for (const doc of COACH_REFERENCE_DOCS) {
        const tf = new Map();
        let totalLen = 0;
        const addField = (text, weight) => {
            for (const tok of tokenizeBm25(text)) {
                tf.set(tok, (tf.get(tok) ?? 0) + weight);
                totalLen += weight;
            }
        };
        const exactTitle = doc.title.replace(/!$/, "").toLowerCase();
        const exactSlug = doc.slug.toLowerCase();
        if (exactTitle.length >= 2) {
            tf.set(exactTitle, (tf.get(exactTitle) ?? 0) + 5);
            totalLen += 5;
        }
        if (exactSlug.length >= 2) {
            tf.set(exactSlug, (tf.get(exactSlug) ?? 0) + 5);
            totalLen += 5;
        }
        addField(doc.title, 1);
        addField(doc.slug, 1);
        addField(doc.category, 2);
        addField(doc.arguments, 2);
        addField(doc.description, 1);
        addField(doc.body, 1);
        for (const term of tf.keys()) {
            df.set(term, (df.get(term) ?? 0) + 1);
        }
        docTfs.push(tf);
        docLens.push(Math.max(1, totalLen));
    }
    const avgDl = docLens.length > 0 ? docLens.reduce((a, b) => a + b, 0) / docLens.length : 1;
    cachedBm25Index = { docTfs, docLens, df, avgDl };
    return cachedBm25Index;
}
export function retrieveReferenceDocs(query, topK = 3) {
    if (topK <= 0 || COACH_REFERENCE_DOCS.length === 0)
        return [];
    let expanded = query;
    const lower = query.toLowerCase();
    if (lower.includes("e0601") || lower.includes("main` function not found")) {
        expanded += " sketch entry point main";
    }
    if (lower.includes("wgsl") || lower.includes("fn shade") || lower.includes("shader")) {
        expanded += " pixel_shader draw_shader uniform";
    }
    const queryTokens = tokenizeBm25(expanded);
    if (queryTokens.length === 0)
        return [];
    const { docTfs, docLens, df, avgDl } = getBm25Index();
    const nDocs = COACH_REFERENCE_DOCS.length;
    const k1 = 1.5;
    const b = 0.75;
    const uniqueQuery = new Set(queryTokens);
    const scored = [];
    for (let idx = 0; idx < nDocs; idx++) {
        const tfMap = docTfs[idx];
        const dl = docLens[idx];
        let score = 0;
        for (const term of queryTokens) {
            const tf = tfMap.get(term);
            if (!tf)
                continue;
            const nQi = df.get(term) ?? 0;
            const idf = Math.log((nDocs - nQi + 0.5) / (nQi + 0.5) + 1.0);
            const denom = tf + k1 * (1.0 - b + b * (dl / avgDl));
            score += (idf * (tf * (k1 + 1.0))) / denom;
        }
        const doc = COACH_REFERENCE_DOCS[idx];
        const cleanTitle = doc.title.replace(/!$/, "").toLowerCase();
        const slugLower = doc.slug.toLowerCase();
        if (uniqueQuery.has(cleanTitle) || uniqueQuery.has(slugLower)) {
            score += 6.0;
        }
        if (score > 0) {
            scored.push({ score, idx });
        }
    }
    scored.sort((a, bItem) => bItem.score - a.score || a.idx - bItem.idx);
    return scored.slice(0, topK).map((s) => COACH_REFERENCE_DOCS[s.idx]);
}
export function modeSystemInstruction(mode) {
    switch (mode) {
        case "hint":
            return "Mode: HINT. Give a concise, beginner-friendly nudge in 2-4 sentences pointing the learner toward the cause and the relevant Hipparchia function or concept. Include the exact reference page URL from the provided Hipparchia Reference snippets. Do NOT provide the full fixed sketch or complete solution code.";
        case "explain":
            return "Mode: EXPLAIN. Explain clearly in beginner-friendly terms what the compiler error or Hipparchia concept means and why it happens, grounded in the Hipparchia API card and reference snippets below. Mention the relevant Hipparchia reference link. Keep any illustration tiny and avoid advanced Rust idioms.";
        case "code":
            return "Mode: CODE. Provide a minimal, beginner-friendly fix using idiomatic Hipparchia APIs from the API card below. Put the complete corrected Rust sketch inside a single fenced ```rust ... ``` code block so the editor can verify that it compiles. Briefly state what changed.";
    }
}
function formatDiagnosticLine(diag) {
    const sev = diag.severity.toUpperCase();
    const headline = diag.code ? `[${diag.code}] ${diag.message}` : diag.message;
    const labelPart = diag.label && diag.label !== diag.message ? ` -- ${diag.label}` : "";
    return `[${sev}] line ${diag.line}:${diag.col} ${headline}${labelPart}`;
}
function diagnosticQueryText(diag, sketchLines) {
    const parts = [];
    if (diag.code)
        parts.push(diag.code);
    parts.push(diag.message);
    if (diag.label)
        parts.push(diag.label);
    const srcLine = sketchLines[Math.max(0, diag.line - 1)];
    if (srcLine)
        parts.push(srcLine);
    return parts.join(" ");
}
export function assembleCoachPrompt(ctx) {
    const sketchLines = ctx.sketchSource.split("\n");
    const queryParts = [];
    if (ctx.question.trim()) {
        queryParts.push(ctx.question.trim());
    }
    if (ctx.focusedDiagnostic) {
        queryParts.push(diagnosticQueryText(ctx.focusedDiagnostic, sketchLines));
    }
    for (const d of ctx.diagnostics.slice(0, 4)) {
        queryParts.push(diagnosticQueryText(d, sketchLines));
    }
    const query = queryParts.join("\n").trim() || ctx.sketchSource;
    const retrievedDocs = retrieveReferenceDocs(query, 3);
    const sysParts = [
        "You are the local Hipparchia Coach inside the Hipparchia creative-coding editor.",
        modeSystemInstruction(ctx.mode),
        "Only use real Hipparchia APIs from the API card below. Never invent Processing/p5.js functions (like createCanvas or background(r,g,b)) or GLSL syntax.",
        "",
        COACH_API_CARD,
    ];
    if (retrievedDocs.length > 0) {
        sysParts.push("", "Relevant Hipparchia Reference pages:");
        for (const doc of retrievedDocs) {
            sysParts.push(`\n### ${doc.title} [${doc.category}] (${doc.url})\n${doc.description}`);
            if (doc.arguments) {
                sysParts.push(`Arguments: ${doc.arguments}`);
            }
            if (doc.body) {
                sysParts.push(doc.body);
            }
        }
    }
    const userParts = [];
    if (ctx.focusedDiagnostic) {
        userParts.push("Focused diagnostic:", formatDiagnosticLine(ctx.focusedDiagnostic), "");
    }
    if (ctx.diagnostics.length > 0) {
        userParts.push("Current compiler/shader diagnostics:");
        for (const d of ctx.diagnostics.slice(0, 8)) {
            userParts.push(`- ${formatDiagnosticLine(d)}`);
        }
        userParts.push("");
    }
    userParts.push("Current sketch (with 1-based line numbers):", "```rust");
    for (let i = 0; i < sketchLines.length; i++) {
        userParts.push(`${String(i + 1).padStart(3, " ")} | ${sketchLines[i]}`);
    }
    userParts.push("```", "");
    const trimmedQ = ctx.question.trim();
    if (!trimmedQ) {
        if (ctx.mode === "hint") {
            userParts.push("Give me a short hint for the current error or sketch, plus the relevant reference link.");
        }
        else if (ctx.mode === "explain") {
            userParts.push("Explain the current error clearly and why it happens in Hipparchia.");
        }
        else {
            userParts.push("Provide a minimal compiling fix for the current sketch in a single ```rust code block.");
        }
    }
    else {
        userParts.push(`Question: ${trimmedQ}`);
    }
    return {
        systemPrompt: sysParts.join("\n"),
        userPrompt: userParts.join("\n"),
        retrievedDocs,
    };
}
// ---------------------------------------------------------------------------
// CODE mode extraction & compile gate
// ---------------------------------------------------------------------------
export function extractRustCodeBlocks(markdown) {
    const rustBlocks = [];
    const genericBlocks = [];
    const lines = markdown.split("\n");
    let i = 0;
    while (i < lines.length) {
        const trimmed = lines[i].trim();
        if (trimmed.startsWith("```")) {
            const lang = trimmed.slice(3).trim().split(/\s+/)[0]?.toLowerCase() ?? "";
            i += 1;
            const body = [];
            while (i < lines.length && !lines[i].trim().startsWith("```")) {
                body.push(lines[i]);
                i += 1;
            }
            if (i < lines.length)
                i += 1;
            const code = body.join("\n").trim();
            if (!code)
                continue;
            if (lang === "rust" || lang === "rs") {
                rustBlocks.push(code);
            }
            else if (lang === "") {
                genericBlocks.push(code);
            }
            continue;
        }
        i += 1;
    }
    return [...rustBlocks, ...genericBlocks];
}
function splitLineNumberPrefix(line) {
    const trimmedStart = line.trimStart();
    const pipeIdx = trimmedStart.indexOf("|");
    if (pipeIdx <= 0)
        return null;
    const digits = trimmedStart.slice(0, pipeIdx).trim();
    if (!/^\d+$/.test(digits))
        return null;
    const after = trimmedStart.slice(pipeIdx + 1);
    return after.startsWith(" ") ? after.slice(1) : after;
}
export function stripLineNumberPrefixes(code) {
    const lines = code.split("\n");
    const nonEmpty = lines.filter((l) => l.trim().length > 0);
    if (nonEmpty.length === 0)
        return code;
    const numbered = nonEmpty.filter((l) => splitLineNumberPrefix(l) !== null).length;
    if (numbered * 2 < nonEmpty.length)
        return code;
    return lines.map((l) => splitLineNumberPrefix(l) ?? l).join("\n");
}
export async function verifyCodeFixWith(responseText, compileCheck) {
    const blocks = extractRustCodeBlocks(responseText);
    if (blocks.length === 0) {
        return { ok: false, reason: "No Rust code block was found in the response." };
    }
    let lastError = "Suggested code did not compile.";
    for (const raw of blocks) {
        const candidate = stripLineNumberPrefixes(raw);
        const res = await compileCheck(candidate);
        if (res.ok) {
            const normalized = candidate.endsWith("\n") ? candidate : `${candidate}\n`;
            return { ok: true, code: normalized };
        }
        if (res.error) {
            lastError = res.error;
        }
    }
    return { ok: false, reason: lastError };
}
let cachedWebLlmModule = null;
let customWebLlmImporter = null;
export function isWebLlmRuntimeLoaded() {
    return cachedWebLlmModule !== null;
}
export function resetWebLlmRuntimeStateForTest() {
    cachedWebLlmModule = null;
    customWebLlmImporter = null;
}
export function setWebLlmImporterForTest(importer) {
    customWebLlmImporter = importer;
}
/**
 * Lazily loads `@mlc-ai/web-llm@0.2.89` from the pinned CDN ESM URL ONLY after
 * user opt-in, caching the single self-contained module in a dedicated on-demand
 * Cache API bucket (`hipparchia-coach-runtime-v1`) so offline PWA reloads work
 * without ever precaching WebLLM in the base PWA shell.
 */
export async function loadWebLlmRuntime() {
    if (cachedWebLlmModule)
        return cachedWebLlmModule;
    if (customWebLlmImporter) {
        cachedWebLlmModule = await customWebLlmImporter();
        return cachedWebLlmModule;
    }
    let mod;
    if (typeof caches !== "undefined" && typeof URL !== "undefined" && typeof URL.createObjectURL === "function") {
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
            }
            finally {
                URL.revokeObjectURL(blobUrl);
            }
        }
        catch {
            // Fallback to direct pinned ESM import if Cache API / Blob import is blocked.
            mod = await import(/* @vite-ignore */ WEBLLM_MODULE_URL);
        }
    }
    else {
        mod = await import(/* @vite-ignore */ WEBLLM_MODULE_URL);
    }
    cachedWebLlmModule = mod;
    return cachedWebLlmModule;
}
export class WebLlmCoachBackend {
    kind = "webllm";
    engine = null;
    loadedModelId = null;
    isModelLoaded(modelId) {
        return this.engine !== null && this.loadedModelId === modelId;
    }
    async hasModelCached(modelId) {
        // Do NOT load WebLLM just to check cache before opt-in; only check if already loaded.
        if (!cachedWebLlmModule)
            return false;
        try {
            return await cachedWebLlmModule.hasModelInCache(modelId);
        }
        catch {
            return false;
        }
    }
    async loadModel(modelId, onProgress) {
        if (this.engine && this.loadedModelId === modelId) {
            onProgress({ progress: 1, text: "Model ready." });
            return;
        }
        if (this.engine) {
            await this.unload();
        }
        onProgress({ progress: 0.02, text: `Loading WebLLM ${WEBLLM_VERSION}...` });
        const webllm = await loadWebLlmRuntime();
        this.engine = await webllm.CreateMLCEngine(modelId, {
            initProgressCallback: (report) => {
                onProgress({
                    progress: Number.isFinite(report.progress) ? report.progress : 0,
                    text: report.text || "Downloading model weights...",
                });
            },
        });
        this.loadedModelId = modelId;
    }
    async streamChat(opts) {
        if (!this.engine || this.loadedModelId !== opts.modelId) {
            throw new Error("Local model is not loaded yet.");
        }
        const stream = await this.engine.chat.completions.create({
            messages: [
                { role: "system", content: opts.prompt.systemPrompt },
                { role: "user", content: opts.prompt.userPrompt },
            ],
            stream: true,
            temperature: 0.2,
        });
        let accumulated = "";
        for await (const chunk of stream) {
            if (opts.signal.aborted) {
                this.interrupt();
                break;
            }
            const delta = chunk.choices?.[0]?.delta?.content ?? "";
            if (delta) {
                accumulated += delta;
                opts.onDelta(delta);
            }
        }
        return accumulated;
    }
    interrupt() {
        try {
            this.engine?.interruptGenerate();
        }
        catch {
            // Ignore if no active generation.
        }
    }
    async unload() {
        if (this.engine) {
            try {
                await this.engine.unload();
            }
            catch {
                // Ignore unload errors.
            }
            this.engine = null;
            this.loadedModelId = null;
        }
    }
    async removeModel(modelId) {
        await this.unload();
        if (cachedWebLlmModule) {
            try {
                await cachedWebLlmModule.deleteModelAllInfoInCache(modelId);
            }
            catch {
                // Ignore cache deletion error if not present.
            }
        }
        // Also clean up any WebLLM Cache API buckets and the lazily cached runtime module.
        if (typeof caches !== "undefined") {
            try {
                const names = await caches.keys();
                for (const name of names) {
                    if (name === WEBLLM_RUNTIME_CACHE || name.startsWith("webllm/")) {
                        await caches.delete(name);
                    }
                }
            }
            catch {
                // Ignore Cache API errors.
            }
        }
        cachedWebLlmModule = null;
    }
}
/**
 * Deterministic fake backend for unit tests and headless browser checks where
 * WebGPU or model weights are unavailable. Never hits the network.
 */
export class FakeCoachBackend {
    kind = "fake";
    loadedModel = null;
    responder;
    constructor(responder) {
        this.responder = responder;
    }
    isModelLoaded(modelId) {
        return this.loadedModel === modelId;
    }
    async hasModelCached(_modelId) {
        return false;
    }
    async loadModel(modelId, onProgress) {
        onProgress({ progress: 0.5, text: `Loading ${modelId} (local test backend)...` });
        this.loadedModel = modelId;
        onProgress({ progress: 1, text: "Ready." });
    }
    async streamChat(opts) {
        const chunks = this.responder(opts);
        let out = "";
        for (const chunk of chunks) {
            if (opts.signal.aborted)
                break;
            out += chunk;
            opts.onDelta(chunk);
            await Promise.resolve();
        }
        return out;
    }
    interrupt() {
        // Handled via AbortSignal.
    }
    async unload() {
        this.loadedModel = null;
    }
    async removeModel(_modelId) {
        this.loadedModel = null;
    }
}
