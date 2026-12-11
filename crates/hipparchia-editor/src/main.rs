use hipparchia_editor::app::{EditorApp, LaunchOptions};
use hipparchia_editor::coach_sidecar::{
    discover_llama_server, parse_llama_list_devices_max_vram_mib, probe_llama_server,
    run_llama_list_devices, LlamaProbeResult,
};
use hipparchia_editor::compiler::{compile_sketch, CompilerConfig, SketchCrateSource};
use hipparchia_editor::runner::SketchRunner;
use hipparchia_editor::settings::EditorSettings;
use hipparchia_editor::starter::DEFAULT_SKETCH_SOURCE;
use hipparchia_editor::toolchain::{ToolchainResolver, ToolchainSource, ToolchainStatus};
use hipparchia_editor::updater::{
    check_for_update_now, cleanup_update_backup, download_and_verify_asset, install_verified_asset,
    parse_public_key, UpdateConfig, CURRENT_APP_VERSION,
};
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn main() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();

    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("hipparchia-editor {CURRENT_APP_VERSION}");
        return ExitCode::SUCCESS;
    }

    if args.iter().any(|arg| arg == "--verify-sketch") {
        return run_verify_sketch(&args);
    }

    if args.iter().any(|arg| arg == "--verify-coach-engine") {
        return run_verify_coach_engine();
    }

    if args.iter().any(|arg| arg == "--check-update") {
        return run_check_update();
    }

    if args.iter().any(|arg| arg == "--apply-update") {
        let relaunch = !args.iter().any(|arg| arg == "--no-relaunch");
        return run_apply_update(relaunch);
    }

    if args.iter().any(|arg| arg == "--cleanup-update-backup") {
        return run_cleanup_update_backup();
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

/// Headless update check mode (never opens the GUI).
///
/// Usage: `hipparchia-editor --check-update`
fn run_check_update() -> ExitCode {
    let config = UpdateConfig::runtime();
    let settings = EditorSettings::load();
    match check_for_update_now(&config, &settings) {
        Ok(Some(update)) => {
            println!(
                "update-available: current={} new={} platform={} asset={} size={}",
                config.current_version,
                update.version,
                update.platform_key,
                update.asset.filename,
                update.asset.size
            );
            ExitCode::SUCCESS
        }
        Ok(None) => {
            println!("up-to-date: current={}", config.current_version);
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("check-update: FAILED: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Headless check + verified download + in-place install mode (never opens the GUI).
///
/// Usage: `hipparchia-editor --apply-update [--no-relaunch]`
fn run_apply_update(relaunch: bool) -> ExitCode {
    let config = UpdateConfig::runtime();
    let settings = EditorSettings::load();
    let pubkey = match parse_public_key(&config.public_key_b64) {
        Ok(pk) => pk,
        Err(err) => {
            eprintln!("apply-update: FAILED: {err}");
            return ExitCode::FAILURE;
        }
    };

    let update = match check_for_update_now(&config, &settings) {
        Ok(Some(u)) => u,
        Ok(None) => {
            println!("up-to-date: current={}", config.current_version);
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            eprintln!("apply-update: check FAILED: {err}");
            return ExitCode::FAILURE;
        }
    };

    println!(
        "apply-update: downloading v{} ({})...",
        update.version, update.asset.filename
    );
    let cancel = AtomicBool::new(false);
    let verified_path = match download_and_verify_asset(
        &config.updates_dir,
        &update.asset,
        &pubkey,
        config.allow_local_http,
        &cancel,
        |_, _| {},
    ) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("apply-update: download/verify FAILED: {err}");
            return ExitCode::FAILURE;
        }
    };

    println!(
        "apply-update: verified SHA-256 + minisign signature for {}",
        verified_path.display()
    );
    match install_verified_asset(
        &verified_path,
        &config.install_target,
        &config.updates_dir,
        relaunch,
    ) {
        Ok(msg) => {
            let _ = fs::remove_file(&config.cache_path);
            println!("apply-update: OK: {msg}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("apply-update: install FAILED: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Headless backup cleanup matching the startup cleanup run after an in-place swap.
fn run_cleanup_update_backup() -> ExitCode {
    let config = UpdateConfig::runtime();
    if let Some(dir) = config.install_target.swappable_dir() {
        let removed = cleanup_update_backup(dir);
        println!("cleanup-update-backup: target={} removed={removed}", dir.display());
    } else {
        println!("cleanup-update-backup: no swappable install target");
    }
    ExitCode::SUCCESS
}

/// Headless diagnostic check for the bundled AI Coach `llama-server` engine.
///
/// Prints the discovered binary path, `llama-server --version` probe output, and
/// `llama-server --list-devices` output, returning exit 0 when the bundled engine
/// is discovered and can execute cleanly.
///
/// Usage: `hipparchia-editor --verify-coach-engine`
fn run_verify_coach_engine() -> ExitCode {
    let Some(path) = discover_llama_server() else {
        println!("discover: not found");
        eprintln!("verify-coach-engine: FAILED: bundled llama-server not found");
        return ExitCode::FAILURE;
    };
    println!("discover: {}", path.display());

    match probe_llama_server(&path) {
        LlamaProbeResult::Ready { version_output } => {
            println!("version: OK");
            for line in version_output.lines() {
                println!("  {line}");
            }
        }
        LlamaProbeResult::Unavailable {
            user_message,
            detail,
        } => {
            eprintln!("version: FAILED: {user_message}");
            eprintln!("detail: {detail}");
            return ExitCode::FAILURE;
        }
    }

    match run_llama_list_devices(&path) {
        Ok(devices_output) => {
            println!("devices: OK");
            for line in devices_output.lines() {
                println!("  {line}");
            }
            match parse_llama_list_devices_max_vram_mib(&devices_output) {
                Some(mib) => println!("gpu_vram_mib: {mib}"),
                None => println!("gpu_vram_mib: none"),
            }
        }
        Err(err) => {
            eprintln!("devices: FAILED: {err}");
            return ExitCode::FAILURE;
        }
    }

    ExitCode::SUCCESS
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
