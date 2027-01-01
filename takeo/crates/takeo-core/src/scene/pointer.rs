//! The recorded hand, redrawn: smoothed path, clicks, shape and visibility, all in timeline time.
//!
//! The path goes through a spring simulated at 240 Hz ahead of time, so seeking gives the same picture as playing.
//! The spring restarts at every cut (it would fly across the screen) and is led by its own delay, so smoothing
//! does not make the pointer late. Around a click it is pinned to the real point: next to the button is not on
//! the button. Spring constants, pin times and bounce come from OpenScreen (MIT, Copyright (c) 2025 Siddharth
//! Vaddem and OpenScreen contributors); the code is new.

use super::ease;
use crate::geom::Vec2;
use crate::model::CursorStyle;
use crate::telemetry::{CursorSample, CursorShape, Telemetry};
use crate::time::{merge_ranges, to_secs, TimeRange, Us, MS, SEC};
use crate::timeline::{Segment, TimelineMap};
use std::collections::HashMap;
use std::sync::Arc;

const SPRING_HZ: f64 = 240.0;
/// One in two steps is kept.
const KEEP: usize = 2;
/// Above this the raw path is drawn: the grid would take hundreds of megabytes.
const MAX_SMOOTHED: Us = 6 * 3600 * SEC;
/// Movement smaller than this is a hand resting on the mouse.
const REST: f32 = 0.006;
const FADE_IN: f32 = 0.14;
const FADE_OUT: f32 = 0.3;

/// Telemetry that can be trusted: finite, sorted, positions near the recorded area.
fn sane(t: &Arc<Telemetry>) -> Arc<Telemetry> {
    let ok = |x: f32, y: f32| x.is_finite() && y.is_finite() && x.abs() <= 10.0 && y.abs() <= 10.0;
    let far = 1000 * 3600 * SEC;
    let time = |t: Us| (-far..far).contains(&t);
    let good = t.cursor.iter().all(|s| ok(s.x, s.y) && time(s.t))
        && t.clicks.iter().all(|c| ok(c.x, c.y) && time(c.t) && time(c.up))
        && t.keys.iter().all(|k| time(k.t))
        && t.shapes.iter().all(|k| time(k.t))
        && t.cursor.is_sorted_by_key(|s| s.t)
        && t.clicks.is_sorted_by_key(|s| s.t)
        && t.keys.is_sorted_by_key(|s| s.t)
        && t.shapes.is_sorted_by_key(|s| s.t);
    if good {
        return t.clone();
    }
    let mut t = (**t).clone();
    t.cursor.retain(|s| ok(s.x, s.y) && time(s.t));
    t.clicks.retain(|c| ok(c.x, c.y) && time(c.t) && time(c.up));
    t.keys.retain(|k| time(k.t));
    t.shapes.retain(|k| time(k.t));
    t.cursor.sort_by_key(|s| s.t);
    t.clicks.sort_by_key(|s| s.t);
    t.keys.sort_by_key(|s| s.t);
    t.shapes.sort_by_key(|s| s.t);
    Arc::new(t)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClickAt {
    pub t: Us,
    pub at: Vec2,
    pub up: Us,
    /// Stretch without cuts it belongs to.
    run: usize,
}
/// Shortcuts pressed, in timeline time.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyAt {
    pub t: Us,
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct Piece {
    tele: Option<Arc<Telemetry>>,
    /// x, y, and lean in degrees (for `sway` = 1).
    grid: Vec<[f32; 3]>,
    run: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Pointer {
    /// One per segment of the map.
    pieces: Vec<Piece>,
    pub clicks: Vec<ClickAt>,
    pub keys: Vec<KeyAt>,
    /// When the pointer has moved recently enough to be shown; `None` = always.
    awake: Option<Vec<TimeRange>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerState {
    /// 0..1 of the recording.
    pub at: Vec2,
    pub lean: f32,
    pub shape: CursorShape,
    pub opacity: f32,
    pub size: f32,
}

/// Reads samples in increasing time without searching again each time.
struct Walk<'a> {
    s: &'a [CursorSample],
    i: usize,
}
impl Walk<'_> {
    fn at(&mut self, t: Us) -> Vec2 {
        if self.i > 0 && self.s[self.i - 1].t > t {
            self.i = self.s.partition_point(|s| s.t <= t);
        }
        while self.s.get(self.i).is_some_and(|s| s.t <= t) {
            self.i += 1;
        }
        match (
            self.i.checked_sub(1).and_then(|i| self.s.get(i)),
            self.s.get(self.i),
        ) {
            (Some(a), Some(b)) => {
                let k = (t - a.t) as f32 / (b.t - a.t).max(1) as f32;
                Vec2::new(a.x, a.y).lerp(Vec2::new(b.x, b.y), k)
            }
            (Some(a), None) | (None, Some(a)) => Vec2::new(a.x, a.y),
            (None, None) => Vec2::new(0.5, 0.5),
        }
    }
}

/// `(stiffness, damping, mass)` for a smoothing of 0..1.
fn constants(smoothing: f32) -> (f32, f32, f32) {
    let s = smoothing * 2.0;
    if s <= 0.5 {
        let n = s / 0.5;
        (760.0 - 420.0 * n, 34.0 + 24.0 * n, 0.55 + 0.45 * n)
    } else {
        let n = (s - 0.5) / 1.5;
        (340.0 - 180.0 * n, 58.0 + 22.0 * n, 1.0 + 0.35 * n)
    }
}

impl Pointer {
    pub fn new(map: &TimelineMap, telemetry: &HashMap<String, Arc<Telemetry>>, style: &CursorStyle) -> Self {
        let mut clean: HashMap<&str, Arc<Telemetry>> = HashMap::new();
        let mut out = Self {
            pieces: Vec::with_capacity(map.segments.len()),
            ..Self::default()
        };
        let smooth = map.duration <= MAX_SMOOTHED;
        let mut state = Spring::default();
        let mut run = 0;
        for (i, seg) in map.segments.iter().enumerate() {
            let goes_on = |a: &Segment, b: &Segment| {
                a.take.is_some() && a.take == b.take && a.clip == b.clip && a.src.end == b.src.start
            };
            let continues = i > 0 && goes_on(&map.segments[i - 1], seg);
            run += usize::from(!continues);
            let tele = seg.take.as_deref().and_then(|id| {
                if let Some(t) = clean.get(id) {
                    return Some(t.clone());
                }
                let t = sane(telemetry.get(id)?);
                clean.insert(id, t.clone());
                Some(t)
            });
            let Some(tele) = tele else {
                out.pieces.push(Piece {
                    run,
                    ..Piece::default()
                });
                continue;
            };
            let until = match map.segments.get(i + 1) {
                Some(n) if goes_on(seg, n) => n.src.end,
                _ => seg.src.end,
            };
            let lo = tele.clicks.partition_point(|c| c.t < seg.src.start);
            for c in tele.clicks[lo..].iter().take_while(|c| c.t < seg.src.end) {
                out.clicks.push(ClickAt {
                    t: seg.to_timeline(c.t),
                    at: Vec2::new(c.x, c.y),
                    up: seg.to_timeline(c.up.max(c.t)),
                    run,
                });
            }
            let lo = tele.keys.partition_point(|c| c.t < seg.src.start);
            for k in tele.keys[lo..].iter().take_while(|c| c.t < seg.src.end) {
                if !k.keys.is_empty() {
                    out.keys.push(KeyAt {
                        t: seg.to_timeline(k.t),
                        keys: k
                            .keys
                            .iter()
                            .take(6)
                            .map(|k| k.chars().take(12).collect())
                            .collect(),
                    });
                }
            }
            let grid = if smooth && !tele.cursor.is_empty() {
                state.run(seg, &tele, until, style.smoothing, continues)
            } else {
                vec![]
            };
            out.pieces.push(Piece {
                tele: Some(tele),
                grid,
                run,
            });
        }
        if style.hide_after > 0 {
            out.awake = Some(out.activity(map, style.hide_after));
        }
        out
    }

    /// Real position at timeline time `t` in segment `i`.
    pub fn raw(&self, map: &TimelineMap, i: usize, t: Us) -> Option<Vec2> {
        let tele = self.pieces.get(i)?.tele.as_ref()?;
        tele.cursor_at(map.segments.get(i)?.to_source(t))
    }

    fn activity(&self, map: &TimelineMap, hide_after: Us) -> Vec<TimeRange> {
        let mut v: Vec<TimeRange> = vec![];
        let mut clip = None;
        let before = 100 * MS;
        let mut push = |t: Us, end: Us| {
            let r = TimeRange::new(t - before, end + hide_after);
            match v.last_mut() {
                Some(l) if r.start <= l.end && r.start >= l.start => l.end = l.end.max(r.end),
                _ => v.push(r),
            }
        };
        for (seg, piece) in map.segments.iter().zip(&self.pieces) {
            if clip != Some(seg.clip) {
                clip = Some(seg.clip);
                // Visible from the first frame of a clip, instead of fading in over it.
                push(seg.out.start - SEC, seg.out.start);
            }
            let Some(tele) = &piece.tele else { continue };
            let lo = tele.cursor.partition_point(|c| c.t < seg.src.start);
            let mut rest: Option<Vec2> = None;
            for s in tele.cursor[lo..].iter().take_while(|s| s.t < seg.src.end) {
                let p = Vec2::new(s.x, s.y);
                match rest {
                    Some(r) if r.dist(p) <= REST => {}
                    Some(_) => {
                        let t = seg.to_timeline(s.t);
                        push(t, t);
                        rest = Some(p);
                    }
                    None => rest = Some(p),
                }
            }
        }
        v.extend(
            self.clicks
                .iter()
                .map(|c| TimeRange::new(c.t - before, c.up + hide_after)),
        );
        merge_ranges(v, ((FADE_IN + FADE_OUT) * SEC as f32) as Us)
    }

    fn awake_at(&self, t: Us) -> f32 {
        let Some(v) = &self.awake else { return 1.0 };
        let i = v.partition_point(|r| r.start <= t);
        let Some(r) = i.checked_sub(1).and_then(|i| v.get(i)) else {
            return 0.0;
        };
        let into = ease::ramp(0.0, FADE_IN, ease::since(t, r.start));
        into * (1.0 - ease::ramp(0.0, FADE_OUT, ease::since(t, r.end)))
    }

    /// Smoothed position alone, for speeds.
    pub fn position(&self, map: &TimelineMap, i: usize, t: Us) -> Option<(Vec2, f32)> {
        let (seg, piece) = (map.segments.get(i)?, self.pieces.get(i)?);
        let (mut p, lean) = if piece.grid.len() > 1 {
            let last = piece.grid.len() - 1;
            let k = (t - seg.out.start) as f64 / seg.out.len().max(1) as f64;
            let x = k.clamp(0.0, 1.0) * last as f64;
            let j = (x as usize).min(last - 1);
            let (a, b, f) = (piece.grid[j], piece.grid[j + 1], (x - j as f64) as f32);
            (
                Vec2::new(a[0], a[1]).lerp(Vec2::new(b[0], b[1]), f),
                ease::lerp(a[2], b[2], f),
            )
        } else {
            (self.raw(map, i, t)?, 0.0)
        };
        // 0.25 s in, 0.1 s hold, 0.25 s out. A click never starts pulling before the previous one was made, so
        // each one is hit exactly.
        const IN: Us = 250 * MS;
        const HOLD: Us = 100 * MS;
        let from = self.clicks.partition_point(|c| c.t < t - IN - HOLD);
        for (n, c) in self.clicks[from..]
            .iter()
            .take_while(|c| c.t <= t + IN)
            .enumerate()
        {
            if c.run != piece.run {
                continue;
            }
            if t <= c.t {
                let before = (from + n)
                    .checked_sub(1)
                    .and_then(|i| self.clicks.get(i))
                    .map_or(Us::MIN, |c| c.t);
                let start = (c.t - IN).max(before);
                let k = ease::ramp(0.0, 1.0, ((t - start) as f32) / ((c.t - start).max(1) as f32));
                p = p.lerp(c.at, if t == c.t { 1.0 } else { k });
            } else {
                let k = 1.0 - ease::ramp(0.0, 1.0, (t - c.t - HOLD) as f32 / IN as f32);
                // During a drag the point pressed moves with the hand.
                let moved = match (self.raw(map, i, t), self.raw(map, i, c.t.max(seg.out.start))) {
                    (Some(a), Some(b)) => a - b,
                    _ => Vec2::ZERO,
                };
                p = p.lerp(c.at + moved, k);
            }
        }
        Some((p, lean))
    }

    pub fn state(&self, map: &TimelineMap, i: usize, t: Us, sway: f32) -> Option<PointerState> {
        let (seg, piece) = (map.segments.get(i)?, self.pieces.get(i)?);
        let tele = piece.tele.as_ref()?;
        let (at, lean) = self.position(map, i, t)?;
        let mut opacity = self.awake_at(t);

        let src = seg.to_source(t);
        let n = tele.shapes.partition_point(|s| s.t <= src);
        let mut shape = CursorShape::Arrow;
        if let Some(cur) = n.checked_sub(1).and_then(|n| tele.shapes.get(n)) {
            let seen = tele.shapes[..n]
                .iter()
                .rev()
                .take(16)
                .find(|s| s.shape != CursorShape::Hidden);
            shape = seen.map_or(CursorShape::Arrow, |s| s.shape);
            let before = n.checked_sub(2).and_then(|n| tele.shapes.get(n));
            let k = ease::part((to_secs(src - cur.t) / seg.speed) as f32, 0.0, 0.12);
            if cur.shape == CursorShape::Hidden {
                opacity *= 1.0 - k;
            } else if before.is_some_and(|b| b.shape == CursorShape::Hidden) {
                opacity *= k;
            }
        }
        let from = self.clicks.partition_point(|c| c.t < t - 400 * MS);
        let bounce: f32 = self.clicks[from..]
            .iter()
            .take_while(|c| c.t <= t)
            .map(|c| bounce(ease::since(t, c.t)) - 1.0)
            .sum();
        Some(PointerState {
            at,
            lean: lean * sway,
            shape,
            opacity,
            size: (1.0 + bounce).clamp(0.6, 1.4),
        })
    }
    /// Stretch without cuts that segment `i` belongs to.
    pub fn run_of(&self, i: usize) -> usize {
        self.pieces.get(i).map_or(usize::MAX, |p| p.run)
    }
}

/// Size of the pointer `e` seconds after a click: presses, then rebounds.
fn bounce(e: f32) -> f32 {
    let u = e / 0.26;
    if !(0.0..1.0).contains(&u) {
        1.0
    } else if u < 0.38 {
        1.0 - 0.24 * (std::f32::consts::PI * u / 0.38).sin()
    } else {
        1.0 + 0.16 * (std::f32::consts::PI * (u - 0.38) / 0.62).sin()
    }
}

#[derive(Default)]
struct Spring {
    p: Vec2,
    v: Vec2,
    lean: f32,
    lean_v: f32,
}
impl Spring {
    fn run(
        &mut self,
        seg: &Segment,
        tele: &Telemetry,
        until: Us,
        smoothing: f32,
        continues: bool,
    ) -> Vec<[f32; 3]> {
        let len = to_secs(seg.out.len());
        let kept = ((len * SPRING_HZ / KEEP as f64).ceil() as usize).max(1);
        // Steps end exactly with the segment, so the next one goes on from the right place.
        let dt = len / (kept * KEEP) as f64;
        let (k, c, m) = constants(smoothing);
        let lead = if smoothing > 0.0 { (c / k) as f64 } else { 0.0 };
        let mut walk = Walk {
            s: &tele.cursor,
            i: tele.cursor.partition_point(|s| s.t <= seg.src.start),
        };
        let goal = |t: f64, w: &mut Walk| {
            let src = seg.src.start + ((t + lead) * seg.speed * SEC as f64) as Us;
            w.at(src.min(until - 1))
        };
        if !continues {
            let mut w = Walk {
                s: &tele.cursor,
                i: 0,
            };
            let mut raw = |t: f64| w.at(seg.src.start + (t * seg.speed * SEC as f64) as Us);
            let (a, b) = (raw(0.0), raw(0.03));
            *self = Spring {
                p: a,
                v: (b - a) * (1.0 / 0.03),
                ..Spring::default()
            };
        }
        const LEAN_W: f32 = 14.0;
        let dt = dt as f32;
        let decay = (-LEAN_W * dt).exp();
        let mut out = Vec::with_capacity(kept + 1);
        for i in 0..=kept * KEEP {
            if i % KEEP == 0 {
                out.push([self.p.x, self.p.y, self.lean]);
            }
            if i == kept * KEEP {
                break;
            }
            let g = goal(i as f64 * dt as f64, &mut walk);
            if smoothing <= 0.0 {
                self.v = (g - self.p) * (1.0 / dt.max(1e-6));
                self.p = g;
            } else {
                self.v = self.v + ((g - self.p) * k - self.v * c) * (dt / m);
                self.p = self.p + self.v * dt;
            }
            // The body of the arrow drags behind its tip.
            let lean = (self.v.x * 16.0).clamp(-15.0, 15.0);
            let d = self.lean - lean;
            let e = (self.lean_v + LEAN_W * d) * dt;
            self.lean = lean + (d + e) * decay;
            self.lean_v = (self.lean_v - LEAN_W * e) * decay;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clip, Cut, CutReason, SpeedSpan};
    use crate::telemetry::{Button, Click, ShapeChange};

    fn tele(
        f: impl Fn(f32) -> (f32, f32),
        secs: i64,
        clicks: &[(f32, f32, f32)],
    ) -> HashMap<String, Arc<Telemetry>> {
        let t = Telemetry {
            cursor: (0..secs * 60)
                .map(|i| {
                    let (x, y) = f(i as f32 / 60.0);
                    CursorSample {
                        t: i * SEC / 60,
                        x,
                        y,
                    }
                })
                .collect(),
            clicks: clicks
                .iter()
                .map(|&(t, x, y)| Click {
                    t: (t as f64 * SEC as f64) as Us,
                    x,
                    y,
                    button: Button::Left,
                    up: (t as f64 * SEC as f64) as Us + 80 * MS,
                })
                .collect(),
            ..Default::default()
        };
        HashMap::from([("a".to_string(), Arc::new(t))])
    }
    fn map(clip: Clip) -> TimelineMap {
        TimelineMap::from_clips(&[clip])
    }
    fn seg_at(m: &TimelineMap, t: Us) -> usize {
        m.segments
            .partition_point(|s| s.out.end <= t)
            .min(m.segments.len() - 1)
    }
    fn pos(p: &Pointer, m: &TimelineMap, t: Us) -> Vec2 {
        p.position(m, seg_at(m, t), t).unwrap().0
    }
    fn style() -> CursorStyle {
        CursorStyle::default()
    }

    #[test]
    fn smoothing_is_not_late_and_lands_on_the_click() {
        let m = map(Clip::take("a", 0, 6 * SEC));
        // A constant sweep: the lead cancels the delay of the spring.
        let p = Pointer::new(&m, &tele(|t| (0.1 + 0.1 * t, 0.5), 6, &[]), &style());
        assert!((pos(&p, &m, 3 * SEC).x - 0.4).abs() < 0.005);
        // A jump is rounded, except on the click.
        let hop = |t: f32| (if t < 2.0 { 0.1 } else { 0.9 }, 0.5);
        let free = Pointer::new(&m, &tele(hop, 6, &[]), &style());
        let near = pos(&free, &m, 2 * SEC + 50 * MS).x;
        assert!(near > 0.2 && near < 0.88, "{near}");
        let clicked = Pointer::new(&m, &tele(hop, 6, &[(2.05, 0.9, 0.5), (2.2, 0.7, 0.5)]), &style());
        assert!((pos(&clicked, &m, clicked.clicks[0].t).x - 0.9).abs() < 1e-5);
        assert!((pos(&clicked, &m, clicked.clicks[1].t).x - 0.7).abs() < 1e-5);
    }
    #[test]
    fn the_path_only_jumps_at_cuts() {
        let path = |t: f32| (0.5 + 0.4 * (t * 2.0).sin(), 0.5 + 0.3 * (t * 3.1).cos());
        let mut c = Clip::take("a", 0, 12 * SEC);
        c.cuts = vec![Cut::new(3 * SEC, 5 * SEC, CutReason::Silence)];
        c.speeds = vec![SpeedSpan {
            range: TimeRange::new(7 * SEC, 9 * SEC),
            speed: 2.0,
            origin: Default::default(),
        }];
        let m = map(c);
        let clicks = [
            (2.0, 0.2, 0.3),
            (2.1, 0.25, 0.3),
            (6.0, 0.6, 0.6),
            (7.9, 0.1, 0.1),
        ];
        let p = Pointer::new(&m, &tele(path, 12, &clicks), &style());
        let mut before = pos(&p, &m, 0);
        for i in 1..m.duration / MS {
            let now = pos(&p, &m, i * MS);
            if i == 3000 {
                assert!(
                    now.dist(Vec2::new(path(5.0).0, path(5.0).1)) < 0.01,
                    "restarts at the cut"
                );
            } else {
                assert!(now.dist(before) < 0.012, "jump at {i} ms: {before:?} {now:?}");
            }
            before = now;
        }
    }
    #[test]
    fn a_resting_pointer_hides_and_comes_back() {
        let m = map(Clip::take("a", 0, 20 * SEC));
        let p = Pointer::new(
            &m,
            &tele(
                |t| (if t < 10.0 { 0.3 } else { 0.3 + (t - 10.0) * 0.05 }, 0.5),
                20,
                &[],
            ),
            &style(),
        );
        let o = |t: f32| p.state(&m, 0, (t * SEC as f32) as Us, 0.0).unwrap().opacity;
        assert_eq!((o(0.0), o(2.0)), (1.0, 1.0));
        assert_eq!((o(5.0), o(9.0)), (0.0, 0.0));
        assert_eq!(o(10.6), 1.0);
        let mut last = o(0.0);
        for i in 1..2000 {
            let now = o(i as f32 / 100.0);
            assert!((now - last).abs() < 0.15, "{i}");
            last = now;
        }
        let always = CursorStyle {
            hide_after: 0,
            ..style()
        };
        let p = Pointer::new(&m, &tele(|_| (0.3, 0.5), 20, &[]), &always);
        assert_eq!(p.state(&m, 0, 15 * SEC, 0.0).unwrap().opacity, 1.0);
    }
    #[test]
    fn a_hidden_pointer_fades_with_its_last_shape() {
        let m = map(Clip::take("a", 0, 10 * SEC));
        let mut t = tele(|t| (0.1 + t * 0.05, 0.5), 10, &[]);
        let mut x = (*t["a"]).clone();
        x.shapes = vec![
            ShapeChange {
                t: 0,
                shape: CursorShape::Text,
            },
            ShapeChange {
                t: 2 * SEC,
                shape: CursorShape::Hidden,
            },
            ShapeChange {
                t: 4 * SEC,
                shape: CursorShape::Hand,
            },
        ];
        t.insert("a".into(), Arc::new(x));
        let p = Pointer::new(&m, &t, &style());
        let s = |t: Us| p.state(&m, 0, t, 0.0).unwrap();
        assert_eq!((s(SEC).shape, s(SEC).opacity), (CursorShape::Text, 1.0));
        let mid = s(2 * SEC + 60 * MS);
        assert!(mid.shape == CursorShape::Text && mid.opacity > 0.2 && mid.opacity < 0.8);
        assert_eq!(s(3 * SEC).opacity, 0.0);
        assert_eq!((s(5 * SEC).shape, s(5 * SEC).opacity), (CursorShape::Hand, 1.0));
    }
    #[test]
    fn leans_with_the_movement_and_rests_straight() {
        let m = map(Clip::take("a", 0, 6 * SEC));
        let p = Pointer::new(
            &m,
            &tele(|t| (0.1 + 0.4 * (t - 2.0).clamp(0.0, 1.0), 0.5), 6, &[]),
            &style(),
        );
        assert!(p.state(&m, 0, 2 * SEC + 500 * MS, 1.0).unwrap().lean > 3.0);
        assert!(p.state(&m, 0, 5 * SEC, 1.0).unwrap().lean.abs() < 0.05);
        assert_eq!(p.state(&m, 0, 2 * SEC + 500 * MS, 0.0).unwrap().lean, 0.0);
    }
    #[test]
    fn broken_telemetry_is_cleaned() {
        let t = Telemetry {
            cursor: vec![
                CursorSample {
                    t: 3 * SEC,
                    x: 0.2,
                    y: 0.2,
                },
                CursorSample {
                    t: SEC,
                    x: f32::NAN,
                    y: 0.2,
                },
                CursorSample { t: 0, x: 0.1, y: 0.1 },
                CursorSample {
                    t: Us::MAX,
                    x: 0.1,
                    y: 0.1,
                },
            ],
            ..Default::default()
        };
        let m = map(Clip::take("a", 0, 5 * SEC));
        let p = Pointer::new(&m, &HashMap::from([("a".into(), Arc::new(t))]), &style());
        for i in 0..50 {
            let s = pos(&p, &m, i * 100 * MS);
            assert!(s.x >= 0.09 && s.x <= 0.21, "{s:?}");
        }
        let p = Pointer::new(&m, &HashMap::from([("a".into(), Arc::default())]), &style());
        assert!(p.state(&m, 0, SEC, 1.0).is_none());
    }
}
