---
title: "Boilerplates"
description: "Starter sketches to copy into examples/my_sketch.rs: minimal, GIF recording, state, mouse, image. All compile as-is."
---

Copy one of these into `examples/my_sketch.rs` and run it:

```bash
cargo run --example my_sketch
```

## Minimal

Window only — `setup()` once, `draw()` per frame:

```rust
use hipparchia::prelude::*;

#[derive(Default)]
struct MySketch;

impl Sketch for MySketch {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0); // preview window 512x512, canvas stays 128x128
    }

    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        circle(64.0, 64.0, 32.0);
    }
}

sketch!(MySketch);
```

## GIF recording

`dur(n)` stops the sketch automatically after n frames; `save_gif` writes
`<sketch>-1.gif` (128x128):

```rust
use hipparchia::prelude::*;

#[derive(Default)]
struct MySketch;

impl Sketch for MySketch {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0);
        dur(60); // stop automatically after 60 frames
        save_gif(15, 60, GifMode::EveryFrame); // -> my_sketch-1.gif
    }

    fn draw(&mut self) {
        background(120);
        no_stroke();
        fill(0);
        let x = map(frame_count() as f32, 1.0, 60.0, 8.0, 120.0);
        circle(x, 64.0, 16.0);
    }
}

sketch!(MySketch);
```

## With state

Put sketch state in struct fields (`#[derive(Default)]`) and initialize them in `setup`:

```rust
use hipparchia::prelude::*;

#[derive(Default)]
struct MySketch {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

impl Sketch for MySketch {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0);
        dur(120);
        save_gif(15, 120, GifMode::EveryFrame);
        self.x = 20.0;
        self.y = 64.0;
        self.vx = 2.0;
        self.vy = 1.5;
    }

    fn draw(&mut self) {
        self.x += self.vx;
        self.y += self.vy;
        if self.x < 8.0 || self.x > 120.0 { self.vx = -self.vx; }
        if self.y < 8.0 || self.y > 120.0 { self.vy = -self.vy; }
        background(120);
        no_stroke();
        fill(0);
        circle(self.x, self.y, 16.0);
    }
}

sketch!(MySketch);
```

## Mouse interaction

`mouse_x()` / `mouse_y()` return canvas coordinates, `mouse_pressed()` is true while a
button is held. `highlight(color)` fills one of the six spot colors — here blue `#0000ff`, locked on the first call:

```rust
use hipparchia::prelude::*;

#[derive(Default)]
struct MySketch;

impl Sketch for MySketch {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0);
    }

    fn draw(&mut self) {
        background(120);
        no_stroke();
        if mouse_pressed() {
            fill(0);
        } else {
            highlight(HighlightColor::Blue); // #0000ff spot color — locked on the first call
        }
        circle(mouse_x(), mouse_y(), 24.0);
    }
}

sketch!(MySketch);
```

## Image

`image(path, x, y)` draws an image file (PNG/JPG/GIF/...), converted to
grayscale. Put the file next to the sketch and run from the repo root:

```rust
use hipparchia::prelude::*;

#[derive(Default)]
struct MySketch;

impl Sketch for MySketch {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0);
        dur(30);
        save_gif(15, 30, GifMode::EveryFrame);
        image("photo.png", 0.0, 0.0); // images are rendered in grayscale
    }

    fn draw(&mut self) {
        background(127);
        // draw the image again, animated position
        image("photo.png", frame_count() as f32, 0.0);
    }
}

sketch!(MySketch);
```
