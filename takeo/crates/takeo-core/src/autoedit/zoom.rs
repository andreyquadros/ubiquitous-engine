//! Automatic zooms, planned as shots: the video opens wide, comes closer where something is being done, stays
//! long enough to be read, and goes back before the action moves elsewhere.
//!
//! All distances in time are measured on the TIMELINE, after cuts and speed, and only the result is written in
//! take time. A `Zoom`'s span includes its two ramps: the picture starts to move at `start` and is wide again
//! at `end`. `ZoomFocus::Fixed` holds the centre of the action; keeping the picture inside the recording when that
//! is near an edge is left to whoever draws it.
//!
//! The planner's outline (group by time and fit, a real wide shot between two zooms, never a zoom on a pointer
//! at rest) and the first values of its constants come from OpenScreen's `zoom-suggestions.ts`, MIT, Copyright
//! (c) 2025 Siddharth Vaddem and OpenScreen contributors. The code is new.

use super::speech::{subtract, TakePlan, STOP_CLICK};
use super::AutoEditOptions;
use crate::geom::{Rect, Vec2};
use crate::model::{new_id, CameraSpan, Id, Origin, Project, Span, Zoom, ZoomFocus};
use crate::runs::Run;
use crate::time::{merge_ranges, TimeRange, Us, MS, SEC};
use crate::timeline::TimelineMap;
use std::collections::{HashMap, HashSet};

/// The recording is shown whole for this long before the first zoom, and at the very end.
const OPENING_WIDE: Us = 2500 * MS;
const CLOSING_WIDE: Us = SEC;
/// Whole screen after the camera leaves it, or after a card.
const WIDE_AFTER_CAMERA: Us = 800 * MS;
/// Events closer than this share a zoom, when they fit in it together.
const MERGE_GAP: Us = 3 * SEC;
/// Unless one follows the other at once, they do not when it would cost more than this share of the closeness:
/// two places visited calmly deserve a zoom each.
const SAME_MOMENT: Us = 1200 * MS;
const MAX_DILUTION: f32 = 0.8;
/// Fully in this long before the first event, and still for this long after the last.
const LEAD: Us = 400 * MS;
const TAIL: Us = 1500 * MS;
/// What a viewer needs to find the place and read it.
const MIN_HOLD: Us = 1800 * MS;
/// Of it, at least this after the last event: what a click did matters more than the click.
const MIN_AFTER: Us = 700 * MS;
/// Less than this between two zooms reads as a yo-yo.
const MIN_WIDE_BETWEEN: Us = 1500 * MS;
/// After an action elsewhere, the time to see its result before the picture moves.
const AFTER_FAR: Us = 500 * MS;
/// The picture is wide again this long before an action elsewhere.
const BEFORE_FAR: Us = 100 * MS;
/// Room around what is framed, as a fraction of the picture.
const MARGIN: f32 = 0.12;
/// Closer than this is not perceived as a zoom: the action covers the whole screen.
const MIN_SCALE: f32 = 1.25;
/// Fewer keystrokes are a shortcut or a correction, not someone writing.
const MIN_TYPED: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Click,
    Typing,
    Mark,
    /// A whiteboard: something done on the whole picture, which is why nothing is zoomed when it opens.
    Board,
}
pub(super) struct Event {
    pub run: usize,
    pub at: Us,
    pub end: Us,
    kind: Kind,
    /// 0..1 of the part of the recording that is shown.
    pub pos: Rect,
}
struct Shot {
    /// Events `first..=last`.
    first: usize,
    last: usize,
    span: TimeRange,
    scale: f32,
    /// Centre of what happens, and of the picture that shows it (they differ near an edge).
    aim: Vec2,
    view: Vec2,
    weight: f32,
    typed: bool,
}

fn ease_in(scale: f32) -> Us {
    // The model's default (650 ms) at 1.8x; shorter for a slight zoom, longer for a deep one.
    400 * MS + (425_000.0 * f64::from(scale.max(1.0)).ln()) as Us
}
fn ease_out(scale: f32) -> Us {
    ease_in(scale) + 100 * MS
}

pub(super) fn plan(
    p: &Project,
    map: &TimelineMap,
    runs: &[Run],
    plans: &HashMap<Id, TakePlan>,
    camera: &[CameraSpan],
    o: &AutoEditOptions,
) -> Vec<Zoom> {
    if !o.zooms || !o.zoom_scale.is_finite() || o.zoom_scale < 1.05 {
        return vec![];
    }
    let events = events(p, runs, plans);
    let full: Vec<TimeRange> = merge_ranges(camera.iter().flat_map(|c| map.resolve(&c.span)).collect(), 0);
    let theirs: Vec<TimeRange> = p
        .zooms
        .iter()
        .filter(|z| z.origin != Origin::Auto)
        .flat_map(|z| map.resolve(&z.span))
        .map(|r| TimeRange::new(r.start - MIN_WIDE_BETWEEN, r.end + MIN_WIDE_BETWEEN))
        .collect();
    let planner = Planner {
        events: &events,
        limits: limits(runs, &full),
        max_scale: o.zoom_scale.min(6.0),
        theirs: merge_ranges(theirs, 0),
    };
    let mut shots: Vec<Shot> = vec![];
    for s in planner.groups() {
        planner.place(&mut shots, s);
    }
    shots
        .iter()
        .filter_map(|s| {
            let run = &runs[events[s.first].run];
            let src = run.source_range(s.span);
            let crop = shown(p.take(run.take)?.crop);
            // Before the first event the pointer is still on its way.
            let used = TimeRange::new(run.to_source(events[s.first].at), src.end);
            Some(Zoom {
                id: new_id("zoom"),
                span: Span::take(run.take, src.start, src.end),
                scale: s.scale,
                focus: focus(s, &plans.get(run.take)?.telemetry.cursor, used, crop),
                ease_in: ease_in(s.scale),
                ease_out: ease_out(s.scale),
                tilt: Vec2::ZERO,
                origin: Origin::Auto,
            })
        })
        .collect()
}

/// Where each run may be zoomed: not at its ends, and not while the camera has the picture.
fn limits(runs: &[Run], full: &[TimeRange]) -> Vec<Vec<TimeRange>> {
    let last = runs.len().saturating_sub(1);
    runs.iter()
        .enumerate()
        .map(|(i, r)| {
            let l = TimeRange::new(
                r.out.start + if i == 0 { OPENING_WIDE } else { AFTER_FAR },
                r.out.end - if i == last { CLOSING_WIDE } else { 0 },
            );
            let camera = full.iter().filter(|f| f.overlaps(&r.out));
            let camera = camera.map(|f| TimeRange::new(f.start, f.end + WIDE_AFTER_CAMERA));
            subtract(l, &merge_ranges(camera.collect(), 0))
        })
        .collect()
}

pub(super) fn events(p: &Project, runs: &[Run], plans: &HashMap<Id, TakePlan>) -> Vec<Event> {
    let mut v: Vec<Event> = vec![];
    // The same stretch used twice: the zoom is written in take time, so the first one already serves both.
    let mut seen: HashSet<(&str, Kind, usize)> = HashSet::new();
    for (i, run) in runs.iter().enumerate() {
        let (Some(take), Some(plan)) = (p.take(run.take), plans.get(run.take)) else {
            continue;
        };
        let (t, crop) = (&plan.telemetry, shown(take.crop));
        let mut push = |kind, n: usize, at: Us, end: Us, points: &[Vec2]| {
            let Some(out) = run.to_timeline(at) else { return };
            let Some(pos) = bounds(points, crop) else { return };
            if seen.insert((run.take, kind, n)) {
                let end = run.to_timeline(end).unwrap_or(out).max(out);
                v.push(Event {
                    run: i,
                    at: out,
                    end,
                    kind,
                    pos,
                });
            }
        };
        let within = |times: &dyn Fn(usize) -> Us, n: usize| {
            let find = |t: Us| {
                let (mut a, mut b) = (0, n);
                while a < b {
                    let m = (a + b) / 2;
                    if times(m) < t {
                        a = m + 1;
                    } else {
                        b = m;
                    }
                }
                a
            };
            find(run.src.start)..find(run.src.end)
        };
        for (n, b) in t.boards.iter().enumerate() {
            let (from, to) = (b.start.max(run.src.start), b.end.min(run.src.end));
            if to > from {
                push(
                    Kind::Board,
                    n,
                    from,
                    to,
                    &[crop.at(Vec2::ZERO), crop.at(Vec2::new(1.0, 1.0))],
                );
            }
        }
        let on_board = |at: Us| t.boards.iter().any(|b| (b.start..b.end).contains(&at));
        for n in within(&|n| t.clicks[n].t, t.clicks.len()) {
            let c = &t.clicks[n];
            // On a whiteboard the button is the pen.
            if c.t >= take.duration - STOP_CLICK || on_board(c.t) {
                continue;
            }
            let at = Vec2::new(c.x, c.y);
            let release = t.cursor_at(c.up).filter(|_| c.up - c.t > 300 * MS);
            push(Kind::Click, n, c.t, c.up, &[at, release.unwrap_or(at)]);
        }
        let click_before = |at: Us| {
            let n = t.clicks.partition_point(|c| c.t <= at);
            n.checked_sub(1).map(|n| &t.clicks[n])
        };
        for n in within(&|n| t.typing[n], t.typing.len()) {
            let at = t.typing[n];
            // People type where they last clicked, wherever the pointer went afterwards, for a while.
            let place = click_before(at)
                .filter(|c| at - c.t < 20 * SEC)
                .map(|c| Vec2::new(c.x, c.y))
                .or_else(|| t.cursor_at(at));
            if let Some(place) = place {
                push(Kind::Typing, n, at, at, &[place]);
            }
        }
        for n in within(&|n| t.marks[n], t.marks.len()) {
            let at = t.marks[n];
            let place = t
                .cursor_at(at)
                .or_else(|| click_before(at).map(|c| Vec2::new(c.x, c.y)))
                .unwrap_or(crop.center());
            push(Kind::Mark, n, at, at, &[place]);
        }
    }
    v.sort_by_key(|e| (e.at, e.end));
    v
}
/// The crop, or the whole recording when it makes no sense.
pub(super) fn shown(c: Rect) -> Rect {
    let (x, y) = (c.x.clamp(0.0, 1.0), c.y.clamp(0.0, 1.0));
    let r = Rect::new(x, y, c.right().min(1.0) - x, c.bottom().min(1.0) - y);
    if [c.x, c.y, c.w, c.h].iter().all(|v| v.is_finite()) && r.w > 0.01 && r.h > 0.01 {
        r
    } else {
        Rect::UNIT
    }
}
/// The box around some points of the recording, in 0..1 of what is shown; `None` when one is out of it.
fn bounds(points: &[Vec2], crop: Rect) -> Option<Rect> {
    let mut b: Option<Rect> = None;
    for q in points {
        let x = (q.x - crop.x) / crop.w;
        let y = (q.y - crop.y) / crop.h;
        let on = -0.02..=1.02;
        if !on.contains(&x) || !on.contains(&y) {
            return None;
        }
        let r = Rect::new(x.clamp(0.0, 1.0), y.clamp(0.0, 1.0), 0.0, 0.0);
        b = Some(b.map_or(r, |b| union(b, r)));
    }
    b
}
fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

struct Planner<'a> {
    events: &'a [Event],
    limits: Vec<Vec<TimeRange>>,
    max_scale: f32,
    /// Zooms made by the person, with the wide shot that must surround them.
    theirs: Vec<TimeRange>,
}
impl Planner<'_> {
    /// The deepest zoom that shows the box with room around it.
    fn scale(&self, b: Rect) -> Option<f32> {
        let fit = 1.0 / (b.w.max(b.h) + 2.0 * MARGIN);
        let step = |s: f32| (s * 20.0 + 0.01).floor() / 20.0;
        let s = step(fit.min(self.max_scale));
        (s >= MIN_SCALE.min(step(self.max_scale))).then_some(s)
    }

    fn groups(&self) -> Vec<(usize, usize)> {
        let mut v: Vec<(usize, usize)> = vec![];
        let mut framed = Rect::default();
        for (i, e) in self.events.iter().enumerate() {
            if let Some((_, last)) = v.last_mut() {
                let l = &self.events[*last];
                let both = union(framed, e.pos);
                let gap = e.at - l.end;
                let least = match self.scale(framed) {
                    Some(s) if gap > SAME_MOMENT => s * MAX_DILUTION,
                    _ => 0.0,
                };
                if l.run == e.run && gap <= MERGE_GAP && self.scale(both).is_some_and(|s| s >= least) {
                    (*last, framed) = (i, both);
                    continue;
                }
            }
            v.push((i, i));
            framed = e.pos;
        }
        v
    }

    fn shot(&self, first: usize, last: usize) -> Option<Shot> {
        let part = &self.events[first..=last];
        let run = part[0].run;
        if part[part.len() - 1].run != run {
            return None;
        }
        let framed = part[1..].iter().fold(part[0].pos, |b, e| union(b, e.pos));
        let scale = self.scale(framed)?;
        let count = |k| part.iter().filter(|e| e.kind == k).count();
        let typed = count(Kind::Typing);
        // Asked for on a whiteboard, the zoom stays on it.
        let begin = part[0].at;
        let board = self
            .events
            .iter()
            .position(|e| e.kind == Kind::Board && e.run == run && e.at <= begin && begin < e.end);
        if count(Kind::Click) + count(Kind::Mark) == 0 && typed < MIN_TYPED {
            return None;
        }
        let weight =
            count(Kind::Mark) as f32 * 100.0 + count(Kind::Click) as f32 + (typed as f32 * 0.1).min(3.0);

        // The view never leaves the recording, so near an edge the centre is not the centre of the box.
        let half = 0.5 / scale;
        let c = framed.center();
        let centre = Vec2::new(c.x.clamp(half, 1.0 - half), c.y.clamp(half, 1.0 - half));
        let view = Rect::from_center(centre, 1.0 / scale, 1.0 / scale);
        let seen = |e: &Event| {
            e.pos.x >= view.x - 0.01
                && e.pos.y >= view.y - 0.01
                && e.pos.right() <= view.right() + 0.01
                && e.pos.bottom() <= view.bottom() + 0.01
        };

        let (into, out_of) = (ease_in(scale), ease_out(scale));
        let done = part.iter().map(|e| e.end).max()?;
        let mut limit = *self.limits[run].iter().find(|l| l.end > begin)?;
        if let Some(b) = board.map(|b| &self.events[b]) {
            limit = TimeRange::new(limit.start.max(b.at), limit.end.min(b.end));
        }
        let elsewhere = |i: usize| Some(i) != board && !seen(&self.events[i]);
        let wanted = begin - LEAD - into;
        // An action elsewhere, on either side, is seen whole.
        if let Some(i) = (0..first)
            .rev()
            .take_while(|i| self.events[*i].run == run)
            .take_while(|i| self.events[*i].at > wanted - 30 * SEC || self.events[*i].kind == Kind::Board)
            .find(|i| self.events[*i].end + AFTER_FAR > wanted && elsewhere(*i))
        {
            limit.start = limit.start.max(self.events[i].end + AFTER_FAR);
        }
        let latest = (done + TAIL).max(begin + MIN_HOLD) + out_of + MIN_HOLD;
        if let Some(i) = (last + 1..self.events.len())
            .take_while(|i| self.events[*i].run == run && self.events[*i].at < latest + BEFORE_FAR)
            .find(|i| elsewhere(*i))
        {
            limit.end = limit.end.min(self.events[i].at - BEFORE_FAR);
        }
        // Close to a limit the zoom arrives earlier instead of staying too little.
        let start = wanted.min(limit.end - into - MIN_HOLD - out_of).max(limit.start);
        let in_at = start + into;
        let end = ((done + TAIL).max(in_at + MIN_HOLD) + out_of).min(limit.end);
        let hold = TimeRange::new(in_at, end - out_of);
        // Arriving after everything happened, or leaving before it did, shows nothing.
        let useful =
            hold.len() >= MIN_HOLD && hold.end >= done + MIN_AFTER && part.iter().any(|e| e.at >= hold.start);
        useful.then_some(Shot {
            first,
            last,
            span: TimeRange::new(start, end),
            scale,
            aim: c,
            view: centre,
            weight,
            typed: typed >= MIN_TYPED,
        })
    }

    /// Adds a group after the shots already placed. Between two zooms there is a real wide shot or none: they
    /// become one if everything between them fits, otherwise the one that shows less goes.
    fn place(&self, shots: &mut Vec<Shot>, (first, last): (usize, usize)) {
        // When something else follows at once, the last actions of a group may not fit: the others still deserve it.
        let fits = |last: &usize| self.shot(first, *last);
        let Some(mut new) = (first..=last).rev().take(32).find_map(|l| fits(&l)) else {
            return;
        };
        if super::overlaps_any(&self.theirs, new.span) {
            return;
        }
        let mut replaced = vec![];
        while let Some(l) = shots.pop() {
            if new.span.start - l.span.end >= MIN_WIDE_BETWEEN {
                shots.push(l);
                break;
            }
            let merged = self
                .shot(l.first, new.last)
                .filter(|m| !super::overlaps_any(&self.theirs, m.span));
            if let Some(m) = merged {
                new = m;
            } else if l.weight >= new.weight {
                shots.push(l);
                shots.extend(replaced.into_iter().rev());
                return;
            }
            replaced.push(l);
        }
        shots.push(new);
    }
}

/// The picture rests on a fixed point whenever what matters stays in it, and follows the pointer only when the
/// pointer would leave it. While someone types the pointer is parked out of the way and says nothing.
fn focus(s: &Shot, cursor: &[crate::telemetry::CursorSample], src: TimeRange, crop: Rect) -> ZoomFocus {
    let fixed = ZoomFocus::Fixed { at: crop.at(s.aim) };
    if s.typed {
        return fixed;
    }
    let view = crop.sub(Rect::from_center(s.view, 1.0 / s.scale, 1.0 / s.scale));
    // Weighted by time: some recorders only write a sample when the pointer moves.
    let from = cursor.partition_point(|c| c.t <= src.start).saturating_sub(1);
    let (mut away, mut total) = (0, 0);
    for (i, c) in cursor
        .iter()
        .enumerate()
        .skip(from)
        .take_while(|(_, c)| c.t < src.end)
    {
        let until = cursor.get(i + 1).map_or(src.end, |n| n.t.min(src.end));
        let d = (until - c.t.max(src.start)).max(0);
        total += d;
        if !view.contains(Vec2::new(c.x, c.y)) {
            away += d;
        }
    }
    // A pointer just passing by is no reason to move the picture.
    if away * 5 > total {
        ZoomFocus::FollowCursor
    } else {
        fixed
    }
}
