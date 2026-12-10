//! Custom functions: plain Rust functions outside the Sketch impl can draw too —
//! just call drawing functions directly. Here `star()` draws a cross at (x, y, r).
//! Run: cargo run --example custom_functions -> custom_functions-1.gif (128x128, 60 frames @ 15 fps)
use hipparchia::prelude::*;

fn star(x: f32, y: f32, r: f32) {
    line(x - r, y, x + r, y);
    line(x, y - r, x, y + r);
}

#[derive(Default)]
struct CustomFunctions;

impl Sketch for CustomFunctions {
    fn setup(&mut self) {
        size(128, 128);
        dur(60);
        save_gif(15, 60, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_fill();
        stroke(0);
        for i in 0..5 {
            let x = 16.0 + i as f32 * 24.0;
            // pulsing radius: sin() in degrees, abs() keeps it positive
            let r = 4.0 + sin(frame_count() as f32 * 6.0 + i as f32 * 30.0).abs() * 6.0;
            star(x, 64.0, r);
        }
    }
}

sketch!(CustomFunctions);
