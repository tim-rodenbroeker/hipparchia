---
title: "Getting Started"
description: "Start writing Hipparchia sketches with the standalone Hipparchia Editor or run them with cargo."
---

## Option 1: Hipparchia Editor (easiest)

The fastest way to start is the standalone **Hipparchia Editor** — it bundles its own Rust toolchain, so you do not need to install Rust separately.

1. Download the installer for macOS, Windows, or Linux from [GitHub release v0.1.0](https://github.com/timrodenbroeker/hipparchia/releases/tag/v0.1.0).
2. Open the app — it opens directly with a starter sketch.
3. Edit the code and press `Ctrl/Cmd+S` to compile and see the live preview update beside the editor.

See the [Editor](/editor/) page for per-platform install notes, the Explorer sidebar (templates and bundled examples), GIF export, and keyboard shortcuts.

## Option 2: Running with cargo

If you prefer your own editor and the command line:

- Install the Rust toolchain (`cargo`) via [rustup.rs](https://rustup.rs) (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`).
- You need a display with a WebGPU-capable graphics stack (Vulkan/GL; without a GPU, wgpu falls back to a software adapter such as Lavapipe).
- Clone the repository or download the source from [GitHub releases](https://github.com/timrodenbroeker/hipparchia/releases), then run an example:

```bash
cargo run --example rectangle
```

This opens the **sketch window** and shows the live canvas (a rectangle). The
window is just a preview — everything you draw also lands in a GIF if the
sketch asks for it.

More sketches: `cargo run --example save_gif`, `cargo run --example gradient`,
`cargo run --example random_lines` — see [Examples](/examples/).

## Your own sketch

A sketch is a `struct` implementing `hipparchia::Sketch` with `setup()` (called
once) and `draw()` (called once per frame):

```rust
use hipparchia::prelude::*;

struct MySketch;

impl Sketch for MySketch {
    fn setup(&mut self, h: &mut Context) {
        h.size(128, 128);   // canvas size (max 128x128)
        h.zoom(4.0);        // preview window 512x512, canvas stays 128x128
        h.dur(60);          // stop automatically after 60 frames
        h.save_gif(15, 60, GifMode::EveryFrame); // record 60 frames at 15 fps -> my_sketch-1.gif
    }

    fn draw(&mut self, h: &mut Context) {
        h.background(12);
        h.no_stroke();
        h.fill(100);
        // move a square across the canvas with the frame counter
        let x = map(h.frame_count as f32, 1.0, 60.0, 8.0, 104.0);
        h.rect(x, 54.0, 16.0, 20.0);
    }
}

fn main() {
    hipparchia::run(MySketch);
}
```

In the [Hipparchia Editor](/editor/), paste this into a new `.rs` sketch and
press `Ctrl/Cmd+S`. With `cargo`, save it as `examples/my_sketch.rs` (cargo
autodiscovers `examples/*.rs`, no `Cargo.toml` entry needed — see
[DEVELOPMENT.md](https://github.com/timrodenbroeker/hipparchia/blob/main/DEVELOPMENT.md)), then:

```bash
cargo run --example my_sketch
```

More starting points: the [Boilerplates](/boilerplates/) page (GIF recording,
state, mouse, image).

## Limits

These are the deliberate design constraints of the framework. They define what a Hipparchia sketch is.

### Size

- Canvas and exported GIF are at most 128 × 128 px (`hipparchia::MAX_SIZE`). `size(w, h)` is clamped to that.
- `zoom(factor)` scales only the preview window (canvas × factor, pixelated). It never changes the canvas or the GIF size.

### Color

- 128 gray levels: 0 (black) ..= 127 (white), via `hipparchia::GRAY_LEVELS`. `fill`/`stroke`/`background` take a single `u8` gray level; values above 127 are clamped. Two exceptions break the grayscale rule: `highlight(color)` fills one of the six spot colors (`HighlightColor`: `#ff0000`, `#00ff00`, `#0000ff`, `#ffff00`, `#ff00ff`, `#00ffff`) — chosen once per sketch, the first call locks the color — and `image()`/`image_size()` draw image files (PNG/JPG/GIF/…) converted to grayscale.
- Gray level `g` is rendered as intensity `g / 127`.
- `dither(algorithm, colors)` post-processes each frame and quantizes the canvas to `colors` gray levels (clamped to `2..=16`).

### Output

- GIF export only — there is no PNG or frame-sequence output. `save_gif(fps, frames, mode)` names the file after the sketch with a running suffix (`<sketch>-1.gif`, `<sketch>-2.gif`, …); `save_gif_to(path, fps, frames, mode)` uses an explicit path. `mode` is `GifMode::EveryFrame` (record every frame) or `GifMode::OnKey` (record a frame only when "s" is pressed in the window).
- A sketch runs until the window is closed, `h.exit()` is called, or the length set with `dur(frames)` in `setup` is reached.

All commands are documented in the [Reference](/reference/).
