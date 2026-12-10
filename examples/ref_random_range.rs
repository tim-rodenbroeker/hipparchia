//! Demo for `random_range`: a circle with random position AND random diameter.
//! Run: cargo run --example ref_random_range -> ref_random_range-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefRandomRange;
impl Sketch for RefRandomRange {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let diameter = random_range(8.0, 60.0);
        circle(random_range(0.0, width() as f32), random_range(0.0, height() as f32), diameter);
    }
}
sketch!(RefRandomRange);
