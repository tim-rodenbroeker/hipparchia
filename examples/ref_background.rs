//! Demo for `background`: the clear gray level pulses with frame_count.
//! Run: cargo run --example ref_background -> ref_background-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefBackground;
impl Sketch for RefBackground {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background((frame_count() * 4 % 128) as u8);
        no_stroke();
        fill(127);
        rect(44.0, 44.0, 40.0, 40.0);
    }
}
sketch!(RefBackground);
