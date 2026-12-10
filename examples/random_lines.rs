//! Port of a Processing sketch: each frame draws a random filled circle plus
//! two random lines with different stroke weights.
//!
//! Run with: cargo run --example random_lines
//! Writes sketch.gif (60 frames at 2 fps) into the working directory.
//!
//! Porting notes (framework constraints):
//! - size(900, 900) is clamped to MAX_SIZE (128) for canvas + GIF; zoom(900/128)
//!   enlarges only the preview window to 900x900 — the GIF stays 128x128
//! - drawing happens in canvas coordinates (128), so sizes are scaled by
//!   128/900 to keep the composition proportional
//! - color #f1f1f1 -> gray level 120, #000000 -> gray level 0
//! - strokeCap(RECT) is the only cap style (`StrokeCap::Rect`, the default
//!   behavior of `line`)
//! - saveFrame("out/####.png") becomes save_gif: frameRate(2) maps to
//!   save_gif(2, 60, GifMode::EveryFrame), each draw() call is one GIF frame

use hipparchia::prelude::*;

#[derive(Default)]
struct RandomLines;

impl Sketch for RandomLines {
    fn setup(&mut self) {
        size(900, 900); // canvas/GIF clamped to 128x128
        zoom(900.0 / MAX_SIZE as f32); // window: 900x900 preview
        stroke_cap(StrokeCap::Rect);
        dur(60); // stop after 60 frames
        save_gif(2, 60, GifMode::EveryFrame); // frameRate(2): 2 fps, 60 frames = 30 s
    }

    fn draw(&mut self) {
        let s = MAX_SIZE as f32 / 900.0; // 900px original -> 128px canvas

        background(120); // #f1f1f1 as gray level

        // circle (fill only)
        let x = random_max(width() as f32);
        let y = random_max(height() as f32);
        let diameter = random_range(50.0, 300.0) * s;
        no_stroke();
        fill(0); // #000000 as gray level
        circle(x, y, diameter);

        // line 1: thin
        let x1 = random_max(width() as f32);
        let y1 = random_max(height() as f32);
        let x2 = random_max(width() as f32);
        let y2 = random_max(height() as f32);
        stroke(0);
        stroke_weight(5.0 * s);
        line(x1, y1, x2, y2);

        // line 2: very thick
        let lx1 = random_max(width() as f32);
        let ly1 = random_max(height() as f32);
        let lx2 = random_max(width() as f32);
        let ly2 = random_max(height() as f32);
        stroke(0);
        stroke_weight(150.0 * s);
        line(lx1, ly1, lx2, ly2);

        // saveFrame("out/####.png") -> one GIF frame per draw() call
    }
}

sketch!(RandomLines);
