const HEADER_RE = /^(error|warning)(?:\[([^\]]+)\])?:\s*(.+)$/;
const LOCATION_RE = /^\s*-->\s+(.+):(\d+):(\d+)\s*$/;
const CARET_LINE_RE = /^\s*\|\s*(.*)$/;
/**
 * Parse plain (`--color never`) rustc stderr into structured diagnostics with
 * 1-based line and column ranges. Summary lines without a `--> file:line:col`
 * span (such as `error: aborting due to 1 previous error`) are omitted from the
 * structured list while remaining visible in raw output.
 */
export function parseRustcDiagnostics(stderr) {
    const lines = stderr.split(/\r?\n/);
    const out = [];
    for (let i = 0; i < lines.length; i++) {
        const headerMatch = HEADER_RE.exec(lines[i]);
        if (!headerMatch)
            continue;
        const severity = headerMatch[1];
        const code = headerMatch[2] ?? null;
        const message = headerMatch[3].trim();
        // Look ahead until the next diagnostic header for the primary
        // `--> file:line:col` location line.
        for (let j = i + 1; j < lines.length && j <= i + 6; j++) {
            const nextLine = lines[j];
            if (HEADER_RE.test(nextLine))
                break;
            const locMatch = LOCATION_RE.exec(nextLine);
            if (locMatch) {
                const rawPath = locMatch[1].trim();
                const file = rawPath.replace(/^\/work\//, "");
                const line = Number.parseInt(locMatch[2], 10);
                const col = Number.parseInt(locMatch[3], 10);
                if (Number.isFinite(line) && line >= 1 && Number.isFinite(col) && col >= 1) {
                    let colEnd = col + 1;
                    let label = null;
                    // Inspect the rendered snippet below `--> file:line:col` for the
                    // primary `^^^` span underline and inline label text.
                    const linePrefix = `${line} `;
                    for (let k = j + 1; k < lines.length && k <= j + 6; k++) {
                        const snippetLine = lines[k];
                        if (HEADER_RE.test(snippetLine) || snippetLine.trim() === "")
                            break;
                        if (snippetLine.trimStart().startsWith(linePrefix) && snippetLine.includes("|")) {
                            const caretRow = lines[k + 1];
                            if (caretRow) {
                                const barIdx = caretRow.indexOf("|");
                                if (barIdx !== -1 && CARET_LINE_RE.test(caretRow)) {
                                    const afterBar = caretRow.slice(barIdx + 1);
                                    const caretMatch = /\^+/.exec(afterBar);
                                    if (caretMatch) {
                                        colEnd = Math.max(col + 1, col + caretMatch[0].length);
                                        const trailing = afterBar
                                            .slice(caretMatch.index + caretMatch[0].length)
                                            .trim();
                                        if (trailing.length > 0) {
                                            label = trailing;
                                        }
                                    }
                                }
                            }
                            break;
                        }
                    }
                    out.push({ severity, code, message, label, file, line, col, colEnd });
                }
                i = j;
                break;
            }
        }
    }
    // Match desktop ordering: errors ahead of warnings, then by line & column.
    out.sort((a, b) => {
        const sevA = a.severity === "error" ? 0 : 1;
        const sevB = b.severity === "error" ? 0 : 1;
        if (sevA !== sevB)
            return sevA - sevB;
        if (a.line !== b.line)
            return a.line - b.line;
        return a.col - b.col;
    });
    return out;
}
/**
 * Convert a 1-based (line, col) position into a 0-based UTF-16 offset in `text`.
 */
export function lineColToOffset(text, line, col) {
    const targetLine = Math.max(1, line);
    const targetCol = Math.max(1, col);
    let curLine = 1;
    let idx = 0;
    while (curLine < targetLine && idx < text.length) {
        const nl = text.indexOf("\n", idx);
        if (nl === -1) {
            return text.length;
        }
        idx = nl + 1;
        curLine += 1;
    }
    const lineEnd = text.indexOf("\n", idx);
    const maxOffset = lineEnd === -1 ? text.length : lineEnd;
    return Math.min(idx + targetCol - 1, maxOffset);
}
/**
 * Convert a 0-based UTF-16 offset in `text` into a 1-based `(line, col)` pair.
 */
export function offsetToLineCol(text, offset) {
    const clamped = Math.max(0, Math.min(offset, text.length));
    let line = 1;
    let lastNl = -1;
    for (let i = 0; i < clamped; i++) {
        if (text.charCodeAt(i) === 10) {
            line += 1;
            lastNl = i;
        }
    }
    return { line, col: clamped - lastNl };
}
/**
 * Returns `true` when `diagnostics` includes a missing-`main` compiler error (`E0601`).
 */
export function hasMissingMainError(diagnostics) {
    return diagnostics.some((d) => d.severity === "error" && d.code === "E0601");
}
/**
 * Inspects Rust sketch source when compilation fails with `E0601` (missing `main`)
 * and returns the exact `sketch!(...);` line to append if unambiguous.
 *
 * - Returns `"sketch!(Name);"` when the file has exactly one top-level
 *   `impl Sketch for Name`.
 * - Returns `"sketch!(fn draw);"` when the file has no `impl Sketch`
 *   and defines a free top-level `fn draw()`.
 * - Returns `null` otherwise (zero matches or ambiguous multiple `impl Sketch` blocks).
 */
export function detectMissingSketchMacro(source) {
    const tokens = tokenizeTopLevel(source);
    const sketchTypes = findTopLevelSketchImpls(tokens);
    if (sketchTypes.length === 1) {
        return `sketch!(${sketchTypes[0]});`;
    }
    if (sketchTypes.length === 0 && hasTopLevelFreeDrawFn(tokens)) {
        return "sketch!(fn draw);";
    }
    return null;
}
/**
 * Appends `macroLine` (e.g. `sketch!(Rain);`) to the end of `source` with clean
 * blank-line separation.
 */
export function appendSketchMacro(source, macroLine) {
    if (source.trim().length === 0) {
        return `${macroLine}\n`;
    }
    if (source.endsWith("\n\n")) {
        return `${source}${macroLine}\n`;
    }
    if (source.endsWith("\n")) {
        return `${source}\n${macroLine}\n`;
    }
    return `${source}\n\n${macroLine}\n`;
}
function isAsciiWhitespace(ch) {
    return ch === 32 || ch === 9 || ch === 10 || ch === 13 || ch === 12;
}
function isAsciiAlpha(ch) {
    return (ch >= 65 && ch <= 90) || (ch >= 97 && ch <= 122);
}
function isAsciiAlnumOrUnderscore(ch) {
    return isAsciiAlpha(ch) || (ch >= 48 && ch <= 57) || ch === 95;
}
/**
 * Tokenizes top-level (brace-depth 0) code, skipping comments, string/char
 * literals, and everything inside `{ ... }` bodies (recording only the opening `{`).
 * Mirrors `tokenize_top_level` in `crates/hipparchia-editor/src/diagnostics.rs`.
 */
function tokenizeTopLevel(source) {
    const len = source.length;
    let i = 0;
    let braceDepth = 0;
    const tokens = [];
    while (i < len) {
        const ch = source.charCodeAt(i);
        // Line comment //
        if (ch === 47 && i + 1 < len && source.charCodeAt(i + 1) === 47) {
            i += 2;
            while (i < len && source.charCodeAt(i) !== 10) {
                i += 1;
            }
            continue;
        }
        // Block comment /* ... */ (supports nesting)
        if (ch === 47 && i + 1 < len && source.charCodeAt(i + 1) === 42) {
            i += 2;
            let depth = 1;
            while (i < len && depth > 0) {
                if (source.charCodeAt(i) === 47 && i + 1 < len && source.charCodeAt(i + 1) === 42) {
                    depth += 1;
                    i += 2;
                }
                else if (source.charCodeAt(i) === 42 && i + 1 < len && source.charCodeAt(i + 1) === 47) {
                    depth -= 1;
                    i += 2;
                }
                else {
                    i += 1;
                }
            }
            continue;
        }
        // Raw string literal r"...", r#"..."#
        if (ch === 114 /* 'r' */ &&
            i + 1 < len &&
            (source.charCodeAt(i + 1) === 34 /* '"' */ || source.charCodeAt(i + 1) === 35 /* '#' */)) {
            let j = i + 1;
            let hashes = 0;
            while (j < len && source.charCodeAt(j) === 35) {
                hashes += 1;
                j += 1;
            }
            if (j < len && source.charCodeAt(j) === 34) {
                i = j + 1;
                while (i < len) {
                    if (source.charCodeAt(i) === 34) {
                        let k = i + 1;
                        let matched = 0;
                        while (matched < hashes && k < len && source.charCodeAt(k) === 35) {
                            matched += 1;
                            k += 1;
                        }
                        if (matched === hashes) {
                            i = k;
                            break;
                        }
                    }
                    i += 1;
                }
                continue;
            }
        }
        // Normal string literal "..."
        if (ch === 34 /* '"' */) {
            i += 1;
            while (i < len) {
                const c = source.charCodeAt(i);
                if (c === 92 /* '\\' */) {
                    i = Math.min(i + 2, len);
                }
                else if (c === 34) {
                    i += 1;
                    break;
                }
                else {
                    i += 1;
                }
            }
            continue;
        }
        // Char literal (distinguish from lifetime like `'a`)
        if (ch === 39 /* '\'' */) {
            if (i + 2 < len && source.charCodeAt(i + 1) === 92 /* '\\' */) {
                let j = i + 2;
                while (j < len && source.charCodeAt(j) !== 39 && source.charCodeAt(j) !== 10) {
                    j += 1;
                }
                if (j < len && source.charCodeAt(j) === 39) {
                    i = j + 1;
                    continue;
                }
            }
            else if (i + 2 < len) {
                const charStep = source.codePointAt(i + 1) > 0xffff ? 2 : 1;
                if (i + 1 + charStep < len && source.charCodeAt(i + 1 + charStep) === 39) {
                    i += 2 + charStep;
                    continue;
                }
            }
        }
        if (ch === 123 /* '{' */) {
            if (braceDepth === 0) {
                tokens.push({ kind: "lBrace" });
            }
            braceDepth += 1;
            i += 1;
            continue;
        }
        if (ch === 125 /* '}' */) {
            braceDepth = Math.max(0, braceDepth - 1);
            i += 1;
            continue;
        }
        if (braceDepth > 0) {
            i += 1;
            continue;
        }
        if (isAsciiWhitespace(ch)) {
            i += 1;
            continue;
        }
        if (ch === 58 /* ':' */ && i + 1 < len && source.charCodeAt(i + 1) === 58) {
            tokens.push({ kind: "colonColon" });
            i += 2;
            continue;
        }
        if (ch === 40 /* '(' */) {
            tokens.push({ kind: "lParen" });
            i += 1;
            continue;
        }
        if (ch === 41 /* ')' */) {
            tokens.push({ kind: "rParen" });
            i += 1;
            continue;
        }
        if (isAsciiAlpha(ch) || ch === 95 /* '_' */) {
            const start = i;
            i += 1;
            while (i < len && isAsciiAlnumOrUnderscore(source.charCodeAt(i))) {
                i += 1;
            }
            tokens.push({ kind: "ident", value: source.slice(start, i) });
            continue;
        }
        tokens.push({ kind: "other", ch: source[i] });
        i += 1;
    }
    return tokens;
}
function findTopLevelSketchImpls(tokens) {
    const found = [];
    for (let i = 0; i < tokens.length; i++) {
        const tok = tokens[i];
        if (tok.kind === "ident" && tok.value === "impl") {
            let j = i + 1;
            if (tokens[j]?.kind === "colonColon") {
                j += 1;
            }
            let lastTraitSeg = null;
            while (tokens[j]?.kind === "ident") {
                lastTraitSeg = tokens[j].value;
                j += 1;
                if (tokens[j]?.kind === "colonColon") {
                    j += 1;
                }
                else {
                    break;
                }
            }
            const forTok = tokens[j];
            const tyTok = tokens[j + 1];
            if (lastTraitSeg === "Sketch" &&
                forTok?.kind === "ident" &&
                forTok.value === "for" &&
                tyTok?.kind === "ident") {
                found.push(tyTok.value);
            }
        }
    }
    return found;
}
function hasTopLevelFreeDrawFn(tokens) {
    for (let i = 0; i + 3 < tokens.length; i++) {
        const t0 = tokens[i];
        const t1 = tokens[i + 1];
        const t2 = tokens[i + 2];
        const t3 = tokens[i + 3];
        if (t0.kind === "ident" &&
            t0.value === "fn" &&
            t1.kind === "ident" &&
            t1.value === "draw" &&
            t2.kind === "lParen" &&
            t3.kind === "rParen") {
            return true;
        }
    }
    return false;
}
