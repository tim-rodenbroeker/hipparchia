//! Sketch: vertical gray gradient + moving circle, dithered to 3 gray levels
//! with Floyd-Steinberg. Run with: cargo run --example dither
//! Window (zoomed 4x) shows the dithered canvas; the GIF (dither-1.gif) records
//! the same dithered frames at 128x128.

use hipparchia::prelude::*;

#[derive(Default)]
struct DitherDemo;

impl Sketch for DitherDemo {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0); // preview window: 512x512
        dither(DitherAlgorithm::Floyd, 3); // quantize to 3 gray levels
        dur(30); // stop automatically after the recorded frames
        save_gif(15, 30, GifMode::EveryFrame);
    }

    fn draw(&mut self) {
        // vertical gradient background, one 1px rect per row
        no_stroke();
        for y in 0..height() {
            let level = map(y as f32, 0.0, height() as f32, 0.0, 127.0) as u8;
            fill(level);
            rect(0.0, y as f32, width() as f32, 1.0);
        }

        // moving white circle on top
        let x = map(frame_count() as f32, 1.0, 30.0, 10.0, 118.0);
        fill(127);
        circle(x, 64.0, 30.0);
    }
}

sketch!(DitherDemo);
