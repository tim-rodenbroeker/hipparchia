//! Variables: sketch state (position + velocity) lives in the struct fields and
//! is updated every frame — a ball bouncing off the canvas edges.
//! Run: cargo run --example variables -> variables-1.gif (128x128, 60 frames @ 15 fps)
use hipparchia::prelude::*;

#[derive(Default)]
struct Variables {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

impl Sketch for Variables {
    fn setup(&mut self) {
        size(128, 128);
        dur(60);
        save_gif(15, 60, GifMode::EveryFrame);
        self.x = 20.0;
        self.y = 64.0;
        self.vx = 2.0;
        self.vy = 1.5;
    }
    fn draw(&mut self) {
        background(120);
        // update state: move, bounce at the edges
        self.x += self.vx;
        self.y += self.vy;
        if self.x < 8.0 || self.x > width() as f32 - 8.0 {
            self.vx = -self.vx;
        }
        if self.y < 8.0 || self.y > height() as f32 - 8.0 {
            self.vy = -self.vy;
        }
        // draw with the current state
        no_stroke();
        fill(0);
        circle(self.x, self.y, 16.0);
    }
}

sketch!(Variables);
