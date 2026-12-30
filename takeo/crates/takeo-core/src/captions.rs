//! From words to caption cues, and to SRT/VTT.
//!
//! Cues are derived, never stored: words of the transcript that survived the cuts, on the timeline's clock, are
//! grouped by dynamic programming. The best breaks of a whole stretch of speech are chosen together, which is
//! what avoids a lonely word left over at the end.

use crate::autoedit::ends_sentence;
use crate::model::{CaptionTemplate, Project, Take, TextCue, Word};
use crate::runs::{runs, Run};
use crate::time::{to_secs, TimeRange, Us, MS, SEC};
use crate::timeline::TimelineMap;

/// One caption on screen, in timeline time.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub start: Us,
    pub end: Us,
    pub words: Vec<CueWord>,
    /// Index in `words` where each line starts; the first is always 0.
    pub lines: Vec<usize>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct CueWord {
    pub text: String,
    pub start: Us,
    pub end: Us,
}
impl Cue {
    /// Lines joined with `\n`.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for (i, w) in self.words.iter().enumerate() {
            if i > 0 {
                if self.lines.contains(&i) {
                    s.push('\n');
                } else if needs_space(&self.words[i - 1].text, &w.text) {
                    s.push(' ');
                }
            }
            s.push_str(&w.text);
        }
        s
    }
}

/// A silence this long on the timeline always closes a cue. A cut alone does not: nobody hears it.
const PAUSE: Us = 500 * MS;
/// How long a cue may stay after its last word, to be read.
const LINGER: Us = 600 * MS;
/// A smaller hole between two cues is closed, otherwise captions flicker.
const CHAIN: Us = 400 * MS;
/// Two frames at 30 fps between chained cues: the eye notices that the text changed.
const BLINK: Us = 66 * MS;

/// What fits and what can be read, by shape of the video.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// Per line.
    chars: usize,
    lines: usize,
    words: usize,
    /// Characters per second.
    cps: f64,
    min: Us,
    max: Us,
    blink: Us,
}
impl Limits {
    const WIDE: Self = Self {
        chars: 42,
        lines: 2,
        words: 16,
        cps: 17.0,
        min: SEC,
        max: 6 * SEC,
        blink: BLINK,
    };
    const SQUARE: Self = Self {
        chars: 32,
        words: 12,
        min: 900 * MS,
        max: 5 * SEC,
        ..Self::WIDE
    };
    /// Few big words; reading speed is not the limit there.
    const TALL: Self = Self {
        chars: 18,
        words: 5,
        cps: 25.0,
        min: 500 * MS,
        max: 2500 * MS,
        ..Self::WIDE
    };
    fn of(p: &Project) -> Self {
        let (w, h) = p.output_size(1080);
        let aspect = w as f32 / h as f32;
        let mut l = match aspect {
            a if a >= 1.2 => Self::WIDE,
            a if a >= 0.7 => Self::SQUARE,
            _ => Self::TALL,
        };
        let c = &p.captions;
        // Big type fits fewer letters: 85% of the width, and a letter is on average 0.55 of the font size wide.
        let width = aspect.max(1.0) * 0.85;
        let letter = c.size.clamp(0.01, 0.5) * if c.uppercase { 0.68 } else { 0.55 };
        if letter.is_finite() {
            l.chars = l.chars.min((width / letter) as usize).max(6);
        }
        l.lines = usize::from(c.max_lines.clamp(1, 4));
        l.words = l.words * l.lines / 2;
        if c.template == CaptionTemplate::Pop {
            l = Self {
                words: 3,
                lines: l.lines.min(2),
                cps: 40.0,
                min: 250 * MS,
                max: 1500 * MS,
                // Each group pops over the previous one: a blank between them would be a flash.
                blink: 0,
                ..l
            };
        }
        l
    }
}

// --------------------------------------------------------------------------------------------- words

/// A word on its way to a cue.
#[derive(Clone)]
struct Token {
    text: String,
    start: Us,
    end: Us,
    /// Width in letters.
    len: usize,
    after: Break,
}
/// How good it is to break after a word: 0 is ideal.
type Break = f64;
const SENTENCE: Break = 0.0;
const CLAUSE: Break = 4.0;
const SEGMENT: Break = 6.0;
const ANYWHERE: Break = 14.0;
const NEVER: Break = 40.0;

impl Token {
    fn new(text: String, start: Us, end: Us, ends_segment: bool) -> Self {
        let after = break_after(&text);
        Self {
            len: text.chars().map(|c| if is_cjk(c) { 2 } else { 1 }).sum(),
            after: if ends_segment { after.min(SEGMENT) } else { after },
            text,
            start,
            end,
        }
    }
}

/// Words that belong to the next one and must not end a line.
fn clings(w: &str) -> bool {
    const T: &[&str] = &[
        // en
        "a", "an", "the", "of", "to", "in", "on", "for", "from", "at", "by", "as", "how", "and", "or", "but",
        "with", "is", "are", "my", "your", "this", "that", "i", "we", "you", //
        // pt
        "o", "os", "as", "à", "às", "ao", "aos", "um", "uma", "de", "do", "da", "dos", "das", "em", "no",
        "na", "nos", "nas", "para", "pra", "por", "pelo", "pela", "com", "sem", "e", "é", "ou", "que", "se",
        "meu", "minha", "seu", "sua", "não", //
        // es, fr, de, it
        "el", "la", "los", "las", "un", "una", "del", "al", "en", "y", "le", "les", "des", "du", "et", "der",
        "die", "das", "und", "il", "lo", "gli", "di", "che",
    ];
    T.contains(&w)
}
fn break_after(w: &str) -> Break {
    let t = w.trim_end_matches(['"', '\'', ')', '”', '’', '»']);
    if ends_sentence(t) {
        SENTENCE
    } else if t.ends_with([',', ';', ':', '—', '、', '，']) {
        CLAUSE
    } else if clings(&t.to_lowercase()) {
        NEVER
    } else {
        ANYWHERE
    }
}

/// "Oi! Eu vou, eu vou mostrar" without its first attempt: what is left starts the sentence.
fn capital(w: String) -> String {
    let mut c = w.chars();
    match c.next() {
        // Not "iPhone".
        Some(first) if first.is_lowercase() && !c.as_str().chars().any(char::is_uppercase) => {
            first.to_uppercase().chain(c).collect()
        }
        _ => w,
    }
}

/// Without line breaks, control characters or the marks that reverse the direction of the text around them.
fn tidy(s: &str) -> String {
    if s.bytes().all(|b| b.is_ascii_graphic()) {
        return s.to_string();
    }
    let clean: String = s
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
        })
        .collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FF60}')
}
/// Chinese and Japanese are written without spaces (Korean has its own).
fn is_unspaced(c: char) -> bool {
    is_cjk(c) && !('\u{AC00}'..='\u{D7AF}').contains(&c)
}
fn needs_space(a: &str, b: &str) -> bool {
    !(a.chars().next_back().is_some_and(is_unspaced) && b.chars().next().is_some_and(is_unspaced))
}
/// Words of a text; one without spaces is broken at punctuation and every few characters, so that it can wrap.
fn split_words(text: &str) -> Vec<String> {
    let mut v = vec![];
    for w in tidy(text).split(' ').filter(|w| !w.is_empty()) {
        if !w.chars().any(is_unspaced) {
            v.push(w.to_string());
            continue;
        }
        let (mut part, mut n) = (String::new(), 0);
        for c in w.chars() {
            let closing = matches!(c, '。' | '、' | '，' | '！' | '？' | '」' | '）' | '：' | '；');
            if n >= 6 && !closing {
                v.push(std::mem::take(&mut part));
                n = 0;
            }
            part.push(c);
            n += 1;
            if closing {
                n = 6;
            }
        }
        v.push(part);
    }
    v
}

/// Spreads the words of a text over a range in proportion to their length.
fn spread(text: &str, at: TimeRange) -> Vec<Token> {
    let words = split_words(text);
    let size = |w: &str| w.chars().count() as i128 + 1;
    let total: i128 = words.iter().map(|w| size(w)).sum::<i128>().max(1);
    let mut done = 0;
    words
        .into_iter()
        .map(|w| {
            let start = at.start + (at.len() as i128 * done / total) as Us;
            done += size(&w);
            let end = at.start + (at.len() as i128 * done / total) as Us;
            Token::new(w, start, end, false)
        })
        .collect()
}

/// A longer time than any recording, small enough to be added to.
const FAR: Us = 1000 * 3600 * SEC;
fn sane(start: Us, end: Us) -> TimeRange {
    let start = start.clamp(0, FAR);
    TimeRange::new(start, end.clamp(start + 1, FAR + 1))
}

fn spoken(words: &[Word]) -> Vec<Token> {
    let mut v: Vec<Token> = words
        .iter()
        .filter_map(|w| {
            let text = tidy(&w.text);
            let r = sane(w.start, w.end);
            (!text.is_empty()).then(|| Token::new(text, r.start, r.end, w.ends_segment))
        })
        .collect();
    v.sort_by_key(|w| w.start);
    v
}

fn same_language(a: &str, b: &str) -> bool {
    let primary = |s: &str| s.split(['-', '_']).next().unwrap_or("").to_lowercase();
    primary(a) == primary(b)
}

enum Source<'a> {
    Words(Vec<Token>),
    Texts(Vec<(TimeRange, &'a str)>),
}
/// What to show for a take: a translation when one was asked for and exists, otherwise what was said. Showing
/// the original is better than showing nothing.
fn source<'a>(t: &'a Take, lang: Option<&str>) -> Source<'a> {
    let translation = lang.and_then(|l| {
        let exact = t.translations.iter().find(|t| t.lang.eq_ignore_ascii_case(l));
        let said = t.transcript.as_ref().is_some_and(|t| same_language(&t.lang, l));
        exact.or_else(|| t.translations.iter().find(|t| !said && same_language(&t.lang, l)))
    });
    match translation {
        Some(tr) => {
            let mut v: Vec<_> = tr
                .cues
                .iter()
                .map(|c| (sane(c.start, c.end), c.text.as_str()))
                .collect();
            v.sort_by_key(|c| c.0.start);
            Source::Texts(v)
        }
        None => Source::Words(t.transcript.as_ref().map_or(vec![], |t| spoken(&t.words))),
    }
}

/// Stretches of words with no long pause inside, on the timeline.
fn stretches(p: &Project, run: &Run, source: &Source) -> Vec<Vec<Token>> {
    let audible = p.audio.mute_above_speed;
    let middle = |r: &TimeRange| run.src.contains(r.start + r.len() / 2);
    let mut v: Vec<Vec<Token>> = vec![];
    match source {
        Source::Words(words) => {
            // Whether the next word starts a sentence, and whether one with a capital was left out before it.
            let (mut fresh, mut skipped) = (true, false);
            for w in words {
                let r = TimeRange::new(w.start, w.end);
                if !middle(&r) {
                    continue;
                }
                let Some(at) = run.place(r) else {
                    skipped |= w.text.starts_with(char::is_uppercase);
                    continue;
                };
                // Mostly cut, or so fast that it is silent: a caption for it would show what nobody hears.
                if at.kept * 2 < r.len() || at.max_speed > audible {
                    skipped |= w.text.starts_with(char::is_uppercase);
                    continue;
                }
                let mut w = w.clone();
                if fresh && skipped {
                    w.text = capital(w.text);
                }
                (fresh, skipped) = (w.after == SENTENCE, false);
                (w.start, w.end) = (at.out.start, at.out.end);
                match v.last_mut() {
                    Some(l) if l.last().is_some_and(|l| w.start - l.end < PAUSE) => l.push(w),
                    _ => v.push(vec![w]),
                }
            }
        }
        Source::Texts(texts) => {
            for (r, text) in texts {
                if !middle(r) {
                    continue;
                }
                let Some(at) = run.place(*r) else { continue };
                // The pauses inside a sentence are cut too, so less has to survive than for a word.
                if at.kept * 3 < r.len() || at.max_speed > audible {
                    continue;
                }
                let words = spread(text, at.out);
                if !words.is_empty() {
                    v.push(words);
                }
            }
        }
    }
    v
}

// ---------------------------------------------------------------------------------------------- cues

/// Cues for the whole video in the language of `project.captions.lang`. `captions.enabled` is not looked at:
/// it says whether they are drawn, and the subtitle files may be wanted anyway.
pub fn cues(project: &Project, map: &TimelineMap) -> Vec<Cue> {
    let limits = Limits::of(project);
    let lang = project
        .captions
        .lang
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty());
    let sources: std::collections::HashMap<&str, Source> = project
        .takes
        .iter()
        .map(|t| (t.id.as_str(), source(t, lang)))
        .collect();
    let mut out = vec![];
    for run in runs(project, map) {
        let Some(s) = sources.get(run.take) else { continue };
        let mut cues = vec![];
        for words in stretches(project, &run, s) {
            group(words, &limits, &mut cues);
        }
        time(&mut cues, run.out.end, &limits);
        out.append(&mut cues);
    }
    out
}

/// The transcript of a take as cues in TAKE time: what is sent to be translated. The answer keeps the times, so
/// it survives any later edit.
pub fn transcript_cues(take: &Take) -> Vec<TextCue> {
    let Some(t) = &take.transcript else { return vec![] };
    let mut cues = vec![];
    let mut run: Vec<Token> = vec![];
    for w in spoken(&t.words) {
        if run.last().is_some_and(|l| w.start - l.end >= PAUSE) {
            group(std::mem::take(&mut run), &Limits::WIDE, &mut cues);
        }
        run.push(w);
    }
    group(run, &Limits::WIDE, &mut cues);
    for i in 1..cues.len() {
        cues[i - 1].end = cues[i - 1].end.min(cues[i].start);
    }
    cues.retain(|c| c.end > c.start);
    cues.iter()
        .map(|c| TextCue {
            start: c.start,
            end: c.end,
            text: c.text().replace('\n', " "),
        })
        .collect()
}

/// How long each cue stays: enough to be read, never into the next one nor out of its recording.
fn time(cues: &mut Vec<Cue>, limit: Us, l: &Limits) {
    for i in 0..cues.len() {
        let next = cues.get(i + 1).map(|n| n.start);
        let c = &mut cues[i];
        let letters: usize = c.words.iter().map(|w| w.text.chars().count() + 1).sum();
        let read = l.min.max((letters as f64 / l.cps * SEC as f64) as Us);
        let end = c.end.max((c.start + read).min(c.end + LINGER.max(l.min)));
        c.end = match next {
            // Zero-length words and the like: the blank gives way before the cue does.
            Some(n) if n - end < CHAIN => (n - l.blink).max(c.start + 1).min(n),
            _ => end,
        }
        .min(limit);
        for w in &mut c.words {
            w.end = w.end.min(c.end);
            w.start = w.start.min(w.end);
        }
    }
    cues.retain(|c| c.end > c.start);
}

/// Splits a stretch into cues, choosing all the breaks together.
fn group(words: Vec<Token>, l: &Limits, out: &mut Vec<Cue>) {
    let n = words.len();
    if n == 0 {
        return;
    }
    let mut best = vec![(f64::INFINITY, 0usize, vec![]); n + 1];
    best[0].0 = 0.0;
    for j in 1..=n {
        for i in (j.saturating_sub(l.words.max(1))..j).rev() {
            let w = &words[i..j];
            let last = j - i == 1;
            if !last && w[w.len() - 1].end - w[0].start > l.max {
                break;
            }
            let until = words.get(j).map_or(w[w.len() - 1].end + LINGER, |x| x.start);
            let shown = to_secs(until - w[0].start).max(0.05);
            let mut c = 10.0 + (width(w) as f64 / shown - l.cps).max(0.0) * 3.0;
            if let Some(next) = words.get(j) {
                c += w[w.len() - 1].after;
                // A breath is a good place to break even without punctuation.
                c -= (to_secs(next.start - w[w.len() - 1].end) * 30.0).clamp(0.0, 10.0);
            }
            c += 25.0 * (to_secs(l.min) - shown).max(0.0);
            if last && n > 1 {
                c += 12.0;
            }
            // The end of a sentence buried inside a cue.
            c += 12.0 * w[..w.len() - 1].iter().filter(|x| x.after == SENTENCE).count() as f64;
            // Lines only add to the cost and are slow to choose. One that does not fit is found out by a longer one.
            if best[i].0 + c >= best[j].0 {
                continue;
            }
            let Some((lines_cost, lines)) = wrap(w, l) else {
                break;
            };
            c += lines_cost;
            if best[i].0 + c < best[j].0 {
                best[j] = (best[i].0 + c, i, lines);
            }
        }
    }
    let mut cuts = vec![];
    let mut j = n;
    while j > 0 {
        let (_, i, lines) = std::mem::take(&mut best[j]);
        cuts.push((i, lines));
        j = i;
    }
    let mut words = words.into_iter().map(|w| CueWord {
        text: w.text,
        start: w.start,
        end: w.end,
    });
    cuts.reverse();
    let ends: Vec<usize> = cuts.iter().skip(1).map(|c| c.0).chain([n]).collect();
    for ((i, lines), end) in cuts.into_iter().zip(ends) {
        let words: Vec<CueWord> = words.by_ref().take(end - i).collect();
        let (Some(first), Some(last)) = (words.first(), words.iter().map(|w| w.end).max()) else {
            continue;
        };
        out.push(Cue {
            start: first.start,
            end: last,
            words,
            lines,
        });
    }
}

fn width(w: &[Token]) -> usize {
    w.iter().map(|w| w.len + 1).sum::<usize>().saturating_sub(1)
}

/// The best split into the fewest lines that fit: balanced, the shorter one on top. `None` when it needs more
/// lines than allowed. A single word always fits: there is nowhere to break it.
fn wrap(w: &[Token], l: &Limits) -> Option<(f64, Vec<usize>)> {
    let n = w.len();
    let total = width(w);
    if total <= l.chars || n == 1 {
        return Some((0.0, vec![0]));
    }
    if l.lines < 2 || total > (l.chars + 1) * l.lines + w.iter().map(|w| w.len).max().unwrap_or(0) {
        return None;
    }
    let mut upto = Vec::with_capacity(n + 1);
    upto.push(0);
    for x in w {
        upto.push(upto[upto.len() - 1] + x.len + 1);
    }
    let line = |a: usize, b: usize| upto[b] - upto[a] - 1;
    let fits = |a: usize, b: usize| b - a == 1 || line(a, b) <= l.chars;
    for count in 2..=l.lines.min(n) {
        let ideal = total as f64 / count as f64;
        // cost[b]: words[..b] in `k` lines, and where the last of them starts
        let mut cost: Vec<f64> = (0..=n)
            .map(|b| if b == 0 { 0.0 } else { f64::INFINITY })
            .collect();
        let mut from = vec![];
        for k in 1..=count {
            let mut now = vec![(f64::INFINITY, 0); n + 1];
            // The first line starts at the first word, and the last one ends at the last.
            for b in if k == count { n..=n } else { k..=n } {
                for a in (k - 1..if k == 1 { 1 } else { b }).rev() {
                    if !fits(a, b) {
                        break;
                    }
                    let size = line(a, b) as f64;
                    let heavy = if k == 1 && size > ideal { 1.2 } else { 1.0 };
                    let mut c = cost[a] + (size - ideal).abs() * heavy * 0.6 / (count - 1) as f64;
                    if b < n {
                        c += w[b - 1].after * 0.5 + 3.0;
                    }
                    if c < now[b].0 {
                        now[b] = (c, a);
                    }
                }
            }
            cost = now.iter().map(|c| c.0).collect();
            from.push(now);
        }
        if cost[n].is_finite() {
            let (mut b, mut starts) = (n, vec![]);
            for k in (0..count).rev() {
                b = from[k][b].1;
                starts.push(b);
            }
            starts.reverse();
            return Some((cost[n], starts));
        }
    }
    None
}

// --------------------------------------------------------------------------------------------- files

pub fn to_srt(cues: &[Cue]) -> String {
    // Players have no escape for SRT; the arrow is the only thing that would break the file.
    let blocks = cues
        .iter()
        .filter_map(|c| lines(c, |l| l.replace("-->", "→")).map(|t| (c, t)));
    blocks
        .enumerate()
        .map(|(i, (c, text))| {
            format!(
                "{}\n{} --> {}\n{text}\n\n",
                i + 1,
                stamp(c.start, ','),
                stamp(c.end, ',')
            )
        })
        .collect()
}
pub fn to_vtt(cues: &[Cue]) -> String {
    let escape = |l: &str| l.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut s = String::from("WEBVTT\n\n");
    for c in cues {
        if let Some(text) = lines(c, escape) {
            s += &format!("{} --> {}\n{text}\n\n", stamp(c.start, '.'), stamp(c.end, '.'));
        }
    }
    s
}
/// A blank line would end the cue early in both formats.
fn lines(c: &Cue, escape: impl Fn(&str) -> String) -> Option<String> {
    let v: Vec<String> = c
        .text()
        .lines()
        .map(tidy)
        .filter(|l| !l.is_empty())
        .map(|l| escape(&l))
        .collect();
    (!v.is_empty()).then(|| v.join("\n"))
}
fn stamp(t: Us, decimal: char) -> String {
    let ms = (t.max(0) / MS) + i64::from(t.max(0) % MS >= 500);
    format!(
        "{:02}:{:02}:{:02}{decimal}{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

#[cfg(test)]
mod tests;
