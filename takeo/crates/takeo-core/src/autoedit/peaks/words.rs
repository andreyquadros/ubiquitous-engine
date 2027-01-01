//! The words that are heard in the finished video, how they are said, and which of them can be shown.

use super::breath;
use super::lexicon::{takes, Lang};
use crate::autoedit::speech::{key_of, overlapping, Spoken, TakePlan};
use crate::autoedit::LevelTrack;
use crate::runs::Run;
use crate::time::{to_secs, TimeRange, Us, MS};
use std::ops::Range;

/// A word that is heard in the finished video.
#[derive(Debug, Clone)]
pub struct Tok {
    /// In the recording, and in the video.
    pub at: TimeRange,
    pub out: TimeRange,
    /// As it was written, without the punctuation around it.
    pub text: String,
    pub key: String,
    pub stop: Stop,
    /// What comes next is what it is: "Senha:".
    pub colon: bool,
    /// How sure the recogniser is of it, 0..1.
    pub sure: f32,
    /// Against what is usual around it, in deviations.
    loud: f32,
    /// Silence before it, as it was recorded.
    pause: Us,
    /// How many times who speaks was silent before it: a sentence may be said in more than one part.
    pub part: u32,
    /// It ends a sentence only because who speaks was silent there: nobody wrote a full stop.
    pub silent: bool,
    /// And who wrote the words down writes full stops: the sentence may go on.
    pub half: bool,
    /// Nor is there a comma but for that silence.
    breathed: bool,
}
impl Tok {
    /// Without knowing when it was said.
    pub fn written(word: &str) -> Self {
        let kept = |c: char| c.is_alphanumeric() || "%$€£+-−°ºª&#".contains(c);
        let raw = word.trim_end_matches(['"', '\'', ')', '”', '’', '»']);
        let mut text = word.trim_matches(|c| !kept(c)).to_string();
        // ".25" is not 25.
        let before = word.split(kept).next().unwrap_or("");
        if text.starts_with(|c: char| c.is_ascii_digit()) && before.ends_with('.') && !before.ends_with("..")
        {
            text.insert_str(0, "0.");
        }
        Self {
            at: TimeRange::new(0, 0),
            out: TimeRange::new(0, 0),
            key: key_of(&text),
            text,
            stop: match raw.chars().last() {
                Some('?' | '？') => Stop::Question,
                Some('.' | '!' | '…' | '。' | '！') => Stop::End,
                Some(',' | ';' | ':' | '—' | '–') => Stop::Comma,
                _ => Stop::None,
            },
            colon: raw.ends_with(':'),
            sure: 1.0,
            loud: 0.0,
            pause: 0,
            part: 0,
            silent: false,
            breathed: false,
            half: false,
        }
    }
    pub fn is_number(&self) -> bool {
        self.text.contains(|c: char| c.is_ascii_digit())
    }
}
/// How often a text has one of the words with which a meaning turns around: "nunca", "sem", "é mito".
pub fn turns(text: &str, lang: &Lang) -> usize {
    let all = text.split_whitespace().map(key_of);
    all.filter(|k| lang.is(k, lang.turns)).count()
}
/// What comes after a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    None,
    Comma,
    End,
    Question,
}
impl Stop {
    pub fn is_some(self) -> bool {
        self != Self::None
    }
    pub fn is_none(self) -> bool {
        self == Self::None
    }
    pub fn ends(self) -> bool {
        matches!(self, Self::End | Self::Question)
    }
}

pub fn words_of(r: &Run, spoken: &[Spoken], levels: Option<(&LevelTrack, Us)>, lang: &Lang) -> Vec<Tok> {
    /// Faster than this nobody understands it.
    const FASTEST: f64 = 1.6;
    const SILENCE: Us = 700 * MS;
    /// To breathe takes less. After more than this something else begins.
    const BREATH: Us = 1200 * MS;
    /// Not every recogniser writes full stops, and one that does may forget them for a while: when the next
    /// one is further than this it says nothing of a silence.
    const WORDS: usize = 40;
    /// Eight parts, each in a few words: "são oito passos: …"
    const AHEAD: usize = 64;
    /// Nobody ends a sentence there: "nunca… misture estas três coisas".
    const WAITS: &str = "não|nunca|jamais|nem|sem|not|never|dont|doesnt|didnt|cant|couldnt|wont|wouldnt|\
                         shouldnt|without|no|jamás|ni|sin";
    let ends = |w: &Spoken| Tok::written(&w.text).stop.ends();
    let full: Vec<usize> = (0..spoken.len()).filter(|i| ends(&spoken[*i])).collect();
    // The full stop of the sentence of word `i`, when it does not come long after the one before.
    let written = |i: usize| {
        let n = full.partition_point(|e| *e < i);
        let from = n.checked_sub(1).map_or(0, |n| full[n] + 1);
        full.get(n).filter(|to| **to + 1 - from <= WORDS)
    };
    // What is said from word `i` on, up to a full stop that was written.
    let ahead = |i: usize| {
        let mut v: Vec<Tok> = vec![];
        for j in i..spoken.len().min(i + AHEAD) {
            let mut t = Tok::written(&spoken[j].text);
            let silence = spoken.get(j + 1).map(|w| w.at.start - spoken[j].at.end);
            let ends = t.stop.ends();
            if t.stop.is_none() && silence.is_none_or(|s| s >= SILENCE) {
                t.stop = Stop::End;
                t.silent = true;
            }
            v.push(t);
            if ends {
                break;
            }
        }
        v
    };
    let mut v: Vec<Tok> = vec![];
    let mut before: Option<Us> = None;
    // "O segredo é treinar com calma | e sem pressa. | Depois…": the full stop may be in what was cut.
    let mut ended = false;
    let mut part = 0;
    for (i, w) in spoken.iter().enumerate() {
        let pause = before.map_or(0, |b| (w.at.start - b).max(0));
        before = Some(w.at.end);
        let place = r.place(w.at).filter(|_| r.src.overlaps(&w.at));
        let Some(p) = place.filter(|p| p.kept * 2 >= w.at.len() && p.max_speed <= FASTEST) else {
            ended |= ends(w);
            continue;
        };
        let stopped = std::mem::take(&mut ended);
        if stopped || pause >= SILENCE {
            part += 1;
            // "I don't know what that is in, like, real life terms": who heard a comma there heard it go on.
            // A number may begin either.
            let me = || lang.code == "en" && lang.is(&Tok::written(&w.text).key, "i|im|ill|ive|id");
            let low = !w.text.starts_with(char::is_uppercase) || me();
            // But not "eu disse que não | não fui eu".
            let key = Tok::written(&w.text).key;
            let not = |t: &Tok| lang.is(&t.key, WAITS) && t.key != key;
            let open = |t: &Tok| not(t) || t.stop == Stop::Comma && lang.is(&t.key, OPEN);
            let soon = !stopped && pause < if low { 2 * BREATH } else { BREATH };
            let again = || breath::begins_again(&v, &ahead(i), lang).is_some();
            let waits =
                low && v.last().is_some_and(open) || soon && (breath::waits(&v, lang) || low && again());
            // Who writes full stops, and wrote none there.
            let full = written(i).filter(|_| low && !stopped);
            // "Dobrou o preço, | acredita?": only the second part asks.
            let asks = full.is_some_and(|i| spoken[*i].text.contains(['?', '？']));
            let long = pause >= BREATH;
            let goes_on = || match v.last()?.stop {
                Stop::Comma if full.is_some() => (!asks).then_some(Stop::Comma),
                _ if low => {
                    let next = ahead(i);
                    let own = |s: &Stop| !asks || s.is_none() && !breath::asks_alone(&next, lang);
                    breath::goes_on(&v, &next, long, lang).filter(own)
                }
                _ => None,
            };
            let goes_on = (!stopped && pause < 2 * BREATH).then(goes_on).flatten();
            // "O negócio é o seguinte | a gente não vende curso", but not "what you need to know | is that…"
            let comes = !lang.is(&key, "é|is|es") && breath::announces(&v) || breath::counts_off(&v, lang);
            let comes = soon && comes;
            let goes_on = if comes { Some(Stop::Comma) } else { goes_on };
            if let Some(last) = v.last_mut().filter(|t| !t.stop.ends() && (comes || !waits)) {
                last.breathed = last.stop.is_none() && goes_on == Some(Stop::Comma);
                last.stop = goes_on.unwrap_or(Stop::End);
                last.silent = goes_on.is_none();
                last.half = last.silent && full.is_some();
            }
        }
        // Its first letters may be in a cut: it is said when the rest is heard.
        let start = match r.to_timeline(w.at.start) {
            Some(_) => w.at.start,
            None => r.to_source(p.out.start),
        };
        v.push(Tok {
            at: TimeRange::new(start, w.at.end.max(start)),
            out: p.out,
            sure: w.sure,
            loud: levels
                .and_then(|(l, offset)| loudness(l, offset, w.at))
                .unwrap_or(f32::NAN),
            pause,
            part,
            ..Tok::written(&w.text)
        });
    }
    end_the_endless(&mut v);
    against_the_usual(&mut v);
    leave_out_what_was_begun(&mut v, lang);
    leave_out_hesitations(&mut v, lang);
    join_guesses(&mut v, lang);
    v
}
/// Whoever writes no full stops, and speaks without a silence, would make one sentence of an hour: what has
/// none for so long is cut where it can be, and is only a half of something.
fn end_the_endless(v: &mut [Tok]) {
    const MOST: usize = 150;
    let mut from = 0;
    for i in 0..v.len() {
        if !v[i].stop.ends() {
            if i + 1 - from < MOST {
                continue;
            }
            let comma = (from + MOST / 2..=i).rev().find(|j| v[*j].stop.is_some());
            let t = &mut v[comma.unwrap_or(i)];
            (t.stop, t.silent, t.half) = (Stop::End, true, true);
        }
        from = (from..=i).rev().find(|j| v[*j].stop.ends()).unwrap_or(i) + 1;
    }
}
/// "And it's | it's 2 inches too short", "the other one was | it was 38,500": who begins again after a
/// silence is read once.
fn leave_out_what_was_begun(v: &mut Vec<Tok>, lang: &Lang) {
    let mut i = 1;
    while i < v.len() {
        let silence = v[i].part != v[i - 1].part && v[i - 1].stop.is_none();
        match breath::begins_again(&v[..i], &v[i..], lang).filter(|_| silence) {
            Some(breath::Again::Same(n)) => {
                v.drain(i - n..i);
                i -= n;
            }
            // The silence is before what comes now.
            Some(breath::Again::It(n)) => {
                v[i + n].pause = v[i].pause;
                v.drain(i..i + n);
            }
            None => (),
        }
        i += 1;
    }
}
/// "You need to, you know, back up your files", "fui no, no banco": what is said while the next word comes is
/// not read, and leaves no comma behind.
pub fn leave_out_hesitations(v: &mut Vec<Tok>, lang: &Lang) {
    const WHILE: &str = "tipo assim? / assim / sabe / sei lá / digamos assim? / vamos dizer assim? / like / \
                         you know / i mean / lets say / well / este / o sea";
    const SOME: &str = "uns|umas|unos|unas|some|about";
    /// Without the ones that can well be said twice: "ele para, para pensar", "it goes in, in the end".
    const AGAIN: &str =
        "a|o|os|as|um|uma|de|da|do|das|dos|em|na|nos|nas|pra|pro|com|the|an|of|to|for|with|el|la|\
                         los|las|un|una|del|al|en|con";
    /// "Fui a, este, al banco"
    const JOINED: [(&str, &str); 3] = [
        ("a", "al|ao|à|aos|às"),
        ("de", "del|do|da|dos|das"),
        ("em", "no|na|nos|nas"),
    ];
    /// "A primeira é, é aprovar a segunda fase", but "what it is, is a problem"
    const IS: &str = "é|são|is|es|son";
    /// "Uma, uma só"
    const INSISTS: &str = "só|solo|sola|sólo|única|único|only|single";
    let mut i = 0;
    while i + 2 < v.len() {
        i += 1;
        // After an article or a preposition nobody stops: "fui no, …".
        let open = lang.is(&v[i].key, OPEN) || lang.is(&v[i].key, SOME);
        if v[i - 1].stop.is_some() || !open || v[i].colon {
            continue;
        }
        let comma = v[i].stop == Stop::Comma;
        let gap = |of: fn(&Tok) -> TimeRange| of(&v[i + 1]).start - of(&v[i]).end;
        // Something was cut out: "fui no, hum, no banco".
        let mut waits = (comma || v[i].stop.is_none()) && gap(|t| t.out) + 50 * MS < gap(|t| t.at);
        let end = (i + 1..v.len())
            .find(|j| v[*j].stop.is_some())
            .unwrap_or(v.len() - 1);
        let short = v[end].stop == Stop::Comma && end + 1 < v.len();
        let mut passed = false;
        if comma && short {
            let said: Vec<&str> = v[i + 1..=end].iter().map(|t| t.key.as_str()).collect();
            if takes(WHILE, &said) == Some(said.len()) || said.iter().all(|k| lang.is(k, lang.fillers)) {
                v.drain(i + 1..=end);
                (waits, passed) = (true, true);
            }
        }
        // "You have to, to be honest, wait"
        let aside = short && end <= i + 4;
        let (a, b) = (v[i].key.as_str(), v[i + 1].key.as_str());
        let insists = v.get(i + 2).is_some_and(|t| lang.is(&t.key, INSISTS));
        let is = lang.is(a, IS) && !lang.is(&v[i - 1].key, "que|it|that|what|he|she");
        let again = a == b && !insists && (waits || comma && (is || !aside)) && (is || lang.is(a, AGAIN));
        if again || waits && JOINED.iter().any(|(x, y)| a == *x && lang.is(b, y)) {
            v.remove(i);
        } else if waits && (passed || !(comma && is && aside)) {
            // But not in "o mais importante é, | vou até repetir, não desligar".
            v[i].stop = Stop::None;
        }
    }
}
/// "4, 5 horas" and "R$ 1.200, R$ 1.500" are one number that nobody counted, not two parts of something: the
/// comma stays with the first one, as it is read, and nothing stops there.
pub fn join_guesses(v: &mut [Tok], lang: &Lang) {
    let value = |t: &Tok| match lang.is(&t.key, lang.one) {
        true => Some(1.0),
        false => (t.key.parse().ok()).or_else(|| Some(lang.in_words(&[t])?.0)),
    };
    for i in 1..v.len() {
        let (a, b) = (&v[i - 1], &v[i]);
        let near = value(a)
            .zip(value(b))
            .is_some_and(|(a, b)| a >= 1.0 && a < b && b <= a * 2.0);
        // "1, 2, 3 e já", "lição 3, 5 exercícios", "de 4, 5 e 6 anos"
        let listed = i > 1 && {
            let before = &v[i - 2];
            before.stop.is_some() && value(before).is_some() || lang.is(&before.key, lang.numbered)
        };
        let goes_on = |t: &Tok| {
            let joins = [lang.and, lang.or].iter().any(|l| lang.is(&t.key, l));
            b.stop.is_none() && !joins && value(t).is_none()
        };
        let unit = b.text.ends_with('%') || v.get(i + 1).is_some_and(goes_on);
        if near && unit && !listed && a.stop == Stop::Comma && !a.colon {
            v[i - 1].stop = Stop::None;
            v[i - 1].text.push(',');
        }
    }
    // With what they are of beside both: "R$ 1.200, R$ 1.500", "10 dias, 15 dias".
    for i in 0..v.len().saturating_sub(3) {
        let Some([a, b, c, d]) = v.get(i..i + 4) else {
            break;
        };
        let sign = |t: &Tok| matches!(t.text.as_str(), "R$" | "$" | "US$" | "€" | "£");
        let pair = match (sign(a) && sign(c), b.key == d.key) {
            (true, _) => value(b).zip(value(d)),
            (_, true) if !b.is_number() => value(a).zip(value(c)),
            _ => None,
        };
        let near = pair.is_some_and(|(x, y)| x >= 1.0 && x < y && y <= x * 2.0);
        let more = v.get(i + 4).is_some_and(|t| value(t).is_some() || sign(t));
        let before = i > 0
            && v[i - 1].stop == Stop::Comma
            && (value(&v[i - 1]).is_some() || i > 1 && v[i - 1].key == b.key);
        if near && !more && !before && b.stop == Stop::Comma && a.stop.is_none() && !b.colon {
            v[i + 1].stop = Stop::None;
            v[i + 1].text.push(',');
        }
    }
}
/// Whether the number `q` is the lower one of two that were guessed.
pub fn guessed_low(w: &[&Tok], q: &Range<usize>) -> bool {
    w[q.end - 1].text.ends_with(',')
}
/// Whether the number at word `i` is the higher one of two that were guessed: "20, 25 reais".
pub fn guessed(w: &[&Tok], i: usize) -> bool {
    i > 0 && w[i - 1].text.ends_with(',')
}
/// Of the louder half of a word: the rest is its silences.
fn loudness(l: &LevelTrack, offset: Us, at: TimeRange) -> Option<f32> {
    if l.hop < MS {
        return None;
    }
    let i = |t: Us| ((t - offset).max(0) / l.hop) as usize;
    let mut db: Vec<f32> = l.db.get(i(at.start)..i(at.end).min(l.db.len()))?.to_vec();
    db.retain(|d| d.is_finite());
    db.sort_unstable_by(f32::total_cmp);
    let loud = &db[db.len() / 2..];
    (!loud.is_empty()).then(|| loud.iter().sum::<f32>() / loud.len() as f32)
}
/// The voice gets tired and moves away from the microphone: each word is compared with the minute around it.
fn against_the_usual(v: &mut [Tok]) {
    const AROUND: usize = 80;
    const STEP: usize = 16;
    let db: Vec<f32> = v.iter().map(|t| t.loud).collect();
    for (n, part) in v.chunks_mut(STEP).enumerate() {
        let i = n * STEP;
        let near = &db[i.saturating_sub(AROUND)..(i + STEP + AROUND).min(db.len())];
        let mut near: Vec<f32> = near.iter().copied().filter(|d| d.is_finite()).collect();
        let usual = median(&mut near);
        let mut far: Vec<f32> = near.iter().map(|d| (d - usual).abs()).collect();
        let wide = (median(&mut far) * 1.48).max(1.5);
        for t in part {
            t.loud = if t.loud.is_finite() {
                ((t.loud - usual) / wide).clamp(-3.0, 3.0)
            } else {
                0.0
            };
        }
    }
}
fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f32::total_cmp).1
}

// ----------------------------------------------------------------------------------------- the sentences

/// What is said without a stop, and how it is said.
pub struct Sentence<'a> {
    /// Without the words that mean nothing.
    pub words: Vec<&'a Tok>,
    pub question: bool,
    /// The last word that was said had a question mark, whatever was left out: "qual é a senha, né?"
    pub asked: bool,
    /// Louder and slower than usual, after a silence: 0 is as always, 3 cannot be missed.
    pub force: f32,
    /// The same of each part that comes after a silence in the middle of it.
    pub forces: Vec<(u32, f32)>,
    /// How much of it is said while something is done on the screen, 0..1.
    pub busy: f32,
    /// It says little more than the one before.
    pub echo: bool,
    /// Somebody shows what is on the screen: "aqui em cima ele mostra as cinco etapas".
    pub looks: bool,
    /// Whether it may be the rest of the one before, and whether its own rest may be in the next one.
    pub halves: (bool, bool),
    /// What it begins with may be what the one before says is not so: "a gente nunca cobrou | 50 reais".
    pub denied: bool,
    /// Where something is said that makes the words around it worth less, and how much.
    pub doubts: Vec<(TimeRange, f32)>,
}
impl<'a> Sentence<'a> {
    pub fn keys(&self) -> Vec<&'a str> {
        keys(&self.words)
    }
    /// The words between the commas around word `i`.
    pub fn clause(&self, i: usize) -> Range<usize> {
        let stops = |i: &usize| self.words[*i].stop.is_some();
        let from = (0..i).rev().find(stops).map_or(0, |i| i + 1);
        let to = (i..self.words.len())
            .find(stops)
            .map_or(self.words.len(), |i| i + 1);
        from..to
    }
    /// What is said around word `i` without a silence.
    pub fn part(&self, i: usize) -> Range<usize> {
        let same = |j: &usize| self.words[*j].part == self.words[i].part;
        let from = (0..i).rev().take_while(same).last().unwrap_or(i);
        from..(i..self.words.len()).take_while(same).last().unwrap_or(i) + 1
    }
    /// Whether the clause `c` only says that this is all: "…, acabou, …".
    pub fn closes(&self, c: &Range<usize>) -> bool {
        const CLOSES: &str =
            "e? acabou / e? é? só? isso aí? / mais nada / e? já? tá|está? pronto|pronta|prontinho|feito / \
             e? tá no ar / and? thats literally? it|all / and? that is literally? it|all / \
             and? youre|were|its? all? done|set|live|ready / \
             and? youre good to go / y? ya está|estuvo|quedó / se acabó / y? eso es todo / nada más / y? \
             listo|ya";
        takes(CLOSES, &self.keys()[c.clone()]) == Some(c.len())
    }
    /// As if nothing but the words `r` had been said.
    pub fn only(&self, r: Range<usize>) -> Self {
        Self {
            force: self.force_of(&[], r.clone()),
            words: self.words[r].to_vec(),
            forces: self.forces.clone(),
            doubts: self.doubts.clone(),
            ..*self
        }
    }
    /// As if the words `r` had not been said.
    pub fn without(&self, r: Range<usize>) -> Self {
        let words = self.words[..r.start].iter().chain(&self.words[r.end..]);
        Self {
            words: words.copied().collect(),
            forces: self.forces.clone(),
            doubts: self.doubts.clone(),
            ..*self
        }
    }
    /// With how much force the words `at` are said, of which the ones said at `beats` matter most. A silence
    /// in the middle of a sentence is there for what comes after it: "no fim do ano isso deu | 13 mil reais".
    pub fn force_of(&self, beats: &[Us], at: Range<usize>) -> f32 {
        let part = |b: &Us| self.words.iter().find(|t| t.at.start == *b).map(|t| t.part);
        let one = beats.first().and_then(part);
        let one = one.filter(|p| beats.iter().all(|b| part(b) == Some(*p)));
        let said =
            |p: u32| one.map_or_else(|| self.words[at.clone()].iter().any(|t| t.part == p), |o| o == p);
        let own = self.forces.iter().filter(|f| said(f.0)).map(|f| f.1);
        own.fold(self.force, f32::max)
    }
    /// Whether one of the words with which a meaning turns around is said beside the words `at` and is not in
    /// `shown`: "nunca misture estas três coisas" is not "estas três coisas".
    pub fn turned(&self, at: &Range<usize>, shown: &str, lang: &Lang) -> bool {
        let all = self.begins(at.start, lang)..self.clause(at.end.max(at.start + 1) - 1).end;
        let denied = self.denied && all.start == 0;
        let said = self.words[all].iter().filter(|t| lang.is(&t.key, lang.turns));
        denied || said.count() > turns(shown, lang)
    }
    /// Where what word `i` belongs to begins. With a "nunca" that waits for it while something else is said:
    /// "nunca, em hipótese alguma, | misture estas três coisas". But "hoje não, | custa 30 reais" is of two
    /// things.
    pub fn begins(&self, i: usize, lang: &Lang) -> usize {
        const NEVER: &str = "nunca|jamais|never|jamás";
        const DOES: &str = "dont|doesnt|didnt|cant|couldnt|wont|wouldnt|shouldnt|mustnt|cannot";
        const NO: &str = "não|no|not";
        /// "Se você não quiser, | eu pago 50 reais", "if you don't, | it costs 50 dollars"
        const OTHER: &str = "it|its|he|she|they|that|this|the|a|my|your|theres";
        /// "Você não deve, em hipótese alguma, | pagar"
        const VERBS: &str =
            "deve|devem|devia|deveria|deveriam|pode|podem|podia|precisa|precisam|vai|vão|debe|deben|debes|\
             debería|deberían|puede|pueden|puedes|necesita|necesitas|va|van|vas|to|hay|que";
        /// What is said meanwhile is short.
        const ASIDE: usize = 6;
        let k = self.keys();
        let start = self.clause(i).start;
        let turns = |i: usize| [NEVER, DOES, NO].iter().any(|l| lang.is(k[i], l));
        // "Nunca, | nunca misture": that says it again.
        if turns(start) {
            return start;
        }
        // "O trânsito não pode ser previsto, | com 100% de certeza", but not "não é caro, | com 50 reais você
        // resolve".
        const HOW: &str = "com|with|con";
        const CERTAIN: &str = "certeza|segurança|precisão|exatidão|garantia|certainty|confidence|accuracy|\
                               precision|seguridad|precisión|exactitud|garantía";
        let here = self.clause(i);
        if start > 0 && lang.is(k[start], HOW) && lang.is(k[here.end - 1], CERTAIN) {
            let c = self.clause(start - 1);
            if c.clone().any(turns) {
                return c.start;
            }
        }
        let lead = without_leads(&self.words, start..k.len(), lang).start > start;
        let other = lead || lang.is(k[start], OTHER) || takes(lang.subjects, &k[start..]).is_some();
        let waits = |c: &Range<usize>, aside: bool| {
            let last = c.end - 1;
            let verb = aside && lang.is(k[last], VERBS) && (lang.code == "en" || k[start].ends_with('r'));
            let verb = verb && (c.start.max(last.saturating_sub(3))..last).any(turns);
            lang.is(k[last], NEVER) || !other && (lang.is(k[last], DOES) || verb)
        };
        let mut from = start;
        for aside in [false, true] {
            let Some(last) = from.checked_sub(1) else {
                break;
            };
            let c = self.clause(last);
            if waits(&c, aside) {
                return c.start;
            }
            if c.len() > ASIDE {
                break;
            }
            from = c.start;
        }
        start
    }
    /// Reasons not to believe that the words `at` make a point: all of them when they are among those words,
    /// and less and less from there.
    pub fn doubt(&self, at: &Range<usize>) -> f32 {
        let (first, last) = (self.clause(at.start), self.clause(at.end.max(at.start + 1) - 1));
        let time =
            |r: Range<usize>| TimeRange::new(self.words[r.start].at.start, self.words[r.end - 1].at.end);
        let here = time(first.start..last.end);
        let before = first
            .start
            .checked_sub(1)
            .map_or(first.start, |i| self.clause(i).start);
        let after = if last.end < self.words.len() {
            self.clause(last.end).end
        } else {
            last.end
        };
        let near = time(before..after);
        let worth = |(r, w): &(TimeRange, f32)| {
            let far = match (r.overlaps(&here), r.overlaps(&near)) {
                (true, _) => 1.0,
                (_, true) => 0.5,
                _ => 0.25,
            };
            w * far
        };
        self.doubts.iter().map(worth).sum()
    }
}
pub fn keys<'a>(words: &[&'a Tok]) -> Vec<&'a str> {
    words.iter().map(|t| t.key.as_str()).collect()
}

pub fn sentences<'a>(words: &'a [Tok], plan: &TakePlan, lang: &Lang) -> Vec<Sentence<'a>> {
    let all: Vec<&[Tok]> = words.split_inclusive(|t| t.stop.ends()).collect();
    let pace = |s: &[Tok]| {
        let letters: usize = s.iter().map(|t| t.key.chars().count() + 1).sum();
        letters as f32 / to_secs(s.iter().map(|t| t.at.len()).sum::<Us>().max(50 * MS)) as f32
    };
    let mut usual: Vec<f32> = all.iter().filter(|s| s.len() > 3).map(|s| pace(s)).collect();
    let usual = median(&mut usual).max(1.0);
    let done = &plan.activity.done;
    let mut v: Vec<Sentence> = vec![];
    let mut supposing = false;
    let mut before: &[Tok] = &[];
    for (i, s) in all.iter().copied().enumerate() {
        let words = without_noise(s, lang);
        let force = |s: &[Tok]| {
            let n = s.len() as f32;
            let mean = s.iter().map(|t| t.loud).sum::<f32>() / n;
            let here = words
                .iter()
                .filter(|t| (s[0].part..=s[s.len() - 1].part).contains(&t.part));
            let peak = here.map(|t| t.loud).fold(0.0, f32::max);
            // The mean of a few words is louder or quieter by chance.
            let sure = (n / 5.0).min(1.0).sqrt();
            let silence = to_secs(s[0].pause) as f32;
            let slow = 1.0 - pace(s) / usual;
            let force = 1.3 * mean * sure
                + 0.25 * peak
                + 0.7 * (silence - 0.5).clamp(0.0, 1.0)
                + 1.5 * (slow - 0.05).clamp(0.0, 0.3);
            force.clamp(0.0, 3.0)
        };
        let parts = s.chunk_by(|a, b| a.part == b.part).skip(1);
        let forces = parts.map(|p| (p[0].part, force(p))).collect();
        let at = TimeRange::new(s[0].at.start, s[s.len() - 1].at.end);
        let used = overlapping(done, at).iter().filter_map(|d| d.intersect(&at));
        let used: Us = used.map(|d| d.len()).sum();
        let k: Vec<&str> = s.iter().map(|t| t.key.as_str()).collect();
        let mut doubts = vec![];
        // "Ô Rodrigo, abaixa esse compressor"
        for (a, b) in s.iter().zip(s.iter().skip(1)) {
            let name = b.text.starts_with(char::is_uppercase) && b.stop.is_some() && !lang.is_weak(&b.key);
            if name && a.stop.is_none() && lang.is(&a.key, lang.hails) {
                doubts.push((TimeRange::new(a.at.start, b.at.end), 4.0));
            }
        }
        for (weight, said) in lang.doubts {
            for i in 0..k.len() {
                // "Next month" is not "the next month", which is part of what is told.
                if i > 0
                    && k[i - 1] == "the"
                    && lang.is(k[i], "next|last")
                    && k[i + 1..].first() != Some(&"video")
                {
                    continue;
                }
                if let Some(n) = takes(said, &k[i..]) {
                    doubts.push((TimeRange::new(s[i].at.start, s[i + n - 1].at.end), *weight));
                }
            }
        }
        // "O preço dobrou em um ano | acredita?": that is all of it.
        let asks = |s: &&[Tok]| s.last().is_some_and(|t| t.stop == Stop::Question);
        let half = |s: &[Tok]| s.last().is_some_and(|t| t.half);
        let halves = (half(before), half(s) && !all.get(i + 1).is_some_and(asks));
        let denied = halves.0 && breath::denies(before, s, lang);
        before = s;
        // "Vamos supor, né, que o produto custa 50 reais": nothing of it is so. After "imagina a seguinte
        // situação" comes the whole of it.
        let mut i = 0;
        for part in s.chunk_by(|a, b| a.part == b.part) {
            let k = &k[i..];
            let lead = (k.iter()).take_while(|w| lang.is(w, lang.leads) || lang.is(w, lang.fillers));
            let lead = lead.count();
            let supposed = takes(lang.supposes, k).or_else(|| takes(lang.supposes, &k[lead..]));
            if supposed.is_some() || supposing {
                doubts.push((TimeRange::new(part[0].at.start, at.end), 8.0));
            }
            supposing = supposed.is_some() && part.len() <= 5;
            i += part.len();
        }
        // "Assistir não é aprender, né?" asks nothing, and "isso se chama o quê, gente?" does.
        const CALLED: &str =
            "gente|pessoal|galera|moçada|turma|guys|folks|everyone|everybody|chicos|chicas|amigos";
        // "…, tá, gente?"
        let tag = |k: &str| lang.is(k, lang.apart) || lang.is(k, lang.fillers);
        let asks = |t: &&Tok| t.stop == Stop::Question;
        let asks = words.last().is_some_and(asks)
            || matches!(s, [.., said, t] if t.stop == Stop::Question && lang.is(&t.key, CALLED) && !tag(&said.key));
        let means = |t: &&&Tok| t.is_number() || t.key.chars().count() > 3 && !lang.is_weak(&t.key);
        let (mut told, mut again) = (0, 0);
        for t in words.iter().filter(means) {
            told += 1;
            again += usize::from(v.last().is_some_and(|b| b.words.iter().any(|w| w.key == t.key)));
        }
        v.push(Sentence {
            question: asks,
            asked: s.last().is_some_and(|t| t.stop == Stop::Question),
            force: force(s),
            forces,
            busy: used as f32 / at.len().max(1) as f32,
            echo: again * 2 >= told && again > 0,
            looks: (0..k.len()).any(|i| takes(lang.looks, &k[i..]).is_some()),
            halves,
            denied,
            doubts,
            words,
        });
    }
    v
}
/// "O dólar vale mais que o euro | não | é o contrário": these say that it is not so, unless what was said
/// already says no.
pub const NOT_SO: &str =
    "é|foi|era? o? contrário|inverso / its|it is? the opposite|reverse|contrary / its|it is? the other way \
     around|round / es|fue|era? al revés / es|fue|era? lo contrario / não faça|façam|faz isso|isto / dont do \
     that|this / no hagan|hagas eso|esto";
/// "3 xícaras de farinha | ou era 4", "10 minutos | vamos dizer 12"
pub const OR: &str =
    "ou será que? é|era|são|eram? / ou era|eram|foi|foram|são / vamos dizer|botar / digamos / tá|está mais \
     pra / or was|is|were it|that|they / lets say|call|make it? / its|it was? more like / more like / o era|\
     eran|fue|fueron / pongamos / en realidad? más bien / en realidad es|son|fue|fueron|eran? más bien";
/// What somebody takes back as soon as it is said, in the video: "…, só que não", "certo? Errado", "50 reais,
/// quer dizer, 60 reais". What goes from before a correction to after it says neither one nor the other.
pub fn taken_back(words: &[Tok], lang: &Lang) -> Vec<TimeRange> {
    const REALLY: &str = "na verdade|realidade é|são|foi|foram|eram? / en realidad es|son|fue|fueron|eran?";
    /// "Não, peraí, esse é o do ano", "no, wait"
    const WAIT: &str = "não|no peraí|pera|péra|espera|calma|espérate|esperen|wait|hold";
    /// What somebody says while they look for it: "10 gols | deixa eu ver aqui | não | foram 8".
    const LOOKS: &str =
        "deixa|deixe|deixem eu ver|conferir|olhar aqui|ali? / quem nunca ouviu essa / let me see|check|look \
         / a ver / déjame|déjenme ver|revisar";
    /// "A turma tem 20 pessoas, 22 agora"
    const NOW: &str = "agora|já|hoje|now|already|today|ahora|ya|hoy";
    let mut v = vec![];
    // Whether a sentence ends with word `i`, or may: who looks for a reason to show nothing looks at both.
    let ends = |i: usize| {
        let silent = words.get(i + 1).is_some_and(|t| t.part != words[i].part);
        words.get(i).is_some_and(|t| t.stop.ends()) || silent
    };
    // Where the clause and the sentence before the words `i` begin.
    let clause = |i: usize| {
        (0..i.saturating_sub(1))
            .rev()
            .find(|i| words[*i].stop.is_some())
            .map_or(0, |i| i + 1)
    };
    let sentence = |i: usize| {
        (0..i.saturating_sub(1))
            .rev()
            .find(|i| ends(*i))
            .map_or(0, |i| i + 1)
    };
    let mut take = |r: Range<usize>| {
        if let (Some(a), Some(b)) = (words[r.clone()].first(), words[r].last()) {
            v.push(TimeRange::new(a.out.start, b.out.end));
        }
    };
    let counts = |r: Range<usize>| words[r].iter().any(|t| t.is_number() || lang.counts(&t.key));
    let mut start = 0;
    while start < words.len() {
        let stop = |from: usize| {
            let stop = (from..words.len()).find(|i| words[*i].stop.is_some());
            stop.map_or(words.len(), |i| i + 1)
        };
        let keys = |r: Range<usize>| words[r].iter().map(|t| t.key.as_str()).collect::<Vec<_>>();
        let really = takes(REALLY, &keys(start..words.len().min(start + 3))).unwrap_or(0);
        let end = match stop(start) {
            end if end == start + really => stop(end),
            end => end,
        };
        let k = keys(start..end);
        let lead = k
            .iter()
            .take_while(|k| lang.is(k, lang.leads) || lang.is(k, lang.fillers))
            .count();
        let nothing = |n: usize| {
            k[n..]
                .iter()
                .all(|k| lang.is(k, lang.apart) || lang.is(k, lang.fillers))
        };
        let whole = |list: &str| {
            [0, lead]
                .iter()
                .any(|l| takes(list, &k[*l..]).is_some_and(|n| nothing(l + n)))
        };
        // "Yeah, right.", all of it.
        let all = || {
            let end = (start..words.len()).find(|i| ends(*i)).unwrap_or(end - 1) + 1;
            let k: Vec<&str> = words[start..end].iter().map(|t| t.key.as_str()).collect();
            let begins = start == 0 || ends(start - 1);
            begins && k.len() <= 6 && takes(lang.denies, &k) == Some(k.len())
        };
        // "…, dizem eles", "…, só que ninguém sabe de onde saiu esse número". A sentence that begins like
        // that tells something of its own when it goes on: "segundo o fabricante, …".
        let refuted = || {
            let short = end - start <= 8 && (end == words.len() || ends(end - 1)) && !k.contains(&"que");
            // "É o que dizem por aí."
            let all = takes(lang.refutes, &k).is_some_and(|n| n + 2 >= k.len());
            let own = start > 0 && ends(start - 1) && !short && !all;
            let skip = (k.iter())
                .take_while(|k| lang.is(k, lang.leads) || lang.is(k, lang.fillers) || lang.is(k, lang.apart))
                .count();
            let begins = |l: &usize| takes(lang.refutes, &k[*l..]).is_some();
            !own && [0, lead, skip].iter().any(begins)
        };
        // "Não." after what says no by itself only says it again.
        let no_word = |k: &str| k == "no" || lang.is(k, lang.not);
        // "Custou 40 dólares | no | 14": nobody writes a stop after a "no" that is said alone.
        let breath = words[start..end]
            .iter()
            .take_while(|t| t.part == words[start].part)
            .count();
        let alone = breath < k.len() && (start == 0 || words[start - 1].part != words[start].part);
        let said = if alone { &k[..breath] } else { &k[..] };
        let first = said.iter().take_while(|k| lang.is(k, lang.leads)).count();
        let no = first < said.len() && said[first..].iter().all(|k| no_word(k));
        // "Tudo com 50% de desconto | well | everything in that corner"
        let well =
            lang.code == "en" && said == ["well"] && start > 0 && words[start - 1].part != words[start].part;
        let mut before = sentence(start)..start;
        let mut last = before.clone();
        // "90% do sucesso é aparecer. Pois é, não é bem assim."
        let noise = |t: &Tok| {
            let nothing = [lang.leads, lang.fillers, lang.apart];
            nothing.iter().any(|l| lang.is(&t.key, l))
        };
        for _ in 0..3 {
            let looks = || takes(LOOKS, &keys(last.clone())) == Some(last.len());
            if before.start == 0 || !words[last.clone()].iter().all(noise) && !looks() {
                break;
            }
            last = sentence(before.start)..before.start;
            before.start = last.start;
        }
        // "Levou 40 dias pra chegar. 45, a Camila tá falando aqui que foi 45", "300 clientes, na verdade 350"
        let value = |i: usize| {
            let t = words.get(i)?;
            t.key.parse::<f64>().ok().or_else(|| Some(lang.in_words(&[t])?.0))
        };
        // "20 pessoas, 22 agora"
        let now = end - start == 2 && lang.is(&words[start + 1].key, NOW);
        let after = |i: usize| (ends(i) || really > 0 || now) && words[i].stop != Stop::Question;
        let at = start + really;
        // "80 reais. Na verdade, 90 reais", "paguei trinta reais | treze reais"
        let same = |t: &Tok| {
            let again = words[before.clone()].iter().any(|b| b.key == t.key);
            again || now && lang.is(&t.key, NOW)
        };
        let only = end > at && end <= at + 3 && words[at + 1..end].iter().all(same);
        // "Trinta dólares | treze | treze dólares"
        let other = value(end).is_some_and(|n| Some(n) != value(at));
        let instead = start > 0 && after(start - 1) && only && !other;
        if let Some(b) = value(at).filter(|b| instead && *b >= 4.0) {
            let last = before.clone().rev().find_map(|i| Some((i, value(i)?)));
            if let Some((i, _)) = last.filter(|(_, a)| *a != b && (a / 4.0..=a * 4.0).contains(&b)) {
                take(i..i + 1);
                // Nor the other one, which says no more than that.
                take(start..if really > 0 { end } else { start });
            }
        }
        let own = || words[before.clone()].iter().any(|t| lang.is(&t.key, lang.turns));
        // "Precisa de 10 mil reais, né? Não precisa."
        let same = |k: &str| k.chars().count() > 2 && words[before.clone()].iter().any(|t| t.key == k);
        let again = matches!(k[lead..], [n, v] if no_word(n) && same(v));
        // "3 xícaras | ou era 4", "10 minutos | vamos dizer 12"
        let or = [0, lead].iter().any(|l| {
            let n = takes(OR, &k[*l..]).filter(|n| start + l + n < end);
            n.is_some_and(|n| value(start + l + n).is_some() && end - start - l - n <= 3)
        });
        let or = or && counts(before.clone());
        let not_so = no || again || whole(NOT_SO);
        let back = whole(lang.denies) || whole(WAIT) || or || all() || refuted() || well || not_so && !own();
        if start > 0 && back {
            take(before.clone());
        }
        // "10 gols | deixa eu ver | não | foram 8": it says that they were 8, or that they were not.
        let was = "é|são|foi|foram|era|eram|es|son|fue|fueron|eran";
        if no && alone && lang.is(k[breath], was) {
            take(start..end);
        }
        for i in start..end {
            // "São 50, não, 60", but "são 50, não 60".
            let alone =
                |n: usize| i == start && i + n == end || !k[i - start..][..n].iter().all(|k| no_word(k));
            let Some(n) = takes(lang.corrects, &k[i - start..]).filter(|n| alone(*n)) else {
                continue;
            };
            if start > 0 {
                take(i..i + n);
            }
            let old = if i > start { start..i } else { clause(start)..start };
            let next = (i + n..words.len())
                .find(|i| words[*i].stop.is_some())
                .map_or(words.len(), |i| i + 1);
            if counts(old.clone()) && counts(i + n..next) {
                take(old);
            }
        }
        start = end;
    }
    v
}
/// Without "né", ", tá," and whatever else is said while the next word comes.
fn without_noise<'a>(s: &'a [Tok], lang: &Lang) -> Vec<&'a Tok> {
    /// "Primeiro mede, depois corta, nunca o contrário"
    const PASSING: &str = "nunca|não o|ao contrário|inverso / never|not the other way around|round? / nunca|\
                           no al revés|contrario";
    /// "São quatro partes, só isso, quem vai te pagar, …"
    const JUST: &str = "só isso / e pronto / thats it|all / nada más / solo|sólo eso / y ya|listo";
    let mut out: Vec<&Tok> = vec![];
    // "Tem três modos: claro, escuro e automático"
    let mut named = false;
    // "São cinco vogais: a, e, i, o e u"
    let mut letter = false;
    for group in s.split_inclusive(|t| t.stop.is_some()) {
        let was = std::mem::replace(&mut named, group.last().is_some_and(|t| t.colon));
        let one = matches!(group, [t] if t.key.chars().count() == 1);
        let was = std::mem::replace(&mut letter, one) && one || was;
        let k = keys(&group.iter().collect::<Vec<_>>());
        let aside = !was && !out.is_empty() && group.last().is_some_and(|t| t.stop == Stop::Comma);
        if takes(PASSING, &k) == Some(k.len()) || aside && takes(JUST, &k) == Some(k.len()) {
            continue;
        }
        // "Es porque es bueno", "são duas contas, uma pessoal e outra da empresa"
        let says = matches!(group, [.., a, b] if lang.is(&a.key, "é|es|is|its") && lang.is(&b.key, "bom|\
             bueno|good")
            || a.key == "uma" && b.key == "pessoal");
        if !was
            && !says
            && group
                .iter()
                .all(|t| lang.is(&t.key, lang.apart) || lang.is(&t.key, lang.fillers))
        {
            continue;
        }
        out.extend(group.iter().filter(|t| !lang.is(&t.key, lang.fillers)));
    }
    without_false_starts(&mut out, lang);
    out
}
/// "E comida, nossa, | comida foi onde eu mais errei": who began again says it once.
fn without_false_starts(w: &mut Vec<&Tok>, lang: &Lang) {
    const MOST: usize = 2;
    const NAMES: &str = "de|da|do|das|dos|com|sem|of|with|del|con|sin";
    let mut from = 0;
    while let Some(end) = (from..w.len()).find(|i| w[*i].stop.is_some()).map(|i| i + 1) {
        let first = (from..end)
            .find(|i| !lang.is(&w[*i].key, lang.leads))
            .unwrap_or(end);
        let n = end - first;
        let again = (1..=MOST).contains(&n)
            && w[end - 1].stop == Stop::Comma
            && end + n < w.len()
            && (0..n).all(|i| w[first + i].key == w[end + i].key)
            && w[end + n - 1].stop.is_none()
            // "Pão, pão de queijo e bolo"
            && lang.is_weak(&w[end + n].key)
            && !lang.is(&w[end + n].key, NAMES)
            && !lang.is(&w[end + n].key, lang.and)
            && has_content(&w[first..end], lang)
            && !w[first..end].iter().any(|t| t.is_number() || lang.counts(&t.key));
        if again {
            w.drain(first..end);
        } else {
            from = end;
        }
    }
}

// ------------------------------------------------------------------------------------- what can be shown

/// Letters that are read at a glance.
const MOST_CHARS: usize = 72;

pub fn letters(s: &[&Tok]) -> usize {
    s.iter().map(|t| t.text.chars().count() + 1).sum()
}
/// Carries something of what is said: not an article, a pronoun or the like.
pub fn means(t: &Tok, lang: &Lang) -> bool {
    t.is_number() || t.key.chars().count() >= 3 && !lang.is_weak(&t.key)
}
pub fn has_content(s: &[&Tok], lang: &Lang) -> bool {
    s.iter().any(|t| means(t, lang))
}
/// `r` without the words with which a sentence goes on from the one before.
pub fn without_leads(w: &[&Tok], mut r: Range<usize>, lang: &Lang) -> Range<usize> {
    const LOOKED_AT: &str =
        "o|a|os|as|um|uma|no|na|nos|nas|pro|pra|se|qual|quanto|quantos|quantas|onde|el|la|los|las|un|una|al|\
         si|cuál|cuánto|cuántos|cuántas|dónde";
    let from = r.start;
    let leads = |i: usize| lang.is(&w[i].key, lang.leads);
    while r.start < r.end {
        let (i, key) = (r.start, w[r.start].key.as_str());
        let next = w[i].stop.is_none().then(|| w[..r.end].get(i + 1)).flatten();
        // "Olha a data limite" tells what to do, and "só compra quando ficar verde" says when; "só que" and
        // "olha, …" are nothing.
        let says = match key {
            "olha" | "olhem" | "olhe" | "mira" | "miren" => next.is_some_and(|t| lang.is(&t.key, LOOKED_AT)),
            "só" | "solo" | "sólo" => next.is_some() && !leads(i + 1),
            // "Bom atendimento", "bem passada", "well done"
            "bom" | "bem" | "bueno" | "bien" | "well" => {
                next.is_some_and(|t| means(t, lang)) && !leads(i + 1)
            }
            // "Vale la pena", "vale más una hora de sueño"
            "vale" => lang.code == "es" && next.is_some_and(|t| lang.is(&t.key, "la|más|mucho|menos|lo|por")),
            // "É mentira que…", "é aí que mora o problema"
            "é" | "es" => {
                let lies = |t: &Tok| takes(lang.lies, &[t.key.as_str()]).is_some();
                let said = |t: &&Tok| lies(t) || lang.is(&t.key, "aí|assim|ahí|así");
                let that = w[..r.end]
                    .get(i + 2)
                    .is_some_and(|t| lang.is(&t.key, "que|donde"));
                next.is_some_and(said) && that
            }
            // "Ou é barato ou é bom"
            "ou" | "o" | "or" => (i + 2..r.end).any(|j| w[j].key == key),
            _ => false,
        };
        // "Aí sim você tem um preço"
        let yes = i > from && lang.is(key, "sim|sí|yes");
        if says || !leads(i) && !yes {
            break;
        }
        r.start += 1;
    }
    r
}
/// Whether the word `i` is a "que" after which only more is said of what is before it: "o pedido que |
/// atrasa". After "a gente viu que" something begins that stands by itself.
pub fn describes(w: &[&Tok], i: usize) -> bool {
    const TOLD: &str =
        "acho|acha|acham|achei|vi|viu|vimos|viram|vejo|vê|veja|descobri|descobriu|descobrimos|percebi|\
         percebeu|percebemos|sei|sabe|sabem|sabemos|sabia|disse|disseram|digo|diz|dizem|dizer|falei|falou|\
         falo|fala|falam|mostra|mostrou|mostram|significa|lembra|lembro|parece|garanto|garante|acontece|\
         aprendi|aprendeu|entendi|entendeu|entende|calculei|calculou|calculamos|notei|notou|nota|repara|\
         repare|concluí|confirma|confirmou|estima|estimam|imagina|acredito|acredita|verdade|certeza|claro|\
         óbvio|é|era|foi|será|só|sendo|já|ainda|agora|mesmo|até|para|depois|antes|assim|tanto|desde|sempre|\
         então|quanto|think|thinks|thought|know|knows|knew|see|sees|saw|seen|find|found|realize|realized|\
         realise|realised|notice|noticed|say|says|said|saying|show|shows|showed|mean|means|meant|is|was|\
         believe|learned|learnt|figured|tell|tells|told|out|guess|remember|imagine|estimate|estimated|sure|\
         clear|true|so|now|fact|creo|cree|vio|veo|ve|sé|saben|sabía|dije|dijo|dice|dicen|descubrí|descubrió|\
         noté|notó|muestra|mostró|parece|es|fue|aprendí|entendí|calculé|calculó|recuerda|resulta|claro|\
         verdad|seguro|así|ya|hasta|siempre";
    let is = |t: &Tok, list: &str| list.split('|').any(|x| x == t.key);
    i > 0 && is(w[i], "que|that") && w[i - 1].stop.is_none() && !is(w[i - 1], TOLD)
}
/// The same after a verb or a colon. There "olha pros dois lados" and "well done" are what is told, and only
/// what a comma sets apart says nothing.
pub fn without_joints(w: &[&Tok], mut r: Range<usize>, lang: &Lang) -> Range<usize> {
    const JOINS: &str = "e|mas|que|porque|pois|então|and|but|that|because|y|pero|porque|pues|entonces";
    let told = r.start > 0 && w[r.start - 1].colon;
    while r.len() > 1 && lang.is(&w[r.start].key, lang.leads) {
        if !lang.is(&w[r.start].key, JOINS) && (told || w[r.start].stop.is_none()) {
            break;
        }
        r.start += 1;
    }
    r
}
/// How many words there are from word `i` to the next stop, or to `end`.
fn until_stop(w: &[&Tok], i: usize, end: usize) -> usize {
    (i..end).find(|i| w[*i].stop.is_some()).map_or(end, |i| i + 1) - i
}
/// Where the first sentence of the words `r` ends, when somebody goes on to another without a stop: "parar de
/// pensar nos 100, | eu pensava só até aquela placa", "a cadeira, | e você não precisa gastar". But "você
/// quebra, você paga" is only one.
pub fn one_sentence(w: &[&Tok], r: Range<usize>, lang: &Lang) -> Range<usize> {
    const OF: &str = "de|do|da|dos|das|del|of|que|who";
    let k = keys(w);
    let past_and = |i: usize| i + usize::from(i + 1 < r.end && lang.is(k[i], lang.and));
    let does = |i: usize| {
        let i = past_and(i);
        // "O celular, | essa aqui ninguém gosta de ouvir", but not "o verbo com o se, aquele das plaquinhas".
        let of_it = lang.is(k[i], lang.which) && until_stop(w, i, r.end) > 2 && !lang.is(k[i + 1], OF);
        of_it || takes(lang.subjects, &k[i..r.end]).is_some_and(|n| i + n < r.end)
    };
    let from = without_leads(w, r.clone(), lang).start;
    if from >= r.end || does(from) {
        return r;
    }
    // What it is after what it is not: "até aqui eu não ganhei nada, eu só empatei", "no los pone él solo,
    // eso hay que meterlo a mano".
    let instead = |n: usize| {
        let last = (from..n - 1).rev().find(|i| w[*i].stop.is_some());
        let last = &k[last.map_or(from, |i| i + 1)..n];
        let who = k[past_and(n)];
        last.iter().any(|w| lang.is(w, lang.turns)) && (lang.is(who, lang.which) || last.contains(&who))
    };
    let next = (from + 1..r.end).find(|i| w[i - 1].stop.is_some() && does(*i) && !instead(*i));
    let next = next.filter(|n| !waits(w, from, *n, lang) && !w[n - 1].colon);
    // "O problema é que o cliente liga, você não atende" is all of it. But not "ela pesa 24 quilos, | e eu
    // moro no terceiro andar".
    let that = r.start > 0 && w[r.start - 1].stop.is_none() && lang.is(k[r.start - 1], "que|that");
    let halves = |n: usize| that && !w[from..n - 1].iter().any(|t| t.stop.is_some());
    let next = next.filter(|n| past_and(*n) > *n || !halves(*n) && !only_opens(w, from, *n, lang));
    r.start..next.unwrap_or(r.end)
}
/// Whether the last clause of the words from `from` to `n` only says when, where or with what: "sem caixa, |
/// você não sobrevive nem três meses", "um dia, | você vai precisar".
pub fn only_opens(w: &[&Tok], from: usize, n: usize, lang: &Lang) -> bool {
    const A_DAY: &str =
        "um|uma|algum|alguma|one|some|un|una|algún|alguna dia|hora|vez|day|morning|night|día|noche";
    let opens = match lang.code {
        "pt" => {
            "sem|com|no|na|nos|nas|num|numa|em|antes|depois|durante|cada|todo|toda|todos|todas|até|desde|por|\
             pra|pras|pro|pros|para|nesse|nessa|neste|nesta|naquele|naquela|entre|fora|além|ao|à|aos|às|onde|\
             quem|como|conforme|segundo|mesmo|apesar|hoje|ontem|amanhã|sempre|qualquer|dependendo|tirando|\
             quanto|nem|de"
        }
        "es" => {
            "sin|con|en|al|antes|después|durante|cada|todo|toda|todos|todas|hasta|desde|por|para|entre|\
             además|donde|quien|como|según|aunque|hoy|ayer|mañana|siempre|cualquier|dependiendo|salvo|cuanto|\
             ni|de"
        }
        _ => {
            "with|without|in|on|at|by|for|from|to|after|before|during|since|until|every|each|once|all|most|\
             through|despite|where|whatever|whoever|whenever|as|although|though|today|tomorrow|yesterday|\
             next|last|no|even|given|under|over|instead|besides|unlike|sometimes|some|any|depending|of"
        }
    };
    let last = (from..n - 1).rev().find(|i| w[*i].stop.is_some());
    let k = keys(&w[..n]);
    let last = without_leads(w, last.map_or(from, |i| i + 1)..n, lang).start;
    // "Vendendo fiado, | você quebra"
    let doing = |k: &str| lang.code != "en" && k.ends_with("ndo");
    last < n && (lang.is(k[last], opens) || doing(k[last]) || takes(A_DAY, &k[last..]).is_some())
}
/// What the words `r` begin with, up to `most` of them and to where a clause ends; or to where it can be cut.
pub fn excerpt(w: &[&Tok], r: Range<usize>, most: usize, lang: &Lang) -> Option<Range<usize>> {
    beginning(w, without_leads(w, r, lang), most, lang)
}
/// All of the words `r`, when they are not too many and need nothing of what comes after them.
pub fn whole(w: &[&Tok], r: Range<usize>, most: usize, lang: &Lang) -> Option<Range<usize>> {
    let fits = r.len() <= most && letters(&w[r.clone()]) <= MOST_CHARS;
    (fits && !waits_for_more(w, r.clone(), lang)).then_some(r)
}
/// Whether the words `r` need something of what comes after them.
pub fn waits_for_more(w: &[&Tok], r: Range<usize>, lang: &Lang) -> bool {
    open(w, r.end - 1, lang)
        || splits(w, r.start, r.end, w.len(), lang)
        || waits(w, r.start, r.end, lang)
        || depends(w, r.end, lang)
}
/// Whether something has to come after the word `i`.
fn open(w: &[&Tok], i: usize, lang: &Lang) -> bool {
    // "Trinta por cento pra cada um"
    let each = i > 0 && lang.is(&w[i - 1].key, "cada|só|solo|sólo") && lang.is(&w[i].key, "um|uma|un|una");
    // "Dos" is "of the" in one language and two in another.
    lang.is(&w[i].key, OPEN) && !lang.counts(&w[i].key) && !each
}
/// Whether the last clause of the words from `from` to `n` says when, and what happens then comes after it:
/// "a segurança, então se você não tem óculos, | para o vídeo".
fn waits(w: &[&Tok], from: usize, n: usize, lang: &Lang) -> bool {
    const IF: &str = "se|quando|enquanto|si|cuando|mientras|if|when|while|unless";
    let last = (from..n - 1).rev().find(|i| w[*i].stop.is_some());
    let last = last.map_or(from, |i| i + 1);
    let skipped = |i: &usize| lang.is(&w[*i].key, lang.leads) || lang.is(&w[*i].key, "pues|since");
    let first = (last..n).find(|i| !skipped(i));
    // "De cada dez pessoas que eu atendo, | umas sete chegam…"
    let of = |i: usize| takes(lang.out_of, &keys(&w[i..n])).is_some();
    n < w.len() && w[n - 1].stop.is_some() && first.is_some_and(|i| lang.is(&w[i].key, IF) || of(i))
}
/// The same as `excerpt`, from the first word of `r` on.
pub fn beginning(w: &[&Tok], r: Range<usize>, most: usize, lang: &Lang) -> Option<Range<usize>> {
    let (from, to) = (r.start, r.end);
    let fits = |n: &usize| *n - from <= most && letters(&w[from..*n]) <= MOST_CHARS;
    let closed = |n: &usize| !open(w, *n - 1, lang) && !splits(w, from, *n, to, lang);
    // "Se não tá ligado, | não é agenda"
    let told = |n: &usize| *n == to || !waits(w, from, *n, lang);
    let clause = (from + 1..=to).filter(|n| w[n - 1].stop.is_some() || *n == to);
    let whole = clause.filter(fits).filter(closed).filter(told).max();
    let cut = || {
        // "Custa 50 | por mês"
        let counted = |n: usize| w[n - 1].is_number() || lang.counts(&w[n - 1].key) || w[n].is_number();
        let after = |n: usize| counted(n) || counted(n - 1);
        let joint =
            |n: &usize| lang.is(&w[*n].key, lang.joints) && !lang.is_weak(&w[n - 1].key) && !after(*n);
        (from + 4..to).filter(fits).filter(joint).max()
    };
    // One word of a sentence that goes on is not what it says. And a part of what must not be done is another
    // thing: "não salve | com esse nome".
    let denies = |n: &usize| w[from..*n].iter().any(|t| lang.is(&t.key, lang.turns));
    let end = whole
        .filter(|n| *n > from + 1 || to == from + 1)
        .or_else(|| cut().filter(|n| !denies(n)))?;
    (has_content(&w[from..end], lang) && !depends(w, end, lang)).then_some(from..end)
}
/// Whether the words before `end` are only true with the ones after them: "é de graça | se você indicar 3
/// amigos", "a garantia é de 10 anos, | mas só no motor".
pub fn depends(w: &[&Tok], end: usize, lang: &Lang) -> bool {
    let rest = keys(&w[end..]);
    let joined = end > 0 && w[end - 1].stop.is_none();
    let begins = |list: &str| takes(list, &rest).is_some();
    // "…, se você não tem equipe", and nothing after it that would be true then.
    let last = || w.len() - end <= 6 && !w[end..w.len() - 1].iter().any(|t| t.stop.is_some());
    // "40% | no ano passado se você contar só a loja". In Portuguese "se" is also "itself".
    const IF: &str =
        "if / si / se você|vocês|eu|ele|ela|eles|elas|a|o|os|as|não|for|tiver|quiser|der|houver|fizer|passar|\
         pagar|comprar|contar|puder|só|alguém|ninguém";
    let later = || {
        let clause = (end..w.len()).find(|i| w[*i].stop.is_some()).unwrap_or(w.len());
        (1..clause.saturating_sub(end)).any(|i| takes(IF, &rest[i..]).is_some())
    };
    begins(lang.unless)
        || begins(lang.limited)
        || begins(lang.given) && (joined || last())
        || joined && later()
}
/// Whether the comma before word `n` is one of an enumeration that goes on: "a média, | a mediana e a moda",
/// "em Minas, | São Paulo, Rio e Espírito Santo".
pub fn splits(w: &[&Tok], from: usize, n: usize, to: usize, lang: &Lang) -> bool {
    if n >= to || w[n - 1].stop != Stop::Comma {
        return false;
    }
    let last = (from..n - 1)
        .rev()
        .find(|i| w[*i].stop.is_some())
        .map_or(from, |i| i + 1);
    let ends = |i: usize| (i..to).find(|i| w[*i].stop.is_some()).map_or(to, |i| i + 1);
    let mut next = n..ends(n);
    let joined = |r: &Range<usize>| {
        let mut inside = (r.start + 1..r.end - 1).map(|i| w[i].key.as_str());
        inside.any(|k| lang.is(k, lang.and) || lang.is(k, lang.or))
    };
    while !joined(&next) && next.len() <= 2 && next.end < to {
        next = next.end..ends(next.end);
    }
    // "A gente trabalha com pão, bolo e salgado": the first one may have words before it.
    (n - last <= 4 || next.start > n) && next.len() <= 6 && joined(&next)
}
/// Whether word `w` is what is done, by its ending: "medir", "measuring".
pub fn acts(w: &str, lang: &Lang) -> bool {
    const NOT: &str =
        "qualquer|mulher|lugar|celular|super|súper|quer|quiser|puder|tiver|estiver|cualquier|mujer|ayer|\
         thing|nothing|something|anything|everything|morning|evening";
    let ends = |list: &[&str]| list.iter().any(|e| w.ends_with(e));
    let does = match lang.code {
        "en" => w.len() > 4 && ends(&["ing"]),
        _ => w.chars().count() > 2 && ends(&["ar", "er", "ir", "ôr"]),
    };
    does && !lang.is(w, NOT)
}
/// Something has to come after these, in any of the languages.
pub const OPEN: &str = "a|o|os|as|um|uma|de|da|do|das|dos|em|no|na|nos|nas|num|numa|por|pra|pro|para|com|\
                    sem|e|ou|que|se|mas|ao|an|the|of|in|on|at|by|for|to|with|without|and|or|if|but|el|la|\
                    los|las|un|una|del|al|en|con|sin|y|si|pero|é|são|is|are|es|son";

/// The words as they are read: the first with a capital letter, and the commas between them.
pub fn say(s: &[&Tok]) -> String {
    say_marking(s, 0..0)
}
/// What goes on from what is over it.
pub fn say_on(s: &[&Tok]) -> String {
    write(s, 0..0, false)
}
/// With the words `marked` in the colour of the brand.
pub fn say_marking(s: &[&Tok], marked: Range<usize>) -> String {
    write(s, marked, true)
}
fn write(s: &[&Tok], marked: Range<usize>, capital: bool) -> String {
    const THEY: &str = "os|as|the|los|las";
    const ARE: &str = "são|eram|foram|are|were|son|eran|fueron";
    // "Os três planos | são o básico e o completo": who speaks was silent there, and nobody writes a comma.
    // But "tem dois defeitos | é caro e pesa" has one.
    let is = |i: usize, list: &str| s.get(i).is_some_and(|t| list.split('|').any(|x| x == t.key));
    let named = s.iter().take(4).position(|t| t.stop.is_some());
    let named = named.filter(|i| s[*i].breathed && is(0, THEY) && is(i + 1, ARE));
    let mut out = String::new();
    for (i, t) in s.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if i == marked.start && !marked.is_empty() {
            out.push('*');
        }
        match t.text.chars().next() {
            // "pH" and "iPhone" have their own.
            Some(c) if i == 0 && capital && !t.text[c.len_utf8()..].contains(char::is_uppercase) => {
                out.extend(c.to_uppercase());
                out += &t.text[c.len_utf8()..];
            }
            _ => out += &t.text,
        }
        if i + 1 == marked.end && !marked.is_empty() {
            out.push('*');
        }
        if t.stop == Stop::Question {
            out.push('?');
        } else if t.stop.is_some() && i + 1 < s.len() && named != Some(i) {
            out.push(',');
        }
    }
    out
}
/// The word that carries a sentence: the last one that means something, unless another was said much louder.
pub fn strongest(s: &[&Tok], lang: &Lang) -> Range<usize> {
    /// "Toda coluna tem que ter um nome lá em cima", "nunca abre quente, pelo amor de Deus": not these.
    const EMPTY: &str = "cima|embaixo|deus|pelo|amor|coisa|coisas|god|thing|things|anything|something|\
                         everything|dios|cosa|cosas|arriba|abajo";
    let says = |t: &Tok| t.is_number() || t.key.chars().count() >= 4 && !lang.is_weak(&t.key);
    let full = s.iter().any(|t| says(t) && !lang.is(&t.key, EMPTY));
    let means = |t: &Tok| says(t) && !(full && lang.is(&t.key, EMPTY));
    let Some(last) = s.iter().rposition(|t| means(t)).filter(|_| s.len() > 1) else {
        return 0..0;
    };
    let louder = |a: &usize, b: &usize| s[*a].loud.total_cmp(&s[*b].loud);
    let loudest = (0..s.len())
        .filter(|i| means(s[*i]))
        .max_by(louder)
        .unwrap_or(last);
    let i = if s[loudest].loud > s[last].loud + 1.2 {
        loudest
    } else {
        last
    };
    i..i + 1
}
