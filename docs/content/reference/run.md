---
category: "Setup & lifecycle"
title: "run"
description: "Open the sketch window (live view, scaled by zoom). Records a GIF in parallel only if the sketch called save_gif in setup. Runs until the window is closed or exit() is called."
arguments:
  - name: sketch
    typ: Sketch
    desc: "the sketch to run"
---

Most sketches use [`sketch!(Name);`](/reference/sketch/) instead of writing `fn main()` by hand. You can still call `hipparchia::run(...)` directly when you want a custom `main` function.
