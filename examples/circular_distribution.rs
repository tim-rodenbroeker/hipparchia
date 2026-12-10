//! Port of "Circular Distribution" (Mastering the For-Loop), example 1:
//! 24 ellipses arranged on a circle, rotated via push/rotate/pop.
//!
//! Run with: cargo run --example circular_distribution
//! Writes circular_distribution-1.gif (128x128, 60 frames at 15 fps).
//!
//! Porting notes (framework constraints):
//! - size(900, 900) is clamped to MAX_SIZE (128) for canvas + GIF; zoom(900/128)
//!   enlarges only the preview window — the GIF stays 128x128
//! - radius 300 and ellipse size 70 are scaled by 128/900 (canvas coordinates)
//! - radians(i * step) -> (i * step).to_radians(); the whole ring additionally
//!   rotates by frame_count so the GIF shows movement
//! - fill(#f1f1f1) -> gray level 120, background(0) -> gray level 0
//! - dur(60) stops the sketch after 60 frames; save_gif(15, 60, GifMode::EveryFrame) records them

use hipparchia::prelude::*;

#[derive(Default)]
struct CircularDistribution;

impl Sketch for CircularDistribution {
    fn setup(&mut self) {
        size(900, 900); // canvas/GIF clamped to 128x128
        zoom(900.0 / MAX_SIZE as f32); // window: 900x900 preview
        dur(60); // stop after 60 frames
        save_gif(15, 60, GifMode::EveryFrame); // -> circular_distribution-1.gif
    }

    fn draw(&mut self) {
        let s = MAX_SIZE as f32 / 900.0; // 900px original -> 128px canvas

        background(0); // black

        let amount = 24.0;
        let step = 360.0 / amount;

        push();
        translate(width() as f32 / 2.0, height() as f32 / 2.0);
        no_stroke();

        for i in 0..24 {
            fill(120); // #f1f1f1 as gray level
            push();
            // radians(i * step), plus frame_count for the animation
            rotate((i as f32 * step + frame_count() as f32).to_radians());
            ellipse(0.0, 300.0 * s, 70.0 * s, 70.0 * s);
            pop();
        }
        pop();
    }
}

sketch!(CircularDistribution);
