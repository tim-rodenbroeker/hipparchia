use hipparchia_editor::app::{EditorApp, LaunchOptions};
use hipparchia_editor::compiler::{compile_sketch, CompilerConfig, SketchCrateSource};
use hipparchia_editor::runner::SketchRunner;
use hipparchia_editor::starter::DEFAULT_SKETCH_SOURCE;
use hipparchia_editor::toolchain::{ToolchainResolver, ToolchainSource, ToolchainStatus};
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn main() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();

    if args.iter().any(|arg| arg == "--verify-sketch") {
        return run_verify_sketch(&args);
    }

    let options = LaunchOptions::from_args(std::env::args_os());

    let native_options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Hipparchia Editor")
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([780.0, 480.0]),
        ..Default::default()
    };

    match eframe::run_native(
        "Hipparchia Editor",
        native_options,
        Box::new(move |cc| Ok(Box::new(EditorApp::with_options(cc, options)))),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Hipparchia Editor failed: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Headless end-to-end verification mode used by packaging scripts and CI to prove
/// that a packaged binary discovers its bundled toolchain, compiles a sketch to wasm
/// with PATH stripped of system Rust, and runs it inside `hipparchia-host`.
///
/// Usage: `hipparchia-editor --verify-sketch [--require-bundled] [sketch.rs]`
fn run_verify_sketch(args: &[std::ffi::OsString]) -> ExitCode {
    let require_bundled = args.iter().any(|arg| arg == "--require-bundled");
    let explicit_sketch = args
        .iter()
        .find(|arg| *arg != "--verify-sketch" && *arg != "--require-bundled")
        .map(PathBuf::from);

    let status = ToolchainResolver::discover().resolve();
    let toolchain = match status {
        ToolchainStatus::Ready(tc) => tc,
        other => {
            eprintln!("verify-sketch: toolchain not ready: {}", other.summary());
            if let Some(help) = other.help_message() {
                eprintln!("{help}");
            }
            return ExitCode::FAILURE;
        }
    };

    println!(
        "toolchain: {} (source={:?}, cargo={}, rustc={})",
        toolchain.rustc_version,
        toolchain.source,
        toolchain.cargo.display(),
        toolchain.rustc.display()
    );

    if require_bundled && !matches!(toolchain.source, ToolchainSource::Bundled(_)) {
        eprintln!(
            "verify-sketch: --require-bundled was set, but resolved toolchain is {:?}",
            toolchain.source
        );
        return ExitCode::FAILURE;
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_root = std::env::temp_dir().join(format!(
        "hipparchia-verify-{}-{stamp}",
        std::process::id()
    ));
    if let Err(err) = fs::create_dir_all(&temp_root) {
        eprintln!(
            "verify-sketch: failed to create temp dir {}: {err}",
            temp_root.display()
        );
        return ExitCode::FAILURE;
    }

    let result = verify_in_temp_dir(&toolchain, require_bundled, explicit_sketch, &temp_root);
    let _ = fs::remove_dir_all(&temp_root);

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("verify-sketch: FAILED: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn verify_in_temp_dir(
    toolchain: &hipparchia_editor::toolchain::Toolchain,
    require_bundled: bool,
    explicit_sketch: Option<PathBuf>,
    temp_root: &std::path::Path,
) -> Result<(), String> {
    let config = CompilerConfig {
        cache_root: temp_root.join("cache"),
        ..CompilerConfig::default()
    };

    println!("sketch_source: {:?}", config.sketch_source);
    if require_bundled {
        let bundled = SketchCrateSource::discover_bundled();
        ensure_bundled_sketch_source(&config.sketch_source, bundled.as_deref())?;
    }

    let (sketch_path, assets_dir) = match explicit_sketch {
        Some(path) => {
            let assets = path
                .parent()
                .map(PathBuf::from)
                .unwrap_or_else(|| temp_root.to_path_buf());
            (path, assets)
        }
        None => {
            let path = temp_root.join("starter.rs");
            fs::write(&path, DEFAULT_SKETCH_SOURCE)
                .map_err(|e| format!("failed to write starter sketch: {e}"))?;
            (path, temp_root.to_path_buf())
        }
    };

    let t0 = Instant::now();
    let compiled = compile_sketch(toolchain, &config, &sketch_path)
        .map_err(|fail| format!("{}\n{}", fail.summary, fail.output))?;
    let wasm_bytes = compiled.wasm_bytes;
    let cold_duration = t0.elapsed();

    if !wasm_bytes.starts_with(b"\0asm") {
        return Err("compiled output does not start with wasm magic bytes".to_string());
    }

    let mut runner = SketchRunner::new(&wasm_bytes, &assets_dir)
        .map_err(|e| format!("SketchRunner::new failed: {e}"))?;
    runner
        .setup()
        .map_err(|e| format!("SketchRunner::setup failed: {e}"))?;
    runner
        .step()
        .map_err(|e| format!("SketchRunner::step failed: {e}"))?;
    let frame = runner.frame();
    let expected_len = (frame.width as usize)
        .saturating_mul(frame.height as usize)
        .saturating_mul(4);
    if frame.width == 0 || frame.height == 0 || frame.rgba.len() != expected_len {
        return Err(format!(
            "unexpected rendered frame dimensions {}x{} ({} bytes)",
            frame.width,
            frame.height,
            frame.rgba.len()
        ));
    }
    if frame.rgba.iter().all(|&b| b == 0) {
        return Err("rendered frame is completely zeroed".to_string());
    }

    println!(
        "verified: compiled {} bytes wasm in {:.2}s, rendered {}x{} frame",
        wasm_bytes.len(),
        cold_duration.as_secs_f64(),
        frame.width,
        frame.height
    );
    Ok(())
}

fn ensure_bundled_sketch_source(
    source: &SketchCrateSource,
    bundled: Option<&std::path::Path>,
) -> Result<(), String> {
    let is_bundled = matches!(
        (source, bundled),
        (SketchCrateSource::LocalPath(resolved), Some(bundled_path))
            if resolved.as_path() == bundled_path
    );
    if is_bundled {
        Ok(())
    } else {
        Err(format!(
            "--require-bundled was set, but hipparchia-sketch resolved to {source:?} instead of the bundled crate ({bundled:?})"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_bundled_accepts_matching_bundled_crate_and_rejects_workspace_fallback() {
        let bundled = PathBuf::from("/app/Contents/Resources/crates/hipparchia-sketch");
        let workspace = PathBuf::from("/repo/crates/hipparchia-sketch");

        assert!(ensure_bundled_sketch_source(
            &SketchCrateSource::LocalPath(bundled.clone()),
            Some(bundled.as_path()),
        )
        .is_ok());

        // Must reject a workspace LocalPath when no bundled crate was discovered
        assert!(ensure_bundled_sketch_source(
            &SketchCrateSource::LocalPath(workspace.clone()),
            None,
        )
        .is_err());

        // Must reject a different LocalPath even when a bundled crate exists
        assert!(ensure_bundled_sketch_source(
            &SketchCrateSource::LocalPath(workspace),
            Some(bundled.as_path()),
        )
        .is_err());

        // Must reject Git fallback
        assert!(ensure_bundled_sketch_source(
            &SketchCrateSource::git_default(),
            Some(bundled.as_path()),
        )
        .is_err());
    }
}
