//! Changing the speed of sound, with or without its pitch.
//!
//! The stretch is WSOLA: short overlapping pieces are taken from the source at the new pace, each moved by a few
//! milliseconds to where it best continues the previous one. Speech keeps its timbre because nothing is resampled
//! or transformed. Attacks are copied whole: repeated they stutter, and cut in half they turn soft.

use crate::audio::RATE;
use crate::resample::kernel;
use crate::*;
use std::collections::VecDeque;
use std::sync::OnceLock;

/// Reads stereo frames of the source starting at a frame number, which may be outside of it.
pub type ReadFn<'a> = dyn FnMut(i64, &mut [f32]) -> Result<()> + 'a;

/// Distance between pieces; each is twice as long.
const HOP: usize = 720;
/// How far a piece may move: one period of the lowest voices.
const SEARCH: i64 = 600;
/// Coarse search runs at 8 kHz.
const DEC: usize = 6;
/// How far from the ideal position an attack may drag the copy.
const DRIFT: i64 = 2400;
/// The output is made in independent stretches of this size, so that a seek costs the same anywhere.
const PAGE: i64 = 4 * RATE as i64;
/// Two pages are joined at the quietest instant this close to the nominal border.
const QUIET: i64 = 9600;
const JOIN: usize = 480;
const KEEP: usize = 4;

/// One source range played at another speed. Output frame `n` is source frame `start + n * speed`; frames before 0
/// and after the end are valid too (the cuts cross-fade a little beyond their borders).
pub struct Stretch {
    start: i64,
    speed: f64,
    pages: VecDeque<(i64, Page)>,
    borders: VecDeque<(i64, i64)>,
}
struct Page {
    from: i64,
    pcm: Vec<f32>,
}

impl Stretch {
    pub fn new(start: i64, speed: f64) -> Self {
        let speed = if speed.is_finite() { speed } else { 1.0 };
        Self {
            start,
            speed: speed.clamp(0.1, 32.0),
            pages: VecDeque::new(),
            borders: VecDeque::new(),
        }
    }
    fn source(&self, out: i64) -> i64 {
        self.start + (out as f64 * self.speed).round() as i64
    }
    pub fn read(&mut self, src: &mut ReadFn, at: i64, out: &mut [f32]) -> Result<()> {
        let mut at = at;
        let mut out = out;
        while !out.is_empty() {
            let want = out.len() as i64 / 2;
            if at < 0 {
                // What led to the first piece, as it was.
                let n = want.min(-at);
                let (a, b) = out.split_at_mut(n as usize * 2);
                src(self.start + at, a)?;
                (at, out) = (at + n, b);
                continue;
            }
            let mut k = at / PAGE;
            // The borders move a little; look at the neighbours.
            while k > 0 && self.border(src, k)? > at {
                k -= 1;
            }
            while self.border(src, k + 1)? <= at {
                k += 1;
            }
            let (from, to) = (self.border(src, k)?, self.border(src, k + 1)?);
            let n = want.min(to - at);
            let (a, b) = out.split_at_mut(n as usize * 2);
            self.copy(src, k, at, a)?;
            let join = from + JOIN as i64 - at;
            if k > 0 && join > 0 {
                let mut prev = vec![0f32; join.min(n) as usize * 2];
                self.copy(src, k - 1, at, &mut prev)?;
                for (i, (o, p)) in a.chunks_exact_mut(2).zip(prev.chunks_exact(2)).enumerate() {
                    let g = (at - from + i as i64) as f32 / JOIN as f32;
                    o[0] = o[0] * g + p[0] * (1.0 - g);
                    o[1] = o[1] * g + p[1] * (1.0 - g);
                }
            }
            (at, out) = (at + n, b);
        }
        Ok(())
    }
    fn copy(&mut self, src: &mut ReadFn, k: i64, at: i64, out: &mut [f32]) -> Result<()> {
        if !self.pages.iter().any(|p| p.0 == k) {
            let (from, to) = (self.border(src, k)?, self.border(src, k + 1)?);
            let pcm = self.render(src, from, (to - from) as usize + JOIN)?;
            if self.pages.len() >= KEEP {
                self.pages.pop_front();
            }
            self.pages.push_back((k, Page { from, pcm }));
        }
        if let Some((_, p)) = self.pages.iter().find(|p| p.0 == k) {
            let i = (at - p.from) as usize * 2;
            out.copy_from_slice(&p.pcm[i..i + out.len()]);
        }
        Ok(())
    }
    /// Output frame where page `k` starts. Depends on the source alone, never on what was played before.
    fn border(&mut self, src: &mut ReadFn, k: i64) -> Result<i64> {
        if k <= 0 {
            return Ok(0);
        }
        if let Some(b) = self.borders.iter().find(|b| b.0 == k) {
            return Ok(b.1);
        }
        const STEP: usize = 240;
        let half = (QUIET as f64 * self.speed) as i64;
        let from = self.source(k * PAGE) - half;
        let mut x = vec![0f32; half as usize * 4];
        src(from, &mut x)?;
        let e: Vec<f32> = x
            .chunks(STEP * 2)
            .map(|c| c.iter().map(|v| v * v).sum::<f32>())
            .collect();
        let best = e
            .windows(3)
            .enumerate()
            .map(|(i, w)| (w.iter().sum::<f32>(), i + 1))
            .min_by(|a, b| {
                a.0.total_cmp(&b.0)
                    .then((a.1 * 2).abs_diff(e.len()).cmp(&(b.1 * 2).abs_diff(e.len())))
            })
            .map_or(half, |(_, i)| (i * STEP + STEP / 2) as i64);
        let b = k * PAGE + ((best - half) as f64 / self.speed).round() as i64;
        if self.borders.len() >= KEEP * 4 {
            self.borders.pop_front();
        }
        self.borders.push_back((k, b));
        Ok(b)
    }
    fn render(&self, src: &mut ReadFn, from: i64, frames: usize) -> Result<Vec<f32>> {
        let pieces = frames.div_ceil(HOP) + 1;
        let first = self.source(from);
        // Everything the pieces can touch, in memory at once.
        let pad = DRIFT + SEARCH + 3 * HOP as i64;
        let base = first - pad;
        let span = (pieces as f64 * HOP as f64 * self.speed) as i64 + 2 * pad;
        let mut x = vec![0f32; span as usize * 2];
        src(base, &mut x)?;
        let mono: Vec<f32> = x.chunks_exact(2).map(|f| f[0] + f[1]).collect();
        let low: Vec<f32> = mono
            .chunks_exact(DEC)
            .map(|c| c.iter().sum::<f32>() / DEC as f32)
            .collect();
        let attacks = attacks(&mono);
        let window = window();
        let mut out = vec![0f32; (pieces + 1) * HOP * 2];
        let mut at = pad;
        // Last attack already heard.
        let mut heard = i64::MIN / 2;
        let hop = HOP as i64;
        for i in 0..pieces {
            if i > 0 {
                let ideal = pad + (i as f64 * HOP as f64 * self.speed).round() as i64;
                let natural = at + hop;
                let hit = attacks
                    .iter()
                    .copied()
                    .find(|a| (natural - hop..natural + hop).contains(a) && *a > heard);
                at = match hit {
                    Some(a) if (natural - ideal).abs() <= DRIFT => {
                        if a < natural {
                            heard = a;
                        }
                        natural
                    }
                    _ => {
                        // Slowing down goes back over what was played, but never back over an attack.
                        let floor = heard + hop + 96;
                        let centre = if ideal < floor && floor - ideal <= DRIFT + hop {
                            floor + SEARCH
                        } else {
                            ideal
                        };
                        let c = best_match(&mono, &low, at, centre);
                        if let Some(a) = attacks.iter().rev().find(|a| **a < c) {
                            heard = heard.max(*a);
                        }
                        c
                    }
                };
            }
            // Bounds hold by construction (`pad`), but a slice out of range would take the program down.
            let s = (at - hop).clamp(0, span - 2 * hop) as usize * 2;
            let o = &mut out[i * HOP * 2..][..HOP * 4];
            for ((o, x), w) in o
                .chunks_exact_mut(2)
                .zip(x[s..].chunks_exact(2))
                .zip(window.iter())
            {
                o[0] += x[0] * w;
                o[1] += x[1] * w;
            }
        }
        // The first half piece only led to the start.
        out.drain(..HOP * 2);
        out.truncate(frames * 2);
        Ok(out)
    }
}
fn window() -> &'static [f32] {
    static W: OnceLock<Vec<f32>> = OnceLock::new();
    W.get_or_init(|| {
        (0..HOP * 2)
            .map(|i| 0.5 - 0.5 * ((i as f32 + 0.5) * std::f32::consts::PI / HOP as f32).cos())
            .collect()
    })
}

/// Where a piece near `centre` best continues the one at `prev`: normalised correlation of the overlap.
fn best_match(mono: &[f32], low: &[f32], prev: i64, centre: i64) -> i64 {
    let score = |x: &[f32], t: usize, c: i64, n: usize| -> f32 {
        let Ok(c) = usize::try_from(c) else {
            return f32::MIN;
        };
        let (Some(a), Some(b)) = (x.get(t..t + n), x.get(c..c + n)) else {
            return f32::MIN;
        };
        let (mut ab, mut bb) = ([0f32; 8], [0f32; 8]);
        for (a, b) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
            for i in 0..8 {
                ab[i] += a[i] * b[i];
                bb[i] += b[i] * b[i];
            }
        }
        ab.iter().sum::<f32>() / (bb.iter().sum::<f32>() + 1e-9).sqrt()
    };
    let hop = HOP as i64;
    let d = DEC as i64;
    // Ties (silence) go to the middle: `max_by` over distances that grow.
    let pick = |x: &[f32], t: usize, centre: i64, reach: i64, n: usize| {
        let mut best = (score(x, t, centre, n), centre);
        for r in 1..=reach {
            for c in [centre - r, centre + r] {
                let s = score(x, t, c, n);
                if s > best.0 {
                    best = (s, c);
                }
            }
        }
        best.1
    };
    let Ok(t) = usize::try_from(prev) else {
        return centre;
    };
    let coarse = pick(low, t / DEC, (centre - hop) / d, SEARCH / d, HOP / DEC);
    let fine = coarse * d + prev % d;
    pick(mono, t, fine, d, HOP) + hop
}

/// Frames where the sound jumps up: plosives, clicks, percussion.
fn attacks(mono: &[f32]) -> Vec<i64> {
    const B: usize = 120;
    let e: Vec<f32> = mono
        .chunks_exact(B)
        .map(|c| {
            // Differences weigh the high frequencies, where attacks are and vowels are not.
            c.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>()
        })
        .collect();
    let mut out: Vec<i64> = vec![];
    for i in 8..e.len() {
        let before = e[i - 8..i].iter().sum::<f32>() / 8.0;
        let at = (i * B) as i64;
        if e[i] > 1e-4 && e[i] > before * 12.0 && out.last().is_none_or(|l| at - l > 2 * HOP as i64) {
            out.push(at - B as i64 / 2);
        }
    }
    out
}

/// The old tape effect: speed and pitch together. Stateless.
pub fn varispeed(src: &mut ReadFn, start: i64, speed: f64, at: i64, out: &mut [f32]) -> Result<()> {
    const PHASES: usize = 256;
    const ZEROS: f64 = 12.0;
    let speed = if speed.is_finite() {
        speed.clamp(0.1, 32.0)
    } else {
        1.0
    };
    let ratio = speed.max(1.0);
    let half = (ZEROS * ratio).ceil() as i64;
    let cut = 0.94 / ratio;
    let taps = half as usize * 2;
    // One extra row, to interpolate between neighbours.
    let table: Vec<f32> = (0..=PHASES)
        .flat_map(|p| {
            let f = p as f64 / PHASES as f64;
            (0..taps).map(move |k| kernel(k as f64 - (half - 1) as f64 - f, half as f64, cut) as f32)
        })
        .collect();
    let n = out.len() / 2;
    let first = start + (at as f64 * speed).floor() as i64 - half;
    let span = (n as f64 * speed).ceil() as usize + 2 * taps + 4;
    let mut x = vec![0f32; span * 2];
    src(first, &mut x)?;
    let mut row = vec![0f32; taps];
    for (i, o) in out.chunks_exact_mut(2).enumerate() {
        let pos = (at + i as i64) as f64 * speed;
        let whole = pos.floor();
        let p = (pos - whole) * PHASES as f64;
        let (pi, pf) = (p as usize, p.fract() as f32);
        let (a, b) = (&table[pi * taps..][..taps], &table[(pi + 1) * taps..][..taps]);
        for ((r, a), b) in row.iter_mut().zip(a).zip(b) {
            *r = a + (b - a) * pf;
        }
        let s = (start + whole as i64 - (half - 1) - first) as usize;
        o.copy_from_slice(&crate::resample::dot2(&row, &x[s * 2..][..taps * 2]));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn reader(x: Vec<f32>) -> impl FnMut(i64, &mut [f32]) -> Result<()> {
        let mut m = audio::MemSource(Arc::new(x));
        move |at, out| audio::AudioSource::read(&mut m, at, out)
    }
    fn stereo(f: impl Fn(f32) -> f32, secs: f32) -> Vec<f32> {
        (0..(secs * RATE as f32) as usize)
            .flat_map(|i| [f(i as f32 / RATE as f32); 2])
            .collect()
    }
    fn hz(x: &[f32]) -> f32 {
        let m: Vec<f32> = x.iter().step_by(2).copied().collect();
        let ups: Vec<usize> = (1..m.len()).filter(|i| m[i - 1] < 0.0 && m[*i] >= 0.0).collect();
        (ups.len() - 1) as f32 * RATE as f32 / (ups[ups.len() - 1] - ups[0]) as f32
    }

    #[test]
    fn the_pitch_stays_and_the_level_too() {
        for speed in [0.25, 0.5, 0.8, 1.25, 1.5, 2.0, 4.0] {
            let mut src = reader(stereo(|t| (t * 220.0 * TAU).sin() * 0.5, 45.0));
            let mut s = Stretch::new(48_000, speed);
            let mut out = vec![0.0; 9 * 96_000];
            s.read(&mut src, 0, &mut out).unwrap();
            assert!((hz(&out) - 220.0).abs() < 1.5, "{speed}: {}", hz(&out));
            // No holes and no bumps where the pieces meet.
            for (i, c) in out.chunks(960).enumerate() {
                let p = c.iter().fold(0f32, |m, v| m.max(v.abs()));
                assert!((0.44..0.56).contains(&p), "{speed}: {p} at {i}");
            }
        }
    }
    #[test]
    fn any_order_and_size_of_reads_gives_the_same_sound() {
        let voice = stereo(
            |t| (t * 130.0 * TAU).sin() * (t * 3.1).sin().max(0.0) * 0.5 + (t * 390.0 * TAU).sin() * 0.1,
            40.0,
        );
        let mut src = reader(voice);
        let mut whole = vec![0.0; 14 * 96_000];
        Stretch::new(0, 1.7).read(&mut src, 0, &mut whole).unwrap();
        let mut s = Stretch::new(0, 1.7);
        for at in [500_000i64, 3, 191_900, 400_000, 191_500, 0] {
            let mut o = vec![0.0; 1920];
            s.read(&mut src, at, &mut o).unwrap();
            assert_eq!(o, whole[at as usize * 2..][..1920], "at {at}");
        }
    }
    #[test]
    fn events_land_where_the_speed_puts_them() {
        // Clicks once per second: at half speed one every two seconds, and never doubled.
        for speed in [0.5, 0.7, 1.5, 2.0] {
            let x = stereo(
                |t| {
                    let p = t.fract() - 0.5;
                    let hum = (t * 150.0 * TAU).sin() * 0.02;
                    if p >= 0.0 {
                        hum + (p * 2500.0 * TAU).sin() * (-p * 250.0).exp() * 0.8
                    } else {
                        hum
                    }
                },
                12.0,
            );
            let mut src = reader(x);
            let n = (10.0 / speed) as usize;
            let mut o = vec![0.0; n * 96_000];
            Stretch::new(0, speed).read(&mut src, 0, &mut o).unwrap();
            let mut hits: Vec<usize> = vec![];
            for (i, f) in o.chunks(2).enumerate() {
                if f[0].abs() > 0.3 && hits.last().is_none_or(|l| i - l > 700) {
                    hits.push(i);
                }
            }
            let want: Vec<f64> = (0..20)
                .map(|k| (k as f64 + 0.5) / speed)
                .filter(|t| *t < n as f64)
                .collect();
            assert_eq!(hits.len(), want.len(), "{speed}: {hits:?}");
            for (h, w) in hits.iter().zip(&want) {
                let off = *h as f64 / RATE as f64 - w;
                assert!(off.abs() < 0.055, "{speed}: {off}");
            }
        }
    }
    #[test]
    fn silence_and_the_outside_of_the_file_are_quiet() {
        let mut src = reader(vec![0.0; 1000]);
        let mut o = vec![1.0; 96_000 * 6];
        Stretch::new(-5000, 3.0).read(&mut src, -700, &mut o).unwrap();
        assert!(o.iter().all(|v| *v == 0.0));
        let mut o = vec![1.0; 9600];
        Stretch::new(0, f64::NAN).read(&mut src, 1 << 40, &mut o).unwrap();
        assert!(o.iter().all(|v| *v == 0.0));
    }
    #[test]
    fn tape_speed_moves_the_pitch() {
        let mut src = reader(stereo(|t| (t * 300.0 * TAU).sin() * 0.5, 10.0));
        let mut o = vec![0.0; 96_000 * 2];
        varispeed(&mut src, 0, 1.5, 1000, &mut o).unwrap();
        assert!((hz(&o) - 450.0).abs() < 1.0, "{}", hz(&o));
        // Blocks join without a seam.
        let mut b = vec![0.0; 1000];
        varispeed(&mut src, 0, 1.5, 1000 + 777, &mut b).unwrap();
        for (a, b) in o[777 * 2..].iter().zip(&b) {
            assert!((a - b).abs() < 1e-4);
        }
    }
}
