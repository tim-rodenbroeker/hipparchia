//! Port of "Two-dimensional distribution (Examples)" (Mastering the
//! For-Loop), "Using Modulo-Operations": a grid where every 7th tile gets a
//! circle and every 6th a rotating rect; colors and tile count switch every
//! 30 frames.
//!
//! Run with: cargo run --example grid_modulo
//! Writes grid_modulo-1.gif (128x128, 90 frames at 15 fps).
//!
//! Porting notes (framework constraints):
//! - size(900, 900) is clamped to MAX_SIZE (128) for canvas + GIF; zoom(900/128)
//!   enlarges only the preview window — the GIF stays 128x128
//! - the Processing globals (switchColors, tilesX) become fields of the
//!   sketch struct, since draw() gets &mut self
//! - int(random(3, random(30))) -> random_range(3.0, 30.0) as i32
//! - rectMode(CENTER) -> rect_mode(RectMode::Center) in setup
//! - colors #f1f1f1 / #000000 -> gray levels 120 / 0
//! - dur(90) stops the sketch after 90 frames; save_gif(15, 90, GifMode::EveryFrame) records them

use hipparchia::prelude::*;

#[derive(Default)]
struct GridModulo {
    switch_colors: bool,
    tiles_x: i32,
}

impl Sketch for GridModulo {
    fn setup(&mut self) {
        size(900, 900); // canvas/GIF clamped to 128x128
        zoom(900.0 / MAX_SIZE as f32); // window: 900x900 preview
        rect_mode(RectMode::Center); // rectMode(CENTER)
        self.switch_colors = true; // switchColors = !switchColors (was false)
        self.tiles_x = random_range(3.0, 30.0) as i32; // int(random(3, random(30)))
        dur(90); // stop after 90 frames
        save_gif(15, 90, GifMode::EveryFrame); // -> grid_modulo-1.gif
    }

    fn draw(&mut self) {
        if frame_count().is_multiple_of(30) {
            self.switch_colors = !self.switch_colors;
            self.tiles_x = random_range(3.0, 20.0) as i32; // int(random(3, 20))
        }

        // fg/bg swap between black-on-white and white-on-black
        let (fg, bg) = if self.switch_colors {
            (0, 120)
        } else {
            (120, 0)
        };

        background(bg);
        fill(fg);
        no_stroke();

        let mut counter = 0;
        let tiles_y = self.tiles_x;
        let tile_w = width() as f32 / self.tiles_x as f32;
        let tile_h = height() as f32 / tiles_y as f32;

        push();
        translate(tile_w / 2.0, tile_h / 2.0);
        for x in 0..self.tiles_x {
            for y in 0..tiles_y {
                if counter % 7 == 0 {
                    push();
                    translate(x as f32 * tile_w, y as f32 * tile_h);
                    ellipse(0.0, 0.0, tile_w / 2.0, tile_h / 2.0);
                    pop();
                }
                if counter % 6 == 0 {
                    push();
                    translate(x as f32 * tile_w, y as f32 * tile_h);
                    rotate((frame_count() as f32 * 2.0).to_radians());
                    rect(0.0, 0.0, tile_w * 4.0, tile_h / 8.0); // centered via rect_mode
                    pop();
                }
                counter += 1;
            }
        }
        pop();
    }
}

sketch!(GridModulo);
