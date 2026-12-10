//! Demo for `scale_uniform`: uniform pulsing scale around the center.
//! Run: cargo run --example ref_scale_uniform -> ref_scale_uniform-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefScaleUniform;
impl Sketch for RefScaleUniform {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let s = 0.4 + (frame_count() as f32 * 0.15).sin().abs() * 0.8;
        push();
        translate(64.0, 64.0);
        scale_uniform(s);
        square(-30.0, -30.0, 60.0);
        pop();
    }
}
sketch!(RefScaleUniform);
