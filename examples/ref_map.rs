//! Demo for `map`: frame_count mapped onto the x position of a square.
//! Run: cargo run --example ref_map -> ref_map-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefMap;
impl Sketch for RefMap {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let x = map(frame_count() as f32, 1.0, 30.0, 8.0, 104.0);
        rect(x, 54.0, 16.0, 20.0);
    }
}
sketch!(RefMap);
