//! Local AI Coach core: BM25 reference retrieval, grounded prompt assembly,
//! OpenAI-compatible localhost streaming client (`ureq`), model discovery
//! (`GET /v1/models`), and CODE compile-gate verification.

use crate::coach_catalogue::{CoachRefDoc, COACH_API_CARD, COACH_REFERENCE_DOCS};
use crate::coach_models::{
    download_model_with_progress, CoachBuiltinModel, ModelDownloadError,
};
use crate::coach_sidecar::{start_sidecar, SidecarStartConfig, SidecarStartOutcome};
use crate::compiler::{compile_sketch, CompilerConfig};
use crate::diagnostics::CompilerDiagnostic;
use crate::settings::CoachEngine;
use crate::toolchain::Toolchain;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

/// Default local OpenAI-compatible endpoint (Ollama).
pub const DEFAULT_COACH_ENDPOINT: &str = "http://localhost:11434/v1";

/// Default suggested model name (any model served by the local endpoint works).
pub const DEFAULT_COACH_MODEL: &str = "qwen2.5-coder:1.5b";

/// Interaction modes in the Coach panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoachMode {
    /// Short beginner-friendly nudge + reference link; never gives the full fix.
    #[default]
    Hint,
    /// Beginner-friendly explanation of what the error/concept means and why.
    Explain,
    /// Minimal fix as a Rust code block, gated by the editor's own compiler before `[APPLY]`.
    Code,
}

impl CoachMode {
    pub const ALL: [CoachMode; 3] = [CoachMode::Hint, CoachMode::Explain, CoachMode::Code];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Hint => "HINT",
            Self::Explain => "EXPLAIN",
            Self::Code => "CODE",
        }
    }

    pub const fn system_instruction(self) -> &'static str {
        match self {
            Self::Hint => {
                "Mode: HINT. Give a concise, beginner-friendly nudge in 2-4 sentences pointing the learner toward the cause and the relevant Hipparchia function or concept. Include the exact reference page URL from the provided Hipparchia Reference snippets. Do NOT provide the full fixed sketch or complete solution code."
            }
            Self::Explain => {
                "Mode: EXPLAIN. Explain clearly in beginner-friendly terms what the compiler error or Hipparchia concept means and why it happens, grounded in the Hipparchia API card and reference snippets below. Mention the relevant Hipparchia reference link. Keep any illustration tiny and avoid advanced Rust idioms."
            }
            Self::Code => {
                "Mode: CODE. Provide a minimal, beginner-friendly fix using idiomatic Hipparchia APIs from the API card below. Put the complete corrected Rust sketch inside a single fenced ```rust ... ``` code block so the editor can verify that it compiles. Briefly state what changed."
            }
        }
    }
}

/// Inputs used to assemble a grounded Coach chat request.
#[derive(Debug, Clone)]
pub struct CoachPromptContext {
    pub mode: CoachMode,
    pub question: String,
    pub sketch_source: String,
    pub diagnostics: Vec<CompilerDiagnostic>,
    pub focused_diagnostic: Option<CompilerDiagnostic>,
}

/// Grounded OpenAI-format chat prompt plus the reference docs selected by BM25.
#[derive(Debug, Clone)]
pub struct AssembledPrompt {
    pub system_prompt: String,
    pub user_prompt: String,
    pub retrieved_docs: Vec<&'static CoachRefDoc>,
}

/// Outcome of running the editor's compiler on a CODE-mode suggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeVerifyResult {
    /// Candidate compiled cleanly and is safe to offer via `[APPLY]`.
    Verified { code: String },
    /// No extracted code block built cleanly; `[APPLY]` must stay hidden.
    NoBuildingFix { reason: String },
}

/// Resolves the active Coach engine from saved settings and whether a bundled
/// `llama-server` binary is available in this build.
///
/// Defaults to [`CoachEngine::BuiltIn`] when the bundled binary is present, and
/// always falls back to [`CoachEngine::External`] when it is absent (e.g. dev builds).
pub fn resolve_coach_engine(saved: Option<CoachEngine>, has_bundled_llama: bool) -> CoachEngine {
    if !has_bundled_llama {
        return CoachEngine::External;
    }
    saved.unwrap_or(CoachEngine::BuiltIn)
}

/// Events emitted from background Coach threads back to the UI thread.
#[derive(Debug)]
pub enum CoachEvent {
    ModelsLoaded {
        endpoint: String,
        result: Result<Vec<String>, String>,
    },
    DownloadProgress {
        download_id: u64,
        model_id: String,
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    DownloadFinished {
        download_id: u64,
        model_id: String,
        result: Result<PathBuf, ModelDownloadError>,
    },
    SidecarStarted {
        start_id: u64,
        model_id: String,
        result: Result<SidecarStartOutcome, String>,
    },
    Delta {
        request_id: u64,
        chunk: String,
    },
    VerifyingCode {
        request_id: u64,
    },
    Finished {
        request_id: u64,
        full_text: String,
        code_verify: Option<CodeVerifyResult>,
    },
    Failed {
        request_id: u64,
        error: String,
    },
    Cancelled {
        request_id: u64,
    },
}

/// Validates that `endpoint` points strictly to a localhost / loopback HTTP server.
///
/// Code must never leave the local machine; non-loopback hosts and non-`http://`
/// schemes are rejected before any socket is opened.
pub fn validate_local_endpoint(endpoint: &str) -> Result<String, String> {
    let trimmed = endpoint.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Local endpoint URL cannot be empty.".to_string());
    }
    let rest = trimmed.strip_prefix("http://").ok_or_else(|| {
        format!(
            "Only local http:// endpoints (localhost, 127.0.0.1, [::1]) are allowed; got '{trimmed}'."
        )
    })?;
    let authority = rest.split('/').next().unwrap_or("");
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed
            .split(']')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    } else {
        authority
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    };

    let is_loopback = host == "localhost"
        || host == "::1"
        || host == "127.0.0.1"
        || is_ipv4_loopback(&host);

    if !is_loopback {
        return Err(format!(
            "Refusing to send sketch code to non-local host '{host}'. Configure a localhost server (e.g. {DEFAULT_COACH_ENDPOINT})."
        ));
    }
    Ok(trimmed.to_string())
}

fn is_ipv4_loopback(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    let Ok(first) = parts[0].parse::<u8>() else {
        return false;
    };
    first == 127 && parts[1..].iter().all(|p| p.parse::<u8>().is_ok())
}

/// Beginner-friendly instructions shown when the configured local server is unreachable.
pub fn unreachable_server_message(endpoint: &str, detail: &str) -> String {
    format!(
        "No local model server reachable at {endpoint} ({detail}).\n\n\
         Start one locally, then click [RETRY]:\n\
         - Ollama:    ollama serve && ollama pull {DEFAULT_COACH_MODEL}\n\
         - LM Studio: Enable Local Server (port 1234), set endpoint http://localhost:1234/v1\n\
         - llama.cpp: llama-server -m <model.gguf> --port 8080, set endpoint http://localhost:8080/v1"
    )
}

/// Tokenizes text for BM25 indexing and querying (splits identifiers on punctuation,
/// `snake_case`, and `CamelCase` while retaining full compound tokens).
pub fn tokenize_bm25(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();

    let flush = |word: &mut String, out: &mut Vec<String>| {
        if word.is_empty() {
            return;
        }
        let lower = word.to_ascii_lowercase();
        if lower.len() >= 2 && !is_stopword(&lower) {
            out.push(lower.clone());
        }
        // Also add snake_case sub-parts (e.g. `rect_mode` -> `rect`, `mode`).
        if lower.contains('_') {
            for part in lower.split('_') {
                if part.len() >= 2 && !is_stopword(part) {
                    out.push(part.to_string());
                }
            }
        }
        // Also add CamelCase sub-parts (e.g. `PixelShader` -> `pixel`, `shader`).
        let camel_parts = split_camel_case(word);
        if camel_parts.len() > 1 {
            for part in camel_parts {
                let p = part.to_ascii_lowercase();
                if p.len() >= 2 && !is_stopword(&p) && p != lower {
                    out.push(p);
                }
            }
        }
        word.clear();
    };

    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            current.push(ch);
        } else {
            flush(&mut current, &mut tokens);
        }
    }
    flush(&mut current, &mut tokens);
    tokens
}

fn split_camel_case(word: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in word.chars() {
        if ch.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
            parts.push(std::mem::take(&mut cur));
        }
        prev_lower = ch.is_ascii_lowercase();
        cur.push(ch);
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

fn is_stopword(tok: &str) -> bool {
    matches!(
        tok,
        "the"
            | "and"
            | "for"
            | "with"
            | "that"
            | "this"
            | "from"
            | "into"
            | "your"
            | "have"
            | "are"
            | "not"
            | "but"
            | "you"
            | "can"
            | "use"
            | "how"
            | "why"
            | "what"
            | "does"
            | "when"
            | "found"
            | "expected"
            | "error"
            | "warning"
            | "help"
            | "note"
            | "line"
            | "src"
            | "rs"
    )
}

/// Retrieves the top `top_k` Hipparchia reference pages using Okapi BM25.
pub fn retrieve_reference_docs(query: &str, top_k: usize) -> Vec<&'static CoachRefDoc> {
    if top_k == 0 || COACH_REFERENCE_DOCS.is_empty() {
        return Vec::new();
    }

    // Expand query with light domain hints for common Rust/WGSL diagnostics.
    let mut expanded_query = query.to_string();
    let lower_q = query.to_ascii_lowercase();
    if lower_q.contains("e0601") || lower_q.contains("main` function not found") {
        expanded_query.push_str(" sketch entry point main");
    }
    if lower_q.contains("wgsl") || lower_q.contains("fn shade") || lower_q.contains("shader") {
        expanded_query.push_str(" pixel_shader draw_shader uniform");
    }

    let query_tokens = tokenize_bm25(&expanded_query);
    if query_tokens.is_empty() {
        return Vec::new();
    }

    // Build per-doc term frequencies (title/slug weighted 4x so exact symbol names win).
    let n_docs = COACH_REFERENCE_DOCS.len() as f64;
    let mut doc_tfs: Vec<HashMap<String, usize>> = Vec::with_capacity(COACH_REFERENCE_DOCS.len());
    let mut doc_lens: Vec<usize> = Vec::with_capacity(COACH_REFERENCE_DOCS.len());
    let mut df: HashMap<String, usize> = HashMap::new();

    for doc in COACH_REFERENCE_DOCS {
        let mut tf: HashMap<String, usize> = HashMap::new();
        let mut total_len = 0usize;

        let exact_title = doc.title.trim_end_matches('!').to_ascii_lowercase();
        let exact_slug = doc.slug.to_ascii_lowercase();
        if exact_title.len() >= 2 {
            *tf.entry(exact_title).or_insert(0) += 5;
            total_len += 5;
        }
        if exact_slug.len() >= 2 {
            *tf.entry(exact_slug).or_insert(0) += 5;
            total_len += 5;
        }
        for tok in tokenize_bm25(doc.title)
            .into_iter()
            .chain(tokenize_bm25(doc.slug))
        {
            *tf.entry(tok).or_insert(0) += 1;
            total_len += 1;
        }
        for tok in tokenize_bm25(doc.category)
            .into_iter()
            .chain(tokenize_bm25(doc.arguments))
        {
            *tf.entry(tok).or_insert(0) += 2;
            total_len += 2;
        }
        for tok in tokenize_bm25(doc.description)
            .into_iter()
            .chain(tokenize_bm25(doc.body))
        {
            *tf.entry(tok).or_insert(0) += 1;
            total_len += 1;
        }

        for term in tf.keys() {
            *df.entry(term.clone()).or_insert(0) += 1;
        }
        doc_tfs.push(tf);
        doc_lens.push(total_len.max(1));
    }

    let avg_dl = doc_lens.iter().sum::<usize>() as f64 / n_docs;
    let k1 = 1.5_f64;
    let b = 0.75_f64;

    let unique_query_set: HashSet<&str> = query_tokens.iter().map(String::as_str).collect();
    let mut scored: Vec<(f64, usize)> = Vec::with_capacity(COACH_REFERENCE_DOCS.len());

    for (idx, doc) in COACH_REFERENCE_DOCS.iter().enumerate() {
        let tf_map = &doc_tfs[idx];
        let dl = doc_lens[idx] as f64;
        let mut score = 0.0_f64;

        for term in &query_tokens {
            let Some(&tf_raw) = tf_map.get(term) else {
                continue;
            };
            let tf = tf_raw as f64;
            let n_qi = *df.get(term).unwrap_or(&0) as f64;
            let idf = ((n_docs - n_qi + 0.5) / (n_qi + 0.5) + 1.0).ln();
            let denom = tf + k1 * (1.0 - b + b * (dl / avg_dl));
            score += idf * (tf * (k1 + 1.0)) / denom;
        }

        // Exact symbol title or slug match boost (e.g. `rect` in error snippet -> `rect.md`).
        let title_clean = doc.title.trim_end_matches('!').to_ascii_lowercase();
        let slug_lower = doc.slug.to_ascii_lowercase();
        if unique_query_set.contains(title_clean.as_str())
            || unique_query_set.contains(slug_lower.as_str())
        {
            score += 6.0;
        }

        if score > 0.0 {
            scored.push((score, idx));
        }
    }

    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });

    scored
        .into_iter()
        .take(top_k)
        .map(|(_, idx)| &COACH_REFERENCE_DOCS[idx])
        .collect()
}

/// Assembles the grounded system + user prompt for a Coach turn.
///
/// Uses standard OpenAI chat roles (`system` / `user`) with zero model-specific
/// template tokens so the local server applies the active model's chat template.
pub fn assemble_prompt(ctx: &CoachPromptContext) -> AssembledPrompt {
    let mut retrieval_query = String::new();
    if !ctx.question.trim().is_empty() {
        retrieval_query.push_str(ctx.question.trim());
        retrieval_query.push('\n');
    }
    if let Some(diag) = &ctx.focused_diagnostic {
        append_diagnostic_query_text(diag, &ctx.sketch_source, &mut retrieval_query);
    }
    for diag in ctx.diagnostics.iter().take(4) {
        append_diagnostic_query_text(diag, &ctx.sketch_source, &mut retrieval_query);
    }
    if retrieval_query.trim().is_empty() {
        // Fallback: retrieve docs relevant to the sketch itself.
        retrieval_query.push_str(&ctx.sketch_source);
    }

    let retrieved_docs = retrieve_reference_docs(&retrieval_query, 3);

    let mut system_prompt = String::new();
    system_prompt.push_str(
        "You are the local Hipparchia Coach inside the Hipparchia creative-coding editor.\n",
    );
    system_prompt.push_str(ctx.mode.system_instruction());
    system_prompt.push_str(
        "\nOnly use real Hipparchia APIs from the API card below. Never invent Processing/p5.js functions (like createCanvas or background(r,g,b)) or GLSL syntax.\n\n",
    );
    system_prompt.push_str(COACH_API_CARD);

    if !retrieved_docs.is_empty() {
        system_prompt.push_str("\n\nRelevant Hipparchia Reference pages:\n");
        for doc in &retrieved_docs {
            system_prompt.push_str(&format!(
                "\n### {} [{}] ({})\n{}\n",
                doc.title, doc.category, doc.url, doc.description
            ));
            if !doc.arguments.is_empty() {
                system_prompt.push_str(&format!("Arguments: {}\n", doc.arguments));
            }
            if !doc.body.is_empty() {
                system_prompt.push_str(doc.body);
                system_prompt.push('\n');
            }
        }
    }

    let mut user_prompt = String::new();
    if let Some(diag) = &ctx.focused_diagnostic {
        user_prompt.push_str("Focused diagnostic:\n");
        user_prompt.push_str(&format_diagnostic_for_prompt(diag));
        user_prompt.push_str("\n\n");
    }

    if !ctx.diagnostics.is_empty() {
        user_prompt.push_str("Current compiler/shader diagnostics:\n");
        for diag in ctx.diagnostics.iter().take(8) {
            user_prompt.push_str("- ");
            user_prompt.push_str(&format_diagnostic_for_prompt(diag));
            user_prompt.push('\n');
        }
        user_prompt.push('\n');
    }

    user_prompt.push_str("Current sketch (with 1-based line numbers):\n```rust\n");
    for (idx, line) in ctx.sketch_source.lines().enumerate() {
        user_prompt.push_str(&format!("{:>3} | {line}\n", idx + 1));
    }
    user_prompt.push_str("```\n\n");

    let trimmed_q = ctx.question.trim();
    if trimmed_q.is_empty() {
        match ctx.mode {
            CoachMode::Hint => user_prompt.push_str(
                "Give me a short hint for the current error or sketch, plus the relevant reference link.",
            ),
            CoachMode::Explain => user_prompt
                .push_str("Explain the current error clearly and why it happens in Hipparchia."),
            CoachMode::Code => user_prompt.push_str(
                "Provide a minimal compiling fix for the current sketch in a single ```rust code block.",
            ),
        }
    } else {
        user_prompt.push_str("Question: ");
        user_prompt.push_str(trimmed_q);
    }

    AssembledPrompt {
        system_prompt,
        user_prompt,
        retrieved_docs,
    }
}

fn append_diagnostic_query_text(
    diag: &CompilerDiagnostic,
    sketch_source: &str,
    out: &mut String,
) {
    if let Some(code) = &diag.code {
        out.push_str(code);
        out.push(' ');
    }
    out.push_str(&diag.message);
    out.push(' ');
    if let Some(label) = &diag.label {
        out.push_str(label);
        out.push(' ');
    }
    if let Some(src_line) = sketch_source.lines().nth(diag.line_start.saturating_sub(1)) {
        out.push_str(src_line);
        out.push(' ');
    }
    out.push('\n');
}

fn format_diagnostic_for_prompt(diag: &CompilerDiagnostic) -> String {
    let mut s = format!(
        "[{}] line {}:{} {}",
        diag.severity.label().to_uppercase(),
        diag.line_start,
        diag.column_start,
        diag.display_headline()
    );
    if let Some(label) = &diag.label {
        if !label.is_empty() && label != &diag.message {
            s.push_str(" -- ");
            s.push_str(label);
        }
    }
    for note in diag.notes.iter().take(2) {
        s.push_str(" | ");
        s.push_str(note);
    }
    s
}

/// Extracts fenced code blocks from a Markdown response, prioritizing `rust`/`rs` blocks first.
pub fn extract_rust_code_blocks(markdown: &str) -> Vec<String> {
    let mut rust_blocks = Vec::new();
    let mut generic_blocks = Vec::new();
    let mut lines = markdown.lines().peekable();

    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if let Some(lang_raw) = trimmed.strip_prefix("```") {
            let lang = lang_raw
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let mut body = Vec::new();
            for inner in lines.by_ref() {
                if inner.trim().starts_with("```") {
                    break;
                }
                body.push(inner);
            }
            let code = body.join("\n").trim().to_string();
            if code.is_empty() {
                continue;
            }
            if lang == "rust" || lang == "rs" {
                rust_blocks.push(code);
            } else if lang.is_empty() {
                generic_blocks.push(code);
            }
        }
    }

    rust_blocks.extend(generic_blocks);
    rust_blocks
}

/// Strips optional ` 12 | ` line-number prefixes in case a small model echoes them back.
pub fn strip_line_number_prefixes(code: &str) -> String {
    let non_empty: Vec<&str> = code.lines().filter(|l| !l.trim().is_empty()).collect();
    if non_empty.is_empty() {
        return code.to_string();
    }
    let numbered_count = non_empty
        .iter()
        .filter(|l| split_line_number_prefix(l).is_some())
        .count();
    if numbered_count * 2 < non_empty.len() {
        return code.to_string();
    }
    code.lines()
        .map(|l| split_line_number_prefix(l).unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n")
}

fn split_line_number_prefix(line: &str) -> Option<&str> {
    let trimmed_start = line.trim_start();
    let pipe_idx = trimmed_start.find('|')?;
    let digits = trimmed_start[..pipe_idx].trim();
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let after = &trimmed_start[pipe_idx + 1..];
    Some(after.strip_prefix(' ').unwrap_or(after))
}

/// Runs the CODE compile gate over a model's response using `compiler`.
///
/// Only returns [`CodeVerifyResult::Verified`] if an extracted Rust code block
/// compiles cleanly via `compiler`.
pub fn verify_code_fix_with<F>(response_text: &str, mut compiler: F) -> CodeVerifyResult
where
    F: FnMut(&str) -> Result<(), String>,
{
    let blocks = extract_rust_code_blocks(response_text);
    if blocks.is_empty() {
        return CodeVerifyResult::NoBuildingFix {
            reason: "No Rust code block was found in the response.".to_string(),
        };
    }

    let mut last_err = String::new();
    for raw in blocks {
        let candidate = strip_line_number_prefixes(&raw);
        match compiler(&candidate) {
            Ok(()) => {
                let mut normalized = candidate;
                if !normalized.ends_with('\n') {
                    normalized.push('\n');
                }
                return CodeVerifyResult::Verified { code: normalized };
            }
            Err(err) => {
                last_err = err;
            }
        }
    }

    CodeVerifyResult::NoBuildingFix {
        reason: if last_err.is_empty() {
            "Suggested code did not compile.".to_string()
        } else {
            last_err
        },
    }
}

/// Compiles a candidate sketch string through the editor's real `compile_sketch` path.
pub fn compile_candidate_sketch(
    toolchain: &Toolchain,
    config: &CompilerConfig,
    candidate_source: &str,
) -> Result<(), String> {
    let verify_dir = config.cache_root.join("coach_verify");
    fs::create_dir_all(&verify_dir)
        .map_err(|e| format!("Failed to prepare verify directory: {e}"))?;
    let candidate_path = verify_dir.join("candidate.rs");
    fs::write(&candidate_path, candidate_source)
        .map_err(|e| format!("Failed to write candidate sketch: {e}"))?;

    match compile_sketch(toolchain, config, &candidate_path) {
        Ok(_) => Ok(()),
        Err(fail) => {
            let detail = fail
                .diagnostics
                .first()
                .map(|d| format!("line {}: {}", d.line_start, d.display_headline()))
                .unwrap_or(fail.summary);
            Err(detail)
        }
    }
}

#[derive(Debug, Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    data: Option<Vec<ModelItem>>,
}

#[derive(Debug, Deserialize)]
struct ModelItem {
    id: String,
}

#[derive(Debug, Serialize)]
struct ChatCompletionRequest<'a> {
    model: &'a str,
    stream: bool,
    temperature: f32,
    messages: [ChatMessage<'a>; 2],
}

#[derive(Debug, Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Debug, Deserialize)]
struct ChatStreamChunk {
    #[serde(default)]
    choices: Vec<ChatStreamChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatStreamChoice {
    delta: Option<ChatDelta>,
    message: Option<ChatDelta>,
}

#[derive(Debug, Deserialize)]
struct ChatDelta {
    content: Option<String>,
}

fn make_agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build()
        .into()
}

/// Queries `GET <endpoint>/models` on the configured localhost OpenAI-compatible server.
pub fn fetch_local_models(endpoint: &str) -> Result<Vec<String>, String> {
    let base = validate_local_endpoint(endpoint)?;
    let url = format!("{base}/models");
    let agent = make_agent(5);
    let mut resp = agent
        .get(&url)
        .call()
        .map_err(|e| unreachable_server_message(&base, &e.to_string()))?;

    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Failed to read /models response: {e}"))?;
    let parsed: ModelsResponse = serde_json::from_str(&body)
        .map_err(|e| format!("Unexpected /models JSON from {base}: {e}"))?;

    let mut ids: Vec<String> = parsed
        .data
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// Streams a chat completion from `POST <endpoint>/chat/completions`, invoking
/// `on_delta` for each token chunk and stopping promptly when `cancel_flag` is set.
pub fn stream_local_chat<F>(
    endpoint: &str,
    model: &str,
    prompt: &AssembledPrompt,
    cancel_flag: &AtomicBool,
    mut on_delta: F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let base = validate_local_endpoint(endpoint)?;
    let model = model.trim();
    if model.is_empty() {
        return Err("No model selected. Pick a model from your local server first.".to_string());
    }

    let url = format!("{base}/chat/completions");
    let payload = ChatCompletionRequest {
        model,
        stream: true,
        temperature: 0.2,
        messages: [
            ChatMessage {
                role: "system",
                content: &prompt.system_prompt,
            },
            ChatMessage {
                role: "user",
                content: &prompt.user_prompt,
            },
        ],
    };
    let payload_str =
        serde_json::to_string(&payload).map_err(|e| format!("Failed to encode request: {e}"))?;

    let agent = make_agent(120);
    let resp = agent
        .post(&url)
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream, application/json")
        .send(payload_str.as_str())
        .map_err(|e| match &e {
            ureq::Error::StatusCode(code) => {
                format!(
                    "Local model server at {base} returned HTTP {code} for model '{model}'. Check that the model is pulled/loaded."
                )
            }
            _ => unreachable_server_message(&base, &e.to_string()),
        })?;

    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut accumulated = String::new();
    let reader = BufReader::new(resp.into_body().into_reader());

    if content_type.contains("application/json") && !content_type.contains("event-stream") {
        let mut raw = String::new();
        for line in reader.lines() {
            if cancel_flag.load(Ordering::Relaxed) {
                return Ok(accumulated);
            }
            let l = line.map_err(|e| format!("Stream read error: {e}"))?;
            raw.push_str(&l);
            raw.push('\n');
        }
        if let Ok(parsed) = serde_json::from_str::<ChatStreamChunk>(&raw) {
            if let Some(text) = extract_choice_text(&parsed) {
                on_delta(&text);
                accumulated.push_str(&text);
            }
        }
        return Ok(accumulated);
    }

    for line_res in reader.lines() {
        if cancel_flag.load(Ordering::Relaxed) {
            return Ok(accumulated);
        }
        let line = line_res.map_err(|e| format!("Stream interrupted: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(':') {
            continue;
        }
        let data = if let Some(rest) = trimmed.strip_prefix("data:") {
            rest.trim()
        } else if trimmed.starts_with('{') {
            trimmed
        } else {
            continue;
        };
        if data == "[DONE]" {
            break;
        }
        if let Ok(parsed) = serde_json::from_str::<ChatStreamChunk>(data) {
            if let Some(text) = extract_choice_text(&parsed) {
                if !text.is_empty() {
                    on_delta(&text);
                    accumulated.push_str(&text);
                }
            }
        }
    }

    Ok(accumulated)
}

fn extract_choice_text(chunk: &ChatStreamChunk) -> Option<String> {
    let choice = chunk.choices.first()?;
    if let Some(delta) = &choice.delta {
        if let Some(content) = &delta.content {
            return Some(content.clone());
        }
    }
    if let Some(msg) = &choice.message {
        if let Some(content) = &msg.content {
            return Some(content.clone());
        }
    }
    None
}

/// Spawns a background thread to list models from `GET <endpoint>/models`.
pub fn spawn_fetch_models<F>(
    endpoint: String,
    tx: mpsc::Sender<CoachEvent>,
    on_event: F,
) where
    F: Fn() + Send + 'static,
{
    let _ = thread::Builder::new()
        .name("hipparchia-coach-models".into())
        .spawn(move || {
            let result = fetch_local_models(&endpoint);
            let _ = tx.send(CoachEvent::ModelsLoaded { endpoint, result });
            on_event();
        });
}

/// Spawns a background thread to download and SHA-256 verify a curated GGUF model.
pub fn spawn_model_download<F>(
    download_id: u64,
    models_dir: PathBuf,
    model: &'static CoachBuiltinModel,
    cancel_flag: Arc<AtomicBool>,
    tx: mpsc::Sender<CoachEvent>,
    on_event: F,
) where
    F: Fn() + Send + 'static,
{
    let model_id = model.id.to_string();
    let _ = thread::Builder::new()
        .name("hipparchia-coach-download".into())
        .spawn(move || {
            let result = download_model_with_progress(&models_dir, model, &cancel_flag, |p| {
                let _ = tx.send(CoachEvent::DownloadProgress {
                    download_id,
                    model_id: model_id.clone(),
                    downloaded_bytes: p.downloaded_bytes,
                    total_bytes: p.total_bytes,
                });
                on_event();
            });
            let _ = tx.send(CoachEvent::DownloadFinished {
                download_id,
                model_id,
                result,
            });
            on_event();
        });
}

/// Spawns a background thread to start the bundled `llama-server` and wait for `/health`.
pub fn spawn_start_sidecar<F>(
    start_id: u64,
    model_id: String,
    config: SidecarStartConfig,
    cancel_flag: Arc<AtomicBool>,
    tx: mpsc::Sender<CoachEvent>,
    on_event: F,
) where
    F: Fn() + Send + 'static,
{
    let _ = thread::Builder::new()
        .name("hipparchia-coach-sidecar".into())
        .spawn(move || {
            let result = start_sidecar(&config, &cancel_flag);
            let _ = tx.send(CoachEvent::SidecarStarted {
                start_id,
                model_id,
                result,
            });
            on_event();
        });
}

/// Spawns a background streaming Coach request (plus optional CODE compile gate).
#[allow(clippy::too_many_arguments)]
pub fn spawn_coach_request<F>(
    request_id: u64,
    endpoint: String,
    model: String,
    mode: CoachMode,
    prompt: AssembledPrompt,
    toolchain: Option<Toolchain>,
    compiler_config: CompilerConfig,
    cancel_flag: Arc<AtomicBool>,
    tx: mpsc::Sender<CoachEvent>,
    on_event: F,
) where
    F: Fn() + Send + 'static,
{
    let _ = thread::Builder::new()
        .name("hipparchia-coach-stream".into())
        .spawn(move || {
            let stream_res = stream_local_chat(&endpoint, &model, &prompt, &cancel_flag, |chunk| {
                let _ = tx.send(CoachEvent::Delta {
                    request_id,
                    chunk: chunk.to_string(),
                });
                on_event();
            });

            if cancel_flag.load(Ordering::Relaxed) {
                let _ = tx.send(CoachEvent::Cancelled { request_id });
                on_event();
                return;
            }

            match stream_res {
                Ok(full_text) => {
                    let code_verify = if mode == CoachMode::Code {
                        let _ = tx.send(CoachEvent::VerifyingCode { request_id });
                        on_event();
                        if cancel_flag.load(Ordering::Relaxed) {
                            let _ = tx.send(CoachEvent::Cancelled { request_id });
                            on_event();
                            return;
                        }
                        let verify = match toolchain.as_ref() {
                            Some(tc) => verify_code_fix_with(&full_text, |candidate| {
                                compile_candidate_sketch(tc, &compiler_config, candidate)
                            }),
                            None => CodeVerifyResult::NoBuildingFix {
                                reason: "Rust toolchain not ready; cannot verify suggested fix."
                                    .to_string(),
                            },
                        };
                        Some(verify)
                    } else {
                        None
                    };

                    if cancel_flag.load(Ordering::Relaxed) {
                        let _ = tx.send(CoachEvent::Cancelled { request_id });
                        on_event();
                        return;
                    }

                    let _ = tx.send(CoachEvent::Finished {
                        request_id,
                        full_text,
                        code_verify,
                    });
                    on_event();
                }
                Err(error) => {
                    let _ = tx.send(CoachEvent::Failed { request_id, error });
                    on_event();
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::DiagnosticSeverity;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn sample_rect_e0308() -> CompilerDiagnostic {
        CompilerDiagnostic {
            severity: DiagnosticSeverity::Error,
            code: Some("E0308".to_string()),
            message: "mismatched types".to_string(),
            label: Some("expected `f32`, found integer".to_string()),
            notes: vec!["help: use a float literal: `10.0`".to_string()],
            line_start: 6,
            line_end: 6,
            column_start: 14,
            column_end: 16,
            rendered: String::new(),
        }
    }

    #[test]
    fn prompt_assembly_includes_api_card_and_mode_instructions() {
        let sketch = "use hipparchia::prelude::*;\n\nfn draw() {\n    background(0);\n    fill(127);\n    rect(10, 20, 30, 40);\n}\n\nsketch!(fn draw);\n";
        let diag = sample_rect_e0308();

        for mode in CoachMode::ALL {
            let assembled = assemble_prompt(&CoachPromptContext {
                mode,
                question: String::new(),
                sketch_source: sketch.to_string(),
                diagnostics: vec![diag.clone()],
                focused_diagnostic: Some(diag.clone()),
            });

            assert!(
                assembled.system_prompt.contains("Hipparchia API Card"),
                "API card must be present in system prompt"
            );
            assert!(
                assembled.system_prompt.contains("fn rect(x: f32, y: f32, w: f32, h: f32)"),
                "API card must contain prelude signatures"
            );
            assert!(
                assembled.system_prompt.contains("u.resolution: vec2f"),
                "API card must contain WGSL uniforms"
            );
            assert!(
                assembled.system_prompt.contains(mode.system_instruction()),
                "mode instruction for {mode:?} must be present"
            );
            // Never hard-code Qwen-specific chat template tokens.
            assert!(!assembled.system_prompt.contains("<|im_start|>"));
            assert!(!assembled.user_prompt.contains("<|im_start|>"));

            assert!(assembled.user_prompt.contains("E0308"));
            assert!(assembled.user_prompt.contains("rect(10, 20, 30, 40);"));
        }

        let hint = assemble_prompt(&CoachPromptContext {
            mode: CoachMode::Hint,
            question: String::new(),
            sketch_source: sketch.to_string(),
            diagnostics: vec![diag.clone()],
            focused_diagnostic: Some(diag),
        });
        assert!(
            hint.system_prompt.contains("Do NOT provide the full fixed sketch"),
            "HINT mode must forbid full answers"
        );
    }

    #[test]
    fn bm25_retrieval_picks_expected_reference_pages_for_known_errors() {
        // 1. E0308 on rect(10, 20, 30, 40)
        let rect_docs = retrieve_reference_docs(
            "E0308 mismatched types expected f32 found integer rect(10, 20, 30, 40);",
            3,
        );
        assert!(
            !rect_docs.is_empty() && rect_docs[0].slug == "rect",
            "expected rect.md first for E0308 on rect, got: {:?}",
            rect_docs.iter().map(|d| d.slug).collect::<Vec<_>>()
        );

        // 2. E0601 missing main -> sketch! reference page
        let sketch_docs =
            retrieve_reference_docs("E0601 `main` function not found in crate", 3);
        assert!(
            sketch_docs.iter().any(|d| d.slug == "sketch"),
            "expected sketch.md for E0601, got: {:?}",
            sketch_docs.iter().map(|d| d.slug).collect::<Vec<_>>()
        );

        // 3. WGSL PixelShader error
        let shader_docs = retrieve_reference_docs(
            "WGSL shader error in PixelShader fn shade u.time draw_shader",
            3,
        );
        assert!(
            shader_docs.iter().any(|d| d.slug == "pixel_shader"),
            "expected pixel_shader.md for WGSL error, got: {:?}",
            shader_docs.iter().map(|d| d.slug).collect::<Vec<_>>()
        );

        // 4. Dither enum error
        let dither_docs =
            retrieve_reference_docs("dither(DitherAlgorithm::Floyd, 3) invalid gray levels", 3);
        assert!(
            dither_docs.iter().any(|d| d.slug == "dither"),
            "expected dither.md, got: {:?}",
            dither_docs.iter().map(|d| d.slug).collect::<Vec<_>>()
        );
    }

    #[test]
    fn code_compile_gate_allows_apply_only_when_candidate_builds() {
        let good_reply = "Change the integer arguments to floats:\n```rust\nuse hipparchia::prelude::*;\nfn draw() {\n    rect(10.0, 20.0, 30.0, 40.0);\n}\nsketch!(fn draw);\n```\n";
        let ok = verify_code_fix_with(good_reply, |src| {
            if src.contains("rect(10.0, 20.0, 30.0, 40.0)") {
                Ok(())
            } else {
                Err("compile error".to_string())
            }
        });
        assert!(matches!(ok, CodeVerifyResult::Verified { .. }));

        let bad_reply = "Try this:\n```rust\nfn broken() { let x: u32 = \"no\"; }\n```\n";
        let fail = verify_code_fix_with(bad_reply, |_| {
            Err("line 1: [E0308] mismatched types".to_string())
        });
        assert!(matches!(fail, CodeVerifyResult::NoBuildingFix { .. }));

        let no_code_reply = "You should pass floats to rect.";
        let none = verify_code_fix_with(no_code_reply, |_| Ok(()));
        assert!(matches!(none, CodeVerifyResult::NoBuildingFix { .. }));
    }

    #[test]
    fn endpoint_validation_allows_only_localhost() {
        assert_eq!(
            validate_local_endpoint("http://localhost:11434/v1/"),
            Ok("http://localhost:11434/v1".to_string())
        );
        assert_eq!(
            validate_local_endpoint("http://127.0.0.1:8080/v1"),
            Ok("http://127.0.0.1:8080/v1".to_string())
        );
        assert_eq!(
            validate_local_endpoint("http://[::1]:1234/v1"),
            Ok("http://[::1]:1234/v1".to_string())
        );
        assert!(validate_local_endpoint("https://api.openai.com/v1").is_err());
        assert!(validate_local_endpoint("http://192.168.1.50:11434/v1").is_err());
        assert!(validate_local_endpoint("http://example.com/v1").is_err());
    }

    #[test]
    fn localhost_models_and_sse_streaming_work_against_fake_server() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");

        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("GET /v1/models") {
                    let body = r#"{"object":"list","data":[{"id":"llama3.2:1b"},{"id":"qwen2.5-coder:1.5b"}]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                } else if req.starts_with("POST /v1/chat/completions") {
                    let sse = concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"Use floats: \"}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"content\":\"`rect(10.0, 20.0, 30.0, 40.0)`.\"}}]}\n\n",
                        "data: [DONE]\n\n"
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        sse.len(),
                        sse
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let endpoint = format!("http://{addr}/v1");
        let models = fetch_local_models(&endpoint).expect("list models");
        assert_eq!(models, vec!["llama3.2:1b", "qwen2.5-coder:1.5b"]);

        let prompt = assemble_prompt(&CoachPromptContext {
            mode: CoachMode::Hint,
            question: "Why does rect fail?".to_string(),
            sketch_source: "rect(10, 20, 30, 40);".to_string(),
            diagnostics: vec![sample_rect_e0308()],
            focused_diagnostic: None,
        });
        let cancel = AtomicBool::new(false);
        let mut chunks = Vec::new();
        let full = stream_local_chat(&endpoint, "llama3.2:1b", &prompt, &cancel, |c| {
            chunks.push(c.to_string());
        })
        .expect("stream chat");

        assert_eq!(chunks.len(), 2);
        assert_eq!(full, "Use floats: `rect(10.0, 20.0, 30.0, 40.0)`.");
        server.join().expect("server thread");
    }

    #[test]
    fn strip_line_number_prefixes_cleans_echoed_numbers() {
        let echoed = "  1 | use hipparchia::prelude::*;\n  2 | fn draw() {}\n  3 | sketch!(fn draw);";
        assert_eq!(
            strip_line_number_prefixes(echoed),
            "use hipparchia::prelude::*;\nfn draw() {}\nsketch!(fn draw);"
        );
        let plain = "use hipparchia::prelude::*;\nfn draw() { let x = a | b; }";
        assert_eq!(strip_line_number_prefixes(plain), plain);
    }

    #[test]
    fn real_compiler_code_gate_accepts_building_fix_and_rejects_broken_fix() {
        use crate::toolchain::{ToolchainResolver, ToolchainStatus};

        let toolchain = match ToolchainResolver::default().resolve() {
            ToolchainStatus::Ready(tc) => tc,
            other => panic!("expected wasm32-unknown-unknown toolchain, got: {other:?}"),
        };
        let temp = tempfile::tempdir().expect("tempdir");
        let config = CompilerConfig {
            cache_root: temp.path().join("cache"),
            ..CompilerConfig::default()
        };

        let good_response = "Fixed float arguments:\n```rust\nuse hipparchia::prelude::*;\n\nfn draw() {\n    background(0);\n    fill(127);\n    rect(10.0, 20.0, 30.0, 40.0);\n}\n\nsketch!(fn draw);\n```\n";
        let verified = verify_code_fix_with(good_response, |candidate| {
            compile_candidate_sketch(&toolchain, &config, candidate)
        });
        assert!(
            matches!(verified, CodeVerifyResult::Verified { .. }),
            "expected valid sketch fix to pass real compile gate, got: {verified:?}"
        );

        let broken_response = "Broken fix:\n```rust\nuse hipparchia::prelude::*;\n\nfn draw() {\n    rect(10, 20, 30, 40);\n}\n\nsketch!(fn draw);\n```\n";
        let rejected = verify_code_fix_with(broken_response, |candidate| {
            compile_candidate_sketch(&toolchain, &config, candidate)
        });
        assert!(
            matches!(rejected, CodeVerifyResult::NoBuildingFix { .. }),
            "expected broken fix to be rejected by real compile gate, got: {rejected:?}"
        );
    }

    #[test]
    fn models_response_handles_null_data_array_from_empty_ollama() {
        let parsed: ModelsResponse =
            serde_json::from_str(r#"{"object":"list","data":null}"#).expect("parse null data");
        assert!(parsed.data.unwrap_or_default().is_empty());
    }

    #[test]
    fn resolve_coach_engine_defaults_to_builtin_only_when_bundled_binary_exists() {
        assert_eq!(resolve_coach_engine(None, true), CoachEngine::BuiltIn);
        assert_eq!(
            resolve_coach_engine(Some(CoachEngine::BuiltIn), true),
            CoachEngine::BuiltIn
        );
        assert_eq!(
            resolve_coach_engine(Some(CoachEngine::External), true),
            CoachEngine::External
        );
        // Without a bundled llama-server, always fall back to External.
        assert_eq!(resolve_coach_engine(None, false), CoachEngine::External);
        assert_eq!(
            resolve_coach_engine(Some(CoachEngine::BuiltIn), false),
            CoachEngine::External
        );
        assert_eq!(
            resolve_coach_engine(Some(CoachEngine::External), false),
            CoachEngine::External
        );
    }
}
