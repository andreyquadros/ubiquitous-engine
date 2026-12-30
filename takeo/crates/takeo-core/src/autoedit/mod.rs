//! The automatic edit: turns a raw take into a finished video, with no AI and no network. What an AI model adds
//! (titles, chapters, better cuts) arrives as `ops::EditOp` on top of this result.
//!
//! Order matters: words and pauses are cut first, then the timeline is measured, and only then the zooms and the
//! camera are placed, because how long something stays on screen is what the viewer perceives.

mod peaks;
mod speech;
mod talk;
#[cfg(test)]
mod tests;
mod zoom;

pub(crate) use peaks::reword;
pub use peaks::{numbers_were_said, tell_secrets, tells_a_secret, NoRoom, Stage};
pub(crate) use speech::ends_sentence;
pub use speech::levels_from_pcm;
pub use talk::{still_stretches, uncover};

use crate::model::*;
use crate::runs::{runs, Run};
use crate::scene::SceneContext;
use crate::telemetry::Telemetry;
use crate::time::{merge_ranges, subtract_ranges, TimeRange, Us, MS, SEC};
use crate::timeline::{keep_music, TimelineMap};
use serde::{Deserialize, Serialize};
use speech::{covered, overlaps_any, subtract, TakePlan, Warning};
use std::collections::HashMap;
use std::sync::Arc;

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
    /// The camera takes the whole picture while the person only talks: nothing is done on the screen for at least
    /// `talk_after`. Part of `camera_layouts`.
    pub talk_full: bool,
    pub talk_after: Us,
    /// The recording takes the whole canvas while a slide show or a player covered the display.
    pub full_screen: bool,
    /// The main points of what is said, as animated words, numbers and lists.
    pub highlights: bool,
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
            talk_full: true,
            talk_after: 8 * SEC,
            full_screen: true,
            highlights: true,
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
    /// Level of what the computer was playing (`Take::system`), `offset` not applied either.
    pub system: Option<LevelTrack>,
    /// When the screen is to be seen although nobody touched anything: there was something new on it (a page that has
    /// just come, a video, a program at work, a text being written), or nobody in the camera. In take time.
    pub moving: Vec<TimeRange>,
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
    /// Moments at which the camera takes the whole picture.
    #[serde(default)]
    pub camera: usize,
    /// Main points that became an animation.
    #[serde(default)]
    pub highlights: usize,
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
    let several = project.takes.len() > 1;
    edit(project, analyses, opts, several)
}
/// `several`: a warning about one recording says which.
fn edit(
    project: &mut Project,
    analyses: &HashMap<String, TakeAnalysis>,
    opts: &AutoEditOptions,
    several: bool,
) -> AutoEditReport {
    let mut report = AutoEditReport::default();
    let before = TimelineMap::new(project).duration;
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
            let name = Some(t.name.as_str()).filter(|n| several && !n.is_empty());
            warn(&mut report, &about_the_microphone(w, name));
        }
    }
    for clip in &mut project.clips {
        let Some(take) = clip.take_id() else { continue };
        report.original += clip.range.len();
        let Some(plan) = plans.get(take) else { continue };
        edit_clip(clip, plan, opts, &mut report);
    }
    put_cards(project, opts);
    // Whoever switches them off wants none that nobody made by hand, and the AI is told not to look at them. The
    // camera is not to be planned around them either.
    if !opts.highlights {
        let highlight = |o: &Overlay| matches!(o.kind, OverlayKind::Highlight(_));
        project
            .overlays
            .retain(|o| o.origin == Origin::Manual || !highlight(o));
    }
    if !opts.zooms {
        project.zooms.retain(|z| z.origin == Origin::Manual);
    }

    let map = TimelineMap::new(project);
    keep_music(&mut project.music, before, map.duration);
    let runs = runs(project, &map);
    let mut layouts = once_filmed(project, &map, camera_layouts(project, &map, &runs, &plans, opts));
    report.camera = layouts.len();
    let zooms = zoom::plan(project, &map, &runs, &plans, &layouts, opts);
    let full = full_spans(project, analyses, opts);
    let aside = steps_aside(project, &map, &runs, &plans, (&layouts, &zooms, &full), opts);
    layouts.extend(once_filmed(project, &map, aside));
    let highlights = peaks::highlights(project, &map, &runs, (&plans, analyses), &layouts, opts);
    report.highlights = highlights.len();
    let drawn = [drawings(project, analyses), highlights].concat();
    let music = music_bed(project, &map, opts);
    report.edited = runs.iter().map(|r| r.out.len()).sum();
    report.zooms = zooms.len();

    replace_auto(&mut project.camera_spans, layouts, |s| (&mut s.id, s.origin));
    replace_auto(&mut project.full_spans, full, |s| (&mut s.id, s.origin));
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
    let report = edit(&mut part, analyses, &opts, project.takes.len() > 1);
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

fn about_the_microphone(w: Warning, recording: Option<&str>) -> String {
    match (w, recording) {
        (Warning::Silent, None) => "O microfone não captou nenhum som: ele podia estar mudo.".into(),
        (Warning::Silent, Some(r)) => {
            format!("O microfone não captou nenhum som em “{r}”: ele podia estar mudo.")
        }
        (Warning::OnlyNoise, None) => {
            "O microfone só captou ruído, nenhuma voz: talvez não fosse o microfone certo.".into()
        }
        (Warning::OnlyNoise, Some(r)) => {
            format!("O microfone só captou ruído em “{r}”, nenhuma voz: talvez não fosse o microfone certo.")
        }
        (Warning::Unclear, _) => {
            "O som do microfone não permite distinguir voz de ruído: nenhuma pausa foi cortada.".into()
        }
    }
}

/// Swaps the automatic elements of a list. One that comes out exactly as before keeps its id: running the edit
/// twice gives the same document, and the selection in the interface survives. They come first, because the last of a
/// list goes over the others, and that is for what somebody placed.
fn replace_auto<T: PartialEq>(list: &mut Vec<T>, new: Vec<T>, parts: fn(&mut T) -> (&mut Id, Origin)) {
    // Ids are set aside so that the rest can be compared.
    let (mut ids, mut old, mut placed) = (vec![], vec![], vec![]);
    for mut x in std::mem::take(list) {
        let (id, origin) = parts(&mut x);
        if origin == Origin::Auto {
            ids.push(std::mem::take(id));
            old.push(x);
        } else {
            placed.push(x);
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
        list.push(x);
    }
    list.append(&mut placed);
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
    // Nothing goes from before the microphone, so that is not a part of it.
    let heard = TimeRange::new(whole.start.max(plan.unheard).min(whole.end), whole.end);
    let left = heard.len() - covered(&gone, heard);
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
/// One that the AI wrote: it stays when the edit runs again without the AI.
const AI_OPENING: &str = "auto-opening-ai-";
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
fn signed_by_ai(c: &Clip) -> bool {
    c.id == card_id(AI_OPENING, c)
}
/// Whether nobody changed this opening since the automatic edit or the AI wrote it.
pub fn untouched_opening(c: &Clip) -> bool {
    c.id == card_id(OPENING, c) || signed_by_ai(c)
}
/// Marks an opening as written by the AI.
pub fn sign_opening(c: &mut Clip) {
    c.id = card_id(AI_OPENING, c);
}
/// Whether the AI may write the opening: one that the person changed, or moved, is theirs.
pub fn opening_is_free(p: &Project) -> bool {
    match p.clips.first() {
        Some(c) if c.take_id().is_none() => untouched_opening(c),
        _ => !p.clips.iter().any(|c| c.id.starts_with(OPENING)),
    }
}

fn put_cards(p: &mut Project, o: &AutoEditOptions) {
    if !p.clips.iter().any(|c| c.take_id().is_some()) {
        return;
    }
    let had_opening = p
        .clips
        .first()
        .is_some_and(|c| c.id == card_id(OPENING, c) || !o.opening_card && signed_by_ai(c))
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
    let named = Some(&p.name).filter(|n| **n != p.auto_name);
    std::iter::once(&p.meta.title)
        .chain(named)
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

/// When a slide show, a player or the whiteboard covered the display.
fn presentations(t: &Take, tel: &Telemetry) -> Vec<TimeRange> {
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
    // A whiteboard is as hard to read inside a frame, or under the camera.
    found.extend(tel.boards.iter().map(|b| {
        let start = b.start.clamp(0, t.duration);
        TimeRange::new(start, b.end.clamp(start, t.duration))
    }));
    // Leaving the slides for a second must not make the picture shrink and grow again.
    let mut v = merge_ranges(found, MIN_PRESENTATION);
    v.retain(|r| r.len() >= MIN_PRESENTATION);
    v
}

fn full_spans(p: &Project, analyses: &HashMap<String, TakeAnalysis>, o: &AutoEditOptions) -> Vec<FullSpan> {
    if !o.full_screen {
        return vec![];
    }
    let mut out = vec![];
    for t in &p.takes {
        let Some(tel) = analyses.get(&t.id).and_then(|a| a.telemetry.as_ref()) else {
            continue;
        };
        for r in presentations(t, tel) {
            let span = Span::take(&t.id, r.start, r.end);
            let theirs = p
                .full_spans
                .iter()
                .any(|f| f.origin != Origin::Auto && same_moment(&f.span, &span));
            if !theirs {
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
pub const MIN_FULL: Us = 2500 * MS;
/// Someone may talk for minutes over a slide without touching the mouse, and the slide must be seen: that is as
/// long as a greeting lasts for whoever did not ask for the camera whenever they only talk.
const MAX_FULL: Us = 15 * SEC;

/// The camera fills the screen while the person only talks, or only while they say hello and goodbye, and goes back
/// to its corner for as long as something happens on the screen, slides included. Without telemetry there is no way
/// to know, and nothing changes.
fn camera_layouts(
    p: &Project,
    map: &TimelineMap,
    runs: &[Run],
    plans: &HashMap<Id, TakePlan>,
    o: &AutoEditOptions,
) -> Vec<CameraSpan> {
    let smaller = match p.camera.layout {
        CameraLayout::Corner { .. } | CameraLayout::Free { .. } => true,
        CameraLayout::Split { .. } => o.talk_full,
        CameraLayout::Full | CameraLayout::Hidden => false,
    };
    if !o.camera_layouts || !p.camera.enabled || !smaller {
        return vec![];
    }
    let theirs = merge_ranges(
        p.camera_spans
            .iter()
            .filter(|s| s.origin != Origin::Auto)
            .map(|s| &s.span)
            .chain(
                p.full_spans
                    .iter()
                    .filter(|s| s.origin != Origin::Auto)
                    .map(|s| &s.span),
            )
            .flat_map(|s| map.resolve(s))
            .collect(),
        0,
    );
    let planned = |r: &Run| {
        let take = p.take(r.take).filter(|t| t.camera.is_some())?;
        let plan = plans
            .get(r.take)
            .filter(|t| t.activity.known && !t.speech.is_empty())?;
        Some((take, plan))
    };
    let found = if o.talk_full {
        only_talking(p, map, runs, &planned, o)
    } else {
        hello_and_goodbye(runs, &planned)
    };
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
/// Put on the screen to be seen there. What hides a part of it loses nothing under the camera.
fn on_the_screen(o: &Overlay) -> bool {
    o.space == Space::Screen && !matches!(o.kind, OverlayKind::Redact { .. })
}
/// The take of a run, when it has a camera, and what is known about it.
type Planned<'a> = &'a dyn Fn(&Run) -> Option<(&'a Take, &'a TakePlan)>;

fn only_talking(
    p: &Project,
    map: &TimelineMap,
    runs: &[Run],
    planned: Planned,
    o: &AutoEditOptions,
) -> Vec<(usize, TimeRange)> {
    // What was put on the screen by hand, or by an AI, is there to be seen.
    let theirs = |o: Origin| o != Origin::Auto;
    let zooms = p.zooms.iter().filter(|z| theirs(z.origin)).map(|z| &z.span);
    let marks = p.overlays.iter().filter(|o| theirs(o.origin) && on_the_screen(o));
    let layouts = p
        .camera_spans
        .iter()
        .filter(|s| theirs(s.origin) && s.layout != CameraLayout::Full);
    let full = p.full_spans.iter().filter(|s| theirs(s.origin)).map(|s| &s.span);
    let placed = zooms
        .chain(marks.map(|o| &o.span))
        .chain(layouts.map(|s| &s.span))
        .chain(full);
    let placed = merge_ranges(placed.flat_map(|s| map.resolve(s)).collect(), 0);
    let mut found: Vec<(usize, TimeRange)> = vec![];
    for (i, r) in runs.iter().enumerate() {
        let Some(t) = planned(r) else { continue };
        let ends = (i == 0, i + 1 == runs.len());
        let before = found.last().and_then(|(j, s)| Some(runs[*j].place(*s)?.out.end));
        // A title between two pieces does not show the screen.
        let before = before.map(|b| if b == runs[i - 1].out.end { r.out.start } else { b });
        for s in talk::moments(r, t, &placed, before, ends, o) {
            // Written in take time, a moment already serves every place where that stretch is used.
            let used = |(j, x): &(usize, TimeRange)| runs[*j].take == r.take && x.overlaps(&s);
            if !found.iter().any(used) {
                found.push((i, s));
            }
        }
    }
    found
}

fn hello_and_goodbye(runs: &[Run], planned: Planned) -> Vec<(usize, TimeRange)> {
    let mut found: Vec<(usize, TimeRange)> = vec![];
    if let Some(r) = runs.first() {
        found.extend(
            planned(r)
                .and_then(|(take, t)| greeting(r, t, &presentations(take, &t.telemetry)))
                .map(|s| (0, s)),
        );
    }
    if let Some(r) = runs.last() {
        found.extend(
            planned(r)
                .and_then(|(take, t)| farewell(r, t, &presentations(take, &t.telemetry)))
                .map(|s| (runs.len() - 1, s)),
        );
    }
    if let [(a, x), (b, y)] = found[..] {
        let between = TimeRange::new(x.end, y.start);
        let apart = runs[a].place(between).map_or(0, |p| p.out.len());
        let shown = planned(&runs[a]).is_some_and(|(take, t)| {
            t.activity.is_busy(between)
                || t.telemetry.clicks.iter().any(|c| between.contains(c.t))
                || presentations(take, &t.telemetry)
                    .iter()
                    .any(|s| s.overlaps(&between))
        });
        // Back to the corner for a moment only: stay with the person, unless there was something to see.
        if a == b && apart < 4 * SEC && !shown {
            found = vec![(a, TimeRange::new(x.start, y.end.max(x.end)))];
        }
    }
    found
}
/// Most of what is left of the stretch is speech.
fn is_talk(r: &Run, t: &TakePlan, s: TimeRange) -> bool {
    r.place(s).is_some_and(|p| covered(&t.speech, s) * 2 >= p.kept)
}
fn greeting(r: &Run, t: &TakePlan, slides: &[TimeRange]) -> Option<TimeRange> {
    let from = r.src.start;
    let next = t.activity.any.partition_point(|a| a.end <= from);
    let until = (t.activity.any.get(next).into_iter())
        .chain(slides.iter().find(|s| s.end > from))
        .map(|a| a.start - 300 * MS)
        .fold(r.src.end, Us::min);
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
fn farewell(r: &Run, t: &TakePlan, slides: &[TimeRange]) -> Option<TimeRange> {
    // The hand that reaches for the stop button after the last word does not count.
    let before_end = t.speech.partition_point(|s| s.start < r.src.end);
    let last_word = t.speech[..before_end].last()?.end.min(r.src.end);
    let busy = t.activity.any.partition_point(|a| a.start < last_word);
    let mut from = (t.activity.any[..busy].last().into_iter())
        .chain(slides.iter().rfind(|s| s.start < r.src.end))
        .map(|a| a.end + 700 * MS)
        .fold(r.src.start, Us::max);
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

/// The camera changes corner this long before something happens under it, and goes back this long after.
const ASIDE_BEFORE: Us = 1200 * MS;
const ASIDE_AFTER: Us = 1500 * MS;
/// Back for less than this, it only comes and goes.
const ASIDE_GAP: Us = 5 * SEC;

/// The floating camera is drawn over the recording: for as long as something is done under it, it moves to a
/// corner where it hides nothing. Asked of the finished picture, because the zoom moves what is clicked.
fn steps_aside(
    p: &Project,
    map: &TimelineMap,
    runs: &[Run],
    plans: &HashMap<Id, TakePlan>,
    (layouts, zooms, full): (&[CameraSpan], &[Zoom], &[FullSpan]),
    o: &AutoEditOptions,
) -> Vec<CameraSpan> {
    let home = p.camera.layout;
    // The nearest corners first.
    let others = match home {
        CameraLayout::Corner { corner } => match corner {
            Corner::BottomRight => [Corner::BottomLeft, Corner::TopRight, Corner::TopLeft],
            Corner::BottomLeft => [Corner::BottomRight, Corner::TopLeft, Corner::TopRight],
            Corner::TopRight => [Corner::TopLeft, Corner::BottomRight, Corner::BottomLeft],
            Corner::TopLeft => [Corner::TopRight, Corner::BottomLeft, Corner::BottomRight],
        }
        .to_vec(),
        CameraLayout::Free { .. } => vec![
            Corner::BottomRight,
            Corner::BottomLeft,
            Corner::TopRight,
            Corner::TopLeft,
        ],
        _ => return vec![],
    };
    let filmed = runs
        .iter()
        .any(|r| p.take(r.take).is_some_and(|t| t.camera.is_some()));
    if !o.camera_layouts || !p.camera.enabled || !filmed {
        return vec![];
    }
    let mut events = zoom::events(p, runs, plans);
    if events.is_empty() {
        return vec![];
    }
    // In the terms of the whole recording.
    for e in &mut events {
        if let Some(t) = p.take(runs[e.run].take) {
            e.pos = zoom::shown(t.crop).sub(e.pos);
        }
    }

    let mut done = p.clone();
    done.camera_spans.retain(|s| s.origin != Origin::Auto);
    done.camera_spans.extend_from_slice(layouts);
    done.zooms.retain(|z| z.origin != Origin::Auto);
    done.zooms.extend_from_slice(zooms);
    done.full_spans.retain(|s| s.origin != Origin::Auto);
    done.full_spans.extend_from_slice(full);
    // They cost time and nobody asks about them here.
    done.captions.enabled = false;
    let taken = merge_ranges(
        done.camera_spans
            .iter()
            .flat_map(|s| map.resolve(&s.span))
            .collect(),
        0,
    );
    let telemetry = plans
        .iter()
        .map(|(id, t)| (id.clone(), Arc::new(t.telemetry.clone())))
        .collect();
    let ctx = SceneContext::new(Arc::new(done), &telemetry);
    let hides = |e: &zoom::Event, l| [e.at, e.end].iter().any(|t| ctx.camera_hides(*t, e.pos, l));

    let mut moments: Vec<(usize, TimeRange)> = vec![];
    for e in &events {
        if ctx.camera_at(e.at) != home || !hides(e, home) {
            continue;
        }
        let Some(r) = TimeRange::new(e.at - ASIDE_BEFORE, e.end + ASIDE_AFTER).intersect(&runs[e.run].out)
        else {
            continue;
        };
        match moments.last_mut() {
            Some((run, l)) if *run == e.run && r.start - l.end < ASIDE_GAP => l.end = l.end.max(r.end),
            _ => moments.push((e.run, r)),
        }
    }
    let full = layouts
        .iter()
        .filter(|_| o.talk_full)
        .flat_map(|s| map.resolve(&s.span));
    let full = merge_ranges(full.collect(), 0);
    let mut out = vec![];
    for (run, mut r) in moments {
        // From the whole picture to that corner and back, without a visit to the usual one on the way.
        let whole = runs[run].out;
        let before = full[..full.partition_point(|f| f.end <= r.start)].last();
        let after = full.get(full.partition_point(|f| f.start < r.end));
        if let Some(f) = before.filter(|f| r.start - f.end < ASIDE_GAP) {
            r.start = f.end.max(whole.start);
        }
        if let Some(f) = after.filter(|f| f.start - r.end < ASIDE_GAP) {
            r.end = f.start.min(whole.end);
        }
        let first = events.partition_point(|e| e.at < r.start);
        let inside: Vec<&zoom::Event> = events[first..].iter().take_while(|e| e.at < r.end).collect();
        let hidden = |l| inside.iter().filter(|e| hides(e, l)).count();
        let best = others
            .iter()
            .map(|c| CameraLayout::Corner { corner: *c })
            .map(|l| (hidden(l), l))
            // The first of the best.
            .min_by_key(|(n, _)| *n);
        let Some((_, layout)) = best.filter(|(n, _)| *n < hidden(home)) else {
            continue;
        };
        // What the person chose, and the greeting, stay as they are.
        for piece in subtract(r, &taken) {
            let src = runs[run].source_range(piece);
            out.push(CameraSpan {
                id: new_id("camera"),
                span: Span::take(runs[run].take, src.start, src.end),
                layout,
                origin: Origin::Auto,
            });
        }
    }
    out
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

// ------------------------------------------------------------------------------- where there is no camera

/// What was planned for the camera, whoever planned it, without the moments in which there is no picture of it.
fn once_filmed(p: &Project, map: &TimelineMap, spans: Vec<CameraSpan>) -> Vec<CameraSpan> {
    let mut out = vec![];
    for s in spans {
        let all = s.span.range();
        let absent: Vec<_> = match &s.span.anchor {
            Anchor::Take { take } => p
                .take(take)
                .into_iter()
                .flat_map(Take::without_camera)
                .filter(|r| r.overlaps(&all))
                .collect(),
            _ => vec![],
        };
        if absent.is_empty() {
            out.push(s);
            continue;
        }
        let least = if s.layout == CameraLayout::Full {
            MIN_FULL
        } else {
            1
        };
        for r in subtract_ranges(all, &absent) {
            let span = Span {
                start: r.start,
                end: r.end,
                ..s.span.clone()
            };
            if map.resolve(&span).iter().any(|r| r.len() >= least) {
                out.push(CameraSpan {
                    id: new_id("camera"),
                    span,
                    ..s.clone()
                });
            }
        }
    }
    out
}
