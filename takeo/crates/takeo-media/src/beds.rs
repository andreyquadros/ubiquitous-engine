//! Background music made in code: three beds that loop without a seam, with no samples and no licence to worry
//! about. Everything is written into a circular buffer, so the tail of the last note rings over the first one.

use crate::audio::RATE;
use crate::dsp::{Biquad, Meter};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};
use std::sync::{Arc, OnceLock, Weak};

/// `MusicTrack::path` and the name to show.
pub const BEDS: [(&str, &str); 3] = [
    ("builtin:calm", "Calma"),
    ("builtin:focus", "Foco"),
    ("builtin:upbeat", "Animada"),
];
/// Loudness of every bed; `MusicTrack::volume` starts from here.
pub const BED_LUFS: f32 = -16.0;

/// One whole loop, interleaved stereo at 48 kHz. Takes about a second to make; kept while someone uses it.
pub fn bed(path: &str) -> Option<Arc<Vec<f32>>> {
    type Made = HashMap<&'static str, Weak<Vec<f32>>>;
    static MADE: OnceLock<Mutex<Made>> = OnceLock::new();
    let (name, _) = BEDS.iter().find(|b| b.0 == path)?;
    // Held while making it: two callers that want the same bed must not both do the work.
    let mut made = MADE.get_or_init(Default::default).lock();
    if let Some(b) = made.get(name).and_then(Weak::upgrade) {
        return Some(b);
    }
    let b = Arc::new(match *name {
        "builtin:calm" => calm(),
        "builtin:focus" => focus(),
        _ => upbeat(),
    });
    made.insert(name, Arc::downgrade(&b));
    Some(b)
}

const SR: f32 = RATE as f32;
fn hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}
/// Always the same music: the export must match the preview.
struct Rng(u32);
impl Rng {
    /// -1..1
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as i32 as f32 / i32::MAX as f32
    }
}

struct Ring {
    n: usize,
    x: Vec<f32>,
}
impl Ring {
    fn new(n: usize) -> Self {
        Self {
            n,
            x: vec![0.0; n * 2],
        }
    }
    fn add(&mut self, at: usize, l: f32, r: f32) {
        let i = at % self.n * 2;
        self.x[i] += l;
        self.x[i + 1] += r;
    }
    /// A mono voice at `at` with a position between -1 (left) and 1.
    fn voice(&mut self, at: usize, len: usize, pan: f32, mut f: impl FnMut(usize) -> f32) {
        let a = (pan.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
        let (r, l) = a.sin_cos();
        for i in 0..len {
            let v = f(i);
            self.add(at + i, v * l, v * r);
        }
    }
    fn mix(&mut self, o: &Ring, k: f32) {
        self.x.iter_mut().zip(&o.x).for_each(|(a, b)| *a += b * k);
    }
    /// Runs something with memory over the loop. The first pass only fills the memory, so that the end leads
    /// into the start.
    fn process(&mut self, mut f: impl FnMut(usize, &mut [f32])) {
        let mut warm = self.x.clone();
        for (i, s) in warm.chunks_exact_mut(2).enumerate() {
            f(i, s);
        }
        for (i, s) in self.x.chunks_exact_mut(2).enumerate() {
            f(i, s);
        }
    }
    fn filter(&mut self, b: Biquad) {
        let mut st = [[0f32; 2]; 2];
        self.process(|_, s| {
            s[0] = b.run(s[0], &mut st[0]);
            s[1] = b.run(s[1], &mut st[1]);
        });
    }
}

/// Saw without the harsh aliasing of the naive one (PolyBLEP).
fn saw(phase: &mut f32, dt: f32) -> f32 {
    *phase += dt;
    if *phase >= 1.0 {
        *phase -= 1.0;
    }
    let p = *phase;
    let blep = if p < dt {
        let t = p / dt;
        t + t - t * t - 1.0
    } else if p > 1.0 - dt {
        let t = (p - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    };
    2.0 * p - 1.0 - blep
}

struct Pad {
    level: f32,
    /// Cut-off frequency between these, moving `cycles` times per loop.
    low: f32,
    high: f32,
    cycles: f32,
    attack: f32,
    release: f32,
}
/// A chord held by detuned saws, each note through a filter that opens and closes slowly.
fn pad(out: &mut Ring, at: usize, len: usize, notes: &[f32], p: &Pad) {
    let (attack, release) = ((p.attack * SR) as usize, (p.release * SR) as usize);
    let total = len + release;
    let n = out.n as f32;
    for (k, note) in notes.iter().enumerate() {
        let f = hz(*note);
        let detune = [-0.0041f32, 0.0036, 0.0023, -0.0029];
        let mut ph: [f32; 4] = std::array::from_fn(|i| (k as f32 * 0.37 + i as f32 * 0.271).fract());
        let mut st = [[0f32; 2]; 2];
        // Higher notes softer, or the chord sounds like an organ.
        let level = p.level * (1.0 - 0.07 * k as f32) / (notes.len() as f32).sqrt();
        let (mut g, mut kf) = (0.0, 0.0);
        for i in 0..total {
            if i % 32 == 0 {
                let t = ((at + i) % out.n) as f32 / n;
                let sway = 0.5 + 0.5 * (TAU * (t * p.cycles + k as f32 * 0.17)).sin();
                g = (PI * (p.low * (p.high / p.low).powf(sway)) / SR).tan();
                kf = 1.0 / (1.0 + g * (g + 1.2));
            }
            let env = if i < attack {
                0.5 - 0.5 * (PI * i as f32 / attack as f32).cos()
            } else if i >= len {
                (0.5 + 0.5 * (PI * (i - len) as f32 / release as f32).cos()).powi(2)
            } else {
                1.0
            };
            let mut o = [0f32; 2];
            for c in 0..2 {
                let x = saw(&mut ph[c * 2], f * (1.0 + detune[c * 2]) / SR)
                    + saw(&mut ph[c * 2 + 1], f * (1.0 + detune[c * 2 + 1]) / SR);
                // State-variable low-pass: stays stable while the cut-off moves.
                let s = &mut st[c];
                let hp = (x - (g + 1.2) * s[0] - s[1]) * kf;
                let bp = g * hp + s[0];
                let lp = g * bp + s[1];
                s[0] = g * hp + bp;
                s[1] = g * bp + lp;
                o[c] = lp;
            }
            out.add(at + i, o[0] * env * level, o[1] * env * level);
        }
    }
}

/// Struck, electric-piano-like note: a sine bent by another that fades faster than it.
fn bell(out: &mut Ring, at: usize, note: f32, vel: f32, pan: f32, decay: f32, bright: f32) {
    let f = hz(note);
    let len = (decay * 5.0 * SR) as usize;
    let attack = 0.004 * SR;
    out.voice(at, len, pan, |i| {
        let t = i as f32 / SR;
        let env = (-t / decay).exp() * (i as f32 / attack).min(1.0);
        let bend = bright * vel * (-t / (decay * 0.35)).exp();
        let m = (TAU * f * 2.0 * t).sin() * bend;
        let tine = (TAU * f * 7.0 * t).sin() * 0.06 * vel * (-t / 0.05).exp();
        // The last stretch closes to zero, whatever is left of the decay.
        let close = ((len - i) as f32 / (0.02 * SR)).min(1.0);
        ((TAU * f * t + m).sin() + tine) * env * close * vel * 0.25
    });
}
/// The note and its fading repeats, from side to side.
#[allow(clippy::too_many_arguments)]
fn echoed(out: &mut Ring, at: usize, gap: usize, note: f32, vel: f32, pan: f32, decay: f32, bright: f32) {
    let (mut v, mut p, mut b) = (vel, pan, bright);
    for k in 0..4 {
        bell(out, at + gap * k, note, v, p, decay, b);
        v *= 0.42;
        p = if p <= 0.0 { 0.7 } else { -0.7 };
        b *= 0.6;
    }
}
fn bass(out: &mut Ring, at: usize, len: usize, note: f32, vel: f32) {
    let f = hz(note);
    let (attack, release) = (0.012 * SR, 0.09 * SR);
    out.voice(at, len + release as usize, 0.0, |i| {
        let t = i as f32 / SR;
        let env = (i as f32 / attack).min(1.0)
            * (1.0 - (i as f32 - len as f32).max(0.0) / release)
            * (0.65 + 0.35 * (-t * 5.0).exp());
        // A little drive makes it heard on a phone, which has no low end.
        let x = (TAU * f * t).sin() + 0.35 * (TAU * 2.0 * f * t).sin() + 0.12 * (TAU * 3.0 * f * t).sin();
        (x * 1.2).tanh() * env * vel * 0.3
    });
}
fn kick(out: &mut Ring, at: usize, vel: f32) {
    let mut ph = 0f32;
    out.voice(at, (0.32 * SR) as usize, 0.0, |i| {
        let t = i as f32 / SR;
        ph += (46.0 + 90.0 * (-t * 32.0).exp()) / SR;
        let env = (-t * 11.0).exp() * (i as f32 / 60.0).min(1.0) * ((0.32 - t) / 0.03).min(1.0);
        (TAU * ph).sin() * env * vel * 0.6
    });
}
fn noise_hit(out: &mut Ring, at: usize, rng: &mut Rng, f: [Biquad; 2], decay: f32, vel: f32, pan: f32) {
    let mut st = [[0f32; 2]; 2];
    out.voice(at, (decay * 7.0 * SR) as usize, pan, |i| {
        let t = i as f32 / SR;
        let x = f[0].run(rng.next(), &mut st[0]);
        f[1].run(x, &mut st[1]) * (-t / decay).exp() * (i as f32 / 40.0).min(1.0) * vel
    });
}
fn hat(out: &mut Ring, at: usize, rng: &mut Rng, vel: f32, pan: f32) {
    let f = [Biquad::high_pass(7500.0, 0.8), Biquad::low_pass(13_000.0, 0.6)];
    noise_hit(out, at, rng, f, 0.022, vel * 0.16, pan);
}
fn clap(out: &mut Ring, at: usize, rng: &mut Rng, vel: f32) {
    let f = [
        Biquad::band_pass(1700.0, 0.9),
        Biquad::high_pass(600.0, FRAC_1_SQRT_2),
    ];
    // Several hands, never together.
    for (d, v, p) in [(0, 0.5, -0.3), (430, 0.6, 0.35), (880, 1.0, 0.0)] {
        noise_hit(out, at + d, rng, f, 0.045, vel * v * 0.34, p);
    }
}

/// Eight delay lines that feed each other through a matrix that loses nothing: a smooth room without a metallic
/// ring.
fn reverb(dry: &Ring, secs: f32, damp: f32) -> Ring {
    const LEN: [usize; 8] = [1423, 1787, 2069, 2399, 2741, 3109, 3491, 3907];
    let mut out = Ring::new(dry.n);
    out.x.copy_from_slice(&dry.x);
    let mut lines: Vec<Vec<f32>> = LEN.iter().map(|l| vec![0.0; *l]).collect();
    let fb: Vec<f32> = LEN
        .iter()
        .map(|l| 10f32.powf(-3.0 * *l as f32 / SR / secs))
        .collect();
    let mut low = [0f32; 8];
    let mut at = 0usize;
    // Early sound is soft: a short pre-delay keeps the attack clear.
    let mut pre = vec![[0f32; 2]; 1100];
    out.process(|_, s| {
        let slot = at % pre.len();
        let x = std::mem::replace(&mut pre[slot], [s[0], s[1]]);
        let mut v = [0f32; 8];
        for (i, l) in lines.iter().enumerate() {
            low[i] += (l[at % LEN[i]] - low[i]) * damp;
            if low[i].abs() < 1e-15 {
                low[i] = 0.0;
            }
            v[i] = low[i] * fb[i];
        }
        s[0] = (v[0] - v[2] + v[4] - v[6]) * 0.5;
        s[1] = (v[1] - v[3] + v[5] - v[7]) * 0.5;
        // Householder reflection.
        let sum = v.iter().sum::<f32>() * 0.25;
        for (i, l) in lines.iter_mut().enumerate() {
            l[at % LEN[i]] = v[i] - sum + x[i % 2] * 0.5;
        }
        at += 1;
    });
    out
}

/// Same loudness for every bed, no peak that could clip.
fn master(mut r: Ring) -> Vec<f32> {
    r.filter(Biquad::high_pass(32.0, FRAC_1_SQRT_2));
    r.filter(Biquad::low_pass(15_000.0, FRAC_1_SQRT_2));
    let level = |x: &[f32]| {
        Meter::new()
            .and_then(|mut m| m.push(x).map(|_| m))
            .ok()
            .and_then(|m| m.lufs())
            .unwrap_or(BED_LUFS)
    };
    for _ in 0..2 {
        let g = crate::dsp::db_to_gain(BED_LUFS - level(&r.x));
        // Rounds the few peaks above -5 dBFS or so and leaves the rest as it is.
        r.x.iter_mut().for_each(|v| *v = soft(*v * g));
    }
    r.x
}
fn soft(v: f32) -> f32 {
    const K: f32 = 0.55;
    const ROOM: f32 = 0.33;
    if v.abs() <= K {
        v
    } else {
        v.signum() * (K + ROOM * ((v.abs() - K) / ROOM).tanh())
    }
}

/// Slow chords in D and a few high notes with a lot of space between them.
fn calm() -> Vec<f32> {
    let beat = (SR * 60.0 / 66.0) as usize;
    let mut dry = Ring::new(beat * 64);
    let chords: [(f32, [f32; 5]); 8] = [
        (38.0, [54.0, 57.0, 61.0, 64.0, 66.0]),
        (35.0, [54.0, 57.0, 61.0, 62.0, 66.0]),
        (43.0, [54.0, 57.0, 59.0, 62.0, 66.0]),
        (45.0, [52.0, 57.0, 59.0, 62.0, 64.0]),
        (38.0, [54.0, 57.0, 61.0, 64.0, 69.0]),
        (42.0, [52.0, 57.0, 61.0, 64.0, 69.0]),
        (40.0, [54.0, 55.0, 59.0, 62.0, 66.0]),
        (45.0, [52.0, 55.0, 59.0, 62.0, 64.0]),
    ];
    let p = Pad {
        level: 0.16,
        low: 380.0,
        high: 1500.0,
        cycles: 3.0,
        attack: 1.7,
        release: 2.8,
    };
    for (i, (root, notes)) in chords.iter().enumerate() {
        let at = i * 8 * beat;
        pad(&mut dry, at, 8 * beat, notes, &p);
        bass(&mut dry, at, 7 * beat, *root, 0.5);
        bass(&mut dry, at + 6 * beat, beat * 3 / 2, root + 12.0, 0.18);
    }
    // (beat, note, strength): two phrases of a question and an answer.
    let tune: [(f32, f32, f32); 22] = [
        (2.0, 78.0, 0.8),
        (3.5, 76.0, 0.6),
        (4.0, 73.0, 0.7),
        (10.0, 74.0, 0.7),
        (11.5, 73.0, 0.5),
        (12.0, 69.0, 0.7),
        (18.0, 71.0, 0.7),
        (19.5, 74.0, 0.6),
        (20.0, 78.0, 0.8),
        (26.0, 76.0, 0.7),
        (28.0, 71.0, 0.5),
        (34.0, 81.0, 0.7),
        (35.5, 78.0, 0.6),
        (36.0, 76.0, 0.7),
        (42.0, 73.0, 0.6),
        (43.5, 76.0, 0.6),
        (44.0, 69.0, 0.7),
        (50.0, 74.0, 0.7),
        (51.5, 71.0, 0.5),
        (52.0, 67.0, 0.6),
        (58.0, 71.0, 0.6),
        (60.0, 64.0, 0.6),
    ];
    for (i, (b, note, v)) in tune.iter().enumerate() {
        let pan = if i % 2 == 0 { -0.35 } else { 0.35 };
        echoed(
            &mut dry,
            (b * beat as f32) as usize,
            beat * 3 / 4,
            *note,
            v * 0.75,
            pan,
            1.1,
            0.7,
        );
    }
    let wet = reverb(&dry, 4.2, 0.35);
    dry.mix(&wet, 0.55);
    master(dry)
}

/// A steady, quiet arpeggio in A minor: something to work to, that never asks for attention.
fn focus() -> Vec<f32> {
    let beat = (SR * 60.0 / 84.0) as usize;
    let half = beat / 2;
    let beat = half * 2;
    let mut dry = Ring::new(beat * 64);
    let chords: [(f32, [f32; 5]); 8] = [
        (45.0, [57.0, 60.0, 64.0, 67.0, 71.0]),
        (41.0, [57.0, 60.0, 64.0, 65.0, 67.0]),
        (48.0, [55.0, 59.0, 60.0, 64.0, 67.0]),
        (43.0, [55.0, 59.0, 62.0, 64.0, 69.0]),
        (45.0, [57.0, 60.0, 64.0, 67.0, 71.0]),
        (41.0, [57.0, 60.0, 64.0, 65.0, 72.0]),
        (38.0, [57.0, 60.0, 62.0, 65.0, 69.0]),
        (40.0, [55.0, 59.0, 62.0, 64.0, 71.0]),
    ];
    let p = Pad {
        level: 0.10,
        low: 320.0,
        high: 950.0,
        cycles: 4.0,
        attack: 1.2,
        release: 2.0,
    };
    let steps: [[usize; 8]; 2] = [[0, 2, 1, 3, 2, 4, 3, 1], [0, 3, 2, 4, 1, 3, 2, 1]];
    let accents = [1.0, 0.55, 0.75, 0.55, 0.9, 0.5, 0.7, 0.6];
    let mut rng = Rng(0x7A3E_0001);
    for (i, (root, notes)) in chords.iter().enumerate() {
        let start = i * 8 * beat;
        pad(&mut dry, start, 8 * beat, notes, &p);
        for (bar, steps) in steps.iter().enumerate() {
            let at = start + bar * 4 * beat;
            bass(&mut dry, at, beat * 5 / 2, *root, 0.55);
            bass(
                &mut dry,
                at + 3 * beat,
                beat * 3 / 4,
                root + if bar == 0 { 7.0 } else { 12.0 },
                0.28,
            );
            kick(&mut dry, at, 0.32);
            kick(&mut dry, at + 2 * beat + half, 0.18);
            for (s, k) in steps.iter().enumerate() {
                // Up an octave, and a human's uneven touch.
                let vel = accents[s] * (0.5 + 0.05 * rng.next());
                let late = (rng.next().abs() * 260.0) as usize;
                let pan = (s as f32 / 7.0 - 0.5) * 0.7;
                echoed(
                    &mut dry,
                    at + s * half + late,
                    half * 3,
                    notes[*k] + 12.0,
                    vel,
                    pan,
                    0.34,
                    0.45,
                );
            }
            for b in 0..4 {
                hat(&mut dry, at + b * beat + half, &mut rng, 0.28, 0.25);
            }
        }
    }
    let wet = reverb(&dry, 2.6, 0.3);
    dry.mix(&wet, 0.32);
    master(dry)
}

/// Bright chords in C, a light beat and a bass that moves.
fn upbeat() -> Vec<f32> {
    let step = (SR * 60.0 / 112.0 / 4.0) as usize;
    let beat = step * 4;
    let bar = beat * 4;
    let mut keys = Ring::new(bar * 16);
    let mut drums = Ring::new(bar * 16);
    let chords: [(f32, [f32; 4]); 8] = [
        (41.0, [57.0, 60.0, 64.0, 67.0]),
        (43.0, [59.0, 62.0, 64.0, 67.0]),
        (48.0, [55.0, 60.0, 64.0, 67.0]),
        (45.0, [57.0, 60.0, 64.0, 67.0]),
        (41.0, [57.0, 60.0, 64.0, 69.0]),
        (43.0, [59.0, 62.0, 67.0, 71.0]),
        (40.0, [59.0, 62.0, 64.0, 67.0]),
        (45.0, [57.0, 60.0, 64.0, 72.0]),
    ];
    let p = Pad {
        level: 0.12,
        low: 700.0,
        high: 2400.0,
        cycles: 4.0,
        attack: 0.12,
        release: 0.7,
    };
    // Sixteenth notes; the off-beats are what makes it move.
    let stabs = [0usize, 3, 6, 10, 12];
    let bass_line = [
        (0usize, 3usize, 0.0f32),
        (3, 2, 0.0),
        (6, 3, 0.0),
        (10, 2, 12.0),
        (12, 2, 0.0),
        (14, 2, 7.0),
    ];
    let top = [2usize, 1, 3, 2, 0, 3, 1, 2];
    let mut rng = Rng(0x7A3E_0002);
    for b in 0..16 {
        let (root, notes) = chords[b % 8];
        let at = b * bar;
        let second = b >= 8;
        pad(&mut keys, at, bar, &notes, &p);
        for (i, s) in stabs.iter().enumerate() {
            for (k, n) in notes.iter().enumerate() {
                let v = if i == 0 { 0.55 } else { 0.42 } + 0.03 * rng.next();
                // Strummed, not struck.
                bell(
                    &mut keys,
                    at + s * step + k * 170,
                    *n,
                    v,
                    k as f32 * 0.3 - 0.45,
                    0.30,
                    0.9,
                );
            }
        }
        for (s, len, up) in bass_line {
            bass(&mut keys, at + s * step, len * step * 4 / 5, root + up, 0.6);
        }
        // The melody waits for the second half, so eight bars do not feel like four.
        for (i, k) in top.iter().enumerate() {
            if second || (b % 4 == 3 && i >= 4) {
                let pan = if i % 2 == 0 { 0.4 } else { -0.4 };
                echoed(
                    &mut keys,
                    at + i * 2 * step,
                    step * 3,
                    notes[*k] + 12.0,
                    0.36,
                    pan,
                    0.22,
                    0.7,
                );
            }
        }
        for s in [0usize, 7, 8] {
            kick(&mut drums, at + s * step, if s == 7 { 0.45 } else { 0.8 });
        }
        for s in [4usize, 12] {
            clap(&mut drums, at + s * step, &mut rng, 0.6);
        }
        for s in 0..16 {
            // A touch of swing on the weak sixteenths.
            let late = if s % 2 == 1 { step / 9 } else { 0 };
            let v = [0.55, 0.2, 0.9, 0.25][s % 4] + 0.06 * rng.next();
            hat(&mut drums, at + s * step + late, &mut rng, v, 0.3);
        }
        if b % 8 == 7 {
            for (i, s) in [13usize, 14, 15].iter().enumerate() {
                clap(&mut drums, at + s * step, &mut rng, 0.22 + 0.1 * i as f32);
            }
        }
    }
    // The keys breathe with the beat.
    for (i, f) in keys.x.chunks_exact_mut(2).enumerate() {
        let t = (i % beat) as f32 / beat as f32;
        let g = 1.0 - 0.38 * (1.0 - t).powi(3) * (t * 40.0).min(1.0);
        f[0] *= g;
        f[1] *= g;
    }
    let wet = reverb(&keys, 1.7, 0.4);
    keys.mix(&wet, 0.24);
    keys.mix(&drums, 1.0);
    let room = reverb(&drums, 0.6, 0.5);
    keys.mix(&room, 0.12);
    master(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn beds_are_musical_enough_to_ship() {
        assert!(bed("builtin:nada").is_none());
        for (name, _) in BEDS {
            let b = bed(name).unwrap();
            let secs = b.len() as f32 / 2.0 / SR;
            assert!((30.0..70.0).contains(&secs), "{name}: {secs} s");
            assert!(b.iter().all(|v| v.is_finite()));
            let mut m = Meter::new().unwrap();
            m.push(&b).unwrap();
            assert!(
                (m.lufs().unwrap() - BED_LUFS).abs() < 0.7,
                "{name}: {:?}",
                m.lufs()
            );
            assert!(m.true_peak() < -0.8, "{name}: {}", m.true_peak());
            // The seam is no rougher than the inside.
            let jump = |i: usize| (b[i * 2 % b.len()] - b[i * 2 - 2]).abs();
            let n = b.len() / 2;
            let usual = (1..n).step_by(7).map(jump).fold(0f32, f32::max);
            assert!(jump(n) <= usual, "{name}: {} > {usual}", jump(n));
            // No hole anywhere, and a stereo image.
            for (i, c) in b.chunks(96_000).enumerate() {
                let e = c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32;
                assert!(e > 1e-4, "{name}: quiet at {i} s");
            }
            assert!(b.chunks(2).step_by(100).any(|f| (f[0] - f[1]).abs() > 0.01));
            assert!(Arc::ptr_eq(&b, &bed(name).unwrap()));
        }
    }
}
