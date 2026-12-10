//! Remix of a Processing 4-scene sketch: scene cycles every 90 frames —
//! 1 growing circle, 2 rotating bar, 3 three rotating stroked bars, 4 shrinking
//! square. 900x900 -> 128x128; the original's undefined rec(30, 360) helper is
//! remixed as a small fixed marker rect. push/pop keeps the translate from
//! accumulating (the original relied on that quirk).
//! Run: cargo run --example scenes -> scenes-1.gif (128x128, 360 frames @ 15 fps)
use hipparchia::prelude::*;

#[derive(Default)]
struct Scenes {
    scene: u8,
    diameter: f32,
}

impl Sketch for Scenes {
    fn setup(&mut self) {
        size(128, 128); // was size(900, 900)
        rect_mode(RectMode::Center); // rectMode(CENTER)
        dur(360); // 4 scenes x 90 frames
        save_gif(15, 360, GifMode::EveryFrame);
        self.scene = 1;
        self.diameter = 0.0;
    }
    fn draw(&mut self) {
        no_stroke();
        if frame_count().is_multiple_of(90) {
            self.scene = if self.scene < 4 { self.scene + 1 } else { 1 };
        }
        let bar_w = 100.0 * 128.0 / 900.0; // 14.2
        let bar_h = 800.0 * 128.0 / 900.0; // 113.8
        match self.scene {
            1 => {
                self.diameter += 8.0 * 128.0 / 900.0; // 1.1
                background(0);
                fill(120);
                circle(width() as f32 / 2.0, height() as f32 / 2.0, self.diameter);
            }
            2 => {
                background(120);
                fill(0);
                push();
                translate(width() as f32 / 2.0, height() as f32 / 2.0);
                rotate((frame_count() as f32).to_radians()); // rotate(radians(frameCount))
                rect(0.0, 0.0, bar_w, bar_h);
                pop();
            }
            3 => {
                background(0);
                no_fill();
                stroke(120);
                stroke_weight(15.0 * 128.0 / 900.0); // 2.1
                push();
                translate(width() as f32 / 2.0, height() as f32 / 2.0);
                for i in 0..3 {
                    rotate((frame_count() as f32 + (i * i) as f32).to_radians());
                    rect(0.0, 0.0, bar_w, bar_h);
                }
                pop();
            }
            _ => {
                self.diameter -= 8.0 * 128.0 / 900.0;
                background(120);
                fill(0);
                push();
                translate(width() as f32 / 2.0, height() as f32 / 2.0);
                rotate((frame_count() as f32).to_radians());
                rect(0.0, 0.0, self.diameter, self.diameter);
                pop();
            }
        }
        // rec(30, 360) was undefined in the original — marker rect, scaled
        no_stroke();
        fill(0);
        rect(30.0 * 128.0 / 900.0, 360.0 * 128.0 / 900.0, 6.0, 6.0);
    }
}

sketch!(Scenes);
