//! The main points of what is said, found without an AI model: numbers, a change from one value to another,
//! "it is not this, it is that", what is announced as important, steps, and short sentences said with force.
//! Each one becomes an animated highlight with few words, that come in when they are said.
//!
//! People speak in half sentences, joke, correct themselves and read aloud numbers that mean nothing to who
//! watches. A wrong highlight costs more than several that are missing, so what is in doubt is left out.

mod breath;
mod find;
mod given;
mod icons;
mod lexicon;
mod lists;
mod numbers;
mod private;
mod quantity;
mod rest;
mod reword;
#[cfg(test)]
mod tests;
mod told;
mod words;

use super::speech::{self, overlapping, overlaps_any, TakePlan};
use super::{talk, AutoEditOptions, TakeAnalysis};
use crate::model::{
    CameraLayout, CameraSpan, Highlight, HighlightLook, Id, Origin, Overlay, OverlayKind, Project, Span, Take,
};
use crate::runs::Run;
use crate::telemetry::Telemetry;
use crate::time::{merge_ranges, TimeRange, Us, MS, SEC};
use crate::timeline::TimelineMap;
use lexicon::Lang;
pub use private::{tell_secrets, tells_a_secret};
pub use quantity::numbers_were_said;
pub(crate) use reword::reword;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::panic::{catch_unwind, AssertUnwindSafe};
use words::{
    acts, depends, has_content, means, say_marking, sentences, strongest, taken_back, words_of, Sentence, Tok,
};

/// Shown before its first word is said, and after the last one.
const BEFORE: Us = 300 * MS;
const AFTER: Us = 1300 * MS;
/// A sentence may take long to get to its number, and an empty panel does not wait for that.
const WAITS: Us = 700 * MS;
/// From when the last part comes in, for what counts: to get to its value, and to be still while it is read.
const COUNTS: Us = 2800 * MS;
const COUNTS_AGAIN: Us = 3100 * MS;
const SHORTEST: Us = 2800 * MS;
const LONGEST: Us = 9 * SEC;
/// The parts of a list come one by one, so there is always something new to see.
const LONGEST_LIST: Us = 16 * SEC;
/// The same is not shown twice in less than this.
const AGAIN: Us = 90 * SEC;
/// From one that takes the whole picture to the next.
const WHOLE_EVERY: Us = 25 * SEC;
/// From the start of one to the start of the next, and between the end and the start.
const EVERY: Us = 9 * SEC;
const APART: Us = 1500 * MS;
/// What a moment must be worth.
const LEAST: f32 = 3.6;
/// Of the words of which a recogniser is less sure than this, two in three are not what was said. A number
/// has to be still less sure to be wrong as often: "3" and "três" share what it is sure of.
const SURE: f32 = 0.5;
const SURE_NUMBER: f32 = 0.3;
/// What is only shown for the way it was said has nothing else that speaks for it.
const SURE_STRESSED: f32 = 0.65;
/// The line above may be of the sentence before.
const BACK: Us = 12 * SEC;

/// What `f` makes, or nothing if it fails: a sentence that nobody thought of costs its own highlights, and
/// not the edit of a whole video. While Takeo is being made, a failure is a failure.
fn or_nothing<T: Default>(f: impl FnOnce() -> T) -> T {
    let made = catch_unwind(AssertUnwindSafe(f));
    debug_assert!(made.is_ok(), "the highlights of a sentence could not be found");
    made.unwrap_or_default()
}

/// A highlight that was not chosen yet.
#[derive(Debug, Clone)]
struct Draft {
    score: f32,
    what: Highlight,
    /// When each part is said, in the recording.
    beats: Vec<Us>,
    /// From its first word to the last one, in the video.
    said: TimeRange,
    /// Who listens is looking at the screen meanwhile.
    looks: bool,
    /// When the words are said, in the video, that are in it written in another way or only drawn.
    made_of: Vec<TimeRange>,
    /// The small line is a name for what was said: "O segredo", after "o truque é".
    named: bool,
    /// It is here for the way it was said, and not for what it says.
    stressed: bool,
}
impl Draft {
    /// With what the words `at` of a sentence say. Never without a "não" that is among them, nor without a
    /// condition that comes after them.
    fn new(score: f32, s: &Sentence, at: Range<usize>, what: Highlight, beats: Vec<Us>, lang: &Lang) -> Self {
        /// Nothing makes up for it.
        const TURNED: f32 = 20.0;
        let shown = format!("{} {} {}", what.kicker, what.text, what.detail);
        let turned = s.turned(&at, &shown, lang) || depends(&s.words, at.end, lang);
        Self::denying(if turned { score - TURNED } else { score }, s, at, what, beats)
    }
    /// The same, when it is the drawing that says what is not so.
    fn denying(score: f32, s: &Sentence, at: Range<usize>, what: Highlight, beats: Vec<Us>) -> Self {
        Self {
            score: score + 0.9 * s.force_of(&beats, at.clone()) - s.doubt(&at) - 2.5 * s.busy,
            what,
            beats,
            said: TimeRange::new(s.words[at.start].out.start, s.words[at.end - 1].out.end),
            looks: s.looks,
            made_of: vec![],
            named: false,
            stressed: false,
        }
    }
    /// The words `r` of `s` are in it in another way: "trinta e oito por cento" is "38%", and a "não" crosses
    /// out one of the halves.
    fn made_of(mut self, s: &Sentence, r: &Range<usize>) -> Self {
        if let [a, .., b] | [a @ b] = &s.words[r.clone()] {
            self.made_of.push(TimeRange::new(a.out.start, b.out.end));
        }
        self
    }
    /// Its small line is a name for what the words `cue` of `s` announce.
    fn named(self, s: &Sentence, cue: &Range<usize>) -> Self {
        Self {
            named: true,
            ..self.made_of(s, cue)
        }
    }
}
/// The words `r`, from where what they begin with is said again: "célula mesclada, | célula mesclada é coisa do
/// capeta". But not "nunca, nunca abra", nor "testar, testar e testar".
fn once(s: &Sentence, r: Range<usize>, lang: &Lang) -> Range<usize> {
    let k = s.keys();
    let first = r.start..s.clause(r.start).end.min(r.end);
    let again = first.end..(first.end + first.len()).min(r.end);
    let same = k[first.clone()] == k[again.clone()] && again.end < r.end;
    let same = same && s.words[again.end - 1].stop.is_none() && has_content(&s.words[first.clone()], lang);
    let turns = || k[first.clone()].iter().any(|w| lang.is(w, lang.turns));
    let does = || first.len() == 1 && acts(k[first.start], lang) || lang.is(k[again.end], lang.and);
    if same && !turns() && !does() {
        again.start..r.end
    } else {
        r
    }
}
/// Words as they were said.
fn phrase(score: f32, s: &Sentence, at: Range<usize>, kicker: &str, icon: &str, lang: &Lang) -> Draft {
    let at = once(s, at, lang);
    let words = &s.words[at.clone()];
    // "Essa derruba muita gente": which one?
    let score = score
        - if words.first().is_some_and(|t| lang.is(&t.key, lang.which)) {
            0.8
        } else {
            0.0
        };
    let what = Highlight {
        kicker: kicker.into(),
        text: say_marking(words, strongest(words, lang)),
        icon: if icon.is_empty() {
            icons::about(words, lang)
        } else {
            icon
        }
        .into(),
        ..Highlight::default()
    };
    let beats = words.iter().map(|t| t.at.start).collect();
    Draft::new(score, s, at, what, beats, lang)
}

/// All that could be shown of the words of a run, the good and the bad.
///
/// `opens`: the video begins with them.
fn drafts(words: &[Tok], plan: &TakePlan, lang: &Lang, opens: bool) -> Vec<Draft> {
    let mut all = sentences(words, plan, lang);
    all.retain(|s| !s.words.is_empty());
    let mut v = vec![];
    // "Lá fora custa 800 dólares | com o imposto custa 1.300": those may not be reais.
    let abroad = lang.abroad();
    let foreign: Vec<bool> = all.iter().map(|s| is_foreign(s, lang)).collect();
    let thousands: Vec<bool> = all.iter().map(|s| numbers::in_thousands(s, lang)).collect();
    for (i, s) in all.iter().enumerate() {
        let near = i.saturating_sub(2)..(i + 2).min(all.len());
        let lang = if foreign[near].contains(&true) {
            &abroad
        } else {
            lang
        };
        let thousands = thousands[i.saturating_sub(2)..i].contains(&true);
        let next = all.get(i + 1);
        let last = i.checked_sub(1).map(|i| &all[i]);
        v.append(&mut or_nothing(|| {
            let mut v = vec![];
            find::announced(s, next, lang, &mut v);
            find::contrast(s, next, lang, &mut v);
            numbers::numbers(s, [last, next], thousands, lang, &mut v);
            lists::lists(s, [last, next], lang, &mut v);
            lists::sequence(s, [last, next], lang, &mut v);
            lists::asked(s, lang, &mut v);
            find::denied(s, lang, &mut v);
            find::repeated(s, lang, &mut v);
            find::forceful(s, lang, &mut v);
            v
        }));
    }
    for of_many in [lists::steps, lists::sequences] {
        v.append(&mut or_nothing(|| {
            let mut v = vec![];
            of_many(&all, lang, &mut v);
            v
        }));
    }
    // First comes who it is and what it is about.
    if let (true, Some(greeting), Some(start)) = (opens, all.get(1), all.get(4)) {
        for d in &mut v {
            let before = |s: &Sentence| d.said.start < s.words[0].out.start;
            d.score -= if before(greeting) {
                1.5
            } else if before(start) {
                0.7
            } else {
                0.0
            };
        }
    }
    let mut never = private::secrets(&all);
    v.retain(|d| !repeats(d, &all, &never));
    never.extend(taken_back(words, lang));
    never.extend(
        all.windows(2)
            .filter_map(|s| rest::unfinished(&s[0], &s[1], lang)),
    );
    let hangs: Vec<&Tok> = all.iter().filter_map(|s| rest::hangs(s, lang)).collect();
    v.retain(|d| {
        !hangs
            .iter()
            .any(|t| t.out.end == d.said.end && ends_with(&d.what, t))
    });
    let others = told::by_others(&all, lang);
    v.retain(|d| {
        !others
            .iter()
            .any(|r| r.overlaps(&d.said) && !told::is_told(d, r, words, lang))
    });
    v.retain(|d| !never.iter().any(|r| r.overlaps(&d.said)) && !find::teases(&d.what, lang));
    let mut gone: Vec<(TimeRange, f32)> = vec![];
    v.retain_mut(|d| {
        let well = heard_well(d, words, lang);
        // What is here for the way it was said asks for more, and takes nothing with it for that.
        let plain = |d: &Draft| Draft {
            stressed: false,
            ..d.clone()
        };
        if !well && !(d.stressed && heard_well(&mut plain(d), words, lang)) {
            gone.push((d.said, d.score));
        }
        well
    });
    // Nor is what is left of it shown: "there are three ways to pay, there's the card".
    v.retain(|d| {
        !gone
            .iter()
            .any(|(at, score)| at.overlaps(&d.said) && *score > d.score)
    });
    v
}
/// Whether a small line of `d` is of a sentence near it that must not be shown: "quanto tempo vale o código
/// 4821? 90 segundos".
fn repeats(d: &Draft, all: &[Sentence], never: &[TimeRange]) -> bool {
    let keys = |line: &String| -> Vec<String> {
        let keys = line.split_whitespace().map(|w| Tok::written(w).key);
        keys.filter(|k| !k.is_empty()).collect()
    };
    let lines = [keys(&d.what.kicker), keys(&d.what.detail)];
    let time = |s: &Sentence| (s.words[0].out.start, s.words[s.words.len() - 1].out.end);
    let has = |s: &Sentence, l: &[String]| {
        s.words
            .windows(l.len())
            .any(|w| w.iter().zip(l).all(|(t, k)| t.key == *k))
    };
    // What its own sentence says is not of the other one: "90 reais por mês. O código muda uma vez por mês".
    let own = |s: &&Sentence| time(s).0 <= d.said.start && d.said.start < time(s).1;
    let own = all.iter().find(own);
    let lines = lines
        .into_iter()
        .filter(|l| !l.is_empty() && !own.is_some_and(|s| has(s, l)));
    let hidden = |s: &&Sentence| {
        let (from, to) = time(s);
        let near = d.said.start < to + BACK && from < d.said.end + BACK;
        near && never.iter().any(|r| r.contains(from))
    };
    let lines: Vec<Vec<String>> = lines.collect();
    all.iter().filter(hidden).any(|s| lines.iter().any(|l| has(s, l)))
}
/// Whether the last word that is read in `what` is `t`. A number says by itself how much it is.
fn ends_with(what: &Highlight, t: &Tok) -> bool {
    let numbers = matches!(what.look, HighlightLook::Number | HighlightLook::Compare);
    let line = if what.detail.is_empty() && !numbers {
        &what.text
    } else {
        &what.detail
    };
    let last = line.split_whitespace().next_back();
    last.is_some_and(|w| Tok::written(w).key == t.key)
}
/// Whether money of another country is said in `s`.
fn is_foreign(s: &Sentence, lang: &Lang) -> bool {
    const HERE: &str = "reais|real|centavos|centavo";
    let sign = |t: &Tok| ["US$", "€", "£"].iter().any(|c| t.text.contains(c)) || t.text.starts_with('$');
    let money = |t: &Tok| lang.is(&t.key, lang.money) && !lang.is(&t.key, HERE);
    !lang.currency.is_empty() && s.words.iter().any(|t| sign(t) || money(t))
}
/// Whether the recogniser is sure of every word that a highlight shows: "acacha medida" is not to be read in
/// big letters. A small line that was not heard well takes the whole of it away: "~economiza | 90 reais | em
/// taxas" and "10 mil reais | em ~dívidas" say something else without theirs. Only two lines go alone, for
/// what is left says the same: the name of what took two times, and in how much time something grew or fell.
fn heard_well(d: &mut Draft, words: &[Tok], lang: &Lang) -> bool {
    /// Short words that say which way round it is.
    const WAYS: &str = "mais|menos|antes|depois|more|less|before|after|más|después";
    /// Between the words of an amount: "dois mil | e quinhentos", "meio milhão | de reais".
    const JOINS: &str = "de|do|of|por|per|a|the|o";
    let from = words.partition_point(|t| t.out.start < d.said.start - BACK);
    let to = words.partition_point(|t| t.out.start < d.said.end);
    let near = words.get(from..to).unwrap_or_default();
    let counts = |t: &Tok| t.is_number() || lang.counts(&t.key);
    let way = |t: &Tok| lang.is(&t.key, lang.turns) || lang.is(&t.key, WAYS);
    let stressed = d.stressed;
    let sure = |t: &Tok| {
        let least = match (counts(t), stressed && means(t, lang)) {
            (true, _) => SURE_NUMBER,
            (_, true) => SURE_STRESSED,
            _ => SURE,
        };
        t.sure >= least
    };
    let capitals = |t: &Tok| t.text.chars().count() > 1 && t.text.chars().all(char::is_uppercase);
    let says = |t: &Tok| means(t, lang) || way(t) || capitals(t);
    // What is said twice only has to be heard once. But another "30", "não" or "mais" is of something else, and
    // a small word is everywhere: "our sales increased" was once "our A all is increased".
    let again = |t: &Tok| {
        let one = says(t) && !counts(t) && !way(t);
        one && near.iter().any(|o| o.key == t.key && sure(o))
    };
    // "Mil" is there as "2.500", and "mil", "2.500" and "2 mil" share what it is sure of.
    let numbers = matches!(d.what.look, HighlightLook::Number | HighlightLook::Compare);
    let joins = |t: &Tok| [JOINS, lang.and].iter().any(|l| lang.is(&t.key, l)) || t.key.chars().count() < 2;
    let lost = |t: &Tok| match numbers && !lang.is(&t.key, lang.turns) {
        true => t.sure < SURE_NUMBER && (counts(t) || !joins(t)),
        false => says(t) && !sure(t),
    };
    let part = |t: &Tok| d.made_of.iter().any(|r| r.overlaps(&t.out));
    if near.iter().any(|t| part(t) && lost(t)) {
        return false;
    }
    let inside = |t: &Tok| d.said.start <= t.out.start;
    let here = near.iter().filter(|t| inside(t)).map(|t| t.key.as_str());
    let here: HashSet<&str> = here.collect();
    let missed = |t: &Tok| !sure(t) && !again(t);
    // "São 3 passos", which could have been written "três", and there they are, three of them. But the other
    // one of "três passos em três dias" may be of anything.
    let items = d.what.text.lines().count() as f64;
    let above = d.what.kicker.split_whitespace().map(Tok::written);
    let list = d.what.look == HighlightLook::List && above.filter(counts).count() == 1;
    let there = |t: &Tok| list && lang.in_words(&[t]).map(|n| n.0).or(t.key.parse().ok()) == Some(items);
    let keys = |line: &str| -> Vec<String> {
        let k = line.split_whitespace().map(|w| Tok::written(w).key);
        k.filter(|k| !k.is_empty()).collect()
    };
    // Whether a line has a word that was not heard. `beside`: it may have been said before what it is beside.
    let doubted = |line: &str, beside: bool| {
        let k = keys(line);
        let as_said = |w: &[Tok]| w.iter().map(|t| &t.key).eq(&k) && (beside || inside(&w[0]));
        let missed = |t: &Tok| missed(t) && !(beside && there(t));
        if let Some(i) = near.windows(k.len().max(1)).rposition(as_said) {
            return near[i..i + k.len()].iter().any(missed);
        }
        // Written in another way than it was said. The "30" boxes of the sentence before are not those of "30%".
        let before = |t: &Tok| beside && !here.contains(t.key.as_str()) && says(t);
        let of = |t: &Tok| k.contains(&t.key) && (inside(t) || before(t));
        near.iter().any(|t| of(t) && missed(t))
    };
    let above = !d.named && doubted(&d.what.kicker, true);
    let below = doubted(&d.what.detail, true);
    if d.what.text.lines().any(|x| doubted(x, false)) {
        return false;
    }
    let (title, look) = (keys(&d.what.kicker), d.what.look);
    // "O tempo de entrebra | 30 dias, 2 dias". Two prices without "o ~concorrente" or "a ~dívida", and what is
    // denied without "o ~erro", would say something else.
    let time = |x: &str| match &keys(x)[..] {
        [n, unit] => n.chars().all(|c| c.is_ascii_digit()) && lang.is(unit, lang.time),
        _ => false,
    };
    let times = || look == HighlightLook::Compare && d.what.text.lines().all(time);
    if above && !(is_name(&title, lang) && times()) {
        return false;
    }
    // "As vendas cresceram | 38% | entre esses meses". What did not grow so much in three months did in a year.
    let changes = |k: &String| lang.is(k, lang.rises) || lang.is(k, lang.falls);
    let grew = || {
        let last = title.iter().rev().find(|k| !lang.is_weak(k));
        last.is_some_and(changes) && !title.iter().any(|k| lang.is(k, lang.turns))
    };
    let sure_of = |k: &String| near.iter().rev().find(|t| t.key == *k).is_some_and(sure);
    let in_time = || in_time(&keys(&d.what.detail), lang).is_some_and(sure_of);
    if below && !(look == HighlightLook::Number && !above && grew() && in_time()) {
        return false;
    }
    if above {
        d.what.kicker.clear();
    }
    if below {
        d.what.detail.clear();
    }
    true
}
/// Whether a line is only a name, such as "o tempo de entrega", and nothing that somebody does or refuses.
fn is_name(line: &[String], lang: &Lang) -> bool {
    const THE: &str = "o|a|os|as|meu|minha|nosso|nossa|the|my|our|el|la|los|las|mi|nuestro|nuestra";
    const OF: &str = "de|do|da|of|del";
    match line {
        [the, _] => lang.is(the, THE),
        // "The delivery time"
        [the, _, _] => lang.is(the, "the|my|our"),
        [the, _, of, _] => lang.is(the, THE) && lang.is(of, OF),
        _ => false,
    }
}
/// The months of "em três meses", and of what that is taken for: "entre esses meses". Not of "por mês", "a cada
/// 3 meses" nor "em até 30 dias".
fn in_time<'a>(line: &'a [String], lang: &Lang) -> Option<&'a String> {
    const IN: &str = "em|entre|esses|estes|in|these|en|estos|esos";
    const UNITS: &str = "dias|semanas|meses|anos|days|weeks|months|years|días|años";
    let [small @ .., n, unit] = line else {
        return None;
    };
    let n = lang.is(n, IN) || lang.counts(n) || n.chars().all(|c| c.is_ascii_digit());
    (n && small.iter().all(|k| lang.is(k, IN)) && lang.is(unit, UNITS)).then_some(unit)
}

// ------------------------------------------------------------------------------------------- the place

/// Where a highlight may be at some moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Room {
    None,
    /// Beside what is shown.
    Panel,
    /// Over the whole picture too: there is nothing new to see on the screen.
    Any,
    /// Only over the whole picture. A slide is read from edge to edge, so a panel always hides a part of it.
    Whole,
}
/// Why a highlight cannot be shown at some moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoRoom {
    /// It would stay for longer than anybody looks at it, or the end of the recording cuts it.
    Time,
    /// Another highlight is there, or a moment away.
    Close,
    /// Something is there to be seen: a slide that has just come, a drawing, what somebody placed.
    Covers,
}
/// What is seen in a video while somebody talks, so that highlights hide none of it. Times are of the video.
pub struct Stage {
    /// What somebody put in the picture.
    placed: Vec<TimeRange>,
    /// The camera takes the whole picture.
    camera: Vec<TimeRange>,
    runs: Vec<Seen>,
    /// Where something was cut, or another clip begins.
    cuts: Vec<Us>,
}
struct Seen {
    out: TimeRange,
    filmed: bool,
    /// Whether it is known what was done on the screen, and when.
    known: bool,
    done: Vec<TimeRange>,
    slides: Vec<TimeRange>,
    drawn: Vec<TimeRange>,
}
impl Stage {
    pub fn new(p: &Project, map: &TimelineMap, telemetry: &HashMap<String, Telemetry>) -> Self {
        let plan = |t: &Take| {
            let known = TakeAnalysis {
                telemetry: telemetry.get(&t.id).cloned(),
                ..TakeAnalysis::default()
            };
            (t.id.clone(), speech::plan(t, &known, &AutoEditOptions::default()))
        };
        Self::of(
            p,
            map,
            &crate::runs::runs(p, map),
            &p.takes.iter().map(plan).collect(),
            None,
        )
    }
    /// `layouts` take the place of the automatic ones of the project.
    fn of(
        p: &Project,
        map: &TimelineMap,
        runs: &[Run],
        plans: &HashMap<Id, TakePlan>,
        layouts: Option<&[CameraSpan]>,
    ) -> Self {
        let theirs = |x: &&Overlay| {
            let bar = matches!(
                x.kind,
                OverlayKind::Redact { .. } | OverlayKind::ProgressBar { .. }
            );
            x.origin != Origin::Auto && !bar
        };
        // A logo is there from the beginning to the end, and waiting for it to leave would be not to show
        // anything.
        let passes = |r: &TimeRange| r.len() < map.duration / 10 * 9;
        let placed = (p.overlays.iter().filter(theirs)).flat_map(|x| map.shown(x));
        let placed = placed.filter(passes);
        let stays = |s: &&CameraSpan| layouts.is_none() || s.origin != Origin::Auto;
        let places = p
            .camera_spans
            .iter()
            .filter(stays)
            .chain(layouts.unwrap_or_default());
        let full = places.filter(|s| s.layout == CameraLayout::Full);
        let seen = |r: &Run| {
            let (take, plan) = (p.take(r.take)?, plans.get(r.take)?);
            let of = |v: &[TimeRange]| -> Vec<TimeRange> {
                overlapping(v, r.src)
                    .iter()
                    .filter_map(|b| Some(r.place(*b)?.out))
                    .collect()
            };
            Some(Seen {
                out: r.out,
                filmed: p.camera.enabled && take.camera.is_some(),
                known: plan.activity.known,
                done: merge_ranges(of(&plan.activity.done), 0),
                slides: of(&super::presentations(take, &plan.telemetry)),
                drawn: of(&merge_ranges(talk::drawn(take, &plan.telemetry), 0)),
            })
        };
        Self {
            placed: merge_ranges(placed.collect(), 0),
            camera: if p.camera.layout == CameraLayout::Full {
                vec![TimeRange::new(0, map.duration)]
            } else {
                merge_ranges(full.flat_map(|s| map.resolve(&s.span)).collect(), 0)
            },
            runs: runs.iter().filter_map(seen).collect(),
            cuts: (map.segments.windows(2))
                .filter(|s| s[0].take != s[1].take || s[0].src.end != s[1].src.start)
                .map(|s| s[1].out.start)
                .collect(),
        }
    }
    fn room(&self, r: &Seen, at: TimeRange) -> Room {
        /// A slide that has just come is being read, and the next one must not be missed.
        const READ: Us = 5 * SEC;
        const NEXT: Us = SEC;
        let still =
            |before: Us, after: Us| !overlaps_any(&r.done, TimeRange::new(at.start - before, at.end + after));
        if overlaps_any(&self.placed, at) || overlaps_any(&r.drawn, at) {
            Room::None
        } else if overlaps_any(&r.slides, at) {
            if still(READ, NEXT) {
                Room::Whole
            } else {
                Room::None
            }
        } else if r.filmed && overlaps_any(&self.camera, at) {
            Room::Panel
        } else if r.known && still(700 * MS, 300 * MS) {
            Room::Any
        } else {
            Room::Panel
        }
    }
    /// Whether a panel can be beside what is on the screen then.
    fn beside(&self, at: TimeRange) -> bool {
        let run = self.runs.iter().find(|r| r.out.contains(at.start));
        run.is_some_and(|r| self.room(r, at) != Room::Whole)
    }
    /// When a highlight is seen whose words are said during `said`, and whether it takes the whole picture.
    /// `parts` is when the first thing that is written comes in, and the last one. `others` are the ones that
    /// there are already.
    pub fn show(
        &self,
        said: TimeRange,
        parts: (Us, Us),
        look: HighlightLook,
        others: &[(TimeRange, bool)],
    ) -> Result<(TimeRange, bool), NoRoom> {
        let run = self
            .runs
            .iter()
            .find(|r| r.out.contains(said.start))
            .ok_or(NoRoom::Time)?;
        // What is before a cut belongs to what was said there: when the pause comes back, so does the
        // distance.
        let cut = self.cuts.partition_point(|c| *c <= said.start);
        let cut = cut.checked_sub(1).map_or(0, |i| self.cuts[i]);
        let start = (said.start - BEFORE).max(parts.0 - WAITS);
        let start = start.max(run.out.start).max(cut);
        let counts = match look {
            HighlightLook::Number => COUNTS,
            HighlightLook::Compare => COUNTS_AGAIN,
            HighlightLook::Phrase | HighlightLook::List => 0,
        };
        let end = (said.end + AFTER).max(parts.1 + counts);
        let long = (end - start).max(SHORTEST);
        // The end of the recording cuts it: what is left must still be read.
        let at = TimeRange::new(start, (start + long).min(run.out.end));
        let longest = if look == HighlightLook::List {
            LONGEST_LIST
        } else {
            LONGEST
        };
        let seen = said.end.max(parts.1 + counts - SEC);
        if long > longest || at.len() < SHORTEST.min(long) - 600 * MS || at.end < seen {
            return Err(NoRoom::Time);
        }
        let near = TimeRange::new(at.start - APART, at.end + APART);
        if others
            .iter()
            .any(|x| x.0.overlaps(&near) || (x.0.start - at.start).abs() < EVERY)
        {
            return Err(NoRoom::Close);
        }
        let alone = others
            .iter()
            .all(|x| !x.1 || (x.0.start - at.start).abs() >= WHOLE_EVERY);
        match self.room(run, at) {
            Room::None => Err(NoRoom::Covers),
            Room::Whole if !alone => Err(NoRoom::Close),
            Room::Panel => Ok((at, false)),
            Room::Any | Room::Whole => Ok((at, alone)),
        }
    }
}

// ------------------------------------------------------------------------------------------ the choice

/// The best drafts, with room between them and the highlights that stay. In order.
fn choose<'a>(
    mut all: Vec<(&'a Run<'a>, Draft)>,
    map: &TimelineMap,
    stage: &Stage,
    stay: &[(TimeRange, &Highlight)],
) -> Vec<(&'a Run<'a>, Draft, TimeRange)> {
    let mut others: Vec<(TimeRange, bool)> = stay.iter().map(|x| (x.0, x.1.full)).collect();
    all.retain(|(_, d)| d.score >= LEAST);
    // The strongest ones are the first to choose.
    let first = |a: &Draft, b: &Draft| b.score.total_cmp(&a.score).then(a.said.start.cmp(&b.said.start));
    all.sort_by(|a, b| first(&a.1, &b.1));
    let mut v: Vec<(&Run, Draft, TimeRange)> = vec![];
    for (r, mut d) in all {
        let same = |at: Us, h: &Highlight| {
            let plain = |h: &Highlight| h.text.replace('*', "").to_lowercase();
            (at - d.said.start).abs() < AGAIN && plain(h) == plain(&d.what)
        };
        if v.iter().any(|x| same(x.1.said.start, &x.1.what)) || stay.iter().any(|x| same(x.0.start, x.1)) {
            continue;
        }
        let part = |b: Option<&Us>| b.and_then(|b| r.to_timeline(*b)).unwrap_or(d.said.start);
        let parts = (part(d.beats.iter().min()), part(d.beats.iter().max()));
        let Ok((at, mut full)) = stage.show(d.said, parts, d.what.look, &others) else {
            continue;
        };
        if full && d.looks {
            if !stage.beside(at) {
                continue;
            }
            full = false;
        }
        // A part of the recording that is there twice shows its highlights where it is first shown.
        let first = map.source_to_timeline_or_next(r.take, r.to_source(at.start));
        if first.is_none_or(|t| (t - at.start).abs() > BEFORE) {
            continue;
        }
        d.what.full = full;
        others.push((at, full));
        v.push((r, d, at));
    }
    v.sort_by_key(|x| x.2.start);
    v
}

/// The main points of a video. `layouts` are the automatic ones of the camera.
pub(super) fn highlights(
    p: &Project,
    map: &TimelineMap,
    runs: &[Run],
    (plans, analyses): (&HashMap<Id, TakePlan>, &HashMap<String, TakeAnalysis>),
    layouts: &[CameraSpan],
    o: &AutoEditOptions,
) -> Vec<Overlay> {
    if !o.highlights {
        return vec![];
    }
    let mut all = vec![];
    for (i, r) in runs.iter().enumerate() {
        let (Some(take), Some(plan)) = (p.take(r.take), plans.get(r.take)) else {
            continue;
        };
        let Some(lang) = take.transcript.as_ref().and_then(|t| lexicon::of(&t.lang)) else {
            continue;
        };
        let levels = analyses.get(r.take).and_then(|a| a.levels.as_ref());
        let offset = take
            .mic
            .as_ref()
            .map_or(0, |m| m.offset.clamp(-take.duration, take.duration));
        let of_run = or_nothing(|| {
            let words = words_of(r, &plan.said, levels.map(|l| (l, offset)), lang);
            drafts(&words, plan, lang, i == 0)
        });
        all.extend(of_run.into_iter().map(|d| (r, d)));
    }
    // The ones of the person and of the AI model stay.
    let theirs = p.overlays.iter().filter(|x| x.origin != Origin::Auto);
    let stay: Vec<(TimeRange, &Highlight)> = theirs
        .filter_map(|x| match &x.kind {
            OverlayKind::Highlight(h) => Some((*map.shown(x).first()?, h)),
            _ => None,
        })
        .collect();
    let stage = Stage::of(p, map, runs, plans, Some(layouts));
    let chosen = choose(all, map, &stage, &stay);
    let overlay = |(r, d, at): (&Run, Draft, TimeRange)| {
        let start = r.to_source(at.start);
        Overlay {
            span: Span::take_point(r.take, start, at.len()),
            kind: OverlayKind::Highlight(Highlight {
                beats: d.beats.iter().map(|b| b - start).collect(),
                ..d.what
            }),
            origin: Origin::Auto,
            ..Overlay::default()
        }
    };
    chosen.into_iter().map(overlay).collect()
}
