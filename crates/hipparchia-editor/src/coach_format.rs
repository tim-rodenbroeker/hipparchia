//! Coach chat formatting: thinking-model detection, `<think>...</think>` stripping,
//! safe Markdown subset AST parser, and user turn label formatting.
//!
//! Mirrors `web/editor/src/coach_format.ts`.

use crate::coach::CoachMode;
use crate::diagnostics::CompilerDiagnostic;

/// Returns `true` when `model_id` belongs to a thinking/reasoning-capable model family
/// (Gemma 4, Qwen3, Qwen3.5, Qwen4, SmolLM3, DeepSeek-R1, QwQ, MiniCPM5) where thinking
/// should be disabled via chat template kwargs / reasoning effort options.
pub fn is_thinking_capable_model(model_id: &str) -> bool {
    let lower = model_id.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower.contains("qwen3.5")
        || lower.contains("qwen3-")
        || lower.contains("qwen3:")
        || lower.contains("qwen4")
        || lower.contains("gemma-4")
        || lower.contains("gemma4")
        || lower.contains("gemma_4")
        || lower.contains("smollm3")
        || lower.contains("smollm-3")
        || lower.contains("deepseek-r1")
        || lower.contains("minicpm5")
    {
        return true;
    }
    contains_token(&lower, "qwen3") || contains_token(&lower, "qwq")
}

fn contains_token(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let before_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let after_ok = end == bytes.len()
            || !bytes[end].is_ascii_alphanumeric()
            || (bytes[end] == b'.' && end + 1 < bytes.len() && bytes[end + 1].is_ascii_digit());
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Output of splitting `<think>...</think>` blocks from model text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThinkingSplit {
    /// Visible answer text with all `<think>...</think>` blocks and stray tags removed.
    pub answer: String,
    /// Completed non-empty thought blocks joined by blank lines (empty if none).
    pub thoughts: String,
    /// `true` only while `streaming` is `true` and an opening `<think>` has not closed yet.
    pub is_thinking: bool,
}

const THINK_OPEN: &str = "<think>";
const THINK_CLOSE: &str = "</think>";

fn starts_with_ignore_ascii_case(s: &str, needle: &str) -> bool {
    s.len() >= needle.len() && s.as_bytes()[..needle.len()].eq_ignore_ascii_case(needle.as_bytes())
}

fn is_trailing_think_tag_prefix(tail: &str) -> bool {
    if tail.is_empty() || tail.len() >= THINK_CLOSE.len() {
        return false;
    }
    let lower = tail.to_ascii_lowercase();
    THINK_OPEN.starts_with(&lower) || THINK_CLOSE.starts_with(&lower)
}

/// Strips `<think>...</think>` blocks from model output.
///
/// - Complete blocks are removed from `answer`; non-empty inner text is collected in `thoughts`.
/// - Empty / whitespace-only `<think>\n\n</think>` blocks produce empty `thoughts`.
/// - Nested `<think>` blocks and stray `</think>` tags are handled cleanly.
/// - While `streaming` is `true`, an open `<think>` stays hidden (and `is_thinking` is `true`),
///   and trailing partial tag prefixes (`<`, `<t`, `<think`, `</thi`, ...) are held back so raw
///   tags never flicker.
/// - When `streaming` is `false` and a `<think>` was never closed, raw tags are still stripped
///   and any non-empty inner text is collected in `thoughts`.
pub fn split_thinking_output(raw: &str, streaming: bool) -> ThinkingSplit {
    if raw.is_empty() {
        return ThinkingSplit {
            answer: String::new(),
            thoughts: String::new(),
            is_thinking: false,
        };
    }

    let mut depth = 0usize;
    let mut answer_buf = String::with_capacity(raw.len());
    let mut cur_thought = String::new();
    let mut thought_chunks: Vec<String> = Vec::new();
    let mut stripped_leading_think = false;

    let mut i = 0usize;
    while i < raw.len() {
        let rest = &raw[i..];
        let Some(rel_lt) = rest.find('<') else {
            if depth == 0 {
                answer_buf.push_str(rest);
            } else {
                cur_thought.push_str(rest);
            }
            break;
        };

        if rel_lt > 0 {
            let seg = &rest[..rel_lt];
            if depth == 0 {
                answer_buf.push_str(seg);
            } else {
                cur_thought.push_str(seg);
            }
            i += rel_lt;
        }

        let at_lt = &raw[i..];
        if starts_with_ignore_ascii_case(at_lt, THINK_OPEN) {
            if depth == 0 && answer_buf.trim().is_empty() {
                stripped_leading_think = true;
            }
            depth += 1;
            i += THINK_OPEN.len();
            continue;
        }

        if starts_with_ignore_ascii_case(at_lt, THINK_CLOSE) {
            if depth > 0 {
                depth -= 1;
                if depth == 0 {
                    let trimmed = cur_thought.trim();
                    if !trimmed.is_empty() {
                        thought_chunks.push(trimmed.to_string());
                    }
                    cur_thought.clear();
                    if answer_buf.trim().is_empty() {
                        stripped_leading_think = true;
                    }
                }
            } else if answer_buf.trim().is_empty() {
                stripped_leading_think = true;
            }
            i += THINK_CLOSE.len();
            continue;
        }

        if streaming && is_trailing_think_tag_prefix(at_lt) {
            break;
        }

        if depth == 0 {
            answer_buf.push('<');
        } else {
            cur_thought.push('<');
        }
        i += 1;
    }

    let mut is_thinking = false;
    if depth > 0 {
        if streaming {
            is_thinking = true;
        } else {
            let trimmed = cur_thought.trim();
            if !trimmed.is_empty() {
                thought_chunks.push(trimmed.to_string());
            }
        }
    }

    let answer = if stripped_leading_think {
        answer_buf.trim_start().to_string()
    } else {
        answer_buf
    };

    ThinkingSplit {
        answer,
        thoughts: thought_chunks.join("\n\n"),
        is_thinking,
    }
}

// ---------------------------------------------------------------------------
// Safe Markdown subset AST parser (mirrors web/editor/src/coach_format.ts)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdInline {
    Text(String),
    Code(String),
    Bold(Vec<MdInline>),
    Italic(Vec<MdInline>),
    Link { label: String, url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderedListItem {
    pub num: usize,
    pub inlines: Vec<MdInline>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdBlock {
    Heading {
        level: usize,
        inlines: Vec<MdInline>,
    },
    CodeBlock {
        lang: String,
        code: String,
        closed: bool,
    },
    BulletList(Vec<Vec<MdInline>>),
    OrderedList(Vec<OrderedListItem>),
    Paragraph(Vec<MdInline>),
}

/// Validates that a link URL uses a safe `http://` or `https://` scheme.
pub fn is_safe_link_url(url: &str) -> bool {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && trimmed.len() > 8
        && !trimmed
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
}

fn is_word_byte(b: Option<u8>) -> bool {
    matches!(b, Some(c) if c.is_ascii_alphanumeric() || c == b'_')
}

fn find_matching_delim(
    text: &str,
    from: usize,
    delim: &str,
    require_boundary: bool,
) -> Option<usize> {
    let bytes = text.as_bytes();
    let dlen = delim.len();
    let dbyte = delim.as_bytes()[0];
    let mut idx = from;

    while idx < text.len() {
        let rel = text[idx..].find(delim)?;
        let found = idx + rel;
        if found > 0 && bytes[found - 1] == b'\\' {
            idx = found + dlen;
            continue;
        }
        if dlen == 1
            && ((found > 0 && bytes[found - 1] == dbyte)
                || (found + 1 < bytes.len() && bytes[found + 1] == dbyte))
        {
            idx = found + 1;
            continue;
        }
        if found > 0 && bytes[found - 1].is_ascii_whitespace() {
            idx = found + dlen;
            continue;
        }
        if require_boundary && is_word_byte(bytes.get(found + dlen).copied()) {
            idx = found + dlen;
            continue;
        }
        if found > from {
            return Some(found);
        }
        idx = found + dlen;
    }
    None
}

fn match_bare_url_end(text: &str, start: usize) -> usize {
    let mut end = start;
    for (rel, ch) in text[start..].char_indices() {
        if ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'' | '`') {
            break;
        }
        end = start + rel + ch.len_utf8();
    }
    while end > start {
        let slice = &text[start..end];
        let Some(last) = slice.chars().next_back() else {
            break;
        };
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
            end -= last.len_utf8();
        } else if last == ')' || last == ']' {
            let open = if last == ')' { '(' } else { '[' };
            let opens = slice.chars().filter(|&c| c == open).count();
            let closes = slice.chars().filter(|&c| c == last).count();
            if closes > opens {
                end -= last.len_utf8();
            } else {
                break;
            }
        } else {
            break;
        }
    }
    end
}

fn push_text(out: &mut Vec<MdInline>, s: &str) {
    if s.is_empty() {
        return;
    }
    if let Some(MdInline::Text(prev)) = out.last_mut() {
        prev.push_str(s);
    } else {
        out.push(MdInline::Text(s.to_string()));
    }
}

/// Parses inline Markdown spans (inline code, bold, italic, links, bare URLs).
pub fn parse_inline_markdown(text: &str) -> Vec<MdInline> {
    parse_inline_markdown_depth(text, 0)
}

fn parse_inline_markdown_depth(text: &str, depth: usize) -> Vec<MdInline> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];

        // Inline code: `...` or ``...``
        if b == b'`' {
            let mut ticks = 1usize;
            while i + ticks < len && bytes[i + ticks] == b'`' {
                ticks += 1;
            }
            let delim = &text[i..i + ticks];
            if let Some(rel) = text[i + ticks..].find(delim) {
                let close_idx = i + ticks + rel;
                if close_idx > i + ticks {
                    let mut inner = &text[i + ticks..close_idx];
                    if inner.len() >= 2
                        && inner.starts_with(' ')
                        && inner.ends_with(' ')
                        && !inner.trim().is_empty()
                    {
                        inner = &inner[1..inner.len() - 1];
                    }
                    out.push(MdInline::Code(inner.to_string()));
                    i = close_idx + ticks;
                    continue;
                }
            }
            push_text(&mut out, delim);
            i += ticks;
            continue;
        }

        // Markdown link: [label](url)
        if b == b'[' {
            if let Some(rel_cb) = text[i + 1..].find(']') {
                let close_bracket = i + 1 + rel_cb;
                if close_bracket + 1 < len && bytes[close_bracket + 1] == b'(' {
                    if let Some(rel_cp) = text[close_bracket + 2..].find(')') {
                        let close_paren = close_bracket + 2 + rel_cp;
                        let label = &text[i + 1..close_bracket];
                        let url = text[close_bracket + 2..close_paren].trim();
                        if !label.is_empty() && is_safe_link_url(url) {
                            out.push(MdInline::Link {
                                label: label.to_string(),
                                url: url.to_string(),
                            });
                            i = close_paren + 1;
                            continue;
                        }
                    }
                }
            }
        }

        // Bare http(s):// URL
        if matches!(b, b'h' | b'H')
            && (starts_with_ignore_ascii_case(&text[i..], "https://")
                || starts_with_ignore_ascii_case(&text[i..], "http://"))
            && (i == 0 || !is_word_byte(bytes.get(i - 1).copied()))
        {
            let end = match_bare_url_end(text, i);
            let url = &text[i..end];
            if is_safe_link_url(url) {
                out.push(MdInline::Link {
                    label: url.to_string(),
                    url: url.to_string(),
                });
                i = end;
                continue;
            }
        }

        // Bold: **...**
        if depth < 4 && b == b'*' && i + 1 < len && bytes[i + 1] == b'*' {
            if let Some(&after) = bytes.get(i + 2) {
                if !after.is_ascii_whitespace() && after != b'*' {
                    if let Some(close_idx) = find_matching_delim(text, i + 2, "**", false) {
                        let inner = &text[i + 2..close_idx];
                        out.push(MdInline::Bold(parse_inline_markdown_depth(inner, depth + 1)));
                        i = close_idx + 2;
                        continue;
                    }
                }
            }
        }

        // Italic: *...*
        if depth < 4 && b == b'*' && bytes.get(i + 1).copied() != Some(b'*') {
            if let Some(&after) = bytes.get(i + 1) {
                if !after.is_ascii_whitespace() {
                    if let Some(close_idx) = find_matching_delim(text, i + 1, "*", false) {
                        let inner = &text[i + 1..close_idx];
                        out.push(MdInline::Italic(parse_inline_markdown_depth(
                            inner,
                            depth + 1,
                        )));
                        i = close_idx + 1;
                        continue;
                    }
                }
            }
        }

        // Italic: _..._ ONLY at non-word boundaries (never splits snake_case identifiers)
        if depth < 4
            && b == b'_'
            && bytes.get(i + 1).copied() != Some(b'_')
            && (i == 0 || !is_word_byte(bytes.get(i - 1).copied()))
        {
            if let Some(&after) = bytes.get(i + 1) {
                if !after.is_ascii_whitespace() {
                    if let Some(close_idx) = find_matching_delim(text, i + 1, "_", true) {
                        let inner = &text[i + 1..close_idx];
                        out.push(MdInline::Italic(parse_inline_markdown_depth(
                            inner,
                            depth + 1,
                        )));
                        i = close_idx + 1;
                        continue;
                    }
                }
            }
        }

        let ch_len = text[i..].chars().next().map_or(1, char::len_utf8);
        push_text(&mut out, &text[i..i + ch_len]);
        i += ch_len;
    }

    out
}

fn parse_fence_open(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix("```")?;
    let lang = rest
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    Some(lang)
}

fn parse_heading_line(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let after = &trimmed[hashes..];
    if !after.starts_with(' ') && !after.starts_with('\t') {
        return None;
    }
    let content = after.trim().trim_end_matches('#').trim();
    if content.is_empty() {
        return None;
    }
    Some((hashes, content))
}

fn parse_bullet_line(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && matches!(bytes[0], b'-' | b'*' | b'+') && matches!(bytes[1], b' ' | b'\t')
    {
        let content = trimmed[2..].trim();
        if !content.is_empty() {
            return Some(content);
        }
    }
    None
}

fn parse_ordered_line(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let digits_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len == 0 {
        return None;
    }
    let after_digits = &trimmed[digits_len..];
    let rest = after_digits
        .strip_prefix(". ")
        .or_else(|| after_digits.strip_prefix(") "))
        .or_else(|| after_digits.strip_prefix(".\t"))
        .or_else(|| after_digits.strip_prefix(")\t"))?;
    let content = rest.trim();
    if content.is_empty() {
        return None;
    }
    let num = trimmed[..digits_len].parse::<usize>().ok()?;
    Some((num, content))
}

/// Parses a safe Markdown subset (headings, fenced code blocks, bullet & numbered lists,
/// paragraphs with inline bold/italic/code/links) for Coach responses.
pub fn parse_coach_markdown(markdown: &str) -> Vec<MdBlock> {
    let normalized = markdown.replace("\r\n", "\n");
    if normalized.trim().is_empty() {
        return Vec::new();
    }

    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut blocks = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i];

        if line.trim().is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block
        if let Some(lang) = parse_fence_open(line) {
            i += 1;
            let mut code_lines = Vec::new();
            let mut closed = false;
            while i < lines.len() {
                if lines[i].trim() == "```" {
                    closed = true;
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            blocks.push(MdBlock::CodeBlock {
                lang,
                code: code_lines.join("\n"),
                closed,
            });
            continue;
        }

        // Heading
        if let Some((level, content)) = parse_heading_line(line) {
            blocks.push(MdBlock::Heading {
                level,
                inlines: parse_inline_markdown(content),
            });
            i += 1;
            continue;
        }

        // Bullet list
        if parse_bullet_line(line).is_some() {
            let mut items = Vec::new();
            while i < lines.len() {
                let Some(content) = parse_bullet_line(lines[i]) else {
                    break;
                };
                items.push(parse_inline_markdown(content));
                i += 1;
            }
            blocks.push(MdBlock::BulletList(items));
            continue;
        }

        // Ordered list
        if parse_ordered_line(line).is_some() {
            let mut items = Vec::new();
            while i < lines.len() {
                let Some((num, content)) = parse_ordered_line(lines[i]) else {
                    break;
                };
                items.push(OrderedListItem {
                    num,
                    inlines: parse_inline_markdown(content),
                });
                i += 1;
            }
            blocks.push(MdBlock::OrderedList(items));
            continue;
        }

        // Paragraph
        let mut para_lines = Vec::new();
        while i < lines.len() {
            let cur = lines[i];
            if cur.trim().is_empty()
                || parse_fence_open(cur).is_some()
                || parse_heading_line(cur).is_some()
                || parse_bullet_line(cur).is_some()
                || parse_ordered_line(cur).is_some()
            {
                break;
            }
            para_lines.push(cur);
            i += 1;
        }
        if !para_lines.is_empty() {
            blocks.push(MdBlock::Paragraph(parse_inline_markdown(
                &para_lines.join("\n"),
            )));
        }
    }

    blocks
}

/// Formats the user prompt label shown in the Coach conversation thread.
pub fn format_user_turn_label(
    mode: CoachMode,
    question: &str,
    focused_diag: Option<&CompilerDiagnostic>,
) -> String {
    let tag = format!("[{}]", mode.label());
    let trimmed = question.trim();
    if !trimmed.is_empty() {
        return format!("{tag} {trimmed}");
    }
    if let Some(diag) = focused_diag {
        let headline = if let Some(code) = &diag.code {
            format!("{code}: {}", diag.message)
        } else {
            diag.message.clone()
        };
        return format!("{tag} line {}: {headline}", diag.line_start);
    }
    match mode {
        CoachMode::Hint => format!("{tag} Hint for current sketch"),
        CoachMode::Explain => format!("{tag} Explain current sketch"),
        CoachMode::Code => format!("{tag} Fix current sketch"),
        CoachMode::Ask => format!("{tag} Question about current sketch"),
    }
}

/// Formats the concise user turn text stored in conversation history for follow-up prompts.
pub fn format_history_user_text(
    mode: CoachMode,
    question: &str,
    focused_diag: Option<&CompilerDiagnostic>,
) -> String {
    let trimmed = question.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    format_user_turn_label(mode, "", focused_diag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_capable_model_detection_covers_qwen3_and_non_thinking_models() {
        assert!(is_thinking_capable_model("qwen3.5-2b"));
        assert!(is_thinking_capable_model("Qwen3.5-2B-q4f16_1-MLC"));
        assert!(is_thinking_capable_model("qwen3:4b"));
        assert!(is_thinking_capable_model("qwen4-35b-a3b"));
        assert!(is_thinking_capable_model("gemma-4-e2b"));
        assert!(is_thinking_capable_model("gemma4:e4b"));
        assert!(is_thinking_capable_model("gemma-4-E2B-it-q4f16_1-MLC"));
        assert!(is_thinking_capable_model("smollm3:3b"));
        assert!(is_thinking_capable_model("deepseek-r1:7b"));
        assert!(!is_thinking_capable_model("qwen2.5-coder-1.5b"));
        assert!(!is_thinking_capable_model("Qwen2.5-Coder-1.5B-Instruct-q4f16_1-MLC"));
        assert!(!is_thinking_capable_model("llama-3.2-1b"));
        assert!(!is_thinking_capable_model("ministral-3-3b"));
    }

    #[test]
    fn split_thinking_handles_empty_complete_partial_nested_and_unterminated() {
        // Empty think block (reproduces user-report.png)
        let empty = split_thinking_output("<think>\n\n</think>\n\nThe dithering works.", false);
        assert_eq!(empty.answer, "The dithering works.");
        assert_eq!(empty.thoughts, "");
        assert!(!empty.is_thinking);

        // Complete non-empty think block
        let complete = split_thinking_output(
            "<think>Check dither(Floyd, 3).</think>\n\nUse **Floyd-Steinberg**.",
            false,
        );
        assert_eq!(complete.answer, "Use **Floyd-Steinberg**.");
        assert_eq!(complete.thoughts, "Check dither(Floyd, 3).");
        assert!(!complete.is_thinking);

        // Partial open think while streaming -> hidden until closed
        let open_stream = split_thinking_output("<think>analyzing gradient...", true);
        assert_eq!(open_stream.answer, "");
        assert_eq!(open_stream.thoughts, "");
        assert!(open_stream.is_thinking);

        // Partial opening tag prefix while streaming -> held back, no flicker
        let partial_tag = split_thinking_output("Hello<thi", true);
        assert_eq!(partial_tag.answer, "Hello");
        assert!(!partial_tag.is_thinking);
        // Once finished, literal `<thi` flushes cleanly
        let partial_done = split_thinking_output("Hello<thi", false);
        assert_eq!(partial_done.answer, "Hello<thi");

        // Unterminated think after finish -> never leaks raw tag
        let unterm = split_thinking_output("<think>still reasoning when cut off", false);
        assert_eq!(unterm.answer, "");
        assert_eq!(unterm.thoughts, "still reasoning when cut off");
        assert!(!unterm.is_thinking);

        // Nested think tags & stray closing tag
        let nested = split_thinking_output(
            "<think>outer <think>inner</think> tail</think>\nDone.</think>",
            false,
        );
        assert_eq!(nested.answer, "Done.");
        assert_eq!(nested.thoughts, "outer inner tail");
        assert!(!nested.is_thinking);
    }

    #[test]
    fn parse_coach_markdown_renders_subset_and_preserves_snake_case() {
        let md = "\
## How it works

Uses **Floyd-Steinberg** and *error diffusion* with `dither(DitherAlgorithm::Floyd, 3)` and frame_count().

- First item with [dither docs](https://timrodenbroeker.github.io/hipparchia/reference/dither/)
- Second item with bare https://example.com/ref.

1. Step one
2. Step two

```rust
fn draw() {
    fill(127);
}
```";
        let blocks = parse_coach_markdown(md);
        assert_eq!(blocks.len(), 5);
        assert!(matches!(&blocks[0], MdBlock::Heading { level: 2, .. }));
        assert!(matches!(&blocks[1], MdBlock::Paragraph(_)));
        if let MdBlock::Paragraph(inlines) = &blocks[1] {
            assert!(inlines.iter().any(|n| matches!(n, MdInline::Bold(_))));
            assert!(inlines.iter().any(|n| matches!(n, MdInline::Italic(_))));
            assert!(inlines.iter().any(|n| matches!(n, MdInline::Code(c) if c == "dither(DitherAlgorithm::Floyd, 3)")));
            // snake_case `frame_count()` must stay plain text, never split into italic
            assert!(inlines.iter().any(|n| matches!(n, MdInline::Text(t) if t.contains("frame_count()"))));
        }
        assert!(matches!(&blocks[2], MdBlock::BulletList(items) if items.len() == 2));
        assert!(matches!(&blocks[3], MdBlock::OrderedList(items) if items.len() == 2));
        assert!(matches!(
            &blocks[4],
            MdBlock::CodeBlock {
                lang,
                closed: true,
                ..
            } if lang == "rust"
        ));

        // Unsafe URL schemes must NOT become links
        let unsafe_md = "Click [bad](javascript:alert(1))";
        let unsafe_blocks = parse_coach_markdown(unsafe_md);
        if let MdBlock::Paragraph(inlines) = &unsafe_blocks[0] {
            assert!(!inlines.iter().any(|n| matches!(n, MdInline::Link { .. })));
        }
    }

    #[test]
    fn format_user_turn_label_tags_typed_questions_as_ask() {
        assert_eq!(
            format_user_turn_label(
                CoachMode::Ask,
                "the canvas is white and the ball is bouncing correctly in black.",
                None
            ),
            "[ASK] the canvas is white and the ball is bouncing correctly in black."
        );
        assert_eq!(
            format_user_turn_label(CoachMode::Hint, "", None),
            "[HINT] Hint for current sketch"
        );
    }
}
