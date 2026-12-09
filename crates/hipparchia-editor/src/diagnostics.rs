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
}
