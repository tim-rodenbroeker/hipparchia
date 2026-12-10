//! Demo for `size`: canvas set to 64x64 - the GIF is exported at 64x64.
//! Run: cargo run --example ref_size -> ref_size-1.gif (64x64, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefSize;
impl Sketch for RefSize {
    fn setup(&mut self) {
        size(64, 64); // GIF will be 64x64
        zoom(4.0); // window preview: 256x256
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let r = 6.0 + (frame_count() as f32 * 0.4).sin().abs() * 20.0;
        circle(width() as f32 / 2.0, height() as f32 / 2.0, r);
    }
}
sketch!(RefSize);
