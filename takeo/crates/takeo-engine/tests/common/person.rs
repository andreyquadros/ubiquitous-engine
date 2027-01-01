//! A drawn person: what looks for faces can be tried without a photograph of anybody.

use takeo_media::Nv12Frame;

/// Ellipses, each over the ones before it: middle and radii in heights of the face, from the eyebrows to the chin,
/// around its middle; and the colour (Y, Cb, Cr).
const PARTS: [([f32; 4], [u8; 3]); 21] = [
    ([0.0, 1.55, 1.15, 0.75], [60, 148, 112]),
    ([0.0, 0.75, 0.24, 0.35], [150, 108, 150]),
    ([0.0, -0.18, 0.56, 0.68], [34, 124, 134]),
    ([0.0, 0.02, 0.45, 0.62], [186, 108, 148]),
    ([-0.2, 0.18, 0.12, 0.1], [194, 108, 152]),
    ([0.2, 0.18, 0.12, 0.1], [194, 108, 152]),
    ([-0.19, -0.09, 0.115, 0.075], [150, 112, 146]),
    ([0.19, -0.09, 0.115, 0.075], [150, 112, 146]),
    ([-0.19, -0.08, 0.085, 0.04], [232, 128, 128]),
    ([0.19, -0.08, 0.085, 0.04], [232, 128, 128]),
    ([-0.19, -0.08, 0.042, 0.042], [30, 128, 130]),
    ([0.19, -0.08, 0.042, 0.042], [30, 128, 130]),
    ([-0.195, -0.215, 0.12, 0.026], [50, 124, 134]),
    ([0.195, -0.215, 0.12, 0.026], [50, 124, 134]),
    ([0.0, 0.06, 0.035, 0.12], [172, 108, 150]),
    ([0.0, 0.14, 0.075, 0.035], [172, 108, 150]),
    ([-0.045, 0.165, 0.022, 0.014], [90, 118, 142]),
    ([0.045, 0.165, 0.022, 0.014], [90, 118, 142]),
    ([0.0, 0.32, 0.15, 0.045], [112, 112, 162]),
    ([0.0, 0.32, 0.15, 0.008], [70, 116, 150]),
    ([0.0, 0.41, 0.08, 0.02], [172, 108, 150]),
];
fn colour(x: f32, y: f32) -> Option<[u8; 3]> {
    let covers = |([cx, cy, rx, ry], _): &&([f32; 4], [u8; 3])| {
        ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.0
    };
    PARTS.iter().rev().find(covers).map(|p| p.1)
}

/// Draws the person over a picture. `middle` of the face in 0..1 of it, and the height of the face in 0..1 of its
/// height.
pub fn draw(f: &mut Nv12Frame, middle: (f32, f32), height: f32) {
    let (w, h) = (f.width as usize, f.height as usize);
    let one = |px: &mut u8, channel: usize, x: f32, y: f32, size: f32| {
        let (x, y) = (x - middle.0 * w as f32, y - middle.1 * h as f32);
        // Points close to each other mixed together: no lens is sharper than that.
        const N: usize = 4;
        let near = |i: usize| ((i as f32 + 0.5) / N as f32 - 0.5) * (0.04 * size).max(1.0);
        let mut sum = 0;
        for i in 0..N * N {
            let c = colour((x + near(i % N)) / size, (y + near(i / N)) / size);
            sum += c.map_or(*px, |c| c[channel]) as usize;
        }
        *px = (sum / (N * N)) as u8;
    };
    let size = height * h as f32;
    let span = |middle: f32, before: f32, after: f32, n: usize| {
        let at = |v: f32| (v.max(0.0) as usize).min(n);
        at(middle * n as f32 - before * size)..at(middle * n as f32 + after * size + 2.0)
    };
    for y in span(middle.1, 0.9, 2.4, h) {
        for x in span(middle.0, 1.2, 1.2, w) {
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            one(&mut f.y[y * f.y_stride as usize + x], 0, cx, cy, size);
            if x % 2 == 0 && y % 2 == 0 {
                let i = y / 2 * f.uv_stride as usize + x;
                one(&mut f.uv[i], 1, cx + 0.5, cy + 0.5, size);
                one(&mut f.uv[i + 1], 2, cx + 0.5, cy + 0.5, size);
            }
        }
    }
}

/// The noise of a sensor: without it a drawing is flatter than anything that a camera sees.
pub fn grain(f: &mut Nv12Frame, seed: u32) {
    let mut seed = seed | 1;
    for p in &mut f.y {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *p = p.saturating_add((seed >> 29) as u8);
    }
}
