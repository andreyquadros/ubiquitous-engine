//! Time is always an integer number of microseconds. Floating-point seconds drift once a timeline has a few
//! hundred cuts, and a caption that lands one frame early is visible.

use serde::{Deserialize, Serialize};

/// Microseconds.
pub type Us = i64;
pub const MS: Us = 1_000;
pub const SEC: Us = 1_000_000;

pub fn secs(s: f64) -> Us {
    (s * SEC as f64).round() as Us
}
pub fn to_secs(t: Us) -> f64 {
    t as f64 / SEC as f64
}

/// Half-open range `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct TimeRange {
    pub start: Us,
    pub end: Us,
}

impl TimeRange {
    pub const fn new(start: Us, end: Us) -> Self {
        Self { start, end }
    }
    pub fn len(&self) -> Us {
        (self.end - self.start).max(0)
    }
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }
    pub fn contains(&self, t: Us) -> bool {
        t >= self.start && t < self.end
    }
    pub fn overlaps(&self, o: &TimeRange) -> bool {
        self.start < o.end && o.start < self.end
    }
    pub fn intersect(&self, o: &TimeRange) -> Option<TimeRange> {
        let r = TimeRange::new(self.start.max(o.start), self.end.min(o.end));
        (!r.is_empty()).then_some(r)
    }
}

/// Sorts, drops empty ranges and merges those closer than `gap` (0 merges only the ones that touch).
pub fn merge_ranges(mut v: Vec<TimeRange>, gap: Us) -> Vec<TimeRange> {
    v.retain(|r| !r.is_empty());
    v.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<TimeRange> = Vec::with_capacity(v.len());
    for r in v {
        match out.last_mut() {
            Some(l) if r.start - l.end <= gap => l.end = l.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// What is left of `within` once every range of `holes` is taken out.
pub fn subtract_ranges(within: TimeRange, holes: &[TimeRange]) -> Vec<TimeRange> {
    let mut out = Vec::new();
    let mut at = within.start;
    for h in merge_ranges(holes.to_vec(), 0) {
        let Some(h) = h.intersect(&within) else { continue };
        if h.start > at {
            out.push(TimeRange::new(at, h.start));
        }
        at = at.max(h.end);
    }
    if at < within.end {
        out.push(TimeRange::new(at, within.end));
    }
    out
}

/// Start time of frame `n`, exact for any integer rate.
pub fn frame_to_us(n: u64, fps: u32) -> Us {
    ((n as i128 * SEC as i128 + fps as i128 / 2) / fps as i128) as Us
}
/// Frames needed to cover `d`, never fewer than one for a non-empty duration.
pub fn frame_count(d: Us, fps: u32) -> u64 {
    if d <= 0 {
        return 0;
    }
    ((d as i128 * fps as i128 + SEC as i128 / 2) / SEC as i128).max(1) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subtracting_overlapping_holes() {
        let r = subtract_ranges(
            TimeRange::new(0, 100),
            &[
                TimeRange::new(-5, 10),
                TimeRange::new(20, 40),
                TimeRange::new(30, 50),
                TimeRange::new(90, 200),
            ],
        );
        assert_eq!(r, vec![TimeRange::new(10, 20), TimeRange::new(50, 90)]);
    }
    #[test]
    fn frames_do_not_drift() {
        assert_eq!(frame_to_us(60 * 3600, 60), 3600 * SEC);
        assert_eq!(frame_to_us(30 * 3600 + 1, 30), 3600 * SEC + 33_333);
        assert_eq!(frame_count(SEC, 60), 60);
        assert_eq!(frame_count(1, 60), 1);
    }
}
