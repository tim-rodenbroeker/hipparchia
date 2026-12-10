//! Demo for `no_fill`: rects drawn as outlines only (fill disabled).
//! Run: cargo run --example ref_no_fill -> ref_no_fill-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefNoFill;
impl Sketch for RefNoFill {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_fill();
        stroke(0);
        stroke_weight(2.0);
        rect(24.0, 24.0, 40.0, 40.0);
        rect(64.0, 64.0, 40.0, 40.0);
    }
}
sketch!(RefNoFill);
