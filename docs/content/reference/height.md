---
category: "Setup & lifecycle"
example_gif: "/gifs/ref/height.gif"
title: "height"
description: "Return the canvas height in px (at most MAX_SIZE = 128); also the GIF height. Not changed by zoom."
returns: "u32"
---

Call `height()` inside `setup()` or `draw()`:

```rust
let cy = height() as f32 / 2.0;
```
