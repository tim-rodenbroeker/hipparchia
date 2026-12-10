//! Demo for `height`: canvas height driving a growing vertical bar.
//! Run: cargo run --example ref_height -> ref_height-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefHeight;
impl Sketch for RefHeight {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let bar = map(frame_count() as f32, 1.0, 30.0, 4.0, height() as f32 - 4.0);
        rect(60.0, height() as f32 - bar, 8.0, bar); // bar grows up to canvas height
    }
}
sketch!(RefHeight);
