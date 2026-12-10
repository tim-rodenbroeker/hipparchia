//! Demo for `stroke_weight`: horizontal lines with growing stroke width.
//! Run: cargo run --example ref_stroke_weight -> ref_stroke_weight-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefStrokeWeight;
impl Sketch for RefStrokeWeight {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_fill();
        stroke(0);
        for i in 0..4 {
            stroke_weight(1.0 + i as f32 * 6.0); // 1, 7, 13, 19 px
            let y = 20.0 + i as f32 * 28.0;
            line(16.0, y, 112.0, y);
        }
    }
}
sketch!(RefStrokeWeight);
