//! Demo for `ellipse_mode`: same anchor, interpreted as Center, Radius, Corner, Corners.
//! Run: cargo run --example ref_ellipse_mode -> ref_ellipse_mode-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefEllipseMode;
impl Sketch for RefEllipseMode {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let pts = [(32.0, 32.0), (96.0, 32.0), (32.0, 96.0), (96.0, 96.0)];
        ellipse_mode(EllipseMode::Center);
        ellipse(pts[0].0, pts[0].1, 24.0, 24.0);
        ellipse_mode(EllipseMode::Radius);
        ellipse(pts[1].0, pts[1].1, 12.0, 12.0);
        ellipse_mode(EllipseMode::Corner);
        ellipse(pts[2].0, pts[2].1, 24.0, 24.0);
        ellipse_mode(EllipseMode::Corners);
        ellipse(pts[3].0, pts[3].1, pts[3].0 + 24.0, pts[3].1 + 24.0);
        fill(127);
        for p in pts {
            circle(p.0, p.1, 3.0);
        }
    }
}
sketch!(RefEllipseMode);
