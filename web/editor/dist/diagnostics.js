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
