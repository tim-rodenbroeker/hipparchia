//! Demo for `rect`: a small grid of rects with varying gray fills.
//! Run: cargo run --example ref_rect -> ref_rect-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefRect;
impl Sketch for RefRect {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(0);
        no_stroke();
        for x in 0..4 {
            for y in 0..4 {
                fill(((x * 4 + y) as u8 * 8) + 15);
                rect(10.0 + x as f32 * 28.0, 10.0 + y as f32 * 28.0, 22.0, 22.0);
            }
        }
    }
}
sketch!(RefRect);
