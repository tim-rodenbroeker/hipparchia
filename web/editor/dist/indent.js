/**
 * Auto-indentation and closing-delimiter dedent logic for the web code editor.
 *
 * Pure string/offset transforms matching the desktop egui editor rules so both
 * editors behave identically and every rule can be unit-tested in Node.
 */
export const INDENT_UNIT = "    ";
/** Apply a TextEditOp to `code` and return the resulting string and caret offset. */
export function applyEdit(code, op) {
    const next = code.slice(0, op.replaceStart) + op.insertText + code.slice(op.replaceEnd);
    return { code: next, cursor: op.cursor };
}
/**
 * Compute the auto-indent edit for pressing Enter with selection
 * `[selStart, selEnd]`.
 */
export function computeEnterIndent(code, selStart, selEnd) {
    const start = Math.max(0, Math.min(selStart, selEnd, code.length));
    const end = Math.max(0, Math.min(Math.max(selStart, selEnd), code.length));
    const lineStart = findLineStart(code, start);
    const outerIndent = leadingHorizontalWs(code.slice(lineStart, start));
    const initialState = scanStateBefore(code, lineStart);
    const prefix = scanLinePrefix(code, lineStart, start, initialState);
    const canSplitPair = prefix.onlyWsSinceLastCodeChar &&
        (prefix.state.kind === "rustCode" ||
            (prefix.state.kind === "rawString" &&
                !prefix.state.wgslLineComment &&
                prefix.state.wgslBlockCommentDepth === 0));
    if (canSplitPair && prefix.lastCodeChar !== null) {
        const expectedCloser = matchingCloser(prefix.lastCodeChar);
        if (expectedCloser !== null) {
            const closerPos = nextNonWsOnLine(code, end, expectedCloser);
            if (closerPos !== null) {
                const replaceStart = prefix.lastCodeCharEnd;
                const innerIndent = outerIndent + INDENT_UNIT;
                const insertText = `\n${innerIndent}\n${outerIndent}`;
                return {
                    replaceStart,
                    replaceEnd: closerPos,
                    insertText,
                    cursor: replaceStart + 1 + innerIndent.length,
                };
            }
        }
    }
    const canIncreaseIndent = prefix.state.kind === "rustCode" ||
        prefix.state.kind === "rustLineComment" ||
        (prefix.state.kind === "rawString" && prefix.state.wgslBlockCommentDepth === 0);
    const isOpener = prefix.lastCodeChar === "{" ||
        prefix.lastCodeChar === "(" ||
        prefix.lastCodeChar === "[";
    const nextIndent = canIncreaseIndent && isOpener ? outerIndent + INDENT_UNIT : outerIndent;
    const insertText = `\n${nextIndent}`;
    return {
        replaceStart: start,
        replaceEnd: end,
        insertText,
        cursor: start + insertText.length,
    };
}
/**
 * Compute an auto-dedent edit when typing a closing delimiter (`}`, `)`, `]`)
 * as the first non-blank character of a line.
 */
export function computeClosingCharDedent(code, selStart, selEnd, ch) {
    if ((ch !== "}" && ch !== ")" && ch !== "]") || selStart !== selEnd) {
        return null;
    }
    const caret = Math.max(0, Math.min(selStart, code.length));
    const lineStart = findLineStart(code, caret);
    const beforeCaret = code.slice(lineStart, caret);
    if (beforeCaret.length === 0 || !isAllHorizontalWs(beforeCaret)) {
        return null;
    }
    const state = scanStateBefore(code, lineStart);
    const canDedent = state.kind === "rustCode" ||
        (state.kind === "rawString" && state.wgslBlockCommentDepth === 0);
    if (!canDedent) {
        return null;
    }
    const dedented = dedentOneLevel(beforeCaret);
    const replaceStart = lineStart + dedented.length;
    return {
        replaceStart,
        replaceEnd: caret,
        insertText: ch,
        cursor: replaceStart + 1,
    };
}
function findLineStart(code, pos) {
    const nl = code.lastIndexOf("\n", pos - 1);
    return nl === -1 ? 0 : nl + 1;
}
function leadingHorizontalWs(linePrefix) {
    let end = 0;
    while (end < linePrefix.length) {
        const c = linePrefix.charCodeAt(end);
        if (c !== 32 && c !== 9)
            break;
        end += 1;
    }
    return linePrefix.slice(0, end);
}
function isAllHorizontalWs(s) {
    for (let i = 0; i < s.length; i++) {
        const c = s.charCodeAt(i);
        if (c !== 32 && c !== 9)
            return false;
    }
    return true;
}
function dedentOneLevel(ws) {
    if (ws.endsWith("\t")) {
        return ws.slice(0, -1);
    }
    let remove = 0;
    while (remove < INDENT_UNIT.length &&
        remove < ws.length &&
        ws.charCodeAt(ws.length - 1 - remove) === 32) {
        remove += 1;
    }
    return ws.slice(0, ws.length - remove);
}
function matchingCloser(opener) {
    if (opener === "{")
        return "}";
    if (opener === "(")
        return ")";
    if (opener === "[")
        return "]";
    return null;
}
function nextNonWsOnLine(code, start, expected) {
    let i = start;
    while (i < code.length) {
        const c = code.charCodeAt(i);
        if (c === 32 || c === 9) {
            i += 1;
            continue;
        }
        break;
    }
    if (i < code.length && code[i] === expected) {
        return i;
    }
    return null;
}
function isIdentCode(c) {
    return ((c >= 65 && c <= 90) ||
        (c >= 97 && c <= 122) ||
        (c >= 48 && c <= 57) ||
        c === 95);
}
function charStep(code, i) {
    const c = code.charCodeAt(i);
    if (c >= 0xd800 && c <= 0xdbff && i + 1 < code.length) {
        const next = code.charCodeAt(i + 1);
        if (next >= 0xdc00 && next <= 0xdfff) {
            return 2;
        }
    }
    return 1;
}
function tryMatchRawStringOpen(code, i, limit) {
    const ch = code.charCodeAt(i);
    let rPos = -1;
    if (ch === 114 && (i === 0 || !isIdentCode(code.charCodeAt(i - 1)))) {
        // 'r'
        rPos = i;
    }
    else if ((ch === 98 || ch === 99) &&
        (i === 0 || !isIdentCode(code.charCodeAt(i - 1))) &&
        i + 1 < limit &&
        code.charCodeAt(i + 1) === 114) {
        // 'br' or 'cr'
        rPos = i + 1;
    }
    else {
        return null;
    }
    let j = rPos + 1;
    let hashes = 0;
    while (j < limit && code.charCodeAt(j) === 35) {
        hashes += 1;
        j += 1;
    }
    if (j < limit && code.charCodeAt(j) === 34) {
        return { after: j + 1, hashes };
    }
    return null;
}
function tryMatchRawStringClose(code, i, limit, hashes) {
    if (code.charCodeAt(i) !== 34 || i + 1 + hashes > limit) {
        return null;
    }
    for (let k = 0; k < hashes; k++) {
        if (code.charCodeAt(i + 1 + k) !== 35) {
            return null;
        }
    }
    return i + 1 + hashes;
}
function tryMatchCharLiteral(code, i, limit) {
    if (code.charCodeAt(i) !== 39 || i + 1 >= limit) {
        return null;
    }
    const next = code.charCodeAt(i + 1);
    if (next === 92) {
        // Escaped char literal: '\n', '\'', '\x7f', '\u{1F600}', etc.
        let j = i + 2;
        if (j >= limit)
            return null;
        const esc = code.charCodeAt(j);
        if (esc === 10 || esc === 13)
            return null;
        j += 1;
        const maxEnd = Math.min(i + 16, limit);
        while (j < maxEnd) {
            const c = code.charCodeAt(j);
            if (c === 39)
                return j + 1;
            if (c === 10 || c === 13 || c === 32 || c === 9)
                return null;
            j += 1;
        }
        return null;
    }
    if (next !== 39 && next !== 10 && next !== 13) {
        const close = i + 1 + charStep(code, i + 1);
        if (close < limit && code.charCodeAt(close) === 39) {
            return close + 1;
        }
    }
    return null;
}
function scanStateBefore(code, lineStart) {
    let state = { kind: "rustCode" };
    let i = 0;
    while (i < lineStart) {
        const c = code.charCodeAt(i);
        switch (state.kind) {
            case "rustCode": {
                if (c === 47 && i + 1 < lineStart && code.charCodeAt(i + 1) === 47) {
                    state = { kind: "rustLineComment" };
                    i += 2;
                }
                else if (c === 47 &&
                    i + 1 < lineStart &&
                    code.charCodeAt(i + 1) === 42) {
                    state = { kind: "rustBlockComment", depth: 1 };
                    i += 2;
                }
                else {
                    const raw = tryMatchRawStringOpen(code, i, lineStart);
                    if (raw !== null) {
                        state = {
                            kind: "rawString",
                            hashes: raw.hashes,
                            wgslLineComment: false,
                            wgslBlockCommentDepth: 0,
                        };
                        i = raw.after;
                    }
                    else if (c === 34) {
                        state = { kind: "rustString" };
                        i += 1;
                    }
                    else if (c === 39) {
                        const after = tryMatchCharLiteral(code, i, lineStart);
                        i = after !== null ? after : i + 1;
                    }
                    else {
                        i += 1;
                    }
                }
                break;
            }
            case "rustLineComment": {
                if (c === 10) {
                    state = { kind: "rustCode" };
                }
                i += 1;
                break;
            }
            case "rustBlockComment": {
                if (c === 47 && i + 1 < lineStart && code.charCodeAt(i + 1) === 42) {
                    state = { kind: "rustBlockComment", depth: state.depth + 1 };
                    i += 2;
                }
                else if (c === 42 &&
                    i + 1 < lineStart &&
                    code.charCodeAt(i + 1) === 47) {
                    state =
                        state.depth === 1
                            ? { kind: "rustCode" }
                            : { kind: "rustBlockComment", depth: state.depth - 1 };
                    i += 2;
                }
                else {
                    i += 1;
                }
                break;
            }
            case "rustString": {
                if (c === 92) {
                    i = Math.min(i + 2, lineStart);
                }
                else if (c === 34) {
                    state = { kind: "rustCode" };
                    i += 1;
                }
                else {
                    i += 1;
                }
                break;
            }
            case "rawString": {
                const closed = tryMatchRawStringClose(code, i, lineStart, state.hashes);
                if (closed !== null) {
                    state = { kind: "rustCode" };
                    i = closed;
                }
                else if (state.wgslLineComment) {
                    if (c === 10) {
                        state = {
                            kind: "rawString",
                            hashes: state.hashes,
                            wgslLineComment: false,
                            wgslBlockCommentDepth: state.wgslBlockCommentDepth,
                        };
                    }
                    i += 1;
                }
                else if (state.wgslBlockCommentDepth > 0) {
                    if (c === 47 && i + 1 < lineStart && code.charCodeAt(i + 1) === 42) {
                        state = {
                            kind: "rawString",
                            hashes: state.hashes,
                            wgslLineComment: false,
                            wgslBlockCommentDepth: state.wgslBlockCommentDepth + 1,
                        };
                        i += 2;
                    }
                    else if (c === 42 &&
                        i + 1 < lineStart &&
                        code.charCodeAt(i + 1) === 47) {
                        state = {
                            kind: "rawString",
                            hashes: state.hashes,
                            wgslLineComment: false,
                            wgslBlockCommentDepth: state.wgslBlockCommentDepth - 1,
                        };
                        i += 2;
                    }
                    else {
                        i += 1;
                    }
                }
                else if (c === 47 &&
                    i + 1 < lineStart &&
                    code.charCodeAt(i + 1) === 47) {
                    state = {
                        kind: "rawString",
                        hashes: state.hashes,
                        wgslLineComment: true,
                        wgslBlockCommentDepth: 0,
                    };
                    i += 2;
                }
                else if (c === 47 &&
                    i + 1 < lineStart &&
                    code.charCodeAt(i + 1) === 42) {
                    state = {
                        kind: "rawString",
                        hashes: state.hashes,
                        wgslLineComment: false,
                        wgslBlockCommentDepth: 1,
                    };
                    i += 2;
                }
                else {
                    i += 1;
                }
                break;
            }
        }
    }
    return state;
}
function scanLinePrefix(code, lineStart, end, initialState) {
    let state = initialState;
    let lastCodeChar = null;
    let lastCodeCharEnd = lineStart;
    let onlyWsSinceLastCodeChar = false;
    let i = lineStart;
    while (i < end) {
        const c = code.charCodeAt(i);
        switch (state.kind) {
            case "rustCode": {
                if (c === 47 && i + 1 < end && code.charCodeAt(i + 1) === 47) {
                    state = { kind: "rustLineComment" };
                    onlyWsSinceLastCodeChar = false;
                    i = end;
                }
                else if (c === 47 && i + 1 < end && code.charCodeAt(i + 1) === 42) {
                    state = { kind: "rustBlockComment", depth: 1 };
                    onlyWsSinceLastCodeChar = false;
                    i += 2;
                }
                else {
                    const raw = tryMatchRawStringOpen(code, i, end);
                    if (raw !== null) {
                        state = {
                            kind: "rawString",
                            hashes: raw.hashes,
                            wgslLineComment: false,
                            wgslBlockCommentDepth: 0,
                        };
                        lastCodeChar = null;
                        lastCodeCharEnd = raw.after;
                        onlyWsSinceLastCodeChar = false;
                        i = raw.after;
                    }
                    else if (c === 34) {
                        state = { kind: "rustString" };
                        lastCodeChar = '"';
                        lastCodeCharEnd = i + 1;
                        onlyWsSinceLastCodeChar = false;
                        i += 1;
                    }
                    else if (c === 39) {
                        const after = tryMatchCharLiteral(code, i, end);
                        lastCodeChar = "'";
                        lastCodeCharEnd = after !== null ? after : i + 1;
                        onlyWsSinceLastCodeChar = true;
                        i = lastCodeCharEnd;
                    }
                    else if (c === 32 || c === 9 || c === 13) {
                        i += 1;
                    }
                    else {
                        const step = charStep(code, i);
                        lastCodeChar = code.slice(i, i + step);
                        lastCodeCharEnd = i + step;
                        onlyWsSinceLastCodeChar = true;
                        i += step;
                    }
                }
                break;
            }
            case "rustLineComment": {
                onlyWsSinceLastCodeChar = false;
                i = end;
                break;
            }
            case "rustBlockComment": {
                onlyWsSinceLastCodeChar = false;
                if (c === 47 && i + 1 < end && code.charCodeAt(i + 1) === 42) {
                    state = { kind: "rustBlockComment", depth: state.depth + 1 };
                    i += 2;
                }
                else if (c === 42 && i + 1 < end && code.charCodeAt(i + 1) === 47) {
                    state =
                        state.depth === 1
                            ? { kind: "rustCode" }
                            : { kind: "rustBlockComment", depth: state.depth - 1 };
                    i += 2;
                }
                else {
                    i += 1;
                }
                break;
            }
            case "rustString": {
                onlyWsSinceLastCodeChar = false;
                if (c === 92) {
                    i = Math.min(i + 2, end);
                }
                else if (c === 34) {
                    state = { kind: "rustCode" };
                    lastCodeChar = '"';
                    lastCodeCharEnd = i + 1;
                    onlyWsSinceLastCodeChar = true;
                    i += 1;
                }
                else {
                    i += 1;
                }
                break;
            }
            case "rawString": {
                const closed = tryMatchRawStringClose(code, i, end, state.hashes);
                if (closed !== null) {
                    state = { kind: "rustCode" };
                    lastCodeChar = '"';
                    lastCodeCharEnd = closed;
                    onlyWsSinceLastCodeChar = true;
                    i = closed;
                }
                else if (state.wgslLineComment) {
                    onlyWsSinceLastCodeChar = false;
                    i = end;
                }
                else if (state.wgslBlockCommentDepth > 0) {
                    onlyWsSinceLastCodeChar = false;
                    if (c === 47 && i + 1 < end && code.charCodeAt(i + 1) === 42) {
                        state = {
                            kind: "rawString",
                            hashes: state.hashes,
                            wgslLineComment: false,
                            wgslBlockCommentDepth: state.wgslBlockCommentDepth + 1,
                        };
                        i += 2;
                    }
                    else if (c === 42 && i + 1 < end && code.charCodeAt(i + 1) === 47) {
                        state = {
                            kind: "rawString",
                            hashes: state.hashes,
                            wgslLineComment: false,
                            wgslBlockCommentDepth: state.wgslBlockCommentDepth - 1,
                        };
                        i += 2;
                    }
                    else {
                        i += 1;
                    }
                }
                else if (c === 47 && i + 1 < end && code.charCodeAt(i + 1) === 47) {
                    state = {
                        kind: "rawString",
                        hashes: state.hashes,
                        wgslLineComment: true,
                        wgslBlockCommentDepth: 0,
                    };
                    onlyWsSinceLastCodeChar = false;
                    i = end;
                }
                else if (c === 47 && i + 1 < end && code.charCodeAt(i + 1) === 42) {
                    state = {
                        kind: "rawString",
                        hashes: state.hashes,
                        wgslLineComment: false,
                        wgslBlockCommentDepth: 1,
                    };
                    onlyWsSinceLastCodeChar = false;
                    i += 2;
                }
                else if (c === 32 || c === 9 || c === 13) {
                    i += 1;
                }
                else {
                    const step = charStep(code, i);
                    lastCodeChar = code.slice(i, i + step);
                    lastCodeCharEnd = i + step;
                    onlyWsSinceLastCodeChar = true;
                    i += step;
                }
                break;
            }
        }
    }
    return {
        state,
        lastCodeChar,
        lastCodeCharEnd,
        onlyWsSinceLastCodeChar,
    };
}
