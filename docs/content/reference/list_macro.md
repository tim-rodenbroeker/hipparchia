---
category: "Lists"
title: "list!"
description: "Create a List<T> literal with the given items (alias of vec!)."
---

```rust
use hipparchia::prelude::*;

let empty: List<f32> = list![];
let levels = list![0, 40, 80, 127];
let zeros = list![0.0; 10];
```

See [`List`](/reference/list/) for the list methods (`add`, `size`,
`remove_where`, `random_item`).
