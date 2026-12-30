//! Sound in memory: samples placed by their time, mixed to stereo and brought to 48 kHz. Pure, tested anywhere.

/// Bytes of a decoder's buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub rate: u32,
    pub channels: usize,
    /// f32, or else 16-bit integers.
    pub float: bool,
}

/// Stereo at the rate of the source.
#[derive(Debug, Default)]
pub struct Pcm {
    pub samples: Vec<f32>,
}

impl Pcm {
    /// Puts a buffer at time `t` (100 ns units). Holes of the track become silence; differences under 20 ms are only
    /// rounding of the times, and closing them would click.
    pub fn append(&mut self, t: i64, bytes: &[u8], f: Layout) -> Result<(), &'static str> {
        if f.channels == 0 || f.rate == 0 {
            return Err("formato de áudio inválido");
        }
        let at = t as i128 * f.rate as i128 / 10_000_000;
        let gap = at - (self.samples.len() / 2) as i128;
        let slack = f.rate as i128 / 50;
        // A damaged time would otherwise ask for all the memory. Six hours of silence is not a hole.
        if gap > 6 * 3600 * f.rate as i128 {
            return Err("o áudio tem tempos inválidos");
        }
        let silence = if gap > slack { gap as usize } else { 0 };
        let skip = if gap < -slack {
            usize::try_from(-gap).unwrap_or(usize::MAX)
        } else {
            0
        };
        let width = if f.float { 4 } else { 2 };
        let frames = bytes.chunks_exact(f.channels * width).skip(skip);
        self.samples
            .try_reserve((silence + frames.len()) * 2)
            .map_err(|_| "não há memória para o áudio")?;
        self.samples.extend(std::iter::repeat_n(0.0, silence * 2));
        for frame in frames {
            let at = |c: usize| match (f.float, frame.get(c * width..(c + 1) * width)) {
                (true, Some(&[a, b, c, d])) => {
                    Some(f32::from_le_bytes([a, b, c, d])).filter(|v| v.is_finite())
                }
                (false, Some(&[a, b])) => Some(i16::from_le_bytes([a, b]) as f32 / 32768.0),
                _ => None,
            };
            let left = at(0).unwrap_or(0.0);
            let mut out = [
                left,
                if f.channels > 1 {
                    at(1).unwrap_or(0.0)
                } else {
                    left
                },
            ];
            // Order of the channels in Windows: front pair, centre, bass, then the others in pairs.
            for c in 2..f.channels {
                let v = at(c).unwrap_or(0.0) * std::f32::consts::FRAC_1_SQRT_2;
                match c {
                    2 => out = [out[0] + v, out[1] + v],
                    3 => {}
                    _ => out[c % 2] += v,
                }
            }
            self.samples.extend(out);
        }
        Ok(())
    }
}

/// Windowed sinc from `rate` to 48 kHz, for the systems whose reader does not convert.
pub fn to_48k(input: Vec<f32>, rate: u32) -> Vec<f32> {
    const OUT: u64 = 48_000;
    const PHASES: usize = 512;
    const HALF: i64 = 16;
    let frames = input.len() / 2;
    if rate as u64 == OUT || rate == 0 || frames == 0 {
        return input;
    }
    // Going down, everything above the new limit has to disappear or it would fold back as noise.
    let cut = (OUT as f64 / rate as f64).min(1.0);
    let half = (HALF as f64 / cut).ceil() as i64;
    let taps = 2 * half as usize;
    let kernel: Vec<f32> = (0..=PHASES)
        .flat_map(|p| {
            let row: Vec<f64> = (0..taps)
                .map(|k| {
                    let x = k as f64 - (half - 1) as f64 - p as f64 / PHASES as f64;
                    let a = std::f64::consts::PI * x * cut;
                    let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                    let w = std::f64::consts::PI * (x / half as f64).clamp(-1.0, 1.0);
                    sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())
                })
                .collect();
            let sum: f64 = row.iter().sum();
            row.into_iter().map(move |v| (v / sum) as f32)
        })
        .collect();
    let count = (frames as u64 * OUT / rate as u64) as usize;
    let mut out = Vec::with_capacity(count * 2);
    for n in 0..count as u64 {
        let at = n * rate as u64;
        let (whole, part) = ((at / OUT) as i64, (at % OUT) as f64 / OUT as f64);
        let phase = (part * PHASES as f64).round() as usize;
        let mut sum = [0f32; 2];
        for (k, c) in kernel[phase * taps..(phase + 1) * taps].iter().enumerate() {
            let i = whole + k as i64 - (half - 1);
            if let Some(&[l, r]) = usize::try_from(i).ok().and_then(|i| input.get(i * 2..i * 2 + 2)) {
                sum[0] += l * c;
                sum[1] += r * c;
            }
        }
        out.extend(sum);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: Layout = Layout {
        rate: 48_000,
        channels: 2,
        float: true,
    };
    fn bytes(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn holes_become_silence_and_overlaps_are_cut() {
        let mut p = Pcm::default();
        let block = bytes(&[0.5; 9600]);
        // 100 ms each. The second has a rounding error, the third is 300 ms late.
        for t in [0, 1_000_300, 5_000_000] {
            p.append(t, &block, F).unwrap();
        }
        assert_eq!(p.samples.len(), 28_800 * 2);
        assert_eq!(p.samples[199 * 96], 0.5);
        assert!(p.samples[9600 * 2..24_000 * 2].iter().all(|v| *v == 0.0));
        assert_eq!(p.samples[24_000 * 2], 0.5);
        // Back in time: what is there already stays.
        p.append(5_500_000, &bytes(&[0.25; 9600]), F).unwrap();
        assert_eq!(p.samples.len(), 31_200 * 2);
        assert_eq!((p.samples[28_800 * 2 - 1], p.samples[28_800 * 2]), (0.5, 0.25));
    }

    #[test]
    fn hostile_buffers() {
        let mut p = Pcm::default();
        p.append(0, &[1, 2, 3], F).unwrap();
        p.append(0, &bytes(&[f32::NAN, f32::INFINITY]), F).unwrap();
        assert_eq!(p.samples, [0.0, 0.0]);
        assert!(p.append(i64::MAX, &[0; 8], F).is_err());
        p.append(i64::MIN, &[0; 8], F).unwrap();
        assert!(p.append(0, &[0; 8], Layout { channels: 0, ..F }).is_err());
        assert!(p.append(0, &[0; 8], Layout { rate: 0, ..F }).is_err());
        assert_eq!(p.samples.len(), 2);
        assert!(to_48k(vec![], 44_100).is_empty());
    }

    #[test]
    fn channels_are_mixed() {
        let mono = Layout {
            rate: 48_000,
            channels: 1,
            float: false,
        };
        let mut p = Pcm::default();
        p.append(0, &16384i16.to_le_bytes(), mono).unwrap();
        assert_eq!(p.samples, [0.5, 0.5]);
        // 5.1: only the left surround speaks, then only the centre, then only the bass.
        let mut p = Pcm::default();
        let mut v = [0.0; 18];
        (v[4], v[6 + 2], v[12 + 3]) = (1.0, 1.0, 1.0);
        p.append(0, &bytes(&v), Layout { channels: 6, ..F }).unwrap();
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert_eq!(p.samples, [h, 0.0, h, h, 0.0, 0.0]);
    }

    #[test]
    fn resampling_keeps_tones_and_removes_what_does_not_fit() {
        let tone = |rate: u32, hz: f64| -> Vec<f32> {
            (0..rate)
                .flat_map(|n| {
                    let v = (n as f64 * hz / rate as f64 * std::f64::consts::TAU).sin() as f32;
                    [v, -v]
                })
                .collect()
        };
        for rate in [8_000, 22_050, 44_100, 96_000, 192_000] {
            let out = to_48k(tone(rate, 1000.0), rate);
            assert!(
                (out.len() as i64 / 2 - 48_000).abs() <= 1,
                "{rate}: {}",
                out.len()
            );
            let worst = (1000..47_000)
                .map(|n| {
                    let want = (n as f64 / 48.0 * std::f64::consts::TAU).sin() as f32;
                    (out[n * 2] - want).abs().max((out[n * 2 + 1] + want).abs())
                })
                .fold(0.0, f32::max);
            assert!(worst < 0.01, "{rate}: off by {worst}");
        }
        let out = to_48k(tone(96_000, 40_000.0), 96_000);
        assert!(out[2000..90_000].iter().all(|v| v.abs() < 0.01));
    }
}
