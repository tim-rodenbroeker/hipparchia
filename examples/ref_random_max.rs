//! Demo for `random_max`: a circle at a random position in [0, high) each frame.
//! Run: cargo run --example ref_random_max -> ref_random_max-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefRandomMax;
impl Sketch for RefRandomMax {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        circle(random_max(width() as f32), random_max(height() as f32), 24.0);
    }
}
sketch!(RefRandomMax);
