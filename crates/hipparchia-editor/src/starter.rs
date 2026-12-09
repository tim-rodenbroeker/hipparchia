use std::fs;
use std::io;
use std::path::PathBuf;

/// Default starter sketch using the standard Hipparchia API.
pub const DEFAULT_SKETCH_SOURCE: &str = r#"use hipparchia::prelude::*;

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
"#;

/// Creates (if needed) and returns a writable default sketch path when the
/// editor is opened without a file argument.
pub fn ensure_default_sketch_file() -> io::Result<PathBuf> {
    let base = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("hipparchia-editor")
        .join("sketches");
    fs::create_dir_all(&base)?;
    let path = base.join("untitled.rs");
    if !path.exists() {
        fs::write(&path, DEFAULT_SKETCH_SOURCE)?;
    }
    Ok(path)
}
