//! Animated GIF with a palette per frame, blue-noise dithering and only the pixels that changed.
//!
//! What stays still is left transparent instead of written again. That is most of a screen recording: it makes
//! the file several times smaller, and a still area cannot flicker when the palette changes.

use crate::*;
use ::gif::{Encoder as GifEncoder, EncodingError, Frame, Repeat};
use std::borrow::Cow;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::OnceLock;
use takeo_core::model::new_id;

#[derive(Debug, Clone, Copy)]
pub struct GifOptions {
    /// Colours per frame, 2..=255. Fewer make a smaller file.
    pub colors: u16,
    pub dither: bool,
    pub looped: bool,
}
impl Default for GifOptions {
    fn default() -> Self {
        Self {
            colors: 255,
            dither: true,
            looped: true,
        }
    }
}

/// A pixel that moved less than this, per channel, did not change: video noise would defeat the transparency.
const SAME: u8 = 3;

pub struct GifWriter {
    enc: Option<GifEncoder<BufWriter<File>>>,
    path: PathBuf,
    part: PathBuf,
    width: usize,
    height: usize,
    opts: GifOptions,
    /// What the viewer sees after the frames written so far.
    shown: Vec<[u8; 3]>,
    /// The picture each of those pixels was made from: comparing with `shown` would take the dither for movement.
    source: Vec<[u8; 3]>,
    /// The frame waiting to know how long it lasts.
    held: Option<(Us, Vec<u8>)>,
    /// Time already written, in hundredths of a second.
    clock: i64,
    start: Option<Us>,
    any: bool,
}
fn wrap(e: EncodingError) -> MediaError {
    match e {
        EncodingError::Io(e) => MediaError::Io(e),
        e => MediaError::Backend(format!("GIF: {e}")),
    }
}
impl GifWriter {
    pub fn create(path: &Path, width: u32, height: u32, opts: GifOptions) -> Result<Self> {
        let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
            return Err(MediaError::Unsupported(format!("GIF de {width}x{height}")));
        };
        if w == 0 || h == 0 {
            return Err(MediaError::Unsupported(format!("GIF de {width}x{height}")));
        }
        let part = path.with_file_name(format!(".{}.gif", new_id("takeo")));
        let file = BufWriter::with_capacity(256 << 10, File::create(&part)?);
        let mut me = Self {
            enc: None,
            path: path.into(),
            part,
            width: w as usize,
            height: h as usize,
            opts: GifOptions {
                colors: opts.colors.clamp(2, 255),
                ..opts
            },
            shown: vec![[0; 3]; w as usize * h as usize],
            source: vec![[0; 3]; w as usize * h as usize],
            held: None,
            clock: 0,
            start: None,
            any: false,
        };
        let mut enc = GifEncoder::new(file, w, h, &[]).map_err(wrap)?;
        if opts.looped {
            enc.set_repeat(Repeat::Infinite).map_err(wrap)?;
        }
        me.enc = Some(enc);
        Ok(me)
    }
    /// Tightly packed RGBA; alpha is ignored. Frames closer than 20 ms to the previous one replace it: browsers
    /// slow down anything faster than that.
    pub fn push(&mut self, rgba: &[u8], pts: Us) -> Result<()> {
        if rgba.len() != self.width * self.height * 4 {
            return Err(MediaError::Unsupported("quadro de tamanho errado no GIF".into()));
        }
        let start = *self.start.get_or_insert(pts);
        let pts = pts - start;
        if let Some((at, held)) = self.held.take() {
            if pts <= at || centis(pts) - self.clock.max(centis(at)) < 2 {
                self.held = Some((at.min(pts), rgba.to_vec()));
                return Ok(());
            }
            self.write(&held, pts)?;
        }
        self.held = Some((pts, rgba.to_vec()));
        Ok(())
    }
    /// `end` is the time where the last frame stops, on the clock of `push`.
    pub fn finish(mut self, end: Us) -> Result<()> {
        let Some((at, held)) = self.held.take() else {
            return Err(MediaError::Backend("nenhum quadro para o GIF".into()));
        };
        let end = (end - self.start.unwrap_or(0)).max(at + 20_000);
        self.write(&held, end)?;
        if let Some(enc) = self.enc.take() {
            // The trailer is written here.
            let mut f = enc.into_inner().map_err(wrap)?;
            f.flush()?;
        }
        std::fs::rename(&self.part, &self.path)?;
        Ok(())
    }
    /// Writes the frame that lasts until `until`.
    fn write(&mut self, rgba: &[u8], until: Us) -> Result<()> {
        // From the absolute time, so that rounding to hundredths never adds up.
        let delay = (centis(until) - self.clock).clamp(2, u16::MAX as i64);
        self.clock += delay;
        let (w, h) = (self.width, self.height);
        let changed = |i: usize| {
            let (p, s) = (&rgba[i * 4..i * 4 + 3], &self.source[i]);
            !self.any || (0..3).any(|c| p[c].abs_diff(s[c]) > SAME)
        };
        // Smallest rectangle with every change.
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        let mut mask = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                if changed(y * w + x) {
                    mask[y * w + x] = true;
                    (x0, x1) = (x0.min(x), x1.max(x + 1));
                    (y0, y1) = (y0.min(y), y1.max(y + 1));
                }
            }
        }
        if x1 == 0 {
            // Nothing moved; one transparent pixel carries the time.
            (x0, y0, x1, y1) = (0, 0, 1, 1);
        }
        let mut hist = Histogram::default();
        for y in y0..y1 {
            for x in x0..x1 {
                if mask[y * w + x] {
                    let i = (y * w + x) * 4;
                    hist.add([rgba[i], rgba[i + 1], rgba[i + 2]]);
                }
            }
        }
        let palette = hist.palette(self.opts.colors as usize);
        let clear = palette.len() as u8;
        let mut pick = Picker::new(&palette, self.opts.dither);
        let mut px = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * w + x;
                if !mask[i] {
                    px.push(clear);
                    continue;
                }
                self.source[i] = [rgba[i * 4], rgba[i * 4 + 1], rgba[i * 4 + 2]];
                let k = pick.index(self.source[i], x, y);
                // The dither may land on what is already there.
                if self.any && self.shown[i] == palette[k as usize] {
                    px.push(clear);
                } else {
                    self.shown[i] = palette[k as usize];
                    px.push(k);
                }
            }
        }
        self.any = true;
        let mut colors: Vec<u8> = palette.iter().flatten().copied().collect();
        colors.extend([0; 3]);
        let frame = Frame {
            delay: delay as u16,
            dispose: ::gif::DisposalMethod::Keep,
            transparent: Some(clear),
            left: x0 as u16,
            top: y0 as u16,
            width: (x1 - x0) as u16,
            height: (y1 - y0) as u16,
            palette: Some(colors),
            buffer: Cow::Owned(px),
            ..Default::default()
        };
        match &mut self.enc {
            Some(e) => e.write_frame(&frame).map_err(wrap),
            None => Err(MediaError::Backend("GIF já finalizado".into())),
        }
    }
}
impl Drop for GifWriter {
    fn drop(&mut self) {
        // Closed first, or Windows refuses to remove it. After `finish` it no longer exists.
        drop(self.enc.take());
        let _ = std::fs::remove_file(&self.part);
    }
}
fn centis(t: Us) -> i64 {
    (t + 5_000).div_euclid(10_000)
}

// ---------------------------------------------------------------------------------------------- palette

/// Colours with 6 bits per channel, and the exact mean of what fell in each.
struct Histogram {
    bins: Vec<[u32; 4]>,
    used: Vec<u32>,
}
impl Default for Histogram {
    fn default() -> Self {
        Self {
            bins: vec![[0; 4]; 1 << 18],
            used: vec![],
        }
    }
}
#[derive(Clone, Copy)]
struct Point {
    c: [f32; 3],
    n: f32,
}
impl Histogram {
    fn add(&mut self, c: [u8; 3]) {
        let i = (c[0] as usize >> 2) << 12 | (c[1] as usize >> 2) << 6 | c[2] as usize >> 2;
        let b = &mut self.bins[i];
        if b[3] == 0 {
            self.used.push(i as u32);
        }
        for k in 0..3 {
            b[k] = b[k].saturating_add(c[k] as u32);
        }
        b[3] += 1;
    }
    /// Splits the colours where they differ the most, then lets each palette entry settle in the middle of what
    /// it represents.
    fn palette(&self, max: usize) -> Vec<[u8; 3]> {
        let mut points: Vec<Point> = self
            .used
            .iter()
            .map(|i| {
                let b = self.bins[*i as usize];
                let n = b[3] as f32;
                Point {
                    c: [b[0], b[1], b[2]].map(|v| v as f32 / n),
                    // Large flat areas matter more, but a small red button must keep its red.
                    n: n.powf(0.6),
                }
            })
            .collect();
        if points.is_empty() {
            return vec![[0; 3]];
        }
        // The order in which colours were met must not matter.
        points.sort_by(|a, b| a.c.partial_cmp(&b.c).unwrap_or(std::cmp::Ordering::Equal));
        // (range of `points`, axis to split, how bad it is)
        let measure = |p: &[Point]| -> (usize, f32) {
            let n: f32 = p.iter().map(|p| p.n).sum();
            (0..3)
                .map(|k| {
                    let m = p.iter().map(|p| p.c[k] * p.n).sum::<f32>() / n;
                    // Eyes weigh green most and blue least.
                    let w = [0.6, 1.0, 0.35][k];
                    (k, p.iter().map(|p| (p.c[k] - m).powi(2) * p.n).sum::<f32>() * w)
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((0, 0.0))
        };
        let first = measure(&points);
        let mut boxes = vec![(0..points.len(), first.0, first.1)];
        while boxes.len() < max {
            let Some(i) = (0..boxes.len())
                .filter(|i| boxes[*i].0.len() > 1 && boxes[*i].2 > 0.0)
                .max_by(|a, b| boxes[*a].2.total_cmp(&boxes[*b].2))
            else {
                break;
            };
            let (r, axis, _) = boxes.swap_remove(i);
            let p = &mut points[r.clone()];
            p.sort_by(|a, b| a.c[axis].total_cmp(&b.c[axis]));
            let n: f32 = p.iter().map(|p| p.n).sum();
            let mean = p.iter().map(|p| p.c[axis] * p.n).sum::<f32>() / n;
            let cut = p.partition_point(|p| p.c[axis] <= mean).clamp(1, p.len() - 1);
            let (a, b) = (measure(&p[..cut]), measure(&p[cut..]));
            boxes.push((r.start..r.start + cut, a.0, a.1));
            boxes.push((r.start + cut..r.end, b.0, b.1));
        }
        let mut centers: Vec<[f32; 3]> = boxes
            .iter()
            .map(|(r, ..)| mean_of(points[r.clone()].iter()))
            .collect();
        for _ in 0..3 {
            let mut sum = vec![[0f32; 4]; centers.len()];
            for p in &points {
                let s = &mut sum[nearest(&centers, p.c).0];
                for (s, c) in s.iter_mut().zip(&p.c) {
                    *s += c * p.n;
                }
                s[3] += p.n;
            }
            for (c, s) in centers.iter_mut().zip(&sum) {
                if s[3] > 0.0 {
                    *c = [s[0] / s[3], s[1] / s[3], s[2] / s[3]];
                }
            }
        }
        let mut out: Vec<[u8; 3]> = centers.iter().map(|c| c.map(|v| v.round() as u8)).collect();
        // Similar colours side by side compress a little better, and it drops duplicates.
        out.sort_unstable();
        out.dedup();
        out
    }
}
fn mean_of<'a>(p: impl Iterator<Item = &'a Point>) -> [f32; 3] {
    let mut s = [0f32; 4];
    for p in p {
        for (s, c) in s.iter_mut().zip(&p.c) {
            *s += c * p.n;
        }
        s[3] += p.n;
    }
    let n = s[3].max(1e-9);
    [s[0] / n, s[1] / n, s[2] / n]
}
fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    d[0] * d[0] * 0.6 + d[1] * d[1] + d[2] * d[2] * 0.35
}
fn nearest(p: &[[f32; 3]], c: [f32; 3]) -> (usize, f32) {
    let mut best = (0, f32::MAX);
    for (i, p) in p.iter().enumerate() {
        let d = dist(*p, c);
        if d < best.1 {
            best = (i, d);
        }
    }
    best
}

/// Chooses between the two palette colours that surround a colour, by a fixed pattern: a flat area whose colour
/// is in the palette stays flat, which adding noise to the picture would spoil.
struct Picker<'a> {
    palette: &'a [[u8; 3]],
    points: Vec<[f32; 3]>,
    dither: bool,
    /// Direct-mapped by colour: (colour, first, second, share of the second).
    memo: Vec<(u32, u8, u8, u8)>,
}
impl<'a> Picker<'a> {
    fn new(palette: &'a [[u8; 3]], dither: bool) -> Self {
        Self {
            palette,
            points: palette.iter().map(|c| c.map(|v| v as f32)).collect(),
            dither,
            memo: vec![(u32::MAX, 0, 0, 0); 1 << 15],
        }
    }
    fn index(&mut self, c: [u8; 3], x: usize, y: usize) -> u8 {
        let key = u32::from_be_bytes([0, c[0], c[1], c[2]]);
        let slot = (key.wrapping_mul(0x9E37_79B1) >> 17) as usize;
        if self.memo[slot].0 != key {
            let f = c.map(|v| v as f32);
            let (a, d) = nearest(&self.points, f);
            let (mut b, mut share) = (a, 0f32);
            if self.dither && d > 2.0 {
                // Reflect the error: the best partner is on the other side.
                let p = self.points[a];
                let o = [0, 1, 2].map(|k| 2.0 * f[k] - p[k]);
                b = nearest(&self.points, o).0;
                let q = self.points[b];
                let v = [0, 1, 2].map(|k| q[k] - p[k]);
                let len: f32 = v.iter().map(|v| v * v).sum();
                // Far apart, the pattern would be worse than the wrong colour.
                if len > 0.0 && len < 90.0 * 90.0 {
                    let dot: f32 = (0..3).map(|k| (f[k] - p[k]) * v[k]).sum();
                    share = (dot / len).clamp(0.0, 0.5);
                }
            }
            self.memo[slot] = (key, a as u8, b as u8, (share * 255.0) as u8);
        }
        let (_, a, b, share) = self.memo[slot];
        debug_assert!((a as usize) < self.palette.len());
        if share > blue_noise()[(y % TILE) * TILE + x % TILE] {
            b
        } else {
            a
        }
    }
}

const TILE: usize = 64;
/// Thresholds spread so that no two similar ones are close (void and cluster). It reads as fine grain, where the
/// usual Bayer matrix draws a visible cross-hatch.
fn blue_noise() -> &'static [u8] {
    static T: OnceLock<Vec<u8>> = OnceLock::new();
    T.get_or_init(|| {
        const N: usize = TILE * TILE;
        // Influence of a point over its surroundings, on a torus.
        const R: i32 = 7;
        let kernel: Vec<(i32, i32, f32)> = (-R..=R)
            .flat_map(|y| {
                (-R..=R).map(move |x| (x, y, (-((x * x + y * y) as f32) / (2.0 * 1.9f32 * 1.9)).exp()))
            })
            .collect();
        let mut energy = vec![0f32; N];
        let put = |energy: &mut [f32], at: usize, sign: f32| {
            let (x, y) = ((at % TILE) as i32, (at / TILE) as i32);
            for (dx, dy, v) in &kernel {
                let i = ((y + dy).rem_euclid(TILE as i32) as usize) * TILE
                    + (x + dx).rem_euclid(TILE as i32) as usize;
                energy[i] += v * sign;
            }
        };
        let mut set = vec![false; N];
        let mut seed = 0x2545_F491u32;
        let start = N / 10;
        let mut count = 0;
        while count < start {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let i = seed as usize % N;
            if !set[i] {
                set[i] = true;
                put(&mut energy, i, 1.0);
                count += 1;
            }
        }
        let find = |energy: &[f32], set: &[bool], on: bool| -> usize {
            let it = (0..N).filter(|i| set[*i] == on);
            if on {
                it.max_by(|a, b| energy[*a].total_cmp(&energy[*b])).unwrap_or(0)
            } else {
                it.min_by(|a, b| energy[*a].total_cmp(&energy[*b])).unwrap_or(0)
            }
        };
        // Move points from the tightest cluster to the largest void until nothing improves.
        for _ in 0..N {
            let a = find(&energy, &set, true);
            set[a] = false;
            put(&mut energy, a, -1.0);
            let b = find(&energy, &set, false);
            set[b] = true;
            put(&mut energy, b, 1.0);
            if a == b {
                break;
            }
        }
        let mut rank = vec![0usize; N];
        let (mut s, mut e) = (set.clone(), energy.clone());
        for r in (0..start).rev() {
            let a = find(&e, &s, true);
            s[a] = false;
            put(&mut e, a, -1.0);
            rank[a] = r;
        }
        for r in start..N {
            let b = find(&energy, &set, false);
            set[b] = true;
            put(&mut energy, b, 1.0);
            rank[b] = r;
        }
        rank.iter().map(|r| (r * 255 / N) as u8).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use takeo_core::time::MS;

    fn read(p: &Path) -> Vec<(u16, Vec<u8>, (u16, u16))> {
        let mut o = ::gif::DecodeOptions::new();
        o.set_color_output(::gif::ColorOutput::RGBA);
        let mut d = o.read_info(File::open(p).unwrap()).unwrap();
        let (w, h) = (d.width() as usize, d.height() as usize);
        let mut screen = vec![0u8; w * h * 4];
        let mut out = vec![];
        while let Some(f) = d.read_next_frame().unwrap() {
            for (j, row) in f.buffer.chunks(f.width as usize * 4).enumerate() {
                for (i, p) in row.chunks(4).enumerate() {
                    if p[3] > 0 {
                        let at = ((j + f.top as usize) * w + i + f.left as usize) * 4;
                        screen[at..at + 4].copy_from_slice(p);
                    }
                }
            }
            out.push((f.delay, screen.clone(), (f.width, f.height)));
        }
        out
    }
    fn picture(w: usize, h: usize, x0: usize) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                if (x0..x0 + 20).contains(&x) && (10..30).contains(&y) {
                    [255, 90, 54, 255]
                } else {
                    [(x * 255 / w) as u8, (y * 255 / h) as u8, 120, 255]
                }
            })
            .collect()
    }
    /// Mean of a small area, which is what the eye sees of a dithered picture.
    fn blurred(p: &[u8], w: usize, x: usize, y: usize) -> [f32; 3] {
        let mut s = [0f32; 3];
        for j in y..y + 8 {
            for i in x..x + 8 {
                for (k, s) in s.iter_mut().enumerate() {
                    *s += p[(j * w + i) * 4 + k] as f32 / 64.0;
                }
            }
        }
        s
    }

    #[test]
    fn pictures_and_times_survive() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.gif");
        let (w, h) = (160, 96);
        let mut g = GifWriter::create(&p, w as u32, h as u32, GifOptions::default()).unwrap();
        // 30 frames per second does not divide into hundredths.
        for i in 0..30 {
            g.push(&picture(w, h, i * 3), i as i64 * 1_000_000 / 30).unwrap();
        }
        assert!(!p.exists());
        g.finish(1_000_000).unwrap();
        let f = read(&p);
        assert_eq!(f.len(), 30);
        assert_eq!(f.iter().map(|f| f.0 as u32).sum::<u32>(), 100);
        for (i, (_, px, _)) in f.iter().enumerate() {
            let want = picture(w, h, i * 3);
            for (x, y) in [(120, 8), (140, 80), (8, 60), (72, 40)] {
                let (a, b) = (blurred(&want, w, x, y), blurred(px, w, x, y));
                for k in 0..3 {
                    assert!((a[k] - b[k]).abs() < 5.0, "frame {i} at {x},{y}: {a:?} {b:?}");
                }
            }
        }
        // Only the square moved.
        assert!(f[1].2 .0 <= 24 && f[1].2 .1 == 20, "{:?}", f[1].2);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }
    #[test]
    fn a_still_picture_costs_almost_nothing_and_flat_colours_stay_flat() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.gif");
        let mut g = GifWriter::create(&p, 160, 96, GifOptions::default()).unwrap();
        g.push(&picture(160, 96, 0), 0).unwrap();
        g.push(&picture(160, 96, 0), 100 * MS).unwrap();
        // Compression noise is not movement.
        let noisy: Vec<u8> = picture(160, 96, 0).iter().map(|v| v.saturating_sub(2)).collect();
        g.push(&noisy, 200 * MS).unwrap();
        g.finish(300 * MS).unwrap();
        let f = read(&p);
        assert_eq!((f.len(), f[1].2 .0 * f[1].2 .1 < 200), (3, true));
        for y in 12..28 {
            for x in 2..18 {
                assert_eq!(f[0].1[(y * 160 + x) * 4..][..3], [255, 90, 54]);
            }
        }
    }
    #[test]
    fn giving_up_leaves_nothing_behind() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.gif");
        let mut g = GifWriter::create(&p, 160, 96, GifOptions::default()).unwrap();
        g.push(&picture(160, 96, 0), 0).unwrap();
        assert!(g.push(&[0; 8], 0).is_err());
        drop(g);
        assert!(GifWriter::create(&p, 0, 10, GifOptions::default()).is_err());
        assert!(GifWriter::create(&p, 70_000, 10, GifOptions::default()).is_err());
        let g = GifWriter::create(&p, 10, 10, GifOptions::default()).unwrap();
        assert!(g.finish(0).is_err());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }
    #[test]
    fn the_dither_pattern_has_no_clumps() {
        let t = blue_noise();
        // Each level is equally common.
        assert!((t.iter().filter(|v| **v < 128).count() as i32 - 2048).abs() < 40);
        // At a tenth of the density points keep away from each other; white noise would have some 160 pairs.
        let on = |x: usize, y: usize| t[(y % TILE) * TILE + x % TILE] < 25;
        let pairs = (0..TILE * TILE)
            .filter(|i| {
                let (x, y) = (i % TILE, i / TILE);
                on(x, y) && (on(x + 1, y) || on(x, y + 1) || on(x + 1, y + 1))
            })
            .count();
        assert!(pairs < 12, "{pairs}");
    }
}
