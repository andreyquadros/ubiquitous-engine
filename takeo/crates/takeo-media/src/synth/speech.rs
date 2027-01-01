//! A murmur with the rhythm of speech: a buzzing source through three resonances that follow the vowels of each
//! word, noise for the hisses and short silences before the stops. Nobody would take it for a person, but the
//! silence cutter, the noise reduction and the captions meet the real thing: syllables, sentences and pauses.

use super::Noise;
use crate::audio::RATE;
use crate::dsp::Biquad;
use std::f32::consts::{PI, TAU};
use takeo_core::model::Word;
use takeo_core::time::{Us, SEC};

#[derive(Clone, Copy)]
struct Sound {
    formants: [f32; 3],
    /// Voice, hiss (4 kHz and up) and breath (1 to 3 kHz) levels.
    voice: f32,
    hiss: f32,
    breath: f32,
    weight: f32,
    stop: bool,
}
fn sound(c: char, next: Option<char>) -> Option<Sound> {
    let soft = matches!(next, Some('e' | 'i' | 'é' | 'í' | 'ê'));
    let s = |formants, voice, hiss, breath, weight, stop| Sound {
        formants,
        voice,
        hiss,
        breath,
        weight,
        stop,
    };
    const MID: [f32; 3] = [420.0, 1450.0, 2500.0];
    Some(match c {
        'a' | 'á' | 'à' | 'â' => s([760.0, 1280.0, 2500.0], 1.0, 0.0, 0.01, 1.5, false),
        'ã' => s([600.0, 1200.0, 2400.0], 0.9, 0.0, 0.01, 1.6, false),
        'e' | 'ê' => s([430.0, 1950.0, 2600.0], 0.95, 0.0, 0.01, 1.4, false),
        'é' => s([570.0, 1800.0, 2550.0], 1.0, 0.0, 0.01, 1.5, false),
        'i' | 'í' | 'y' => s([300.0, 2250.0, 2950.0], 0.8, 0.0, 0.01, 1.3, false),
        'o' | 'ô' | 'õ' => s([440.0, 860.0, 2400.0], 0.95, 0.0, 0.01, 1.4, false),
        'ó' => s([580.0, 950.0, 2450.0], 1.0, 0.0, 0.01, 1.5, false),
        'u' | 'ú' => s([330.0, 760.0, 2350.0], 0.8, 0.0, 0.01, 1.3, false),
        'm' | 'n' => s([260.0, 1150.0, 2300.0], 0.45, 0.0, 0.0, 0.9, false),
        'l' | 'r' => s([360.0, 1250.0, 2500.0], 0.55, 0.0, 0.01, 0.7, false),
        's' | 'ç' => s(MID, 0.0, 0.5, 0.05, 1.0, false),
        'x' => s(MID, 0.0, 0.3, 0.25, 1.0, false),
        'c' if soft => s(MID, 0.0, 0.5, 0.05, 1.0, false),
        'z' => s(MID, 0.35, 0.3, 0.03, 0.9, false),
        'j' => s(MID, 0.35, 0.2, 0.2, 0.9, false),
        'g' if soft => s(MID, 0.35, 0.2, 0.2, 0.9, false),
        'f' => s(MID, 0.0, 0.12, 0.12, 0.9, false),
        'v' => s(MID, 0.35, 0.08, 0.08, 0.8, false),
        'p' | 't' | 'c' | 'q' | 'k' => s(MID, 0.0, 0.25, 0.3, 0.9, true),
        'b' | 'd' | 'g' => s(MID, 0.2, 0.08, 0.12, 0.8, true),
        // `h` is mute.
        _ => return None,
    })
}

const STEP: usize = 48;

/// Mono at 48 kHz, `length` long, with the noise of a quiet room under it.
pub fn speak(words: &[Word], length: Us) -> Vec<f32> {
    let n = (length as i128 * RATE as i128 / SEC as i128) as usize;
    let sr = RATE as f32;
    // Controls once per millisecond: formants, voice, hiss, breath, pitch.
    let mut ctl = vec![[420.0f32, 1450.0, 2500.0, 0.0, 0.0, 0.0, 110.0]; n / STEP + 1];
    let mut first = 0;
    for (i, w) in words.iter().enumerate() {
        let start_of_sentence = i == 0 || words[i - 1].ends_segment;
        if start_of_sentence {
            first = i;
        }
        let last = words[i..]
            .iter()
            .position(|w| w.ends_segment)
            .map_or(i, |k| i + k);
        let (s0, s1) = (
            words[first].start as f32,
            words[last].end.max(words[first].start + 1) as f32,
        );
        let letters: Vec<char> = w
            .text
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphabetic())
            .collect();
        let sounds: Vec<Sound> = letters
            .iter()
            .enumerate()
            .filter_map(|(k, c)| sound(*c, letters.get(k + 1).copied()))
            .collect();
        let total: f32 = sounds.iter().map(|s| s.weight).sum();
        let (mut t, d) = (w.start as f32 / 1000.0, (w.end - w.start) as f32 / 1000.0);
        for (k, s) in sounds.iter().enumerate() {
            let len = d * s.weight / total.max(1e-6);
            for ms in 0..len.ceil() as usize {
                let x = ms as f32 / len;
                let at = t + ms as f32;
                let Some(c) = ctl.get_mut(at as usize) else { break };
                // A stop is a closure and then a burst.
                let open = if !s.stop {
                    1.0
                } else if x < 0.6 {
                    0.0
                } else {
                    (-(x - 0.6) * 7.0).exp()
                };
                let song = 1.0 - 0.24 * (at * 1000.0 - s0) / (s1 - s0);
                let stress = if k < 4 {
                    0.07 * (PI * (at * 1000.0 - w.start as f32) / (d * 1000.0)).sin()
                } else {
                    0.0
                };
                *c = [
                    s.formants[0],
                    s.formants[1],
                    s.formants[2],
                    if s.stop { s.voice } else { s.voice * open },
                    s.hiss * open,
                    s.breath * open,
                    132.0 * (song + stress),
                ];
            }
            t += len;
        }
    }
    // The mouth does not jump: everything glides.
    let ease = [22.0, 22.0, 22.0, 14.0, 7.0, 5.0, 40.0f32].map(|ms| 1.0 - (-1.0 / ms).exp());
    let mut cur = ctl[0];
    let mut noise = Noise(0x1357_9BDF);
    let mut phase = 0f32;
    let mut last = 0f32;
    let mut st = [[0f32; 2]; 3];
    let mut tilt = [0f32; 2];
    let mut extra = [[0f32; 2]; 3];
    let hiss = Biquad::high_pass(4200.0, 0.9);
    let breath = Biquad::band_pass(1900.0, 0.8);
    let glottis = Biquad::low_pass(3800.0, 0.6);
    let room = Biquad::low_pass(1200.0, 0.5);
    let mut q = [Biquad::band_pass(420.0, 5.0); 3];
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i % STEP == 0 {
            let to = &ctl[i / STEP];
            for ((c, t), k) in cur.iter_mut().zip(to).zip(ease) {
                *c += (t - *c) * k;
            }
            for (k, q) in q.iter_mut().enumerate() {
                *q = Biquad::band_pass(cur[k], cur[k] / [80.0, 110.0, 160.0][k]);
            }
        }
        let t = i as f32 / sr;
        phase += cur[6] * (1.0 + 0.012 * (TAU * 4.7 * t).sin()) / sr;
        phase -= phase.floor();
        let w = noise.next();
        // Vocal folds open slowly and shut at once (Rosenberg's pulse); the lips radiate its slope, and the shut is
        // what rings the resonances.
        let flow = if phase < 0.42 {
            0.5 - 0.5 * (PI * phase / 0.42).cos()
        } else if phase < 0.58 {
            (PI / 2.0 * (phase - 0.42) / 0.16).cos()
        } else {
            0.0
        };
        let slope = (flow - last) * sr / 1000.0;
        last = flow;
        let source = glottis.run(slope + w * 0.05, &mut tilt) * cur[3];
        let voiced: f32 = q
            .iter()
            .zip(&mut st)
            .zip([1.0, -0.8, 0.6])
            .map(|((q, s), g)| q.run(source, s) * g)
            .sum();
        out.push(
            voiced
                + hiss.run(w, &mut extra[0]) * cur[4] * 0.14
                + breath.run(w, &mut extra[1]) * cur[5] * 0.3
                + room.run(w, &mut extra[2]) * 0.0016,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{levels_track, MemSource};
    use crate::*;
    #[test]
    fn it_has_the_level_and_the_pauses_of_speech() {
        let words = super::super::script();
        let x = speak(&words, super::super::DEMO_LENGTH);
        assert!(x.iter().all(|v| v.abs() < 0.9));
        let two: Vec<f32> = x.iter().flat_map(|v| [*v, *v]).collect();
        let l = levels_track(
            &mut MemSource(Arc::new(two)),
            true,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let mean = |a: Us, b: Us, v: &[f32]| {
            let s = &v[(a / 10_000) as usize..(b / 10_000) as usize];
            s.iter().sum::<f32>() / s.len() as f32
        };
        for w in &words {
            assert!(
                mean(w.start, w.end, &l.db) > -38.0,
                "{}: {}",
                w.text,
                mean(w.start, w.end, &l.db)
            );
        }
        for p in words.windows(2).filter(|p| p[1].start - p[0].end > SEC / 2) {
            let quiet = mean(p[0].end + 150_000, p[1].start - 50_000, &l.db);
            assert!(quiet < -55.0, "{quiet}");
        }
    }
}
