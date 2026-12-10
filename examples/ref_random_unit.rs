//! Demo for `random_unit`: 150 dots with random position AND random gray fill.
//! Run: cargo run --example ref_random_unit -> ref_random_unit-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefRandomUnit;
impl Sketch for RefRandomUnit {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(0);
        no_stroke();
        for _ in 0..150 {
            fill((random_unit() * 127.0) as u8);
            rect(random_max(width() as f32), random_max(height() as f32), 2.0, 2.0);
        }
    }
}
sketch!(RefRandomUnit);
