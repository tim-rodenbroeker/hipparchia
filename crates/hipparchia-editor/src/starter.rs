use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Default starter sketch using the standard Hipparchia API.
pub const DEFAULT_SKETCH_SOURCE: &str = r#"use hipparchia::prelude::*;

#[derive(Default)]
struct MySketch;

impl Sketch for MySketch {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0);
    }

    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let t = (frame_count() as f32) * 0.08;
        let x = 64.0 + cos(t) * 34.0;
        let y = 64.0 + sin(t) * 34.0;
        circle(x, y, 24.0);
    }
}

sketch!(MySketch);
"#;

/// Unmodified `DEFAULT_SKETCH_SOURCE` values written by earlier released versions.
///
/// When `untitled.rs` still matches one of these (ignoring line-ending and trailing-whitespace
/// differences), it is backed up and replaced with `DEFAULT_SKETCH_SOURCE` so upgrades do not
/// open a stale template that no longer compiles against the current sketch API.
const LEGACY_STARTER_SOURCES: &[&str] = &[
    // v0.1.0 (pre-v0.1.1 Context-based Sketch API and fn main())
    r#"use hipparchia::prelude::*;

struct MySketch;

impl Sketch for MySketch {
    fn setup(&mut self, h: &mut Context) {
        h.size(128, 128);
        h.zoom(4.0);
    }

    fn draw(&mut self, h: &mut Context) {
        h.background(120);
        h.no_stroke();
        h.fill(0);
        let t = (h.frame_count as f32) * 0.08;
        let x = 64.0 + cos(t) * 34.0;
        let y = 64.0 + sin(t) * 34.0;
        h.circle(x, y, 24.0);
    }
}

fn main() {
    hipparchia::run(MySketch);
}
"#,
];

fn normalize_source(src: &str) -> String {
    let lf = src.replace("\r\n", "\n").replace('\r', "\n");
    lf.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_string()
}

fn is_legacy_starter(src: &str) -> bool {
    let normalized = normalize_source(src);
    LEGACY_STARTER_SOURCES
        .iter()
        .any(|legacy| normalize_source(legacy) == normalized)
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Ident(String),
    ColonColon,
    Colon,
    Comma,
    Amp,
    LParen,
    RParen,
    LBrace,
    RBrace,
    Lt,
    Gt,
    Semi,
    Other,
}

fn tokenize(source: &str) -> Vec<Token> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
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

        // Nested block comment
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

        // Raw string literal (`r"..."`, `r#"..."#`, `br"..."`, `br#"..."#`)
        let raw_prefix_len = if b == b'r' {
            Some(1usize)
        } else if b == b'b' && i + 1 < len && bytes[i + 1] == b'r' {
            Some(2usize)
        } else {
            None
        };
        if let Some(prefix_len) = raw_prefix_len {
            let mut j = i + prefix_len;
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

        // Char literal (avoid consuming lifetimes like `'a`)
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
            } else {
                let mut chars = source[i + 1..].chars();
                if let Some(ch) = chars.next() {
                    if ch != '\\' && ch != '\'' && ch != '\n' && chars.next() == Some('\'') {
                        i += 1 + ch.len_utf8() + 1;
                        continue;
                    }
                }
            }
        }

        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        if b == b':' && i + 1 < len && bytes[i + 1] == b':' {
            tokens.push(Token::ColonColon);
            i += 2;
            continue;
        }

        let single = match b {
            b':' => Some(Token::Colon),
            b',' => Some(Token::Comma),
            b'&' => Some(Token::Amp),
            b'(' => Some(Token::LParen),
            b')' => Some(Token::RParen),
            b'{' => Some(Token::LBrace),
            b'}' => Some(Token::RBrace),
            b'<' => Some(Token::Lt),
            b'>' => Some(Token::Gt),
            b';' => Some(Token::Semi),
            _ => None,
        };
        if let Some(tok) = single {
            tokens.push(tok);
            i += 1;
            continue;
        }

        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            tokens.push(Token::Ident(source[start..i].to_string()));
            continue;
        }

        tokens.push(Token::Other);
        i += 1;
    }

    tokens
}

fn parse_path(tokens: &[Token], mut idx: usize) -> Option<(&str, usize)> {
    if matches!(tokens.get(idx), Some(Token::ColonColon)) {
        idx += 1;
    }
    let mut last_seg: Option<&str> = None;
    while let Some(Token::Ident(seg)) = tokens.get(idx) {
        last_seg = Some(seg.as_str());
        idx += 1;
        if matches!(tokens.get(idx), Some(Token::ColonColon)) {
            idx += 1;
        } else {
            break;
        }
    }
    last_seg.map(|seg| (seg, idx))
}

fn skip_angle_brackets(tokens: &[Token], mut idx: usize) -> usize {
    if !matches!(tokens.get(idx), Some(Token::Lt)) {
        return idx;
    }
    let mut depth = 0usize;
    while idx < tokens.len() {
        match tokens[idx] {
            Token::Lt => depth += 1,
            Token::Gt => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return idx + 1;
                }
            }
            Token::LBrace | Token::Semi => return idx,
            _ => {}
        }
        idx += 1;
    }
    idx
}

fn find_impl_open_brace(tokens: &[Token], mut idx: usize) -> Option<usize> {
    while idx < tokens.len() {
        match tokens[idx] {
            Token::LBrace => return Some(idx),
            Token::Semi => return None,
            _ => idx += 1,
        }
    }
    None
}

/// Checks whether the parameter list starting immediately after `(` matches
/// the removed v0.1.0 `Sketch` method signature:
/// `&mut self, [mut] <ident>: &mut [path::]Context [,] )`.
fn params_take_mut_context(tokens: &[Token], mut idx: usize) -> bool {
    if !matches!(tokens.get(idx), Some(Token::Amp)) {
        return false;
    }
    idx += 1;
    if !matches!(tokens.get(idx), Some(Token::Ident(w)) if w == "mut") {
        return false;
    }
    idx += 1;
    if !matches!(tokens.get(idx), Some(Token::Ident(w)) if w == "self") {
        return false;
    }
    idx += 1;
    if !matches!(tokens.get(idx), Some(Token::Comma)) {
        return false;
    }
    idx += 1;

    if matches!(tokens.get(idx), Some(Token::Ident(w)) if w == "mut") {
        idx += 1;
    }
    if !matches!(tokens.get(idx), Some(Token::Ident(_))) {
        return false;
    }
    idx += 1;

    if !matches!(tokens.get(idx), Some(Token::Colon)) {
        return false;
    }
    idx += 1;
    if !matches!(tokens.get(idx), Some(Token::Amp)) {
        return false;
    }
    idx += 1;
    if !matches!(tokens.get(idx), Some(Token::Ident(w)) if w == "mut") {
        return false;
    }
    idx += 1;

    let Some((last_seg, mut after_ty)) = parse_path(tokens, idx) else {
        return false;
    };
    if last_seg != "Context" {
        return false;
    }

    if matches!(tokens.get(after_ty), Some(Token::Comma)) {
        after_ty += 1;
    }
    matches!(tokens.get(after_ty), Some(Token::RParen))
}

fn impl_block_uses_context_param(tokens: &[Token], open_brace: usize) -> (bool, usize) {
    let mut i = open_brace + 1;
    let mut depth = 1usize;

    while i < tokens.len() && depth > 0 {
        match &tokens[i] {
            Token::LBrace => {
                depth += 1;
                i += 1;
            }
            Token::RBrace => {
                depth -= 1;
                i += 1;
            }
            Token::Ident(w) if depth == 1 && w == "fn" => {
                if matches!(tokens.get(i + 1), Some(Token::Ident(name)) if name == "setup" || name == "draw")
                    && matches!(tokens.get(i + 2), Some(Token::LParen))
                    && params_take_mut_context(tokens, i + 3)
                {
                    return (true, i);
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    (false, i)
}

/// Returns `true` when `src` implements `Sketch` with a `setup` or `draw`
/// method taking `&mut Context`, which was removed after v0.1.0.
fn uses_removed_old_api(src: &str) -> bool {
    let tokens = tokenize(src);
    let mut i = 0usize;
    let mut brace_depth = 0usize;

    while i < tokens.len() {
        match &tokens[i] {
            Token::LBrace => {
                brace_depth += 1;
                i += 1;
            }
            Token::RBrace => {
                brace_depth = brace_depth.saturating_sub(1);
                i += 1;
            }
            Token::Ident(w) if brace_depth == 0 && w == "impl" => {
                let mut j = i + 1;
                if matches!(tokens.get(j), Some(Token::Lt)) {
                    j = skip_angle_brackets(&tokens, j);
                }
                if let Some((last_seg, after_trait)) = parse_path(&tokens, j) {
                    if last_seg == "Sketch"
                        && matches!(tokens.get(after_trait), Some(Token::Ident(f)) if f == "for")
                    {
                        if let Some(open_brace) = find_impl_open_brace(&tokens, after_trait + 1) {
                            let (found, after_impl) =
                                impl_block_uses_context_param(&tokens, open_brace);
                            if found {
                                return true;
                            }
                            i = after_impl;
                            continue;
                        }
                    }
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    false
}

fn should_replace_starter(src: &str) -> bool {
    is_legacy_starter(src) || uses_removed_old_api(src)
}

fn write_new_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    if let Err(err) = file.write_all(contents) {
        let _ = fs::remove_file(path);
        return Err(err);
    }
    Ok(())
}

fn backup_sketch(sketches_dir: &Path, contents: &[u8]) -> io::Result<PathBuf> {
    let default_backup = sketches_dir.join("untitled.rs.bak");
    match write_new_file(&default_backup, contents) {
        Ok(()) => return Ok(default_backup),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let ts_backup = sketches_dir.join(format!("untitled.rs.{ts}.bak"));
    match write_new_file(&ts_backup, contents) {
        Ok(()) => return Ok(ts_backup),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }

    let mut suffix = 1u64;
    loop {
        let candidate = sketches_dir.join(format!("untitled.rs.{ts}-{suffix}.bak"));
        match write_new_file(&candidate, contents) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                suffix += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

/// Returns `<data_dir>/hipparchia-editor/sketches`.
pub fn default_sketches_dir_in(data_dir: &Path) -> PathBuf {
    data_dir.join("hipparchia-editor").join("sketches")
}

/// Returns the default sketches directory in the user's local app data folder.
pub fn default_sketches_dir() -> PathBuf {
    let data_dir = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
    default_sketches_dir_in(&data_dir)
}

/// Returns `<data_dir>/hipparchia-editor/sketches/untitled.rs`.
pub fn default_sketch_path_in(data_dir: &Path) -> PathBuf {
    default_sketches_dir_in(data_dir).join("untitled.rs")
}

/// Returns the default starter sketch path (`.../hipparchia-editor/sketches/untitled.rs`).
pub fn default_sketch_path() -> PathBuf {
    default_sketches_dir().join("untitled.rs")
}

/// Creates (if needed) and returns a writable default sketch path when the
/// editor is opened without a file argument.
pub fn ensure_default_sketch_file() -> io::Result<PathBuf> {
    let data_dir = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
    ensure_default_sketch_file_in(&data_dir)
}

/// Creates (if needed) and returns `<data_dir>/hipparchia-editor/sketches/untitled.rs`.
///
/// If `untitled.rs` already exists and either matches an unmodified starter from
/// an earlier release or uses the removed pre-v0.1.1 `Sketch` trait signature
/// (`&mut Context` parameter in `setup`/`draw`), backs up the original bytes
/// next to `untitled.rs` and replaces it with `DEFAULT_SKETCH_SOURCE`.
/// Files written for the current API (edited or unmodified) are left untouched.
pub fn ensure_default_sketch_file_in(data_dir: &Path) -> io::Result<PathBuf> {
    let base = default_sketches_dir_in(data_dir);
    fs::create_dir_all(&base)?;
    let path = default_sketch_path_in(data_dir);
    if path.exists() {
        let existing = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::InvalidData => return Ok(path),
            Err(err) => return Err(err),
        };
        if should_replace_starter(&existing) {
            let backup_path = backup_sketch(&base, existing.as_bytes())?;
            fs::write(&path, DEFAULT_SKETCH_SOURCE)?;
            eprintln!(
                "hipparchia-editor: replaced outdated sketch {} with current template (backup saved to {})",
                path.display(),
                backup_path.display()
            );
        }
    } else {
        fs::write(&path, DEFAULT_SKETCH_SOURCE)?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn sketches_dir(data_dir: &Path) -> PathBuf {
        data_dir.join("hipparchia-editor").join("sketches")
    }

    fn backup_entries(dir: &Path) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = fs::read_dir(dir)
            .expect("read sketches dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("untitled.rs.") && n.ends_with(".bak"))
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn creates_default_sketch_when_missing() {
        let dir = tempdir().expect("tempdir");
        let path = ensure_default_sketch_file_in(dir.path()).expect("ensure starter");

        assert_eq!(path, sketches_dir(dir.path()).join("untitled.rs"));
        assert_eq!(
            fs::read_to_string(&path).expect("read starter"),
            DEFAULT_SKETCH_SOURCE
        );
        assert!(backup_entries(&sketches_dir(dir.path())).is_empty());
    }

    #[test]
    fn replaces_unmodified_legacy_starter_and_creates_backup() {
        let dir = tempdir().expect("tempdir");
        let sketches = sketches_dir(dir.path());
        fs::create_dir_all(&sketches).expect("create sketches dir");
        let untitled = sketches.join("untitled.rs");
        let legacy = LEGACY_STARTER_SOURCES[0];
        fs::write(&untitled, legacy).expect("write legacy starter");

        let path = ensure_default_sketch_file_in(dir.path()).expect("ensure starter");

        assert_eq!(path, untitled);
        assert_eq!(
            fs::read_to_string(&untitled).expect("read updated starter"),
            DEFAULT_SKETCH_SOURCE
        );
        let backup = sketches.join("untitled.rs.bak");
        assert!(backup.exists(), "expected untitled.rs.bak to be created");
        assert_eq!(fs::read_to_string(&backup).expect("read backup"), legacy);
    }

    #[test]
    fn replaces_legacy_starter_with_crlf_and_trailing_whitespace() {
        let dir = tempdir().expect("tempdir");
        let sketches = sketches_dir(dir.path());
        fs::create_dir_all(&sketches).expect("create sketches dir");
        let untitled = sketches.join("untitled.rs");
        let legacy_crlf = format!(
            "{}\r\n  \r\n",
            LEGACY_STARTER_SOURCES[0]
                .replace("h.zoom(4.0);", "h.zoom(4.0);   ")
                .replace('\n', "\r\n")
        );
        fs::write(&untitled, &legacy_crlf).expect("write legacy crlf starter");

        let path = ensure_default_sketch_file_in(dir.path()).expect("ensure starter");

        assert_eq!(path, untitled);
        assert_eq!(
            fs::read_to_string(&untitled).expect("read updated starter"),
            DEFAULT_SKETCH_SOURCE
        );
        let backup = sketches.join("untitled.rs.bak");
        assert_eq!(
            fs::read_to_string(&backup).expect("read backup"),
            legacy_crlf
        );
    }

    #[test]
    fn uses_timestamped_backup_when_default_backup_exists() {
        let dir = tempdir().expect("tempdir");
        let sketches = sketches_dir(dir.path());
        fs::create_dir_all(&sketches).expect("create sketches dir");
        let untitled = sketches.join("untitled.rs");
        let default_bak = sketches.join("untitled.rs.bak");
        let legacy = LEGACY_STARTER_SOURCES[0];
        fs::write(&default_bak, "earlier backup").expect("write existing bak");
        fs::write(&untitled, legacy).expect("write legacy starter");

        ensure_default_sketch_file_in(dir.path()).expect("first migration");

        assert_eq!(
            fs::read_to_string(&untitled).expect("read updated starter"),
            DEFAULT_SKETCH_SOURCE
        );
        assert_eq!(
            fs::read_to_string(&default_bak).expect("read preserved bak"),
            "earlier backup"
        );
        let backups = backup_entries(&sketches);
        assert_eq!(backups.len(), 2, "expected default and timestamped backups");
        let extra = backups
            .iter()
            .find(|p| **p != default_bak)
            .expect("timestamped backup");
        assert_eq!(
            fs::read_to_string(extra).expect("read extra backup"),
            legacy
        );

        // A second replacement in the same second should also create a distinct backup.
        fs::write(&untitled, legacy).expect("rewrite legacy starter");
        ensure_default_sketch_file_in(dir.path()).expect("second migration");
        let backups_after = backup_entries(&sketches);
        assert_eq!(
            backups_after.len(),
            3,
            "expected unique backup even within the same second"
        );
    }

    #[test]
    fn replaces_reported_old_api_fixture_with_fps_line() {
        const REPORTED_FIXTURE: &str = r#"use hipparchia::prelude::*;

struct MySketch;

impl Sketch for MySketch {
    fn setup(&mut self, h: &mut Context) {
        h.size(128, 128);
        h.zoom(4.0);
        h.fps(30);
    }

    fn draw(&mut self, h: &mut Context) {
        h.background(120);
        h.no_stroke();
        h.fill(0);
        let t = (h.frame_count as f32) * 0.08;
        let x = 64.0 + t.cos() * 34.0;
        let y = 64.0 + t.sin() * 34.0;
        h.circle(x, y, 24.0);
    }
}

fn main() {
    hipparchia::run(MySketch);
}
"#;
        assert!(!is_legacy_starter(REPORTED_FIXTURE));
        assert!(uses_removed_old_api(REPORTED_FIXTURE));

        let dir = tempdir().expect("tempdir");
        let sketches = sketches_dir(dir.path());
        fs::create_dir_all(&sketches).expect("create sketches dir");
        let untitled = sketches.join("untitled.rs");
        fs::write(&untitled, REPORTED_FIXTURE).expect("write reported fixture");

        let path = ensure_default_sketch_file_in(dir.path()).expect("ensure starter");

        assert_eq!(path, untitled);
        assert_eq!(
            fs::read_to_string(&untitled).expect("read updated starter"),
            DEFAULT_SKETCH_SOURCE
        );
        let backup = sketches.join("untitled.rs.bak");
        assert!(backup.exists(), "expected untitled.rs.bak to be created");
        assert_eq!(
            fs::read(&backup).expect("read backup bytes"),
            REPORTED_FIXTURE.as_bytes()
        );
    }

    #[test]
    fn replaces_edited_old_api_sketch_and_preserves_original_bytes_in_backup() {
        let edited_old_api = "use hipparchia::prelude::*;\r\n\r\n// my custom bouncing sketch\r\nstruct Bouncer {\r\n    x: f32,\r\n}\r\n\r\nimpl hipparchia::Sketch for Bouncer {\r\n    fn draw(&mut self, ctx: &mut hipparchia::Context,) {\r\n        self.x = (self.x + 1.0) % 128.0;\r\n        ctx.background(42);\r\n        ctx.circle(self.x, 64.0, 16.0);\r\n    }\r\n}\r\n\r\nfn main() {\r\n    hipparchia::run(Bouncer { x: 0.0 });\r\n}\r\n";

        let dir = tempdir().expect("tempdir");
        let sketches = sketches_dir(dir.path());
        fs::create_dir_all(&sketches).expect("create sketches dir");
        let untitled = sketches.join("untitled.rs");
        fs::write(&untitled, edited_old_api).expect("write edited old-api sketch");

        let path = ensure_default_sketch_file_in(dir.path()).expect("ensure starter");

        assert_eq!(path, untitled);
        assert_eq!(
            fs::read_to_string(&untitled).expect("read updated starter"),
            DEFAULT_SKETCH_SOURCE
        );
        let backup = sketches.join("untitled.rs.bak");
        assert!(backup.exists(), "expected untitled.rs.bak to be created");
        assert_eq!(
            fs::read(&backup).expect("read backup bytes"),
            edited_old_api.as_bytes()
        );
    }

    #[test]
    fn leaves_edited_current_api_sketch_untouched_without_backup() {
        let dir = tempdir().expect("tempdir");
        let sketches = sketches_dir(dir.path());
        fs::create_dir_all(&sketches).expect("create sketches dir");
        let untitled = sketches.join("untitled.rs");
        let edited = DEFAULT_SKETCH_SOURCE.replace("background(120);", "background(42);");
        fs::write(&untitled, &edited).expect("write edited current-api sketch");

        let path = ensure_default_sketch_file_in(dir.path()).expect("ensure starter");

        assert_eq!(path, untitled);
        assert_eq!(
            fs::read_to_string(&untitled).expect("read edited sketch"),
            edited
        );
        assert!(backup_entries(&sketches).is_empty());
    }

    #[test]
    fn leaves_current_api_sketch_with_comments_and_custom_context_untouched() {
        let current_with_noise = r#"use hipparchia::prelude::*;

// Old API note: impl Sketch for MySketch { fn setup(&mut self, h: &mut Context) {} }
struct Context;

struct MySketch;

impl MySketch {
    fn draw(&mut self, _ctx: &mut Context) {
        let _note = "fn setup(&mut self, h: &mut Context)";
    }
}

impl Sketch for MySketch {
    fn setup(&mut self) {
        size(128, 128);
    }

    fn draw(&mut self) {
        background(0);
    }
}

fn main() {
    hipparchia::run(MySketch);
}
"#;
        let dir = tempdir().expect("tempdir");
        let sketches = sketches_dir(dir.path());
        fs::create_dir_all(&sketches).expect("create sketches dir");
        let untitled = sketches.join("untitled.rs");
        fs::write(&untitled, current_with_noise).expect("write current-api sketch");

        let path = ensure_default_sketch_file_in(dir.path()).expect("ensure starter");

        assert_eq!(path, untitled);
        assert_eq!(
            fs::read_to_string(&untitled).expect("read sketch"),
            current_with_noise
        );
        assert!(backup_entries(&sketches).is_empty());
    }

    #[test]
    fn leaves_current_starter_untouched_without_backup() {
        let dir = tempdir().expect("tempdir");
        let sketches = sketches_dir(dir.path());
        fs::create_dir_all(&sketches).expect("create sketches dir");
        let untitled = sketches.join("untitled.rs");
        fs::write(&untitled, DEFAULT_SKETCH_SOURCE).expect("write current starter");

        let path = ensure_default_sketch_file_in(dir.path()).expect("ensure starter");

        assert_eq!(path, untitled);
        assert_eq!(
            fs::read_to_string(&untitled).expect("read current starter"),
            DEFAULT_SKETCH_SOURCE
        );
        assert!(backup_entries(&sketches).is_empty());
    }
}
