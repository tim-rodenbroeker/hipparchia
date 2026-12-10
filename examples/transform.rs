//! Sketch: rotating square around the canvas center + a moving scaled square.
//! Run with: cargo run --example transform
//! Writes transform-1.gif (128x128, 90 frames at 30 fps).

use hipparchia::prelude::*;

#[derive(Default)]
struct Transform;

impl Sketch for Transform {
    fn setup(&mut self) {
        size(128, 128);
        dur(90); // stop after 90 frames
        save_gif(30, 90, GifMode::EveryFrame); // -> transform-1.gif
    }

    fn draw(&mut self) {
        background(12);
        fill(100);
        stroke(127);

        // rotating square around the center
        push();
        translate(width() as f32 / 2.0, height() as f32 / 2.0);
        rotate(frame_count() as f32 * 0.05);
        rect(-20.0, -20.0, 40.0, 40.0);
        pop();

        // moving, uniformly scaled square
        push();
        translate(20.0 + (frame_count() as f32 * 0.8) % 88.0, 100.0);
        scale_uniform(0.5);
        rect(-15.0, -15.0, 30.0, 30.0);
        pop();
    }
}

sketch!(Transform);
