---
category: "Setup & lifecycle"
title: "sketch!"
description: "Generate the sketch entry point (fn main) so you do not have to write it by hand. Works identically with cargo run, the desktop editor, and the web editor."
arguments:
  - name: Name
    typ: type
    desc: "a Sketch struct implementing Default (started with Name::default())"
---

Put `sketch!(Name);` at the bottom of your sketch file and derive `Default` on
your struct, initializing fields in `setup()`:

```rust
use hipparchia::prelude::*;

#[derive(Default)]
struct Rain {
    drops: List<f32>,
}

impl Sketch for Rain {
    fn setup(&mut self) {
        size(64, 128);
        for _ in 0..50 {
            self.drops.add(random(128.0));
        }
    }

    fn draw(&mut self) {
        background(0);
        for y in &mut self.drops {
            *y = (*y + 2.0) % 128.0;
            rect(32.0, *y, 1.0, 10.0);
        }
    }
}

sketch!(Rain);
```

Writing your own `fn main() { hipparchia::run(...); }` stays allowed if you
need custom initialization before `setup()`.
