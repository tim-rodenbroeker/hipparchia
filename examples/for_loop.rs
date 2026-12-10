//! For loops: nested loops draw an 8x8 grid; the gray level of each cell is a
//! sine wave over (row, col, frame_count) — sin() takes degrees.
//! Run: cargo run --example for_loop -> for_loop-1.gif (128x128, 60 frames @ 15 fps)
use hipparchia::prelude::*;

#[derive(Default)]
struct ForLoop;

impl Sketch for ForLoop {
    fn setup(&mut self) {
        size(128, 128);
        dur(60);
        save_gif(15, 60, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        let cell = 16.0;
        for row in 0..8 {
            for col in 0..8 {
                let wave = sin((row * 8 + col) as f32 * 4.0 + frame_count() as f32 * 3.0);
                let g = map(wave, -1.0, 1.0, 0.0, 127.0) as u8;
                fill(g);
                rect(col as f32 * cell, row as f32 * cell, cell - 2.0, cell - 2.0);
            }
        }
    }
}

sketch!(ForLoop);
