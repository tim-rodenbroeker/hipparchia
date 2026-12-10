//! Demo for `cos`: a cosine wave (shifted sine), phase animated.
//! Run: cargo run --example ref_cos -> ref_cos-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefCos;
impl Sketch for RefCos {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        for x in 0..width() {
            let y = 64.0 + cos(x as f32 * 7.0 + frame_count() as f32 * 12.0) * 48.0;
            rect(x as f32, y, 1.0, 2.0);
        }
    }
}
sketch!(RefCos);
