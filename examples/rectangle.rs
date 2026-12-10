//! Sketch: draws a rectangle, recorded as an animated GIF.
//! Run with: cargo run --example rectangle
//! Writes rectangle-1.gif (128x128, 30 frames at 15 fps).

use hipparchia::prelude::*;

#[derive(Default)]
struct Rectangle;

impl Sketch for Rectangle {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0); // preview window: 512x512 (GIF export stays 128x128)
        dur(30); // stop after 30 frames
        save_gif(15, 30, GifMode::EveryFrame); // -> rectangle-1.gif
    }

    fn draw(&mut self) {
        background(12); // gray level 12 (~black)

        fill(100); // fill gray level
        stroke(127); // stroke = white
        stroke_weight(2.0); // 2 px outline
        rect(20.0, 30.0, 60.0, 40.0);
    }
}

sketch!(Rectangle);
