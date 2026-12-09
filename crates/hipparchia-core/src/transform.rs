//! 2D affine transform stack on the [`Context`]: `push`/`pop` plus
//! `translate`/`rotate`/`scale`. Matrices are 3x3, column-major
//! (`m[col * 3 + row]`), composed by post-multiplication so calls apply in
//! the order they are made. Coordinates stay in the y-down pixel space of the
//! canvas; `rotate` takes radians (positive = clockwise on screen).

use crate::context::Context;

pub(crate) type Mat3 = [f32; 9];

pub(crate) const IDENTITY: Mat3 = [
    1.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, //
    0.0, 0.0, 1.0,
];

/// `a * b` (column-major): applying the result equals applying `b` first, then `a`.
pub(crate) fn multiply(a: &Mat3, b: &Mat3) -> Mat3 {
    // r[col][row] = sum_k a[k][row] * b[col][k]
    let mut r = [0.0; 9];
    for col in 0..3 {
        for row in 0..3 {
            r[col * 3 + row] = (0..3).map(|k| a[k * 3 + row] * b[col * 3 + k]).sum();
        }
    }
    r
}

/// Transform a 2D point (z = 1) by a column-major 3x3 matrix.
pub(crate) fn apply(m: &Mat3, x: f32, y: f32) -> (f32, f32) {
    (
        m[0] * x + m[3] * y + m[6],
        m[1] * x + m[4] * y + m[7],
    )
}

impl Context {
    /// Push a copy of the current transformation matrix onto the stack.
    pub fn push(&mut self) {
        let m = *self.matrices.last().expect("matrix stack empty");
        self.matrices.push(m);
    }

    /// Pop the transformation matrix (the bottom identity is never removed).
    pub fn pop(&mut self) {
        if self.matrices.len() > 1 {
            self.matrices.pop();
        }
    }

    /// Translate by (x, y) pixels.
    pub fn translate(&mut self, x: f32, y: f32) {
        self.mul_current(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, 1.0]);
    }

    /// Rotate by `angle` radians (positive = clockwise, y-down canvas).
    pub fn rotate(&mut self, angle: f32) {
        let (sin, cos) = angle.sin_cos();
        self.mul_current(&[cos, sin, 0.0, -sin, cos, 0.0, 0.0, 0.0, 1.0]);
    }

    /// Scale by (x, y).
    pub fn scale(&mut self, x: f32, y: f32) {
        self.mul_current(&[x, 0.0, 0.0, 0.0, y, 0.0, 0.0, 0.0, 1.0]);
    }

    /// Scale uniformly by `s`.
    pub fn scale_uniform(&mut self, s: f32) {
        self.scale(s, s);
    }

    /// Post-multiply the current matrix with `m`.
    fn mul_current(&mut self, m: &Mat3) {
        let cur = *self.matrices.last().expect("matrix stack empty");
        let next = multiply(&cur, m);
        self.matrices.last_mut().unwrap().copy_from_slice(&next);
    }

    /// Transform a point from sketch coordinates into canvas pixels.
    pub(crate) fn transform_point(&self, x: f32, y: f32) -> (f32, f32) {
        apply(self.matrices.last().expect("matrix stack empty"), x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn h() -> Context {
        Context::new(128, 128)
    }

    #[test]
    fn identity_by_default() {
        let c = h();
        assert_eq!(c.transform_point(3.0, 4.0), (3.0, 4.0));
    }

    #[test]
    fn translate_moves_points() {
        let mut c = h();
        c.translate(10.0, -5.0);
        assert_eq!(c.transform_point(1.0, 2.0), (11.0, -3.0));
    }

    #[test]
    fn rotate_quarter_turn() {
        let mut c = h();
        c.rotate(FRAC_PI_2);
        let (x, y) = c.transform_point(1.0, 0.0);
        assert!((x - 0.0).abs() < 1e-6 && (y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn scale_stretches_points() {
        let mut c = h();
        c.scale(2.0, 3.0);
        assert_eq!(c.transform_point(1.0, 1.0), (2.0, 3.0));
    }

    #[test]
    fn transforms_compose_in_call_order() {
        let mut c = h();
        c.translate(10.0, 0.0);
        c.rotate(FRAC_PI_2);
        // rotate (1,0) -> (0,1), then translate -> (10,1)
        let (x, y) = c.transform_point(1.0, 0.0);
        assert!((x - 10.0).abs() < 1e-5 && (y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn push_pop_isolates_transforms() {
        let mut c = h();
        c.translate(5.0, 5.0);
        c.push();
        c.scale(10.0, 10.0);
        assert_eq!(c.transform_point(1.0, 1.0), (15.0, 15.0));
        c.pop();
        assert_eq!(c.transform_point(1.0, 1.0), (6.0, 6.0));
        c.pop(); // must not remove the bottom identity
        assert_eq!(c.transform_point(1.0, 1.0), (6.0, 6.0));
    }
}
