//! Remix of a Processing image-tiles wave sketch: each tile samples the
//! brightness of the image (examples/img/hipparchia.png) at its position and
//! draws a rect sized by it, displaced by a tan() wave; every 90 frames the
//! tile counts/intensities/magnitude are randomized. The sketch reads the
//! pixels itself via the image crate (examples can use package deps); the
//! framework's image() renders grayscale. 900 -> 128; tiles capped at 60 so
//! it stays renderable. tan() takes degrees here, so expr * 180/pi mimics
//! tan(radians(expr)).
//! Run: cargo run --example image_wave -> image_wave-1.gif (128x128, 180 frames @ 15 fps)
use hipparchia::prelude::*;

#[derive(Default)]
struct ImageWave {
    img: ::image::RgbaImage,
    tiles_x: f32,
    tiles_y: f32,
    wx_ix: f32,
    wx_iy: f32,
    wy_ix: f32,
    wy_iy: f32,
    magnitude: f32,
}

impl Sketch for ImageWave {
    fn setup(&mut self) {
        size(128, 128); // was size(900, 900)
        dur(180); // two randomizations (every 90 frames)
        save_gif(15, 180, GifMode::EveryFrame);
        self.img = ::image::open("examples/img/hipparchia.png").unwrap().to_rgba8();
        self.tiles_x = 90.0 * 128.0 / 900.0; // 12.8
        self.tiles_y = 90.0 * 128.0 / 900.0;
        self.wx_ix = 1.0;
        self.wx_iy = 1.0;
        self.wy_ix = 1.0;
        self.wy_iy = 1.0;
        self.magnitude = 100.0 * 128.0 / 900.0; // 14.2
    }
    fn draw(&mut self) {
        background(120); // #f1f1f1
        no_stroke();
        fill(0);
        let tile_w = width() as f32 / self.tiles_x;
        let tile_h = height() as f32 / self.tiles_y;
        for x in 0..self.tiles_x as usize {
            for y in 0..self.tiles_y as usize {
                // clamp to the IMAGE size, not the canvas (img may be smaller)
                let px = ((x as f32 * tile_w) as u32).min(self.img.width() - 1);
                let py = ((y as f32 * tile_h) as u32).min(self.img.height() - 1);
                let p = self.img.get_pixel(px, py);
                let b = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32; // brightness()
                let s = map(b, 0.0, 255.0, tile_w, 0.0);
                let fx = frame_count() as f32;
                let wave_x = map(
                    tan((fx + x as f32 * self.wx_ix + y as f32 * self.wx_iy) * 57.2958),
                    -1.0,
                    1.0,
                    -self.magnitude,
                    self.magnitude,
                );
                let wave_y = map(
                    tan((fx + 90.0 + x as f32 * self.wy_ix + y as f32 * self.wy_iy) * 57.2958),
                    -1.0,
                    1.0,
                    -self.magnitude,
                    self.magnitude,
                );
                push();
                translate(x as f32 * tile_w + wave_x, y as f32 * tile_h + wave_y);
                rect(0.0, 0.0, s, s);
                pop();
            }
        }
        if frame_count().is_multiple_of(90) {
            self.tiles_x = random_range(10.0, 60.0); // capped (was 10..300)
            self.tiles_y = random_range(10.0, 60.0);
            self.wx_ix = random_range(0.0, 2.0);
            self.wx_iy = random_range(0.0, 2.0);
            self.wy_ix = random_range(0.0, 2.0);
            self.wy_iy = random_range(0.0, 2.0);
            self.magnitude = random_range(10.0, 250.0) * 128.0 / 900.0;
        }
    }
}

sketch!(ImageWave);
