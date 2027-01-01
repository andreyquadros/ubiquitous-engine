//! Sample rate conversion with a windowed sinc. Exact ratios, no drift, and no delay: output sample `n` is the
//! input at `n * from / to`, which is what keeps a converted track in sync.

use std::f64::consts::PI;

/// Zero crossings on each side.
const HALF: usize = 24;

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
        if term < sum * 1e-14 {
            break;
        }
    }
    sum
}
/// Kaiser-windowed sinc at `x` samples from the centre; `cut` is the pass band as a fraction of Nyquist.
pub(crate) fn kernel(x: f64, half: f64, cut: f64) -> f64 {
    const BETA: f64 = 8.6;
    let r = x / half;
    if r.abs() >= 1.0 {
        return 0.0;
    }
    let sinc = if x.abs() < 1e-9 {
        1.0
    } else {
        (PI * x * cut).sin() / (PI * x * cut)
    };
    cut * sinc * bessel_i0(BETA * (1.0 - r * r).sqrt()) / bessel_i0(BETA)
}

pub struct Resampler {
    channels: usize,
    /// Output advances by `num / den` input samples.
    num: u64,
    den: u64,
    taps: usize,
    /// `den` rows of `taps`.
    table: Vec<f32>,
    /// Input still needed, starting at input frame `base` (negative: the silence before the file).
    buf: Vec<f32>,
    base: i64,
    fed: u64,
    made: u64,
}
impl Resampler {
    pub fn new(from: u32, to: u32, channels: usize) -> Self {
        let (from, to) = (from.max(1) as u64, to.max(1) as u64);
        let g = gcd(from, to);
        let (num, den) = (from / g, to / g);
        let ratio = (from as f64 / to as f64).max(1.0);
        let half = (HALF as f64 * ratio).ceil();
        let taps = half as usize * 2;
        let cut = 0.95 / ratio;
        let mut table = Vec::with_capacity(den as usize * taps);
        for p in 0..den {
            let frac = p as f64 / den as f64;
            let row: Vec<f64> = (0..taps)
                .map(|k| kernel(k as f64 - (half - 1.0) - frac, half, cut))
                .collect();
            // Unity gain at DC for every phase, or a constant would come out with a whine.
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|v| (v / sum) as f32));
        }
        let channels = channels.max(1);
        let lead = half as usize - 1;
        Self {
            channels,
            num,
            den,
            taps,
            table,
            buf: vec![0.0; lead * channels],
            base: -(lead as i64),
            fed: 0,
            made: 0,
        }
    }
    /// Frames that `input` frames become.
    fn total(&self) -> u64 {
        (self.fed * self.den).div_ceil(self.num)
    }
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let frames = input.len() / self.channels;
        self.fed += frames as u64;
        if self.num == self.den {
            out.extend_from_slice(&input[..frames * self.channels]);
            return;
        }
        self.buf.extend_from_slice(&input[..frames * self.channels]);
        self.run(u64::MAX, out);
    }
    /// The end of the input: gives what was waiting for samples that never came.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.num == self.den {
            return;
        }
        self.buf
            .extend(std::iter::repeat_n(0.0, self.taps * self.channels));
        self.run(self.total(), out);
    }
    fn run(&mut self, limit: u64, out: &mut Vec<f32>) {
        let c = self.channels;
        let have = self.base + (self.buf.len() / c) as i64;
        let lead = self.taps as i64 / 2 - 1;
        while self.made < limit {
            let pos = self.made as u128 * self.num as u128;
            let i = (pos / self.den as u128) as i64 - lead;
            if i + self.taps as i64 > have {
                break;
            }
            let row = &self.table[(pos % self.den as u128) as usize * self.taps..][..self.taps];
            let x = &self.buf[(i - self.base) as usize * c..][..self.taps * c];
            match c {
                1 => out.push(dot(row, x)),
                2 => out.extend(dot2(row, x)),
                _ => (0..c).for_each(|ch| {
                    out.push(
                        row.iter()
                            .zip(x[ch..].iter().step_by(c))
                            .map(|(a, b)| a * b)
                            .sum(),
                    )
                }),
            }
            self.made += 1;
        }
        let next = (self.made as u128 * self.num as u128 / self.den as u128) as i64 - lead;
        let drop = (next - self.base).clamp(0, (self.buf.len() / c) as i64);
        if drop > 4096 || limit != u64::MAX {
            self.buf.drain(..drop as usize * c);
            self.base += drop;
        }
    }
}
fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}
// Fixed lanes, because the compiler may not reorder a float sum by itself.
fn dot(k: &[f32], x: &[f32]) -> f32 {
    let mut s = [0f32; 8];
    for (k, x) in k.chunks_exact(8).zip(x.chunks_exact(8)) {
        for i in 0..8 {
            s[i] += k[i] * x[i];
        }
    }
    let n = k.len() / 8 * 8;
    let rest: f32 = k[n..].iter().zip(&x[n..]).map(|(a, b)| a * b).sum();
    s.iter().sum::<f32>() + rest
}
pub(crate) fn dot2(k: &[f32], x: &[f32]) -> [f32; 2] {
    let mut s = [0f32; 8];
    for (k, x) in k.chunks_exact(4).zip(x.chunks_exact(8)) {
        for i in 0..4 {
            s[i * 2] += k[i] * x[i * 2];
            s[i * 2 + 1] += k[i] * x[i * 2 + 1];
        }
    }
    let n = k.len() / 4 * 4;
    let mut o = [s[0] + s[2] + s[4] + s[6], s[1] + s[3] + s[5] + s[7]];
    for (k, x) in k[n..].iter().zip(x[n * 2..].chunks_exact(2)) {
        o[0] += k * x[0];
        o[1] += k * x[1];
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(rate: u32, hz: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| ((2.0 * PI * hz * i as f64 / rate as f64).sin() * 0.5) as f32)
            .collect()
    }
    fn convert(from: u32, to: u32, x: &[f32], block: usize) -> Vec<f32> {
        let mut r = Resampler::new(from, to, 1);
        let mut o = vec![];
        x.chunks(block).for_each(|c| r.push(c, &mut o));
        r.finish(&mut o);
        o
    }
    #[test]
    fn a_tone_keeps_its_phase_length_and_level() {
        for (from, to) in [
            (44_100, 48_000),
            (48_000, 16_000),
            (96_000, 48_000),
            (22_050, 48_000),
            (44_099, 48_000),
        ] {
            let o = convert(from, to, &tone(from, 1000.0, from as usize), 1000);
            assert_eq!(o.len(), to as usize, "{from} -> {to}");
            let want = tone(to, 1000.0, to as usize);
            let err = o[200..o.len() - 200]
                .iter()
                .zip(&want[200..])
                .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(err < 2e-3, "{from} -> {to}: {err}");
        }
    }
    #[test]
    fn what_the_new_rate_cannot_carry_is_removed() {
        let o = convert(48_000, 16_000, &tone(48_000, 9500.0, 48_000), 777);
        let peak = o[100..o.len() - 100].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak < 5e-3, "alias at {peak}");
    }
    #[test]
    fn block_size_does_not_change_the_result() {
        let x = tone(44_100, 440.0, 30_000);
        let a = convert(44_100, 48_000, &x, 30_000);
        for b in [1, 7, 4096] {
            assert_eq!(a, convert(44_100, 48_000, &x, b));
        }
    }
    #[test]
    fn stereo_matches_mono() {
        let x = tone(44_100, 440.0, 9000);
        let two: Vec<f32> = x.iter().flat_map(|v| [*v, -*v]).collect();
        let mut r = Resampler::new(44_100, 48_000, 2);
        let mut o = vec![];
        r.push(&two, &mut o);
        r.finish(&mut o);
        let m = convert(44_100, 48_000, &x, 9000);
        assert_eq!(o.len(), m.len() * 2);
        for (s, m) in o.chunks(2).zip(&m) {
            assert!((s[0] - m).abs() < 1e-6 && (s[1] + m).abs() < 1e-6);
        }
    }
}
