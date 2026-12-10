//! Demo for `translate`: a square moving across the canvas with frame_count.
//! Run: cargo run --example ref_translate -> ref_translate-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefTranslate;
impl Sketch for RefTranslate {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let x = 8.0 + (frame_count() as f32 * 3.5 % 104.0);
        push();
        translate(x, 64.0);
        rect(-10.0, -10.0, 20.0, 20.0);
        pop();
    }
}
sketch!(RefTranslate);
