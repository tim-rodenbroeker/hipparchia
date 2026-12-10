---
category: "Post-processing"
example_gif: "/gifs/dither.gif"
title: "dither"
description: "Enable dithering as a post-process: the rendered canvas is quantized to the given number of gray levels before it is shown in the window and recorded into the GIF. Call once in setup."
arguments:
  - name: algorithm
    typ: DitherAlgorithm
    desc: "Floyd (Floyd-Steinberg error diffusion) or Bayer (4x4 ordered matrix)"
  - name: colors
    typ: u8
    desc: "number of gray levels, clamped to 2..=16"
---

```rust
dither(DitherAlgorithm::Floyd, 3); // 3 gray levels: black, mid gray, white
dither(DitherAlgorithm::Bayer, 4); // 4 gray levels, ordered pattern
```

Dithering is applied to the offscreen canvas each frame, after drawing and
before both the window blit and the GIF encoding — the preview and the export
always match. Without `dither`, all 128 gray levels are available.
