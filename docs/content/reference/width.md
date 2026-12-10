---
category: "Setup & lifecycle"
example_gif: "/gifs/ref/width.gif"
title: "width"
description: "Return the canvas width in px (at most MAX_SIZE = 128); also the GIF width. Not changed by zoom."
returns: "u32"
---

Call `width()` inside `setup()` or `draw()`:

```rust
let cx = width() as f32 / 2.0;
```
