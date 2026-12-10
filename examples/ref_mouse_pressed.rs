//! Demo for `mouse_pressed`: the circle at the cursor is black while a mouse
//! button is held, gray otherwise. Headless GIF runs have no window, so
//! mouse_pressed stays false and the circle sits gray at (0, 0).
//! Run: cargo run --example ref_mouse_pressed -> ref_mouse_pressed-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefMousePressed;
impl Sketch for RefMousePressed {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        if mouse_pressed() {
            fill(0);
        } else {
            fill(100);
        }
        circle(mouse_x(), mouse_y(), 20.0);
    }
}
sketch!(RefMousePressed);
