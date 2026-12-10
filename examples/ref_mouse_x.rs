//! Demo for `mouse_x`: a vertical line + dot track the cursor's X position.
//! In the live window the line follows the mouse; headless GIF runs keep
//! mouse_x at 0.0 (no window), so the line sits on the left edge.
//! Run: cargo run --example ref_mouse_x -> ref_mouse_x-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefMouseX;
impl Sketch for RefMouseX {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_fill();
        stroke(0);
        stroke_weight(1.0);
        line(mouse_x(), 0.0, mouse_x(), height() as f32); // vertical line at mouse_x
        fill(0);
        circle(mouse_x(), height() as f32 / 2.0, 6.0); // dot on the line
    }
}
sketch!(RefMouseX);
