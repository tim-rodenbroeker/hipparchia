//! Sketch: moving rectangle recorded as an animated GIF.
//! Run with: cargo run --example save_gif
//! Writes sketch.gif (90 frames at 30 fps = 3 s) into the working directory.

use hipparchia::prelude::*;

#[derive(Default)]
struct SaveGif;

impl Sketch for SaveGif {
    fn setup(&mut self) {
        size(128, 128);
        save_gif(30, 90, GifMode::EveryFrame);
    }

    fn draw(&mut self) {
        background(12);

        // move the rectangle left-to-right, mapped from the frame counter
        // onto the drawable x range
        let x = map(frame_count() as f32, 1.0, 90.0, 8.0, width() as f32 - 24.0);

        fill(100);
        stroke(127);
        rect(x, 44.0, 16.0, 16.0);

        // stop the sketch once the GIF recording is finished
        if frame_count() > 1 && !is_recording_gif() {
            exit();
        }
    }
}

sketch!(SaveGif);
