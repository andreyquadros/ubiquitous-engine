//! Mapping between take time and timeline time.
//!
//! The map is rebuilt from the clips whenever they change and is the only place that knows about speed and
//! cuts: everything else asks it.

use crate::model::{Anchor, Clip, MusicTrack, Project, Span};
use crate::time::{merge_ranges, subtract_ranges, TimeRange, Us, MS};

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
    use crate::model::{Card, Cut, CutReason, Origin, SpeedSpan, Take};
    use crate::time::SEC;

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
