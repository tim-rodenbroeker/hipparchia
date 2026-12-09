//! Post-process dithering: quantize every frame to 2..=16 gray levels, either
//! by error diffusion (Floyd-Steinberg) or ordered (4x4 Bayer matrix). The
//! dithered canvas is what the window shows and what the GIF records.

use crate::context::Context;

/// Dithering algorithm used by [`Context::dither`].
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DitherAlgorithm {
    /// Floyd-Steinberg error diffusion (scattered dots).
    Floyd = 0,
    /// Ordered dithering with a 4x4 Bayer matrix (regular pattern).
    Bayer = 1,
}

impl DitherAlgorithm {
    /// Decode from the stable ABI discriminant.
    pub fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(DitherAlgorithm::Floyd),
            1 => Some(DitherAlgorithm::Bayer),
            _ => None,
        }
    }
}

impl Context {
    /// Enable dithering: quantize every frame to `colors` gray levels (clamped
    /// to 2..=16) using `algorithm`. Call once in `setup`; affects both the
    /// preview window and the exported GIF.
    pub fn dither(&mut self, algorithm: DitherAlgorithm, colors: u8) {
        self.dither = Some((algorithm, colors.clamp(2, 16)));
    }
}

/// 4x4 Bayer threshold matrix.
const BAYER4: [[f32; 4]; 4] = [
    [0.0, 8.0, 2.0, 10.0],
    [12.0, 4.0, 14.0, 6.0],
    [3.0, 11.0, 1.0, 9.0],
    [15.0, 7.0, 13.0, 5.0],
];

/// Quantize an RGBA frame in place (gray value in r = g = b) to `colors`
/// evenly spaced levels in 0..=255.
pub fn apply(pixels: &mut [u8], width: u32, height: u32, algorithm: DitherAlgorithm, colors: u8) {
    let colors = colors.clamp(2, 16) as usize;
    let step = 255.0 / (colors - 1) as f32;
    // nearest of the `colors` output levels
    let nearest = |v: f32| -> u8 {
        let k = (v / step).round().clamp(0.0, (colors - 1) as f32) as usize;
        (k as f32 * step).round() as u8
    };
    let (w, h) = (width as usize, height as usize);

    match algorithm {
        DitherAlgorithm::Bayer => {
            // ordered: shift the input by a threshold before quantizing
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) * 4;
                    let t = (BAYER4[y % 4][x % 4] + 0.5) / 16.0;
                    let q = nearest(pixels[i] as f32 + (t - 0.5) * step);
                    pixels[i] = q;
                    pixels[i + 1] = q;
                    pixels[i + 2] = q;
                }
            }
        }
        DitherAlgorithm::Floyd => {
            // error diffusion on a gray copy (neighbors read updated values)
            let mut gray = vec![0u8; w * h];
            for i in 0..w * h {
                gray[i] = pixels[i * 4];
            }
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let old = gray[i] as f32;
                    let new = nearest(old);
                    let err = old - new as f32;
                    gray[i] = new;
                    // Floyd-Steinberg weights: right 7/16, left-down 3/16,
                    // down 5/16, right-down 1/16
                    if x + 1 < w {
                        gray[i + 1] = (gray[i + 1] as f32 + err * 7.0 / 16.0).clamp(0.0, 255.0) as u8;
                    }
                    if y + 1 < h {
                        if x > 0 {
                            gray[i + w - 1] = (gray[i + w - 1] as f32 + err * 3.0 / 16.0).clamp(0.0, 255.0) as u8;
                        }
                        gray[i + w] = (gray[i + w] as f32 + err * 5.0 / 16.0).clamp(0.0, 255.0) as u8;
                        if x + 1 < w {
                            gray[i + w + 1] = (gray[i + w + 1] as f32 + err * 1.0 / 16.0).clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
            for i in 0..w * h {
                pixels[i * 4] = gray[i];
                pixels[i * 4 + 1] = gray[i];
                pixels[i * 4 + 2] = gray[i];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32, v: u8) -> Vec<u8> {
        vec![v; (w * h * 4) as usize]
    }

    fn gray_values(pixels: &[u8]) -> Vec<u8> {
        pixels.chunks(4).map(|c| c[0]).collect()
    }

    #[test]
    fn bayer_two_colors_gives_binary_pattern() {
        let mut px = frame(16, 16, 128);
        apply(&mut px, 16, 16, DitherAlgorithm::Bayer, 2);
        let vals = gray_values(&px);
        assert!(vals.iter().all(|&v| v == 0 || v == 255));
        let white = vals.iter().filter(|&&v| v == 255).count();
        // mid gray 128 with step 255 -> roughly half the pixels white
        assert!(white > 16 * 16 / 4 && white < 3 * 16 * 16 / 4);
    }

    #[test]
    fn floyd_two_colors_on_gradient_is_binary() {
        // horizontal gradient 0..255
        let (w, h) = (64u32, 8u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                px[(y * w as usize + x) * 4] = (x as f32 * 255.0 / (w - 1) as f32) as u8;
            }
        }
        apply(&mut px, w, h, DitherAlgorithm::Floyd, 2);
        let vals = gray_values(&px);
        assert!(vals.iter().all(|&v| v == 0 || v == 255));
        assert!(vals.contains(&0) && vals.contains(&255)); // both ends used
    }

    #[test]
    fn sixteen_colors_stay_within_sixteen_levels() {
        let (w, h) = (32u32, 32u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for i in 0..(w * h) as usize {
            px[i * 4] = (i as u32 % 256) as u8;
        }
        apply(&mut px, w, h, DitherAlgorithm::Bayer, 16);
        let unique: std::collections::BTreeSet<u8> = gray_values(&px).into_iter().collect();
        assert!(unique.len() <= 16);
    }

    #[test]
    fn colors_are_clamped_to_2_16() {
        let mut h = Context::new(128, 128);
        h.dither(DitherAlgorithm::Floyd, 200);
        assert_eq!(h.dither, Some((DitherAlgorithm::Floyd, 16)));
        h.dither(DitherAlgorithm::Bayer, 1);
        assert_eq!(h.dither, Some((DitherAlgorithm::Bayer, 2)));
    }
}
