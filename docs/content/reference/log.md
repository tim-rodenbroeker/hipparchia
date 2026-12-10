---
category: "Console"
example_gif: "/gifs/ref/println.gif"
title: "log"
aliases:
  - "/reference/println/"
description: "Print a message to the console — stdout with cargo, or the Output pane's Raw tab in the Hipparchia Editor. In draw it prints once per frame — guard with frame_count() or call it in setup()."
arguments:
  - name: msg
    typ: impl Display
    desc: "anything printable"
---

When running with `cargo`, output is printed to standard output (`stdout`). In
the [Hipparchia Editor](/editor/#output-pane), output appears in the Output
pane's Raw tab (`[RAW]`) under `[SKETCH LOG]` (keeping up to the 200 most
recent lines, cleared when the sketch restarts).

```rust
log("hello");
log(format!("frame {}", frame_count()));
```
