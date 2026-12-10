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
