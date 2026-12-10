//! Demo for `width`: canvas width used to frame a border and center a cross.
//! Run: cargo run --example ref_width -> ref_width-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefWidth;
impl Sketch for RefWidth {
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
        rect(1.0, 1.0, width() as f32 - 2.0, height() as f32 - 2.0); // border via width/height
        line(width() as f32 / 2.0, 20.0, width() as f32 / 2.0, 40.0); // center tick
    }
}
sketch!(RefWidth);
