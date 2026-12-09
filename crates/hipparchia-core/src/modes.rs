//! Drawing modes, Processing-style: `rect_mode` / `ellipse_mode` decide how
//! `rect`/`square` and `ellipse`/`circle` interpret their `(x, y, w, h)`
//! arguments. The modes are plain state on the [`Context`] (like fill/stroke)
//! and persist until changed — they are not saved/restored by push/pop.
//!
//! The public functions here only normalize the arguments; the actual
//! normalization helpers are pure functions so they can be unit-tested.

use crate::Context;

/// How [`Context::rect`] / [`Context::square`] interpret their arguments.
/// Default: [`RectMode::Corner`] (the Processing default).
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RectMode {
    /// `(x, y)` is the top-left corner, `w`/`h` are width/height.
    Corner = 0,
    /// `(x, y)` is the top-left corner, `(w, h)` is the bottom-right corner.
    Corners = 1,
    /// `(x, y)` is the center, `w`/`h` are width/height.
    Center = 2,
    /// `(x, y)` is the center, `w`/`h` are half the width/height (radii).
    Radius = 3,
}

impl RectMode {
    /// Decode from the stable ABI discriminant.
    pub fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(RectMode::Corner),
            1 => Some(RectMode::Corners),
            2 => Some(RectMode::Center),
            3 => Some(RectMode::Radius),
            _ => None,
        }
    }
}

/// How [`Context::ellipse`] / [`Context::circle`] interpret their arguments.
/// Default: [`EllipseMode::Center`] (the Processing default).
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EllipseMode {
    /// `(x, y)` is the center, `w`/`h` are the diameters.
    Center = 0,
    /// `(x, y)` is the center, `w`/`h` are the radii.
    Radius = 1,
    /// `(x, y)` is the top-left corner of the bounding box, `w`/`h` diameters.
    Corner = 2,
    /// `(x, y)` and `(w, h)` are opposite corners of the bounding box.
    Corners = 3,
}

impl EllipseMode {
    /// Decode from the stable ABI discriminant.
    pub fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(EllipseMode::Center),
            1 => Some(EllipseMode::Radius),
            2 => Some(EllipseMode::Corner),
            3 => Some(EllipseMode::Corners),
            _ => None,
        }
    }
}

/// Normalize `rect()`/`square()` arguments to the internal form:
/// top-left corner `(x, y)` plus size `(w, h)`.
pub(crate) fn rect_params(mode: RectMode, x: f32, y: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
    match mode {
        RectMode::Corner => (x, y, w, h),
        RectMode::Corners => (x, y, w - x, h - y),
        RectMode::Center => (x - w / 2.0, y - h / 2.0, w, h),
        RectMode::Radius => (x - w, y - h, 2.0 * w, 2.0 * h),
    }
}

/// Normalize `ellipse()`/`circle()` arguments to the internal form:
/// center `(cx, cy)` plus radii `(rx, ry)`.
pub(crate) fn ellipse_params(
    mode: EllipseMode,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> (f32, f32, f32, f32) {
    match mode {
        EllipseMode::Center => (x, y, w / 2.0, h / 2.0),
        EllipseMode::Radius => (x, y, w, h),
        EllipseMode::Corner => (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0),
        EllipseMode::Corners => ((x + w) / 2.0, (y + h) / 2.0, (w - x).abs() / 2.0, (h - y).abs() / 2.0),
    }
}

impl Context {
    /// Set how `rect()`/`square()` interpret their arguments.
    /// Default: [`RectMode::Corner`]. Persists until changed.
    pub fn rect_mode(&mut self, mode: RectMode) {
        self.rect_mode = mode;
    }

    /// Set how `ellipse()`/`circle()` interpret their arguments.
    /// Default: [`EllipseMode::Center`]. Persists until changed.
    pub fn ellipse_mode(&mut self, mode: EllipseMode) {
        self.ellipse_mode = mode;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_modes_normalize_to_corner_form() {
        // rect(10, 20, 30, 40) in every mode, expressed in Corner form
        assert_eq!(rect_params(RectMode::Corner, 10.0, 20.0, 30.0, 40.0), (10.0, 20.0, 30.0, 40.0));
        assert_eq!(rect_params(RectMode::Corners, 10.0, 20.0, 40.0, 60.0), (10.0, 20.0, 30.0, 40.0));
        assert_eq!(rect_params(RectMode::Center, 25.0, 40.0, 30.0, 40.0), (10.0, 20.0, 30.0, 40.0));
        assert_eq!(rect_params(RectMode::Radius, 25.0, 40.0, 15.0, 20.0), (10.0, 20.0, 30.0, 40.0));
    }

    #[test]
    fn ellipse_modes_normalize_to_center_radii() {
        // ellipse(64, 64, 20, 10) in every mode -> center + radii
        assert_eq!(ellipse_params(EllipseMode::Center, 64.0, 64.0, 20.0, 10.0), (64.0, 64.0, 10.0, 5.0));
        assert_eq!(ellipse_params(EllipseMode::Radius, 64.0, 64.0, 10.0, 5.0), (64.0, 64.0, 10.0, 5.0));
        assert_eq!(ellipse_params(EllipseMode::Corner, 54.0, 59.0, 20.0, 10.0), (64.0, 64.0, 10.0, 5.0));
        // Corners: opposite corners swapped works too (abs)
        assert_eq!(ellipse_params(EllipseMode::Corners, 74.0, 69.0, 54.0, 59.0), (64.0, 64.0, 10.0, 5.0));
    }

    #[test]
    fn mode_setters_update_context_state() {
        let mut h = Context::new(128, 128);
        assert_eq!(h.rect_mode, RectMode::Corner); // Processing default
        assert_eq!(h.ellipse_mode, EllipseMode::Center); // Processing default
        h.rect_mode(RectMode::Center);
        h.ellipse_mode(EllipseMode::Radius);
        assert_eq!(h.rect_mode, RectMode::Center);
        assert_eq!(h.ellipse_mode, EllipseMode::Radius);
    }

    #[test]
    fn square_respects_rect_mode() {
        let mut h = Context::new(128, 128);
        h.no_stroke();
        h.rect_mode(RectMode::Center);
        h.square(64.0, 64.0, 10.0); // -> rect corner form (59, 59, 10, 10)
        let (_, fills, _, _) = h.take_commands();
        assert_eq!(fills.len(), 6);
        assert_eq!(fills[0].pos, [59.0, 59.0]); // top-left corner
        assert_eq!(fills[2].pos, [69.0, 69.0]); // bottom-right corner
    }

    #[test]
    fn circle_respects_ellipse_mode() {
        let mut h = Context::new(128, 128);
        h.no_stroke();
        h.ellipse_mode(EllipseMode::Radius);
        h.circle(64.0, 64.0, 10.0); // radius 10 -> center (64, 64), r = 10
        let (_, fills, _, _) = h.take_commands();
        // first rim vertex of the fan is at angle 0: (cx + r, cy)
        assert_eq!(fills[1].pos, [74.0, 64.0]);
    }
}
