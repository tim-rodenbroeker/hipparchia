---
category: "Color & style"
example_gif: "/gifs/ref/highlight.gif"
title: "highlight"
description: "Set the fill to your spot color — one of the six HighlightColor colors (like Processing fill(#0000ff)). The first call locks the color: one spot color per sketch. Re-enables filling."
arguments:
  - name: color
    typ: HighlightColor
    desc: "spot color: Green #00ff00, Red #ff0000, Blue #0000ff, Yellow #ffff00, Magenta #ff00ff or Cyan #00ffff — chosen once per sketch; later calls with another color are ignored"
---

```rust
highlight(HighlightColor::Blue); // #0000ff — locked for the whole sketch
highlight(HighlightColor::Red);  // ignored: the spot color is already set
```
