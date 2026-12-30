//! The main points of what is said, found without an AI model: numbers, a change from one value to another,
//! "it is not this, it is that", what is announced as important, steps, and short sentences said with force.
//! Each one becomes an animated highlight with few words, that come in when they are said.
//!
//! People speak in half sentences, joke, correct themselves and read aloud numbers that mean nothing to who
//! watches. A wrong highlight costs more than several that are missing, so what is in doubt is left out.

mod find;
mod icons;
mod lexicon;
mod lists;
mod numbers;
mod private;
mod quantity;
mod reword;
#[cfg(test)]
mod tests;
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
use std::collections::HashMap;
use std::ops::Range;
use words::{depends, say_marking, sentences, strongest, taken_back, words_of, Sentence, Tok};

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

/// A highlight that was not chosen yet.
#[derive(Debug, Clone)]
struct Draft {
    score: f32,
    what: Highlight,
    /// When each part is said, in the recording.
    beats: Vec<Us>,
    /// From its first word to the last one, in the video.
    said: TimeRange,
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
            score: score + 0.9 * s.force - s.doubt(&at) - 2.5 * s.busy,
            what,
            beats,
            said: TimeRange::new(s.words[at.start].out.start, s.words[at.end - 1].out.end),
        }
    }
}
/// Words as they were said.
fn phrase(score: f32, s: &Sentence, at: Range<usize>, kicker: &str, icon: &str, lang: &Lang) -> Draft {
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
            icons::about(words)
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
    for (i, s) in all.iter().enumerate() {
        let next = all.get(i + 1);
        find::announced(s, next, lang, &mut v);
        find::contrast(s, next, lang, &mut v);
        numbers::numbers(s, lang, &mut v);
        lists::lists(s, next, lang, &mut v);
        lists::sequence(s, lang, &mut v);
        lists::asked(s, lang, &mut v);
        find::denied(s, lang, &mut v);
        find::repeated(s, lang, &mut v);
        find::forceful(s, lang, &mut v);
    }
    lists::steps(&all, lang, &mut v);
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
    never.extend(taken_back(words, lang));
    v.retain(|d| !never.iter().any(|r| r.overlaps(&d.said)));
    v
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
        // What is before a cut belongs to what was said there: when the pause comes back, so does the distance.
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
        let Ok((at, full)) = stage.show(d.said, parts, d.what.look, &others) else {
            continue;
        };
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
        let words = words_of(r, &plan.said, levels.map(|l| (l, offset)));
        all.extend(drafts(&words, plan, lang, i == 0).into_iter().map(|d| (r, d)));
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
