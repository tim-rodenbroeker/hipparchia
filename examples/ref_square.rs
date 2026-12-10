//! Demo for `square`: squares with growing side length (rect(x, y, s, s)).
//! Run: cargo run --example ref_square -> ref_square-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefSquare;
impl Sketch for RefSquare {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        for i in 0..4 {
            let s = 8.0 + i as f32 * 6.0 + (frame_count() as f32 * 0.3).sin().abs() * 4.0;
            square(16.0 + i as f32 * 30.0, 64.0 - s / 2.0, s);
        }
    }
}
sketch!(RefSquare);
