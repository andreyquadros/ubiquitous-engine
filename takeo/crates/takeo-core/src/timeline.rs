//! Mapping between take time and timeline time.
//!
//! The map is rebuilt from the clips whenever they change and is the only place that knows about speed and
//! cuts: everything else asks it.

use crate::model::{Anchor, Clip, Highlight, MusicTrack, Origin, Overlay, OverlayKind, Project, Span};
use crate::time::{merge_ranges, subtract_ranges, TimeRange, Us, MS, SEC};

/// A stretch played without interruption at one speed. A clip with cuts gives several.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// Index in `Project::clips`.
    pub clip: usize,
    /// `None` for cards.
    pub take: Option<String>,
    pub out: TimeRange,
    pub src: TimeRange,
    pub speed: f64,
}
impl Segment {
    pub fn to_source(&self, t: Us) -> Us {
        let s = self.src.start + ((t - self.out.start) as f64 * self.speed).round() as Us;
        s.clamp(self.src.start, (self.src.end - 1).max(self.src.start))
    }
    pub fn to_timeline(&self, s: Us) -> Us {
        (self.out.start + ((s - self.src.start) as f64 / self.speed).round() as Us)
            .clamp(self.out.start, self.out.end)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TimelineMap {
    pub segments: Vec<Segment>,
    pub duration: Us,
}

/// A piece kept between two cuts that is shorter than this only flashes. It is dropped here, once, so that the
/// preview, the export, the sound and the captions agree that it does not exist.
pub(crate) const SLIVER: Us = 34 * MS;

impl TimelineMap {
    pub fn new(p: &Project) -> Self {
        Self::from_clips(&p.clips)
    }
    pub fn from_clips(clips: &[Clip]) -> Self {
        let mut at = 0;
        let mut segments = Vec::with_capacity(clips.len());
        for (i, c) in clips.iter().enumerate() {
            for (src, speed) in kept(c) {
                let d = (src.len() as f64 / speed).round() as Us;
                if d <= 0 {
                    continue;
                }
                segments.push(Segment {
                    clip: i,
                    take: c.take_id().map(str::to_string),
                    out: TimeRange::new(at, at + d),
                    src,
                    speed,
                });
                at += d;
            }
        }
        Self {
            segments,
            duration: at,
        }
    }
    /// Timeline range of a clip, by index; `None` when nothing of it is left.
    pub fn clip_range(&self, clip: usize) -> Option<TimeRange> {
        let first = self.segments.iter().find(|s| s.clip == clip)?;
        let last = self.segments.iter().rev().find(|s| s.clip == clip)?;
        Some(TimeRange::new(first.out.start, last.out.end))
    }
    /// The segment on screen at `t`. The very end belongs to the last one, so the final frame can be shown.
    pub fn at(&self, t: Us) -> Option<&Segment> {
        let i = self.segments.partition_point(|s| s.out.end <= t);
        self.segments
            .get(i)
            .or_else(|| self.segments.last())
            .filter(|_| t >= 0)
    }
    /// Every moment of the timeline that shows `src` of `take` (none if it was cut, several if duplicated).
    pub fn source_to_timeline(&self, take: &str, src: Us) -> Vec<Us> {
        self.segments
            .iter()
            .filter(|s| s.take.as_deref() == Some(take) && s.src.contains(src))
            .map(|s| s.to_timeline(src))
            .collect()
    }
    /// First timeline moment at or after `src` of `take`; for points (chapters, playhead) whose exact instant was cut.
    pub fn source_to_timeline_or_next(&self, take: &str, src: Us) -> Option<Us> {
        self.segments
            .iter()
            .filter(|s| s.take.as_deref() == Some(take) && s.src.end > src)
            .min_by_key(|s| s.src.start.max(src))
            .map(|s| s.to_timeline(src.max(s.src.start)))
    }
    /// Pieces of `range` of `take` that survive, as (timeline range, take range), in timeline order.
    pub fn pieces(&self, take: &str, range: TimeRange) -> Vec<(TimeRange, TimeRange)> {
        self.segments
            .iter()
            .filter(|s| s.take.as_deref() == Some(take))
            .filter_map(|s| {
                let src = s.src.intersect(&range)?;
                let out = TimeRange::new(s.to_timeline(src.start), s.to_timeline(src.end));
                (!out.is_empty()).then_some((out, src))
            })
            .collect()
    }
    /// Where a span shows up on the timeline. Pieces that touch are joined: a cut in the middle of a zoom must
    /// not make it zoom out and in again.
    pub fn resolve(&self, span: &Span) -> Vec<TimeRange> {
        match &span.anchor {
            Anchor::Timeline => TimeRange::new(span.start.max(0), span.end.min(self.duration))
                .intersect(&TimeRange::new(0, self.duration))
                .into_iter()
                .collect(),
            Anchor::TakePoint { take } => self
                .source_to_timeline_or_next(take, span.start)
                .map(|t| TimeRange::new(t, (t + span.range().len()).min(self.duration)))
                .filter(|r| !r.is_empty())
                .into_iter()
                .collect(),
            Anchor::Take { take } => merge_ranges(
                self.pieces(take, span.range()).into_iter().map(|p| p.0).collect(),
                0,
            ),
        }
    }
    /// When each part of a highlight is said, in the finished video, while it is on the screen during `r`. `None` when
    /// it was taken to another moment, or its end cut short: there it has a pace of its own.
    pub fn said(&self, o: &Overlay, h: &Highlight, r: TimeRange) -> Option<Vec<Us>> {
        /// For longer than this it would be an empty panel.
        const EMPTY: Us = 1200 * MS;
        if h.beats.iter().all(|b| *b < 0) {
            return None;
        }
        let at = |b: &Us| match &o.span.anchor {
            Anchor::Timeline => r.start.saturating_add(*b),
            Anchor::Take { take } | Anchor::TakePoint { take } => {
                let src = o.span.start.saturating_add(*b);
                self.source_to_timeline_or_next(take, src).unwrap_or(r.start)
            }
        };
        let all: Vec<Us> = h.beats.iter().map(at).collect();
        let (first, last) = (all.iter().min()?, all.iter().max()?);
        (*first <= r.start + EMPTY && *last <= r.end + SEC).then_some(all)
    }
    /// Where an element shows up. A highlight that was made of what is said is not shown once a part of it was cut, or it
    /// would come up over the next subject. It is back with the words. One that a person changed goes with the last of
    /// them, and stays when it was made, or taken, away from any word.
    pub fn shown(&self, o: &Overlay) -> Vec<TimeRange> {
        /// Of a word: enough to tell that it is there.
        const PART: Us = 50 * MS;
        /// When the times of the words are not known: it comes in a moment before the first one.
        const FIRST: Us = 350 * MS;
        let (OverlayKind::Highlight(h), Anchor::Take { take } | Anchor::TakePoint { take }) =
            (&o.kind, &o.span.anchor)
        else {
            return self.resolve(&o.span);
        };
        let said = |b: &Us| {
            let at = o.span.start.saturating_add(*b);
            let part = TimeRange::new(at, at.saturating_add(PART));
            let there = |s: &Segment| s.take.as_deref() == Some(take) && s.src.overlaps(&part);
            self.segments.iter().any(there)
        };
        let shown = self.resolve(&o.span);
        let all = shown.first().zip(shown.last());
        let there = match all.map(|(a, b)| TimeRange::new(a.start, b.end)) {
            None => false,
            Some(r) if o.origin == Origin::Manual => self.said(o, h, r).is_none() || h.beats.iter().any(said),
            Some(_) if h.beats.is_empty() => said(&FIRST),
            Some(_) => h.beats.iter().all(said),
        };
        if there {
            shown
        } else {
            vec![]
        }
    }
    /// Anchors a timeline range to what is on screen under it, when both ends fall in the same take.
    pub fn anchor(&self, r: TimeRange) -> Span {
        let (a, b) = (self.at(r.start), self.at((r.end - 1).max(r.start)));
        match (a, b) {
            (Some(a), Some(b)) if a.take.is_some() && a.take == b.take => {
                let (s, e) = (a.to_source(r.start), b.to_source((r.end - 1).max(r.start)) + 1);
                if e > s {
                    Span::take(a.take.as_deref().unwrap(), s, e)
                } else {
                    Span::timeline(r.start, r.end)
                }
            }
            _ => Span::timeline(r.start, r.end),
        }
    }
}

/// Music that went to the end of the video still does when the video grows from `before` to `now`. When it gets
/// shorter nothing changes: what is beyond the end is not heard, and is there if the video grows back.
pub fn keep_music(music: &mut [MusicTrack], before: Us, now: Us) {
    for m in music {
        if m.span.anchor == Anchor::Timeline && before > 0 && m.span.end >= before {
            m.span.end = m.span.end.max(now);
        }
    }
}

/// What is shown of a clip, in order, split where the speed changes.
fn kept(c: &Clip) -> Vec<(TimeRange, f64)> {
    let cuts: Vec<TimeRange> = c.cuts.iter().filter(|k| !k.dismissed).map(|k| k.range).collect();
    let cuts = merge_ranges(cuts, SLIVER - 1);
    let mut out: Vec<(TimeRange, f64)> = vec![];
    for piece in subtract_ranges(c.range, &cuts) {
        if piece.len() < SLIVER && piece.len() < c.range.len() {
            continue;
        }
        let mut edges = vec![piece.start, piece.end];
        for s in &c.speeds {
            edges.extend(
                [s.range.start, s.range.end]
                    .into_iter()
                    .filter(|e| *e > piece.start && *e < piece.end),
            );
        }
        edges.sort_unstable();
        edges.dedup();
        for w in edges.windows(2) {
            let r = TimeRange::new(w[0], w[1]);
            let speed = c
                .speeds
                .iter()
                .rev()
                .find(|s| s.range.contains(r.start))
                .map_or(1.0, |s| s.speed);
            let speed = if speed.is_finite() {
                speed.clamp(Clip::MIN_SPEED, Clip::MAX_SPEED)
            } else {
                1.0
            };
            match out.last_mut() {
                Some((l, v)) if l.end == r.start && *v == speed => l.end = r.end,
                _ => out.push((r, speed)),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Card, Cut, CutReason, SpeedSpan, Take};

    fn project() -> Project {
        let take = Take {
            id: "a".into(),
            duration: 20 * SEC,
            ..Default::default()
        };
        let mut p = Project::from_take("t", take);
        p.clips = vec![
            Clip::card(Card::default(), 2 * SEC),
            Clip {
                cuts: vec![
                    Cut::new(4 * SEC, 6 * SEC, CutReason::Silence),
                    Cut {
                        dismissed: true,
                        ..Cut::new(SEC, 2 * SEC, CutReason::Filler)
                    },
                ],
                speeds: vec![SpeedSpan {
                    range: TimeRange::new(6 * SEC, 10 * SEC),
                    speed: 2.0,
                    origin: Origin::Auto,
                }],
                ..Clip::take("a", 0, 12 * SEC)
            },
        ];
        p
    }
    #[test]
    fn cuts_and_speed_move_everything_after_them() {
        let m = TimelineMap::new(&project());
        assert_eq!(m.duration, 10 * SEC);
        assert_eq!(m.source_to_timeline("a", SEC), vec![3 * SEC]);
        assert_eq!(m.source_to_timeline("a", 5 * SEC), Vec::<Us>::new());
        assert_eq!(m.source_to_timeline_or_next("a", 5 * SEC), Some(6 * SEC));
        assert_eq!(m.source_to_timeline("a", 8 * SEC), vec![7 * SEC]);
        assert_eq!(m.at(7 * SEC).unwrap().to_source(7 * SEC), 8 * SEC);
        assert!(m.at(SEC).unwrap().take.is_none());
        assert_eq!(m.at(10 * SEC).unwrap().clip, 1);
        assert_eq!(m.clip_range(1), Some(TimeRange::new(2 * SEC, 10 * SEC)));
    }
    #[test]
    fn a_span_across_a_cut_stays_whole() {
        let m = TimelineMap::new(&project());
        assert_eq!(
            m.resolve(&Span::take("a", 3 * SEC, 11 * SEC)),
            vec![TimeRange::new(5 * SEC, 9 * SEC)]
        );
        assert!(m.resolve(&Span::take("a", 4 * SEC, 6 * SEC)).is_empty());
        assert_eq!(
            m.resolve(&Span::take_point("a", 5 * SEC, 3 * SEC)),
            vec![TimeRange::new(6 * SEC, 9 * SEC)]
        );
        assert!(m.resolve(&Span::timeline(11 * SEC, 12 * SEC)).is_empty());
    }
    /// Of three words, said 0.3 s, 0.8 s and 1.3 s after it begins, in a take of 20 s that nobody cut.
    fn highlight(at: Us, origin: Origin) -> Overlay {
        let beats = vec![300 * MS, 800 * MS, 1300 * MS];
        Overlay {
            span: Span::take_point("a", at, 3 * SEC),
            kind: OverlayKind::Highlight(Highlight {
                text: "Salve antes de".into(),
                beats,
                ..Default::default()
            }),
            origin,
            ..Default::default()
        }
    }
    fn uncut() -> Project {
        let mut p = project();
        p.clips = vec![Clip::take("a", 0, 20 * SEC)];
        p
    }
    #[test]
    fn a_highlight_comes_with_the_voice_while_it_is_there() {
        let m = TimelineMap::new(&uncut());
        let said = |o: &Overlay| {
            let OverlayKind::Highlight(h) = &o.kind else {
                panic!()
            };
            m.said(o, h, m.shown(o)[0])
        };
        let words = Some(vec![10_300 * MS, 10_800 * MS, 11_300 * MS]);
        let taken = |from: Us, to: Us| {
            let mut o = highlight(10 * SEC, Origin::Manual);
            o.take_to(Span::take_point("a", from, to - from));
            said(&o)
        };
        assert_eq!(taken(10 * SEC, 13 * SEC), words);
        // A little to each side, longer and shorter.
        for (from, to) in [
            (9100, 12100),
            (9100, 13000),
            (10_700, 13_700),
            (10_700, 13_000),
            (9500, 10_300),
        ] {
            assert_eq!(taken(from * MS, to * MS), words, "{from} {to}");
        }
        // Nobody says it there, or it would be empty for too long, or the last words would never be read.
        for (from, to) in [
            (14_000, 17_000),
            (11_400, 14_400),
            (8000, 13_000),
            (2000, 5000),
            (9600, 10_200),
        ] {
            assert_eq!(taken(from * MS, to * MS), None, "{from} {to}");
        }
        // Somewhere that is not in the recording there is nothing to follow.
        let mut o = highlight(10 * SEC, Origin::Manual);
        o.take_to(Span::timeline(10 * SEC, 13 * SEC));
        assert_eq!(said(&o), None);
        // On the timeline the times are from where it begins.
        let mut o = highlight(0, Origin::Manual);
        o.span = Span::timeline(5 * SEC, 8 * SEC);
        assert_eq!(said(&o), Some(vec![5300 * MS, 5800 * MS, 6300 * MS]));
    }
    #[test]
    fn a_highlight_goes_with_its_words() {
        let shown = |o: &Overlay, from: Us, to: Us| {
            let mut p = uncut();
            p.clips[0].cuts = vec![Cut::new(from * MS, to * MS, CutReason::Manual)];
            !TimelineMap::new(&p).shown(o).is_empty()
        };
        let [auto, ai, hand] = [Origin::Auto, Origin::Ai, Origin::Manual].map(|o| highlight(10 * SEC, o));
        // Pauses around it, and the end of a word.
        for (from, to) in [(5000, 10_250), (11_600, 15_000), (10_400, 10_750)] {
            for o in [&auto, &ai, &hand] {
                assert!(shown(o, from, to), "{from} {to}");
            }
        }
        // One of the words, or the first, or the last: what somebody wrote by hand is still theirs.
        for (from, to) in [(10_700, 11_200), (5000, 10_600), (11_200, 15_000)] {
            for (o, stays) in [(&auto, false), (&ai, false), (&hand, true)] {
                assert_eq!(shown(o, from, to), stays, "{from} {to} {:?}", o.origin);
            }
        }
        // All of them, with what is around or without it.
        for (from, to) in [(10_200, 11_700), (5000, 15_000)] {
            for o in [&auto, &ai, &hand] {
                assert!(!shown(o, from, to), "{from} {to} {:?}", o.origin);
            }
        }
        // Taken where nobody says it, it has nothing to do with them.
        let mut far = hand.clone();
        far.take_to(Span::take_point("a", 15 * SEC, 3 * SEC));
        assert!(shown(&far, 5000, 14_000));
        // Without times, what counts is where it begins.
        let mut plain = auto.clone();
        if let OverlayKind::Highlight(h) = &mut plain.kind {
            h.beats.clear();
        }
        assert!(shown(&plain, 10_500, 15_000) && !shown(&plain, 10_200, 10_600));
        plain.origin = Origin::Manual;
        assert!(shown(&plain, 10_200, 10_600));
    }
    #[test]
    fn slivers_between_cuts_do_not_flash() {
        let c = Clip {
            cuts: vec![
                Cut::new(SEC, 2 * SEC, CutReason::Silence),
                Cut::new(2 * SEC + 20 * MS, 3 * SEC, CutReason::Silence),
            ],
            ..Clip::take("a", 0, 4 * SEC)
        };
        assert_eq!(TimelineMap::from_clips(&[c]).segments.len(), 2);
    }
    #[test]
    fn anchoring_is_the_inverse_of_resolving() {
        let m = TimelineMap::new(&project());
        let r = TimeRange::new(3 * SEC, 5 * SEC);
        assert_eq!(m.resolve(&m.anchor(r)), vec![r]);
        assert_eq!(m.anchor(TimeRange::new(0, SEC)), Span::timeline(0, SEC));
    }
}
