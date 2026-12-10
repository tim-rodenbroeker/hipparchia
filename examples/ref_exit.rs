//! Demo for `exit`: the sketch stops itself at frame 20 although the
//! recording asks for 100 frames - the GIF ends early with 20 frames.
//! Run: cargo run --example ref_exit -> ref_exit-1.gif (128x128, 20 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefExit;
impl Sketch for RefExit {
    fn setup(&mut self) {
        size(128, 128);
        save_gif(15, 100, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(0);
        no_stroke();
        fill(127);
        circle(64.0, 64.0, 10.0 + frame_count() as f32 * 2.0);
        if frame_count() >= 20 {
            exit(); // stop after this frame
        }
    }
}
sketch!(RefExit);
