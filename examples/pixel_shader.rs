//! Sketch: concentric shapes warped by a seamlessly looping WGSL pixel shader
//! using built-in `fbm_loop2d`, `canvas(uv)`, and 2D SDF helpers, with crisp
//! geometry drawn on top after `draw_shader`.
//! Run with: cargo run --example pixel_shader

use hipparchia::prelude::*;

#[derive(Default)]
struct PixelShaderDemo {
    shader: PixelShader,
}

impl Sketch for PixelShaderDemo {
    fn setup(&mut self) {
        size(128, 128);
        zoom(4.0);
        dur(60);
        save_gif(20, 60, GifMode::EveryFrame);

        self.shader = PixelShader::new(
            r#"
            fn shade(uv: vec2f, color: vec4f) -> vec4f {
                // Seamless looping 4D simplex fBm displacement
                let nx = fbm_loop2d(uv * 3.0, u.progress, 0.65, 3, 2.0, 0.5);
                let ny = fbm_loop2d(uv * 3.0 + vec2f(5.2, 1.3), u.progress, 0.65, 3, 2.0, 0.5);
                let warped_uv = uv + vec2f(nx, ny) * u.strength;
                let sampled = canvas(warped_uv);

                // Vignette centered on the mouse (or canvas center when idle)
                let has_mouse = step(0.5, length(u.mouse));
                let focus = mix(vec2f(0.5, 0.5), u.mouse / u.resolution, has_mouse);
                let d = distance(uv, focus);
                let vignette = smoothstep(0.85, 0.15, d);

                // Subtle SDF ring pulsing around the focus point
                let ring_d = sdf_ring(uv - focus, 0.24 + 0.04 * sin(u.progress * 6.2831853), 0.018);
                let ring = sdf_fill(ring_d, 0.012);

                let base = sampled.rgb * mix(0.35, 1.0, vignette);
                let out_rgb = mix(base, vec3f(1.0), ring * 0.45);
                return vec4f(out_rgb, 1.0);
            }
            "#,
        )
        .uniform("strength", 0.06);
    }

    fn draw(&mut self) {
        background(10);

        // Bold geometric pattern drawn into the framebuffer first
        no_stroke();
        for row in 0..8 {
            for col in 0..8 {
                if (row + col) % 2 == 0 {
                    fill(118);
                    rect(col as f32 * 16.0, row as f32 * 16.0, 16.0, 16.0);
                }
            }
        }
        fill(40);
        circle(64.0, 64.0, 56.0);
        fill(127);
        circle(64.0, 64.0, 26.0);

        // Update custom uniform and run the pixel shader over everything drawn so far
        let pulse = 0.045 + 0.025 * sin(progress() * 360.0);
        self.shader.set("strength", pulse);
        draw_shader(&self.shader);

        // Drawn after draw_shader: lands cleanly on top without distortion
        no_fill();
        stroke(127);
        stroke_weight(2.0);
        rect(3.0, 3.0, 122.0, 122.0);
    }
}

sketch!(PixelShaderDemo);
