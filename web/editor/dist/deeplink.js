// URL deep-linking (?example=<id>, #sketch=<v>.<payload>) and unsaved-work
// recovery for the Web Editor.
// Kept DOM-free so every branch can be unit-tested directly under Node.
export const SHARE_FORMAT_VERSION_DEFLATE = "1";
export const SHARE_FORMAT_VERSION_RAW = "1u";
export const SHARE_FRAGMENT_KEY = "sketch";
/** Non-blocking warning threshold for full share link length (characters). */
export const SHARE_URL_WARN_LENGTH = 8_000;
/** Hard limit on full share link length (~100 KB). */
export const SHARE_URL_MAX_LENGTH = 100 * 1024;
/** Hard limit on raw incoming `#sketch=<token>` length before decoding. */
export const SHARE_TOKEN_MAX_LENGTH = SHARE_URL_MAX_LENGTH;
/** Hard limit on decoded UTF-8 sketch byte length (256 KB) to stop decompression bombs. */
export const SHARE_MAX_DECODED_BYTES = 256 * 1024;
export const SHARED_SKETCH_BANNER = "Shared sketch: review the code, then press Run";
const BASE64URL_ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const BASE64URL_DECODE_TABLE = (() => {
    const table = new Int16Array(128).fill(-1);
    for (let i = 0; i < BASE64URL_ALPHABET.length; i++) {
        table[BASE64URL_ALPHABET.charCodeAt(i)] = i;
    }
    return table;
})();
export function encodeBase64Url(bytes) {
    const len = bytes.length;
    if (len === 0)
        return "";
    const chunks = [];
    let i = 0;
    while (i < len) {
        const chunkEnd = Math.min(i + 3 * 4096, len);
        let out = "";
        for (; i + 2 < chunkEnd; i += 3) {
            const n = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
            out +=
                BASE64URL_ALPHABET[(n >>> 18) & 63] +
                    BASE64URL_ALPHABET[(n >>> 12) & 63] +
                    BASE64URL_ALPHABET[(n >>> 6) & 63] +
                    BASE64URL_ALPHABET[n & 63];
        }
        if (i < chunkEnd) {
            const rem = chunkEnd - i;
            if (rem === 1) {
                const n = bytes[i];
                out +=
                    BASE64URL_ALPHABET[(n >>> 2) & 63] +
                        BASE64URL_ALPHABET[(n & 3) << 4];
                i += 1;
            }
            else if (rem === 2) {
                const n = (bytes[i] << 8) | bytes[i + 1];
                out +=
                    BASE64URL_ALPHABET[(n >>> 10) & 63] +
                        BASE64URL_ALPHABET[(n >>> 4) & 63] +
                        BASE64URL_ALPHABET[(n & 15) << 2];
                i += 2;
            }
        }
        chunks.push(out);
    }
    return chunks.join("");
}
export function decodeBase64Url(input) {
    const len = input.length;
    if (len === 0)
        return new Uint8Array(0);
    const rem = len % 4;
    if (rem === 1)
        return null;
    const outLen = Math.floor(len / 4) * 3 + (rem === 2 ? 1 : rem === 3 ? 2 : 0);
    const out = new Uint8Array(outLen);
    let outIdx = 0;
    let i = 0;
    for (; i + 3 < len; i += 4) {
        const c0 = input.charCodeAt(i);
        const c1 = input.charCodeAt(i + 1);
        const c2 = input.charCodeAt(i + 2);
        const c3 = input.charCodeAt(i + 3);
        if (c0 >= 128 || c1 >= 128 || c2 >= 128 || c3 >= 128)
            return null;
        const v0 = BASE64URL_DECODE_TABLE[c0];
        const v1 = BASE64URL_DECODE_TABLE[c1];
        const v2 = BASE64URL_DECODE_TABLE[c2];
        const v3 = BASE64URL_DECODE_TABLE[c3];
        if (v0 < 0 || v1 < 0 || v2 < 0 || v3 < 0)
            return null;
        const n = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out[outIdx++] = (n >>> 16) & 0xff;
        out[outIdx++] = (n >>> 8) & 0xff;
        out[outIdx++] = n & 0xff;
    }
    if (rem === 2) {
        const c0 = input.charCodeAt(i);
        const c1 = input.charCodeAt(i + 1);
        if (c0 >= 128 || c1 >= 128)
            return null;
        const v0 = BASE64URL_DECODE_TABLE[c0];
        const v1 = BASE64URL_DECODE_TABLE[c1];
        if (v0 < 0 || v1 < 0)
            return null;
        if ((v1 & 0x0f) !== 0)
            return null;
        out[outIdx++] = ((v0 << 2) | (v1 >>> 4)) & 0xff;
    }
    else if (rem === 3) {
        const c0 = input.charCodeAt(i);
        const c1 = input.charCodeAt(i + 1);
        const c2 = input.charCodeAt(i + 2);
        if (c0 >= 128 || c1 >= 128 || c2 >= 128)
            return null;
        const v0 = BASE64URL_DECODE_TABLE[c0];
        const v1 = BASE64URL_DECODE_TABLE[c1];
        const v2 = BASE64URL_DECODE_TABLE[c2];
        if (v0 < 0 || v1 < 0 || v2 < 0)
            return null;
        if ((v2 & 0x03) !== 0)
            return null;
        out[outIdx++] = ((v0 << 2) | (v1 >>> 4)) & 0xff;
        out[outIdx++] = (((v1 & 0x0f) << 4) | (v2 >>> 2)) & 0xff;
    }
    return out;
}
export function supportsDeflateRawCompression() {
    if (typeof CompressionStream !== "function")
        return false;
    try {
        new CompressionStream("deflate-raw");
        return true;
    }
    catch {
        return false;
    }
}
export function supportsDeflateRawDecompression() {
    if (typeof DecompressionStream !== "function")
        return false;
    try {
        new DecompressionStream("deflate-raw");
        return true;
    }
    catch {
        return false;
    }
}
async function deflateRaw(bytes) {
    const cs = new CompressionStream("deflate-raw");
    const writer = cs.writable.getWriter();
    const reader = cs.readable.getReader();
    let writeError = null;
    const writePromise = (async () => {
        try {
            await writer.write(bytes);
            await writer.close();
        }
        catch (err) {
            writeError = err;
        }
    })();
    const chunks = [];
    let total = 0;
    try {
        while (true) {
            const { value, done } = await reader.read();
            if (done)
                break;
            if (value && value.byteLength > 0) {
                chunks.push(value);
                total += value.byteLength;
            }
        }
    }
    finally {
        await writePromise;
    }
    if (writeError !== null) {
        throw writeError;
    }
    const out = new Uint8Array(total);
    let offset = 0;
    for (const c of chunks) {
        out.set(c, offset);
        offset += c.byteLength;
    }
    return out;
}
async function inflateRawBounded(compressed, maxBytes) {
    if (typeof DecompressionStream !== "function") {
        return { ok: false, error: "unsupported" };
    }
    let ds;
    try {
        ds = new DecompressionStream("deflate-raw");
    }
    catch {
        return { ok: false, error: "unsupported" };
    }
    const writer = ds.writable.getWriter();
    const reader = ds.readable.getReader();
    let writeError = null;
    const writePromise = (async () => {
        try {
            await writer.write(compressed);
            await writer.close();
        }
        catch (err) {
            writeError = err;
        }
    })();
    const chunks = [];
    let total = 0;
    let exceeded = false;
    try {
        while (true) {
            const { value, done } = await reader.read();
            if (done)
                break;
            if (value && value.byteLength > 0) {
                total += value.byteLength;
                if (total > maxBytes) {
                    exceeded = true;
                    try {
                        await reader.cancel("decoded payload exceeds size limit");
                    }
                    catch {
                        // Ignore cancel errors.
                    }
                    break;
                }
                chunks.push(value);
            }
        }
    }
    catch {
        await writePromise;
        return { ok: false, error: "malformed" };
    }
    await writePromise;
    if (exceeded) {
        return { ok: false, error: "too_large" };
    }
    if (writeError !== null) {
        return { ok: false, error: "malformed" };
    }
    const out = new Uint8Array(total);
    let offset = 0;
    for (const c of chunks) {
        out.set(c, offset);
        offset += c.byteLength;
    }
    return { ok: true, bytes: out };
}
export function classifyShareUrlLength(urlLength, warnLength = SHARE_URL_WARN_LENGTH, maxLength = SHARE_URL_MAX_LENGTH) {
    if (urlLength > maxLength)
        return "too_large";
    if (urlLength > warnLength)
        return "warn";
    return "ok";
}
export async function encodeSketchToken(source, options = {}) {
    if (source.length === 0) {
        return {
            ok: false,
            error: "empty",
            message: "Nothing to share (editor is empty).",
        };
    }
    const maxDecodedBytes = options.maxDecodedBytes ?? SHARE_MAX_DECODED_BYTES;
    const utf8 = new TextEncoder().encode(source);
    if (utf8.byteLength > maxDecodedBytes) {
        return {
            ok: false,
            error: "too_large",
            message: `Sketch is too large to share (${utf8.byteLength.toLocaleString("en-US")} bytes; max ${Math.round(maxDecodedBytes / 1024)} KB).`,
        };
    }
    const wantCompression = options.useCompression !== undefined
        ? options.useCompression
        : supportsDeflateRawCompression();
    if (wantCompression) {
        try {
            const compressed = await deflateRaw(utf8);
            const payload = encodeBase64Url(compressed);
            return {
                ok: true,
                version: SHARE_FORMAT_VERSION_DEFLATE,
                payload,
                token: `${SHARE_FORMAT_VERSION_DEFLATE}.${payload}`,
                compressed: true,
                rawBytes: utf8.byteLength,
            };
        }
        catch {
            // Fall back to uncompressed format if CompressionStream fails at runtime.
        }
    }
    const payload = encodeBase64Url(utf8);
    return {
        ok: true,
        version: SHARE_FORMAT_VERSION_RAW,
        payload,
        token: `${SHARE_FORMAT_VERSION_RAW}.${payload}`,
        compressed: false,
        rawBytes: utf8.byteLength,
    };
}
export function buildShareUrl(currentHref, token) {
    const url = new URL(currentHref);
    url.searchParams.delete("example");
    url.hash = `${SHARE_FRAGMENT_KEY}=${token}`;
    return url.toString();
}
export async function createShareLink(currentHref, source, options = {}) {
    const encoded = await encodeSketchToken(source, options);
    if (!encoded.ok) {
        return encoded;
    }
    const url = buildShareUrl(currentHref, encoded.token);
    const warnLength = options.warnLength ?? SHARE_URL_WARN_LENGTH;
    const maxUrlLength = options.maxUrlLength ?? SHARE_URL_MAX_LENGTH;
    const status = classifyShareUrlLength(url.length, warnLength, maxUrlLength);
    if (status === "too_large") {
        return {
            ok: false,
            error: "too_large",
            length: url.length,
            message: `Share link is too long (${url.length.toLocaleString("en-US")} chars; max ~${Math.round(maxUrlLength / 1024)} KB). Save and share the .rs file instead.`,
        };
    }
    const warning = status === "warn"
        ? `Long link (${url.length.toLocaleString("en-US")} chars): some chat apps cut links over ${warnLength.toLocaleString("en-US")} chars.`
        : null;
    return {
        ok: true,
        url,
        token: encoded.token,
        version: encoded.version,
        compressed: encoded.compressed,
        length: url.length,
        warning,
    };
}
/**
 * Extracts the raw `<v>.<payload>` token from a URL fragment such as `#sketch=1.abc`.
 * Returns `null` when no `sketch` fragment key is present, or `""` when `#sketch=` is empty.
 */
export function parseSketchFragment(hash) {
    if (!hash)
        return null;
    const body = hash.startsWith("#") ? hash.slice(1) : hash;
    if (!body)
        return null;
    const parts = body.split("&");
    for (const part of parts) {
        if (part === SHARE_FRAGMENT_KEY) {
            return "";
        }
        if (part.startsWith(`${SHARE_FRAGMENT_KEY}=`)) {
            return part.slice(SHARE_FRAGMENT_KEY.length + 1);
        }
    }
    return null;
}
function stripSketchFragment(hash) {
    if (!hash)
        return "";
    const body = hash.startsWith("#") ? hash.slice(1) : hash;
    if (!body)
        return "";
    const kept = body
        .split("&")
        .filter((part) => part !== SHARE_FRAGMENT_KEY && !part.startsWith(`${SHARE_FRAGMENT_KEY}=`));
    return kept.length > 0 ? `#${kept.join("&")}` : "";
}
export async function decodeSketchToken(token, options = {}) {
    const maxTokenLength = options.maxTokenLength ?? SHARE_TOKEN_MAX_LENGTH;
    const maxDecodedBytes = options.maxDecodedBytes ?? SHARE_MAX_DECODED_BYTES;
    if (!token || token.length === 0) {
        return {
            ok: false,
            error: "malformed",
            message: "Shared link could not be opened: missing sketch payload.",
        };
    }
    if (token.length > maxTokenLength) {
        return {
            ok: false,
            error: "too_large",
            message: `Shared link could not be opened: link exceeds the ~${Math.round(maxTokenLength / 1024)} KB size limit.`,
        };
    }
    const dotIdx = token.indexOf(".");
    if (dotIdx <= 0 || dotIdx === token.length - 1) {
        return {
            ok: false,
            error: "malformed",
            message: "Shared link could not be opened: malformed format.",
        };
    }
    const version = token.slice(0, dotIdx);
    const payload = token.slice(dotIdx + 1);
    if (version !== SHARE_FORMAT_VERSION_DEFLATE &&
        version !== SHARE_FORMAT_VERSION_RAW) {
        return {
            ok: false,
            error: "unsupported_version",
            message: `Shared link could not be opened: unsupported format version "${version.slice(0, 16)}".`,
        };
    }
    const rawBytes = decodeBase64Url(payload);
    if (rawBytes === null || rawBytes.byteLength === 0) {
        return {
            ok: false,
            error: "malformed",
            message: "Shared link could not be opened: corrupted or truncated payload.",
        };
    }
    let utf8Bytes;
    if (version === SHARE_FORMAT_VERSION_RAW) {
        if (rawBytes.byteLength > maxDecodedBytes) {
            return {
                ok: false,
                error: "too_large",
                message: `Shared link could not be opened: sketch exceeds the ${Math.round(maxDecodedBytes / 1024)} KB size limit.`,
            };
        }
        utf8Bytes = rawBytes;
    }
    else {
        if (options.allowDecompression === false) {
            return {
                ok: false,
                error: "unsupported_browser",
                message: "Shared link could not be opened: this browser cannot decompress shared sketches.",
            };
        }
        const inflated = await inflateRawBounded(rawBytes, maxDecodedBytes);
        if (!inflated.ok) {
            if (inflated.error === "too_large") {
                return {
                    ok: false,
                    error: "too_large",
                    message: `Shared link could not be opened: sketch exceeds the ${Math.round(maxDecodedBytes / 1024)} KB size limit.`,
                };
            }
            if (inflated.error === "unsupported") {
                return {
                    ok: false,
                    error: "unsupported_browser",
                    message: "Shared link could not be opened: this browser cannot decompress shared sketches.",
                };
            }
            return {
                ok: false,
                error: "malformed",
                message: "Shared link could not be opened: corrupted or truncated payload.",
            };
        }
        utf8Bytes = inflated.bytes;
    }
    try {
        const source = new TextDecoder("utf-8", { fatal: true }).decode(utf8Bytes);
        return {
            ok: true,
            version,
            source,
            decodedBytes: utf8Bytes.byteLength,
        };
    }
    catch {
        return {
            ok: false,
            error: "malformed",
            message: "Shared link could not be opened: payload is not valid UTF-8 text.",
        };
    }
}
export async function decodeSharedSketchFromHash(hash, options = {}) {
    const token = parseSketchFragment(hash);
    if (token === null)
        return null;
    const decoded = await decodeSketchToken(token, options);
    if (decoded.ok) {
        return { kind: "ok", source: decoded.source };
    }
    return { kind: "error", message: decoded.message };
}
export function parseExampleParam(search) {
    const params = new URLSearchParams(search);
    const raw = params.get("example");
    if (raw === null)
        return null;
    const trimmed = raw.trim();
    return trimmed.length > 0 ? trimmed : null;
}
export function findExampleByQuery(examples, rawQuery) {
    const normalized = rawQuery.trim().replace(/\.rs$/i, "");
    if (!normalized)
        return null;
    const exact = examples.find((e) => e.id === normalized);
    if (exact)
        return exact;
    const lower = normalized.toLowerCase();
    return examples.find((e) => e.id.toLowerCase() === lower) ?? null;
}
export function buildExampleUrl(currentHref, exampleId) {
    const url = new URL(currentHref);
    if (exampleId && exampleId.trim().length > 0) {
        url.searchParams.set("example", exampleId.trim());
    }
    else {
        url.searchParams.delete("example");
    }
    url.hash = stripSketchFragment(url.hash);
    return url.toString();
}
function preserveUnsavedWork(input, targetExample) {
    const { examples, userSketches, savedActiveDoc, savedActiveExample, getSavedExampleCode, allocateFilename, } = input;
    const takenLower = new Set(userSketches.map((s) => s.filename.toLowerCase()));
    const sketchesToSave = [];
    const clearExampleCodeIds = [];
    let recoverableSketch = null;
    const preserveModifiedExample = (ex, modifiedSource) => {
        const existingUser = userSketches.find((s) => s.source === modifiedSource);
        if (existingUser) {
            return { existingUserSketchId: existingUser.id, filename: existingUser.filename };
        }
        const existingPending = sketchesToSave.find((s) => s.source === modifiedSource);
        if (existingPending) {
            return { existingUserSketchId: null, filename: existingPending.filename };
        }
        const filename = allocateFilename(ex.id, takenLower);
        takenLower.add(filename.toLowerCase());
        sketchesToSave.push({ filename, source: modifiedSource });
        return { existingUserSketchId: null, filename };
    };
    // 1. Preserve previously active work (either a MY SKETCHES doc or modified example buffer).
    if (savedActiveDoc?.startsWith("user:")) {
        const prevUserId = savedActiveDoc.slice(5);
        const prevUser = userSketches.find((s) => s.id === prevUserId);
        if (prevUser) {
            recoverableSketch = {
                existingUserSketchId: prevUser.id,
                filename: prevUser.filename,
            };
        }
    }
    else {
        const prevExampleId = savedActiveDoc?.startsWith("example:")
            ? savedActiveDoc.slice(8)
            : savedActiveExample;
        if (prevExampleId) {
            const prevEx = examples.find((e) => e.id === prevExampleId);
            if (prevEx) {
                const prevSavedCode = getSavedExampleCode(prevEx.id);
                if (prevSavedCode !== null && prevSavedCode !== prevEx.source) {
                    recoverableSketch = preserveModifiedExample(prevEx, prevSavedCode);
                    clearExampleCodeIds.push(prevEx.id);
                }
            }
        }
    }
    // 2. Also preserve any unsaved edits stored on the target example itself so opening
    //    the deep link shows the clean example without losing prior edits.
    if (targetExample && !clearExampleCodeIds.includes(targetExample.id)) {
        const targetSavedCode = getSavedExampleCode(targetExample.id);
        if (targetSavedCode !== null && targetSavedCode !== targetExample.source) {
            const preservedTarget = preserveModifiedExample(targetExample, targetSavedCode);
            if (!recoverableSketch) {
                recoverableSketch = preservedTarget;
            }
            clearExampleCodeIds.push(targetExample.id);
        }
    }
    return { clearExampleCodeIds, sketchesToSave, recoverableSketch };
}
export function resolveInitialDocument(input) {
    const { search, isReload, examples, userSketches, savedActiveDoc, savedActiveExample, getSavedExampleCode, sharedLink, } = input;
    // Shared-sketch boot (#sketch=<v>.<payload>): decode succeeded -> load without auto-running.
    if (sharedLink?.kind === "ok") {
        const preserved = preserveUnsavedWork(input, null);
        let notice = SHARED_SKETCH_BANNER;
        if (preserved.recoverableSketch) {
            notice =
                preserved.sketchesToSave.length > 0
                    ? `${SHARED_SKETCH_BANNER} -- previous edits saved in MY SKETCHES as ${preserved.recoverableSketch.filename}`
                    : `${SHARED_SKETCH_BANNER} -- your sketch ${preserved.recoverableSketch.filename} is still in MY SKETCHES`;
        }
        return {
            target: {
                kind: "shared",
                filename: "shared.rs",
                source: sharedLink.source,
            },
            autoRun: false,
            clearExampleCodeIds: preserved.clearExampleCodeIds,
            sketchesToSave: preserved.sketchesToSave,
            recoverableSketch: preserved.recoverableSketch,
            notice,
            urlExampleId: undefined,
        };
    }
    // If a malformed/oversized #sketch= link failed validation, keep the user's normal
    // initial document intact and surface the validation error as a visible notice.
    const sharedErrorMessage = sharedLink?.kind === "error" ? sharedLink.message : null;
    const attachSharedError = (res) => {
        if (!sharedErrorMessage)
            return res;
        return {
            ...res,
            notice: res.notice ? `${sharedErrorMessage} (${res.notice})` : sharedErrorMessage,
        };
    };
    const defaultEx = examples.find((e) => e.id === "rectangle") ?? examples[0] ?? null;
    const requestedRaw = parseExampleParam(search);
    // Normal boot (no ?example parameter): restore last saved document or default example.
    if (requestedRaw === null) {
        if (savedActiveDoc?.startsWith("user:")) {
            const id = savedActiveDoc.slice(5);
            const sk = userSketches.find((s) => s.id === id);
            if (sk) {
                return attachSharedError({
                    target: { kind: "user", sketchId: sk.id, source: sk.source },
                    autoRun: true,
                    clearExampleCodeIds: [],
                    sketchesToSave: [],
                    recoverableSketch: null,
                    notice: null,
                    urlExampleId: undefined,
                });
            }
        }
        else if (savedActiveDoc?.startsWith("example:")) {
            const id = savedActiveDoc.slice(8);
            const ex = examples.find((e) => e.id === id);
            if (ex) {
                return attachSharedError({
                    target: {
                        kind: "example",
                        exampleId: ex.id,
                        source: getSavedExampleCode(ex.id) ?? ex.source,
                    },
                    autoRun: true,
                    clearExampleCodeIds: [],
                    sketchesToSave: [],
                    recoverableSketch: null,
                    notice: null,
                    urlExampleId: undefined,
                });
            }
        }
        const fallbackEx = (savedActiveExample
            ? examples.find((e) => e.id === savedActiveExample)
            : undefined) ?? defaultEx;
        if (!fallbackEx) {
            return attachSharedError({
                target: null,
                autoRun: true,
                clearExampleCodeIds: [],
                sketchesToSave: [],
                recoverableSketch: null,
                notice: null,
                urlExampleId: undefined,
            });
        }
        return attachSharedError({
            target: {
                kind: "example",
                exampleId: fallbackEx.id,
                source: getSavedExampleCode(fallbackEx.id) ?? fallbackEx.source,
            },
            autoRun: true,
            clearExampleCodeIds: [],
            sketchesToSave: [],
            recoverableSketch: null,
            notice: null,
            urlExampleId: undefined,
        });
    }
    // Deep-linked boot (?example=<name>).
    const matched = findExampleByQuery(examples, requestedRaw);
    const isUnknown = matched === null;
    const targetEx = matched ?? defaultEx;
    if (!targetEx) {
        return attachSharedError({
            target: null,
            autoRun: true,
            clearExampleCodeIds: [],
            sketchesToSave: [],
            recoverableSketch: null,
            notice: `UNKNOWN EXAMPLE "${requestedRaw}" -- NO EXAMPLES AVAILABLE`,
            urlExampleId: null,
        });
    }
    // Reloading the page while already editing the same deep-linked example keeps in-progress edits.
    if (!isUnknown && isReload && savedActiveDoc === `example:${targetEx.id}`) {
        return attachSharedError({
            target: {
                kind: "example",
                exampleId: targetEx.id,
                source: getSavedExampleCode(targetEx.id) ?? targetEx.source,
            },
            autoRun: true,
            clearExampleCodeIds: [],
            sketchesToSave: [],
            recoverableSketch: null,
            notice: null,
            urlExampleId: targetEx.id,
        });
    }
    const { clearExampleCodeIds, sketchesToSave, recoverableSketch } = preserveUnsavedWork(input, targetEx);
    let notice = null;
    if (isUnknown) {
        if (recoverableSketch) {
            notice =
                sketchesToSave.length > 0
                    ? `UNKNOWN EXAMPLE "${requestedRaw}" -- OPENED ${targetEx.filename} (PREVIOUS EDITS SAVED IN MY SKETCHES AS ${recoverableSketch.filename})`
                    : `UNKNOWN EXAMPLE "${requestedRaw}" -- OPENED ${targetEx.filename} (YOUR SKETCH ${recoverableSketch.filename} IS IN MY SKETCHES)`;
        }
        else {
            notice = `UNKNOWN EXAMPLE "${requestedRaw}" -- OPENED DEFAULT (${targetEx.filename})`;
        }
    }
    else if (recoverableSketch) {
        notice =
            sketchesToSave.length > 0
                ? `OPENED ${targetEx.filename} -- PREVIOUS EDITS SAVED IN MY SKETCHES AS ${recoverableSketch.filename}`
                : `OPENED ${targetEx.filename} -- YOUR SKETCH ${recoverableSketch.filename} IS STILL IN MY SKETCHES`;
    }
    return attachSharedError({
        target: {
            kind: "example",
            exampleId: targetEx.id,
            source: targetEx.source,
        },
        autoRun: true,
        clearExampleCodeIds,
        sketchesToSave,
        recoverableSketch,
        notice,
        urlExampleId: targetEx.id,
    });
}
