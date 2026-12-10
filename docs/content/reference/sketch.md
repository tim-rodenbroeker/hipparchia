---
category: "Setup & lifecycle"
title: "sketch!"
description: "Generate the sketch entry point (fn main) so you do not have to write it by hand. Works identically with cargo run, the desktop editor, and the web editor."
arguments:
  - name: Name | fn draw
    typ: "type | fn"
    desc: "a Sketch struct implementing Default (sketch!(Name);), or a free draw function (sketch!(fn draw);)"
---

### Stateful sketch: `sketch!(Name);`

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

### Draw-only sketch: `sketch!(fn draw);`

For sketches with no state, write a plain `fn draw()` and end with
`sketch!(fn draw);`:

```rust
use hipparchia::prelude::*;

fn draw() {
    background(0);
    no_stroke();
    fill(127);
    let r = 20.0 + sin(frame_count() as f32 * 4.0) * 10.0;
    circle(64.0, 64.0, r * 2.0);
}

sketch!(fn draw);
```

Writing your own `fn main() { hipparchia::run(...); }` stays allowed if you
need custom initialization before `setup()`.
