//! **Hipparchia** — creative coding framework in Rust with WebGPU rendering.
//!
//! Ground rules: the canvas is at most [`MAX_SIZE`] x [`MAX_SIZE`] pixels and
//! everything is drawn in **128 gray levels** (0 = black, 127 = white) — no
//! color, with two exceptions: [`Context::highlight`] fills shapes in one of
//! the six [`HighlightColor`] spot colors (chosen once per sketch — the first
//! call locks the color), and [`Context::image`]/[`Context::image_size`] draw image
//! files converted to the same 128 gray levels. [`run`] always opens a sketch **window** showing the live canvas;
//! [`Context::zoom`] scales that window (preview only). If the sketch calls
//! [`Context::save_gif`] in `setup`, an animated GIF is exported in parallel
//! at the unscaled canvas size.
//!
//! A sketch implements [`Sketch`] (`setup` + `draw`) and is started with
//! [`run`]:
//!
//! ```no_run
//! use hipparchia::{Context, GifMode, Sketch};
//!
//! struct Rectangle;
//!
//! impl Sketch for Rectangle {
//!     fn setup(&mut self, h: &mut Context) {
//!         h.size(128, 128);
//!         h.save_gif(30, 60, GifMode::EveryFrame); // 60 frames at 30 fps
//!     }
//!     fn draw(&mut self, h: &mut Context) {
//!         h.background(12);
//!         h.push();
//!         h.translate(64.0, 64.0);
//!         h.rotate(h.frame_count as f32 * 0.05);
//!         h.fill(100);
//!         h.stroke(127);
//!         h.rect(-20.0, -20.0, 40.0, 40.0);
//!         h.pop();
//!     }
//! }
//!
//! fn main() {
//!     hipparchia::run(Rectangle);
//! }
//! ```

mod app;
mod blit;

pub use hipparchia_core::{
    cos, map, prelude, random_max, random_range, random_unit, run_headless, sin, tan, Context,
    DitherAlgorithm, EllipseMode, GifMode, HighlightColor, RectMode, Sketch, StrokeCap,
    GRAY_LEVELS, MAX_SIZE,
};

/// Run the sketch in a window (always). The window shows the canvas scaled by
/// [`Context::zoom`]; if the sketch called [`Context::save_gif`] in `setup`,
/// the GIF is recorded in parallel at the canvas size (max [`MAX_SIZE`]).
pub fn run<S: Sketch + 'static>(sketch: S) {
    app::run_window(sketch);
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    struct SmokeSketch;

    impl Sketch for SmokeSketch {
        fn setup(&mut self, h: &mut Context) {
            h.size(32, 32);
            h.dur(2);
        }
        fn draw(&mut self, h: &mut Context) {
            h.background(12);
            h.no_stroke();
            h.fill(100);
            h.rect(4.0, 4.0, 12.0, 12.0);
        }
    }

    #[test]
    fn native_run_headless_exports_valid_gif() {
        let dir =
            std::env::temp_dir().join(format!("hipparchia-native-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("smoke.gif");
        crate::run_headless(SmokeSketch, path.to_str().unwrap(), 10, 5)
            .expect("native run_headless failed");
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..6], b"GIF89a");
        assert!(bytes.len() > 100);
        std::fs::remove_dir_all(&dir).ok();
    }
}
