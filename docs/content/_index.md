# Hipparchia

Hipparchia is an experimental creative coding framework written in Rust by Tim Rodenbröker. It is inspired by Processing, but built around tight, deliberate limitations rather than versatility. It started as a teaching project for workshops around the 128KB framework.

The name is a reference. Hipparchia of Maroneia was one of the very few known female philosophers of ancient Greece. A follower of the Cynic school, she lived by radical minimalism, life within constraints, and asceticism. The framework translates a few of these ideas into creative coding: it is limited to 2D, basic geometry and images, the GIF format, 128 colors plus one spot color per sketch, and 128KB of final file size.


Many creative coding frameworks follow the philosophy of "low threshold, high ceiling, wide walls": an easy learning curve and as many possibilities as possible. They reduce friction.

Hipparchia raises the entry step a little, and applies a set of hard limits on top. The benefit: a small, well-defined space to work in, and a framework to work creatively with Rust. Hipparchia is not an alternative to a highly versatile tool like Processing. It is not made to be versatile — it is made to be a great framework for works built for the 128KB framework.

A sketch implements `setup()` and `draw()`, and starts with `sketch!(Name);`. It opens a sketch window showing the live canvas, rendered with WebGPU. If the sketch calls `save_gif(...)` in `setup`, an animated GIF is exported in parallel.



You can write and preview sketches in the hosted [Web Editor](https://timrodenbroeker.github.io/hipparchia/web-editor/) (installable as an app, works offline after first load), the standalone [Hipparchia Editor](https://timrodenbroeker.github.io/hipparchia/editor/) (compile-on-save to WebAssembly, with a bundled Rust toolchain), or run them with `cargo` — see [Getting Started](https://timrodenbroeker.github.io/hipparchia/getting-started/). The concrete limits — canvas size, color, output — are listed under [Getting Started → Limits](https://timrodenbroeker.github.io/hipparchia/getting-started/#limits).
