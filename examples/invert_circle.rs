//! Remix of a Processing invert sketch: FG/BG swap every 90 frames and the
//! centered circle grows/shrinks. 900x900 -> 128x128, #F1F1F1 -> gray 120,
//! #000000 -> gray 0, diameter 600 -> 85 (scaled), step 4 -> 0.6.
//! Run: cargo run --example invert_circle -> invert_circle-1.gif (128x128, 180 frames @ 15 fps)
use hipparchia::prelude::*;

#[derive(Default)]
struct InvertCircle {
    invert: bool,
    diameter: f32,
}

impl Sketch for InvertCircle {
    fn setup(&mut self) {
        size(128, 128); // was size(900, 900)
        dur(180); // two invert toggles (every 90 frames)
        save_gif(15, 180, GifMode::EveryFrame);
        self.invert = false;
        self.diameter = 600.0 * 128.0 / 900.0; // 85.3
    }
    fn draw(&mut self) {
        if frame_count().is_multiple_of(90) {
            self.invert = !self.invert;
        }
        let (fg, bg) = if self.invert { (120u8, 0u8) } else { (0u8, 120u8) };
        self.diameter += if self.invert { 0.6 } else { -0.6 }; // 4 * 128/900
        background(bg);
        fill(fg);
        no_stroke();
        circle(width() as f32 / 2.0, height() as f32 / 2.0, self.diameter);
    }
}

sketch!(InvertCircle);
