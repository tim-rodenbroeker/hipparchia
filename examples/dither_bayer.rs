//! Sketch: same gradient + circle as `dither`, but with Bayer ordered dithering
//! to 4 gray levels. Run with: cargo run --example dither_bayer

use hipparchia::prelude::*;

#[derive(Default)]
struct BayerDemo;

impl Sketch for BayerDemo {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0);
        dither(DitherAlgorithm::Bayer, 4); // quantize to 4 gray levels
        dur(30); // stop automatically after the recorded frames
        save_gif(15, 30, GifMode::EveryFrame);
    }

    fn draw(&mut self) {
        no_stroke();
        for y in 0..height() {
            let level = map(y as f32, 0.0, height() as f32, 0.0, 127.0) as u8;
            fill(level);
            rect(0.0, y as f32, width() as f32, 1.0);
        }

        let x = map(frame_count() as f32, 1.0, 30.0, 10.0, 118.0);
        fill(127);
        circle(x, 64.0, 30.0);
    }
}

sketch!(BayerDemo);
