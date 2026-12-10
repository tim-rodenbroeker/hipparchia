//! Auto-indentation and closing-delimiter dedent logic for the code editor.
//!
//! Pure string/cursor transforms with zero GUI dependencies so every rule can
//! be tested headlessly and reused directly by [`crate::code_editor`].

/// Default indentation unit (4 spaces, matching Rust and Hipparchia examples).
pub const INDENT_UNIT: &str = "    ";

/// A single atomic text edit expressed in Unicode scalar (`char`) indices,
/// matching `egui::text::CCursor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEditOp {
    /// Start of the range to replace (inclusive, in `char` indices).
    pub replace_start: usize,
    /// End of the range to replace (exclusive, in `char` indices).
    pub replace_end: usize,
    /// Text inserted in place of `replace_start..replace_end`.
    pub insert_text: String,
    /// Resulting collapsed cursor position (in `char` indices).
    pub cursor: usize,
}

/// Apply a [`TextEditOp`] in place to `code`.
pub fn apply_edit(code: &mut String, op: &TextEditOp) {
    let start_byte = char_to_byte(code, op.replace_start);
    let end_byte = char_to_byte(code, op.replace_end);
    code.replace_range(start_byte..end_byte, &op.insert_text);
}

/// Compute the auto-indent edit for pressing `Enter` with selection
/// `[sel_start_char, sel_end_char]` (in `char` indices).
///
/// Rules:
/// - Keeps the leading horizontal whitespace of the current line (up to the caret).
/// - If the line before the caret ends with `{`, `(`, or `[` (ignoring trailing
///   spaces and comments), adds one indent level (`INDENT_UNIT`).
/// - If the caret is directly between an opener (`{`, `(`, `[`) and its matching
///   closer (`}`, `)`, `]`) on the same line (ignoring horizontal spaces around
///   the caret), places the closer on its own line at the outer indent level
///   with the caret on an indented blank line in between.
/// - Inside multi-line raw strings (`r#"..."#`, e.g. WGSL in `PixelShader::new`),
///   keeps the previous line's indentation and applies the same brace/comment
///   rules for WGSL.
pub fn compute_enter_indent(
    code: &str,
    sel_start_char: usize,
    sel_end_char: usize,
) -> TextEditOp {
    let start_char = sel_start_char.min(sel_end_char);
    let end_char = sel_start_char.max(sel_end_char);
    let start_byte = char_to_byte(code, start_char);
    let end_byte = char_to_byte(code, end_char);

    let line_start_byte = find_line_start(code, start_byte);
    let outer_indent = leading_horizontal_ws(&code[line_start_byte..start_byte]);

    let initial_state = scan_state_before(code, line_start_byte);
    let prefix = scan_line_prefix(code, line_start_byte, start_byte, initial_state);

    let can_split_pair = prefix.only_ws_since_last_code_char
        && matches!(
            prefix.state,
            LexState::RustCode
                | LexState::RawString {
                    wgsl_line_comment: false,
                    wgsl_block_comment_depth: 0,
                    ..
                }
        );

    if can_split_pair {
        if let Some(expected_closer) = prefix.last_code_char.and_then(matching_closer) {
            if let Some(closer_byte) = next_non_ws_on_line(code, end_byte, expected_closer) {
                let replace_start_byte = prefix.last_code_char_end;
                let replace_start_char = byte_to_char(code, replace_start_byte);
                let replace_end_char = byte_to_char(code, closer_byte);
                let inner_indent = format!("{outer_indent}{INDENT_UNIT}");
                let insert_text = format!("\n{inner_indent}\n{outer_indent}");
                let cursor = replace_start_char + 1 + inner_indent.chars().count();
                return TextEditOp {
                    replace_start: replace_start_char,
                    replace_end: replace_end_char,
                    insert_text,
                    cursor,
                };
            }
        }
    }

    let can_increase_indent = matches!(
        prefix.state,
        LexState::RustCode
            | LexState::RustLineComment
            | LexState::RawString {
                wgsl_block_comment_depth: 0,
                ..
            }
    );

    let next_indent = if can_increase_indent
        && matches!(prefix.last_code_char, Some('{' | '(' | '['))
    {
        format!("{outer_indent}{INDENT_UNIT}")
    } else {
        outer_indent.to_string()
    };

    let insert_text = format!("\n{next_indent}");
    let cursor = start_char + insert_text.chars().count();
    TextEditOp {
        replace_start: start_char,
        replace_end: end_char,
        insert_text,
        cursor,
    }
}

/// Compute an auto-dedent edit when typing a closing delimiter (`}`, `)`, `]`)
/// as the first non-blank character of a line.
///
/// Returns `None` if no dedent should occur (non-closing character, active
/// selection, non-blank characters before the caret, column 0, or inside a
/// comment or normal string literal).
pub fn compute_closing_char_dedent(
    code: &str,
    sel_start_char: usize,
    sel_end_char: usize,
    ch: char,
) -> Option<TextEditOp> {
    if !matches!(ch, '}' | ')' | ']') || sel_start_char != sel_end_char {
        return None;
    }

    let caret_byte = char_to_byte(code, sel_start_char);
    let line_start_byte = find_line_start(code, caret_byte);
    let before_caret = &code[line_start_byte..caret_byte];

    if before_caret.is_empty() || !before_caret.bytes().all(|b| b == b' ' || b == b'\t') {
        return None;
    }

    let state = scan_state_before(code, line_start_byte);
    let can_dedent = matches!(
        state,
        LexState::RustCode
            | LexState::RawString {
                wgsl_block_comment_depth: 0,
                ..
            }
    );
    if !can_dedent {
        return None;
    }

    let dedented = dedent_one_level(before_caret);
    let replace_start_byte = line_start_byte + dedented.len();
    let replace_start_char = byte_to_char(code, replace_start_byte);

    Some(TextEditOp {
        replace_start: replace_start_char,
        replace_end: sel_start_char,
        insert_text: ch.to_string(),
        cursor: replace_start_char + 1,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LexState {
    RustCode,
    RustLineComment,
    RustBlockComment(usize),
    RustString,
    RawString {
        hashes: usize,
        wgsl_line_comment: bool,
        wgsl_block_comment_depth: usize,
    },
}

struct LinePrefixInfo {
    state: LexState,
    last_code_char: Option<char>,
    last_code_char_end: usize,
    only_ws_since_last_code_char: bool,
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

fn byte_to_char(s: &str, byte_idx: usize) -> usize {
    s[..byte_idx].chars().count()
}

fn find_line_start(code: &str, byte_pos: usize) -> usize {
    code[..byte_pos].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

fn leading_horizontal_ws(line_prefix: &str) -> &str {
    let end = line_prefix
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    &line_prefix[..end]
}

fn dedent_one_level(ws: &str) -> &str {
    if let Some(stripped) = ws.strip_suffix('\t') {
        return stripped;
    }
    let trailing_spaces = ws
        .bytes()
        .rev()
        .take_while(|&b| b == b' ')
        .take(INDENT_UNIT.len())
        .count();
    &ws[..ws.len() - trailing_spaces]
}

fn matching_closer(opener: char) -> Option<char> {
    match opener {
        '{' => Some('}'),
        '(' => Some(')'),
        '[' => Some(']'),
        _ => None,
    }
}

fn next_non_ws_on_line(code: &str, start_byte: usize, expected: char) -> Option<usize> {
    let bytes = code.as_bytes();
    let mut i = start_byte;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == expected as u8 {
        Some(i)
    } else {
        None
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn try_match_raw_string_open(bytes: &[u8], i: usize) -> Option<(usize, usize)> {
    let r_pos = if bytes[i] == b'r' && (i == 0 || !is_ident_byte(bytes[i - 1])) {
        i
    } else if (bytes[i] == b'b' || bytes[i] == b'c')
        && (i == 0 || !is_ident_byte(bytes[i - 1]))
        && bytes.get(i + 1) == Some(&b'r')
    {
        i + 1
    } else {
        return None;
    };

    let mut j = r_pos + 1;
    let mut hashes = 0usize;
    while j < bytes.len() && bytes[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if bytes.get(j) == Some(&b'"') {
        Some((j + 1, hashes))
    } else {
        None
    }
}

fn try_match_raw_string_close(bytes: &[u8], i: usize, hashes: usize) -> Option<usize> {
    if bytes[i] != b'"' || i + 1 + hashes > bytes.len() {
        return None;
    }
    if bytes[i + 1..i + 1 + hashes].iter().all(|&b| b == b'#') {
        Some(i + 1 + hashes)
    } else {
        None
    }
}

fn try_match_char_literal(code: &str, i: usize) -> Option<usize> {
    let bytes = code.as_bytes();
    if bytes[i] != b'\'' || i + 1 >= bytes.len() {
        return None;
    }
    if bytes[i + 1] == b'\\' {
        // Escaped char literal: '\n', '\'', '\x7f', '\u{1F600}', etc.
        let mut j = i + 2;
        if j >= bytes.len() || bytes[j] == b'\n' || bytes[j] == b'\r' {
            return None;
        }
        j += 1; // Skip the first escaped byte (so '\'' skips the escaped quote).
        let limit = (i + 16).min(bytes.len());
        while j < limit {
            match bytes[j] {
                b'\'' => return Some(j + 1),
                b'\n' | b'\r' | b' ' | b'\t' => return None,
                _ => j += 1,
            }
        }
        None
    } else if bytes[i + 1] != b'\'' && bytes[i + 1] != b'\n' && bytes[i + 1] != b'\r' {
        let ch = code[i + 1..].chars().next()?;
        let close = i + 1 + ch.len_utf8();
        if bytes.get(close) == Some(&b'\'') {
            Some(close + 1)
        } else {
            None
        }
    } else {
        None
    }
}

/// Scan the lexical state at `line_start_byte` (guaranteed to be at index 0 or
/// immediately after `'\n'`).
fn scan_state_before(code: &str, line_start_byte: usize) -> LexState {
    let bytes = code.as_bytes();
    let mut state = LexState::RustCode;
    let mut i = 0usize;

    while i < line_start_byte {
        match state {
            LexState::RustCode => {
                if bytes[i] == b'/' && i + 1 < line_start_byte && bytes[i + 1] == b'/' {
                    state = LexState::RustLineComment;
                    i += 2;
                } else if bytes[i] == b'/' && i + 1 < line_start_byte && bytes[i + 1] == b'*' {
                    state = LexState::RustBlockComment(1);
                    i += 2;
                } else if let Some((after, hashes)) =
                    try_match_raw_string_open(&bytes[..line_start_byte], i)
                {
                    state = LexState::RawString {
                        hashes,
                        wgsl_line_comment: false,
                        wgsl_block_comment_depth: 0,
                    };
                    i = after;
                } else if bytes[i] == b'"' {
                    state = LexState::RustString;
                    i += 1;
                } else if bytes[i] == b'\'' {
                    if let Some(after) = try_match_char_literal(&code[..line_start_byte], i) {
                        i = after;
                    } else {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            LexState::RustLineComment => {
                if bytes[i] == b'\n' {
                    state = LexState::RustCode;
                }
                i += 1;
            }
            LexState::RustBlockComment(depth) => {
                if bytes[i] == b'/' && i + 1 < line_start_byte && bytes[i + 1] == b'*' {
                    state = LexState::RustBlockComment(depth + 1);
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < line_start_byte && bytes[i + 1] == b'/' {
                    state = if depth == 1 {
                        LexState::RustCode
                    } else {
                        LexState::RustBlockComment(depth - 1)
                    };
                    i += 2;
                } else {
                    i += 1;
                }
            }
            LexState::RustString => {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(line_start_byte);
                } else if bytes[i] == b'"' {
                    state = LexState::RustCode;
                    i += 1;
                } else {
                    i += 1;
                }
            }
            LexState::RawString {
                hashes,
                wgsl_line_comment,
                wgsl_block_comment_depth,
            } => {
                if let Some(after) =
                    try_match_raw_string_close(&bytes[..line_start_byte], i, hashes)
                {
                    state = LexState::RustCode;
                    i = after;
                } else if wgsl_line_comment {
                    if bytes[i] == b'\n' {
                        state = LexState::RawString {
                            hashes,
                            wgsl_line_comment: false,
                            wgsl_block_comment_depth,
                        };
                    }
                    i += 1;
                } else if wgsl_block_comment_depth > 0 {
                    if bytes[i] == b'/' && i + 1 < line_start_byte && bytes[i + 1] == b'*' {
                        state = LexState::RawString {
                            hashes,
                            wgsl_line_comment: false,
                            wgsl_block_comment_depth: wgsl_block_comment_depth + 1,
                        };
                        i += 2;
                    } else if bytes[i] == b'*' && i + 1 < line_start_byte && bytes[i + 1] == b'/' {
                        state = LexState::RawString {
                            hashes,
                            wgsl_line_comment: false,
                            wgsl_block_comment_depth: wgsl_block_comment_depth - 1,
                        };
                        i += 2;
                    } else {
                        i += 1;
                    }
                } else if bytes[i] == b'/' && i + 1 < line_start_byte && bytes[i + 1] == b'/' {
                    state = LexState::RawString {
                        hashes,
                        wgsl_line_comment: true,
                        wgsl_block_comment_depth: 0,
                    };
                    i += 2;
                } else if bytes[i] == b'/' && i + 1 < line_start_byte && bytes[i + 1] == b'*' {
                    state = LexState::RawString {
                        hashes,
                        wgsl_line_comment: false,
                        wgsl_block_comment_depth: 1,
                    };
                    i += 2;
                } else {
                    i += 1;
                }
            }
        }
    }

    state
}

/// Scan the current line from `line_start_byte` to `end_byte` to determine the
/// lexical state at the caret and the last significant code character.
fn scan_line_prefix(
    code: &str,
    line_start_byte: usize,
    end_byte: usize,
    initial_state: LexState,
) -> LinePrefixInfo {
    let slice = &code[..end_byte];
    let bytes = slice.as_bytes();
    let mut state = initial_state;
    let mut last_code_char: Option<char> = None;
    let mut last_code_char_end = line_start_byte;
    let mut only_ws_since_last_code_char = false;
    let mut i = line_start_byte;

    while i < end_byte {
        match state {
            LexState::RustCode => {
                if bytes[i] == b'/' && i + 1 < end_byte && bytes[i + 1] == b'/' {
                    state = LexState::RustLineComment;
                    only_ws_since_last_code_char = false;
                    i = end_byte;
                } else if bytes[i] == b'/' && i + 1 < end_byte && bytes[i + 1] == b'*' {
                    state = LexState::RustBlockComment(1);
                    only_ws_since_last_code_char = false;
                    i += 2;
                } else if let Some((after, hashes)) = try_match_raw_string_open(bytes, i) {
                    state = LexState::RawString {
                        hashes,
                        wgsl_line_comment: false,
                        wgsl_block_comment_depth: 0,
                    };
                    last_code_char = None;
                    last_code_char_end = after;
                    only_ws_since_last_code_char = false;
                    i = after;
                } else if bytes[i] == b'"' {
                    state = LexState::RustString;
                    last_code_char = Some('"');
                    last_code_char_end = i + 1;
                    only_ws_since_last_code_char = false;
                    i += 1;
                } else if bytes[i] == b'\'' {
                    if let Some(after) = try_match_char_literal(slice, i) {
                        last_code_char = Some('\'');
                        last_code_char_end = after;
                        only_ws_since_last_code_char = true;
                        i = after;
                    } else {
                        last_code_char = Some('\'');
                        last_code_char_end = i + 1;
                        only_ws_since_last_code_char = true;
                        i += 1;
                    }
                } else if bytes[i] == b' ' || bytes[i] == b'\t' || bytes[i] == b'\r' {
                    i += 1;
                } else {
                    let ch = slice[i..].chars().next().unwrap_or('\0');
                    let next = i + ch.len_utf8();
                    last_code_char = Some(ch);
                    last_code_char_end = next;
                    only_ws_since_last_code_char = true;
                    i = next;
                }
            }
            LexState::RustLineComment => {
                only_ws_since_last_code_char = false;
                i = end_byte;
            }
            LexState::RustBlockComment(depth) => {
                only_ws_since_last_code_char = false;
                if bytes[i] == b'/' && i + 1 < end_byte && bytes[i + 1] == b'*' {
                    state = LexState::RustBlockComment(depth + 1);
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < end_byte && bytes[i + 1] == b'/' {
                    state = if depth == 1 {
                        LexState::RustCode
                    } else {
                        LexState::RustBlockComment(depth - 1)
                    };
                    i += 2;
                } else {
                    i += 1;
                }
            }
            LexState::RustString => {
                only_ws_since_last_code_char = false;
                if bytes[i] == b'\\' {
                    i = (i + 2).min(end_byte);
                } else if bytes[i] == b'"' {
                    state = LexState::RustCode;
                    last_code_char = Some('"');
                    last_code_char_end = i + 1;
                    only_ws_since_last_code_char = true;
                    i += 1;
                } else {
                    i += 1;
                }
            }
            LexState::RawString {
                hashes,
                wgsl_line_comment,
                wgsl_block_comment_depth,
            } => {
                if let Some(after) = try_match_raw_string_close(bytes, i, hashes) {
                    state = LexState::RustCode;
                    last_code_char = Some('"');
                    last_code_char_end = after;
                    only_ws_since_last_code_char = true;
                    i = after;
                } else if wgsl_line_comment {
                    only_ws_since_last_code_char = false;
                    i = end_byte;
                } else if wgsl_block_comment_depth > 0 {
                    only_ws_since_last_code_char = false;
                    if bytes[i] == b'/' && i + 1 < end_byte && bytes[i + 1] == b'*' {
                        state = LexState::RawString {
                            hashes,
                            wgsl_line_comment: false,
                            wgsl_block_comment_depth: wgsl_block_comment_depth + 1,
                        };
                        i += 2;
                    } else if bytes[i] == b'*' && i + 1 < end_byte && bytes[i + 1] == b'/' {
                        state = LexState::RawString {
                            hashes,
                            wgsl_line_comment: false,
                            wgsl_block_comment_depth: wgsl_block_comment_depth - 1,
                        };
                        i += 2;
                    } else {
                        i += 1;
                    }
                } else if bytes[i] == b'/' && i + 1 < end_byte && bytes[i + 1] == b'/' {
                    state = LexState::RawString {
                        hashes,
                        wgsl_line_comment: true,
                        wgsl_block_comment_depth: 0,
                    };
                    only_ws_since_last_code_char = false;
                    i = end_byte;
                } else if bytes[i] == b'/' && i + 1 < end_byte && bytes[i + 1] == b'*' {
                    state = LexState::RawString {
                        hashes,
                        wgsl_line_comment: false,
                        wgsl_block_comment_depth: 1,
                    };
                    only_ws_since_last_code_char = false;
                    i += 2;
                } else if bytes[i] == b' ' || bytes[i] == b'\t' || bytes[i] == b'\r' {
                    i += 1;
                } else {
                    let ch = slice[i..].chars().next().unwrap_or('\0');
                    let next = i + ch.len_utf8();
                    last_code_char = Some(ch);
                    last_code_char_end = next;
                    only_ws_since_last_code_char = true;
                    i = next;
                }
            }
        }
    }

    LinePrefixInfo {
        state,
        last_code_char,
        last_code_char_end,
        only_ws_since_last_code_char,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enter_at_marker(marked: &str) -> (String, usize) {
        let cursor = marked.find('|').expect("missing cursor marker |");
        let cursor_char = marked[..cursor].chars().count();
        let mut code = marked.replacen('|', "", 1);
        let op = compute_enter_indent(&code, cursor_char, cursor_char);
        apply_edit(&mut code, &op);
        (code, op.cursor)
    }

    fn format_with_cursor(code: &str, cursor_char: usize) -> String {
        let byte = char_to_byte(code, cursor_char);
        format!("{}|{}", &code[..byte], &code[byte..])
    }

    #[test]
    fn enter_keeps_current_line_leading_whitespace() {
        let (code, cur) = enter_at_marker("    let x = 1;|");
        assert_eq!(format_with_cursor(&code, cur), "    let x = 1;\n    |");

        let (code, cur) = enter_at_marker("        background(0);|");
        assert_eq!(
            format_with_cursor(&code, cur),
            "        background(0);\n        |"
        );

        // At column 0 of an indented line, inserting a blank line above must not double-indent.
        let (code, cur) = enter_at_marker("|    let x = 1;");
        assert_eq!(format_with_cursor(&code, cur), "\n|    let x = 1;");
    }

    #[test]
    fn enter_increases_indent_after_openers_and_trailing_comments() {
        let (code, cur) = enter_at_marker("fn draw() {|");
        assert_eq!(format_with_cursor(&code, cur), "fn draw() {\n    |");

        let (code, cur) = enter_at_marker("    if x > 0 {   |");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    if x > 0 {   \n        |"
        );

        let (code, cur) = enter_at_marker("    fn draw() { // render frame|");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    fn draw() { // render frame\n        |"
        );

        let (code, cur) = enter_at_marker("    fn draw() { /* block */  |");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    fn draw() { /* block */  \n        |"
        );

        let (code, cur) = enter_at_marker("    rect(|");
        assert_eq!(format_with_cursor(&code, cur), "    rect(\n        |");

        let (code, cur) = enter_at_marker("    let pts = [|");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    let pts = [\n        |"
        );

        // Comment ending in `{` does not increase indent.
        let (code, cur) = enter_at_marker("    // note: {|");
        assert_eq!(format_with_cursor(&code, cur), "    // note: {\n    |");

        // String containing `//` before `{` still recognizes `{`.
        let (code, cur) = enter_at_marker("    if s == \"//\" {|");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    if s == \"//\" {\n        |"
        );

        // Rust lifetime and char literals do not confuse scanning.
        let (code, cur) = enter_at_marker("    fn f<'a>(c: char) { // '\"'|");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    fn f<'a>(c: char) { // '\"'\n        |"
        );
    }

    #[test]
    fn enter_between_matching_braces_splits_to_indented_blank_line() {
        let (code, cur) = enter_at_marker("fn draw() {|}");
        assert_eq!(format_with_cursor(&code, cur), "fn draw() {\n    |\n}");

        let (code, cur) = enter_at_marker("    if true {|}");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    if true {\n        |\n    }"
        );

        let (code, cur) = enter_at_marker("    if true { | }");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    if true {\n        |\n    }"
        );

        let (code, cur) = enter_at_marker("    PixelShader::new(|);");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    PixelShader::new(\n        |\n    );"
        );

        let (code, cur) = enter_at_marker("    let a = [|];");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    let a = [\n        |\n    ];"
        );
    }

    #[test]
    fn closing_delimiters_dedent_when_first_non_blank_on_line() {
        for closer in ['}', ')', ']'] {
            let mut code = "fn draw() {\n    if true {\n        ".to_string();
            let cur = code.chars().count();
            let op = compute_closing_char_dedent(&code, cur, cur, closer)
                .expect("expected dedent op");
            apply_edit(&mut code, &op);
            assert_eq!(
                format_with_cursor(&code, op.cursor),
                format!("fn draw() {{\n    if true {{\n    {closer}|")
            );
        }

        // Dedent from 4 spaces goes to column 0.
        let mut code = "fn draw() {\n    ".to_string();
        let cur = code.chars().count();
        let op = compute_closing_char_dedent(&code, cur, cur, '}').unwrap();
        apply_edit(&mut code, &op);
        assert_eq!(format_with_cursor(&code, op.cursor), "fn draw() {\n}|");

        // Column 0 or non-blank prefix must not dedent.
        assert_eq!(compute_closing_char_dedent("", 0, 0, '}'), None);
        assert_eq!(
            compute_closing_char_dedent("    foo", 7, 7, '}'),
            None
        );

        // Tab-indented line dedents one tab.
        let mut code = "\t\t".to_string();
        let op = compute_closing_char_dedent(&code, 2, 2, '}').unwrap();
        apply_edit(&mut code, &op);
        assert_eq!(format_with_cursor(&code, op.cursor), "\t}|");
    }

    #[test]
    fn multiline_raw_string_wgsl_keeps_indent_and_applies_brace_rules() {
        // After `r#"` line keeps indentation.
        let (code, cur) = enter_at_marker(
            "        self.shader = PixelShader::new(\n            r#\"|",
        );
        assert_eq!(
            format_with_cursor(&code, cur),
            "        self.shader = PixelShader::new(\n            r#\"\n            |"
        );

        // WGSL fn ending with `{` adds one indent level.
        let (code, cur) = enter_at_marker(
            "        self.shader = PixelShader::new(\n            r#\"\n            fn shade(uv: vec2f, color: vec4f) -> vec4f {|",
        );
        assert_eq!(
            format_with_cursor(&code, cur),
            "        self.shader = PixelShader::new(\n            r#\"\n            fn shade(uv: vec2f, color: vec4f) -> vec4f {\n                |"
        );

        // WGSL line inside body keeps previous line's indentation.
        let (code, cur) = enter_at_marker(
            "        let s = PixelShader::new(r#\"\n            fn shade(uv: vec2f, color: vec4f) -> vec4f {\n                let c = color;|",
        );
        assert_eq!(
            format_with_cursor(&code, cur),
            "        let s = PixelShader::new(r#\"\n            fn shade(uv: vec2f, color: vec4f) -> vec4f {\n                let c = color;\n                |"
        );

        // WGSL `{|}` splits cleanly.
        let (code, cur) = enter_at_marker(
            "        let s = PixelShader::new(r#\"\n            fn shade(uv: vec2f, color: vec4f) -> vec4f {|}",
        );
        assert_eq!(
            format_with_cursor(&code, cur),
            "        let s = PixelShader::new(r#\"\n            fn shade(uv: vec2f, color: vec4f) -> vec4f {\n                |\n            }"
        );

        // WGSL comment ending in `{` does not add indent.
        let (code, cur) = enter_at_marker(
            "        let s = PixelShader::new(r#\"\n            // wgsl comment {|",
        );
        assert_eq!(
            format_with_cursor(&code, cur),
            "        let s = PixelShader::new(r#\"\n            // wgsl comment {\n            |"
        );

        // WGSL closing `}` dedents one level inside `r#"..."#`.
        let mut wgsl = "        let s = PixelShader::new(r#\"\n            fn shade(uv: vec2f, color: vec4f) -> vec4f {\n                ".to_string();
        let cur = wgsl.chars().count();
        let op = compute_closing_char_dedent(&wgsl, cur, cur, '}').expect("expected WGSL dedent");
        apply_edit(&mut wgsl, &op);
        assert_eq!(
            format_with_cursor(&wgsl, op.cursor),
            "        let s = PixelShader::new(r#\"\n            fn shade(uv: vec2f, color: vec4f) -> vec4f {\n            }|"
        );
    }

    #[test]
    fn unicode_characters_handle_char_indices_safely() {
        let (code, cur) = enter_at_marker("    // café — résumé\n    fn f() {|}");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    // café — résumé\n    fn f() {\n        |\n    }"
        );
    }

    #[test]
    fn normal_strings_and_block_comments_do_not_trigger_brace_rules() {
        // Unclosed normal string ending in `{` keeps indent without increasing.
        let (code, cur) = enter_at_marker("    let s = \"hello {|");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    let s = \"hello {\n    |"
        );

        // Inside normal string `{|}` must not split into three lines.
        let (code, cur) = enter_at_marker("    let s = \"{|}");
        assert_eq!(format_with_cursor(&code, cur), "    let s = \"{\n    |}");

        // Inside block comment `{` does not add indent and `}` does not dedent.
        let (code, cur) = enter_at_marker("    /*\n        note {|");
        assert_eq!(
            format_with_cursor(&code, cur),
            "    /*\n        note {\n        |"
        );
        let in_block = "    /*\n        ";
        assert_eq!(
            compute_closing_char_dedent(in_block, in_block.len(), in_block.len(), '}'),
            None
        );

        // Inside multi-line normal string, `}` does not dedent.
        let in_str = "    let s = \"\n        ";
        assert_eq!(
            compute_closing_char_dedent(in_str, in_str.len(), in_str.len(), '}'),
            None
        );
    }

    #[test]
    fn enter_with_selection_replaces_selected_text() {
        let mut code = "    fn draw() { foo }".to_string();
        // Select " foo " between `{` and `}`.
        let start = "    fn draw() {".len();
        let end = "    fn draw() { foo ".len();
        let op = compute_enter_indent(&code, start, end);
        apply_edit(&mut code, &op);
        assert_eq!(
            format_with_cursor(&code, op.cursor),
            "    fn draw() {\n        |\n    }"
        );
    }
}
