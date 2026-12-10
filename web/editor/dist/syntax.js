const RUST_KEYWORDS = new Set([
    "as",
    "async",
    "await",
    "break",
    "const",
    "continue",
    "crate",
    "dyn",
    "else",
    "enum",
    "extern",
    "false",
    "fn",
    "for",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "pub",
    "ref",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "trait",
    "true",
    "type",
    "unsafe",
    "use",
    "where",
    "while",
]);
const RUST_PRIMITIVE_TYPES = new Set([
    "bool",
    "char",
    "str",
    "f32",
    "f64",
    "i8",
    "i16",
    "i32",
    "i64",
    "i128",
    "isize",
    "u8",
    "u16",
    "u32",
    "u64",
    "u128",
    "usize",
]);
function isAsciiWhitespace(ch) {
    return ch === 32 || ch === 9 || ch === 10 || ch === 13 || ch === 12;
}
function isAsciiDigit(ch) {
    return ch >= 48 && ch <= 57;
}
function isAsciiAlpha(ch) {
    return (ch >= 65 && ch <= 90) || (ch >= 97 && ch <= 122);
}
function isAsciiAlnumOrUnderscore(ch) {
    return isAsciiAlpha(ch) || isAsciiDigit(ch) || ch === 95;
}
function isRustType(ident) {
    if (RUST_PRIMITIVE_TYPES.has(ident)) {
        return true;
    }
    const first = ident.charCodeAt(0);
    if (first < 65 || first > 90) {
        return false;
    }
    for (let i = 1; i < ident.length; i++) {
        const c = ident.charCodeAt(i);
        if (c >= 97 && c <= 122) {
            return true;
        }
    }
    return false;
}
function matchCharLiteral(line, start) {
    const len = line.length;
    let i = start + 1;
    if (i >= len)
        return null;
    if (line.charCodeAt(i) === 92 /* '\\' */) {
        i += 1;
        if (i >= len)
            return null;
        i += 1;
        while (i < len && line.charCodeAt(i) !== 39 /* '\'' */ && i - start <= 10) {
            if (line.charCodeAt(i) === 10)
                return null;
            i += 1;
        }
        if (i < len && line.charCodeAt(i) === 39) {
            return i + 1;
        }
        return null;
    }
    const after = i + (line.codePointAt(i) > 0xffff ? 2 : 1);
    if (after < len && line.charCodeAt(after) === 39) {
        return after + 1;
    }
    return null;
}
/**
 * Single-pass Rust line tokenizer matching `crates/hipparchia-editor/src/syntax.rs`.
 */
export function tokenizeRustLine(line, state) {
    const len = line.length;
    let i = 0;
    const out = [];
    while (i < len) {
        // Inside multi-line /* ... */ block comment
        if (state.blockCommentDepth > 0) {
            const start = i;
            while (i < len) {
                if (i + 1 < len && line.charCodeAt(i) === 47 && line.charCodeAt(i + 1) === 42) {
                    state.blockCommentDepth += 1;
                    i += 2;
                }
                else if (i + 1 < len && line.charCodeAt(i) === 42 && line.charCodeAt(i + 1) === 47) {
                    state.blockCommentDepth -= 1;
                    i += 2;
                    if (state.blockCommentDepth === 0)
                        break;
                }
                else {
                    i += 1;
                }
            }
            out.push({ kind: "comment", text: line.slice(start, i) });
            continue;
        }
        const ch = line.charCodeAt(i);
        // Whitespace
        if (isAsciiWhitespace(ch)) {
            const start = i;
            while (i < len && isAsciiWhitespace(line.charCodeAt(i))) {
                i += 1;
            }
            out.push({ kind: "plain", text: line.slice(start, i) });
            continue;
        }
        // Line comment //
        if (ch === 47 && i + 1 < len && line.charCodeAt(i + 1) === 47) {
            out.push({ kind: "comment", text: line.slice(i) });
            break;
        }
        // Block comment /*
        if (ch === 47 && i + 1 < len && line.charCodeAt(i + 1) === 42) {
            const start = i;
            state.blockCommentDepth = 1;
            i += 2;
            while (i < len && state.blockCommentDepth > 0) {
                if (i + 1 < len && line.charCodeAt(i) === 47 && line.charCodeAt(i + 1) === 42) {
                    state.blockCommentDepth += 1;
                    i += 2;
                }
                else if (i + 1 < len && line.charCodeAt(i) === 42 && line.charCodeAt(i + 1) === 47) {
                    state.blockCommentDepth -= 1;
                    i += 2;
                }
                else {
                    i += 1;
                }
            }
            out.push({ kind: "comment", text: line.slice(start, i) });
            continue;
        }
        // Attributes #[...] or #![...]
        if (ch === 35 /* '#' */ &&
            ((i + 1 < len && line.charCodeAt(i + 1) === 91 /* '[' */) ||
                (i + 2 < len && line.charCodeAt(i + 1) === 33 /* '!' */ && line.charCodeAt(i + 2) === 91))) {
            const start = i;
            let bracketDepth = 0;
            while (i < len) {
                const c = line.charCodeAt(i);
                if (c === 91) {
                    bracketDepth += 1;
                }
                else if (c === 93) {
                    bracketDepth = Math.max(0, bracketDepth - 1);
                    if (bracketDepth === 0) {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            out.push({ kind: "macro", text: line.slice(start, i) });
            continue;
        }
        // String literal "..."
        if (ch === 34 /* '"' */) {
            const start = i;
            i += 1;
            while (i < len) {
                const c = line.charCodeAt(i);
                if (c === 92 /* '\\' */ && i + 1 < len) {
                    i += 2;
                }
                else if (c === 34) {
                    i += 1;
                    break;
                }
                else {
                    i += 1;
                }
            }
            out.push({ kind: "string", text: line.slice(start, i) });
            continue;
        }
        // Char literal 'a' / '\n' vs lifetime 'a
        if (ch === 39 /* '\'' */) {
            const start = i;
            const charEnd = matchCharLiteral(line, i);
            if (charEnd !== null) {
                i = charEnd;
                out.push({ kind: "string", text: line.slice(start, i) });
                continue;
            }
            i += 1;
            while (i < len && isAsciiAlnumOrUnderscore(line.charCodeAt(i))) {
                i += 1;
            }
            out.push({ kind: "macro", text: line.slice(start, i) });
            continue;
        }
        // Numbers
        if (isAsciiDigit(ch)) {
            const start = i;
            while (i < len &&
                (isAsciiAlnumOrUnderscore(line.charCodeAt(i)) ||
                    (line.charCodeAt(i) === 46 /* '.' */ &&
                        i + 1 < len &&
                        isAsciiDigit(line.charCodeAt(i + 1))))) {
                i += 1;
            }
            out.push({ kind: "number", text: line.slice(start, i) });
            continue;
        }
        // Identifiers, keywords, types, macros
        if (isAsciiAlpha(ch) || ch === 95 /* '_' */) {
            const start = i;
            while (i < len && isAsciiAlnumOrUnderscore(line.charCodeAt(i))) {
                i += 1;
            }
            const ident = line.slice(start, i);
            if (i < len && line.charCodeAt(i) === 33 /* '!' */) {
                i += 1;
                out.push({ kind: "macro", text: line.slice(start, i) });
            }
            else if (RUST_KEYWORDS.has(ident)) {
                out.push({ kind: "keyword", text: ident });
            }
            else if (isRustType(ident)) {
                out.push({ kind: "type", text: ident });
            }
            else {
                out.push({ kind: "plain", text: ident });
            }
            continue;
        }
        // Punctuation / operators
        const step = line.codePointAt(i) > 0xffff ? 2 : 1;
        out.push({ kind: "punct", text: line.slice(i, i + step) });
        i += step;
    }
    return out;
}
function escapeHtml(text) {
    return text
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;");
}
function strongestUnderlineAt(col, spans) {
    let best = null;
    for (const s of spans) {
        if (col >= s.start && col < s.end) {
            if (s.severity === "error")
                return "error";
            best = "warning";
        }
    }
    return best;
}
function renderTokenHtml(token, colStart, spans) {
    const cls = `tok-${token.kind}`;
    if (spans.length === 0) {
        return `<span class="${cls}">${escapeHtml(token.text)}</span>`;
    }
    let html = "";
    let chunkStart = 0;
    let currentSev = null;
    let started = false;
    let col = colStart;
    for (let i = 0; i < token.text.length; i++) {
        const sev = strongestUnderlineAt(col, spans);
        col += 1;
        if (!started) {
            started = true;
            currentSev = sev;
            chunkStart = i;
        }
        else if (sev !== currentSev) {
            const part = escapeHtml(token.text.slice(chunkStart, i));
            const uCls = currentSev === "error" ? " diag-err" : currentSev === "warning" ? " diag-wrn" : "";
            html += `<span class="${cls}${uCls}">${part}</span>`;
            chunkStart = i;
            currentSev = sev;
        }
    }
    if (started && chunkStart < token.text.length) {
        const part = escapeHtml(token.text.slice(chunkStart));
        const uCls = currentSev === "error" ? " diag-err" : currentSev === "warning" ? " diag-wrn" : "";
        html += `<span class="${cls}${uCls}">${part}</span>`;
    }
    return html;
}
/**
 * Renders full Rust source into per-line HTML blocks with desktop-matching
 * syntax token classes, diagnostic line highlights, and span underlines.
 */
export function renderHighlightedCodeHtml(code, diagnostics, highlightedLine) {
    const lines = code.split("\n");
    const state = { blockCommentDepth: 0 };
    const spansByLine = new Map();
    for (const d of diagnostics) {
        const list = spansByLine.get(d.line) ?? [];
        list.push({
            start: Math.max(1, d.col),
            end: Math.max(d.col + 1, d.colEnd),
            severity: d.severity,
        });
        spansByLine.set(d.line, list);
    }
    const parts = [];
    for (let idx = 0; idx < lines.length; idx++) {
        const lineNo = idx + 1;
        const lineText = lines[idx];
        const spans = spansByLine.get(lineNo) ?? [];
        const isJump = highlightedLine === lineNo;
        const hasDiag = spans.length > 0;
        const rowClass = isJump || hasDiag ? "code-line is-surface" : "code-line";
        if (lineText.length === 0) {
            parts.push(`<div class="${rowClass}"> </div>`);
            continue;
        }
        const tokens = tokenizeRustLine(lineText, state);
        let col = 1;
        let lineHtml = "";
        for (const tok of tokens) {
            lineHtml += renderTokenHtml(tok, col, spans);
            col += tok.text.length;
        }
        parts.push(`<div class="${rowClass}">${lineHtml}</div>`);
    }
    return parts.join("");
}
