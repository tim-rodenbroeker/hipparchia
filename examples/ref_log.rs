//! Demo for `log`: prints once (frame_count() == 1) while the bar animates.
//! Run: cargo run --example ref_log -> ref_log-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefLog;
impl Sketch for RefLog {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let w = map(frame_count() as f32, 1.0, 30.0, 0.0, width() as f32);
        rect(0.0, 60.0, w, 8.0);
        if frame_count() == 1 {
            log(format!("hello from hipparchia (canvas {}x{})", width(), height()));
        }
    }
}
sketch!(RefLog);
