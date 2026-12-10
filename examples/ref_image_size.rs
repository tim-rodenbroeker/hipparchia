//! Demo for `image_size`: the same PNG scaled to a pulsing w x h.
//! Like Processing: image(path, x, y, w, h).
//! Run: cargo run --example ref_image_size -> ref_image_size-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefImageSize;
impl Sketch for RefImageSize {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        let s = 24.0 + sin(frame_count() as f32 * 6.0).abs() * 40.0; // pulsing size, sin in degrees
        image_size("examples/img/hipparchia.png", 64.0 - s / 2.0, 64.0 - s / 2.0, s, s);
    }
}
sketch!(RefImageSize);
