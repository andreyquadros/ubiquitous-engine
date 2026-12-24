//! Stretches of the timeline that play one recording forwards without a jump of the person's making.
//!
//! Splitting a clip and leaving both halves side by side changes nothing on screen, so whatever follows the
//! recording (a zoom, a caption) must not stop at the split. Cuts and speed changes do not end a run either.

use crate::model::Project;
use crate::time::{merge_ranges, TimeRange, Us};
use crate::timeline::{Segment, TimelineMap};

pub(crate) struct Run<'a> {
    pub take: &'a str,
    pub src: TimeRange,
    pub out: TimeRange,
    /// Never empty; source and timeline both increase.
    segs: &'a [Segment],
}

/// Where a piece of the recording ended up.
pub(crate) struct Placed {
    pub out: TimeRange,
    /// Take time that survived the cuts.
    pub kept: Us,
    pub max_speed: f64,
}

impl Run<'_> {
    /// What is left of the recording.
    pub fn pieces(&self) -> Vec<TimeRange> {
        merge_ranges(self.segs.iter().map(|s| s.src).collect(), 0)
    }
    pub fn place(&self, r: TimeRange) -> Option<Placed> {
        let first = self.segs.partition_point(|s| s.src.end <= r.start);
        let mut found: Option<Placed> = None;
        for s in &self.segs[first..] {
            if s.src.start >= r.end {
                break;
            }
            let Some(src) = s.src.intersect(&r) else { continue };
            let out = TimeRange::new(s.to_timeline(src.start), s.to_timeline(src.end));
            match &mut found {
                Some(p) => {
                    p.out.end = p.out.end.max(out.end);
                    p.kept += src.len();
                    p.max_speed = p.max_speed.max(s.speed);
                }
                None => {
                    found = Some(Placed {
                        out,
                        kept: src.len(),
                        max_speed: s.speed,
                    })
                }
            }
        }
        found.filter(|p| !p.out.is_empty())
    }
    /// Timeline instant of a recorded one; `None` when it was cut.
    pub fn to_timeline(&self, src: Us) -> Option<Us> {
        let i = self.segs.partition_point(|s| s.src.end <= src);
        self.segs
            .get(i)
            .filter(|s| s.src.contains(src))
            .map(|s| s.to_timeline(src))
    }
    pub fn to_source(&self, out: Us) -> Us {
        let i = self.segs.partition_point(|s| s.out.end <= out);
        self.segs[i.min(self.segs.len() - 1)].to_source(out)
    }
    /// Take range that shows up as `out`.
    pub fn source_range(&self, out: TimeRange) -> TimeRange {
        TimeRange::new(
            self.to_source(out.start),
            self.to_source((out.end - 1).max(out.start)) + 1,
        )
    }
}

pub(crate) fn runs<'a>(p: &'a Project, map: &'a TimelineMap) -> Vec<Run<'a>> {
    let mut v: Vec<Run<'a>> = vec![];
    let mut from = 0;
    let segs = &map.segments;
    for i in 1..=segs.len() {
        if i < segs.len() && continues(p, &segs[i - 1], &segs[i]) {
            continue;
        }
        let part = &segs[from..i];
        from = i;
        let (a, b) = (&part[0], &part[part.len() - 1]);
        let (Some(take), Some(ca), Some(cb)) = (a.take.as_deref(), p.clips.get(a.clip), p.clips.get(b.clip))
        else {
            continue;
        };
        v.push(Run {
            take,
            src: TimeRange::new(ca.range.start, cb.range.end),
            out: TimeRange::new(a.out.start, b.out.end),
            segs: part,
        });
    }
    v
}

fn continues(p: &Project, a: &Segment, b: &Segment) -> bool {
    if a.clip == b.clip {
        return true;
    }
    b.clip == a.clip + 1
        && a.take.is_some()
        && a.take == b.take
        && match (p.clips.get(a.clip), p.clips.get(b.clip)) {
            (Some(x), Some(y)) => x.range.end == y.range.start && y.transition.is_none(),
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Card, Clip, Cut, CutReason, Take};
    use crate::time::SEC;

    #[test]
    fn a_split_does_not_end_a_run_but_a_card_and_a_jump_do() {
        let mut p = Project::from_take(
            "t",
            Take {
                id: "a".into(),
                duration: 20 * SEC,
                ..Default::default()
            },
        );
        let mut first = Clip::take("a", 0, 5 * SEC);
        first.cuts = vec![Cut::new(SEC, 2 * SEC, CutReason::Silence)];
        p.clips = vec![
            first,
            Clip::take("a", 5 * SEC, 10 * SEC),
            Clip::card(Card::default(), SEC),
            Clip::take("a", 10 * SEC, 12 * SEC),
            Clip::take("a", 14 * SEC, 16 * SEC),
        ];
        let map = TimelineMap::new(&p);
        let r = runs(&p, &map);
        let got: Vec<_> = r.iter().map(|r| (r.src, r.out)).collect();
        let s = |a, b| TimeRange::new(a * SEC, b * SEC);
        assert_eq!(
            got,
            [
                (s(0, 10), s(0, 9)),
                (s(10, 12), s(10, 12)),
                (s(14, 16), s(12, 14))
            ]
        );
        assert_eq!(r[0].to_timeline(6 * SEC), Some(5 * SEC));
        assert_eq!(r[0].to_timeline(3 * SEC / 2), None);
        assert_eq!(r[0].source_range(s(0, 6)), s(0, 7));
        let k = r[0].place(s(0, 7)).unwrap();
        assert_eq!((k.out, k.kept), (s(0, 6), 6 * SEC));
    }
}
