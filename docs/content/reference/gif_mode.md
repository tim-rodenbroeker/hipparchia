---
category: "GIF export"
title: "GifMode"
description: "Recording mode for save_gif/save_gif_to: every frame, or only on pressing \"s\" in the sketch window."
---

| Variant | Description |
|---|---|
| `GifMode::EveryFrame` | Record every rendered frame (default). |
| `GifMode::OnKey` | Record a frame only when the user presses **s** in the sketch window. Headless runs (`run_headless`) have no keyboard and record every frame. |

```rust
use hipparchia::prelude::*;

save_gif(15, 30, GifMode::EveryFrame); // every frame
save_gif(15, 30, GifMode::OnKey);      // only frames captured with "s"
```
