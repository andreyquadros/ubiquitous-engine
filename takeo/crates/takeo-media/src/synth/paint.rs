//! A few drawing operations on RGBA in memory, enough for a made-up application window: rounded boxes, lines,
//! shadows and a small alphabet of round strokes. Coordinates are those of a 1920x1080 screen.

pub type Rgb = [f32; 3];
pub const fn hex(v: u32) -> Rgb {
    [(v >> 16 & 255) as f32, (v >> 8 & 255) as f32, (v & 255) as f32]
}
pub fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k)
}

pub struct Paint {
    pub px: Vec<u8>,
    w: usize,
    h: usize,
    k: f32,
    /// Everything drawn is moved and scaled around a point: (centre, scale, opacity).
    pub view: ([f32; 2], f32, f32),
}
impl Paint {
    pub fn new(w: usize, h: usize, back: Rgb) -> Self {
        let c = back.map(|v| v as u8);
        Self {
            px: [c[0], c[1], c[2], 255].repeat(w * h),
            w,
            h,
            k: w as f32 / 1920.0,
            view: ([0.0; 2], 1.0, 1.0),
        }
    }
    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        let (c, s, _) = self.view;
        (((x - c[0]) * s + c[0]) * self.k, ((y - c[1]) * s + c[1]) * self.k)
    }
    fn unit(&self) -> f32 {
        self.view.1 * self.k
    }
    /// Calls `f` with the centre of each pixel of an area (in pixels); it answers colour and coverage.
    fn each(&mut self, (x0, y0, x1, y1): (f32, f32, f32, f32), f: impl Fn(f32, f32) -> (Rgb, f32)) {
        let clip = |v: f32, m: usize| (v.max(0.0) as usize).min(m);
        let alpha = self.view.2;
        for y in clip(y0.floor(), self.h)..clip(y1.ceil(), self.h) {
            for x in clip(x0.floor(), self.w)..clip(x1.ceil(), self.w) {
                let (c, a) = f(x as f32 + 0.5, y as f32 + 0.5);
                let a = (a * alpha).clamp(0.0, 1.0);
                if a > 0.0 {
                    let p = &mut self.px[(y * self.w + x) * 4..][..3];
                    for (p, c) in p.iter_mut().zip(c) {
                        *p = (*p as f32 + (c - *p as f32) * a + 0.5) as u8;
                    }
                }
            }
        }
    }
    /// `f` gets the distance to the edge (negative inside) and the height within the box, 0..1. It must not vary
    /// deeper than `deep` pixels inside the edge: that part is most of the area and is filled at once.
    fn rounded(
        &mut self,
        r: [f32; 4],
        radius: f32,
        grow: f32,
        deep: f32,
        f: impl Fn(f32, f32) -> (Rgb, f32),
    ) {
        let (x0, y0) = self.map(r[0], r[1]);
        let (x1, y1) = self.map(r[0] + r[2], r[1] + r[3]);
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hw, hh) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
        let rad = (radius * self.unit()).min(hw).min(hh).max(0.0);
        let height = (y1 - y0).max(1.0);
        let edge = |x: f32, y: f32| {
            let (dx, dy) = ((x - cx).abs() - hw + rad, (y - cy).abs() - hh + rad);
            let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - rad;
            f(d, (y - y0) / height)
        };
        let (left, right) = (x0 - grow, x1 + grow);
        let clip = |v: f32, m: usize| (v.max(0.0) as usize).min(m);
        for row in clip((y0 - grow).floor(), self.h)..clip((y1 + grow).ceil(), self.h) {
            let y = row as f32 + 0.5;
            let line = (row as f32, row as f32 + 1.0);
            let depth = (y - y0).min(y1 - y);
            let inset = if depth < deep + 1.0 {
                f32::MAX
            } else if depth < rad + deep + 1.0 {
                rad + deep + 1.0
            } else {
                deep + 1.0
            };
            if inset * 2.0 >= x1 - x0 {
                self.each((left, line.0, right, line.1), edge);
                continue;
            }
            let (from, to) = (
                clip((x0 + inset).ceil(), self.w),
                clip((x1 - inset).floor(), self.w),
            );
            self.each((left, line.0, from as f32, line.1), edge);
            self.each((to as f32, line.0, right, line.1), edge);
            let (c, a) = f(-deep - 1.0, (y - y0) / height);
            let a = (a * self.view.2).clamp(0.0, 1.0);
            if a <= 0.0 || from >= to {
                continue;
            }
            let add = c.map(|c| c * a + 0.5);
            let keep = 1.0 - a;
            for p in self.px[(row * self.w + from) * 4..(row * self.w + to) * 4].chunks_exact_mut(4) {
                for k in 0..3 {
                    p[k] = (p[k] as f32 * keep + add[k]) as u8;
                }
            }
        }
    }
    /// `r` is x, y, width, height.
    pub fn rect(&mut self, r: [f32; 4], radius: f32, c: Rgb, a: f32) {
        self.rounded(r, radius, 1.0, 1.0, |d, _| (c, (0.5 - d).clamp(0.0, 1.0) * a));
    }
    pub fn gradient(&mut self, r: [f32; 4], radius: f32, top: Rgb, bottom: Rgb) {
        self.rounded(r, radius, 1.0, 1.0, |d, v| {
            (mix(top, bottom, v.clamp(0.0, 1.0)), (0.5 - d).clamp(0.0, 1.0))
        });
    }
    pub fn border(&mut self, r: [f32; 4], radius: f32, width: f32, c: Rgb, a: f32) {
        let w = (width * self.unit()).max(1.0) / 2.0;
        self.rounded(r, radius, w + 1.0, w + 1.0, |d, _| {
            (c, (w + 0.5 - d.abs()).clamp(0.0, 1.0) * a)
        });
    }
    pub fn shadow(&mut self, r: [f32; 4], radius: f32, size: f32, a: f32) {
        let s = size * self.unit();
        let r = [r[0], r[1] + size * 0.3, r[2], r[3]];
        self.rounded(r, radius, s, 0.0, |d, _| {
            (hex(0x101430), (1.0 - d / s).clamp(0.0, 1.0).powi(2) * a)
        });
    }
    pub fn line(&mut self, pts: &[[f32; 2]], width: f32, c: Rgb) {
        let p: Vec<(f32, f32)> = pts.iter().map(|p| self.map(p[0], p[1])).collect();
        self.strokes(&[p], width * self.unit(), c);
    }
    fn strokes(&mut self, lines: &[Vec<(f32, f32)>], width: f32, c: Rgb) {
        let half = width.max(1.0) / 2.0;
        // One area at a time per segment would darken the joints, so a pixel takes the nearest of all.
        let all = lines.iter().flatten();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in all {
            (x0, x1) = (x0.min(p.0), x1.max(p.0));
            (y0, y1) = (y0.min(p.1), y1.max(p.1));
        }
        let m = half + 1.0;
        self.each((x0 - m, y0 - m, x1 + m, y1 + m), |x, y| {
            let mut best = f32::MAX;
            for l in lines {
                for s in l.windows(2) {
                    let (a, b) = (s[0], s[1]);
                    // Far to the side: this segment cannot be the one that covers the pixel.
                    if x < a.0.min(b.0) - m || x > a.0.max(b.0) + m {
                        continue;
                    }
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let t = ((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(1e-6);
                    let t = t.clamp(0.0, 1.0);
                    best = best.min((x - a.0 - dx * t).hypot(y - a.1 - dy * t));
                }
            }
            (c, (half + 0.5 - best).clamp(0.0, 1.0))
        });
    }
    /// `size` is the height of the capitals. Returns the width.
    pub fn text(&mut self, x: f32, y: f32, size: f32, weight: f32, c: Rgb, s: &str) -> f32 {
        let u = size / 7.0;
        let mut at = x;
        for ch in s.chars() {
            let (w, strokes) = glyph(ch);
            let lines: Vec<Vec<(f32, f32)>> = strokes
                .iter()
                .map(|s| {
                    s.points()
                        .iter()
                        .map(|p| self.map(at + p.0 * u, y + p.1 * u))
                        .collect()
                })
                .collect();
            if !lines.is_empty() {
                self.strokes(&lines, size * weight * self.unit(), c);
            }
            at += (w + 1.55) * u;
        }
        at - x
    }
}

enum Stroke {
    L(&'static [(f32, f32)]),
    /// Centre, radii, and the angles it goes through, clockwise from the right, in degrees.
    A(f32, f32, f32, f32, f32, f32),
}
use Stroke::{A, L};
impl Stroke {
    fn points(&self) -> Vec<(f32, f32)> {
        match *self {
            L([p]) => vec![*p, (p.0 + 0.01, p.1)],
            L(p) => p.to_vec(),
            A(cx, cy, rx, ry, a, b) => (0..=20)
                .map(|i| {
                    let (s, c) = (a + (b - a) * i as f32 / 20.0).to_radians().sin_cos();
                    (cx + rx * c, cy + ry * s)
                })
                .collect(),
        }
    }
}
/// Capitals go from 0 to 7, small letters from 2.5; the base line is at 7.
fn glyph(c: char) -> (f32, Vec<Stroke>) {
    let bowl = || A(2.2, 4.75, 2.2, 2.25, 0.0, 360.0);
    let accent = |base: char, s: Stroke| {
        let (w, mut g) = glyph(base);
        g.push(s);
        (w, g)
    };
    match c {
        'a' => (4.4, vec![bowl(), L(&[(4.4, 2.5), (4.4, 7.0)])]),
        'b' => (4.4, vec![bowl(), L(&[(0.0, 0.0), (0.0, 7.0)])]),
        'c' => (3.8, vec![A(2.2, 4.75, 2.2, 2.25, 45.0, 315.0)]),
        'd' => (4.4, vec![bowl(), L(&[(4.4, 0.0), (4.4, 7.0)])]),
        'e' => (
            4.4,
            vec![
                A(2.2, 4.75, 2.2, 2.25, 40.0, 360.0),
                L(&[(0.0, 4.75), (4.4, 4.75)]),
            ],
        ),
        'f' => (
            2.4,
            vec![
                A(2.2, 1.4, 1.2, 1.3, 180.0, 280.0),
                L(&[(1.0, 1.4), (1.0, 7.0)]),
                L(&[(0.0, 2.7), (2.2, 2.7)]),
            ],
        ),
        'g' => (
            4.4,
            vec![
                bowl(),
                L(&[(4.4, 2.5), (4.4, 7.2)]),
                A(2.2, 7.2, 2.2, 1.9, 0.0, 150.0),
            ],
        ),
        'h' => (
            4.0,
            vec![
                L(&[(0.0, 0.0), (0.0, 7.0)]),
                A(2.0, 4.6, 2.0, 2.1, 180.0, 360.0),
                L(&[(4.0, 4.6), (4.0, 7.0)]),
            ],
        ),
        'i' => (0.2, vec![L(&[(0.1, 2.6), (0.1, 7.0)]), L(&[(0.1, 0.7)])]),
        'j' => (
            0.8,
            vec![
                L(&[(0.7, 2.6), (0.7, 7.4)]),
                A(-0.7, 7.4, 1.4, 1.6, 0.0, 85.0),
                L(&[(0.7, 0.7)]),
            ],
        ),
        'k' => (
            3.4,
            vec![
                L(&[(0.0, 0.0), (0.0, 7.0)]),
                L(&[(3.2, 2.6), (0.0, 5.3)]),
                L(&[(1.3, 4.3), (3.4, 7.0)]),
            ],
        ),
        'l' => (0.2, vec![L(&[(0.1, 0.0), (0.1, 7.0)])]),
        'm' => (
            6.4,
            vec![
                L(&[(0.0, 2.6), (0.0, 7.0)]),
                A(1.6, 4.2, 1.6, 1.7, 180.0, 360.0),
                L(&[(3.2, 4.2), (3.2, 7.0)]),
                A(4.8, 4.2, 1.6, 1.7, 180.0, 360.0),
                L(&[(6.4, 4.2), (6.4, 7.0)]),
            ],
        ),
        'n' => (
            4.0,
            vec![
                L(&[(0.0, 2.6), (0.0, 7.0)]),
                A(2.0, 4.6, 2.0, 2.1, 180.0, 360.0),
                L(&[(4.0, 4.6), (4.0, 7.0)]),
            ],
        ),
        'o' => (4.4, vec![bowl()]),
        'p' => (4.4, vec![bowl(), L(&[(0.0, 2.6), (0.0, 9.2)])]),
        'q' => (4.4, vec![bowl(), L(&[(4.4, 2.6), (4.4, 9.2)])]),
        'r' => (
            2.3,
            vec![L(&[(0.0, 2.6), (0.0, 7.0)]), A(1.9, 4.5, 1.9, 1.9, 180.0, 285.0)],
        ),
        's' => (
            3.3,
            vec![L(&[
                (3.1, 3.2),
                (2.5, 2.65),
                (1.6, 2.5),
                (0.7, 2.7),
                (0.2, 3.3),
                (0.4, 4.1),
                (1.2, 4.55),
                (2.2, 4.85),
                (3.0, 5.3),
                (3.25, 6.0),
                (2.7, 6.75),
                (1.6, 7.0),
                (0.6, 6.8),
                (0.0, 6.2),
            ])],
        ),
        't' => (
            2.4,
            vec![
                L(&[(1.0, 0.9), (1.0, 5.8)]),
                A(2.2, 5.8, 1.2, 1.2, 180.0, 80.0),
                L(&[(0.0, 2.7), (2.3, 2.7)]),
            ],
        ),
        'u' => (
            4.0,
            vec![
                L(&[(0.0, 2.6), (0.0, 4.9)]),
                A(2.0, 4.9, 2.0, 2.1, 180.0, 0.0),
                L(&[(4.0, 2.6), (4.0, 7.0)]),
            ],
        ),
        'v' => (4.0, vec![L(&[(0.0, 2.6), (2.0, 7.0), (4.0, 2.6)])]),
        'x' => (
            3.8,
            vec![L(&[(0.0, 2.6), (3.8, 7.0)]), L(&[(3.8, 2.6), (0.0, 7.0)])],
        ),
        'z' => (3.6, vec![L(&[(0.0, 2.6), (3.6, 2.6), (0.0, 7.0), (3.6, 7.0)])]),
        'ó' => accent('o', L(&[(2.0, 1.5), (3.0, 0.3)])),
        'á' => accent('a', L(&[(2.0, 1.5), (3.0, 0.3)])),
        'é' => accent('e', L(&[(2.0, 1.5), (3.0, 0.3)])),
        'í' => (
            0.2,
            vec![L(&[(0.1, 2.6), (0.1, 7.0)]), L(&[(0.0, 1.4), (0.9, 0.3)])],
        ),
        'ã' => accent('a', L(&[(0.9, 1.2), (1.6, 0.7), (2.6, 1.2), (3.4, 0.7)])),
        'õ' => accent('o', L(&[(0.9, 1.2), (1.6, 0.7), (2.6, 1.2), (3.4, 0.7)])),
        'ç' => accent('c', L(&[(2.3, 7.0), (2.6, 8.0), (1.6, 8.6)])),
        'A' => (
            5.4,
            vec![
                L(&[(0.0, 7.0), (2.7, 0.0), (5.4, 7.0)]),
                L(&[(1.0, 4.7), (4.4, 4.7)]),
            ],
        ),
        'B' => (
            4.2,
            vec![
                L(&[(2.4, 3.3), (0.0, 3.3), (0.0, 0.0), (2.4, 0.0)]),
                A(2.4, 1.65, 1.5, 1.65, -90.0, 90.0),
                L(&[(0.0, 3.3), (0.0, 7.0), (2.4, 7.0)]),
                A(2.4, 5.15, 1.8, 1.85, -90.0, 90.0),
            ],
        ),
        'C' => (5.6, vec![A(3.4, 3.5, 3.4, 3.5, 48.0, 312.0)]),
        'D' => (
            5.2,
            vec![
                L(&[(1.8, 0.0), (0.0, 0.0), (0.0, 7.0), (1.8, 7.0)]),
                A(1.8, 3.5, 3.4, 3.5, -90.0, 90.0),
            ],
        ),
        'E' => (
            3.9,
            vec![
                L(&[(3.9, 0.0), (0.0, 0.0), (0.0, 7.0), (3.9, 7.0)]),
                L(&[(0.0, 3.4), (3.4, 3.4)]),
            ],
        ),
        'F' => (
            3.8,
            vec![
                L(&[(3.8, 0.0), (0.0, 0.0), (0.0, 7.0)]),
                L(&[(0.0, 3.4), (3.3, 3.4)]),
            ],
        ),
        'G' => (
            6.0,
            vec![A(3.4, 3.5, 3.4, 3.5, 0.0, 315.0), L(&[(3.8, 3.5), (6.8, 3.5)])],
        ),
        'I' => (0.2, vec![L(&[(0.1, 0.0), (0.1, 7.0)])]),
        'J' => (
            3.2,
            vec![L(&[(3.2, 0.0), (3.2, 5.1)]), A(1.6, 5.1, 1.6, 1.9, 0.0, 170.0)],
        ),
        'L' => (3.6, vec![L(&[(0.0, 0.0), (0.0, 7.0), (3.6, 7.0)])]),
        'M' => (
            6.0,
            vec![L(&[(0.0, 7.0), (0.0, 0.0), (3.0, 4.6), (6.0, 0.0), (6.0, 7.0)])],
        ),
        'N' => (5.0, vec![L(&[(0.0, 7.0), (0.0, 0.0), (5.0, 7.0), (5.0, 0.0)])]),
        'O' => (6.8, vec![A(3.4, 3.5, 3.4, 3.5, 0.0, 360.0)]),
        'P' => (
            4.4,
            vec![
                L(&[(2.4, 3.9), (0.0, 3.9)]),
                L(&[(0.0, 7.0), (0.0, 0.0), (2.4, 0.0)]),
                A(2.4, 1.95, 2.0, 1.95, -90.0, 90.0),
            ],
        ),
        'R' => (
            4.6,
            vec![
                L(&[(2.4, 3.7), (0.0, 3.7)]),
                L(&[(0.0, 7.0), (0.0, 0.0), (2.4, 0.0)]),
                A(2.4, 1.85, 2.0, 1.85, -90.0, 90.0),
                L(&[(2.2, 3.7), (4.6, 7.0)]),
            ],
        ),
        'S' => (
            4.2,
            vec![L(&[
                (4.1, 1.1),
                (3.2, 0.2),
                (2.0, 0.0),
                (0.8, 0.4),
                (0.2, 1.5),
                (0.6, 2.7),
                (1.9, 3.3),
                (3.2, 3.8),
                (4.2, 4.8),
                (4.0, 6.1),
                (3.0, 6.9),
                (1.8, 7.0),
                (0.6, 6.6),
                (0.0, 5.7),
            ])],
        ),
        'T' => (
            4.6,
            vec![L(&[(0.0, 0.0), (4.6, 0.0)]), L(&[(2.3, 0.0), (2.3, 7.0)])],
        ),
        'V' => (5.2, vec![L(&[(0.0, 0.0), (2.6, 7.0), (5.2, 0.0)])]),
        '0' => (4.4, vec![A(2.2, 3.5, 2.2, 3.5, 0.0, 360.0)]),
        '1' => (2.0, vec![L(&[(0.0, 1.6), (1.9, 0.0), (1.9, 7.0)])]),
        '2' => (
            4.0,
            vec![
                A(2.0, 2.0, 2.0, 2.0, 180.0, 380.0),
                L(&[(3.88, 2.7), (0.0, 7.0), (4.1, 7.0)]),
            ],
        ),
        '3' => (
            4.0,
            vec![
                A(1.9, 1.8, 1.8, 1.8, 200.0, 450.0),
                A(1.9, 5.3, 2.1, 1.7, -90.0, 160.0),
            ],
        ),
        '4' => (4.6, vec![L(&[(3.4, 7.0), (3.4, 0.0), (0.0, 5.0), (4.6, 5.0)])]),
        '5' => (
            4.0,
            vec![
                L(&[(3.7, 0.0), (0.7, 0.0), (0.4, 3.1)]),
                A(1.8, 4.7, 2.2, 2.3, 230.0, 510.0),
            ],
        ),
        '6' => (
            4.2,
            vec![A(2.1, 4.8, 2.1, 2.2, 0.0, 360.0), L(&[(3.2, 0.0), (0.4, 3.7)])],
        ),
        '7' => (4.0, vec![L(&[(0.0, 0.0), (4.0, 0.0), (1.3, 7.0)])]),
        '8' => (
            4.2,
            vec![
                A(2.1, 1.8, 1.7, 1.8, 0.0, 360.0),
                A(2.1, 5.3, 2.1, 1.7, 0.0, 360.0),
            ],
        ),
        '9' => (
            4.2,
            vec![A(2.1, 2.2, 2.1, 2.2, 0.0, 360.0), L(&[(3.8, 3.3), (1.0, 7.0)])],
        ),
        '+' => (
            3.8,
            vec![L(&[(1.9, 1.7), (1.9, 5.5)]), L(&[(0.0, 3.6), (3.8, 3.6)])],
        ),
        '-' => (2.4, vec![L(&[(0.0, 4.2), (2.4, 4.2)])]),
        '%' => (
            5.6,
            vec![
                L(&[(4.8, 0.0), (0.8, 7.0)]),
                A(1.2, 1.4, 1.2, 1.4, 0.0, 360.0),
                A(4.4, 5.6, 1.2, 1.4, 0.0, 360.0),
            ],
        ),
        '.' => (0.2, vec![L(&[(0.1, 6.9)])]),
        ',' => (0.4, vec![L(&[(0.3, 6.8), (0.0, 8.2)])]),
        ':' => (0.2, vec![L(&[(0.1, 3.2)]), L(&[(0.1, 6.6)])]),
        _ => (1.6, vec![]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_letter_on_the_screen_exists() {
        let shown = include_str!("ui.rs");
        // Text between quotes on the lines that draw it or list it.
        for c in shown
            .split('"')
            .skip(1)
            .step_by(2)
            .flat_map(str::chars)
            .filter(|c| c.is_alphanumeric())
        {
            assert!(!glyph(c).1.is_empty(), "{c}");
        }
    }
}
