---
category: "Modes"
example_gif: "/gifs/ref/rect_mode.gif"
title: "rect_mode"
description: "Set how rect() and square() interpret their (x, y, w, h) arguments — like rectMode() in Processing. Default: RectMode::Corner. Persists until changed (push/pop do not affect it)."
arguments:
  - name: mode
    typ: RectMode
    desc: "Corner, Corners, Center or Radius"
---

| Variant | Meaning of `(x, y, w, h)` |
|---|---|
| `RectMode::Corner` (default) | `(x, y)` = top-left corner, `w`/`h` = width/height |
| `RectMode::Corners` | `(x, y)` = top-left corner, `(w, h)` = bottom-right corner |
| `RectMode::Center` | `(x, y)` = center, `w`/`h` = width/height |
| `RectMode::Radius` | `(x, y)` = center, `w`/`h` = half width / half height |

```rust
use hipparchia::prelude::*;

rect_mode(RectMode::Center); // rectMode(CENTER)
rect(64.0, 64.0, 20.0, 10.0); // centered at (64, 64)
square(64.0, 64.0, 20.0);    // square() follows rect_mode too
```
