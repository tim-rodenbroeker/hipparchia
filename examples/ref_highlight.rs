//! Demo for `highlight`: the six HighlightColor spot colors are the only
//! non-gray exception colors (this sketch locks in blue #0000ff).
//! Run: cargo run --example ref_highlight -> ref_highlight-1.gif (128x128, 30 frames @ 15 fps)
use hipparchia::prelude::*;
#[derive(Default)]
struct RefHighlight;
impl Sketch for RefHighlight {
    fn setup(&mut self) {
        size(128, 128);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
    }
    fn draw(&mut self) {
        background(120);
        no_stroke();
        highlight(HighlightColor::Blue); // #0000ff — locked once; also Red, Green, Yellow, Magenta, Cyan
        rect(24.0, 24.0, 80.0, 80.0);
        fill(0); // back to a gray level
        circle(64.0, 64.0, 24.0);
    }
}
sketch!(RefHighlight);
