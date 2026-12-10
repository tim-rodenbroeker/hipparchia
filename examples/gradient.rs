//! Sketch: horizontal gray gradient (0..=127) scrolling across the canvas.
//! One 1px-wide rect per column, fill level mapped from the x position.
//!
//! Run with: cargo run --example gradient
//! Writes gradient-1.gif (128x128, 60 frames at 15 fps).

use hipparchia::prelude::*;

#[derive(Default)]
struct Gradient;

impl Sketch for Gradient {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0); // preview window: 512x512 (GIF stays 128x128)
        dur(60); // stop after 60 frames
        save_gif(15, 60, GifMode::EveryFrame); // -> gradient-1.gif
    }

    fn draw(&mut self) {
        no_stroke();
        let offset = frame_count() as u32 % width();
        for x in 0..width() {
            let level =
                map(((x + offset) % width()) as f32, 0.0, width() as f32, 0.0, 127.0) as u8;
            fill(level);
            rect(x as f32, 0.0, 1.0, height() as f32);
        }
    }
}

sketch!(Gradient);
