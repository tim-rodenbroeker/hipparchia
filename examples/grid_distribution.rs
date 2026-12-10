//! Port of "Two-dimensional distribution" (Mastering the For-Loop): a grid of
//! ellipses drawn with nested for-loops.
//!
//! Run with: cargo run --example grid_distribution
//! Writes grid_distribution-1.gif (128x128, 60 frames at 15 fps).
//!
//! Porting notes (framework constraints):
//! - size(900, 900) is clamped to MAX_SIZE (128) for canvas + GIF; zoom(900/128)
//!   enlarges only the preview window — the GIF stays 128x128
//! - tilesX = mouseX/10 and tilesY = mouseY/10 have no mouse in a GIF export,
//!   so the tile count is animated via frame_count (cycles 3..=12)
//! - fill(#f1f1f1) -> gray level 120, background(0) -> gray level 0
//! - dur(60) stops the sketch after 60 frames; save_gif(15, 60, GifMode::EveryFrame) records them

use hipparchia::prelude::*;

#[derive(Default)]
struct GridDistribution;

impl Sketch for GridDistribution {
    fn setup(&mut self) {
        size(900, 900); // canvas/GIF clamped to 128x128
        zoom(900.0 / MAX_SIZE as f32); // window: 900x900 preview
        dur(60); // stop after 60 frames
        save_gif(15, 60, GifMode::EveryFrame); // -> grid_distribution-1.gif
    }

    fn draw(&mut self) {
        background(0); // black
        no_stroke();
        fill(120); // #f1f1f1 as gray level

        // float tilesX = mouseX/10 -> animated via frame_count
        let tiles_x = 3.0 + ((frame_count() / 6) % 10) as f32;
        let tiles_y = tiles_x;

        let tile_w = width() as f32 / tiles_x;
        let tile_h = height() as f32 / tiles_y;

        push();
        translate(tile_w / 2.0, tile_h / 2.0);
        for x in 0..tiles_x as i32 {
            for y in 0..tiles_y as i32 {
                ellipse(
                    x as f32 * tile_w,
                    y as f32 * tile_h,
                    tile_w * 0.9,
                    tile_h * 0.9,
                );
            }
        }
        pop();
    }
}

sketch!(GridDistribution);
