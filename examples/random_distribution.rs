//! Port of "Random Distribution" (Mastering the For-Loop): each frame draws
//! 10 ellipses at random positions on a black background.
//!
//! Run with: cargo run --example random_distribution
//! Writes random_distribution-1.gif (128x128, 60 frames at 15 fps).
//!
//! Porting notes (framework constraints):
//! - size(900, 900) is clamped to MAX_SIZE (128) for canvas + GIF; zoom(900/128)
//!   enlarges only the preview window — the GIF stays 128x128
//! - drawing happens in canvas coordinates (128), so the 50px ellipse size is
//!   scaled by 128/900 to keep the composition proportional
//! - background(0) -> gray level 0; the default fill (white, 127) and 1px black
//!   stroke match the Processing defaults, so no fill/stroke calls are needed
//! - dur(60) stops the sketch after 60 frames; save_gif(15, 60, GifMode::EveryFrame) records them

use hipparchia::prelude::*;

#[derive(Default)]
struct RandomDistribution;

impl Sketch for RandomDistribution {
    fn setup(&mut self) {
        size(900, 900); // canvas/GIF clamped to 128x128
        zoom(900.0 / MAX_SIZE as f32); // window: 900x900 preview
        dur(60); // stop the sketch after 60 frames
        save_gif(15, 60, GifMode::EveryFrame); // -> random_distribution-1.gif
    }

    fn draw(&mut self) {
        let s = MAX_SIZE as f32 / 900.0; // 900px original -> 128px canvas

        background(0); // black

        // for (int i = 0; i < 10; i++) { ellipse(random(width), random(height), 50, 50); }
        for _ in 0..10 {
            ellipse(
                random_max(width() as f32),
                random_max(height() as f32),
                50.0 * s, // ellipse width
                50.0 * s, // ellipse height
            );
        }
    }
}

sketch!(RandomDistribution);
