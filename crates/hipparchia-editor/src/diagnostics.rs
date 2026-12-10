use serde::Deserialize;

/// Severity level of a parsed rustc diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Note,
    Help,
}

impl DiagnosticSeverity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Note => "note",
            Self::Help => "help",
        }
    }
}

/// Structured compiler diagnostic mapped to a 1-based line/column range in the sketch source.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CompilerDiagnostic {
    pub severity: DiagnosticSeverity,
    pub code: Option<String>,
    pub message: String,
    pub label: Option<String>,
    pub notes: Vec<String>,
    /// 1-based starting line number.
    pub line_start: usize,
    /// 1-based ending line number.
    pub line_end: usize,
    /// 1-based starting column number (in Unicode scalar values / chars, as rustc emits).
    pub column_start: usize,
    /// 1-based ending column number (exclusive, as rustc emits).
    pub column_end: usize,
    /// Human-readable rendered diagnostic text from rustc.
    pub rendered: String,
}

impl CompilerDiagnostic {
    /// Short single-line summary suitable for tooltips and the diagnostics list.
    pub fn display_headline(&self) -> String {
        match &self.code {
            Some(code) => format!("[{code}] {}", self.message),
            None => self.message.clone(),
        }
    }

    /// Multi-line hover text combining headline, primary span label, and child help/notes.
    pub fn hover_text(&self) -> String {
        let mut out = format!("{}: {}", self.severity.label(), self.display_headline());
        if let Some(label) = &self.label {
            if !label.is_empty() && label != &self.message {
                out.push('\n');
                out.push_str(label);
            }
        }
        for note in &self.notes {
            if !note.is_empty() {
                out.push('\n');
                out.push_str(note);
            }
        }
        out
    }
}

/// Result of parsing cargo's `--message-format=json` stdout alongside stderr.
#[derive(Debug, Clone, Default)]
pub struct ParsedCargoDiagnostics {
    pub diagnostics: Vec<CompilerDiagnostic>,
    pub rendered_output: String,
}

#[derive(Debug, Deserialize)]
struct CargoJsonLine {
    reason: Option<String>,
    message: Option<RustcMessage>,
}

#[derive(Debug, Deserialize)]
struct RustcMessage {
    level: String,
    message: String,
    code: Option<RustcCode>,
    #[serde(default)]
    spans: Vec<RustcSpan>,
    #[serde(default)]
    children: Vec<RustcChild>,
    rendered: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RustcCode {
    code: String,
}

#[derive(Debug, Deserialize)]
struct RustcSpan {
    file_name: String,
    line_start: usize,
    line_end: usize,
    column_start: usize,
    column_end: usize,
    #[serde(default)]
    is_primary: bool,
    label: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RustcChild {
    level: String,
    message: String,
}

/// Parses newline-delimited JSON emitted by `cargo build --message-format=json`
/// together with cargo's stderr output.
///
/// Only spans targeting the user's sketch (`src/main.rs`) are extracted as
/// inline [`CompilerDiagnostic`] entries; rendered text from all compiler
/// messages and stderr is preserved in `rendered_output`.
pub fn parse_cargo_json_output(stdout: &[u8], stderr: &[u8]) -> ParsedCargoDiagnostics {
    let stdout_str = String::from_utf8_lossy(stdout);
    let stderr_str = String::from_utf8_lossy(stderr);

    let mut diagnostics = Vec::new();
    let mut rendered_chunks: Vec<String> = Vec::new();
    let mut non_json_lines: Vec<String> = Vec::new();

    for line in stdout_str.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(parsed) = serde_json::from_str::<CargoJsonLine>(trimmed) else {
            non_json_lines.push(line.to_string());
            continue;
        };
        if parsed.reason.as_deref() != Some("compiler-message") {
            continue;
        }
        let Some(msg) = parsed.message else {
            continue;
        };

        if let Some(rendered) = &msg.rendered {
            let trimmed_rendered = rendered.trim_end();
            if !trimmed_rendered.is_empty() {
                rendered_chunks.push(trimmed_rendered.to_string());
            }
        }

        let Some(severity) = parse_severity(&msg.level) else {
            continue;
        };
        if !matches!(
            severity,
            DiagnosticSeverity::Error | DiagnosticSeverity::Warning
        ) {
            continue;
        }

        // Prefer primary span in src/main.rs; fall back to any span in src/main.rs.
        let target_span = msg
            .spans
            .iter()
            .find(|s| s.is_primary && is_sketch_main_file(&s.file_name))
            .or_else(|| {
                msg.spans
                    .iter()
                    .find(|s| is_sketch_main_file(&s.file_name))
            });

        let Some(span) = target_span else {
            continue;
        };

        let notes: Vec<String> = msg
            .children
            .iter()
            .filter(|c| matches!(c.level.as_str(), "note" | "help"))
            .map(|c| format!("{}: {}", c.level, c.message))
            .collect();

        let diag = CompilerDiagnostic {
            severity,
            code: msg.code.map(|c| c.code),
            message: msg.message,
            label: span.label.clone(),
            notes,
            line_start: span.line_start.max(1),
            line_end: span.line_end.max(span.line_start.max(1)),
            column_start: span.column_start.max(1),
            column_end: span.column_end.max(span.column_start.max(1)),
            rendered: msg.rendered.unwrap_or_default(),
        };

        if !diagnostics.contains(&diag) {
            diagnostics.push(diag);
        }
    }

    diagnostics.sort_by_key(|d| (d.severity, d.line_start, d.column_start));

    let mut combined_parts: Vec<String> = Vec::new();
    if !rendered_chunks.is_empty() {
        combined_parts.push(rendered_chunks.join("\n\n"));
    }
    if !non_json_lines.is_empty() {
        combined_parts.push(non_json_lines.join("\n"));
    }
    let stderr_trimmed = stderr_str.trim();
    if !stderr_trimmed.is_empty() {
        combined_parts.push(stderr_trimmed.to_string());
    }

    ParsedCargoDiagnostics {
        diagnostics,
        rendered_output: combined_parts.join("\n\n"),
    }
}

fn parse_severity(level: &str) -> Option<DiagnosticSeverity> {
    match level {
        "error" | "error: internal compiler error" => Some(DiagnosticSeverity::Error),
        "warning" => Some(DiagnosticSeverity::Warning),
        "note" | "failure-note" => Some(DiagnosticSeverity::Note),
        "help" => Some(DiagnosticSeverity::Help),
        _ => None,
    }
}

fn is_sketch_main_file(file_name: &str) -> bool {
    let normalized = file_name.replace('\\', "/");
    normalized == "src/main.rs" || normalized.ends_with("/src/main.rs")
}

/// Returns `true` when `diagnostics` includes a missing-`main` compiler error (`E0601`).
pub fn has_missing_main_error(diagnostics: &[CompilerDiagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|d| d.severity == DiagnosticSeverity::Error && d.code.as_deref() == Some("E0601"))
}

/// Inspects Rust sketch source when compilation fails with `E0601` (missing `main`)
/// and returns the exact `sketch!(...);` line to append if unambiguous.
///
/// - Returns `Some("sketch!(Name);")` when the file has exactly one top-level
///   `impl Sketch for Name`.
/// - Returns `Some("sketch!(fn draw);")` when the file has no `impl Sketch`
///   and defines a free top-level `fn draw()`.
/// - Returns `None` otherwise (zero matches or ambiguous multiple `impl Sketch` blocks).
pub fn detect_missing_sketch_macro(source: &str) -> Option<String> {
    let tokens = tokenize_top_level(source);
    let sketch_types = find_top_level_sketch_impls(&tokens);
    if sketch_types.len() == 1 {
        return Some(format!("sketch!({});", sketch_types[0]));
    }
    if sketch_types.is_empty() && has_top_level_free_draw_fn(&tokens) {
        return Some("sketch!(fn draw);".to_string());
    }
    None
}

/// Appends `macro_line` (e.g. `sketch!(Rain);`) to the end of `source` with clean
/// blank-line separation.
pub fn append_sketch_macro(source: &str, macro_line: &str) -> String {
    if source.trim().is_empty() {
        format!("{macro_line}\n")
    } else if source.ends_with("\n\n") {
        format!("{source}{macro_line}\n")
    } else if source.ends_with('\n') {
        format!("{source}\n{macro_line}\n")
    } else {
        format!("{source}\n\n{macro_line}\n")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SimpleToken {
    Ident(String),
    ColonColon,
    LParen,
    RParen,
    LBrace,
    Other(char),
}

/// Tokenizes top-level (brace-depth 0) code, skipping comments, string/char
/// literals, and everything inside `{ ... }` bodies (recording only the opening `{`).
pub(crate) fn tokenize_top_level(source: &str) -> Vec<SimpleToken> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut brace_depth = 0usize;
    let mut tokens = Vec::new();

    while i < len {
        let b = bytes[i];
        // Line comment
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment (supports nesting)
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Raw string literal r"...", r#"..."#
        if b == b'r'
            && i + 1 < len
            && (bytes[i + 1] == b'"' || bytes[i + 1] == b'#')
        {
            let mut j = i + 1;
            let mut hashes = 0usize;
            while j < len && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < len && bytes[j] == b'"' {
                i = j + 1;
                while i < len {
                    if bytes[i] == b'"' {
                        let mut k = i + 1;
                        let mut matched = 0usize;
                        while matched < hashes && k < len && bytes[k] == b'#' {
                            matched += 1;
                            k += 1;
                        }
                        if matched == hashes {
                            i = k;
                            break;
                        }
                    }
                    i += 1;
                }
                continue;
            }
        }
        // Normal string literal
        if b == b'"' {
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(len);
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Char literal (distinguish from lifetime like `'a`)
        if b == b'\'' {
            if i + 2 < len && bytes[i + 1] == b'\\' {
                let mut j = i + 2;
                while j < len && bytes[j] != b'\'' && bytes[j] != b'\n' {
                    j += 1;
                }
                if j < len && bytes[j] == b'\'' {
                    i = j + 1;
                    continue;
                }
            } else if i + 2 < len && bytes[i + 2] == b'\'' {
                i += 3;
                continue;
            }
        }

        if b == b'{' {
            if brace_depth == 0 {
                tokens.push(SimpleToken::LBrace);
            }
            brace_depth += 1;
            i += 1;
            continue;
        }
        if b == b'}' {
            brace_depth = brace_depth.saturating_sub(1);
            i += 1;
            continue;
        }

        if brace_depth > 0 {
            i += 1;
            continue;
        }

        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        if b == b':' && i + 1 < len && bytes[i + 1] == b':' {
            tokens.push(SimpleToken::ColonColon);
            i += 2;
            continue;
        }
        if b == b'(' {
            tokens.push(SimpleToken::LParen);
            i += 1;
            continue;
        }
        if b == b')' {
            tokens.push(SimpleToken::RParen);
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            tokens.push(SimpleToken::Ident(source[start..i].to_string()));
            continue;
        }

        tokens.push(SimpleToken::Other(b as char));
        i += 1;
    }

    tokens
}

pub(crate) fn find_top_level_sketch_impls(tokens: &[SimpleToken]) -> Vec<String> {
    let mut found = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        if matches!(&tokens[i], SimpleToken::Ident(w) if w == "impl") {
            let mut j = i + 1;
            // Parse trait path: optional leading `::`, then `Ident (:: Ident)*`
            if matches!(tokens.get(j), Some(SimpleToken::ColonColon)) {
                j += 1;
            }
            let mut last_trait_seg: Option<&str> = None;
            while let Some(SimpleToken::Ident(seg)) = tokens.get(j) {
                last_trait_seg = Some(seg.as_str());
                j += 1;
                if matches!(tokens.get(j), Some(SimpleToken::ColonColon)) {
                    j += 1;
                } else {
                    break;
                }
            }
            if last_trait_seg == Some("Sketch")
                && matches!(tokens.get(j), Some(SimpleToken::Ident(w)) if w == "for")
            {
                j += 1;
                if let Some(SimpleToken::Ident(ty_name)) = tokens.get(j) {
                    found.push(ty_name.clone());
                }
            }
        }
        i += 1;
    }
    found
}

pub(crate) fn has_top_level_free_draw_fn(tokens: &[SimpleToken]) -> bool {
    for i in 0..tokens.len() {
        if matches!(&tokens[i], SimpleToken::Ident(w) if w == "fn")
            && matches!(tokens.get(i + 1), Some(SimpleToken::Ident(name)) if name == "draw")
            && matches!(tokens.get(i + 2), Some(SimpleToken::LParen))
            && matches!(tokens.get(i + 3), Some(SimpleToken::RParen))
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_errors_and_warnings_from_cargo_json() {
        let json_stdout = concat!(
            r#"{"reason":"compiler-message","package_id":"hipparchia_user_sketch 0.1.0","message":{"rendered":"warning: unused variable: `x`\n --> src/main.rs:5:9\n","children":[{"level":"note","message":"`#[warn(unused_variables)]` on by default"}],"code":{"code":"unused_variables","explanation":null},"level":"warning","message":"unused variable: `x`","spans":[{"file_name":"src/main.rs","line_start":5,"line_end":5,"column_start":9,"column_end":10,"is_primary":true,"label":null}]}}"#,
            "\n",
            r#"{"reason":"compiler-message","package_id":"hipparchia_user_sketch 0.1.0","message":{"rendered":"error[E0308]: mismatched types\n --> src\\main.rs:12:18\n","children":[{"level":"help","message":"try using a conversion method"}],"code":{"code":"E0308","explanation":null},"level":"error","message":"mismatched types","spans":[{"file_name":"src\\main.rs","line_start":12,"line_end":12,"column_start":18,"column_end":24,"is_primary":true,"label":"expected `u32`, found `&str`"}]}}"#,
            "\n",
            r#"{"reason":"compiler-message","package_id":"hipparchia_user_sketch 0.1.0","message":{"rendered":"error: could not compile `hipparchia_user_sketch`","children":[],"code":null,"level":"error","message":"aborting due to 1 previous error","spans":[]}}"#,
            "\n",
            r#"{"reason":"build-finished","success":false}"#,
            "\n"
        );

        let parsed = parse_cargo_json_output(json_stdout.as_bytes(), b"   Compiling sketch\n");
        assert_eq!(parsed.diagnostics.len(), 2);

        // Errors are sorted ahead of warnings
        let err = &parsed.diagnostics[0];
        assert_eq!(err.severity, DiagnosticSeverity::Error);
        assert_eq!(err.code.as_deref(), Some("E0308"));
        assert_eq!(err.message, "mismatched types");
        assert_eq!(err.label.as_deref(), Some("expected `u32`, found `&str`"));
        assert_eq!(err.line_start, 12);
        assert_eq!(err.column_start, 18);
        assert_eq!(err.column_end, 24);
        assert_eq!(err.notes, vec!["help: try using a conversion method"]);

        let warn = &parsed.diagnostics[1];
        assert_eq!(warn.severity, DiagnosticSeverity::Warning);
        assert_eq!(warn.line_start, 5);
        assert_eq!(warn.column_start, 9);

        assert!(parsed.rendered_output.contains("mismatched types"));
        assert!(parsed.rendered_output.contains("unused variable"));
    }

    #[test]
    fn ignores_diagnostics_from_other_crates() {
        let json_stdout = concat!(
            r#"{"reason":"compiler-message","package_id":"other 0.1.0","message":{"rendered":"warning: dep warning","children":[],"code":null,"level":"warning","message":"dep warning","spans":[{"file_name":"crates/other/src/lib.rs","line_start":1,"line_end":1,"column_start":1,"column_end":2,"is_primary":true,"label":null}]}}"#,
            "\n"
        );
        let parsed = parse_cargo_json_output(json_stdout.as_bytes(), b"");
        assert!(parsed.diagnostics.is_empty());
    }

    #[test]
    fn detects_single_sketch_impl_and_ignores_comments_and_ambiguity() {
        let single = r#"
use hipparchia::prelude::*;

#[derive(Default)]
struct Rain;

// impl Sketch for FakeInComment {}
impl Sketch for Rain {
    fn draw(&mut self) {
        background(0);
    }
}
"#;
        assert_eq!(
            detect_missing_sketch_macro(single),
            Some("sketch!(Rain);".to_string())
        );

        let qualified = r#"
#[derive(Default)]
struct Orbit;
impl hipparchia::Sketch for Orbit {
    fn draw(&mut self) {}
}
"#;
        assert_eq!(
            detect_missing_sketch_macro(qualified),
            Some("sketch!(Orbit);".to_string())
        );

        let ambiguous = r#"
struct A;
impl Sketch for A {}
struct B;
impl Sketch for B {}
"#;
        assert_eq!(detect_missing_sketch_macro(ambiguous), None);

        let none = "struct Helper { x: f32 }\n";
        assert_eq!(detect_missing_sketch_macro(none), None);

        let draw_only = r#"
use hipparchia::prelude::*;

fn draw() {
    background(0);
    circle(64.0, 64.0, 40.0);
}
"#;
        assert_eq!(
            detect_missing_sketch_macro(draw_only),
            Some("sketch!(fn draw);".to_string())
        );

        let draw_with_args = "fn draw(x: f32) {}\n";
        assert_eq!(detect_missing_sketch_macro(draw_with_args), None);

        let draw_in_comment = "// fn draw() {}\n";
        assert_eq!(detect_missing_sketch_macro(draw_in_comment), None);
    }

    #[test]
    fn append_sketch_macro_formats_trailing_newlines_cleanly() {
        assert_eq!(
            append_sketch_macro("impl Sketch for A {}", "sketch!(A);"),
            "impl Sketch for A {}\n\nsketch!(A);\n"
        );
        assert_eq!(
            append_sketch_macro("impl Sketch for A {}\n", "sketch!(A);"),
            "impl Sketch for A {}\n\nsketch!(A);\n"
        );
        assert_eq!(
            append_sketch_macro("impl Sketch for A {}\n\n", "sketch!(A);"),
            "impl Sketch for A {}\n\nsketch!(A);\n"
        );
    }
}
