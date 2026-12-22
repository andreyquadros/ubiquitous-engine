//! Sound processing: voice clean-up, loudness and the final limiter. All of it at 48 kHz.
//!
//! What has memory (filters, the noise model) is written so that it can start anywhere after a short warm-up:
//! the player seeks and the export does not, and both must produce the same sound.

use crate::audio::RATE;
use crate::resample::kernel;
use crate::*;
use ebur128::{EbuR128, Mode};
use nnnoiseless::DenoiseState;
use std::collections::VecDeque;
use std::f32::consts::{FRAC_1_SQRT_2, TAU};
use std::sync::OnceLock;

pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}
pub fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-9).log10()
}

/// Second-order filter (RBJ cookbook, transposed direct form II). The state is apart so that one filter
/// serves both channels.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
}
impl Biquad {
    fn new(b: [f32; 3], a: [f32; 3]) -> Self {
        Self {
            b: b.map(|v| v / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
        }
    }
    fn angle(hz: f32, q: f32) -> (f32, f32) {
        let (s, c) = (TAU * hz / RATE as f32).sin_cos();
        (c, s / (2.0 * q))
    }
    pub fn high_pass(hz: f32, q: f32) -> Self {
        let (c, al) = Self::angle(hz, q);
        let k = (1.0 + c) / 2.0;
        Self::new([k, -2.0 * k, k], [1.0 + al, -2.0 * c, 1.0 - al])
    }
    pub fn low_pass(hz: f32, q: f32) -> Self {
        let (c, al) = Self::angle(hz, q);
        let k = (1.0 - c) / 2.0;
        Self::new([k, 2.0 * k, k], [1.0 + al, -2.0 * c, 1.0 - al])
    }
    /// Constant 0 dB at the centre.
    pub fn band_pass(hz: f32, q: f32) -> Self {
        let (c, al) = Self::angle(hz, q);
        Self::new([al, 0.0, -al], [1.0 + al, -2.0 * c, 1.0 - al])
    }
    pub fn bell(hz: f32, q: f32, db: f32) -> Self {
        let (c, al) = Self::angle(hz, q);
        let a = 10f32.powf(db / 40.0);
        Self::new(
            [1.0 + al * a, -2.0 * c, 1.0 - al * a],
            [1.0 + al / a, -2.0 * c, 1.0 - al / a],
        )
    }
    #[inline]
    pub fn run(&self, x: f32, s: &mut [f32; 2]) -> f32 {
        let y = self.b[0] * x + s[0];
        s[0] = self.b[1] * x - self.a[0] * y + s[1];
        s[1] = self.b[2] * x - self.a[1] * y;
        // Digital silence decays into denormals, which cost many times more per sample.
        if s[0].abs() < 1e-15 {
            s[0] = 0.0;
        }
        if s[1].abs() < 1e-15 {
            s[1] = 0.0;
        }
        y
    }
}

const RNN: usize = DenoiseState::FRAME_SIZE;

/// Probability of voice in each 10 ms of mono sound.
pub struct VoiceDetector {
    state: Box<DenoiseState<'static>>,
    out: [f32; RNN],
}
impl VoiceDetector {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            out: [0.0; RNN],
        }
    }
    pub fn run(&mut self, mono: &[f32; RNN]) -> f32 {
        // The model was trained on 16-bit sample values.
        let x = mono.map(|v| v * 32768.0);
        self.state.process_frame(&mut self.out, &x)
    }
}

type Rnn = DenoiseState<'static>;

/// What is done to the microphone.
#[derive(Clone, Default)]
pub struct VoiceFx {
    /// The noise model, already used to the noise of this recording.
    denoise: Option<Arc<Rnn>>,
    /// Level of the speech in the recording (dBFS RMS), which is what the compressor's threshold relates to.
    enhance: Option<f32>,
}
impl VoiceFx {
    /// Frames needed before and after what is asked for.
    pub const BEFORE: usize = 30 * RNN;
    pub const AFTER: usize = RNN;
    /// Level that enhanced speech is brought to, before the loudness of the whole video is set.
    const SPEECH_DB: f32 = -20.0;

    /// `denoise` is a second or so of mono sound without speech: the model takes about ten seconds to learn a
    /// noise by itself, which after every seek would be heard. `enhance` turns on the compressor, the equaliser
    /// and the levelling, given the level of the speech.
    pub fn new(denoise: Option<&[f32]>, enhance: Option<f32>) -> Self {
        Self {
            denoise: denoise.map(|noise| {
                let mut st = Rnn::new();
                let mut o = [0f32; RNN];
                // Back and forth, so that repeating it adds no clicks.
                let there: Vec<f32> = noise.iter().map(|v| v * 32768.0).collect();
                let back: Vec<f32> = there.iter().rev().copied().collect();
                let mut both = [there, back].concat();
                both.truncate(both.len() / RNN * RNN);
                if !both.is_empty() {
                    let frames = both.chunks_exact(RNN).cycle();
                    frames.take(1200).for_each(|f| {
                        st.process_frame(&mut o, f);
                    });
                }
                Arc::from(st)
            }),
            enhance,
        }
    }
    pub fn is_noop(&self) -> bool {
        self.denoise.is_none() && self.enhance.is_none()
    }
    /// `input` has `BEFORE + n + AFTER` stereo frames; writes the `n` in the middle. `n` is a multiple of 480.
    pub fn run(&self, input: &[f32], out: &mut [f32]) {
        let n = out.len() / 2;
        let mut x = input.to_vec();
        x.resize((Self::BEFORE + n + Self::AFTER) * 2, 0.0);
        if let Some(st) = &self.denoise {
            denoise(&mut x, st);
        }
        if let Some(level) = self.enhance {
            enhance(&mut x, level);
        }
        out.copy_from_slice(&x[Self::BEFORE * 2..][..n * 2]);
    }
}

/// A little of the original stays: complete silence between words sounds like a broken connection.
const DRY: f32 = 0.06;

fn denoise(x: &mut [f32], primed: &Rnn) {
    // Most microphones are one channel recorded twice.
    let twin = x.chunks_exact(2).all(|f| f[0] == f[1]);
    for ch in 0..if twin { 1 } else { 2 } {
        let mut st = primed.clone();
        let mono: Vec<f32> = x.iter().skip(ch).step_by(2).map(|v| v * 32768.0).collect();
        let mut o = [0f32; RNN];
        for (i, f) in mono.chunks_exact(RNN).enumerate() {
            st.process_frame(&mut o, f);
            // The model answers one frame late.
            let Some(j) = i.checked_sub(1) else { continue };
            for (k, v) in o.iter().enumerate() {
                let at = (j * RNN + k) * 2 + ch;
                x[at] = v / 32768.0 * (1.0 - DRY) + x[at] * DRY;
            }
        }
    }
    if twin {
        x.chunks_exact_mut(2).for_each(|f| f[1] = f[0]);
    }
}

fn enhance(x: &mut [f32], level: f32) {
    // Rumble, a little less mud, a little more of what makes consonants clear.
    let eq = [
        Biquad::high_pass(80.0, FRAC_1_SQRT_2),
        Biquad::bell(280.0, 0.9, -2.0),
        Biquad::bell(4200.0, 0.8, 3.0),
    ];
    let gain = db_to_gain((VoiceFx::SPEECH_DB - level).clamp(-12.0, 18.0));
    // Relative to speech at SPEECH_DB: only what is louder than the average is held back.
    const THRESHOLD: f32 = VoiceFx::SPEECH_DB - 6.0;
    const RATIO: f32 = 2.5;
    const KNEE: f32 = 8.0;
    let makeup = 6.0 * (1.0 - 1.0 / RATIO);
    let smooth = |ms: f32| 1.0 - (-1.0 / (ms * 1e-3 * RATE as f32)).exp();
    let (power_k, attack, release) = (smooth(8.0), smooth(6.0), smooth(140.0));
    let mut st = [[[0f32; 2]; 3]; 2];
    let (mut power, mut cut, mut g) = (0f32, 0f32, 1f32);
    for (i, f) in x.chunks_exact_mut(2).enumerate() {
        for (v, st) in f.iter_mut().zip(&mut st) {
            *v *= gain;
            for (q, s) in eq.iter().zip(st) {
                *v = q.run(*v, s);
            }
        }
        power += (f[0].powi(2).max(f[1].powi(2)) - power) * power_k;
        // The detector moves slowly: every sixteenth sample is enough and saves the logarithm.
        if i % 16 == 0 {
            let over = 10.0 * power.max(1e-12).log10() - THRESHOLD;
            let want = if over <= -KNEE / 2.0 {
                0.0
            } else if over >= KNEE / 2.0 {
                over
            } else {
                (over + KNEE / 2.0).powi(2) / (2.0 * KNEE)
            } * (1.0 - 1.0 / RATIO);
            let k = if want > cut { attack } else { release };
            cut += (want - cut) * (k * 16.0).min(1.0);
            g = db_to_gain(makeup - cut);
        }
        f[0] *= g;
        f[1] *= g;
    }
}

// -------------------------------------------------------------------------------------------- loudness

/// Integrated loudness and true peak (EBU R128) of a stream given in pieces.
pub struct Meter(EbuR128);
impl Meter {
    pub fn new() -> Result<Self> {
        EbuR128::new(2, RATE, Mode::I | Mode::TRUE_PEAK)
            .map(Self)
            .map_err(|e| MediaError::Backend(format!("medidor de volume: {e}")))
    }
    pub fn push(&mut self, stereo: &[f32]) -> Result<()> {
        self.0
            .add_frames_f32(stereo)
            .map_err(|e| MediaError::Backend(format!("medidor de volume: {e}")))
    }
    /// LUFS; `None` when there was nothing but silence.
    pub fn lufs(&self) -> Option<f32> {
        Self::joint(std::slice::from_ref(self))
    }
    /// Loudness of several stretches as if they were one programme.
    pub fn joint(all: &[Meter]) -> Option<f32> {
        EbuR128::loudness_global_multiple(all.iter().map(|m| &m.0))
            .ok()
            .filter(|l| l.is_finite())
            .map(|l| l as f32)
    }
    /// dBTP
    pub fn true_peak(&self) -> f32 {
        let p = |c| self.0.true_peak(c).unwrap_or(0.0);
        gain_to_db(p(0).max(p(1)) as f32)
    }
}

/// True-peak limiter whose gain at any instant depends only on the sound around it, so it can start anywhere.
pub struct Limiter {
    ceiling: f32,
}
impl Limiter {
    /// Half of the window over which the gain is held and smoothed.
    const L: usize = 1440;
    const TAPS: usize = 16;
    /// Frames needed on each side of what is asked for.
    pub const MARGIN: usize = 2 * Self::L + Self::TAPS;

    pub fn new(ceiling_db: f32) -> Self {
        Self {
            ceiling: db_to_gain(ceiling_db),
        }
    }
    /// `x` has `MARGIN + n + MARGIN` stereo frames.
    pub fn run(&self, x: &[f32], gain: f32, out: &mut [f32]) {
        let mid = &x[Self::MARGIN * 2..][..out.len()];
        let top = x.iter().fold(0f32, |m, v| m.max(v.abs())) * gain;
        for (o, v) in out.iter_mut().zip(mid) {
            *o = v * gain;
        }
        // Samples this low cannot hide a peak above the ceiling between them.
        if top < self.ceiling * 0.5 {
            return;
        }
        let need = self.reduction(x, gain);
        if need.iter().all(|r| *r >= 1.0) {
            return;
        }
        let held = running_min(&need, Self::L);
        let smooth = box_filter(&box_filter(&held, Self::L / 2), Self::L / 2);
        for (o, g) in out.chunks_exact_mut(2).zip(&smooth[Self::MARGIN..]) {
            o[0] *= g;
            o[1] *= g;
        }
    }
    /// Gain that each frame needs by itself, looking also between samples (four times oversampled).
    fn reduction(&self, x: &[f32], gain: f32) -> Vec<f32> {
        static PHASES: OnceLock<[[f32; Limiter::TAPS]; 3]> = OnceLock::new();
        let phases = PHASES.get_or_init(|| {
            [0.25, 0.5, 0.75].map(|frac| {
                let half = Limiter::TAPS as f64 / 2.0;
                std::array::from_fn(|k| kernel(k as f64 - (half - 1.0) - frac, half, 1.0) as f32)
            })
        });
        let n = x.len() / 2;
        let lead = Self::TAPS / 2 - 1;
        let mut need = vec![1f32; n];
        for i in 0..n {
            let mut p = x[i * 2].abs().max(x[i * 2 + 1].abs());
            // Only near loud samples; the interpolation cannot invent more than a few dB.
            if p * gain > self.ceiling * 0.4 && i >= lead && i + Self::TAPS - lead <= n {
                let w = &x[(i - lead) * 2..][..Self::TAPS * 2];
                for ph in phases {
                    let o = crate::resample::dot2(ph, w);
                    p = p.max(o[0].abs()).max(o[1].abs());
                }
            }
            // A hair below, for the difference between this interpolator and the one of the meters.
            let r = (self.ceiling * 0.985 / (p * gain).max(1e-9)).min(1.0);
            need[i] = need[i].min(r);
            if let Some(next) = need.get_mut(i + 1) {
                *next = r;
            }
        }
        need
    }
}
/// Minimum over `[i - r, i + r]`.
fn running_min(x: &[f32], r: usize) -> Vec<f32> {
    let mut q: VecDeque<usize> = VecDeque::new();
    let mut out = Vec::with_capacity(x.len());
    let mut next = 0;
    for i in 0..x.len() {
        while next < x.len() && next <= i + r {
            while q.back().is_some_and(|b| x[*b] >= x[next]) {
                q.pop_back();
            }
            q.push_back(next);
            next += 1;
        }
        while q.front().is_some_and(|f| f + r < i) {
            q.pop_front();
        }
        out.push(q.front().map_or(1.0, |f| x[*f]));
    }
    out
}
/// Mean over `[i - r, i + r]`, cut at the ends.
fn box_filter(x: &[f32], r: usize) -> Vec<f32> {
    let mut sum = Vec::with_capacity(x.len() + 1);
    sum.push(0f64);
    for v in x {
        sum.push(sum[sum.len() - 1] + *v as f64);
    }
    (0..x.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(r), (i + r + 1).min(x.len()));
            ((sum[b] - sum[a]) / (b - a) as f64) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(hz: f32, amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| [(i as f32 * hz * TAU / RATE as f32).sin() * amp; 2])
            .collect()
    }
    fn noise(amp: f32, frames: usize) -> Vec<f32> {
        let mut s = 1u32;
        (0..frames)
            .flat_map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                [(s as i32 as f32 / i32::MAX as f32) * amp; 2]
            })
            .collect()
    }
    fn rms_db(x: &[f32]) -> f32 {
        10.0 * (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len() as f64)
            .max(1e-12)
            .log10() as f32
    }
    fn limit(x: &[f32], gain: f32) -> Vec<f32> {
        let mut pad = vec![0.0; Limiter::MARGIN * 2];
        pad.extend_from_slice(x);
        pad.extend(vec![0.0; Limiter::MARGIN * 2]);
        let mut o = vec![0.0; x.len()];
        Limiter::new(-1.0).run(&pad, gain, &mut o);
        o
    }

    #[test]
    fn filters_do_what_they_say() {
        let level = |f: Biquad, hz: f32| {
            let mut s = [0.0; 2];
            let y: Vec<f32> = tone(hz, 1.0, 48_000)
                .iter()
                .step_by(2)
                .map(|v| f.run(*v, &mut s))
                .collect();
            rms_db(&y[24_000..]) + 3.01
        };
        assert!(level(Biquad::high_pass(80.0, FRAC_1_SQRT_2), 20.0) < -23.0);
        assert!(level(Biquad::high_pass(80.0, FRAC_1_SQRT_2), 1000.0).abs() < 0.1);
        assert!((level(Biquad::bell(4000.0, 0.8, 3.0), 4000.0) - 3.0).abs() < 0.1);
        assert!(level(Biquad::low_pass(1000.0, FRAC_1_SQRT_2), 8000.0) < -34.0);
    }
    #[test]
    fn steady_noise_goes_away() {
        let n = 48_000 * 8;
        let x = noise(0.02, VoiceFx::BEFORE + n + VoiceFx::AFTER);
        let mut o = vec![0.0; n * 2];
        let sample: Vec<f32> = x.iter().step_by(2).take(48_000).copied().collect();
        VoiceFx::new(Some(&sample), None).run(&x, &mut o);
        let (before, after) = (rms_db(&x), rms_db(&o));
        println!("{before} {after}");
        assert!(after < before - 15.0, "{before} -> {after}");
    }
    #[test]
    fn enhanced_speech_lands_on_the_same_level_whatever_the_microphone() {
        let n = 96_000;
        for amp in [0.02f32, 0.1, 0.5] {
            let x = tone(700.0, amp, VoiceFx::BEFORE + n + VoiceFx::AFTER);
            let mut o = vec![0.0; n * 2];
            VoiceFx::new(None, Some(rms_db(&x))).run(&x, &mut o);
            assert!((rms_db(&o) + 20.0).abs() < 1.5, "{amp}: {}", rms_db(&o));
        }
    }
    #[test]
    fn the_limiter_holds_true_peaks_and_leaves_quiet_sound_alone() {
        // A tone at a quarter of the sample rate hides 3 dB between its samples.
        let mut x: Vec<f32> = (0..96_000)
            .flat_map(|i| [((i as f32 * 0.25 + 0.125) * TAU).sin(); 2])
            .collect();
        // Fades, as any real sound: a tone cut dry overshoots by itself.
        let n = x.len();
        for i in 0..960 {
            x[i] *= i as f32 / 960.0;
            x[n - 1 - i] *= i as f32 / 960.0;
        }
        x.extend(tone(300.0, 0.3, 48_000));
        let y = limit(&x, 2.0);
        let mut m = Meter::new().unwrap();
        m.push(&y).unwrap();
        assert!(m.true_peak() <= -0.95, "{}", m.true_peak());
        assert!(m.true_peak() > -2.0, "{}", m.true_peak());
        // Half a second after the loud part only the gain is left.
        for (a, b) in x.iter().zip(&y).skip(240_000) {
            assert!((a * 2.0 - b).abs() < 1e-6);
        }
    }
    #[test]
    fn limiting_a_piece_equals_limiting_the_whole() {
        let mut x = noise(0.9, 30_000);
        x.iter_mut()
            .enumerate()
            .for_each(|(i, v)| *v *= (i as f32 / 9000.0).sin());
        let l = Limiter::new(-1.0);
        let m = Limiter::MARGIN;
        let mut all = vec![0.0; (30_000 - 2 * m) * 2];
        l.run(&x, 1.7, &mut all);
        let mut part = vec![0.0; 2000];
        l.run(&x[5000 * 2..(6000 + 2 * m) * 2], 1.7, &mut part);
        for (a, b) in part.iter().zip(&all[10_000..]) {
            assert!((a - b).abs() < 1e-5, "{a} {b}");
        }
    }
    #[test]
    fn loudness_of_the_reference_tone() {
        // EBU Tech 3341, case 1: a stereo 1 kHz sine at -23 dBFS peak reads -23 LUFS.
        let mut m = Meter::new().unwrap();
        m.push(&tone(1000.0, db_to_gain(-23.0), 48_000 * 5)).unwrap();
        assert!((m.lufs().unwrap() + 23.0).abs() < 0.1);
        let mut m = Meter::new().unwrap();
        m.push(&[0.0; 96_000]).unwrap();
        assert_eq!(m.lufs(), None);
    }
}
