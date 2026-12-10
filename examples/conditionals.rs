//! Conditionals: if/else picks what to draw — the circle switches side halfway
//! through, and a small square blinks every 20 frames.
//! Run: cargo run --example conditionals -> conditionals-1.gif (128x128, 60 frames @ 15 fps)
use hipparchia::prelude::*;

#[derive(Default)]
struct Conditionals;

impl Sketch for Conditionals {
    fn setup(&mut self) {
        size(128, 128);
        dur(60);
        save_gif(15, 60, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        let cx = width() as f32 / 2.0;
        let cy = height() as f32 / 2.0;
        if frame_count() < 30 {
            fill(0); // first half: black, left
            circle(cx - 24.0, cy, 24.0);
        } else {
            fill(100); // second half: gray, right
            circle(cx + 24.0, cy, 24.0);
        }
        if frame_count() % 20 < 10 {
            fill(127); // blink: visible only in the first half of each 20 frames
            rect(cx - 4.0, 8.0, 8.0, 8.0);
        }
    }
}

sketch!(Conditionals);
