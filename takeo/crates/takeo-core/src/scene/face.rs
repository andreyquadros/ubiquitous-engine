//! Where the face is at every moment, steady enough to frame a picture around it.
//!
//! What was found is a list of places. A picture that followed them one by one would never be still, so this is
//! what somebody behind a camera would do: nothing while the person only moves the head, patience with who leaves
//! for a moment, and one slow move, that starts and ends at rest, after who really goes elsewhere. Everything is
//! known beforehand and in take time, so seeking gives the same picture as playing.

use super::ease;
use crate::geom::{Rect, Vec2};
use crate::model::{FaceAt, Take};
use crate::motion::progress;
use crate::time::{TimeRange, Us, MS, SEC};

/// How far from the middle the face may go, in its own widths and heights, before the picture goes after it.
const DEAD_ZONE: f32 = 0.4;
/// The same for how many times larger or smaller it gets.
const DEAD_SIZE: f32 = 1.3;
/// Who is a little to the side, but for long, is not only moving the head: this far on the average of a minute, and
/// that is the middle now.
const BESIDE: f32 = 0.15;
const LONG: Us = 60 * SEC;
/// Who is back before this did not change place.
const VISIT: Us = 2500 * MS;
/// A move takes as long as the person does, within these.
const SLOWEST: Us = 4 * SEC;
const FASTEST: Us = 1500 * MS;
/// Faces are looked for about once a second: whoever is seen elsewhere left before that.
const UNSEEN: Us = SEC;

#[derive(Debug, Clone)]
pub struct FacePath {
    first: Rect,
    /// The way to each place after the first, in order.
    moves: Vec<(TimeRange, Rect)>,
}
impl FacePath {
    /// `None` when no face was found in the take.
    pub fn new(take: &Take) -> Option<Self> {
        let mut seen = take.faces.clone().filter(|f| !f.is_empty())?;
        // Nobody moves that often; a document that says so must not cost anything.
        seen.dedup_by(|b, a| b.t - a.t < 100 * MS);
        let (mut i, first) = settled(&seen, 0);
        let mut path = Self { first, moves: vec![] };
        let mut rest = first;
        while let Some(f) = seen.get(i) {
            let (there, place, least) = if near(f.at, rest) {
                let (until, place) = stay(&seen[i..]);
                if until.min(take.duration) - f.t < LONG || apart(place, rest) <= BESIDE {
                    i += 1;
                    continue;
                }
                (i, place, SLOWEST)
            } else {
                let soon = seen[i..].iter().take_while(|n| n.t < f.t + VISIT);
                if let Some(back) = soon.enumerate().find(|(_, n)| near(n.at, rest)) {
                    i += back.0;
                    continue;
                }
                let (there, place) = settled(&seen, i);
                (there, place, FASTEST)
            };
            let free = path.moves.last().map_or(Us::MIN, |m| m.0.end);
            let start = (f.t - UNSEEN / 2).max(free);
            let end = seen[there].t.max(start + least);
            path.moves.push((TimeRange::new(start, end), place));
            rest = place;
            i = there + 1;
        }
        Some(path)
    }
    /// The path for a video that only shows these `pieces` of the take, in order: a move that meets a cut is made
    /// by the cut, because a picture that glides right after one looks like a mistake.
    pub fn cut_to(mut self, pieces: &[TimeRange]) -> Self {
        for (r, _) in &mut self.moves {
            let from = r.start - UNSEEN / 2;
            let i = pieces.partition_point(|p| p.end <= r.start);
            if pieces.get(i).is_some_and(|p| p.start <= from && r.end <= p.end) {
                continue;
            }
            let cut = pieces.iter().skip(i).map(|p| p.start).find(|s| *s > from);
            let at = cut.map_or(r.end, |s| s.min(r.end));
            *r = TimeRange::new(at, at);
        }
        self
    }
    /// At `t` in take time, 0..1 of the camera's picture.
    pub fn at(&self, t: Us) -> Option<Rect> {
        let i = self.moves.partition_point(|m| m.0.start <= t);
        let Some((r, to)) = i.checked_sub(1).map(|i| self.moves[i]) else {
            return Some(self.first);
        };
        let from = i.checked_sub(2).map_or(self.first, |i| self.moves[i].1);
        let k = ease::smooth(progress(t, r.start, r.len()));
        Some(super::xform::mix(from, to, k))
    }
}

fn near(a: Rect, b: Rect) -> bool {
    apart(a, b) <= DEAD_ZONE && (a.h / b.h).max(b.h / a.h) <= DEAD_SIZE
}
/// How far from each other two places are, in widths and heights of the smaller face.
fn apart(a: Rect, b: Rect) -> f32 {
    let d = a.center() - b.center();
    (d.x / a.w.min(b.w)).abs().max((d.y / a.h.min(b.h)).abs())
}

/// Who gets to a place at `i` may only be passing: the first of the next places where they stay, and the middle of
/// where they are while there. Who does not stop is caught where the slowest move ends.
fn settled(seen: &[FaceAt], i: usize) -> (usize, Rect) {
    let mut n = i;
    loop {
        let (until, place) = stay(&seen[n..]);
        let last = seen.get(n + 1).is_none_or(|f| f.t - seen[i].t > SLOWEST);
        if last || until - seen[n].t >= VISIT {
            return (n, place);
        }
        n += 1;
    }
}
/// Until when the first place holds, and the average of the places around it, weighed by how long each lasts.
fn stay(seen: &[FaceAt]) -> (Us, Rect) {
    let (first, end) = (&seen[0], seen[0].t + LONG);
    let (mut c, mut w, mut h, mut time) = (Vec2::ZERO, 0.0, 0.0, 0.0);
    for (n, f) in seen.iter().enumerate() {
        if f.t >= end || !near(f.at, first.at) {
            return (f.t, average(c, w, h, time));
        }
        let next = seen.get(n + 1).map_or(end, |n| n.t.min(end));
        let k = (next - f.t) as f32;
        c = c + f.at.center() * k;
        w += f.at.w * k;
        h += f.at.h * k;
        time += k;
    }
    (Us::MAX, average(c, w, h, time))
}
fn average(c: Vec2, w: f32, h: f32, time: f32) -> Rect {
    Rect::from_center(c * (1.0 / time), w / time, h / time)
}

#[cfg(test)]
mod tests {
    use super::super::camera::framing;
    use super::super::xform::covers;
    use super::*;
    use crate::time::secs;

    /// A square face of `h` of the height of a 16:9 picture.
    fn face(x: f32, y: f32, h: f32) -> Rect {
        Rect::from_center(Vec2::new(x, y), h * 9.0 / 16.0, h)
    }
    fn path(seen: &[(f64, f32)]) -> FacePath {
        let faces = seen.iter().map(|(t, x)| FaceAt {
            t: secs(*t),
            at: face(*x, 0.45, 0.32),
        });
        FacePath::new(&Take {
            duration: secs(7200.0),
            faces: Some(faces.collect()),
            ..Take::default()
        })
        .unwrap()
    }
    fn x(p: &FacePath, t: f64) -> f32 {
        p.at(secs(t)).unwrap().center().x
    }

    #[test]
    fn a_still_person_gives_a_still_picture() {
        assert!(FacePath::new(&Take::default()).is_none());
        let nobody = Take {
            faces: Some(vec![]),
            ..Take::default()
        };
        assert!(FacePath::new(&nobody).is_none());
        // The head moves while they talk; at 20 s they reach for a glass, at 40 s a poster is taken for them.
        let sway: Vec<(f64, f32)> = (0..80)
            .map(|i| match i {
                20 | 21 => (i as f64, 0.62),
                40 => (i as f64, 0.95),
                _ => (i as f64, 0.4 + 0.03 * (i as f32 * 1.7).sin()),
            })
            .collect();
        let p = path(&sway);
        assert!((x(&p, 0.0) - 0.4).abs() < 0.01, "{}", x(&p, 0.0));
        for i in 0..800 {
            assert_eq!(x(&p, i as f64 / 10.0), x(&p, 0.0));
        }
    }

    #[test]
    fn who_changes_place_is_followed_by_one_slow_move() {
        // Walks from the left to the right between 10 and 14 s.
        let walk = [
            (0.0, 0.3),
            (10.0, 0.36),
            (11.0, 0.45),
            (12.0, 0.54),
            (13.0, 0.62),
            (14.0, 0.7),
        ];
        let p = path(&walk);
        assert!((x(&p, 0.0) - 0.3).abs() < 0.01 && x(&p, 9.0) == x(&p, 0.0));
        assert!((x(&p, 14.6) - 0.7).abs() < 0.01 && (x(&p, 60.0) - 0.7).abs() < 0.01);
        let steps: Vec<f32> = (0..1200).map(|i| x(&p, i as f64 / 60.0)).collect();
        let speed: Vec<f32> = steps.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(speed.iter().all(|v| *v >= 0.0));
        // Less than a third of the picture per second, and neither the start nor the end is sudden.
        assert!(speed.iter().all(|v| *v < 0.33 / 60.0));
        assert!(speed.windows(2).all(|w| (w[1] - w[0]).abs() < 2e-4));
        // It starts and ends once.
        let moving: Vec<bool> = speed.iter().map(|v| *v > 1e-5).collect();
        assert_eq!(moving.windows(2).filter(|w| w[0] != w[1]).count(), 2);
        // Coming closer to the camera counts as well.
        let near = [(0.0, 0.3), (10.0, 0.5)].map(|(t, h)| FaceAt {
            t: secs(t),
            at: face(0.5, 0.45, h),
        });
        let p = FacePath::new(&Take {
            faces: Some(near.to_vec()),
            ..Take::default()
        });
        assert!((p.unwrap().at(secs(20.0)).unwrap().h - 0.5).abs() < 0.01);
    }

    #[test]
    fn who_stays_a_little_to_the_side_is_centred_again() {
        // A third of a face, when they lean on the other arm. For a while it is only that.
        let p = path(&[(0.0, 0.5), (100.0, 0.56), (120.0, 0.5)]);
        assert!((0..2000).all(|i| x(&p, i as f64 / 10.0) == 0.5));
        let p = path(&[(0.0, 0.5), (100.0, 0.56), (900.0, 0.51)]);
        assert_eq!(x(&p, 99.0), 0.5);
        let steps: Vec<f32> = (0..600).map(|i| x(&p, 99.0 + i as f64 / 60.0)).collect();
        assert!((steps[599] - 0.56).abs() < 1e-4);
        assert!(steps
            .windows(2)
            .all(|w| (0.0..0.03 / 60.0).contains(&(w[1] - w[0]))));
        assert!((x(&p, 910.0) - 0.51).abs() < 1e-4);
    }

    #[test]
    fn a_cut_makes_the_move_it_meets() {
        let p = path(&[(0.0, 0.3), (10.0, 0.7)]);
        let piece = |a: f64, b: f64| TimeRange::new(secs(a), secs(b));
        // Taken out in the middle of the move, while the person moved, or just before being seen elsewhere.
        for (a, b) in [(10.2, 12.0), (8.0, 9.9), (9.0, 9.4), (3.0, 10.5)] {
            let p = p.clone().cut_to(&[piece(0.0, a), piece(b, 60.0)]);
            for i in 0..600 {
                let t = i as f64 / 10.0;
                if t < a || t >= b {
                    let want = if t < a { 0.3 } else { 0.7 };
                    assert!((x(&p, t) - want).abs() < 1e-6, "{t} of {a}..{b}");
                }
            }
        }
        // One that is elsewhere, or that takes nothing out, changes nothing.
        for pieces in [
            vec![piece(0.0, 60.0)],
            vec![piece(0.0, 5.0), piece(7.0, 20.0), piece(30.0, 60.0)],
        ] {
            let q = p.clone().cut_to(&pieces);
            for i in 0..200 {
                assert_eq!(x(&q, i as f64 / 10.0), x(&p, i as f64 / 10.0));
            }
        }
        // The video starts after they moved.
        let late = p.cut_to(&[piece(10.1, 60.0)]);
        assert!((x(&late, 10.1) - 0.7).abs() < 1e-6);
    }

    #[test]
    fn two_hours_and_hostile_lists_are_cheap() {
        let long: Vec<(f64, f32)> = (0..7200)
            .map(|i| (i as f64, if i / 30 % 2 == 0 { 0.3 } else { 0.7 }))
            .collect();
        let at_once: Vec<(f64, f32)> = (0..50_000)
            .map(|i| (i as f64 * 1e-6, (i % 7) as f32 / 7.0))
            .collect();
        let quick: Vec<(f64, f32)> = (0..50_000)
            .map(|i| (i as f64 * 0.1, (i % 7) as f32 / 7.0))
            .collect();
        let start = std::time::Instant::now();
        assert_eq!(path(&long).moves.len(), 7200 / 30 - 1);
        path(&at_once);
        let p = path(&quick);
        assert!(p.moves.windows(2).all(|m| m[0].0.end <= m[1].0.start));
        assert!(start.elapsed().as_millis() < 500, "{:?}", start.elapsed());
    }

    /// The shapes of a bubble, a wide one, a full video, a split, a vertical and a square one, and of the strip that a
    /// split leaves in a square one.
    const SHAPES: [f32; 7] = [1.0, 16.0 / 9.0, 1.7, 0.62, 9.0 / 16.0, 0.8, 2.5];

    #[test]
    fn the_face_is_in_the_middle_and_the_picture_fills_its_place() {
        let aspect = 16.0 / 9.0;
        for (shape, size) in SHAPES.iter().flat_map(|s| [0.1, 0.32, 0.45].map(|h| (*s, h))) {
            for i in 0..=20 {
                for j in 0..=20 {
                    let (x, y) = (i as f32 / 20.0, j as f32 / 20.0);
                    let f = face(x, y, size);
                    let r = framing(aspect, shape, Some(f), 1.0);
                    assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() < 1.00001 && r.bottom() < 1.00001);
                    assert!((r.w * aspect / r.h / shape - 1.0).abs() < 1e-3, "{shape}: {r:?}");
                    // Never closer than it may, never so close that the face is cut, and as centred as that allows.
                    let whole = framing(aspect, shape, None, 1.0);
                    let closer = whole.w / r.w;
                    assert!((0.999..1.601).contains(&closer), "{closer}");
                    let share = (f.w / r.w).max(f.h / r.h);
                    assert!(share < 0.701 || closer < 1.001, "{shape} {f:?}: {r:?}");
                    assert!(
                        covers(r, f, 1e-4) || !covers(Rect::UNIT, f, 0.0),
                        "{shape} {f:?}: {r:?}"
                    );
                    let closest = closer > 1.59 || share > 0.699;
                    let seen = Vec2::new((x - r.x) / r.w, (y - r.y) / r.h);
                    let edge =
                        |v: f32, lo: f32, len: f32| lo < 1e-4 && v < 0.5 || lo + len > 0.9999 && v > 0.5;
                    assert!((seen.x - 0.5).abs() < 1e-3 || (closest && edge(seen.x, r.x, r.w)));
                    let high = (0.379..0.501).contains(&seen.y);
                    assert!(high || (closest && edge(seen.y, r.y, r.h)), "{seen:?}");
                }
            }
        }
    }

    #[test]
    fn the_picture_comes_closer_only_when_it_has_to() {
        let wide = 16.0 / 9.0;
        let closer = |f: Option<Rect>, zoom: f32| 1.0 / framing(wide, wide, f, zoom).h;
        // Nobody known: the whole picture, as it was.
        assert_eq!(framing(wide, wide, None, 1.0), Rect::UNIT);
        assert_eq!(closer(None, 1.5), 1.5);
        // Who is already in the middle is left alone, and who is far away is brought closer.
        assert_eq!(closer(Some(face(0.5, 0.45, 0.32)), 1.0), 1.0);
        assert!((closer(Some(face(0.5, 0.45, 0.2)), 1.0) - 1.4).abs() < 0.01);
        assert!((closer(Some(face(0.5, 0.45, 0.05)), 1.0) - 1.6).abs() < 0.01);
        // The least that centres them.
        assert!((closer(Some(face(0.4, 0.45, 0.32)), 1.0) - 1.25).abs() < 0.01);
        // What the person asked for is the least, not an addition.
        assert_eq!(closer(Some(face(0.4, 0.45, 0.32)), 1.2), 1.25);
        assert_eq!(closer(Some(face(0.4, 0.45, 0.32)), 2.0), 2.0);
        // A bubble has room at the sides of a wide picture: it moves, without coming closer.
        let r = framing(wide, 1.0, Some(face(0.35, 0.45, 0.32)), 1.0);
        assert!((r.center().x - 0.35).abs() < 1e-4 && r.h == 1.0);
    }

    #[test]
    fn the_framing_never_jumps() {
        let far = |a: Rect, b: Rect| {
            [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h]
                .iter()
                .fold(0.0f32, |m, v| m.max(v.abs()))
        };
        for f in [face(0.2, 0.3, 0.2), face(0.62, 0.6, 0.4), face(0.03, 0.97, 0.1)] {
            // The bubble grows until it fills the video.
            for i in 0..1000 {
                let shape = |i: i32| 0.5 + i as f32 / 1000.0 * 1.5;
                let (a, b) = (
                    framing(1.5, shape(i), Some(f), 1.0),
                    framing(1.5, shape(i + 1), Some(f), 1.0),
                );
                assert!(far(a, b) < 0.005, "{f:?} at {}", shape(i));
            }
            // The face goes across the picture.
            for i in 0..1000 {
                let at = |i: i32| Rect::new(i as f32 / 1000.0 - f.w / 2.0, f.y, f.w, f.h);
                let (a, b) = (
                    framing(1.5, 1.7, Some(at(i)), 1.0),
                    framing(1.5, 1.7, Some(at(i + 1)), 1.0),
                );
                assert!(far(a, b) < 0.005, "{f:?} at {i}");
            }
        }
    }
}
