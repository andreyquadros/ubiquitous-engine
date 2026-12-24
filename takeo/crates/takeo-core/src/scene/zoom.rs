//! The camera path: zooms compiled once into segments that never overlap, evaluated by binary search.
//!
//! What is kept is not where the view is but the *anchor*, the point of the content that stays still on screen
//! while the scale changes. The centre of the view derived from it is inside the content at every scale, so
//! there is no clamp at the edges and no sideways sweep during a ramp.
//!
//! The follow camera is simulated ahead over the whole zoom, from a fixed origin with a fixed step: seeking
//! gives the same picture as playing. Ramp shape, chaining distance and dead zone come from OpenScreen (MIT,
//! Copyright (c) 2025 Siddharth Vaddem and OpenScreen contributors); the code is new.

use super::ease;
use crate::geom::Vec2;
use crate::model::ZoomFocus;
use crate::motion::progress;
use crate::time::{to_secs, TimeRange, Us, MS, SEC};

/// Two zooms closer than this are joined by a pan: going back in between reads as a yo-yo.
const CHAIN_GAP: Us = 1500 * MS;
const PAN: Us = 1200 * MS;
const FLAT: f32 = 1.01;
/// A zoom that is there for less than this is left out.
pub const SHORTEST: Us = 50 * MS;
/// Share of the view where the pointer may wander without moving the camera.
const DEAD_ZONE: f32 = 0.5;

/// A zoom in timeline time, focus in 0..1 of the part of the recording that is shown.
#[derive(Debug, Clone)]
pub struct ZoomIn {
    pub range: TimeRange,
    pub scale: f32,
    pub focus: ZoomFocus,
    pub ease_in: Us,
    pub ease_out: Us,
    pub tilt: Vec2,
    /// Where the clip before left the view, when it goes on from there.
    pub from: Option<Vec2>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub scale: f32,
    pub focus: Vec2,
}
impl Target {
    /// Point of the content that does not move on the way from the wide view to this one.
    fn anchor(&self, base: Vec2, half: Vec2) -> Vec2 {
        let s = self.scale.max(FLAT);
        let f = |f: f32, b: f32, h: f32| {
            let h = h / s;
            (f.clamp(h, (1.0 - h).max(h)) - b / s) / (1.0 - 1.0 / s)
        };
        Vec2::new(f(self.focus.x, base.x, half.x), f(self.focus.y, base.y, half.y))
    }
}

/// The camera at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub scale: f32,
    pub tilt: Vec2,
    target: Option<(Target, Option<(Target, f32)>)>,
}
impl Pose {
    pub const WIDE: Pose = Pose {
        scale: 1.0,
        tilt: Vec2::ZERO,
        target: None,
    };
    /// The point it is on, or going to.
    pub fn focus(&self) -> Option<Vec2> {
        self.target.map(|(a, b)| b.map_or(a, |b| b.0).focus)
    }
    /// Centre of the view in 0..1 of the content. `base` and `half` are the centre and half size of the view
    /// when there is no zoom (0.5 and 0.5 when everything is visible).
    pub fn center(&self, base: Vec2, half: Vec2) -> Vec2 {
        let Some((a, b)) = self.target.filter(|_| self.scale > 1.0) else {
            return base;
        };
        let mut p = a.anchor(base, half);
        if let Some((b, k)) = b {
            p = p.lerp(b.anchor(base, half), k);
        }
        let s = self.scale;
        let f = |p: f32, b: f32, h: f32| {
            let h = h / s;
            (p * (1.0 - 1.0 / s) + b / s).clamp(h, (1.0 - h).max(h))
        };
        Vec2::new(f(p.x, base.x, half.x), f(p.y, base.y, half.y))
    }
}

#[derive(Debug, Clone, Copy)]
enum Seg {
    In(usize),
    Hold(usize),
    Pan(usize, usize),
    Out(usize),
}

#[derive(Debug, Clone, Default)]
pub struct ZoomPath {
    zooms: Vec<ZoomIn>,
    segs: Vec<(TimeRange, Seg)>,
    follow: Vec<Option<Follow>>,
}

/// What the follow camera looks at: the recorded pointer, and the cuts it must not look across.
pub struct Watch<'a> {
    /// Pointer in 0..1 of the content at a timeline instant.
    pub pointer: &'a dyn Fn(Us) -> Option<Vec2>,
    pub cuts: &'a [Us],
}

impl ZoomPath {
    /// `clip` is the stretch of timeline the path belongs to; nothing is chained across its ends. `half` is the
    /// half size of the wide view.
    pub fn new(clip: TimeRange, mut zooms: Vec<ZoomIn>, half: Vec2, watch: &Watch) -> Self {
        for z in &mut zooms {
            z.range.start = z.range.start.max(clip.start);
            z.range.end = z.range.end.min(clip.end);
        }
        zooms.retain(|z| !z.range.is_empty() && z.scale >= FLAT);
        zooms.sort_by_key(|z| (z.range.start, z.range.end));
        // Where two overlap the later one takes over.
        for i in 1..zooms.len() {
            let start = zooms[i].range.start;
            let before = &mut zooms[i - 1].range;
            before.end = before.end.min(start);
        }
        zooms.retain(|z| z.range.len() >= SHORTEST);

        // Each zoom rests between `arrive` and `leave`; the span includes both ramps.
        let rest: Vec<(Us, Us)> = zooms
            .iter()
            .map(|z| {
                let len = z.range.len();
                let (mut a, mut b) = (z.ease_in, z.ease_out);
                // Ending with the clip, the cut does the work: a ramp interrupted by it looks like a mistake.
                if z.range.end >= clip.end - 150 * MS {
                    b = 0;
                }
                if a + b > len {
                    let k = len as f64 / (a + b) as f64;
                    (a, b) = ((a as f64 * k) as Us, (b as f64 * k) as Us);
                }
                let leave = if b == 0 { clip.end } else { z.range.end - b };
                (z.range.start + a, leave.max(z.range.start + a))
            })
            .collect();
        let linked =
            |i: usize| i + 1 < zooms.len() && zooms[i + 1].range.start - zooms[i].range.end < CHAIN_GAP;
        let mut segs = vec![];
        let mut from = vec![];
        let mut upto = vec![];
        let mut pan_start = None;
        for i in 0..zooms.len() {
            let (z, (arrive, leave)) = (&zooms[i], rest[i]);
            let start = match pan_start.take() {
                Some(t) => t,
                None => {
                    segs.push((TimeRange::new(z.range.start, arrive), Seg::In(i)));
                    z.range.start
                }
            };
            from.push(start);
            if linked(i) {
                let next = rest[i + 1].0;
                let go = leave
                    .min(zooms[i].range.end)
                    .max(next - PAN)
                    .max(arrive)
                    .min(next);
                segs.push((TimeRange::new(arrive, go), Seg::Hold(i)));
                segs.push((TimeRange::new(go, next), Seg::Pan(i, i + 1)));
                pan_start = Some(go);
                upto.push(next);
            } else {
                segs.push((TimeRange::new(arrive, leave), Seg::Hold(i)));
                if leave < z.range.end {
                    segs.push((TimeRange::new(leave, z.range.end), Seg::Out(i)));
                }
                upto.push(z.range.end.max(leave));
            }
        }
        let follow = zooms
            .iter()
            .enumerate()
            .map(|(i, z)| match z.focus {
                ZoomFocus::Fixed { .. } => None,
                ZoomFocus::FollowCursor => Some(Follow::new(
                    TimeRange::new(from[i], upto[i]),
                    half * (1.0 / z.scale),
                    7.0,
                    z.from,
                    watch,
                )),
            })
            .collect();
        Self { zooms, segs, follow }
    }
    fn target(&self, i: usize, t: Us) -> Target {
        let z = &self.zooms[i];
        Target {
            scale: z.scale,
            focus: match (&self.follow[i], z.focus) {
                (Some(f), _) => f.at(t),
                (None, ZoomFocus::Fixed { at }) => at,
                (None, ZoomFocus::FollowCursor) => Vec2::new(0.5, 0.5),
            },
        }
    }
    pub fn at(&self, t: Us) -> Pose {
        let i = self.segs.partition_point(|s| s.0.start <= t);
        let Some(&(r, seg)) = i.checked_sub(1).and_then(|i| self.segs.get(i)) else {
            return Pose::WIDE;
        };
        let k = progress(t, r.start, r.len());
        // In log space every instant multiplies the size by the same factor.
        let grow = |s: f32, k: f32| s.powf(k);
        let one = |i: usize, k: f32| {
            let target = self.target(i, t);
            Pose {
                scale: grow(target.scale, k),
                tilt: self.zooms[i].tilt * k,
                target: Some((target, None)),
            }
        };
        match seg {
            Seg::In(i) => one(i, ease::spring(k)),
            Seg::Hold(i) => one(i, 1.0),
            Seg::Out(_) if t >= r.end => Pose::WIDE,
            Seg::Out(i) => one(i, 1.0 - ease::spring(k)),
            Seg::Pan(i, j) => {
                let (a, b, k) = (self.target(i, t), self.target(j, t), ease::smooth(k));
                Pose {
                    scale: a.scale * grow(b.scale / a.scale, k),
                    tilt: self.zooms[i].tilt.lerp(self.zooms[j].tilt, k),
                    target: Some((a, Some((b, k)))),
                }
            }
        }
    }
}

/// A view that rests while the pointer is near its middle and glides after it otherwise.
#[derive(Debug, Clone)]
pub struct Follow {
    start: Us,
    step: f64,
    path: Vec<Vec2>,
}
impl Follow {
    const STEP: f64 = 1.0 / 60.0;
    const MAX_STEPS: f64 = 1_500_000.0;
    /// `omega` is the stiffness of the critically damped spring, in rad/s. `from` is where the view already was.
    pub fn new(range: TimeRange, half: Vec2, omega: f32, from: Option<Vec2>, watch: &Watch) -> Self {
        let len = to_secs(range.len());
        let step = Self::STEP.max(len / Self::MAX_STEPS);
        let n = (len / step).ceil() as usize + 2;
        let at = |i: usize| range.start + (i as f64 * step * SEC as f64) as Us;
        let inside = |v: f32, h: f32| v.clamp(h.min(0.5), 1.0 - h.min(0.5));
        let around = |p: Vec2| Vec2::new(inside(p.x, half.x), inside(p.y, half.y));
        // The picture changes at once in a cut: if the pointer landed out of the view, so does the camera.
        let lost = |p: Vec2, view: Vec2| (p.x - view.x).abs() > half.x || (p.y - view.y).abs() > half.y;
        let pointer = (watch.pointer)(range.start);
        let mut view = from
            .map(around)
            .filter(|v| pointer.is_none_or(|p| !lost(p, *v)))
            .or(pointer.map(around))
            .unwrap_or(Vec2::new(0.5, 0.5));
        let mut speed = Vec2::ZERO;
        // Everything is known beforehand, so the camera looks ahead by about its own delay and moves *with* the
        // hand instead of after it.
        let lead = (1.3 / omega as f64 * SEC as f64) as Us;
        let decay = (-(omega as f64) * step).exp() as f32;
        let mut cut = watch.cuts.partition_point(|c| *c <= range.start);
        let mut path = Vec::with_capacity(n);
        for i in 0..n {
            path.push(view);
            let t = at(i + 1);
            let mut crossed = false;
            while watch.cuts.get(cut).is_some_and(|c| *c <= t) {
                cut += 1;
                crossed = true;
            }
            let ahead = (t + lead).min(watch.cuts.get(cut).map_or(Us::MAX, |c| c - 1));
            let Some(p) = (watch.pointer)(ahead) else { continue };
            let axis = |p: f32, view: &mut f32, speed: &mut f32, h: f32| {
                let dead = h * DEAD_ZONE;
                let goal = inside(p - (p - *view).clamp(-dead, dead), h);
                let d = *view - goal;
                let c = (*speed + omega * d) * step as f32;
                *view = goal + (d + c) * decay;
                *speed = (*speed - omega * c) * decay;
            };
            if crossed && lost(p, view) {
                view = around(p);
                speed = Vec2::ZERO;
            } else {
                axis(p.x, &mut view.x, &mut speed.x, half.x);
                axis(p.y, &mut view.y, &mut speed.y, half.y);
            }
        }
        Self {
            start: range.start,
            step,
            path,
        }
    }
    pub fn at(&self, t: Us) -> Vec2 {
        let x = (to_secs(t - self.start) / self.step).max(0.0);
        let i = x as usize;
        match (self.path.get(i), self.path.get(i + 1)) {
            (Some(a), Some(b)) => a.lerp(*b, (x - i as f64) as f32),
            _ => self.path.last().copied().unwrap_or(Vec2::new(0.5, 0.5)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const HALF: Vec2 = Vec2::new(0.5, 0.5);
    const MID: Vec2 = Vec2::new(0.5, 0.5);

    fn z(start: f64, end: f64, scale: f32, focus: ZoomFocus) -> ZoomIn {
        let s = |v: f64| (v * SEC as f64) as Us;
        ZoomIn {
            range: TimeRange::new(s(start), s(end)),
            scale,
            focus,
            ease_in: 650 * MS,
            ease_out: 750 * MS,
            tilt: Vec2::new(4.0, -3.0),
            from: None,
        }
    }
    fn fixed(x: f32, y: f32) -> ZoomFocus {
        ZoomFocus::Fixed { at: Vec2::new(x, y) }
    }
    fn path(zooms: Vec<ZoomIn>, pointer: &dyn Fn(Us) -> Option<Vec2>, cuts: &[Us]) -> ZoomPath {
        ZoomPath::new(TimeRange::new(0, 20 * SEC), zooms, HALF, &Watch { pointer, cuts })
    }
    fn wiggle(t: Us) -> Option<Vec2> {
        let t = to_secs(t) as f32;
        Some(Vec2::new(
            0.5 + 0.45 * (t * 1.3).sin(),
            0.5 + 0.45 * (t * 0.7).cos(),
        ))
    }

    #[test]
    fn the_path_is_continuous_and_never_leaves_the_content() {
        use ZoomFocus::FollowCursor as Follow;
        let sets = [
            vec![
                z(1.3, 4.7, 1.8, fixed(0.0, 1.0)),
                z(4.9, 7.0, 2.2, fixed(0.9, 0.2)),
                z(12.0, 15.0, 5.0, Follow),
            ],
            vec![
                z(1.0, 2.0, 3.5, Follow),
                z(2.0, 4.0, 1.25, Follow),
                z(5.4, 8.0, 1.8, fixed(0.5, 0.5)),
            ],
            vec![
                z(3.0, 6.0, 1.8, fixed(0.1, 0.1)),
                z(4.0, 5.0, 4.0, fixed(0.9, 0.9)),
                z(19.0, 20.0, 1.5, Follow),
            ],
        ];
        for zooms in sets {
            let p = path(zooms, &wiggle, &[]);
            for base in [(MID, HALF), (Vec2::new(0.8, 0.5), Vec2::new(0.16, 0.5))] {
                let mut before: Option<(f32, Vec2)> = None;
                for i in 0..20_000 {
                    let pose = p.at(i * MS);
                    let c = pose.center(base.0, base.1);
                    let h = base.1 * (1.0 / pose.scale);
                    assert!(c.x >= h.x - 1e-4 && c.x <= 1.0 - h.x + 1e-4, "{i} {pose:?} {c:?}");
                    assert!(c.y >= h.y - 1e-4 && c.y <= 1.0 - h.y + 1e-4, "{i} {pose:?} {c:?}");
                    if let Some((s, b)) = before {
                        let jump = (pose.scale / s - 1.0).abs().max(b.dist(c) * pose.scale);
                        assert!(jump < 0.03, "jump of {jump} at {i} ms: {pose:?}");
                    }
                    before = Some((pose.scale, c));
                }
            }
        }
    }
    #[test]
    fn the_ramps_are_inside_the_span_and_close_zooms_are_joined() {
        let p = path(vec![z(3.0, 6.0, 1.8, fixed(0.4, 0.6))], &wiggle, &[]);
        assert_eq!((p.at(3 * SEC).scale, p.at(6 * SEC)), (1.0, Pose::WIDE));
        assert_eq!(p.at(3 * SEC + 650 * MS).scale, 1.8);
        assert_eq!(p.at(6 * SEC - 750 * MS).scale, 1.8);
        assert!(p.at(4 * SEC).center(MID, HALF).dist(Vec2::new(0.4, 0.6)) < 1e-5);
        let p = path(
            vec![
                z(3.0, 6.0, 1.8, fixed(0.2, 0.5)),
                z(6.8, 9.0, 1.8, fixed(0.8, 0.5)),
            ],
            &wiggle,
            &[],
        );
        assert!((40..80).all(|i| (p.at(i * 100 * MS).scale - 1.8).abs() < 1e-4));
    }
    #[test]
    fn a_zoom_that_ends_with_the_clip_stays_until_the_cut() {
        let p = path(vec![z(17.0, 20.0, 2.0, fixed(0.4, 0.6))], &wiggle, &[]);
        assert_eq!(p.at(20 * SEC - 1).scale, 2.0);
    }
    #[test]
    fn following_rests_while_the_hand_is_still_and_keeps_the_pointer_in_view() {
        let still = |t: Us| Some(Vec2::new(0.5 + 0.06 * (to_secs(t) as f32 * 9.0).sin(), 0.5));
        let p = path(vec![z(2.0, 12.0, 2.0, ZoomFocus::FollowCursor)], &still, &[]);
        let c = |p: &ZoomPath, t: Us| p.at(t).center(MID, HALF);
        assert!((30..110).all(|i| c(&p, i * 100 * MS).dist(c(&p, 3 * SEC)) < 1e-4));
        let slow = |t: Us| Some(Vec2::new(0.1 + 0.07 * to_secs(t) as f32, 0.5));
        let p = path(vec![z(2.0, 12.0, 2.0, ZoomFocus::FollowCursor)], &slow, &[]);
        for i in 27..112 {
            let t = i * 100 * MS;
            assert!((slow(t).unwrap().x - c(&p, t).x).abs() < 0.2, "{i}");
        }
    }
    #[test]
    fn the_follow_camera_only_jumps_in_a_cut_that_takes_the_pointer_away() {
        let hop = |t: Us| Some(Vec2::new(if t < 5 * SEC { 0.2 } else { 0.8 }, 0.5));
        let zoom = || vec![z(2.0, 12.0, 2.0, ZoomFocus::FollowCursor)];
        let at = |p: &ZoomPath, t: Us| p.at(t).center(MID, HALF).x;
        let p = path(zoom(), &hop, &[5 * SEC]);
        assert!((at(&p, 5 * SEC - 20 * MS) - 0.25).abs() < 1e-3);
        assert!((at(&p, 5 * SEC + 20 * MS) - 0.75).abs() < 0.02);
        let p = path(zoom(), &hop, &[]);
        assert!((at(&p, 5 * SEC + 20 * MS) - at(&p, 5 * SEC)).abs() < 0.08);
    }
    #[test]
    fn hostile_zooms_are_harmless() {
        let r = |a, b| ZoomIn {
            range: TimeRange::new(a, b),
            ease_in: 0,
            ease_out: 0,
            ..z(0.0, 1.0, 1.0, fixed(9.0, -9.0))
        };
        let p = path(vec![r(5, 1), r(-10, 900 * SEC), r(0, 0)], &|_| None, &[]);
        assert_eq!(p.at(SEC), Pose::WIDE);
        let p = path(vec![z(0.0, 0.06, 8.0, ZoomFocus::FollowCursor)], &|_| None, &[]);
        assert!(p.at(30 * MS).center(MID, HALF).x.is_finite());
    }
}
