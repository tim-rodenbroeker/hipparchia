//! Demo for `scale`: non-uniform scaling (x grows, y shrinks) around the center.
//! Run: cargo run --example ref_scale -> ref_scale-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefScale;
impl Sketch for RefScale {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let s = (frame_count() as f32 * 0.15).sin().abs();
        push();
        translate(64.0, 64.0);
        scale(0.3 + s, 1.3 - s); // x and y scaled differently
        rect(-30.0, -30.0, 60.0, 60.0);
        pop();
    }
}
sketch!(RefScale);
