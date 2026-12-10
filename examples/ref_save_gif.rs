//! Demo for `save_gif`: the sketch itself is exported as <sketch>-N.gif;
//! here a square moves across the canvas (the GIF is the demo).
//! Run: cargo run --example ref_save_gif -> ref_save_gif-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefSaveGif;
impl Sketch for RefSaveGif {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame); // -> ref_save_gif-1.gif
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let x = map(frame_count() as f32, 1.0, 30.0, 8.0, 104.0);
        square(x, 54.0, 20.0);
    }
}
sketch!(RefSaveGif);
