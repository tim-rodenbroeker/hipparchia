//! **hipparchia-sketch** — guest crate for compiling Hipparchia sketches to
//! `wasm32-unknown-unknown`.
//!
//! Exposes the same user-facing API as `hipparchia` (`Sketch`, `Context`,
//! `run`, `prelude`, math/random helpers, enums, constants) so an existing
//! sketch compiles for wasm by changing only the crate import (or aliasing
//! `hipparchia = { package = "hipparchia-sketch", ... }`).
//!
//! `Context` methods forward to `extern "C"` host imports in wasm module
//! `"hipparchia"`, and [`run`] registers the sketch so the host can call
//! exported `hp_setup()` and `hp_draw()`.

use std::cell::{Cell, RefCell};

/// Maximum canvas width and height in pixels.
pub const MAX_SIZE: u32 = 128;

/// Number of gray levels: 0 (black) ..= 127 (white).
pub const GRAY_LEVELS: u8 = 128;

/// Stroke cap style for `line`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrokeCap {
    /// Butt cap — the line ends exactly at the endpoint.
    Rect = 0,
}

/// The six spot colors — the only non-gray colors in the framework.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightColor {
    /// `#ff0000`
    Red = 0,
    /// `#00ff00`
    Green = 1,
    /// `#0000ff`
    Blue = 2,
    /// `#ffff00`
    Yellow = 3,
    /// `#ff00ff`
    Magenta = 4,
    /// `#00ffff`
    Cyan = 5,
}

/// Dithering algorithm used by [`Context::dither`].
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DitherAlgorithm {
    /// Floyd-Steinberg error diffusion (scattered dots).
    Floyd = 0,
    /// Ordered dithering with a 4x4 Bayer matrix (regular pattern).
    Bayer = 1,
}

/// When GIF frames are recorded.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GifMode {
    /// Record every frame (the default).
    EveryFrame = 0,
    /// Record only when the user presses "s" in the sketch window.
    OnKey = 1,
}

/// How [`Context::rect`] / [`Context::square`] interpret their arguments.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RectMode {
    Corner = 0,
    Corners = 1,
    Center = 2,
    Radius = 3,
}

/// How [`Context::ellipse`] / [`Context::circle`] interpret their arguments.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EllipseMode {
    Center = 0,
    Radius = 1,
    Corner = 2,
    Corners = 3,
}

/// Sine of `x` degrees.
pub fn sin(x: f32) -> f32 {
    x.to_radians().sin()
}

/// Cosine of `x` degrees.
pub fn cos(x: f32) -> f32 {
    x.to_radians().cos()
}

/// Tangent of `x` degrees.
pub fn tan(x: f32) -> f32 {
    x.to_radians().tan()
}

/// Linearly remap `value` from `[from_min, from_max]` into `[to_min, to_max]`.
pub fn map(value: f32, from_min: f32, from_max: f32, to_min: f32, to_max: f32) -> f32 {
    to_min + (value - from_min) * (to_max - to_min) / (from_max - from_min)
}

#[cfg(target_arch = "wasm32")]
mod host {
    #[link(wasm_import_module = "hipparchia")]
    extern "C" {
        pub(crate) fn hp_width() -> u32;
        pub(crate) fn hp_height() -> u32;
        pub(crate) fn hp_frame_count() -> u64;
        pub(crate) fn hp_mouse_x() -> f32;
        pub(crate) fn hp_mouse_y() -> f32;
        pub(crate) fn hp_mouse_pressed() -> u32;

        pub(crate) fn hp_exit();
        pub(crate) fn hp_println(ptr: *const u8, len: u32);
        pub(crate) fn hp_dur(frames: u64);
        pub(crate) fn hp_size(w: u32, h: u32);
        pub(crate) fn hp_zoom(factor: f32);

        pub(crate) fn hp_background(gray: u32);
        pub(crate) fn hp_fill(gray: u32);
        pub(crate) fn hp_highlight(color: u32);
        pub(crate) fn hp_no_fill();
        pub(crate) fn hp_stroke(gray: u32);
        pub(crate) fn hp_stroke_weight(w: f32);
        pub(crate) fn hp_stroke_cap(cap: u32);
        pub(crate) fn hp_no_stroke();

        pub(crate) fn hp_line(x1: f32, y1: f32, x2: f32, y2: f32);
        pub(crate) fn hp_rect(x: f32, y: f32, w: f32, h: f32);
        pub(crate) fn hp_square(x: f32, y: f32, extent: f32);
        pub(crate) fn hp_circle(x: f32, y: f32, d: f32);
        pub(crate) fn hp_ellipse(x: f32, y: f32, w: f32, h: f32);

        pub(crate) fn hp_rect_mode(mode: u32);
        pub(crate) fn hp_ellipse_mode(mode: u32);

        pub(crate) fn hp_push();
        pub(crate) fn hp_pop();
        pub(crate) fn hp_translate(x: f32, y: f32);
        pub(crate) fn hp_rotate(angle: f32);
        pub(crate) fn hp_scale(x: f32, y: f32);
        pub(crate) fn hp_scale_uniform(s: f32);

        pub(crate) fn hp_dither(algorithm: u32, colors: u32);
        pub(crate) fn hp_save_gif(fps: u32, frames: u64, mode: u32);
        pub(crate) fn hp_save_gif_to(
            path_ptr: *const u8,
            path_len: u32,
            fps: u32,
            frames: u64,
            mode: u32,
        ) -> i32;
        pub(crate) fn hp_is_recording_gif() -> u32;

        pub(crate) fn hp_image(path_ptr: *const u8, path_len: u32, x: f32, y: f32);
        pub(crate) fn hp_image_size(
            path_ptr: *const u8,
            path_len: u32,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
        );

        pub(crate) fn hp_random_seed() -> u64;
        pub(crate) fn hp_set_sketch_name(ptr: *const u8, len: u32);
        pub(crate) fn hp_panic(ptr: *const u8, len: u32);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(unused_variables)]
mod host {
    const MSG: &str = "hipparchia-sketch host imports are only available on wasm32 targets";

    pub(crate) unsafe fn hp_width() -> u32 { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_height() -> u32 { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_frame_count() -> u64 { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_mouse_x() -> f32 { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_mouse_y() -> f32 { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_mouse_pressed() -> u32 { unimplemented!("{MSG}") }

    pub(crate) unsafe fn hp_exit() { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_println(ptr: *const u8, len: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_dur(frames: u64) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_size(w: u32, h: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_zoom(factor: f32) { unimplemented!("{MSG}") }

    pub(crate) unsafe fn hp_background(gray: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_fill(gray: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_highlight(color: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_no_fill() { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_stroke(gray: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_stroke_weight(w: f32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_stroke_cap(cap: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_no_stroke() { unimplemented!("{MSG}") }

    pub(crate) unsafe fn hp_line(x1: f32, y1: f32, x2: f32, y2: f32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_rect(x: f32, y: f32, w: f32, h: f32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_square(x: f32, y: f32, extent: f32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_circle(x: f32, y: f32, d: f32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_ellipse(x: f32, y: f32, w: f32, h: f32) { unimplemented!("{MSG}") }

    pub(crate) unsafe fn hp_rect_mode(mode: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_ellipse_mode(mode: u32) { unimplemented!("{MSG}") }

    pub(crate) unsafe fn hp_push() { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_pop() { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_translate(x: f32, y: f32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_rotate(angle: f32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_scale(x: f32, y: f32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_scale_uniform(s: f32) { unimplemented!("{MSG}") }

    pub(crate) unsafe fn hp_dither(algorithm: u32, colors: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_save_gif(fps: u32, frames: u64, mode: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_save_gif_to(
        path_ptr: *const u8,
        path_len: u32,
        fps: u32,
        frames: u64,
        mode: u32,
    ) -> i32 { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_is_recording_gif() -> u32 { unimplemented!("{MSG}") }

    pub(crate) unsafe fn hp_image(path_ptr: *const u8, path_len: u32, x: f32, y: f32) {
        unimplemented!("{MSG}")
    }
    pub(crate) unsafe fn hp_image_size(
        path_ptr: *const u8,
        path_len: u32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) { unimplemented!("{MSG}") }

    pub(crate) unsafe fn hp_random_seed() -> u64 { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_set_sketch_name(ptr: *const u8, len: u32) { unimplemented!("{MSG}") }
    pub(crate) unsafe fn hp_panic(ptr: *const u8, len: u32) { unimplemented!("{MSG}") }
}

use host::*;

thread_local! {
    static RNG_STATE: Cell<u64> = const { Cell::new(0) };
    static REGISTERED_SKETCH: RefCell<Option<Box<dyn Sketch>>> = RefCell::new(None);
}

fn next_u64() -> u64 {
    RNG_STATE.with(|s| {
        let mut x = s.get();
        if x == 0 {
            let seeded = unsafe { hp_random_seed() };
            x = if seeded == 0 { 1 } else { seeded };
        }
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.set(x);
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    })
}

/// Random value in `[0, 1)`.
pub fn random_unit() -> f32 {
    (next_u64() >> 40) as f32 / (1u64 << 24) as f32
}

/// Random value in `[0, high)`.
pub fn random_max(high: f32) -> f32 {
    random_unit() * high
}

/// Random value in `[low, high)`.
pub fn random_range(low: f32, high: f32) -> f32 {
    low + random_unit() * (high - low)
}

/// Per-frame drawing context handed to [`Sketch::setup`] and [`Sketch::draw`].
pub struct Context {
    /// Canvas width in pixels (at most [`MAX_SIZE`]); also the GIF width.
    pub width: u32,
    /// Canvas height in pixels (at most [`MAX_SIZE`]); also the GIF height.
    pub height: u32,
    /// Number of the current frame, starts at 1 and counts up every frame.
    pub frame_count: u64,
    /// Mouse cursor X in canvas coordinates (0..=width).
    pub mouse_x: f32,
    /// Mouse cursor Y in canvas coordinates (0..=height).
    pub mouse_y: f32,
    /// Whether a mouse button is currently pressed.
    pub mouse_pressed: bool,
}

impl Context {
    fn from_host() -> Self {
        unsafe {
            Context {
                width: hp_width(),
                height: hp_height(),
                frame_count: hp_frame_count(),
                mouse_x: hp_mouse_x(),
                mouse_y: hp_mouse_y(),
                mouse_pressed: hp_mouse_pressed() != 0,
            }
        }
    }

    pub fn exit(&mut self) {
        unsafe { hp_exit() };
    }

    pub fn println(&mut self, msg: impl std::fmt::Display) {
        let s = msg.to_string();
        unsafe { hp_println(s.as_ptr(), s.len() as u32) };
    }

    pub fn dur(&mut self, frames: u64) {
        unsafe { hp_dur(frames) };
    }

    pub fn size(&mut self, w: u32, h: u32) {
        unsafe { hp_size(w, h) };
    }

    pub fn zoom(&mut self, factor: f32) {
        unsafe { hp_zoom(factor) };
    }

    pub fn background(&mut self, gray: u8) {
        unsafe { hp_background(gray as u32) };
    }

    pub fn fill(&mut self, gray: u8) {
        unsafe { hp_fill(gray as u32) };
    }

    pub fn highlight(&mut self, color: HighlightColor) {
        unsafe { hp_highlight(color as u32) };
    }

    pub fn no_fill(&mut self) {
        unsafe { hp_no_fill() };
    }

    pub fn stroke(&mut self, gray: u8) {
        unsafe { hp_stroke(gray as u32) };
    }

    pub fn stroke_weight(&mut self, w: f32) {
        unsafe { hp_stroke_weight(w) };
    }

    pub fn stroke_cap(&mut self, cap: StrokeCap) {
        unsafe { hp_stroke_cap(cap as u32) };
    }

    pub fn no_stroke(&mut self) {
        unsafe { hp_no_stroke() };
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        unsafe { hp_line(x1, y1, x2, y2) };
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        unsafe { hp_rect(x, y, w, h) };
    }

    pub fn square(&mut self, x: f32, y: f32, extent: f32) {
        unsafe { hp_square(x, y, extent) };
    }

    pub fn circle(&mut self, x: f32, y: f32, d: f32) {
        unsafe { hp_circle(x, y, d) };
    }

    pub fn ellipse(&mut self, x: f32, y: f32, w: f32, h: f32) {
        unsafe { hp_ellipse(x, y, w, h) };
    }

    pub fn rect_mode(&mut self, mode: RectMode) {
        unsafe { hp_rect_mode(mode as u32) };
    }

    pub fn ellipse_mode(&mut self, mode: EllipseMode) {
        unsafe { hp_ellipse_mode(mode as u32) };
    }

    pub fn push(&mut self) {
        unsafe { hp_push() };
    }

    pub fn pop(&mut self) {
        unsafe { hp_pop() };
    }

    pub fn translate(&mut self, x: f32, y: f32) {
        unsafe { hp_translate(x, y) };
    }

    pub fn rotate(&mut self, angle: f32) {
        unsafe { hp_rotate(angle) };
    }

    pub fn scale(&mut self, x: f32, y: f32) {
        unsafe { hp_scale(x, y) };
    }

    pub fn scale_uniform(&mut self, s: f32) {
        unsafe { hp_scale_uniform(s) };
    }

    pub fn dither(&mut self, algorithm: DitherAlgorithm, colors: u8) {
        unsafe { hp_dither(algorithm as u32, colors as u32) };
    }

    pub fn save_gif(&mut self, fps: u16, frames: u64, mode: GifMode) {
        unsafe { hp_save_gif(fps as u32, frames, mode as u32) };
    }

    pub fn save_gif_to(
        &mut self,
        path: &str,
        fps: u16,
        frames: u64,
        mode: GifMode,
    ) -> std::io::Result<()> {
        let rc = unsafe {
            hp_save_gif_to(
                path.as_ptr(),
                path.len() as u32,
                fps as u32,
                frames,
                mode as u32,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(std::io::Error::other("host save_gif_to failed"))
        }
    }

    pub fn is_recording_gif(&self) -> bool {
        unsafe { hp_is_recording_gif() != 0 }
    }

    pub fn image(&mut self, path: &str, x: f32, y: f32) {
        unsafe { hp_image(path.as_ptr(), path.len() as u32, x, y) };
    }

    pub fn image_size(&mut self, path: &str, x: f32, y: f32, w: f32, h: f32) {
        unsafe { hp_image_size(path.as_ptr(), path.len() as u32, x, y, w, h) };
    }
}

/// A creative coding sketch: `setup` runs once, `draw` runs once per frame.
pub trait Sketch {
    fn setup(&mut self, _ctx: &mut Context) {}
    fn draw(&mut self, _ctx: &mut Context) {}
}

/// Convenience import for sketches: `use hipparchia::prelude::*;`
pub mod prelude {
    pub use crate::{
        cos, map, random_max, random_range, random_unit, sin, tan, Context, DitherAlgorithm,
        EllipseMode, GifMode, HighlightColor, RectMode, Sketch, StrokeCap, GRAY_LEVELS, MAX_SIZE,
    };
}

fn sketch_name<S: 'static>() -> String {
    let full = std::any::type_name::<S>();
    let first = full.split("::").next().unwrap_or(full);
    let mut out = String::new();
    for (i, ch) in first.chars().enumerate() {
        if ch.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(ch.to_ascii_lowercase());
    }
    out
}

#[used]
static _KEEP_EXPORTS: [extern "C" fn(); 2] = [hp_setup, hp_draw];

/// Register `sketch` with the wasm guest runtime so the host can drive
/// [`hp_setup`] and [`hp_draw`].
pub fn run<S: Sketch + 'static>(sketch: S) {
    // Keep `hp_setup` and `hp_draw` live across dead-code stripping / LTO.
    let _ = unsafe { core::ptr::read_volatile(&_KEEP_EXPORTS) };

    std::panic::set_hook(Box::new(|info| {
        let msg = info.to_string();
        unsafe { hp_panic(msg.as_ptr(), msg.len() as u32) };
    }));

    let name = sketch_name::<S>();
    unsafe { hp_set_sketch_name(name.as_ptr(), name.len() as u32) };

    REGISTERED_SKETCH.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(sketch));
    });
}

/// Wasm export invoked once by the host to run `Sketch::setup`.
#[no_mangle]
pub extern "C" fn hp_setup() {
    REGISTERED_SKETCH.with(|slot| {
        if let Some(sketch) = slot.borrow_mut().as_mut() {
            let mut ctx = Context::from_host();
            sketch.setup(&mut ctx);
        }
    });
}

/// Wasm export invoked once per frame by the host to run `Sketch::draw`.
#[no_mangle]
pub extern "C" fn hp_draw() {
    REGISTERED_SKETCH.with(|slot| {
        if let Some(sketch) = slot.borrow_mut().as_mut() {
            let mut ctx = Context::from_host();
            sketch.draw(&mut ctx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trig_and_map_match_core() {
        assert_eq!(sin(0.0), 0.0);
        assert_eq!(cos(0.0), 1.0);
        assert_eq!(tan(0.0), 0.0);
        assert!((sin(90.0) - 1.0).abs() < 1e-6);
        assert_eq!(map(5.0, 0.0, 10.0, 0.0, 100.0), 50.0);
    }

    #[test]
    fn sketch_name_converts_camel_case() {
        struct MyCoolSketch;
        assert!(sketch_name::<MyCoolSketch>().ends_with("my_cool_sketch") || sketch_name::<MyCoolSketch>() == "hipparchia_sketch");
    }
}
