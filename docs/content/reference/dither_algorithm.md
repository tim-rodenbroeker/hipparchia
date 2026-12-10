---
category: "Constants & types"
title: "DitherAlgorithm"
description: "Dithering algorithm used by dither(): error diffusion or ordered matrix."
---

| Variant | Description |
|---|---|
| `DitherAlgorithm::Floyd` | Floyd-Steinberg error diffusion: each gray pixel's quantization error is distributed to its right, bottom-left, bottom and bottom-right neighbors (redistributed among remaining gray neighbors at `highlight()` borders). Smooth gradients, slight noise texture. |
| `DitherAlgorithm::Bayer` | Ordered dithering with a 4x4 Bayer matrix: each gray pixel is compared against a threshold from the matrix (`highlight()` pixels stay untouched). Regular, crosshatch-like pattern, no error accumulation. |

```rust
use hipparchia::prelude::*;

dither(DitherAlgorithm::Floyd, 3);
dither(DitherAlgorithm::Bayer, 16);
```
