//! Demo for `ellipse`: ellipses with different widths/heights (default mode Center).
//! Run: cargo run --example ref_ellipse -> ref_ellipse-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefEllipse;
impl Sketch for RefEllipse {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(0);
        no_stroke();
        fill(127);
        let w = 20.0 + frame_count() as f32 * 3.0;
        ellipse(40.0, 64.0, w.min(70.0), 40.0);
        fill(60);
        ellipse(92.0, 64.0, 50.0, 70.0 - w.min(70.0) + 20.0);
    }
}
sketch!(RefEllipse);
