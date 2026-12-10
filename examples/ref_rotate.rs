//! Demo for `rotate`: a bar rotating around the canvas center (angle in radians).
//! Run: cargo run --example ref_rotate -> ref_rotate-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefRotate;
impl Sketch for RefRotate {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        push();
        translate(width() as f32 / 2.0, height() as f32 / 2.0);
        rotate(frame_count() as f32 * 0.12);
        rect(-40.0, -6.0, 80.0, 12.0);
        pop();
    }
}
sketch!(RefRotate);
