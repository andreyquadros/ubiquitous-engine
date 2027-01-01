//! What one frame looks like, as a flat list of simple things to draw.
//!
//! `SceneContext::frame` turns *project + time* into a `Frame`. All decisions (easing, camera path, caption
//! timing, layout) are taken here, in plain testable code; the GPU crate only knows how to draw a dozen
//! primitives. The preview and the export draw the same `Frame`, so what is seen is what is exported.
//!
//! Back to front: page, window with the recording (what hides sensitive content is drawn right on top of it, in
//! the same group, so no movement can separate them), elements stuck to the recording, pointer, camera; then,
//! over the whole video, the elements of the canvas, the key badges and the captions.

mod camera;
mod captions;
mod cards;
mod clean;
mod draw;
mod ease;
mod face;
mod graphics;
mod highlight;
mod ink;
mod keys;
mod overlays;
mod pointer;
mod screen;
mod stage;
#[cfg(test)]
mod tests;
mod text;
mod transitions;
mod view;
mod xform;
mod zoom;
pub use camera::shadow as camera_shadow;
pub use draw::*;

use crate::captions::Cue;
use crate::geom::{Rect, Vec2};
use crate::model::{
    Anchor, CameraLayout, Card, ClipSource, Id, Overlay, OverlayKind, Project, Space, Span, Take, ZoomFocus,
};
use crate::motion::progress;
use crate::runs::runs;
use crate::telemetry::Telemetry;
use crate::time::{merge_ranges, to_secs, TimeRange, Us, MS};
use crate::timeline::TimelineMap;
use face::FacePath;
use pointer::Pointer;
use stage::{Look, Schedule, Stage, Subject};
use std::collections::HashMap;
use std::sync::Arc;
use view::View;
use xform::Canvas;
use zoom::{Follow, Watch, ZoomIn, ZoomPath};

/// How long the camera and the screen take to change places.
pub(crate) const LAYOUT_CHANGE: Us = Schedule::<Look>::MOVE;

/// Everything that is worth computing once per edit instead of once per frame: the timeline map, the smoothed
/// cursor, the camera path (a spring simulated over the whole timeline, so that seeking gives the same picture
/// as playing) and the caption cues. Building it for a 30-minute project must take well under 100 ms.
pub struct SceneContext {
    /// As received, except for impossible numbers, which were replaced.
    pub project: Arc<Project>,
    pub map: TimelineMap,
    cues: Vec<Cue>,
    /// Clips of which something is left, in order.
    clips: Vec<ClipScene>,
    pointer: Pointer,
    schedule: Schedule<Look>,
    /// Elements with the moments they are on screen, in the order of the document.
    overlays: Vec<(Overlay, Vec<TimeRange>)>,
    /// `OverlayKind::Redact`, apart because nothing about them is animated.
    redactions: Vec<(Overlay, Vec<TimeRange>)>,
    badges: Vec<keys::Badge>,
    chapters: Vec<Us>,
    /// Numbers are written `1.234,5`.
    decimal_comma: bool,
}
/// Keyed by take id.
pub type TelemetryMap = HashMap<Id, Arc<Telemetry>>;

struct ClipScene {
    /// Index in `Project::clips`.
    index: usize,
    out: TimeRange,
    /// Index in `TimelineMap::segments` of its first and last segment.
    segs: (usize, usize),
    kind: ClipKind,
    subject: Subject,
    zoom: ZoomPath,
    /// Centre of the smart crop, 0..1 of the part of the recording that is shown.
    pan: Option<Follow>,
    faces: Option<FacePath>,
}
enum ClipKind {
    /// Index in `Project::takes`.
    Take(usize),
    Card,
    /// Its take is not in the project.
    Missing,
}

impl SceneContext {
    pub fn new(project: Arc<Project>, telemetry: &TelemetryMap) -> Self {
        let project = clean::sane(project);
        let map = TimelineMap::new(&project);
        let pointer = Pointer::new(&map, telemetry, &project.cursor);
        let mut spans: Vec<(TimeRange, CameraLayout)> = project
            .camera_spans
            .iter()
            .flat_map(|s| map.resolve(&s.span).into_iter().map(|r| (r, s.layout)))
            .collect();
        // After the others, because the last one wins: whatever was asked for, there is no picture to show.
        spans.extend(without_camera(&project, &map).map(|r| (r, CameraLayout::Hidden)));
        let full: Vec<(TimeRange, Option<bool>)> = project
            .full_spans
            .iter()
            .flat_map(|s| map.resolve(&s.span).into_iter().map(|r| (r, Some(s.camera))))
            .collect();
        let schedule = Schedule::both(
            &Schedule::new(project.camera.layout, &spans),
            &Schedule::new(None, &full),
        );
        let mut ctx = Self {
            schedule,
            overlays: vec![],
            redactions: vec![],
            cues: vec![],
            clips: vec![],
            badges: vec![],
            chapters: chapters(&project, &map),
            decimal_comma: decimal_comma(&project),
            pointer,
            project,
            map,
        };
        for o in &ctx.project.overlays {
            if matches!(o.kind, OverlayKind::Redact { .. }) {
                ctx.redactions.push((o.clone(), hidden_ranges(&ctx.map, &o.span)));
            } else {
                ctx.overlays.push((o.clone(), ctx.map.shown(o)));
            }
        }
        ctx.redactions.retain(|o| !o.1.is_empty());
        ctx.overlays.retain(|o| !o.1.is_empty());
        ctx.clips = ctx.build_clips();
        let ends: Vec<Us> = ctx.clips.iter().map(|c| c.out.end).collect();
        ctx.badges = keys::badges(&ctx.pointer.keys, &ends);
        if ctx.project.captions.enabled {
            let cues = crate::captions::cues(&ctx.project, &ctx.map);
            ctx.set_cues(cues);
        }
        ctx
    }
    pub fn duration(&self) -> Us {
        self.map.duration
    }
    /// The captions drawn, in timeline time and in order.
    pub fn cues(&self) -> &[Cue] {
        &self.cues
    }
    /// Draws these captions instead of the project's.
    pub fn set_cues(&mut self, mut cues: Vec<Cue>) {
        cues.retain(|c| c.end > c.start && !c.words.is_empty());
        cues.sort_by_key(|c| c.start);
        self.cues = cues;
    }

    /// The picture at timeline time `t` for a canvas of `width` x `height`. `captions` false leaves the captions
    /// out (export with separate subtitles).
    pub fn frame(&self, t: Us, width: u32, height: u32, captions: bool) -> Frame {
        let cv = Canvas::new(width, height);
        let t = t.clamp(0, (self.map.duration - 1).max(0));
        let mut layers = match self.segment_at(t) {
            Some(i) => self.main(i, t, &cv),
            None => {
                let mut v = vec![];
                screen::background(self, &self.project.canvas.background, t, &cv, &mut v);
                v
            }
        };
        let panels = overlays::canvas_overlays(self, t, &cv, &mut layers);
        keys::draw(self, t, captions, &cv, &mut layers);
        if captions {
            captions::draw(self, t, &cv, &mut layers);
        }
        Frame {
            width,
            height,
            layers,
            panels,
        }
    }

    // --- the main track

    fn main(&self, i: usize, t: Us, cv: &Canvas) -> Vec<Draw> {
        let new = self.clip_layers(i, t, cv);
        let Some((n, clip)) = self.clip_of(i).and_then(|n| Some((n, self.clips.get(n)?))) else {
            return new;
        };
        let Some((tr, old)) = self
            .transition(clip)
            .zip(n.checked_sub(1).and_then(|n| self.clips.get(n)))
        else {
            return new;
        };
        let len = tr.duration.min(clip.out.len());
        let k = progress(t, clip.out.start, len);
        if k >= 1.0 {
            return new;
        }
        let frozen = self.clip_layers(old.segs.1, old.out.end - 1, cv);
        let step = 500_000.0 / self.project.export.fps.clamp(10, 120) as f32 / len.max(1) as f32;
        transitions::apply(tr.kind, k, step, self.project.brand.primary, frozen, new, cv)
    }
    fn transition(&self, clip: &ClipScene) -> Option<&crate::model::Transition> {
        let c = self.project.clips.get(clip.index)?;
        c.transition.as_ref().filter(|t| t.duration > 0)
    }
    fn clip_layers(&self, i: usize, t: Us, cv: &Canvas) -> Vec<Draw> {
        let (Some(seg), Some(n)) = (self.map.segments.get(i), self.clip_of(i)) else {
            return vec![];
        };
        let clip = &self.clips[n];
        match &clip.kind {
            ClipKind::Take(take) => match self.project.takes.get(*take) {
                Some(take) => screen::take_layers(self, i, seg, take, t, cv),
                None => vec![],
            },
            ClipKind::Card => {
                let Some((card, range)) = self.card(clip) else {
                    return vec![];
                };
                let next = self.clips.get(n + 1);
                let exit = next.is_some_and(|c| self.transition(c).is_none());
                let age = to_secs(seg.to_source(t) - range.start) as f32;
                cards::draw(self, card, t, age, to_secs(range.len()) as f32, exit, cv)
            }
            ClipKind::Missing => {
                let mut v = vec![];
                screen::background(self, &self.project.canvas.background, t, cv, &mut v);
                v
            }
        }
    }
    fn card(&self, clip: &ClipScene) -> Option<(&Card, TimeRange)> {
        let c = self.project.clips.get(clip.index)?;
        match &c.source {
            ClipSource::Card { card } => Some((card, c.range)),
            ClipSource::Take { .. } => None,
        }
    }

    fn build_clips(&self) -> Vec<ClipScene> {
        let p = &self.project;
        let mut clips: Vec<ClipScene> = vec![];
        for (i, seg) in self.map.segments.iter().enumerate() {
            if let Some(c) = clips.last_mut().filter(|c| c.index == seg.clip) {
                c.out.end = seg.out.end;
                c.segs.1 = i;
                continue;
            }
            let kind = match &seg.take {
                None => ClipKind::Card,
                Some(id) => match p.takes.iter().position(|t| t.id == *id) {
                    Some(i) => ClipKind::Take(i),
                    None => ClipKind::Missing,
                },
            };
            let subject = match kind {
                ClipKind::Take(i) => Subject {
                    aspect: self.aspect_of(&p.takes[i]),
                    screen: !p.takes[i].screen.path.is_empty(),
                    camera: p.camera.enabled
                        && p.takes[i].camera.as_ref().is_some_and(|c| !c.path.is_empty()),
                },
                _ => Subject {
                    aspect: 16.0 / 9.0,
                    screen: false,
                    camera: false,
                },
            };
            clips.push(ClipScene {
                index: seg.clip,
                out: seg.out,
                segs: (i, i),
                kind,
                subject,
                zoom: ZoomPath::default(),
                pan: None,
                faces: None,
            });
        }
        let mut zooms: Vec<(TimeRange, usize)> = vec![];
        for (n, z) in p.zooms.iter().enumerate() {
            zooms.extend(self.map.resolve(&z.span).into_iter().map(|r| (r, n)));
        }
        let (w, h) = p.output_size(1080);
        let cv = Canvas::new(w, h);
        let mut faces: HashMap<usize, Option<FacePath>> = HashMap::new();
        let runs = runs(p, &self.map);
        for n in 0..clips.len() {
            let (before, rest) = clips.split_at_mut(n);
            let c = &mut rest[0];
            let ClipKind::Take(take) = c.kind else { continue };
            // Dividing a recording changes nothing in the picture: the view goes on from where the clip before left it.
            let before = before
                .last()
                .filter(|b| matches!(b.kind, ClipKind::Take(t) if t == take));
            let crop = p.takes[take].crop;
            let shown = |q: Vec2| {
                Vec2::new(
                    ((q.x - crop.x) / crop.w).clamp(0.0, 1.0),
                    ((q.y - crop.y) / crop.h).clamp(0.0, 1.0),
                )
            };
            let (first, last) = c.segs;
            let segs = &self.map.segments[first..=last];
            // Past the ends of the clip: whoever changes place while it is divided goes on doing it.
            let run = runs.get(runs.partition_point(|r| r.out.end <= c.out.start));
            let pieces = run.map_or(vec![], |r| r.pieces());
            let found = faces.entry(take).or_insert_with(|| FacePath::new(&p.takes[take]));
            c.faces = found.clone().map(|f| f.cut_to(&pieces));
            let pointer = |t: Us| {
                let t = t.clamp(c.out.start, c.out.end - 1);
                let j = segs.partition_point(|s| s.out.end <= t).min(segs.len() - 1);
                self.pointer.raw(&self.map, first + j, t).map(shown)
            };
            let cuts: Vec<Us> = (first + 1..=last)
                .filter(|j| self.pointer.run_of(*j) != self.pointer.run_of(j - 1))
                .map(|j| self.map.segments[j].out.start)
                .collect();
            let watch = Watch {
                pointer: &pointer,
                cuts: &cuts,
            };
            // The tightest crop of the clip: what is in view there is in view in the others.
            let mut half = Vec2::new(0.5, 0.5);
            for l in self.schedule.during(c.out) {
                let h = view::half(
                    stage::arrange(p, &c.subject, l, &cv).screen.rect,
                    c.subject.aspect,
                );
                half = Vec2::new(half.x.min(h.x), half.y.min(h.y));
            }
            if half.x < 0.499 || half.y < 0.499 {
                let from = before.and_then(|b| Some(b.pan.as_ref()?.at(b.out.end)));
                c.pan = Some(Follow::new(c.out, half, 6.5, from, &watch));
            }
            let view = before.and_then(|b| b.zoom.at(b.out.end - 1).focus());
            let zooms = zooms
                .iter()
                .filter_map(|(r, n)| Some((r.start, r.intersect(&c.out)?, &p.zooms[*n])))
                .map(|(start, range, z)| {
                    let goes_on = before.is_some() && range.start - start >= zoom::SHORTEST;
                    ZoomIn {
                        range,
                        scale: z.scale,
                        focus: match z.focus {
                            ZoomFocus::Fixed { at } => ZoomFocus::Fixed { at: shown(at) },
                            f => f,
                        },
                        ease_in: if goes_on { 0 } else { z.ease_in },
                        ease_out: z.ease_out,
                        tilt: z.tilt,
                        from: view.filter(|_| goes_on),
                    }
                })
                .collect();
            c.zoom = ZoomPath::new(c.out, zooms, half, &watch);
        }
        clips
    }

    // --- lookups

    fn segment_at(&self, t: Us) -> Option<usize> {
        let n = self.map.segments.len();
        (n > 0).then(|| self.map.segments.partition_point(|s| s.out.end <= t).min(n - 1))
    }
    /// Index in `clips` of the clip of segment `i`.
    fn clip_of(&self, i: usize) -> Option<usize> {
        let n = self.clips.partition_point(|c| c.segs.1 < i);
        (n < self.clips.len()).then_some(n)
    }
    /// The instant `by` before `t` with its segment, if there is no cut between them.
    fn segment_before(&self, i: usize, t: Us, by: Us) -> Option<(usize, Us)> {
        let s = t - by;
        let j = (s >= 0).then(|| self.segment_at(s)).flatten()?;
        (by > 0 && self.pointer.run_of(j) == self.pointer.run_of(i)).then_some((j, s))
    }
    fn aspect_of(&self, take: &Take) -> f32 {
        let (w, h) = (take.width as f32 * take.crop.w, take.height as f32 * take.crop.h);
        if w >= 1.0 && h >= 1.0 {
            (w / h).clamp(0.05, 20.0)
        } else {
            16.0 / 9.0
        }
    }

    fn view(&self, i: usize, t: Us, cv: &Canvas) -> Option<View> {
        let clip = self.clips.get(self.clip_of(i)?)?;
        let (from, to, k) = self.schedule.at(t, clip.out.start);
        self.view_with(i, t, from, to, k, cv)
    }
    fn view_with(&self, i: usize, t: Us, from: Look, to: Look, k: f32, cv: &Canvas) -> Option<View> {
        let clip = self.clips.get(self.clip_of(i)?)?;
        let ClipKind::Take(take) = clip.kind else {
            return None;
        };
        let take = self.project.takes.get(take)?;
        let p = &self.project;
        let mut stage = stage::arrange(p, &clip.subject, to, cv);
        if k < 1.0 {
            stage = stage::blend(&stage::arrange(p, &clip.subject, from, cv), &stage, k);
        }
        let pan = clip.pan.as_ref().map_or(Vec2::new(0.5, 0.5), |f| f.at(t));
        Some(View::new(
            cv,
            &stage,
            clip.subject.aspect,
            take.crop,
            pan,
            &clip.zoom.at(t),
            p.camera.shrink_on_zoom,
        ))
    }
    /// The face in the camera's picture of the clip of segment `i`.
    fn faces_of(&self, i: usize) -> Option<&FacePath> {
        self.clips.get(self.clip_of(i)?)?.faces.as_ref()
    }
    fn view_before(&self, i: usize, t: Us, by: Us, cv: &Canvas) -> Option<View> {
        let (j, s) = self.segment_before(i, t, by)?;
        self.view(j, s, cv)
    }

    /// Arrangements in force at some moment of `during`, without animation.
    fn stages<'a>(&'a self, during: TimeRange, cv: &'a Canvas) -> impl Iterator<Item = Stage> + 'a {
        let from = self.clips.partition_point(|c| c.out.end <= during.start);
        self.clips[from..]
            .iter()
            .take_while(move |c| c.out.start < during.end)
            .filter(|c| matches!(c.kind, ClipKind::Take(_)))
            .filter_map(move |c| Some((c, c.out.intersect(&during)?)))
            .flat_map(move |(c, r)| {
                self.schedule
                    .during(r)
                    .map(move |l| stage::arrange(&self.project, &c.subject, l, cv))
            })
    }
    /// Area taken by the floating camera while `during` lasts. It ignores the zoom, when it is only smaller, so
    /// that what stays clear of it does not move.
    fn bubble_over(&self, during: TimeRange, cv: &Canvas) -> Option<Rect> {
        self.bubbles(during, cv).into_iter().reduce(xform::union)
    }
    /// The same, with each of the places that it has in that time.
    fn bubbles(&self, during: TimeRange, cv: &Canvas) -> Vec<Rect> {
        // Under a highlight that takes the whole picture there is no camera to keep clear of.
        let hides = |(o, ranges): &(Overlay, Vec<TimeRange>)| {
            matches!(&o.kind, OverlayKind::Highlight(h) if h.full)
                && ranges
                    .iter()
                    .any(|r| r.start <= during.start && during.end <= r.end)
        };
        if self.overlays.iter().any(hides) {
            return vec![];
        }
        let mut all = vec![];
        for c in self.stages(during, cv).filter_map(|s| s.cam) {
            if c.bubble > 0.5 && !all.contains(&c.rect) {
                all.push(c.rect);
            }
        }
        all
    }
    /// Area taken by the recording while `during` lasts, where it is not under the whole camera. It ignores the zoom.
    fn recording_over(&self, during: TimeRange, cv: &Canvas) -> Option<Rect> {
        let covered = |s: &Stage| {
            s.cam
                .is_some_and(|c| c.bubble < 0.5 && c.rect.w * c.rect.h > 0.9 * cv.w * cv.h)
        };
        self.stages(during, cv)
            .filter(|s| !covered(s))
            .map(|s| s.screen.rect)
            .reduce(xform::union)
    }
    /// The layout asked for at `t`, before anything is animated.
    pub(crate) fn camera_at(&self, t: Us) -> CameraLayout {
        self.schedule.settled(t).layout
    }
    /// Whether the floating camera, were it in `layout`, would hide this part of the recording (0..1) at `t`. Not
    /// where it is not seen at all.
    pub(crate) fn camera_hides(&self, t: Us, area: Rect, layout: CameraLayout) -> bool {
        let now = self.schedule.settled(t);
        if now.layout == CameraLayout::Hidden {
            return false;
        }
        let (w, h) = self.project.output_size(1080);
        let cv = Canvas::new(w, h);
        let look = Look { layout, ..now };
        let view = self
            .segment_at(t)
            .and_then(|i| self.view_with(i, t, look, look, 1.0, &cv));
        view.is_some_and(|v| {
            let (a, b) = (
                v.at(Vec2::new(area.x, area.y)),
                v.at(Vec2::new(area.right(), area.bottom())),
            );
            // Room for the pointer and for the effect of the click.
            let seen = xform::grow(Rect::new(a.x, a.y, b.x - a.x, b.y - a.y), cv.s * 0.03);
            v.cam
                .filter(|c| c.bubble > 0.5)
                .is_some_and(|c| xform::intersect(c.rect, seen).is_some())
        })
    }
    /// Where the pointer is on the canvas, when the recording is shown.
    fn pointer_on(&self, t: Us, cv: &Canvas) -> Option<Vec2> {
        let i = self.segment_at(t)?;
        let at = self.pointer.raw(&self.map, i, t)?;
        Some(self.view(i, t, cv)?.at(at))
    }
    /// Where the face is on the canvas while the camera is more than a small picture over the screen. Without having
    /// found one, it is where people put it.
    fn face_on(&self, t: Us, cv: &Canvas) -> Option<Rect> {
        let i = self.segment_at(t)?;
        let cam = self
            .view(i, t, cv)?
            .cam
            .filter(|c| c.bubble < 0.5 && c.opacity > 0.5)?;
        let clip = self.clips.get(self.clip_of(i)?)?;
        let ClipKind::Take(take) = clip.kind else {
            return None;
        };
        let (take, style) = (self.project.takes.get(take)?, &self.project.camera);
        let src = self.map.segments[i].to_source(t);
        let face = self.faces_of(i).and_then(|f| f.at(src));
        let Some(face) = face else {
            return Some(cam.rect.sub(Rect::new(0.34, 0.12, 0.32, 0.62)));
        };
        let wanted = style.center_face.then_some(face);
        let shape = cam.rect.w / cam.rect.h.max(1e-3);
        let uv = camera::framing(take.camera_aspect(), shape, wanted, style.zoom);
        let mut x = (face.x - uv.x) / uv.w;
        if style.mirror {
            x = 1.0 - x - face.w / uv.w;
        }
        let seen = Rect::new(x, (face.y - uv.y) / uv.h, face.w / uv.w, face.h / uv.h);
        // With the hair and the neck.
        Some(xform::grow(cam.rect.sub(seen), cam.rect.h * seen.h * 0.22))
    }
    /// What somebody put over the canvas in `during`, apart from the lower thirds.
    fn placed(&self, during: TimeRange, cv: &Canvas) -> Vec<Rect> {
        (self.overlays.iter())
            .filter(|(o, ranges)| o.space == Space::Canvas && ranges.iter().any(|r| r.overlaps(&during)))
            .flat_map(|(o, _)| taken(&o.kind))
            .map(|(rect, around)| margin(cv.rect().sub(rect), around * cv.s))
            .collect()
    }
    /// What somebody put over the recording in `during`, for [`pinned`](Self::pinned).
    fn pins(&self, during: TimeRange) -> Vec<Pin<'_>> {
        (self.overlays.iter())
            .filter(|(o, ranges)| o.space == Space::Screen && ranges.iter().any(|r| r.overlaps(&during)))
            .flat_map(|(o, ranges)| taken(&o.kind).into_iter().map(move |p| (ranges.as_slice(), p)))
            .collect()
    }
    /// Where those are at `t`: they follow the zoom.
    fn pinned(&self, pins: &[Pin], t: Us, cv: &Canvas) -> Vec<Rect> {
        let there = |p: &&Pin| p.0.iter().any(|r| r.contains(t));
        if !pins.iter().any(|p| there(&p)) {
            return vec![];
        }
        let Some(view) = self.segment_at(t).and_then(|i| self.view(i, t, cv)) else {
            return vec![];
        };
        pins.iter()
            .filter(there)
            .map(|(_, (rect, around))| margin(view.full.sub(*rect), *around * view.unit))
            .collect()
    }
    fn seam_at(&self, t: Us, cv: &Canvas) -> Option<f32> {
        self.stages(TimeRange::new(t, t + 1), cv)
            .next()
            .and_then(|s| s.seam)
    }
}

/// Something stuck to the recording: when, and one of the places it takes.
type Pin<'a> = (&'a [TimeRange], (Rect, Vec2));

/// The places that an element takes, 0..1 of its space, each with what there is around it as a fraction of the unit in
/// which it is measured.
fn taken(kind: &OverlayKind) -> Vec<(Rect, Vec2)> {
    let around = |p: Vec2, by: Vec2| (Rect::new(p.x, p.y, 0.0, 0.0), by);
    let between = |points: &mut dyn Iterator<Item = Vec2>, by: f32| {
        let one = points.map(|p| Rect::new(p.x, p.y, 0.0, 0.0));
        one.reduce(xform::union).map(|r| (r, Vec2::new(by, by)))
    };
    match kind {
        OverlayKind::Text { rect, .. }
        | OverlayKind::Image { rect, .. }
        | OverlayKind::Outline { rect, .. }
        | OverlayKind::Spotlight { rect, .. }
        | OverlayKind::Motion { rect, .. } => vec![(*rect, Vec2::ZERO)],
        // The label, and what it points at.
        OverlayKind::Callout { at, label_at, .. } => vec![
            around(*label_at, Vec2::new(0.15, 0.04)),
            around(*at, Vec2::new(0.03, 0.03)),
        ],
        OverlayKind::Arrow { from, to, width, .. } => {
            Vec::from_iter(between(&mut [*from, *to].into_iter(), width * 2.0))
        }
        OverlayKind::Step { at, .. } => vec![around(*at, Vec2::new(0.04, 0.04))],
        OverlayKind::Ink { strokes } => {
            let mut points = strokes.iter().flat_map(|s| &s.points).map(|p| p.at());
            Vec::from_iter(between(&mut points, 0.01))
        }
        // These are everywhere, are seen through, or are asked for where they are drawn.
        OverlayKind::Board { .. }
        | OverlayKind::Redact { .. }
        | OverlayKind::ProgressBar { .. }
        | OverlayKind::LowerThird { .. }
        | OverlayKind::Highlight(_) => vec![],
    }
}
fn margin(r: Rect, by: Vec2) -> Rect {
    Rect::new(r.x - by.x, r.y - by.y, r.w + 2.0 * by.x, r.h + 2.0 * by.y)
}

/// [`Take::without_camera`] in the finished video.
fn without_camera(p: &Project, map: &TimelineMap) -> impl Iterator<Item = TimeRange> {
    let of = |t: &Take| -> Vec<_> {
        let absent = t.without_camera();
        absent.map(|r| Span::take(&t.id, r.start, r.end)).collect()
    };
    let absent = p.takes.iter().flat_map(of);
    merge_ranges(absent.flat_map(|s| map.resolve(&s)).collect(), 0)
        .into_iter()
        .filter(|r| r.len() >= Schedule::<Look>::FLICKER)
        // Nothing moves at the change of a clip: the camera leaves before it and comes after it.
        .map(|r| TimeRange::new(r.start - Schedule::<Look>::MOVE, r.end + 100 * MS))
}

/// When something must be hidden. A frame early or late is a leak, so it starts before and ends after.
fn hidden_ranges(map: &TimelineMap, span: &Span) -> Vec<TimeRange> {
    const TAKE_MARGIN: Us = 100 * MS;
    const FRAME: Us = 50 * MS;
    let (a, b) = (span.start.min(span.end), span.start.max(span.end));
    let mut v = map.resolve(&Span {
        start: a,
        end: b,
        ..span.clone()
    });
    match &span.anchor {
        Anchor::Timeline => {}
        // Even written as "lasting so much on the finished video", what it covers is in the recording: where
        // that plays slowly, it lasts longer.
        Anchor::Take { take } | Anchor::TakePoint { take } => {
            let src = TimeRange::new(a - TAKE_MARGIN, b + TAKE_MARGIN);
            v.extend(map.pieces(take, src).into_iter().map(|p| p.0));
        }
    }
    v.iter_mut().for_each(|r| {
        r.start = (r.start - FRAME).max(0);
        r.end = (r.end + FRAME).min(map.duration);
    });
    merge_ranges(v, 0)
}

fn chapters(p: &Project, map: &TimelineMap) -> Vec<Us> {
    let mut v: Vec<Us> = p
        .chapters
        .iter()
        .filter_map(|c| match &c.at.anchor {
            Anchor::Timeline => Some(c.at.start),
            Anchor::Take { take } | Anchor::TakePoint { take } => {
                map.source_to_timeline_or_next(take, c.at.start)
            }
        })
        .filter(|t| *t > 0 && *t < map.duration)
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn decimal_comma(p: &Project) -> bool {
    let spoken = || {
        p.takes
            .iter()
            .find_map(|t| t.transcript.as_ref().map(|t| t.lang.as_str()))
    };
    let lang = p.captions.lang.as_deref().or_else(spoken).unwrap_or("pt");
    !["en", "zh", "ja", "ko", "he", "th"]
        .iter()
        .any(|l| lang.get(..2).is_some_and(|x| x.eq_ignore_ascii_case(l)))
}
