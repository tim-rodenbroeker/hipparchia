//! Demo for `circle`: circles with pulsing diameter (ellipse(x, y, d, d)).
//! Run: cargo run --example ref_circle -> ref_circle-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefCircle;
impl Sketch for RefCircle {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let d1 = 20.0 + (frame_count() as f32 * 0.4).sin().abs() * 40.0;
        circle(44.0, 64.0, d1);
        fill(127);
        circle(92.0, 64.0, 80.0 - d1);
    }
}
sketch!(RefCircle);
