//! Remix of a Processing tiles-fill sketch (frameRate 2): tilesX grows with
//! frameCount, 555 rects snake across the canvas in rows. 900 -> 128,
//! #ffffff -> gray 127, stroke #FFFFFF -> stroke(127), weight 2 -> 1.0.
//! Run: cargo run --example tiles_fill -> tiles_fill-1.gif (128x128, 120 frames @ 2 fps)
use hipparchia::prelude::*;

#[derive(Default)]
struct TilesFill;

impl Sketch for TilesFill {
    fn setup(&mut self) {
        size(128, 128); // was size(900, 900)
        dur(120);
        save_gif(2, 120, GifMode::EveryFrame); // frameRate(2)
    }
    fn draw(&mut self) {
        background(127); // #ffffff
        fill(0);
        stroke(127); // #FFFFFF
        stroke_weight(1.0); // was 2 — too chunky at 128px

        let elements = 555usize;
        let tiles_x = frame_count() as usize + 1; // grows every frame
        let tile_w = width() as f32 / tiles_x as f32;
        let tiles_y = elements / tiles_x + 1;
        let tile_h = height() as f32 / tiles_y as f32;

        let mut y = 0usize;
        for x in 0..elements {
            let pos_x = (x % tiles_x) as f32 * tile_w;
            let pos_y = y as f32 * tile_h;
            rect(pos_x, pos_y, tile_w, tile_h);
            if (x + 1) % tiles_x == 0 {
                y += 1;
            }
        }
    }
}

sketch!(TilesFill);
