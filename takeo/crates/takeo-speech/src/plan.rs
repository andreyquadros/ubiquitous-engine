//! From the probabilities of the voice detector to pieces of audio that fit in one pass of Whisper, and back from
//! the time of a piece to the time of the recording. Everything is counted in samples: an hour has no drift.

use std::ops::Range;

pub(crate) const RATE: usize = 16_000;
/// Samples per probability of Silero.
pub(crate) const FRAME: usize = 512;
const MS: usize = RATE / 1000;

/// Whisper hears 30 s at a time and stops by itself in the last second of its window.
const LONGEST: usize = 28 * RATE;
/// Longest stretch of speech without a place to cut.
const STRETCH: usize = 10 * RATE;
/// Pauses up to here stay as they are.
const JOIN: usize = 200 * MS;
/// Sound kept after the end of the speech.
const TAIL: usize = 100 * MS;
/// Most silence that is left of a pause. In a longer one Whisper invents sentences; with a much shorter one it
/// stops seeing where the real ones end.
const PAUSE: usize = 600 * MS;
/// Whisper behaves badly under a second.
const SHORTEST: usize = 1100 * MS;

/// Speech without a noticeable pause, or a part of it when it is long.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stretch {
    pub start: usize,
    pub end: usize,
    /// The voice really starts (stops) there. False where a long stretch was divided.
    pub opens: bool,
    pub closes: bool,
}

/// Silero's own rules: starts above 0.5, stops under 0.35 for 100 ms, forgets what lasts less than 250 ms.
pub(crate) fn stretches(probs: &[f32], total: usize) -> Vec<Stretch> {
    const QUIET: usize = 100 * MS;
    const SPEECH: usize = 250 * MS;
    const PAD: usize = 30 * MS;
    let mut found: Vec<Range<usize>> = vec![];
    let mut start = None;
    let mut quiet = None;
    let mut close = |from: usize, to: usize| {
        if to - from > SPEECH {
            found.push(from..to);
        }
    };
    for (i, p) in probs.iter().enumerate() {
        let at = i * FRAME;
        match start {
            None if *p >= 0.5 => start = Some(at),
            None => {}
            Some(_) if *p >= 0.5 => quiet = None,
            Some(from) if *p < 0.35 => {
                let since = *quiet.get_or_insert(at);
                if at - since >= QUIET {
                    close(from, since);
                    (start, quiet) = (None, None);
                }
            }
            Some(_) => {}
        }
    }
    if let Some(from) = start {
        close(from, total.max(from));
    }

    let mut out: Vec<Stretch> = vec![];
    for (i, r) in found.iter().enumerate() {
        // Two neighbours share the pause between them when it is shorter than both margins.
        let before = i.checked_sub(1).map_or(0, |p| (found[p].end + r.start) / 2);
        let after = found.get(i + 1).map_or(total, |n| (r.end + n.start) / 2);
        let mut s = Stretch {
            start: r.start.saturating_sub(PAD).max(before),
            end: (r.end + PAD).min(after),
            opens: true,
            closes: false,
        };
        // At the least voiced point: usually between two words.
        while s.end - s.start > STRETCH {
            let zone = (s.start + STRETCH / 2) / FRAME..(s.start + STRETCH) / FRAME;
            let cut = zone
                .min_by(|a, b| {
                    let p = |i: &usize| probs.get(*i).copied().unwrap_or(1.0);
                    p(a).total_cmp(&p(b))
                })
                .map_or(s.start + STRETCH, |i| i * FRAME + FRAME / 2);
            out.push(Stretch { end: cut, ..s });
            s = Stretch {
                start: cut,
                opens: false,
                ..s
            };
        }
        out.push(Stretch { closes: true, ..s });
    }
    out
}

/// What Whisper hears in one pass.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chunk {
    pub speech: Vec<Stretch>,
    /// (place in the chunk, place in the recording), in order.
    pieces: Vec<(usize, Range<usize>)>,
    pub len: usize,
}
impl Chunk {
    fn new(speech: &[Stretch], total: usize) -> Self {
        let mut pieces: Vec<(usize, Range<usize>)> = vec![];
        let mut len = 0;
        for (i, s) in speech.iter().enumerate() {
            let next = speech.get(i + 1).map_or(total, |n| n.start);
            let whole = next - s.end <= JOIN && i + 1 < speech.len();
            let end = if whole { next } else { (s.end + TAIL).min(next) };
            match pieces.last_mut() {
                Some((_, r)) if r.end == s.start => r.end = end,
                _ => pieces.push((len, s.start..end)),
            }
            len += end - s.start + if whole { 0 } else { (next - end).min(PAUSE - TAIL) };
        }
        Self {
            speech: speech.to_vec(),
            pieces,
            len: len.max(SHORTEST),
        }
    }

    /// The audio to be heard; `read` fetches a part of the recording.
    pub fn audio<E>(
        &self,
        mut read: impl FnMut(Range<usize>, &mut [f32]) -> Result<(), E>,
    ) -> Result<Vec<f32>, E> {
        let mut out = vec![0.0; self.len];
        for (at, src) in &self.pieces {
            read(src.clone(), &mut out[*at..*at + src.len()])?;
        }
        Ok(out)
    }

    /// Time of the chunk to time of the recording.
    pub fn to_source(&self, t: usize) -> usize {
        let i = self.pieces.partition_point(|(at, _)| *at <= t).saturating_sub(1);
        self.pieces
            .get(i)
            .map_or(0, |(at, src)| src.start + t.saturating_sub(*at).min(src.len()))
    }

    /// Where a stretch of the list ends as far as a word is concerned.
    pub fn until(&self, i: usize) -> usize {
        match self.speech.get(i + 1) {
            Some(n) => (self.speech[i].end + TAIL).min(n.start),
            None => usize::MAX,
        }
    }
}

/// Groups the stretches, preferring to divide at the longest pause of the second half of each group.
pub(crate) fn chunks(speech: &[Stretch], total: usize) -> Vec<Chunk> {
    let mut out = vec![];
    let mut rest = speech;
    while !rest.is_empty() {
        let mut fits = 1;
        while fits < rest.len() && Chunk::new(&rest[..fits + 1], total).len <= LONGEST {
            fits += 1;
        }
        let n = if fits == rest.len() {
            fits
        } else {
            (1..=fits)
                .filter(|n| *n == fits || Chunk::new(&rest[..*n], total).len >= LONGEST / 2)
                .max_by_key(|n| rest[*n].start - rest[*n - 1].end)
                .unwrap_or(fits)
        };
        out.push(Chunk::new(&rest[..n], total));
        rest = &rest[n..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(parts: &[(f32, f32)]) -> (Vec<f32>, usize) {
        let probs: Vec<f32> = parts
            .iter()
            .flat_map(|(secs, p)| vec![*p; (secs * RATE as f32) as usize / FRAME])
            .collect();
        let total = probs.len() * FRAME;
        (probs, total)
    }

    #[test]
    fn silence_and_blips_are_not_speech() {
        for parts in [
            &[(60.0, 0.1)][..],
            &[(5.0, 0.45)],
            &[(5.0, 0.0), (0.2, 0.9), (5.0, 0.0)],
            &[],
            &[(3.0, f32::NAN)],
        ] {
            let (p, n) = frames(parts);
            assert_eq!(stretches(&p, n), [], "{parts:?}");
            assert_eq!(chunks(&stretches(&p, n), n), []);
        }
    }

    #[test]
    fn speech_is_found_with_a_margin() {
        let (p, n) = frames(&[
            (1.024, 0.0),
            (2.048, 0.9),
            (0.064, 0.1),
            (1.024, 0.9),
            (1.024, 0.0),
        ]);
        let s = stretches(&p, n);
        // The 64 ms hole is inside a word.
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].start, s[0].end), (16384 - 480, 16384 + 50176 + 480));
        // Speech until the last sample.
        let (p, n) = frames(&[(1.024, 0.0), (1.024, 0.9)]);
        assert_eq!(stretches(&p, n)[0].end, n);
    }

    /// Hours of pseudo-random speech: nothing is lost, nothing overlaps, everything fits and maps back exactly.
    #[test]
    fn every_sample_of_speech_is_heard_once() {
        let mut seed = 7u32;
        let mut rnd = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % n
        };
        let mut probs = vec![];
        while probs.len() < 4 * 3600 * RATE / FRAME {
            let voice = 1 + rnd(1500) as usize;
            probs.extend((0..voice).map(|_| 0.5 + rnd(50) as f32 / 100.0));
            probs.extend(std::iter::repeat_n(0.0, 1 + rnd(150) as usize));
        }
        let total = probs.len() * FRAME;
        let speech = stretches(&probs, total);
        assert!(speech.windows(2).all(|w| w[0].end <= w[1].start));
        let plan = chunks(&speech, total);
        assert_eq!(
            plan.iter().flat_map(|c| c.speech.clone()).collect::<Vec<_>>(),
            speech
        );
        for c in &plan {
            assert!(c.len <= LONGEST, "{}", c.len);
            assert!(c.pieces.windows(2).all(|w| w[0].0 + w[0].1.len() <= w[1].0));
            for (at, src) in &c.pieces {
                assert_eq!(c.to_source(*at), src.start);
                assert_eq!(c.to_source(at + src.len() - 1), src.end - 1);
            }
            for s in &c.speech {
                assert!(
                    c.pieces.iter().any(|(_, r)| r.start <= s.start && s.end <= r.end),
                    "{s:?}"
                );
            }
        }
        // Passes cost the same whatever they hold: few of them may be half empty.
        let used: usize = plan.iter().map(|c| c.len).sum();
        assert!(
            used / plan.len() > LONGEST * 6 / 10,
            "{}",
            used / plan.len() / RATE
        );
    }

    #[test]
    fn a_long_speech_is_divided_where_the_voice_is_weakest() {
        let (mut p, n) = frames(&[(60.0, 0.9)]);
        p[250] = 0.6;
        let s = stretches(&p, n);
        assert_eq!(s[0].end, 250 * FRAME + FRAME / 2);
        assert_eq!((s[0].opens, s[0].closes), (true, false));
        assert_eq!((s[1].opens, s[1].start), (false, s[0].end));
        assert!(s.last().unwrap().closes);
        // Divided speech is heard without a hole.
        let c = &chunks(&s, n)[0];
        assert!(c.speech.len() > 1);
        assert_eq!(c.pieces.len(), 1);
    }

    #[test]
    fn groups_are_divided_at_the_longest_pause() {
        let mut parts = vec![];
        for i in 0..12 {
            parts.push((3.0, 0.9));
            parts.push((if i == 5 { 2.0 } else { 0.3 }, 0.0));
        }
        let (p, n) = frames(&parts);
        let c = chunks(&stretches(&p, n), n);
        assert_eq!(c[0].speech.len(), 6);
    }

    #[test]
    fn a_short_word_is_padded_with_silence() {
        let (p, n) = frames(&[(1.0, 0.0), (0.4, 0.9), (1.0, 0.0)]);
        let c = &chunks(&stretches(&p, n), n)[0];
        let audio = c
            .audio(|r, out| {
                assert_eq!(r.len(), out.len());
                out.fill(1.0);
                Ok::<_, ()>(())
            })
            .unwrap();
        assert_eq!(audio.len(), SHORTEST);
        let heard = audio.iter().filter(|v| **v == 1.0).count();
        assert_eq!(heard, c.speech[0].end - c.speech[0].start + TAIL);
        assert_eq!(audio[SHORTEST - 1], 0.0);
        // Past the end of the sound: still inside the recording.
        assert!(c.to_source(usize::MAX) <= n);
    }
}
