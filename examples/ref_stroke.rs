//! Demo for `stroke`: outlined shapes and a line in dark gray on light bg.
//! Run: cargo run --example ref_stroke -> ref_stroke-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefStroke;
impl Sketch for RefStroke {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_fill();
        stroke(0);
        stroke_weight(3.0);
        rect(20.0, 30.0, 50.0, 60.0);
        line(90.0, 20.0, 90.0 + frame_count() as f32, 100.0);
    }
}
sketch!(RefStroke);
