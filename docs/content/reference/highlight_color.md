---
category: "Color & style"
title: "HighlightColor"
description: "The six spot colors — the only non-gray colors in the framework. Passed to highlight(); the first call locks one color for the whole sketch."
---

| Variant | Color |
|---|---|
| `HighlightColor::Red` | `#ff0000` |
| `HighlightColor::Green` | `#00ff00` |
| `HighlightColor::Blue` | `#0000ff` |
| `HighlightColor::Yellow` | `#ffff00` |
| `HighlightColor::Magenta` | `#ff00ff` |
| `HighlightColor::Cyan` | `#00ffff` |

```rust
use hipparchia::prelude::*;

highlight(HighlightColor::Blue); // fill shapes in #0000ff — the spot color is now locked
```
