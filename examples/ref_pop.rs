//! Demo for `pop`: restores the transform saved by the matching `push`.
//! Run: cargo run --example ref_pop -> ref_pop-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefPop;
impl Sketch for RefPop {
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
        translate(64.0, 64.0);
        rect(-30.0, -30.0, 60.0, 60.0); // translated
        push();
        rotate(frame_count() as f32 * 0.1);
        rect(-12.0, -12.0, 24.0, 24.0); // translated + rotated
        pop(); // back to translated only
        fill(127);
        rect(20.0, 20.0, 16.0, 16.0); // translated, not rotated
        pop(); // back to identity
    }
}
sketch!(RefPop);
