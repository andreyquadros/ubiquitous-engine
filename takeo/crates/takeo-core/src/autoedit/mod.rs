//! The automatic edit: turns a raw take into a finished video, with no AI and no network. What an AI model adds
//! (titles, chapters, better cuts) arrives as `ops::EditOp` on top of this result.
//!
//! Order matters: words and pauses are cut first, then the timeline is measured, and only then the zooms and the
//! camera are placed, because how long something stays on screen is what the viewer perceives.

mod speech;
#[cfg(test)]
mod tests;
mod zoom;

pub(crate) use speech::ends_sentence;
pub use speech::levels_from_pcm;

use crate::model::*;
use crate::runs::{runs, Run};
use crate::telemetry::Telemetry;
use crate::time::{merge_ranges, TimeRange, Us, MS, SEC};
use crate::timeline::TimelineMap;
use serde::{Deserialize, Serialize};
use speech::{covered, overlaps_any, subtract, TakePlan};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoEditOptions {
    pub cut_silences: bool,
    /// Pauses longer than this are shortened.
    pub min_silence: Us,
    /// Breath kept on each side of speech.
    pub padding: Us,
    pub remove_fillers: bool,
    /// Removes the first attempts of a sentence that was started again.
    pub remove_retakes: bool,
    /// Stretches without speech and with little screen activity play at this speed (1 = off).
    pub idle_speed: f64,
    pub zooms: bool,
    pub zoom_scale: f32,
    pub captions: bool,
    pub opening_card: bool,
    pub closing_card: bool,
    pub camera_layouts: bool,
    /// The recording takes the whole canvas while a slide show or a player covered the display.
    pub full_screen: bool,
    pub music: bool,
}
impl Default for AutoEditOptions {
    fn default() -> Self {
        Self {
            cut_silences: true,
            min_silence: 700 * MS,
            padding: 140 * MS,
            remove_fillers: true,
            remove_retakes: true,
            idle_speed: 4.0,
            zooms: true,
            zoom_scale: 1.8,
            captions: true,
            opening_card: true,
            closing_card: false,
            camera_layouts: true,
            full_screen: true,
            music: false,
        }
    }
}

/// Speech level over time, computed by `takeo-media`: one RMS value in dBFS every `hop`. The first value is the
/// first sample of the microphone's file; `auto_edit` applies the `MediaRef::offset` of the track.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LevelTrack {
    pub hop: Us,
    pub db: Vec<f32>,
    /// Voice probability 0..1 per hop; empty when it was not computed.
    pub voice: Vec<f32>,
}
impl LevelTrack {
    pub const HOP: Us = 10 * MS;
}

/// What the analysis found about one take.
#[derive(Debug, Clone, Default)]
pub struct TakeAnalysis {
    pub telemetry: Option<Telemetry>,
    pub levels: Option<LevelTrack>,
}

/// What was done, to show to the person ("3 min 12 s removidos").
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AutoEditReport {
    /// Recorded material on the timeline, without cuts and at normal speed. Cards do not count.
    pub original: Us,
    /// What it lasts now. Cards do not count.
    pub edited: Us,
    pub silences_cut: usize,
    pub fillers_cut: usize,
    pub retakes_cut: usize,
    pub sped_up: usize,
    pub zooms: usize,
    /// What was deliberately left undone and why, ready to show.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Above this share of a clip the analysis is more likely wrong than the person.
const MAX_CUT_PERCENT: Us = 75;
/// Left over after subtracting what the person decided, a fast-forward shorter than this is not worth it.
const MIN_SPEED_REST: Us = SEC;
/// The bed that `takeo-media` generates.
pub const MUSIC_BED: &str = "builtin:calm";

/// Idempotent: replaces what an earlier automatic edit made (`Origin::Auto`) and keeps manual elements.
/// `analyses` is keyed by take id.
pub fn auto_edit(
    project: &mut Project,
    analyses: &HashMap<String, TakeAnalysis>,
    opts: &AutoEditOptions,
) -> AutoEditReport {
    let mut report = AutoEditReport::default();
    let nothing = TakeAnalysis::default();
    let plans: HashMap<Id, TakePlan> = project
        .takes
        .iter()
        .filter(|t| project.clips.iter().any(|c| c.take_id() == Some(&t.id)))
        .map(|t| {
            let a = analyses.get(&t.id).unwrap_or(&nothing);
            (t.id.clone(), speech::plan(t, a, opts))
        })
        .collect();
    for t in &project.takes {
        if let Some(w) = plans.get(&t.id).and_then(|p| p.warning) {
            warn(&mut report, w);
        }
    }
    for clip in &mut project.clips {
        let Some(take) = clip.take_id() else { continue };
        report.original += clip.range.len();
        let Some(plan) = plans.get(take) else { continue };
        edit_clip(clip, plan, opts, &mut report);
    }
    put_cards(project, opts);

    let map = TimelineMap::new(project);
    let runs = runs(project, &map);
    let layouts = camera_layouts(project, &map, &runs, &plans, opts);
    let zooms = zoom::plan(project, &map, &runs, &plans, &layouts, opts);
    let music = music_bed(project, &map, opts);
    report.edited = runs.iter().map(|r| r.out.len()).sum();
    report.zooms = zooms.len();

    replace_auto(&mut project.camera_spans, layouts, |s| (&mut s.id, s.origin));
    let full = full_spans(project, analyses, opts);
    replace_auto(&mut project.full_spans, full, |s| (&mut s.id, s.origin));
    let drawn = drawings(project, analyses);
    replace_auto(&mut project.overlays, drawn, |o| (&mut o.id, o.origin));
    replace_auto(&mut project.zooms, zooms, |z| (&mut z.id, z.origin));
    replace_auto(&mut project.music, music, |m| (&mut m.id, m.origin));
    project.captions.enabled = opts.captions;
    report
}

/// Edits only a recording that was added at the end: everything else stays exactly as the person left it.
pub fn edit_added(
    project: &mut Project,
    take: &str,
    analyses: &HashMap<String, TakeAnalysis>,
    opts: &AutoEditOptions,
) -> AutoEditReport {
    let mine = |c: &Clip| c.take_id().is_some_and(|t| t == take);
    let mut part = Project {
        takes: project.takes.iter().filter(|t| t.id == take).cloned().collect(),
        clips: project.clips.iter().filter(|c| mine(c)).cloned().collect(),
        camera_spans: vec![],
        full_spans: vec![],
        zooms: vec![],
        overlays: vec![],
        music: vec![],
        chapters: vec![],
        ..project.clone()
    };
    let opts = AutoEditOptions {
        opening_card: false,
        closing_card: false,
        music: false,
        ..opts.clone()
    };
    let report = auto_edit(&mut part, analyses, &opts);
    for new in part.clips {
        if let Some(old) = project.clips.iter_mut().find(|c| c.id == new.id) {
            *old = new;
        }
    }
    project.camera_spans.append(&mut part.camera_spans);
    project.full_spans.append(&mut part.full_spans);
    project.zooms.append(&mut part.zooms);
    project.overlays.append(&mut part.overlays);
    // The end is after the new recording now.
    let before = project.clips.iter().rposition(|c| !mine(c));
    if let Some(i) = before.filter(|i| project.clips[*i].id == card_id(CLOSING, &project.clips[*i])) {
        let closing = project.clips.remove(i);
        project.clips.push(closing);
    }
    report
}

fn warn(report: &mut AutoEditReport, w: &str) {
    if !report.warnings.iter().any(|x| x == w) {
        report.warnings.push(w.to_string());
    }
}

/// Swaps the automatic elements of a list. One that comes out exactly as before keeps its id: running the edit
/// twice gives the same document, and the selection in the interface survives.
fn replace_auto<T: PartialEq>(list: &mut Vec<T>, new: Vec<T>, parts: fn(&mut T) -> (&mut Id, Origin)) {
    // Ids are set aside so that the rest can be compared.
    let (mut ids, mut old, mut out) = (vec![], vec![], vec![]);
    for mut x in std::mem::take(list) {
        let (id, origin) = parts(&mut x);
        if origin == Origin::Auto {
            ids.push(std::mem::take(id));
            old.push(x);
        } else {
            out.push(x);
        }
    }
    let mut at = 0;
    for mut x in new {
        let fresh = std::mem::take(parts(&mut x).0);
        // Both lists are in order, so the match is almost always the next one.
        let same = (at..old.len()).chain(0..at).find(|i| old[*i] == x);
        let id = match same {
            Some(i) => {
                at = i + 1;
                std::mem::take(&mut ids[i])
            }
            None => String::new(),
        };
        *parts(&mut x).0 = if id.is_empty() { fresh } else { id };
        out.push(x);
    }
    *list = out;
}

// ------------------------------------------------------------------------------------ cuts and speed

fn edit_clip(clip: &mut Clip, plan: &TakePlan, o: &AutoEditOptions, report: &mut AutoEditReport) {
    let whole = clip.range;
    let mut before: HashMap<(TimeRange, CutReason), Id> = HashMap::new();
    clip.cuts.retain(|c| {
        let stays = c.dismissed || c.reason.origin() != Origin::Auto;
        if !stays {
            before.insert((c.range, c.reason), c.id.clone());
        }
        stays
    });
    clip.speeds.retain(|s| s.origin != Origin::Auto);

    let ranges = |dismissed: bool| {
        merge_ranges(
            clip.cuts
                .iter()
                .filter(|c| c.dismissed == dismissed)
                .map(|c| c.range)
                .collect(),
            0,
        )
    };
    let (gone, brought_back) = (ranges(false), ranges(true));
    let mut cuts: Vec<(TimeRange, CutReason)> = plan
        .cuts
        .iter()
        .filter_map(|(r, why)| Some((r.intersect(&whole)?, *why)))
        .flat_map(|(r, why)| {
            // What the person brought back stays, and with it the rest of a pause that was mostly brought back.
            let rest = if covered(&brought_back, r) * 2 >= r.len() {
                vec![]
            } else {
                subtract(r, &brought_back)
            };
            rest.into_iter().map(move |r| (r, why))
        })
        .filter(|(r, why)| r.len() >= speech::least(*why) && covered(&gone, *r) < r.len())
        .collect();
    let left = whole.len() - covered(&gone, whole);
    let removed: Us = cuts.iter().map(|(r, _)| r.len() - covered(&gone, *r)).sum();
    let refused = removed * 100 > left * MAX_CUT_PERCENT;
    if refused {
        cuts.clear();
        warn(
            report,
            "Mais de 75% de um trecho seria removido por falta de fala: nenhum corte automático foi feito nele.",
        );
    }
    for (_, why) in &cuts {
        match why {
            CutReason::Filler => report.fillers_cut += 1,
            CutReason::Retake => report.retakes_cut += 1,
            _ => report.silences_cut += 1,
        }
    }

    if let Some(speed) = speech::usable_speed(o.idle_speed) {
        let mut fast = plan.busy.clone();
        if refused || !o.cut_silences || plan.speech.is_empty() {
            fast.extend(plan.quiet.iter().filter(|r| r.len() >= speech::MIN_SPEED_SPAN));
        }
        let mut not = gone.clone();
        not.extend(&brought_back);
        not.extend(clip.speeds.iter().map(|s| s.range));
        not.extend(cuts.iter().map(|c| c.0));
        let not = merge_ranges(not, 0);
        for r in merge_ranges(fast, 0) {
            let Some(r) = r.intersect(&whole) else { continue };
            for range in subtract(r, &not)
                .into_iter()
                .filter(|r| r.len() >= MIN_SPEED_REST)
            {
                report.sped_up += 1;
                clip.speeds.push(SpeedSpan {
                    range,
                    speed,
                    origin: Origin::Auto,
                });
            }
        }
    }
    clip.cuts.extend(cuts.into_iter().map(|(range, reason)| {
        let mut c = Cut::new(range.start, range.end, reason);
        if let Some(id) = before.remove(&(range, reason)) {
            c.id = id;
        }
        c
    }));
    clip.cuts.sort_by_key(|c| c.range.start);
}

// --------------------------------------------------------------------------------------------- cards

const OPENING: &str = "auto-opening-";
const CLOSING: &str = "auto-closing-";
/// From the opening card to the recording.
const CARD_TRANSITION: Transition = Transition {
    kind: TransitionKind::Crossfade,
    duration: 450 * MS,
};

/// A clip has no `origin`, so the id of an automatic card carries a fingerprint of its content: while it still
/// matches nobody touched the card and it can be replaced; once the person edits it, it is theirs.
fn card_id(prefix: &str, c: &Clip) -> Id {
    let text = serde_json::to_string(&(&c.source, &c.range, &c.transition, &c.volume)).unwrap_or_default();
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    });
    format!("{prefix}{hash:016x}")
}
fn is_card(c: Option<&Clip>) -> bool {
    c.is_some_and(|c| c.take_id().is_none())
}

fn put_cards(p: &mut Project, o: &AutoEditOptions) {
    if !p.clips.iter().any(|c| c.take_id().is_some()) {
        return;
    }
    let had_opening = p
        .clips
        .first()
        .is_some_and(|c| c.id == card_id(OPENING, c))
        .then(|| p.clips.remove(0))
        .is_some();
    if p.clips.last().is_some_and(|c| c.id == card_id(CLOSING, c)) {
        p.clips.pop();
    }
    let kept = |p: &Project, prefix: &str| p.clips.iter().any(|c| c.id.starts_with(prefix));
    let title = title_of(p);

    let opening = title
        .as_ref()
        .filter(|_| o.opening_card && !is_card(p.clips.first()) && !kept(p, OPENING));
    if let Some(next) = p.clips.first_mut() {
        match opening {
            // Only when the card is new: a transition the person removed must not come back.
            Some(_) if !had_opening && next.transition.is_none() => next.transition = Some(CARD_TRANSITION),
            None if had_opening && next.transition == Some(CARD_TRANSITION) => next.transition = None,
            _ => {}
        }
    }
    let brand = one_line(&p.brand.name);
    if let Some(title) = opening {
        let card = Card {
            template: CardTemplate::Rise,
            title: title.clone(),
            kicker: brand.clone(),
            ..Default::default()
        };
        let mut c = Clip::card(card, reading_time(title));
        c.id = card_id(OPENING, &c);
        p.clips.insert(0, c);
    }
    if o.closing_card && !is_card(p.clips.last()) && !kept(p, CLOSING) {
        let (first, second) = if brand.is_empty() {
            (title.unwrap_or_default(), String::new())
        } else {
            (brand, title.unwrap_or_default())
        };
        if !first.is_empty() {
            let time = reading_time(&format!("{first}{second}"));
            let mut c = Clip::card(
                Card {
                    template: CardTemplate::Minimal,
                    title: first,
                    subtitle: second,
                    ..Default::default()
                },
                time,
            );
            c.transition = Some(CARD_TRANSITION);
            c.id = card_id(CLOSING, &c);
            p.clips.push(c);
        }
    }
}
/// Only what the person (or the AI director) wrote. A project nobody named has no title to show.
fn title_of(p: &Project) -> Option<String> {
    [&p.meta.title, &p.name]
        .into_iter()
        .map(|t| one_line(t))
        .find(|t| !t.is_empty() && *t != "Sem título")
}
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn reading_time(text: &str) -> Us {
    let letters = text.chars().take(200).count() as Us;
    (1800 * MS + letters * 50 * MS).clamp(2500 * MS, 5 * SEC)
}

// ----------------------------------------------------------------------- presentation and whiteboard

/// A window that covers the display for less than this is passing by.
const MIN_PRESENTATION: Us = 2 * SEC;

fn full_spans(p: &Project, analyses: &HashMap<String, TakeAnalysis>, o: &AutoEditOptions) -> Vec<FullSpan> {
    if !o.full_screen {
        return vec![];
    }
    let mut out = vec![];
    for t in &p.takes {
        let Some(tel) = analyses.get(&t.id).and_then(|a| a.telemetry.as_ref()) else {
            continue;
        };
        let mut changes = tel.fullscreen.clone();
        changes.sort_by_key(|c| c.t);
        let mut since = None;
        let mut found = vec![];
        for c in changes {
            match (c.on, since) {
                (true, None) => since = Some(c.t.clamp(0, t.duration)),
                (false, Some(s)) => {
                    found.push(TimeRange::new(s, c.t.clamp(s, t.duration)));
                    since = None;
                }
                _ => {}
            }
        }
        found.extend(since.map(|s| TimeRange::new(s, t.duration)));
        // Leaving the slides for a second must not make the picture shrink and grow again.
        for r in merge_ranges(found, MIN_PRESENTATION) {
            let span = Span::take(&t.id, r.start, r.end);
            let theirs = p
                .full_spans
                .iter()
                .any(|f| f.origin != Origin::Auto && same_moment(&f.span, &span));
            if r.len() >= MIN_PRESENTATION && !theirs {
                out.push(FullSpan {
                    id: new_id("full"),
                    span,
                    camera: true,
                    origin: Origin::Auto,
                });
            }
        }
    }
    out
}

/// What was drawn during the takes. A drawing the person already changed is theirs and is not added again.
fn drawings(p: &Project, analyses: &HashMap<String, TakeAnalysis>) -> Vec<Overlay> {
    let mut out = vec![];
    for t in &p.takes {
        let Some(tel) = analyses.get(&t.id).and_then(|a| a.telemetry.as_ref()) else {
            continue;
        };
        out.extend(
            crate::ink::overlays(&t.id, t.duration, &speech::clean(tel, t.duration))
                .into_iter()
                .filter(|new| {
                    !p.overlays.iter().any(|o| {
                        o.origin != Origin::Auto
                            && std::mem::discriminant(&o.kind) == std::mem::discriminant(&new.kind)
                            && same_moment(&o.span, &new.span)
                    })
                }),
        );
    }
    out
}

fn same_moment(a: &Span, b: &Span) -> bool {
    a.anchor == b.anchor && a.range().intersect(&b.range()).is_some_and(|r| !r.is_empty())
}

// -------------------------------------------------------------------------------------------- camera

/// Shorter than this, going full screen and back is only agitation.
const MIN_FULL: Us = 2500 * MS;
/// Someone may talk for minutes over a slide without touching the mouse, and the slide must be seen.
const MAX_FULL: Us = 15 * SEC;

/// The camera fills the screen while the person says hello and goodbye, and goes back to its corner for as long
/// as something happens on the screen. Without telemetry there is no way to know, and nothing changes.
fn camera_layouts(
    p: &Project,
    map: &TimelineMap,
    runs: &[Run],
    plans: &HashMap<Id, TakePlan>,
    o: &AutoEditOptions,
) -> Vec<CameraSpan> {
    let corner = matches!(
        p.camera.layout,
        CameraLayout::Corner { .. } | CameraLayout::Free { .. }
    );
    if !o.camera_layouts || !p.camera.enabled || !corner {
        return vec![];
    }
    let theirs = merge_ranges(
        p.camera_spans
            .iter()
            .filter(|s| s.origin != Origin::Auto)
            .flat_map(|s| map.resolve(&s.span))
            .collect(),
        0,
    );
    let planned = |r: &Run| {
        p.take(r.take)
            .filter(|t| t.camera.is_some())
            .and_then(|_| plans.get(r.take))
            .filter(|t| t.activity.known && !t.speech.is_empty())
    };
    let mut found: Vec<(usize, TimeRange)> = vec![];
    if let Some(r) = runs.first() {
        found.extend(planned(r).and_then(|t| greeting(r, t)).map(|s| (0, s)));
    }
    if let Some(r) = runs.last() {
        found.extend(
            planned(r)
                .and_then(|t| farewell(r, t))
                .map(|s| (runs.len() - 1, s)),
        );
    }
    if let [(a, x), (b, y)] = found[..] {
        let apart = runs[a]
            .place(TimeRange::new(x.end, y.start))
            .map_or(0, |p| p.out.len());
        // Back to the corner for a moment only: stay with the person.
        if a == b && apart < 4 * SEC {
            found = vec![(a, TimeRange::new(x.start, y.end.max(x.end)))];
        }
    }
    found
        .into_iter()
        .filter(|(i, s)| {
            runs[*i]
                .place(*s)
                .is_some_and(|p| p.out.len() >= MIN_FULL && !overlaps_any(&theirs, p.out))
        })
        .map(|(i, s)| CameraSpan {
            id: new_id("camera"),
            span: Span::take(runs[i].take, s.start, s.end),
            layout: CameraLayout::Full,
            origin: Origin::Auto,
        })
        .collect()
}
/// Most of what is left of the stretch is speech.
fn is_talk(r: &Run, t: &TakePlan, s: TimeRange) -> bool {
    r.place(s).is_some_and(|p| covered(&t.speech, s) * 2 >= p.kept)
}
fn greeting(r: &Run, t: &TakePlan) -> Option<TimeRange> {
    let from = r.src.start;
    let next = t.activity.any.partition_point(|a| a.end <= from);
    let until = t
        .activity
        .any
        .get(next)
        .map_or(r.src.end, |a| (a.start - 300 * MS).min(r.src.end));
    let full = r.place(TimeRange::new(from, until))?;
    let until = if full.out.len() > MAX_FULL {
        // Changing layout between two sentences looks deliberate.
        let limit = r.to_source(full.out.start + MAX_FULL);
        let earliest = r.to_source(full.out.start + MAX_FULL / 3);
        let ends = &t.sentence_ends;
        ends[..ends.partition_point(|e| *e <= limit)]
            .last()
            .copied()
            .filter(|e| *e >= earliest)
            .unwrap_or(limit)
    } else {
        until
    };
    let s = TimeRange::new(from, until);
    (!s.is_empty() && is_talk(r, t, s)).then_some(s)
}
fn farewell(r: &Run, t: &TakePlan) -> Option<TimeRange> {
    // The hand that reaches for the stop button after the last word does not count.
    let before_end = t.speech.partition_point(|s| s.start < r.src.end);
    let last_word = t.speech[..before_end].last()?.end.min(r.src.end);
    let busy = t.activity.any.partition_point(|a| a.start < last_word);
    let mut from = t.activity.any[..busy]
        .last()
        .map_or(r.src.start, |a| (a.end + 700 * MS).max(r.src.start));
    let full = r.place(TimeRange::new(from, r.src.end))?;
    if full.out.len() > MAX_FULL {
        from = r.to_source(full.out.end - MAX_FULL);
    }
    let next = t.speech.partition_point(|s| s.start < from);
    if from > r.src.start {
        from = t.speech.get(next)?.start;
    }
    let s = TimeRange::new(from, r.src.end);
    (!s.is_empty() && is_talk(r, t, s)).then_some(s)
}

// --------------------------------------------------------------------------------------------- music

fn music_bed(p: &Project, map: &TimelineMap, o: &AutoEditOptions) -> Vec<MusicTrack> {
    if !o.music || map.duration <= 0 || p.music.iter().any(|m| m.origin != Origin::Auto) {
        return vec![];
    }
    vec![MusicTrack {
        path: MUSIC_BED.into(),
        span: Span::timeline(0, map.duration),
        origin: Origin::Auto,
        ..Default::default()
    }]
}
