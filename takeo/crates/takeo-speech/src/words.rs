//! Whisper's tokens to words with times.

use crate::plan::{Chunk, Stretch, RATE};
use takeo_core::model::Word;
use takeo_core::time::Us;

/// One text token. Times are in hundredths of a second of the chunk.
pub(crate) struct Token<'a> {
    pub bytes: &'a [u8],
    pub p: f32,
    /// Whisper's phrase.
    pub segment: usize,
    /// Where the token ends according to the attention of the model; negative when it was not computed.
    pub dtw: i64,
    /// Whisper's rough guess.
    pub t0: i64,
    pub t1: i64,
}

struct Raw {
    bytes: Vec<u8>,
    start: usize,
    end: usize,
    /// End of the first token, which is always inside the word: tells which stretch of speech owns it.
    anchor: usize,
    p: f32,
    tokens: u32,
    /// That every piece of it with letters is right.
    whole: f32,
    segment: usize,
}

/// What was heard, and how sure the model is of each word on average, its marks too.
#[derive(Default)]
pub(crate) struct Heard {
    pub words: Vec<Word>,
    pub sure: Vec<f32>,
}
impl Heard {
    pub fn extend(&mut self, more: Self) {
        self.words.extend(more.words);
        self.sure.extend(more.sure);
    }
    pub fn sure(&self) -> f32 {
        self.sure.iter().sum::<f32>() / self.sure.len().max(1) as f32
    }
}

fn samples(t: i64) -> usize {
    usize::try_from(t).unwrap_or(0).saturating_mul(RATE / 100)
}
fn us(samples: usize) -> Us {
    (samples as i64).saturating_mul(1_000_000) / RATE as i64
}

pub(crate) fn words(tokens: &[Token], chunk: &Chunk, lang: &str) -> Heard {
    // Without spaces a whole sentence would be one word.
    let spaceless = matches!(lang, "zh" | "ja" | "yue" | "th" | "lo" | "my" | "km");
    let mut raw: Vec<Raw> = vec![];
    let mut previous = None;
    let mut segment = usize::MAX;
    for t in tokens {
        let end = samples(if t.dtw >= 0 { t.dtw } else { t.t1 });
        // A character may be divided between two tokens: only bytes can be joined.
        let whole = raw.last().is_none_or(|w| std::str::from_utf8(&w.bytes).is_ok());
        let opens = t.segment != segment || t.bytes.first() == Some(&b' ') || spaceless;
        if raw.is_empty() || (opens && whole) {
            raw.push(Raw {
                bytes: vec![],
                // The attention only tells where tokens end, so a word starts where the one before it ended.
                start: previous.unwrap_or_else(|| samples(t.t0)),
                end,
                anchor: end,
                p: 0.0,
                tokens: 0,
                whole: 1.0,
                segment: t.segment,
            });
        }
        segment = t.segment;
        previous = Some(end);
        if let Some(w) = raw.last_mut() {
            w.bytes.extend_from_slice(t.bytes);
            w.end = end;
            w.p += t.p;
            w.tokens += 1;
            // A comma that could be a full stop does not make the word another one. The half of a character does.
            let text = String::from_utf8_lossy(t.bytes);
            if text.contains(|c: char| c.is_alphanumeric() || c == '\u{fffd}') {
                w.whole *= t.p;
            }
        }
    }

    let mut out: Vec<(Raw, String)> = vec![];
    for mut w in raw {
        let text = String::from_utf8_lossy(&w.bytes).trim().replace('\u{fffd}', "");
        // "[Música]", "♪": what is not said.
        if text.is_empty() || text.starts_with(['[', '♪']) {
            continue;
        }
        if !text.chars().any(char::is_alphanumeric) {
            // " !" in French, dashes, closing quotes.
            if let Some((_, last)) = out.last_mut() {
                last.push_str(&text);
            }
            continue;
        }
        w.start = chunk.to_source(w.start);
        w.end = chunk.to_source(w.end);
        w.anchor = chunk.to_source(w.anchor);
        out.push((w, text));
    }
    let mut times: Vec<_> = out.iter().map(|(w, _)| (w.start, w.end, w.anchor)).collect();
    pin_edges(&mut times, chunk);
    spread(&mut times);

    let closed = chunk.speech.last().is_some_and(|s| s.closes);
    let word = |i: usize| {
        let (w, text) = &out[i];
        Word {
            // "Acacha" is two pieces that go well one after the other and one that does not: on average it would be
            // as sure as a word that was heard well.
            confidence: w.whole.clamp(0.0, 1.0),
            ends_segment: out.get(i + 1).map_or(closed, |(n, _)| n.segment != w.segment),
            ..Word::new(text, us(times[i].0), us(times[i].1))
        }
    };
    Heard {
        words: (0..out.len()).map(word).collect(),
        sure: out.iter().map(|(w, _)| w.p / w.tokens.max(1) as f32).collect(),
    }
}

/// Stretches of speech, a second or longer, where no word was written.
pub(crate) fn unheard(speech: &[Stretch], words: &[Word]) -> Vec<Stretch> {
    speech
        .iter()
        .filter(|s| s.end - s.start >= RATE)
        .filter(|s| !words.iter().any(|w| w.start < us(s.end) && w.end > us(s.start)))
        .copied()
        .collect()
}

/// The voice detector knows better than Whisper where a phrase starts and ends: its first and last words go to
/// the edges of the speech. The idea comes from OpenScreen (MIT), `electron/stt/snapWordBoundaries.ts`.
fn pin_edges(times: &mut [(usize, usize, usize)], chunk: &Chunk) {
    /// Farther than this it is a word that Whisper did not write, not an imprecise edge.
    const FAR: usize = RATE;
    let mut next = 0;
    let mut phrase = 0;
    let mut opening = 0;
    for (i, s) in chunk.speech.iter().enumerate() {
        if s.opens {
            (phrase, opening) = (next, s.start);
        }
        while next < times.len() && times[next].2 < chunk.until(i) {
            next += 1;
        }
        if !s.closes || phrase == next {
            continue;
        }
        let first = &mut times[phrase];
        if first.0 < opening + FAR {
            first.0 = opening;
            first.1 = first.1.max(opening);
        }
        let last = &mut times[next - 1];
        if last.1 + FAR > s.end {
            last.1 = s.end.max(last.0);
        }
    }
    // Neighbours do not overlap; an edge that was pinned wins over a guess.
    for i in (0..times.len()).rev() {
        if let Some(n) = times.get(i + 1).map(|n| n.0) {
            times[i].0 = times[i].0.min(n);
            times[i].1 = times[i].1.min(n);
        }
        times[i].1 = times[i].1.max(times[i].0);
    }
}

/// Whisper sometimes gives the same time to several words: they share the room up to the next one, because a word
/// without duration cannot be shown, selected or cut.
fn spread(times: &mut [(usize, usize, usize)]) {
    const LEAST: usize = RATE / 50;
    let mut i = 0;
    while i < times.len() {
        let mut j = i;
        while j + 1 < times.len() && times[j].1 - times[j].0 < LEAST {
            j += 1;
        }
        if times[j].1 - times[j].0 < LEAST && i > 0 && j + 1 == times.len() {
            // Nothing after it to share with.
            i -= 1;
        }
        let (from, to) = (times[i].0, times[j].1.max(times[i].0));
        let n = j - i + 1;
        if n > 1 {
            for (k, t) in times[i..=j].iter_mut().enumerate() {
                (t.0, t.1) = (from + (to - from) * k / n, from + (to - from) * (k + 1) / n);
            }
        }
        i = j + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::chunks;

    const S: usize = RATE;
    fn one(speech: &[(usize, usize)]) -> Chunk {
        let s: Vec<_> = speech
            .iter()
            .map(|(a, b)| Stretch {
                start: *a,
                end: *b,
                opens: true,
                closes: true,
            })
            .collect();
        let mut c = chunks(&s, 100 * S);
        assert_eq!(c.len(), 1);
        c.remove(0)
    }
    fn heard(tokens: &[Token], chunk: &Chunk, lang: &str) -> Vec<Word> {
        let h = words(tokens, chunk, lang);
        assert_eq!(h.words.len(), h.sure.len());
        h.words
    }
    fn tok(text: &str, dtw: i64) -> Token<'_> {
        raw(text.as_bytes(), dtw, 0)
    }
    fn raw(bytes: &[u8], dtw: i64, segment: usize) -> Token<'_> {
        Token {
            bytes,
            p: 0.5,
            segment,
            dtw,
            t0: 7,
            t1: 9,
        }
    }
    fn texts(w: &[Word]) -> Vec<&str> {
        w.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn a_word_starts_where_the_previous_token_ended() {
        let c = one(&[(10 * S, 13 * S)]);
        let w = heard(
            &[
                tok(" Vamos", 60),
                tok(" abrir", 110),
                tok(" o", 130),
                tok(" menu", 180),
                tok(".", 280),
            ],
            &c,
            "pt",
        );
        assert_eq!(texts(&w), ["Vamos", "abrir", "o", "menu."]);
        let t: Vec<_> = w.iter().map(|w| (w.start / 1000, w.end / 1000)).collect();
        // The first and the last go to the edges of the speech.
        assert_eq!(
            t,
            [(10000, 10600), (10600, 11100), (11100, 11300), (11300, 13000)]
        );
        assert_eq!(
            w.iter().map(|w| w.ends_segment).collect::<Vec<_>>(),
            [false, false, false, true]
        );
        assert_eq!(w[0].confidence, 0.5);
    }

    #[test]
    fn a_word_is_as_sure_as_all_its_pieces() {
        let c = one(&[(0, 5 * S)]);
        let sure = |text: &'static str, p: f32| Token { p, ..tok(text, 100) };
        let half = |b: &'static [u8], p: f32| Token { p, ..raw(b, 100, 0) };
        let h = words(
            &[
                sure(" ac", 0.9),
                sure("acha", 0.5),
                sure(",", 0.2),
                sure(" medida", 0.8),
                sure(".", 0.4),
                half(b" ", 1.0),
                half(&"ã".as_bytes()[..1], 0.5),
                half(&"ã".as_bytes()[1..], 0.5),
            ],
            &c,
            "pt",
        );
        assert_eq!(texts(&h.words), ["acacha,", "medida.", "ã"]);
        let all: Vec<_> = h.words.iter().map(|w| (w.confidence * 100.0).round()).collect();
        assert_eq!(all, [45.0, 80.0, 25.0]);
        // Of all that was written.
        let all: Vec<_> = h.sure.iter().map(|p| (p * 100.0).round()).collect();
        assert_eq!(all, [53.0, 60.0, 67.0]);
        assert!((h.sure() - 0.6).abs() < 0.01, "{}", h.sure());
    }

    #[test]
    fn times_skip_the_silence_that_was_taken_out() {
        // 1 s of speech, ten of silence, 1 s of speech. In the chunk the second starts at 1.6 s.
        let c = one(&[(0, S), (11 * S, 12 * S)]);
        let w = heard(
            &[
                tok(" um", 50),
                tok(" dois", 98),
                tok(" três", 210),
                tok(" quatro", 255),
            ],
            &c,
            "pt",
        );
        let t: Vec<_> = w.iter().map(|w| (w.start / 1000, w.end / 1000)).collect();
        assert_eq!(t, [(0, 500), (500, 1000), (11000, 11500), (11500, 12000)]);
    }

    #[test]
    fn characters_divided_between_tokens_are_joined() {
        let c = one(&[(0, 5 * S)]);
        let a = "ação".as_bytes();
        let w = heard(
            &[
                raw(b" ", 10, 0),
                raw(&a[..2], 20, 0),
                raw(&a[2..], 40, 0),
                tok(" já", 90),
            ],
            &c,
            "pt",
        );
        assert_eq!(texts(&w), ["ação", "já"]);
        // The second half opens a segment, or the language has no spaces: still the same character.
        let k = "日本".as_bytes();
        let w = heard(
            &[raw(&k[..2], 10, 0), raw(&k[2..3], 20, 1), raw(&k[3..], 40, 1)],
            &c,
            "ja",
        );
        assert_eq!(texts(&w), ["日", "本"]);
        // Bytes that never become text do not travel.
        let w = heard(&[raw(&k[..2], 10, 0)], &c, "ja");
        assert!(w.is_empty(), "{w:?}");
    }

    #[test]
    fn what_is_not_said_is_left_out() {
        let c = one(&[(0, 5 * S)]);
        let w = heard(
            &[
                tok(" [Música]", 10),
                tok(" -", 20),
                tok(" Oi", 90),
                tok(" !", 95),
                tok(" ♪", 99),
            ],
            &c,
            "pt",
        );
        assert_eq!(texts(&w), ["Oi!"]);
    }

    #[test]
    fn sentences_that_whisper_jumped_over_are_noticed() {
        let c = one(&[
            (0, 2 * S),
            (3 * S, 6 * S),
            (7 * S, 7 * S + S / 2),
            (8 * S, 10 * S),
        ]);
        let w = heard(&[tok(" um", 100), tok(" dois", 200), tok(" três", 890)], &c, "pt");
        // The half second in the middle is not worth another pass.
        assert_eq!(unheard(&c.speech, &w), [c.speech[1]], "{w:?}");
        assert_eq!(unheard(&c.speech, &[]).len(), 3);
    }

    #[test]
    fn words_always_last_something_and_never_overlap() {
        let c = one(&[(0, 2 * S), (5 * S, 7 * S)]);
        // Stuck, backwards, missing and absurd times.
        for t in [
            [50, 50, 50, 50, 50, 50],
            [150, 120, 90, 60, 30, 0],
            [-1, -1, -1, -1, -1, -1],
            [0, 0, 0, i64::MAX, 0, 400],
            [200, 200, 200, 210, 420, 420],
        ] {
            let toks: Vec<_> = t.iter().map(|t| tok(" a", *t)).collect();
            let w = heard(&toks, &c, "pt");
            assert_eq!(w.len(), 6);
            for p in w.windows(2) {
                assert!(p[0].end <= p[1].start, "{t:?} {w:?}");
            }
            for x in &w {
                assert!(
                    x.start >= 0 && x.end - x.start >= 15_000 && x.end <= 7_100_000,
                    "{t:?} {w:?}"
                );
            }
        }
    }
}
