//! Demo for `mouse_y`: a horizontal line + dot track the cursor's Y position.
//! In the live window the line follows the mouse; headless GIF runs keep
//! mouse_y at 0.0 (no window), so the line sits on the top edge.
//! Run: cargo run --example ref_mouse_y -> ref_mouse_y-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefMouseY;
impl Sketch for RefMouseY {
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
        line(0.0, mouse_y(), width() as f32, mouse_y()); // horizontal line at mouse_y
        fill(0);
        circle(width() as f32 / 2.0, mouse_y(), 6.0); // dot on the line
    }
}
sketch!(RefMouseY);
