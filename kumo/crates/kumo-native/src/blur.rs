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
        pass(data, &mut tmp, w, h, d, true);
        pass(&tmp, data, w, h, d, false);
    }
}

/// Blur only a region (x, y, w, h) of a pixmap, in place: the backdrop behind a dialog.
pub fn gaussian_region(pixmap: &mut Pixmap, x: u32, y: u32, w: u32, h: u32, sigma: f32) {
    let (pw, ph) = (pixmap.width(), pixmap.height());
    let (x, y) = (x.min(pw), y.min(ph));
    let (w, h) = (w.min(pw - x), h.min(ph - y));
    if w == 0 || h == 0 {
        return;
    }
    if x == 0 && y == 0 && w == pw && h == ph {
        return gaussian(pixmap, sigma);
    }
    let Some(mut sub) = Pixmap::new(w, h) else { return };
    let stride = pw as usize * 4;
    for row in 0..h as usize {
        let src = (y as usize + row) * stride + x as usize * 4;
        sub.data_mut()[row * w as usize * 4..(row + 1) * w as usize * 4].copy_from_slice(&pixmap.data()[src..src + w as usize * 4]);
    }
    gaussian(&mut sub, sigma);
    for row in 0..h as usize {
        let dst = (y as usize + row) * stride + x as usize * 4;
        pixmap.data_mut()[dst..dst + w as usize * 4].copy_from_slice(&sub.data()[row * w as usize * 4..(row + 1) * w as usize * 4]);
    }
}

/// One box pass of width `d` along rows (`horizontal`) or columns, from `src` into `dst`. Edges are transparent.
fn pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, d: usize, horizontal: bool) {
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let at = |line: usize, i: usize| if horizontal { (line * w + i) * 4 } else { (i * w + line) * 4 };
    // The window covers [i - left, i + right].
    let left = d / 2;
    let right = d - 1 - left;
    let div = d as u32;
    for line in 0..lines {
        let mut sum = [0u32; 4];
        for i in 0..right.min(len) {
            let p = at(line, i);
            for c in 0..4 {
                sum[c] += src[p + c] as u32;
            }
        }
        for i in 0..len {
            let add = i + right;
            if add < len {
                let p = at(line, add);
                for c in 0..4 {
                    sum[c] += src[p + c] as u32;
                }
            }
            let q = at(line, i);
            for c in 0..4 {
                dst[q + c] = ((sum[c] + div / 2) / div) as u8;
            }
            if i >= left {
                let p = at(line, i - left);
                for c in 0..4 {
                    sum[c] -= src[p + c] as u32;
                }
            }
        }
    }
}
