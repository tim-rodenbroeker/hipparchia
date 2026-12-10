//! Demo for `stroke_cap`: only StrokeCap::Rect (butt cap) exists - the line
//! ends exactly at its endpoints.
//! Run: cargo run --example ref_stroke_cap -> ref_stroke_cap-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefStrokeCap;
impl Sketch for RefStrokeCap {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        stroke(0);
        stroke_weight(16.0);
        stroke_cap(StrokeCap::Rect); // the only cap style
        let end = 30.0 + frame_count() as f32 * 2.0;
        line(24.0, 64.0, end.min(104.0), 64.0); // butt cap: no overshoot
    }
}
sketch!(RefStrokeCap);
