use crate::diagnostics::{parse_cargo_json_output, CompilerDiagnostic};
use crate::toolchain::{bundled_resource_dirs, Toolchain, ToolchainSource, WASM_TARGET};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const HIPPARCHIA_GIT_URL: &str = "https://github.com/timrodenbroeker/hipparchia.git";
pub const HIPPARCHIA_GIT_BRANCH: &str = "main";
/// Optional environment variable pointing to a local `hipparchia-sketch` crate directory.
pub const SKETCH_CRATE_DIR_ENV: &str = "HIPPARCHIA_SKETCH_CRATE_DIR";
const SKETCH_CRATE_PREFIX: &str = "hipparchia_sketch";

/// Source used for the `hipparchia-sketch` dependency in generated per-sketch
/// Cargo projects.
///
/// Defaults to the local workspace `crates/hipparchia-sketch` path when running
/// from the Hipparchia workspace (or when the build-time workspace still exists
/// on disk), falling back to the `timrodenbroeker/hipparchia` `main` git
/// repository otherwise. Packaged installers point this at bundled crate
/// sources via [`SketchCrateSource::LocalPath`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SketchCrateSource {
    LocalPath(PathBuf),
    Git { url: String, branch: String },
}

impl SketchCrateSource {
    /// Resolves `hipparchia-sketch` in priority order:
    /// 1. `HIPPARCHIA_SKETCH_CRATE_DIR` environment variable, if set
    /// 2. Bundled app resources (`<resource_root>/crates/hipparchia-sketch`)
    /// 3. Surrounding workspace `crates/hipparchia-sketch` (runtime `CARGO_MANIFEST_DIR`,
    ///    current directory, executable directory, then compile-time `CARGO_MANIFEST_DIR`
    ///    if that workspace still exists on disk)
    /// 4. Fallback to [`Self::git_default`]
    pub fn discover() -> Self {
        let env_dir = std::env::var_os(SKETCH_CRATE_DIR_ENV).map(PathBuf::from);
        let bundled_dirs = bundled_resource_dirs();
        let runtime_manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
        let current_dir = std::env::current_dir().ok();
        let current_exe = std::env::current_exe().ok();
        let compile_time_manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

        resolve_sketch_crate_source(
            env_dir.as_deref(),
            &bundled_dirs,
            runtime_manifest_dir.as_deref(),
            current_dir.as_deref(),
            current_exe.as_deref(),
            Some(compile_time_manifest_dir),
        )
    }

    /// Discovers a bundled `hipparchia-sketch` crate next to the running executable,
    /// if present.
    pub fn discover_bundled() -> Option<PathBuf> {
        discover_bundled_sketch_crate(&bundled_resource_dirs())
    }

    pub fn git_default() -> Self {
        Self::Git {
            url: HIPPARCHIA_GIT_URL.to_string(),
            branch: HIPPARCHIA_GIT_BRANCH.to_string(),
        }
    }
}

/// Configuration for generating per-sketch Cargo build projects and caching
/// build artifacts in a warm shared target directory.
#[derive(Debug, Clone)]
pub struct CompilerConfig {
    pub cache_root: PathBuf,
    pub sketch_source: SketchCrateSource,
}

impl Default for CompilerConfig {
    fn default() -> Self {
        let cache_root = dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("hipparchia-editor");
        Self {
            cache_root,
            sketch_source: SketchCrateSource::discover(),
        }
    }
}

impl CompilerConfig {
    /// Warm shared `CARGO_TARGET_DIR` reused across all sketches.
    pub fn shared_target_dir(&self) -> PathBuf {
        self.cache_root.join("target")
    }

    /// Deterministic per-sketch Cargo project directory.
    pub fn sketch_project_dir(&self, sketch_path: &Path) -> PathBuf {
        let hash = stable_path_hash(sketch_path);
        self.cache_root
            .join("projects")
            .join(format!("{hash:016x}"))
    }
}

/// Request queued for the background compiler worker.
#[derive(Debug, Clone)]
pub struct BuildRequest {
    pub request_id: u64,
    pub generation: u64,
    pub sketch_path: PathBuf,
    pub assets_dir: PathBuf,
}

/// Outcome events emitted by [`BuildWorker`] back to the UI thread.
#[derive(Debug, Clone)]
pub enum BuildEvent {
    Started {
        request_id: u64,
        generation: u64,
        sketch_path: PathBuf,
    },
    Succeeded {
        request_id: u64,
        generation: u64,
        sketch_path: PathBuf,
        assets_dir: PathBuf,
        wasm_bytes: Vec<u8>,
        output: String,
        diagnostics: Vec<CompilerDiagnostic>,
        duration: Duration,
    },
    Failed {
        request_id: u64,
        generation: u64,
        sketch_path: PathBuf,
        summary: String,
        output: String,
        diagnostics: Vec<CompilerDiagnostic>,
        duration: Duration,
    },
}

/// Successful compilation result.
#[derive(Debug, Clone)]
pub struct CompileSuccess {
    pub wasm_bytes: Vec<u8>,
    pub output: String,
    pub diagnostics: Vec<CompilerDiagnostic>,
}

/// Failed compilation result.
#[derive(Debug, Clone)]
pub struct CompileFailure {
    pub summary: String,
    pub output: String,
    pub diagnostics: Vec<CompilerDiagnostic>,
}

struct WorkerQueue {
    pending: Option<BuildRequest>,
    shutdown: bool,
}

/// Single-threaded background compiler with latest-wins request coalescing.
/// Running one cargo invocation at a time avoids lock contention on the shared
/// warm target directory while ensuring every save builds the newest sketch.
pub struct BuildWorker {
    queue: Arc<(Mutex<WorkerQueue>, Condvar)>,
    next_id: Mutex<u64>,
    handle: Option<JoinHandle<()>>,
}

impl BuildWorker {
    pub fn spawn<F>(
        toolchain: Toolchain,
        config: CompilerConfig,
        event_tx: mpsc::Sender<BuildEvent>,
        on_event: F,
    ) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        let queue = Arc::new((
            Mutex::new(WorkerQueue {
                pending: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));

        let queue_bg = Arc::clone(&queue);
        let on_event = Arc::new(on_event);

        let handle = thread::Builder::new()
            .name("hipparchia-compiler".into())
            .spawn(move || {
                worker_loop(toolchain, config, queue_bg, event_tx, on_event);
            })
            .expect("failed to spawn compiler worker thread");

        Self {
            queue,
            next_id: Mutex::new(1),
            handle: Some(handle),
        }
    }

    /// Enqueues a build of `sketch_path` tagged with `generation`. If another build
    /// is currently running, this request replaces any unstarted pending request so
    /// only the latest edit or loaded sketch is built next.
    pub fn trigger_build(&self, generation: u64, sketch_path: PathBuf, assets_dir: PathBuf) -> u64 {
        let mut id_guard = self.next_id.lock().unwrap();
        let request_id = *id_guard;
        *id_guard += 1;
        drop(id_guard);

        let (lock, cvar) = &*self.queue;
        let mut guard = lock.lock().unwrap();
        guard.pending = Some(BuildRequest {
            request_id,
            generation,
            sketch_path,
            assets_dir,
        });
        cvar.notify_one();
        request_id
    }

    /// Drops any unstarted queued build request (for example when switching sketches).
    pub fn cancel_pending(&self) {
        let (lock, _) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.pending = None;
        }
    }
}

impl Drop for BuildWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            guard.pending = None;
            cvar.notify_one();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn worker_loop(
    toolchain: Toolchain,
    config: CompilerConfig,
    queue: Arc<(Mutex<WorkerQueue>, Condvar)>,
    event_tx: mpsc::Sender<BuildEvent>,
    on_event: Arc<dyn Fn() + Send + Sync>,
) {
    let (lock, cvar) = &*queue;
    loop {
        let req = {
            let mut guard = lock.lock().unwrap();
            while guard.pending.is_none() && !guard.shutdown {
                guard = cvar.wait(guard).unwrap();
            }
            if guard.shutdown {
                break;
            }
            guard.pending.take().unwrap()
        };

        let _ = event_tx.send(BuildEvent::Started {
            request_id: req.request_id,
            generation: req.generation,
            sketch_path: req.sketch_path.clone(),
        });
        on_event();

        let started = Instant::now();
        let event = match compile_sketch(&toolchain, &config, &req.sketch_path) {
            Ok(ok) => BuildEvent::Succeeded {
                request_id: req.request_id,
                generation: req.generation,
                sketch_path: req.sketch_path,
                assets_dir: req.assets_dir,
                wasm_bytes: ok.wasm_bytes,
                output: ok.output,
                diagnostics: ok.diagnostics,
                duration: started.elapsed(),
            },
            Err(fail) => BuildEvent::Failed {
                request_id: req.request_id,
                generation: req.generation,
                sketch_path: req.sketch_path,
                summary: fail.summary,
                output: fail.output,
                diagnostics: fail.diagnostics,
                duration: started.elapsed(),
            },
        };

        let _ = event_tx.send(event);
        on_event();
    }
}

/// Compiles `sketch_path` to `wasm32-unknown-unknown` in a per-sketch Cargo
/// project sharing `config.shared_target_dir()`, returning the `.wasm` bytes,
/// rendered compiler output, and parsed JSON diagnostics.
pub fn compile_sketch(
    toolchain: &Toolchain,
    config: &CompilerConfig,
    sketch_path: &Path,
) -> Result<CompileSuccess, CompileFailure> {
    let source = fs::read_to_string(sketch_path).map_err(|e| CompileFailure {
        summary: format!("Failed to read sketch file: {e}"),
        output: format!("Could not read {}: {e}", sketch_path.display()),
        diagnostics: Vec::new(),
    })?;

    let project_dir = config.sketch_project_dir(sketch_path);
    let crate_name = sketch_crate_name(sketch_path);
    let target_dir = config.shared_target_dir();

    let project_changed =
        prepare_project(&project_dir, config, &crate_name, &source).map_err(|e| CompileFailure {
            summary: format!("Failed to prepare build project: {e}"),
            output: format!("Project setup error in {}: {e}", project_dir.display()),
            diagnostics: Vec::new(),
        })?;

    fs::create_dir_all(&target_dir).map_err(|e| CompileFailure {
        summary: format!("Failed to create target cache dir: {e}"),
        output: format!("Could not create {}: {e}", target_dir.display()),
        diagnostics: Vec::new(),
    })?;

    let wasm_path = expected_wasm_path(&target_dir, &crate_name);
    if project_changed {
        let _ = fs::remove_file(&wasm_path);
    }

    let mut cmd = toolchain.cargo_command();
    cmd.arg("build")
        .arg("--manifest-path")
        .arg(project_dir.join("Cargo.toml"))
        .arg("--target")
        .arg(WASM_TARGET)
        .arg("--message-format=json")
        .arg("--color")
        .arg("never")
        .env("CARGO_TARGET_DIR", &target_dir);

    // Local hipparchia-sketch has zero external dependencies; building offline
    // guarantees zero network traffic and fast cold builds without crates.io access.
    if matches!(config.sketch_source, SketchCrateSource::LocalPath(_)) {
        cmd.arg("--offline");
    }

    // Isolate CARGO_HOME for bundled toolchains so host ~/.cargo/config.toml
    // settings (custom linkers, wrappers, mirrors) cannot break packaged builds.
    if matches!(toolchain.source, ToolchainSource::Bundled(_)) {
        let cargo_home = config.cache_root.join("cargo-home");
        if fs::create_dir_all(&cargo_home).is_ok() {
            cmd.env("CARGO_HOME", cargo_home);
        }
    }

    let output = cmd.output().map_err(|e| CompileFailure {
        summary: format!("Failed to invoke cargo: {e}"),
        output: format!("Could not execute {}: {e}", toolchain.cargo.display()),
        diagnostics: Vec::new(),
    })?;

    let parsed = parse_cargo_json_output(&output.stdout, &output.stderr);
    if !output.status.success() {
        let error_count = parsed
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::diagnostics::DiagnosticSeverity::Error)
            .count();
        let summary = if error_count == 1 {
            "Build failed (1 error)".to_string()
        } else if error_count > 1 {
            format!("Build failed ({error_count} errors)")
        } else {
            format!("Build failed ({})", output.status)
        };
        return Err(CompileFailure {
            summary,
            output: parsed.rendered_output,
            diagnostics: parsed.diagnostics,
        });
    }

    let wasm_bytes = fs::read(&wasm_path).map_err(|e| CompileFailure {
        summary: format!("Compiled wasm artifact not found: {e}"),
        output: format!(
            "{}\n\nExpected wasm artifact at {}, but could not read it: {e}",
            parsed.rendered_output,
            wasm_path.display()
        ),
        diagnostics: parsed.diagnostics.clone(),
    })?;

    Ok(CompileSuccess {
        wasm_bytes,
        output: parsed.rendered_output,
        diagnostics: parsed.diagnostics,
    })
}

fn sketch_crate_name(sketch_path: &Path) -> String {
    let hash = stable_path_hash(sketch_path);
    format!("{SKETCH_CRATE_PREFIX}_{hash:016x}")
}

fn expected_wasm_path(target_dir: &Path, crate_name: &str) -> PathBuf {
    target_dir
        .join(WASM_TARGET)
        .join("debug")
        .join(format!("{crate_name}.wasm"))
}

fn prepare_project(
    project_dir: &Path,
    config: &CompilerConfig,
    crate_name: &str,
    source: &str,
) -> io::Result<bool> {
    let src_dir = project_dir.join("src");
    fs::create_dir_all(&src_dir)?;

    let cargo_toml = generate_cargo_toml(config, crate_name, source);
    let toml_changed = write_if_changed(&project_dir.join("Cargo.toml"), &cargo_toml)?;
    let src_changed = write_if_changed(&src_dir.join("main.rs"), source)?;
    Ok(toml_changed || src_changed)
}

fn resolve_sketch_crate_source(
    env_sketch_crate_dir: Option<&Path>,
    bundled_resource_dirs: &[PathBuf],
    runtime_manifest_dir: Option<&Path>,
    current_dir: Option<&Path>,
    current_exe: Option<&Path>,
    compile_time_manifest_dir: Option<&Path>,
) -> SketchCrateSource {
    if let Some(dir) = env_sketch_crate_dir {
        if is_hipparchia_sketch_crate(dir) {
            return SketchCrateSource::LocalPath(normalize_local_path(dir));
        }
    }
    if let Some(bundled) = discover_bundled_sketch_crate(bundled_resource_dirs) {
        return SketchCrateSource::LocalPath(bundled);
    }
    if let Some(local) = discover_workspace_sketch_crate_from_candidates(
        runtime_manifest_dir,
        current_dir,
        current_exe,
        compile_time_manifest_dir,
    ) {
        return SketchCrateSource::LocalPath(local);
    }
    SketchCrateSource::git_default()
}

fn discover_bundled_sketch_crate(resource_roots: &[PathBuf]) -> Option<PathBuf> {
    for root in resource_roots {
        for candidate in [
            root.join("crates").join("hipparchia-sketch"),
            root.join("hipparchia-sketch"),
        ] {
            if is_hipparchia_sketch_crate(&candidate) {
                return Some(normalize_local_path(&candidate));
            }
        }
    }
    None
}

fn discover_workspace_sketch_crate_from_candidates(
    runtime_manifest_dir: Option<&Path>,
    current_dir: Option<&Path>,
    current_exe: Option<&Path>,
    compile_time_manifest_dir: Option<&Path>,
) -> Option<PathBuf> {
    let runtime_candidates = [runtime_manifest_dir, current_dir, current_exe];
    for start in runtime_candidates.into_iter().flatten() {
        if let Some(found) = find_workspace_sketch_crate_from(start) {
            return Some(found);
        }
    }
    if let Some(manifest_dir) = compile_time_manifest_dir {
        if manifest_dir.exists() {
            if let Some(found) = find_workspace_sketch_crate_from(manifest_dir) {
                return Some(found);
            }
        }
    }
    None
}

fn find_workspace_sketch_crate_from(start: &Path) -> Option<PathBuf> {
    for ancestor in start.ancestors() {
        let candidate = ancestor.join("crates").join("hipparchia-sketch");
        if is_hipparchia_sketch_crate(&candidate) {
            return Some(normalize_local_path(&candidate));
        }
    }
    None
}

fn is_hipparchia_sketch_crate(dir: &Path) -> bool {
    let manifest = dir.join("Cargo.toml");
    let Ok(contents) = fs::read_to_string(&manifest) else {
        return false;
    };
    contents.contains(r#"name = "hipparchia-sketch""#)
}

fn normalize_local_path(path: &Path) -> PathBuf {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    });
    strip_windows_verbatim_prefix(resolved)
}

fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str() {
            if let Some(stripped) = s.strip_prefix(r"\\?\") {
                if !stripped.starts_with("UNC\\") {
                    return PathBuf::from(stripped);
                }
            }
        }
    }
    path
}

fn generate_cargo_toml(config: &CompilerConfig, crate_name: &str, source: &str) -> String {
    let source_fields = match &config.sketch_source {
        SketchCrateSource::LocalPath(path) => {
            format!("path = {}", toml_basic_string(&path.to_string_lossy()))
        }
        SketchCrateSource::Git { url, branch } => format!(
            "git = {}, branch = {}",
            toml_basic_string(url),
            toml_basic_string(branch),
        ),
    };

    let dep_line = if uses_hipparchia_sketch_ident(source) {
        format!("hipparchia-sketch = {{ {source_fields} }}")
    } else {
        format!(r#"hipparchia = {{ package = "hipparchia-sketch", {source_fields} }}"#)
    };

    format!(
        r#"[workspace]

[package]
name = "{crate_name}"
version = "0.1.0"
edition = "2021"

[dependencies]
{dep_line}
"#
    )
}

fn toml_basic_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn uses_hipparchia_sketch_ident(source: &str) -> bool {
    source.contains("hipparchia_sketch::") || source.contains("extern crate hipparchia_sketch")
}

fn write_if_changed(path: &Path, content: &str) -> io::Result<bool> {
    if let Ok(existing) = fs::read_to_string(path) {
        if existing == content {
            return Ok(false);
        }
    }
    fs::write(path, content)?;
    Ok(true)
}

fn stable_path_hash(path: &Path) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::SketchRunner;
    use crate::starter::DEFAULT_SKETCH_SOURCE;
    use crate::toolchain::{
        bundled_resource_dirs_from_exe, ToolchainResolver, ToolchainStatus,
    };

    #[test]
    fn stable_hash_is_deterministic() {
        let a = stable_path_hash(Path::new("/tmp/sketch_a.rs"));
        let b = stable_path_hash(Path::new("/tmp/sketch_a.rs"));
        let c = stable_path_hash(Path::new("/tmp/sketch_b.rs"));
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn generated_manifest_aliases_hipparchia_or_hipparchia_sketch_for_git_fallback() {
        let cfg = CompilerConfig {
            sketch_source: SketchCrateSource::git_default(),
            ..CompilerConfig::default()
        };
        assert_eq!(
            HIPPARCHIA_GIT_URL,
            "https://github.com/timrodenbroeker/hipparchia.git"
        );
        let default_toml = generate_cargo_toml(&cfg, "hipparchia_sketch_test", DEFAULT_SKETCH_SOURCE);
        assert!(default_toml.contains("hipparchia = { package = \"hipparchia-sketch\""));
        assert!(default_toml.contains(HIPPARCHIA_GIT_URL));
        assert!(default_toml.contains(HIPPARCHIA_GIT_BRANCH));

        let sketch_toml =
            generate_cargo_toml(&cfg, "hipparchia_sketch_test", "use hipparchia_sketch::prelude::*;");
        assert!(sketch_toml.contains("hipparchia-sketch = {"));
        assert!(!sketch_toml.contains("hipparchia = {"));
    }

    fn write_fake_sketch_crate(dir: &Path) {
        fs::create_dir_all(dir).expect("create fake hipparchia-sketch dir");
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"hipparchia-sketch\"\nversion = \"0.1.1\"\n",
        )
        .expect("write fake Cargo.toml");
    }

    #[test]
    fn sketch_source_resolution_follows_priority_order() {
        let temp = tempfile::tempdir().expect("tempdir");

        // 1. Explicit env override crate
        let env_crate = temp.path().join("env_override/hipparchia-sketch");
        write_fake_sketch_crate(&env_crate);

        // 2. Bundled crate next to executable (macOS .app layout)
        let bundled_exe = temp
            .path()
            .join("Hipparchia Editor.app/Contents/MacOS/hipparchia-editor");
        let bundled_crate = temp
            .path()
            .join("Hipparchia Editor.app/Contents/Resources/crates/hipparchia-sketch");
        write_fake_sketch_crate(&bundled_crate);
        let bundled_roots = bundled_resource_dirs_from_exe(&bundled_exe);

        // 3. Runtime CARGO_MANIFEST_DIR workspace
        let runtime_manifest = temp.path().join("runtime_ws/crates/hipparchia-editor");
        fs::create_dir_all(&runtime_manifest).expect("create runtime manifest dir");
        let runtime_crate = temp.path().join("runtime_ws/crates/hipparchia-sketch");
        write_fake_sketch_crate(&runtime_crate);

        // 4. Compile-time CARGO_MANIFEST_DIR workspace
        let compile_manifest = temp.path().join("compile_ws/crates/hipparchia-editor");
        fs::create_dir_all(&compile_manifest).expect("create compile manifest dir");
        let compile_crate = temp.path().join("compile_ws/crates/hipparchia-sketch");
        write_fake_sketch_crate(&compile_crate);

        // Outside directory / executable (no workspace, no bundled crate)
        let outside_dir = temp.path().join("outside");
        fs::create_dir_all(&outside_dir).expect("create outside dir");
        let outside_exe = outside_dir.join("hipparchia-editor");
        let invalid_env = temp.path().join("not_a_crate");
        fs::create_dir_all(&invalid_env).expect("create invalid env dir");

        // Priority 1: env var beats bundled, runtime manifest dir, and compile-time manifest dir
        let resolved = resolve_sketch_crate_source(
            Some(&env_crate),
            &bundled_roots,
            Some(&runtime_manifest),
            Some(&outside_dir),
            Some(&outside_exe),
            Some(&compile_manifest),
        );
        assert_eq!(
            resolved,
            SketchCrateSource::LocalPath(normalize_local_path(&env_crate))
        );

        // Priority 2: bundled crate beats runtime and compile-time workspaces (also when env is invalid)
        let resolved = resolve_sketch_crate_source(
            Some(&invalid_env),
            &bundled_roots,
            Some(&runtime_manifest),
            Some(&outside_dir),
            Some(&outside_exe),
            Some(&compile_manifest),
        );
        assert_eq!(
            resolved,
            SketchCrateSource::LocalPath(normalize_local_path(&bundled_crate))
        );

        // Priority 3: runtime CARGO_MANIFEST_DIR beats compile-time CARGO_MANIFEST_DIR
        let resolved = resolve_sketch_crate_source(
            None,
            &[],
            Some(&runtime_manifest),
            Some(&outside_dir),
            Some(&outside_exe),
            Some(&compile_manifest),
        );
        assert_eq!(
            resolved,
            SketchCrateSource::LocalPath(normalize_local_path(&runtime_crate))
        );

        // Priority 4: compile-time CARGO_MANIFEST_DIR used when runtime manifest dir is absent
        // and cwd/exe are outside any workspace (e.g. directly launched dev binary with shared target dir)
        let resolved = resolve_sketch_crate_source(
            None,
            &[],
            None,
            Some(&outside_dir),
            Some(&outside_exe),
            Some(&compile_manifest),
        );
        assert_eq!(
            resolved,
            SketchCrateSource::LocalPath(normalize_local_path(&compile_crate))
        );

        // Priority 5: Git fallback when compile-time workspace no longer exists
        fs::remove_dir_all(temp.path().join("compile_ws")).expect("remove compile_ws");
        let resolved = resolve_sketch_crate_source(
            None,
            &[],
            None,
            Some(&outside_dir),
            Some(&outside_exe),
            Some(&compile_manifest),
        );
        assert_eq!(resolved, SketchCrateSource::git_default());
    }

    #[test]
    fn generated_manifest_uses_local_path_and_escapes_backslashes() {
        let cfg = CompilerConfig {
            sketch_source: SketchCrateSource::LocalPath(PathBuf::from(
                r"C:\work\hipparchia\crates\hipparchia-sketch",
            )),
            ..CompilerConfig::default()
        };
        let toml = generate_cargo_toml(&cfg, "hipparchia_sketch_test", DEFAULT_SKETCH_SOURCE);
        assert!(toml.contains("[workspace]"));
        assert!(toml.contains(
            r#"hipparchia = { package = "hipparchia-sketch", path = "C:\\work\\hipparchia\\crates\\hipparchia-sketch" }"#
        ));
        assert!(!toml.contains("git ="));
    }

    #[test]
    fn default_config_discovers_workspace_sketch_crate() {
        let cfg = CompilerConfig::default();
        match cfg.sketch_source {
            SketchCrateSource::LocalPath(path) => {
                assert!(
                    path.join("Cargo.toml").is_file(),
                    "discovered path {} must contain Cargo.toml",
                    path.display()
                );
            }
            other => panic!(
                "expected local workspace hipparchia-sketch path when running in workspace, got {other:?}"
            ),
        }
    }

    #[test]
    fn discovery_returns_none_outside_workspace() {
        let temp = tempfile::tempdir().expect("tempdir");
        assert_eq!(find_workspace_sketch_crate_from(temp.path()), None);
    }

    #[test]
    fn discovers_bundled_sketch_crate_in_macos_and_portable_layouts() {
        let temp = tempfile::tempdir().expect("tempdir");

        // macOS .app bundle layout: Contents/MacOS/hipparchia-editor -> Contents/Resources/crates/hipparchia-sketch
        let mac_exe = temp
            .path()
            .join("Hipparchia Editor.app/Contents/MacOS/hipparchia-editor");
        let mac_crate = temp
            .path()
            .join("Hipparchia Editor.app/Contents/Resources/crates/hipparchia-sketch");
        fs::create_dir_all(&mac_crate).expect("create bundled sketch crate dir");
        fs::write(
            mac_crate.join("Cargo.toml"),
            "[package]\nname = \"hipparchia-sketch\"\nversion = \"0.1.0\"\n",
        )
        .expect("write Cargo.toml");

        let mac_roots = bundled_resource_dirs_from_exe(&mac_exe);
        let found_mac = discover_bundled_sketch_crate(&mac_roots).expect("mac bundled crate");
        assert_eq!(found_mac, normalize_local_path(&mac_crate));

        // Portable layout: <dir>/hipparchia-editor -> <dir>/crates/hipparchia-sketch
        let portable_exe = temp.path().join("portable/hipparchia-editor");
        let portable_crate = temp.path().join("portable/crates/hipparchia-sketch");
        fs::create_dir_all(&portable_crate).expect("create portable sketch crate dir");
        fs::write(
            portable_crate.join("Cargo.toml"),
            "[package]\nname = \"hipparchia-sketch\"\nversion = \"0.1.0\"\n",
        )
        .expect("write Cargo.toml");

        let portable_roots = bundled_resource_dirs_from_exe(&portable_exe);
        let found_portable =
            discover_bundled_sketch_crate(&portable_roots).expect("portable bundled crate");
        assert_eq!(found_portable, normalize_local_path(&portable_crate));
    }

    #[test]
    fn compiles_and_runs_real_sketch_live_reload_loop() {
        let toolchain = match ToolchainResolver::default().resolve() {
            ToolchainStatus::Ready(toolchain) => toolchain,
            other => panic!(
                "expected wasm32-unknown-unknown toolchain to be ready for real-render editor test, got: {other:?}"
            ),
        };

        let temp = tempfile::tempdir().expect("tempdir");
        let sketch_file = temp.path().join("demo.rs");
        fs::write(&sketch_file, DEFAULT_SKETCH_SOURCE).expect("write valid sketch");

        let config = CompilerConfig {
            cache_root: temp.path().join("cache"),
            ..CompilerConfig::default()
        };
        assert!(
            matches!(config.sketch_source, SketchCrateSource::LocalPath(_)),
            "workspace test should compile sketches against local crates/hipparchia-sketch, got {:?}",
            config.sketch_source
        );

        // 1. Build initial sketch and verify wasm executes inside hipparchia-host.
        let build1 =
            compile_sketch(&toolchain, &config, &sketch_file).expect("valid sketch should build");
        assert!(build1.wasm_bytes.starts_with(b"\0asm"), "output must be valid wasm");

        let mut runner1 = SketchRunner::new(&build1.wasm_bytes, temp.path())
            .expect("host should instantiate wasm");
        runner1.setup().expect("setup");
        runner1.step().expect("step");
        let frame1 = runner1.frame();
        assert_eq!(frame1.width, 128);
        assert_eq!(frame1.height, 128);
        assert_eq!(frame1.rgba.len(), (128 * 128 * 4) as usize);
        let pixels1 = frame1.rgba.to_vec();

        // 2. Edit sketch (change background gray value), recompile, and verify pixels change.
        let edited = DEFAULT_SKETCH_SOURCE.replace("background(120);", "background(20);");
        fs::write(&sketch_file, edited).expect("write edited sketch");
        let build2 =
            compile_sketch(&toolchain, &config, &sketch_file).expect("edited sketch should build");
        let mut runner2 = SketchRunner::new(&build2.wasm_bytes, temp.path())
            .expect("host should instantiate edited wasm");
        runner2.setup().expect("setup edited");
        runner2.step().expect("step edited");
        let pixels2 = runner2.frame().rgba.to_vec();
        assert_ne!(
            pixels1, pixels2,
            "edited sketch must render visibly different frame pixels"
        );

        // 3. Introduce a type error and verify structured JSON diagnostics are returned.
        fs::write(&sketch_file, "fn main() {\n    let x: u32 = \"oops\";\n}\n")
            .expect("write invalid sketch");
        let err = compile_sketch(&toolchain, &config, &sketch_file);
        assert!(err.is_err(), "broken sketch must fail build");
        let failure = err.unwrap_err();
        assert!(
            failure.output.contains("mismatched types") || failure.output.contains("error["),
            "expected rustc diagnostic in output, got:\n{}",
            failure.output
        );
        assert!(
            failure.diagnostics.iter().any(|d| {
                d.severity == crate::diagnostics::DiagnosticSeverity::Error
                    && d.line_start == 2
                    && d.message.contains("mismatched types")
            }),
            "expected structured error diagnostic on line 2, got: {:?}",
            failure.diagnostics
        );
    }

    #[test]
    fn compiles_rain_example_converted_examples_and_missing_main_quick_fix() {
        let toolchain = match ToolchainResolver::default().resolve() {
            ToolchainStatus::Ready(toolchain) => toolchain,
            other => panic!("expected wasm32-unknown-unknown toolchain, got: {other:?}"),
        };

        let temp = tempfile::tempdir().expect("tempdir");
        let config = CompilerConfig {
            cache_root: temp.path().join("cache"),
            ..CompilerConfig::default()
        };

        // 1. Rain sketch from the proposal (using List, add, random, plain functions, sketch!)
        let rain_source = r#"
use hipparchia::prelude::*;

struct Drop { x: f32, y: f32 }

#[derive(Default)]
struct Rain { drops: List<Drop> }

impl Sketch for Rain {
    fn setup(&mut self) {
        size(64, 128);
        for _ in 0..100 { self.drops.add(Drop { x: random(64.0), y: random(128.0) }); }
    }
    fn draw(&mut self) {
        background(0);
        for d in &mut self.drops { d.y += 2.0; rect(d.x, d.y, 1.0, 15.0); }
    }
}

sketch!(Rain);
"#;
        let rain_file = temp.path().join("rain.rs");
        fs::write(&rain_file, rain_source).expect("write rain.rs");
        let rain_build =
            compile_sketch(&toolchain, &config, &rain_file).expect("rain.rs should compile");
        let mut runner = SketchRunner::new(&rain_build.wasm_bytes, temp.path()).expect("load rain");
        runner.setup().expect("rain setup");
        runner.step().expect("rain step");
        let frame = runner.frame();
        assert_eq!((frame.width, frame.height), (64, 128));

        // 2. Converted workspace examples compile through the editor compile path
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace root");
        for name in ["dither.rs", "variables.rs", "scenes.rs"] {
            let example_path = workspace_root.join("examples").join(name);
            let build = compile_sketch(&toolchain, &config, &example_path)
                .unwrap_or_else(|e| panic!("example {name} failed editor compile:\n{}", e.output));
            let mut ex_runner =
                SketchRunner::new(&build.wasm_bytes, workspace_root).expect("load example");
            ex_runner.setup().expect("example setup");
            ex_runner.step().expect("example step");
        }

        // 3. Missing sketch!(Name); fails with E0601 (never silently inserted),
        //    and applying the one-click quick fix makes it compile cleanly.
        let missing_main_src = r#"use hipparchia::prelude::*;

#[derive(Default)]
struct NoMain;

impl Sketch for NoMain {
    fn draw(&mut self) {
        background(50);
    }
}
"#;
        let no_main_file = temp.path().join("no_main.rs");
        fs::write(&no_main_file, missing_main_src).expect("write no_main.rs");
        let failure = compile_sketch(&toolchain, &config, &no_main_file)
            .expect_err("sketch missing main must fail with E0601");
        assert!(
            crate::diagnostics::has_missing_main_error(&failure.diagnostics),
            "expected E0601 diagnostic, got: {:?}",
            failure.diagnostics
        );
        let fix = crate::diagnostics::detect_missing_sketch_macro(missing_main_src)
            .expect("should suggest sketch!(NoMain);");
        assert_eq!(fix, "sketch!(NoMain);");

        let fixed_src = crate::diagnostics::append_sketch_macro(missing_main_src, &fix);
        fs::write(&no_main_file, fixed_src).expect("write fixed sketch");
        let fixed_build = compile_sketch(&toolchain, &config, &no_main_file)
            .expect("fixed sketch should compile");
        assert!(fixed_build.wasm_bytes.starts_with(b"\0asm"));

        // 4. Draw-only sketch missing `sketch!(fn draw);` fails with E0601,
        //    and applying the quick fix compiles and renders cleanly.
        let draw_only_no_main = r#"use hipparchia::prelude::*;

fn draw() {
    background(20);
    fill(120);
    circle(64.0, 64.0, 30.0);
}
"#;
        let draw_only_file = temp.path().join("draw_only.rs");
        fs::write(&draw_only_file, draw_only_no_main).expect("write draw_only.rs");
        let draw_err = compile_sketch(&toolchain, &config, &draw_only_file)
            .expect_err("draw-only sketch missing macro must fail with E0601");
        assert!(crate::diagnostics::has_missing_main_error(&draw_err.diagnostics));
        let draw_fix = crate::diagnostics::detect_missing_sketch_macro(draw_only_no_main)
            .expect("should suggest sketch!(fn draw);");
        assert_eq!(draw_fix, "sketch!(fn draw);");
        fs::write(
            &draw_only_file,
            crate::diagnostics::append_sketch_macro(draw_only_no_main, &draw_fix),
        )
        .expect("write fixed draw_only.rs");
        let draw_build = compile_sketch(&toolchain, &config, &draw_only_file)
            .expect("fixed draw-only sketch should compile");
        let mut draw_runner =
            SketchRunner::new(&draw_build.wasm_bytes, temp.path()).expect("load draw_only");
        draw_runner.setup().expect("draw_only setup");
        draw_runner.step().expect("draw_only step");

        // 5. Mixed Thing list sketch using add_thing and update_and_draw
        let things_src = r#"use hipparchia::prelude::*;

struct Drop { x: f32, y: f32 }
impl Thing for Drop {
    fn update(&mut self) { self.y += 2.0; }
    fn draw(&self) { rect(self.x, self.y, 2.0, 8.0); }
}

struct Dot { x: f32, y: f32 }
impl Thing for Dot {
    fn draw(&self) { circle(self.x, self.y, 10.0); }
}

#[derive(Default)]
struct Mixed { things: List<Box<dyn Thing>> }

impl Sketch for Mixed {
    fn setup(&mut self) {
        size(64, 64);
        self.things.add_thing(Drop { x: 10.0, y: 0.0 });
        self.things.add_thing(Dot { x: 32.0, y: 32.0 });
    }
    fn draw(&mut self) {
        background(0);
        no_stroke();
        fill(127);
        update_and_draw(&mut self.things);
    }
}

sketch!(Mixed);
"#;
        let things_file = temp.path().join("mixed_things.rs");
        fs::write(&things_file, things_src).expect("write mixed_things.rs");
        let things_build = compile_sketch(&toolchain, &config, &things_file)
            .expect("mixed Thing sketch should compile");
        let mut things_runner =
            SketchRunner::new(&things_build.wasm_bytes, temp.path()).expect("load mixed");
        things_runner.setup().expect("mixed setup");
        things_runner.step().expect("mixed step");
        assert_eq!(
            (things_runner.frame().width, things_runner.frame().height),
            (64, 64)
        );
    }

    #[test]
    fn compiles_and_runs_pixel_shader_sketch_through_editor_path() {
        let toolchain = match ToolchainResolver::default().resolve() {
            ToolchainStatus::Ready(toolchain) => toolchain,
            other => panic!("expected wasm32-unknown-unknown toolchain, got: {other:?}"),
        };

        let temp = tempfile::tempdir().expect("tempdir");
        let sketch_file = temp.path().join("shader_demo.rs");
        let shader_sketch = r##"
use hipparchia::prelude::*;

#[derive(Default)]
struct EditorShaderDemo {
    shader: PixelShader,
}

impl Sketch for EditorShaderDemo {
    fn setup(&mut self) {
        size(32, 32);
        dur(10);
        self.shader = PixelShader::new(r#"
            fn shade(uv: vec2f, color: vec4f) -> vec4f {
                let n = 0.5 + 0.5 * simplex_loop2d(uv * 3.0, u.progress, 0.5);
                return vec4f(vec3f(1.0 - color.r) * u.mix_amt + vec3f(n) * (1.0 - u.mix_amt), 1.0);
            }
        "#)
        .uniform("mix_amt", 1.0);
    }

    fn draw(&mut self) {
        background(0);
        draw_shader(&self.shader);
    }
}

sketch!(EditorShaderDemo);
"##;
        fs::write(&sketch_file, shader_sketch).expect("write shader sketch");

        let config = CompilerConfig {
            cache_root: temp.path().join("cache"),
            ..CompilerConfig::default()
        };
        let build = compile_sketch(&toolchain, &config, &sketch_file)
            .expect("editor compiler must build pixel shader sketch");
        assert!(build.wasm_bytes.starts_with(b"\0asm"));

        let mut runner = SketchRunner::new(&build.wasm_bytes, temp.path())
            .expect("host should instantiate shader wasm");
        runner.setup().expect("setup shader");
        assert!(
            runner.take_logs().is_empty(),
            "valid shader sketch should not log errors"
        );
        runner.step().expect("step shader");
        let frame = runner.frame();
        assert_eq!((frame.width, frame.height), (32, 32));
        // Black background inverted by shader with mix_amt = 1.0 -> white (255)
        assert_eq!(&frame.rgba[0..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn switching_between_sketches_in_shared_target_dir_never_returns_stale_wasm() {
        let toolchain = match ToolchainResolver::default().resolve() {
            ToolchainStatus::Ready(toolchain) => toolchain,
            other => panic!("expected wasm32-unknown-unknown toolchain, got: {other:?}"),
        };

        let temp = tempfile::tempdir().expect("tempdir");
        let sketch_a = temp.path().join("sketch_a.rs");
        let sketch_b = temp.path().join("sketch_b.rs");
        fs::write(
            &sketch_a,
            "use hipparchia::prelude::*;\nfn draw() { size(16, 16); background(0); }\nsketch!(fn draw);\n",
        )
        .expect("write sketch_a");
        fs::write(
            &sketch_b,
            "use hipparchia::prelude::*;\nfn draw() { size(16, 16); background(127); }\nsketch!(fn draw);\n",
        )
        .expect("write sketch_b");

        let config = CompilerConfig {
            cache_root: temp.path().join("cache"),
            ..CompilerConfig::default()
        };

        let render_first_pixel = |path: &Path| -> [u8; 4] {
            let build = compile_sketch(&toolchain, &config, path).expect("compile sketch");
            let mut runner = SketchRunner::new(&build.wasm_bytes, temp.path()).expect("load wasm");
            runner.setup().expect("setup");
            runner.step().expect("step");
            let rgba = runner.frame().rgba;
            [rgba[0], rgba[1], rgba[2], rgba[3]]
        };

        // Compile A, switch to B, switch back to A, switch back to B without editing either file.
        let px_a1 = render_first_pixel(&sketch_a);
        let px_b1 = render_first_pixel(&sketch_b);
        let px_a2 = render_first_pixel(&sketch_a);
        let px_b2 = render_first_pixel(&sketch_b);

        assert_ne!(
            px_a1, px_b1,
            "opening a second sketch must render its own pixels rather than the previous sketch"
        );
        assert_eq!(
            px_a2, px_a1,
            "re-opening the first sketch must render the first sketch, not the second"
        );
        assert_eq!(
            px_b2, px_b1,
            "re-opening the second sketch must render the second sketch, not the first"
        );
    }
}
