---
category: "Setup & lifecycle"
example_gif: "/gifs/ref/frame_count.gif"
title: "frame_count"
description: "Return the current frame number; starts at 1 and increments every frame."
returns: "u64"
---

Call `frame_count()` inside `draw()`:

```rust
let angle = frame_count() as f32 * 0.05;
```
