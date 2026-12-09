use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use hipparchia_host::SketchRunner;

fn exp_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn repo_root() -> PathBuf {
    exp_dir()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hipparchia-browser-verify-{tag}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn desktop_sketch_rlib() -> &'static Path {
    static RLIB: OnceLock<PathBuf> = OnceLock::new();
    RLIB.get_or_init(|| {
        let dir = temp_dir("desktop-rlib");
        let out = dir.join("libhipparchia_sketch.rlib");
        let lib_rs = repo_root().join("crates/hipparchia-sketch/src/lib.rs");
        let output = Command::new("rustc")
            .args([
                "--edition",
                "2021",
                "--crate-type",
                "rlib",
                "--crate-name",
                "hipparchia_sketch",
                "--target",
                "wasm32-unknown-unknown",
            ])
            .arg(&lib_rs)
            .arg("-o")
            .arg(&out)
            .output()
            .expect("failed to invoke desktop rustc for hipparchia-sketch");
        assert!(
            output.status.success(),
            "desktop rustc failed on hipparchia-sketch:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        out
    })
    .as_path()
}

fn compile_desktop(example_name: &str) -> Vec<u8> {
    let dir = temp_dir(&format!("desktop-{example_name}"));
    let out = dir.join(format!("{example_name}.wasm"));
    let src = repo_root().join("examples").join(format!("{example_name}.rs"));
    let rlib = desktop_sketch_rlib();
    let output = Command::new("rustc")
        .args([
            "--edition",
            "2021",
            "--crate-type",
            "bin",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .arg(&src)
        .arg("--extern")
        .arg(format!("hipparchia={}", rlib.display()))
        .arg("-o")
        .arg(&out)
        .output()
        .expect("failed to invoke desktop rustc");
    assert!(
        output.status.success(),
        "desktop rustc failed on {example_name}:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

fn compile_browser_pipeline(example_name: &str) -> Vec<u8> {
    let dir = temp_dir(&format!("browser-{example_name}"));
    let out = dir.join(format!("{example_name}.wasm"));
    let src = repo_root().join("examples").join(format!("{example_name}.rs"));
    let script = exp_dir().join("scripts/compile-cli.mjs");
    let output = Command::new("node")
        .args(["--no-warnings"])
        .arg(&script)
        .arg(&src)
        .arg(&out)
        .output()
        .expect("failed to invoke compile-cli.mjs");
    assert!(
        output.status.success(),
        "browser pipeline failed on {example_name}:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

fn render_frames(wasm_bytes: &[u8], frames: usize) -> Vec<(u32, u32, Vec<u8>)> {
    let assets_dir = repo_root().join("examples");
    let mut runner =
        SketchRunner::new(wasm_bytes, &assets_dir).expect("SketchRunner::new failed");
    runner.setup().expect("SketchRunner::setup failed");
    let mut out = Vec::with_capacity(frames);
    for _ in 0..frames {
        runner.step().expect("SketchRunner::step failed");
        let f = runner.frame();
        out.push((f.width, f.height, f.rgba.to_vec()));
    }
    out
}

fn compare_wasm_against_desktop(
    example_name: &str,
    browser_wasm: &[u8],
    frames: usize,
    save_png: Option<&Path>,
) -> Result<(usize, u8), String> {
    let desktop_wasm = compile_desktop(example_name);
    let desktop_frames = render_frames(&desktop_wasm, frames);
    let browser_frames = render_frames(browser_wasm, frames);

    let mut max_delta = 0u8;
    let mut differing_pixels = 0usize;
    for (i, ((dw, dh, drgba), (bw, bh, brgba))) in
        desktop_frames.iter().zip(browser_frames.iter()).enumerate()
    {
        if (dw, dh) != (bw, bh) {
            return Err(format!(
                "{example_name} frame {i}: dimension mismatch desktop={dw}x{dh} vs browser={bw}x{bh}"
            ));
        }
        if drgba.len() != brgba.len() {
            return Err(format!(
                "{example_name} frame {i}: buffer length mismatch {} vs {}",
                drgba.len(),
                brgba.len()
            ));
        }
        for (px_d, px_b) in drgba.chunks_exact(4).zip(brgba.chunks_exact(4)) {
            let mut px_diff = false;
            for c in 0..4 {
                let d = px_d[c].abs_diff(px_b[c]);
                if d > 0 {
                    px_diff = true;
                    if d > max_delta {
                        max_delta = d;
                    }
                }
            }
            if px_diff {
                differing_pixels += 1;
            }
        }
    }

    if let Some(png_path) = save_png {
        if let Some((w, h, rgba)) = browser_frames.last() {
            if let Some(parent) = png_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            image::save_buffer(png_path, rgba, *w, *h, image::ColorType::Rgba8)
                .map_err(|e| format!("failed to save PNG {}: {e}", png_path.display()))?;
        }
    }

    Ok((differing_pixels, max_delta))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--verify-wasm" {
        // Usage: verify --verify-wasm <example_name> <path.wasm> [frames] [save_png]
        let example = &args[2];
        let wasm_path = Path::new(&args[3]);
        let frames: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(5);
        let save_png = args.get(5).map(PathBuf::from);
        let browser_wasm = std::fs::read(wasm_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", wasm_path.display()));
        match compare_wasm_against_desktop(example, &browser_wasm, frames, save_png.as_deref()) {
            Ok((diff_px, max_delta)) => {
                println!(
                    "PASS {example}: {frames} frames verified via hipparchia-host (differing_pixels={diff_px}, max_channel_delta={max_delta})"
                );
                assert_eq!(
                    diff_px, 0,
                    "{example}: expected 0 differing pixels, got {diff_px} (max delta {max_delta})"
                );
            }
            Err(e) => {
                eprintln!("FAIL {example}: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    // Default: verify all deterministic examples end-to-end
    for (example, frames) in [
        ("rectangle", 3),
        ("transform", 5),
        ("dither", 5),
        ("circular_spiral", 3),
        ("scenes", 5),
    ] {
        let browser_wasm = compile_browser_pipeline(example);
        let (diff_px, max_delta) =
            compare_wasm_against_desktop(example, &browser_wasm, frames, None)
                .expect("comparison failed");
        println!(
            "PASS {example}: {frames} frames verified via hipparchia-host (browser_wasm={} B, differing_pixels={diff_px}, max_channel_delta={max_delta})",
            browser_wasm.len()
        );
        assert_eq!(diff_px, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_compiled_sketches_match_desktop_frames_pixel_for_pixel() {
        for (example, frames) in [
            ("rectangle", 3),
            ("transform", 5),
            ("dither", 5),
            ("circular_spiral", 3),
            ("scenes", 5),
        ] {
            let browser_wasm = compile_browser_pipeline(example);
            let (diff_px, max_delta) =
                compare_wasm_against_desktop(example, &browser_wasm, frames, None)
                    .unwrap_or_else(|e| panic!("{example}: {e}"));
            assert_eq!(
                diff_px, 0,
                "{example}: expected exact pixel parity over {frames} frames, got {diff_px} differing pixels (max delta {max_delta})"
            );
        }
    }
}
