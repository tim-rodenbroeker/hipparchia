---
category: "Modes"
example_gif: "/gifs/ref/ellipse_mode.gif"
title: "ellipse_mode"
description: "Set how ellipse() and circle() interpret their (x, y, w, h) arguments — like ellipseMode() in Processing. Default: EllipseMode::Center. Persists until changed (push/pop do not affect it)."
arguments:
  - name: mode
    typ: EllipseMode
    desc: "Center, Radius, Corner or Corners"
---

| Variant | Meaning of `(x, y, w, h)` |
|---|---|
| `EllipseMode::Center` (default) | `(x, y)` = center, `w`/`h` = diameters |
| `EllipseMode::Radius` | `(x, y)` = center, `w`/`h` = radii |
| `EllipseMode::Corner` | `(x, y)` = top-left of bounding box, `w`/`h` = diameters |
| `EllipseMode::Corners` | `(x, y)` and `(w, h)` = opposite corners of the bounding box |

```rust
use hipparchia::prelude::*;

ellipse_mode(EllipseMode::Radius); // ellipseMode(RADIUS)
ellipse(64.0, 64.0, 10.0, 5.0);    // center (64, 64), radii 10 / 5
circle(64.0, 64.0, 10.0);          // circle() follows ellipse_mode too
```
