---
category: "Input"
example_gif: "/gifs/ref/mouse_pressed.gif"
title: "mouse_pressed"
description: "Return whether a mouse button is currently pressed in the window (true while held). Starts false; headless GIF runs have no window, so it stays false."
returns: "bool"
---

Call `mouse_pressed()` inside `draw()`:

```rust
if mouse_pressed() {
    fill(0);
}
```
