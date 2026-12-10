// Coach chat formatting: thinking-model detection, <think>...</think> stripping,
// safe Markdown subset AST parser, HTML renderer (with strict escaping and
// Rust/WGSL syntax highlighting), and user turn label formatting.
import { createTokenizerState, tokenizeRustLine, tokenizeWgslLine, } from "./syntax.js";
/**
 * Returns true when `modelId` belongs to a thinking/reasoning-capable family
 * (Gemma 4, Qwen3, Qwen3.5, Qwen4, SmolLM3, DeepSeek-R1, QwQ, MiniCPM5) where
 * the runtime's no-think option (`enable_thinking: false`) should be sent.
 */
export function isThinkingCapableModel(modelId) {
    const lower = modelId.trim().toLowerCase();
    if (!lower)
        return false;
    return (/(?:^|[^a-z0-9])qwen3(?:\.\d+)?(?:$|[^a-z0-9])/.test(lower) ||
        lower.includes("qwen3.5") ||
        lower.includes("qwen3-") ||
        lower.includes("qwen4") ||
        lower.includes("gemma-4") ||
        lower.includes("gemma4") ||
        lower.includes("gemma_4") ||
        lower.includes("smollm3") ||
        lower.includes("smollm-3") ||
        lower.includes("deepseek-r1") ||
        /(?:^|[^a-z0-9])qwq(?:$|[^a-z0-9])/.test(lower) ||
        lower.includes("minicpm5"));
}
const THINK_OPEN = "<think>";
const THINK_CLOSE = "</think>";
function startsWithIgnoreCase(str, offset, needle) {
    if (offset + needle.length > str.length)
        return false;
    for (let i = 0; i < needle.length; i++) {
        const a = str.charCodeAt(offset + i);
        const b = needle.charCodeAt(i);
        const aLower = a >= 65 && a <= 90 ? a + 32 : a;
        if (aLower !== b)
            return false;
    }
    return true;
}
function isTrailingThinkTagPrefix(str, offset) {
    const remLen = str.length - offset;
    if (remLen <= 0 || remLen >= THINK_CLOSE.length)
        return false;
    const tail = str.slice(offset).toLowerCase();
    return THINK_OPEN.startsWith(tail) || THINK_CLOSE.startsWith(tail);
}
/**
 * Strips `<think>...</think>` reasoning blocks from model output.
 *
 * - Complete blocks: removed from `answer`; non-empty inner text collected into `thoughts`.
 * - Empty/whitespace-only `<think>\n\n</think>`: removed cleanly, `thoughts` stays empty.
 * - Nested `<think>` tags: tracked by nesting depth; raw tags never leak.
 * - Stray `</think>`: stripped cleanly.
 * - Streaming (`streaming = true`):
 *   - While inside an open `<think>`, `isThinking` is true and unclosed content is hidden
 *     from both `answer` and `thoughts` until `</think>` arrives.
 *   - Trailing partial tag prefixes (`<`, `<t`, `<think`, `</thi`, ...) are held back so
 *     raw tags never flicker during streaming.
 * - Finished (`streaming = false`) with unterminated `<think>`: raw tag is still stripped
 *   and any non-empty inner text is collected into `thoughts`.
 */
export function splitThinkingOutput(raw, streaming) {
    if (!raw) {
        return { answer: "", thoughts: "", isThinking: false };
    }
    let depth = 0;
    let answerBuf = "";
    let curThought = "";
    const thoughtChunks = [];
    let strippedLeadingThink = false;
    let i = 0;
    const len = raw.length;
    while (i < len) {
        const nextLt = raw.indexOf("<", i);
        if (nextLt === -1) {
            const rest = raw.slice(i);
            if (depth === 0) {
                answerBuf += rest;
            }
            else {
                curThought += rest;
            }
            break;
        }
        if (nextLt > i) {
            const seg = raw.slice(i, nextLt);
            if (depth === 0) {
                answerBuf += seg;
            }
            else {
                curThought += seg;
            }
            i = nextLt;
        }
        if (startsWithIgnoreCase(raw, i, THINK_OPEN)) {
            if (depth === 0 && answerBuf.trim().length === 0) {
                strippedLeadingThink = true;
            }
            depth += 1;
            i += THINK_OPEN.length;
            continue;
        }
        if (startsWithIgnoreCase(raw, i, THINK_CLOSE)) {
            if (depth > 0) {
                depth -= 1;
                if (depth === 0) {
                    const trimmedThought = curThought.trim();
                    if (trimmedThought.length > 0) {
                        thoughtChunks.push(trimmedThought);
                    }
                    curThought = "";
                    if (answerBuf.trim().length === 0) {
                        strippedLeadingThink = true;
                    }
                }
            }
            else if (answerBuf.trim().length === 0) {
                strippedLeadingThink = true;
            }
            i += THINK_CLOSE.length;
            continue;
        }
        if (streaming && isTrailingThinkTagPrefix(raw, i)) {
            break;
        }
        if (depth === 0) {
            answerBuf += "<";
        }
        else {
            curThought += "<";
        }
        i += 1;
    }
    let isThinking = false;
    if (depth > 0) {
        if (streaming) {
            isThinking = true;
        }
        else {
            const trimmedThought = curThought.trim();
            if (trimmedThought.length > 0) {
                thoughtChunks.push(trimmedThought);
            }
        }
    }
    let answer = answerBuf;
    if (strippedLeadingThink) {
        answer = answer.replace(/^\s+/, "");
    }
    return {
        answer,
        thoughts: thoughtChunks.join("\n\n"),
        isThinking,
    };
}
export function isSafeLinkUrl(url) {
    const trimmed = url.trim();
    const lower = trimmed.toLowerCase();
    return ((lower.startsWith("https://") || lower.startsWith("http://")) &&
        trimmed.length > 8 &&
        !/[\s<>"'`]/.test(trimmed));
}
function isWordChar(ch) {
    if (!ch)
        return false;
    const code = ch.charCodeAt(0);
    return ((code >= 48 && code <= 57) ||
        (code >= 65 && code <= 90) ||
        (code >= 97 && code <= 122) ||
        code === 95);
}
function findMatchingDelim(text, from, delim, requireBoundary) {
    let idx = from;
    while (idx < text.length) {
        const found = text.indexOf(delim, idx);
        if (found === -1)
            return -1;
        // Skip escaped delimiters (`\*`)
        if (found > 0 && text.charCodeAt(found - 1) === 92 /* '\\' */) {
            idx = found + delim.length;
            continue;
        }
        // Single `*` must not match `**`
        if (delim.length === 1 &&
            ((found > 0 && text[found - 1] === delim) ||
                (found + 1 < text.length && text[found + 1] === delim))) {
            idx = found + 1;
            continue;
        }
        const prev = text[found - 1];
        const next = text[found + delim.length];
        if (prev && /\s/.test(prev)) {
            idx = found + delim.length;
            continue;
        }
        if (requireBoundary && isWordChar(next)) {
            idx = found + delim.length;
            continue;
        }
        if (found > from) {
            return found;
        }
        idx = found + delim.length;
    }
    return -1;
}
function matchBareUrlEnd(text, start) {
    let end = start;
    while (end < text.length && !/[\s<>"'`]/.test(text[end])) {
        end += 1;
    }
    // Trim trailing sentence punctuation unless balanced inside URL (e.g. parentheses)
    while (end > start) {
        const last = text[end - 1];
        if (last === "." || last === "," || last === ";" || last === ":" || last === "!" || last === "?") {
            end -= 1;
        }
        else if (last === ")" || last === "]") {
            const open = last === ")" ? "(" : "[";
            const slice = text.slice(start, end);
            const opens = slice.split(open).length - 1;
            const closes = slice.split(last).length - 1;
            if (closes > opens) {
                end -= 1;
            }
            else {
                break;
            }
        }
        else {
            break;
        }
    }
    return end;
}
function pushText(out, text) {
    if (!text)
        return;
    const last = out[out.length - 1];
    if (last && last.kind === "text") {
        out[out.length - 1] = { kind: "text", text: last.text + text };
    }
    else {
        out.push({ kind: "text", text });
    }
}
/**
 * Parses a safe inline Markdown subset: inline code, **bold**, *italic* / _italic_,
 * [label](https://...) links, and bare https:// URLs.
 * Unclosed delimiters are emitted literally so streaming never breaks markup.
 */
export function parseInlineMarkdown(text, depth = 0) {
    const out = [];
    let i = 0;
    const len = text.length;
    while (i < len) {
        const ch = text[i];
        // Inline code: `...` or ``...``
        if (ch === "`") {
            let ticks = 1;
            while (i + ticks < len && text[i + ticks] === "`") {
                ticks += 1;
            }
            const delim = "`".repeat(ticks);
            const closeIdx = text.indexOf(delim, i + ticks);
            if (closeIdx !== -1 && closeIdx > i + ticks) {
                let inner = text.slice(i + ticks, closeIdx);
                if (inner.length >= 2 && inner.startsWith(" ") && inner.endsWith(" ") && inner.trim().length > 0) {
                    inner = inner.slice(1, -1);
                }
                out.push({ kind: "code", code: inner });
                i = closeIdx + ticks;
                continue;
            }
            pushText(out, delim);
            i += ticks;
            continue;
        }
        // Markdown link: [label](url)
        if (ch === "[") {
            const closeBracket = text.indexOf("]", i + 1);
            if (closeBracket !== -1 && closeBracket + 1 < len && text[closeBracket + 1] === "(") {
                const closeParen = text.indexOf(")", closeBracket + 2);
                if (closeParen !== -1) {
                    const label = text.slice(i + 1, closeBracket);
                    const url = text.slice(closeBracket + 2, closeParen).trim();
                    if (label.length > 0 && isSafeLinkUrl(url)) {
                        out.push({ kind: "link", label, url });
                        i = closeParen + 1;
                        continue;
                    }
                }
            }
        }
        // Bare http(s):// URL
        if ((ch === "h" || ch === "H") &&
            (startsWithIgnoreCase(text, i, "https://") || startsWithIgnoreCase(text, i, "http://")) &&
            (i === 0 || !isWordChar(text[i - 1]))) {
            const end = matchBareUrlEnd(text, i);
            const url = text.slice(i, end);
            if (isSafeLinkUrl(url)) {
                out.push({ kind: "link", label: url, url });
                i = end;
                continue;
            }
        }
        // Bold: **...**
        if (depth < 4 && ch === "*" && i + 1 < len && text[i + 1] === "*") {
            const after = text[i + 2];
            if (after && !/\s/.test(after) && after !== "*") {
                const closeIdx = findMatchingDelim(text, i + 2, "**", false);
                if (closeIdx !== -1) {
                    const inner = text.slice(i + 2, closeIdx);
                    out.push({ kind: "bold", children: parseInlineMarkdown(inner, depth + 1) });
                    i = closeIdx + 2;
                    continue;
                }
            }
        }
        // Italic: *...*
        if (depth < 4 && ch === "*" && text[i + 1] !== "*") {
            const after = text[i + 1];
            if (after && !/\s/.test(after)) {
                const closeIdx = findMatchingDelim(text, i + 1, "*", false);
                if (closeIdx !== -1) {
                    const inner = text.slice(i + 1, closeIdx);
                    out.push({ kind: "italic", children: parseInlineMarkdown(inner, depth + 1) });
                    i = closeIdx + 1;
                    continue;
                }
            }
        }
        // Italic: _..._ ONLY at non-word boundaries (so snake_case identifiers like frame_count stay intact)
        if (depth < 4 && ch === "_" && text[i + 1] !== "_" && !isWordChar(text[i - 1])) {
            const after = text[i + 1];
            if (after && !/\s/.test(after)) {
                const closeIdx = findMatchingDelim(text, i + 1, "_", true);
                if (closeIdx !== -1) {
                    const inner = text.slice(i + 1, closeIdx);
                    out.push({ kind: "italic", children: parseInlineMarkdown(inner, depth + 1) });
                    i = closeIdx + 1;
                    continue;
                }
            }
        }
        pushText(out, ch);
        i += 1;
    }
    return out;
}
const HEADING_RE = /^\s{0,3}(#{1,6})\s+(.+?)\s*#*$/;
const BULLET_RE = /^\s*[-*+]\s+(.+)$/;
const ORDERED_RE = /^\s*(\d+)[.)]\s+(.+)$/;
const FENCE_RE = /^\s*```(.*)$/;
/**
 * Parses a safe block+inline Markdown subset for Coach responses.
 * Handles unclosed fenced code blocks cleanly while streaming.
 */
export function parseCoachMarkdown(markdown) {
    const normalized = markdown.replace(/\r\n/g, "\n");
    if (!normalized.trim())
        return [];
    const lines = normalized.split("\n");
    const blocks = [];
    let i = 0;
    while (i < lines.length) {
        const line = lines[i];
        // Skip blank lines
        if (line.trim().length === 0) {
            i += 1;
            continue;
        }
        // Fenced code block ```lang
        const fenceMatch = line.match(FENCE_RE);
        if (fenceMatch) {
            const lang = fenceMatch[1].trim().split(/\s+/)[0]?.toLowerCase() ?? "";
            i += 1;
            const codeLines = [];
            let closed = false;
            while (i < lines.length) {
                if (/^\s*```\s*$/.test(lines[i])) {
                    closed = true;
                    i += 1;
                    break;
                }
                codeLines.push(lines[i]);
                i += 1;
            }
            blocks.push({
                kind: "code_block",
                lang,
                code: codeLines.join("\n"),
                closed,
            });
            continue;
        }
        // Heading: # .. ######
        const headingMatch = line.match(HEADING_RE);
        if (headingMatch) {
            blocks.push({
                kind: "heading",
                level: headingMatch[1].length,
                inlines: parseInlineMarkdown(headingMatch[2].trim()),
            });
            i += 1;
            continue;
        }
        // Bullet list
        if (BULLET_RE.test(line)) {
            const items = [];
            while (i < lines.length) {
                const m = lines[i].match(BULLET_RE);
                if (!m)
                    break;
                items.push(parseInlineMarkdown(m[1].trim()));
                i += 1;
            }
            blocks.push({ kind: "bullet_list", items });
            continue;
        }
        // Ordered list
        if (ORDERED_RE.test(line)) {
            const items = [];
            while (i < lines.length) {
                const m = lines[i].match(ORDERED_RE);
                if (!m)
                    break;
                items.push({
                    num: Number.parseInt(m[1], 10) || items.length + 1,
                    inlines: parseInlineMarkdown(m[2].trim()),
                });
                i += 1;
            }
            blocks.push({ kind: "ordered_list", items });
            continue;
        }
        // Paragraph (consecutive prose lines until blank line or structural block)
        const paraLines = [];
        while (i < lines.length) {
            const cur = lines[i];
            if (cur.trim().length === 0 ||
                FENCE_RE.test(cur) ||
                HEADING_RE.test(cur) ||
                BULLET_RE.test(cur) ||
                ORDERED_RE.test(cur)) {
                break;
            }
            paraLines.push(cur);
            i += 1;
        }
        if (paraLines.length > 0) {
            blocks.push({
                kind: "paragraph",
                inlines: parseInlineMarkdown(paraLines.join("\n")),
            });
        }
    }
    return blocks;
}
// ---------------------------------------------------------------------------
// HTML escaping & safe Markdown HTML rendering (reusing Rust/WGSL syntax.ts)
// ---------------------------------------------------------------------------
export function escapeHtml(text) {
    return text
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;")
        .replace(/'/g, "&#39;");
}
function renderTokensHtml(tokens) {
    let html = "";
    for (const tok of tokens) {
        html += `<span class="tok-${tok.kind}">${escapeHtml(tok.text)}</span>`;
    }
    return html;
}
/**
 * Renders a fenced code block body with Rust/WGSL syntax highlighting when
 * `lang` is rust/rs/wgsl (or empty), falling back to escaped monochrome text.
 */
export function renderHighlightedCodeBlockHtml(code, lang) {
    const cleanLang = lang.trim().toLowerCase();
    const isRust = cleanLang === "rust" || cleanLang === "rs" || cleanLang === "";
    const isWgsl = cleanLang === "wgsl";
    if (!isRust && !isWgsl) {
        return escapeHtml(code);
    }
    const lines = code.split("\n");
    const state = createTokenizerState();
    const renderedLines = [];
    for (const line of lines) {
        if (line.length === 0) {
            renderedLines.push("");
            continue;
        }
        const tokens = isWgsl ? tokenizeWgslLine(line, state) : tokenizeRustLine(line, state);
        renderedLines.push(renderTokensHtml(tokens));
    }
    return renderedLines.join("\n");
}
function renderInlinesHtml(inlines) {
    let html = "";
    for (const node of inlines) {
        switch (node.kind) {
            case "text":
                html += escapeHtml(node.text).replace(/\n/g, "<br>");
                break;
            case "code":
                html += `<code class="coach-md-code">${escapeHtml(node.code)}</code>`;
                break;
            case "bold":
                html += `<strong class="coach-md-bold">${renderInlinesHtml(node.children)}</strong>`;
                break;
            case "italic":
                html += `<em class="coach-md-italic">${renderInlinesHtml(node.children)}</em>`;
                break;
            case "link":
                if (isSafeLinkUrl(node.url)) {
                    html += `<a class="coach-md-link" href="${escapeHtml(node.url)}" target="_blank" rel="noopener noreferrer">${escapeHtml(node.label)}</a>`;
                }
                else {
                    html += escapeHtml(node.label);
                }
                break;
        }
    }
    return html;
}
/**
 * Renders a single parsed `MdBlock` to sanitized HTML.
 */
export function renderMdBlockToHtml(block) {
    switch (block.kind) {
        case "heading":
            return `<div class="coach-md-heading" role="heading" aria-level="${Math.min(6, Math.max(2, block.level + 1))}">${renderInlinesHtml(block.inlines)}</div>`;
        case "code_block": {
            const langBadge = block.lang
                ? `<div class="coach-md-code-lang small muted">${escapeHtml(block.lang)}</div>`
                : "";
            const body = renderHighlightedCodeBlockHtml(block.code, block.lang);
            return `<div class="coach-md-pre-wrap">${langBadge}<pre class="coach-md-pre"><code>${body}</code></pre></div>`;
        }
        case "bullet_list": {
            const lis = block.items
                .map((item) => `<li>${renderInlinesHtml(item)}</li>`)
                .join("");
            return `<ul class="coach-md-list">${lis}</ul>`;
        }
        case "ordered_list": {
            const startAttr = block.items.length > 0 && block.items[0].num !== 1
                ? ` start="${block.items[0].num}"`
                : "";
            const lis = block.items
                .map((item) => `<li>${renderInlinesHtml(item.inlines)}</li>`)
                .join("");
            return `<ol class="coach-md-list coach-md-olist"${startAttr}>${lis}</ol>`;
        }
        case "paragraph":
            return `<p class="coach-md-p">${renderInlinesHtml(block.inlines)}</p>`;
    }
}
/**
 * Renders a safe Markdown subset string to sanitized HTML (all raw HTML escaped).
 */
export function renderCoachMarkdownToHtml(markdown) {
    const blocks = parseCoachMarkdown(markdown);
    return blocks.map(renderMdBlockToHtml).join("");
}
/**
 * Computes a compact key for a block so incremental streaming renderers can
 * skip re-rendering unchanged leading blocks.
 */
export function mdBlockKey(block) {
    return JSON.stringify(block);
}
// ---------------------------------------------------------------------------
// User turn label formatting (mirrors desktop coach_format.rs)
// ---------------------------------------------------------------------------
/**
 * Formats the display label for a user turn in the conversation thread:
 * - Typed question: `[HINT] How does the dithering work?`
 * - Action on diagnostic: `[EXPLAIN] line 32: [E0308] mismatched types`
 * - Action without question/diagnostic: `[HINT] Hint for current sketch`
 */
export function formatUserTurnLabel(mode, question, focusedDiagnostic) {
    const tag = `[${mode.toUpperCase()}]`;
    const trimmed = question.trim();
    if (trimmed.length > 0) {
        return `${tag} ${trimmed}`;
    }
    if (focusedDiagnostic) {
        const headline = focusedDiagnostic.code
            ? `${focusedDiagnostic.code}: ${focusedDiagnostic.message}`
            : focusedDiagnostic.message;
        return `${tag} line ${focusedDiagnostic.line}: ${headline}`;
    }
    switch (mode) {
        case "hint":
            return `${tag} Hint for current sketch`;
        case "explain":
            return `${tag} Explain current sketch`;
        case "code":
            return `${tag} Fix current sketch`;
        case "ask":
            return `${tag} Question about current sketch`;
    }
}
/**
 * Formats the concise user text stored in conversation history for follow-up prompts.
 */
export function formatHistoryUserText(mode, question, focusedDiagnostic) {
    const trimmed = question.trim();
    if (trimmed.length > 0) {
        return trimmed;
    }
    return formatUserTurnLabel(mode, "", focusedDiagnostic);
}
