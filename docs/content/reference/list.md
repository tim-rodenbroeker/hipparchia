---
category: "Lists"
title: "List"
description: "Processing-style alias for Vec<T>, with prelude methods add(), size(), remove_where(), and random_item()."
---

`List<T>` is a type alias for Rust's `Vec<T>`, so all standard `Vec` methods,
loops (`for x in &mut self.items`), and indexing work normally. The prelude
also adds four Processing-style methods:

| Method | Description |
|---|---|
| `list.add(item)` | Append `item` to the end of the list (same as `push`). |
| `list.size()` | Return the number of items as `usize` (same as `len`). |
| `list.remove_where(\|x\| ...)` | Remove every item for which the closure returns `true`. |
| `list.random_item()` | Return `Option<&T>` — a random item chosen with Hipparchia's PRNG, or `None` if empty. |

```rust
use hipparchia::prelude::*;

let mut drops = list![10.0, 40.0, 90.0];
drops.add(120.0);
let count = drops.size();
drops.remove_where(|y| *y > 100.0);
if let Some(pick) = drops.random_item() {
    log(format!("picked {pick} from {count} drops"));
}
```

See also [`list!`](/reference/list_macro/) and [`Thing`](/reference/thing/) (for mixed lists with `add_thing` and `update_and_draw`).
