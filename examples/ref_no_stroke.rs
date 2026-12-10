//! Demo for `no_stroke`: filled shapes only, no outlines.
//! Run: cargo run --example ref_no_stroke -> ref_no_stroke-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefNoStroke;
impl Sketch for RefNoStroke {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(0);
        no_stroke();
        fill(127);
        circle(40.0, 64.0, 30.0);
        fill(60);
        rect(70.0, 40.0, 40.0, 48.0);
    }
}
sketch!(RefNoStroke);
