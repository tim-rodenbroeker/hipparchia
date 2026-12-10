---
category: "Lists"
title: "Thing"
description: "Trait for drawable, optionally updatable objects that live together in a mixed List<Box<dyn Thing>>, paired with add_thing() and update_and_draw()."
---

Implement `Thing` on different structs (drops, circles, squares, …) to keep
them all in one `List<Box<dyn Thing>>`. `update(&mut self)` defaults to doing
nothing so static shapes only need `draw(&self)`.

- `list.add_thing(x)` boxes `x` and appends it to a `List<Box<dyn Thing>>` without writing `Box::new(...)`.
- [`update_and_draw(&mut list)`](/reference/update_and_draw/) calls `update()` on every item, then `draw()` on every item.

```rust
use hipparchia::prelude::*;

struct Drop { x: f32, y: f32 }
impl Thing for Drop {
    fn update(&mut self) {
        self.y = (self.y + 2.0) % height() as f32;
    }
    fn draw(&self) {
        rect(self.x, self.y, 1.0, 10.0);
    }
}

struct Dot { x: f32, y: f32 }
impl Thing for Dot {
    fn draw(&self) {
        circle(self.x, self.y, 8.0);
    }
}

#[derive(Default)]
struct Scene {
    things: List<Box<dyn Thing>>,
}

impl Sketch for Scene {
    fn setup(&mut self) {
        size(128, 128);
        for _ in 0..20 {
            self.things.add_thing(Drop { x: random(128.0), y: random(128.0) });
        }
        self.things.add_thing(Dot { x: 64.0, y: 64.0 });
    }

    fn draw(&mut self) {
        background(0);
        no_stroke();
        fill(120);
        update_and_draw(&mut self.things);
    }
}

sketch!(Scene);
```
