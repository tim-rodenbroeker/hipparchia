//! Demo for `save_gif_to`: explicit output path instead of the sketch-name scheme.
//! Run: cargo run --example ref_save_gif_to -> writes ref_save_gif_to.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefSaveGifTo;
impl Sketch for RefSaveGifTo {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        let _ = save_gif_to("ref_save_gif_to.gif", 15, 30, GifMode::EveryFrame); // explicit path
    }
    fn draw(&mut self) {
        background(0);
        no_stroke();
        fill(127);
        let y = map(frame_count() as f32, 1.0, 30.0, 8.0, 104.0);
        circle(64.0, y, 20.0);
    }
}
sketch!(RefSaveGifTo);
