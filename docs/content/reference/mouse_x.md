---
category: "Input"
example_gif: "/gifs/ref/mouse_x.gif"
title: "mouse_x"
description: "Return the mouse cursor X in canvas coordinates (0..=width), updated live in the window. Starts at 0.0; headless GIF runs have no window, so it stays 0.0."
returns: "f32"
---

Call `mouse_x()` inside `draw()`:

```rust
circle(mouse_x(), mouse_y(), 16.0);
```

- Origin `(0.0, 0.0)` is the top-left of the canvas (`x` right, `y` down), in canvas pixels (`0.0..=width`), independent of window size, zoom, DPI, or letterboxing.
- Always raw canvas coordinates: unaffected by transforms (`translate`, rotation, `scale`, `push`/`pop`), so account for active transforms yourself.
- Starts at `0.0` until the pointer first enters the canvas, holds its last clamped position when leaving and across restarts, and stays `0.0` in headless GIF runs.
