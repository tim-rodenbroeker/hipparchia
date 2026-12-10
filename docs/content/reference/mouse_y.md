---
category: "Input"
example_gif: "/gifs/ref/mouse_y.gif"
title: "mouse_y"
description: "Return the mouse cursor Y in canvas coordinates (0..=height), updated live in the window. Starts at 0.0; headless GIF runs have no window, so it stays 0.0."
returns: "f32"
---

Call `mouse_y()` inside `draw()`:

```rust
circle(mouse_x(), mouse_y(), 16.0);
```
