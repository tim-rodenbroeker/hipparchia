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

/// Creates (if needed) and returns a writable default sketch path when the
/// editor is opened without a file argument.
pub fn ensure_default_sketch_file() -> io::Result<PathBuf> {
    let data_dir = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
    ensure_default_sketch_file_in(&data_dir)
}

/// Creates (if needed) and returns `<data_dir>/hipparchia-editor/sketches/untitled.rs`.
///
/// If `untitled.rs` already exists and is an unmodified starter from an earlier
/// release, backs it up next to `untitled.rs` and replaces it with
/// `DEFAULT_SKETCH_SOURCE`. User-edited files and the current starter are left
/// untouched.
pub fn ensure_default_sketch_file_in(data_dir: &Path) -> io::Result<PathBuf> {
    let base = data_dir.join("hipparchia-editor").join("sketches");
    fs::create_dir_all(&base)?;
    let path = base.join("untitled.rs");
    if path.exists() {
        let existing = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::InvalidData => return Ok(path),
            Err(err) => return Err(err),
        };
        if is_legacy_starter(&existing) {
            let backup_path = backup_sketch(&base, existing.as_bytes())?;
            fs::write(&path, DEFAULT_SKETCH_SOURCE)?;
            eprintln!(
                "hipparchia-editor: replaced outdated starter sketch {} with current template (backup saved to {})",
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
    fn leaves_edited_sketch_untouched_without_backup() {
        let dir = tempdir().expect("tempdir");
        let sketches = sketches_dir(dir.path());
        fs::create_dir_all(&sketches).expect("create sketches dir");
        let untitled = sketches.join("untitled.rs");
        let edited = LEGACY_STARTER_SOURCES[0].replace("h.background(120);", "h.background(42);");
        fs::write(&untitled, &edited).expect("write edited sketch");

        let path = ensure_default_sketch_file_in(dir.path()).expect("ensure starter");

        assert_eq!(path, untitled);
        assert_eq!(
            fs::read_to_string(&untitled).expect("read edited sketch"),
            edited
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
