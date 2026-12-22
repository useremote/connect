//! Gaussian blur for shadows and backdrops: three box blurs, as SVG renderers do for larger deviations.

use tiny_skia::Pixmap;

/// Box widths whose three passes approximate a Gaussian of `sigma` (W3C filter effects, feGaussianBlur).
fn boxes(sigma: f32) -> [usize; 3] {
    let d = (sigma * 3.0 * (2.0 * std::f32::consts::PI).sqrt() / 4.0 + 0.5).floor().max(1.0) as usize;
    if d % 2 == 1 {
        [d, d, d]
    } else {
        // Even: two boxes of d offset by half a pixel either way, then one of d + 1.
        [d, d, d + 1]
    }
}

/// Blur a premultiplied pixmap in place.
pub fn gaussian(pixmap: &mut Pixmap, sigma: f32) {
    if sigma < 0.3 {
        return;
    }
    let (w, h) = (pixmap.width() as usize, pixmap.height() as usize);
    let data = pixmap.data_mut();
    let mut tmp = vec![0u8; data.len()];
    for d in boxes(sigma) {
        rows(data, &mut tmp, w, d);
        columns(&tmp, data, w, h, d);
    }
}

/// One box pass of width `d` along rows. Edges are transparent.
fn rows(src: &[u8], dst: &mut [u8], w: usize, d: usize) {
    // The window covers [i - left, i + right].
    let left = d / 2;
    let right = d - 1 - left;
    let div = Divide::new(d);
    for (src, dst) in src.chunks_exact(w * 4).zip(dst.chunks_exact_mut(w * 4)) {
        let mut sum = [0u32; 4];
        for i in 0..right.min(w) {
            for c in 0..4 {
                sum[c] += src[i * 4 + c] as u32;
            }
        }
        for i in 0..w {
            if i + right < w {
                for c in 0..4 {
                    sum[c] += src[(i + right) * 4 + c] as u32;
                }
            }
            for c in 0..4 {
                dst[i * 4 + c] = div.apply(sum[c]);
            }
            if i >= left {
                for c in 0..4 {
                    sum[c] -= src[(i - left) * 4 + c] as u32;
                }
            }
        }
    }
}

/// The same pass along columns, a whole row of running sums at a time so memory is read in order.
fn columns(src: &[u8], dst: &mut [u8], w: usize, h: usize, d: usize) {
    let left = d / 2;
    let right = d - 1 - left;
    let div = Divide::new(d);
    let row = |i: usize| &src[i * w * 4..(i + 1) * w * 4];
    let mut sum = vec![0u32; w * 4];
    let add = |sum: &mut [u32], i: usize| sum.iter_mut().zip(row(i)).for_each(|(s, v)| *s += *v as u32);
    for i in 0..right.min(h) {
        add(&mut sum, i);
    }
    for (i, out) in dst.chunks_exact_mut(w * 4).enumerate() {
        if i + right < h {
            add(&mut sum, i + right);
        }
        out.iter_mut().zip(&sum).for_each(|(o, s)| *o = div.apply(*s));
        if i >= left {
            sum.iter_mut().zip(row(i - left)).for_each(|(s, v)| *s -= *v as u32);
        }
    }
}

/// Rounded division by a box width, as a multiplication.
struct Divide {
    half: u64,
    by: u64,
}

impl Divide {
    fn new(d: usize) -> Self {
        let d = d as u64;
        Divide { half: d / 2, by: (1u64 << 32).div_ceil(d) }
    }
    fn apply(&self, sum: u32) -> u8 {
        (((sum as u64 + self.half) * self.by) >> 32) as u8
    }
}

#[cfg(test)]
#[test]
fn multiplied_division_is_exact() {
    for d in 1usize..=600 {
        let div = Divide::new(d);
        for sum in 0..=255 * d as u32 {
            assert_eq!(div.apply(sum), ((sum + d as u32 / 2) / d as u32) as u8, "{sum} / {d}");
        }
    }
}
