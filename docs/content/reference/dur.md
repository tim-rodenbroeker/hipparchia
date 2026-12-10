---
category: "Setup & lifecycle"
example_gif: "/gifs/ref/dur.gif"
title: "dur"
description: "Set the sketch length in frames. Once frame_count reaches it, the runner stops automatically after that frame - as if exit() had been called: the window closes (or the headless loop ends) and a running GIF is finalized. Call in setup."
arguments:
  - name: frames
    typ: u64
    desc: "sketch length in frames"
---

```rust
fn setup(&mut self) {
    size(128, 128);
    dur(120);          // sketch stops after frame 120
    save_gif(30, 300, GifMode::EveryFrame); // dur wins: the GIF ends after 120 frames
}
```

Without `dur()`, a sketch runs until the window is closed or `exit()` is
called.
