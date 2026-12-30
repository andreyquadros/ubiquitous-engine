//! What the panels of the editor share: the document, what is selected and where the needle is.

use super::doc::Doc;
use super::text::*;
use crate::said::sentence;
use std::time::{Duration, Instant};
use takeo_core::autoedit::uncover;
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{TimeRange, Us, MS, SEC};
use takeo_core::timeline::TimelineMap;

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Sel {
    #[default]
    None,
    Clip(Id),
    /// Something hidden: a stretch of the recording between two that are shown.
    Cut {
        take: Id,
        range: TimeRange,
    },
    Zoom(Id),
    Overlay(Id),
    Camera(Id),
    Full(Id),
    Music(Id),
    Chapter(Id),
}
impl Sel {
    pub fn id(&self) -> Option<&Id> {
        match self {
            Sel::None | Sel::Cut { .. } => None,
            Sel::Clip(i)
            | Sel::Zoom(i)
            | Sel::Overlay(i)
            | Sel::Camera(i)
            | Sel::Full(i)
            | Sel::Music(i)
            | Sel::Chapter(i) => Some(i),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Look,
    Zoom,
    Camera,
    Pointer,
    Captions,
    Elements,
    Sound,
    Brand,
    Publish,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Transcript,
    Assistant,
}

pub struct Toast {
    pub text: String,
    pub bad: bool,
    /// Offers to undo while the document is still at this version: later, it would undo something else.
    pub undo: Option<u64>,
    pub since: Instant,
}
impl Toast {
    pub const TIME: Duration = Duration::from_millis(4500);
}

pub struct Desk {
    pub doc: Doc,
    pub sel: Sel,
    pub range: Option<TimeRange>,
    pub playhead: Us,
    pub playing: bool,
    pub tab: Tab,
    pub side: Option<Side>,
    pub toast: Option<Toast>,
    /// Requests to the preview, attended at the end of the pass.
    pub seek: Option<Us>,
    pub play: Option<bool>,
    /// Requests that need a window of the system or a worker.
    pub ask: Option<Ask>,
    /// The person took the needle somewhere, and the transcript did not go there yet.
    pub taken: bool,
    pub drawing: bool,
    /// The face of the person is being looked for.
    pub looking: bool,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    PickBackground,
    PickMusic,
    PickImage,
    PickLogo,
    PickVideo,
    /// Replaces the picture of an element.
    ReplaceImage(Id),
    Record,
    AutoEdit,
    OpenAiSettings,
    /// Zooms on the clicks, made again with this strength.
    AutoZoom(f32),
    /// Looks for the person's face again.
    Face,
    /// The camera takes the screen where the person just talks.
    Talk,
    Translate(String),
    Metadata,
    Motion(String),
    /// Picks the pen up, or puts it down keeping what was drawn.
    Pen,
    /// A whiteboard with the pen in the hand.
    Board,
}

impl Desk {
    pub fn new(doc: Doc) -> Self {
        Self {
            doc,
            sel: Sel::None,
            range: None,
            playhead: 0,
            playing: false,
            tab: Tab::Look,
            side: None,
            toast: None,
            seek: None,
            play: None,
            ask: None,
            taken: false,
            drawing: false,
            looking: false,
        }
    }
    pub fn p(&self) -> &Project {
        self.doc.p()
    }
    pub fn go(&mut self, t: Us) {
        self.show(t);
        self.taken = true;
    }
    /// The needle where something new can be seen, or back inside the video. The person did not take it there, and may
    /// be reading another part of the transcript.
    pub fn show(&mut self, t: Us) {
        self.playhead = t.clamp(0, (self.doc.duration() - 1).max(0));
        self.seek = Some(self.playhead);
    }
    pub fn select(&mut self, s: Sel) {
        self.range = None;
        self.sel = s;
    }
    pub fn say(&mut self, text: impl Into<String>, undo: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            bad: false,
            undo: undo.then(|| self.doc.rev()),
            since: Instant::now(),
        });
    }
    pub fn complain(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: sentence(text.into()),
            bad: true,
            undo: None,
            since: Instant::now(),
        });
    }
    /// Forgets a selection whose element is gone (undo, automatic edit).
    pub fn tidy(&mut self) {
        let p = self.doc.p();
        let there = match &self.sel {
            Sel::None => true,
            Sel::Clip(i) => p.clips.iter().any(|c| c.id == *i),
            Sel::Cut { take, range } => gaps(p, self.doc.map())
                .iter()
                .any(|g| g.take == *take && g.src == *range),
            Sel::Zoom(i) => p.zooms.iter().any(|c| c.id == *i),
            Sel::Overlay(i) => p.overlays.iter().any(|c| c.id == *i),
            Sel::Camera(i) => p.camera_spans.iter().any(|c| c.id == *i),
            Sel::Full(i) => p.full_spans.iter().any(|c| c.id == *i),
            Sel::Music(i) => p.music.iter().any(|c| c.id == *i),
            Sel::Chapter(i) => p.chapters.iter().any(|c| c.id == *i),
        };
        if !there {
            self.sel = Sel::None;
        }
        let end = self.doc.duration();
        self.range = self.range.and_then(|r| r.intersect(&TimeRange::new(0, end)));
        if self.playhead >= end && end > 0 {
            self.show(end);
        }
    }

    // --- actions reachable from several places

    /// The next `len` of video from the needle, moved back if it does not fit.
    pub fn here(&self, len: Us) -> TimeRange {
        if let Some(r) = self.range {
            return r;
        }
        let end = self.doc.duration();
        let len = len.min(end);
        let start = self.playhead.min(end - len).max(0);
        TimeRange::new(start, start + len)
    }
    /// Something new. On the screen it is there to be seen: where the camera has the whole picture, it gives it back.
    pub fn put(&mut self, op: EditOp) -> bool {
        let mut ops = uncover(self.p(), self.doc.map(), &op);
        let covered = !ops.is_empty();
        ops.push(op);
        let done = self.doc.edit(&ops, None);
        if done && covered {
            self.say(t(K::CameraGaveWay), true);
        }
        done
    }
    pub fn add_zoom(&mut self) {
        let r = free(
            &self.doc.map().clone(),
            self.p().zooms.iter().map(|z| &z.span),
            self.here(4 * SEC),
        );
        let Some(r) = r else {
            self.complain(t(K::NoRoomHere));
            return;
        };
        let zoom = Zoom {
            span: self.doc.map().anchor(r),
            focus: ZoomFocus::FollowCursor,
            ..Default::default()
        };
        let sel = Sel::Zoom(zoom.id.clone());
        if self.put(EditOp::PutZoom { zoom }) {
            self.select(sel);
        }
    }
    pub fn add_full(&mut self) {
        let r = free(
            &self.doc.map().clone(),
            self.p().full_spans.iter().map(|z| &z.span),
            self.here(6 * SEC),
        );
        let Some(r) = r else {
            self.complain(t(K::NoRoomHere));
            return;
        };
        let span = FullSpan {
            id: new_id("full"),
            span: self.doc.map().anchor(r),
            camera: true,
            origin: Origin::Manual,
        };
        let sel = Sel::Full(span.id.clone());
        if self.put(EditOp::PutFullSpan { span }) {
            self.select(sel);
        }
    }
    pub fn add_camera(&mut self, layout: CameraLayout) {
        let span = CameraSpan {
            id: new_id("camera"),
            span: self.doc.map().anchor(self.here(6 * SEC)),
            layout,
            origin: Origin::Manual,
        };
        let sel = Sel::Camera(span.id.clone());
        if self.doc.op(EditOp::PutCameraSpan { span }) {
            self.select(sel);
        }
    }
    /// An element at the needle. What points at the recording follows it through later cuts.
    pub fn add_overlay(&mut self, kind: OverlayKind, space: Space, len: Us) {
        let r = self.here(len);
        let map = self.doc.map();
        let span = match map.at(r.start) {
            Some(seg) => match &seg.take {
                Some(take) => Span::take_point(take, seg.to_source(r.start), r.len()),
                None => Span::timeline(r.start, r.end),
            },
            None => Span::timeline(r.start, r.end),
        };
        // Whatever hides or covers must last as long as what it covers.
        let span = match kind {
            OverlayKind::Redact { .. } | OverlayKind::Board { .. } => map.anchor(r),
            OverlayKind::ProgressBar { .. } => Span::timeline(0, self.doc.duration()),
            _ => span,
        };
        // Over a card there is no recording to stick to.
        let space = if matches!(map.at(r.start), Some(s) if s.take.is_some()) {
            space
        } else {
            Space::Canvas
        };
        let enter = match kind {
            OverlayKind::Arrow { .. } | OverlayKind::Outline { .. } => AnimationKind::Draw,
            OverlayKind::Step { .. } | OverlayKind::Callout { .. } => AnimationKind::Pop,
            OverlayKind::Board { .. } | OverlayKind::Spotlight { .. } | OverlayKind::Image { .. } => {
                AnimationKind::Fade
            }
            OverlayKind::Redact { .. } => AnimationKind::None,
            _ => AnimationKind::Rise,
        };
        let overlay = Overlay {
            span,
            space,
            kind,
            enter: Animation {
                kind: enter,
                ..Default::default()
            },
            exit: Animation {
                kind: AnimationKind::Fade,
                duration: 250 * MS,
            },
            ..Default::default()
        };
        let sel = Sel::Overlay(overlay.id.clone());
        // The entrance hides it at its first instant: show it already in place, with every word there.
        let there = match overlay.kind {
            OverlayKind::Highlight(_) => 1500 * MS,
            _ => 600 * MS,
        };
        if self.put(EditOp::PutOverlay {
            overlay: Box::new(overlay),
        }) {
            self.select(sel);
            if !self.playing {
                self.show((r.start + there).min(r.end - 1));
            }
        }
    }
    pub fn add_chapter(&mut self) {
        let at = self.playhead;
        let at = match self.doc.map().at(at) {
            Some(s) if s.take.is_some() => {
                Span::take_point(s.take.as_deref().unwrap_or_default(), s.to_source(at), 0)
            }
            _ => Span::timeline(at, at),
        };
        let chapter = Chapter {
            id: new_id("chapter"),
            title: tf(K::ChapterN, &[("n", &(self.p().chapters.len() + 1))]),
            at,
            origin: Origin::Manual,
        };
        let sel = Sel::Chapter(chapter.id.clone());
        if self.doc.op(EditOp::PutChapter { chapter }) {
            self.select(sel);
        }
    }
    pub fn add_card(&mut self, index: usize, card: Card) {
        let before: Vec<Id> = self.p().clips.iter().map(|c| c.id.clone()).collect();
        if self.doc.op(EditOp::InsertCard {
            index,
            card,
            duration: 3500 * MS,
        }) {
            let new = self.p().clips.iter().position(|c| !before.contains(&c.id));
            if let Some(i) = new {
                let id = self.p().clips[i].id.clone();
                if let Some(r) = self.doc.map().clip_range(i) {
                    self.show(r.start + 1200 * MS);
                }
                self.select(Sel::Clip(id));
            }
        }
    }
    pub fn split(&mut self) {
        let at = self.playhead;
        if !self.doc.op(EditOp::Split { at }) {
            self.doc.error = None;
            self.complain(t(K::CannotSplit));
        }
    }
    /// The key Delete: the range, or whatever is selected.
    pub fn delete(&mut self) {
        if let Some(r) = self.range.take() {
            if self.doc.op(EditOp::CutRange {
                start: r.start,
                end: r.end,
            }) {
                self.show(r.start);
                self.say(tf(K::CutDone, &[("n", &super::doc::length(r.len()))]), true);
            }
            return;
        }
        let op = match &self.sel {
            Sel::None | Sel::Cut { .. } => return,
            Sel::Clip(id) => EditOp::DeleteClip { id: id.clone() },
            s => match s.id() {
                Some(id) => EditOp::Remove { id: id.clone() },
                None => return,
            },
        };
        if self.doc.op(op) {
            self.sel = Sel::None;
        }
    }
    pub fn restore(&mut self, take: &Id, r: TimeRange) {
        if self.doc.op(EditOp::RestoreRange {
            take: take.clone(),
            start: r.start,
            end: r.end,
        }) {
            self.sel = Sel::None;
            self.say(tf(K::RestoredDone, &[("n", &super::doc::length(r.len()))]), true);
        }
    }
    pub fn undo(&mut self) {
        if self.doc.undo() {
            self.tidy();
            self.toast = None;
        }
    }
    pub fn redo(&mut self) {
        if self.doc.redo() {
            self.tidy();
            self.toast = None;
        }
    }
}

/// The part of `r` that no span of the list covers, starting at `r.start`; `None` when there is no useful room.
pub fn free<'a>(map: &TimelineMap, list: impl Iterator<Item = &'a Span>, r: TimeRange) -> Option<TimeRange> {
    let taken: Vec<TimeRange> = list.flat_map(|s| map.resolve(s)).collect();
    if taken.iter().any(|t| t.contains(r.start)) {
        return None;
    }
    let end = taken
        .iter()
        .filter(|t| t.start > r.start)
        .map(|t| t.start)
        .min()
        .unwrap_or(r.end);
    let r = TimeRange::new(r.start, r.end.min(end));
    (r.len() >= 300 * MS).then_some(r)
}

/// Something of a recording that is not shown, and where it is missing.
#[derive(Debug, Clone, PartialEq)]
pub struct Gap {
    pub take: Id,
    pub clip: usize,
    pub src: TimeRange,
    /// Timeline time of the seam.
    pub at: Us,
    pub reason: CutReason,
}
pub fn gaps(p: &Project, map: &TimelineMap) -> Vec<Gap> {
    let mut out = vec![];
    let mut seg = 0;
    let mut end = 0;
    for (i, c) in p.clips.iter().enumerate() {
        let Some(take) = c.take_id() else {
            while map.segments.get(seg).is_some_and(|s| s.clip == i) {
                end = map.segments[seg].out.end;
                seg += 1;
            }
            continue;
        };
        let mut at = c.range.start;
        let mut push = |from: Us, to: Us, seam: Us| {
            // Shorter than a frame or two is rounding, not something a person cut.
            if to - from < 20 * MS {
                return;
            }
            let src = TimeRange::new(from, to);
            let reason = c
                .cuts
                .iter()
                .filter(|k| !k.dismissed && k.range.overlaps(&src))
                .max_by_key(|k| k.range.intersect(&src).map_or(0, |r| r.len()))
                .map_or(CutReason::Manual, |k| k.reason);
            out.push(Gap {
                take: take.to_owned(),
                clip: i,
                src,
                at: seam,
                reason,
            });
        };
        while let Some(s) = map.segments.get(seg).filter(|s| s.clip == i) {
            push(at, s.src.start, s.out.start);
            at = s.src.end;
            end = s.out.end;
            seg += 1;
        }
        push(at, c.range.end, end);
    }
    out
}

/// The same span moved to `r` of the finished video, keeping the way it is anchored whenever that is possible.
pub fn respan(map: &TimelineMap, old: &Span, r: TimeRange) -> Span {
    match &old.anchor {
        Anchor::Timeline => Span::timeline(r.start, r.end),
        Anchor::Take { .. } => map.anchor(r),
        Anchor::TakePoint { .. } => match map.at(r.start) {
            Some(s) => match &s.take {
                Some(take) => Span::take_point(take, s.to_source(r.start), r.len()),
                None => Span::timeline(r.start, r.end),
            },
            None => Span::timeline(r.start, r.end),
        },
    }
}
/// The edit that gives the selected element this place on the timeline.
pub fn place(p: &Project, map: &TimelineMap, sel: &Sel, r: TimeRange) -> Option<EditOp> {
    fn find<T: Clone>(list: &[T], hit: impl Fn(&T) -> bool) -> Option<T> {
        list.iter().find(|e| hit(e)).cloned()
    }
    Some(match sel {
        Sel::Zoom(id) => {
            let mut zoom = find(&p.zooms, |e| e.id == *id)?;
            zoom.span = respan(map, &zoom.span, r);
            EditOp::PutZoom { zoom }
        }
        Sel::Overlay(id) => {
            let mut o = find(&p.overlays, |e| e.id == *id)?;
            o.take_to(respan(map, &o.span, r));
            EditOp::PutOverlay { overlay: Box::new(o) }
        }
        Sel::Camera(id) => {
            let mut span = find(&p.camera_spans, |e| e.id == *id)?;
            span.span = respan(map, &span.span, r);
            EditOp::PutCameraSpan { span }
        }
        Sel::Full(id) => {
            let mut span = find(&p.full_spans, |e| e.id == *id)?;
            span.span = respan(map, &span.span, r);
            EditOp::PutFullSpan { span }
        }
        Sel::Music(id) => {
            let mut track = find(&p.music, |e| e.id == *id)?;
            track.span = respan(map, &track.span, r);
            EditOp::PutMusic { track }
        }
        Sel::Chapter(id) => {
            let mut chapter = find(&p.chapters, |e| e.id == *id)?;
            // A chapter is a point: it stays glued to what is being said there.
            chapter.at = match map.at(r.start) {
                Some(s) if s.take.is_some() => {
                    Span::take_point(s.take.as_deref().unwrap_or_default(), s.to_source(r.start), 0)
                }
                _ => Span::timeline(r.start, r.start),
            };
            EditOp::PutChapter { chapter }
        }
        Sel::None | Sel::Clip(_) | Sel::Cut { .. } => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        let mut p = Project::from_take(
            "x",
            Take {
                id: "a".into(),
                duration: 20 * SEC,
                ..Default::default()
            },
        );
        p.clips[0].cuts = vec![
            Cut::new(0, SEC, CutReason::Silence),
            Cut::new(5 * SEC, 7 * SEC, CutReason::Filler),
            Cut {
                dismissed: true,
                ..Cut::new(9 * SEC, 10 * SEC, CutReason::Silence)
            },
            Cut::new(18 * SEC, 25 * SEC, CutReason::Manual),
        ];
        p
    }

    #[test]
    fn every_hidden_stretch_has_a_seam_where_it_is_missing() {
        let p = project();
        let g = gaps(&p, &TimelineMap::new(&p));
        let got: Vec<_> = g
            .iter()
            .map(|g| (g.src.start / SEC, g.src.end / SEC, g.at / SEC, g.reason))
            .collect();
        assert_eq!(
            got,
            [
                (0, 1, 0, CutReason::Silence),
                (5, 7, 4, CutReason::Filler),
                (18, 20, 15, CutReason::Manual)
            ]
        );
    }
    #[test]
    fn a_highlight_that_is_moved_still_knows_when_it_is_said() {
        let mut p = project();
        p.clips[0].speeds = vec![SpeedSpan {
            range: TimeRange::new(11 * SEC, 13 * SEC),
            speed: 2.0,
            origin: Origin::Manual,
        }];
        let beats = vec![300 * MS, 900 * MS, 1700 * MS];
        for take in [true, false] {
            let map = TimelineMap::new(&p);
            let span = match take {
                true => Span::take_point("a", 12 * SEC, 4 * SEC),
                false => Span::timeline(SEC, 5 * SEC),
            };
            p.overlays = vec![Overlay {
                id: "h".into(),
                span: span.clone(),
                kind: OverlayKind::Highlight(Highlight {
                    beats: beats.clone(),
                    ..Default::default()
                }),
                ..Default::default()
            }];
            let was = map.resolve(&span)[0];
            // When each part comes, on the recording.
            let put = |r: TimeRange| {
                let Some(EditOp::PutOverlay { overlay }) = place(&p, &map, &Sel::Overlay("h".into()), r)
                else {
                    panic!()
                };
                let OverlayKind::Highlight(h) = &overlay.kind else {
                    panic!()
                };
                let from = overlay.span.start;
                (from, h.beats.iter().map(|b| b + from).collect::<Vec<_>>())
            };
            let said: Vec<Us> = beats.iter().map(|b| b + span.start).collect();
            for (a, b) in [
                (-1500, 0),
                (-1, 0),
                (0, 0),
                (700, 0),
                (3000, 0),
                (-300, -300),
                (900, 900),
                (0, 1000),
            ] {
                let (from, all) = put(TimeRange::new(was.start + a * MS, was.end + b * MS));
                assert_eq!(all, said, "{a} {b}");
                assert_eq!(from != span.start, a != 0, "{a} {b}");
            }
        }
    }
    #[test]
    fn restoring_a_seam_brings_back_exactly_that() {
        let mut p = project();
        let g = gaps(&p, &TimelineMap::new(&p));
        takeo_core::ops::apply(
            &mut p,
            &EditOp::RestoreRange {
                take: g[1].take.clone(),
                start: g[1].src.start,
                end: g[1].src.end,
            },
        )
        .unwrap();
        let map = TimelineMap::new(&p);
        assert_eq!(map.duration, 17 * SEC);
        assert_eq!(gaps(&p, &map).len(), 2);
    }
    #[test]
    fn a_moved_element_keeps_its_way_of_being_anchored() {
        let p = project();
        let map = TimelineMap::new(&p);
        let to = TimeRange::new(6 * SEC, 8 * SEC);
        let s = respan(&map, &Span::take_point("a", 0, SEC), to);
        assert_eq!(s, Span::take_point("a", 9 * SEC, 2 * SEC));
        assert_eq!(map.resolve(&s), [to]);
        let z = respan(&map, &Span::take("a", 0, SEC), to);
        assert!(matches!(z.anchor, Anchor::Take { .. }));
        assert_eq!(map.resolve(&z), [to]);
        assert_eq!(
            respan(&map, &Span::timeline(0, 1), to),
            Span::timeline(to.start, to.end)
        );
    }
    #[test]
    fn a_new_zoom_uses_only_the_room_there_is() {
        let p = project();
        let map = TimelineMap::new(&p);
        let spans = [Span::timeline(3 * SEC, 5 * SEC)];
        let r = free(&map, spans.iter(), TimeRange::new(SEC, 6 * SEC));
        assert_eq!(r, Some(TimeRange::new(SEC, 3 * SEC)));
        assert_eq!(free(&map, spans.iter(), TimeRange::new(4 * SEC, 6 * SEC)), None);
    }
}
