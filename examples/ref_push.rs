//! Demo for `push`: the current transform is saved on the matrix stack.
//! Run: cargo run --example ref_push -> ref_push-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefPush;
impl Sketch for RefPush {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        rect(8.0, 8.0, 16.0, 16.0); // untransformed
        push();
        translate(64.0, 64.0);
        rotate(frame_count() as f32 * 0.1);
        rect(-12.0, -12.0, 24.0, 24.0); // translated + rotated
        pop();
    }
}
sketch!(RefPush);
