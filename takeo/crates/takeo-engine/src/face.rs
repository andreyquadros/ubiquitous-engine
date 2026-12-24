//! The face of who is in front of the camera, looked for in its recording. On this computer, and only where a face
//! is: whose it is, nobody asks.

use crate::{Error, Result};
use rustface::{create_detector_with_model, read_model, Detector, ImageData, Model};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use takeo_core::geom::{Rect, Vec2};
use takeo_core::model::FaceAt;
use takeo_core::time::{Us, SEC};
use takeo_media::Nv12Frame;

/// The frontal detector of SeetaFace. BSD-2: `assets/LICENSE-seetaface.txt`.
const MODEL: &[u8] = include_bytes!("../assets/seeta_fd_frontal_v1.0.bin");
/// The smallest face it sees, in pixels.
const SMALLEST: u32 = 40;
/// Longest side of the picture when looking all over it: a face may then be a ninth of the height of a usual camera.
pub const WHOLE: u32 = 640;
/// Around a place it is enough to see the face with this many pixels, and this many times its size of the picture.
const CLOSE: f32 = 56.0;
const AROUND: f32 = 2.4;

/// A face in one picture.
#[derive(Debug, Clone, Copy)]
struct Seen {
    at: Rect,
    /// How sure the detector is: 2 is a guess, 10 and more a face.
    score: f32,
}
impl Seen {
    /// 0..1: large and clear, as the person who is recording.
    fn worth(&self) -> f32 {
        (self.score / 10.0).min(1.0) * (self.at.w.max(self.at.h) / 0.25).min(1.0)
    }
}

struct Finder {
    model: Model,
    detector: Box<dyn Detector>,
}
impl Finder {
    fn new() -> Result<Self> {
        let model = read_model(MODEL)?;
        let detector = Self::detector(&model);
        Ok(Self { model, detector })
    }
    fn detector(model: &Model) -> Box<dyn Detector> {
        let mut d = create_detector_with_model(model.clone());
        d.set_score_thresh(2.0);
        d
    }
    fn whole(&mut self, f: &Nv12Frame) -> Vec<Seen> {
        let k = WHOLE as f32 / f.width.max(f.height) as f32;
        self.look(f, [0, 0, f.width, f.height], k)
    }
    /// Only around a place, for a fifth of the work.
    fn near(&mut self, f: &Nv12Frame, place: Rect) -> Vec<Seen> {
        let (w, h, c) = (f.width as f32, f.height as f32, place.center());
        let face = (place.w * w).max(place.h * h);
        let side = (face * AROUND).min(w).min(h);
        let start = |middle: f32, room: f32| (middle * room - side / 2.0).clamp(0.0, room - side) as u32;
        let part = [start(c.x, w), start(c.y, h), side as u32, side as u32];
        self.look(f, part, CLOSE / face)
    }
    /// In the part `x`, `y`, `w`, `h` of a picture, shrunk to `k` of its size.
    fn look(&mut self, f: &Nv12Frame, [x, y, w, h]: [u32; 4], k: f32) -> Vec<Seen> {
        let small = |v: u32| (v as f32 * k.min(1.0)) as u32;
        let to = (small(w), small(h));
        if to.0.min(to.1) < SMALLEST {
            return vec![];
        }
        let mut px = shrink(f, [x, y, w, h], to);
        stretch(&mut px);
        let look = AssertUnwindSafe(|| self.detector.detect(&ImageData::new(&px, to.0, to.1)));
        let Ok(found) = catch_unwind(look) else {
            tracing::error!(width = to.0, height = to.1, "the face detector panicked");
            // It may have been left halfway through.
            self.detector = Self::detector(&self.model);
            return vec![];
        };
        let across = |v: f32| (x as f32 + v * w as f32 / to.0 as f32) / f.width as f32;
        let down = |v: f32| (y as f32 + v * h as f32 / to.1 as f32) / f.height as f32;
        let seen = found.iter().map(|i| {
            let (b, score) = (i.bbox(), i.score() as f32);
            let (l, t) = (across(b.x() as f32), down(b.y() as f32));
            let (r, b) = (
                across(b.x() as f32 + b.width() as f32),
                down(b.y() as f32 + b.height() as f32),
            );
            Seen {
                at: Rect::new(l, t, r - l, b - t),
                score,
            }
        });
        seen.collect()
    }
}

/// The luma of a part of a picture, in fewer pixels, each the average of what it covers.
pub fn shrink(f: &Nv12Frame, [x, y, w, h]: [u32; 4], (tw, th): (u32, u32)) -> Vec<u8> {
    let covers = |i: u32, from: u32, len: u32, to: u32| {
        let a = from + (i as u64 * len as u64 / to as u64) as u32;
        let b = from + ((i as u64 + 1) * len as u64 / to as u64) as u32;
        a as usize..b.max(a + 1) as usize
    };
    let mut out = Vec::with_capacity(tw as usize * th as usize);
    for row in 0..th {
        let rows = covers(row, y, h, th);
        for col in 0..tw {
            let cols = covers(col, x, w, tw);
            let count = rows.len() * cols.len();
            let line = |r: usize| &f.y[r * f.y_stride as usize..][cols.clone()];
            let sum: usize = rows.clone().flat_map(line).map(|p| *p as usize).sum();
            out.push((sum / count) as u8);
        }
    }
    out
}

/// All the contrast that there is room for: people record in the dark as well.
fn stretch(px: &mut [u8]) {
    let mut count = [0usize; 256];
    px.iter().for_each(|p| count[*p as usize] += 1);
    let level = |percent: usize| {
        let mut n = 0;
        let mut enough = |c: &usize| {
            n += c;
            n * 100 >= px.len() * percent
        };
        count.iter().position(&mut enough).unwrap_or(0) as f32
    };
    // With less than that between them there is only noise to make larger.
    let (dark, light) = (level(1), level(99));
    let k = 255.0 / (light - dark).max(16.0);
    px.iter_mut().for_each(|p| *p = ((*p as f32 - dark) * k) as u8);
}

/// Which face is the person's, decided with all the pictures at once: the one that is large and clear for longest.
/// Going after a face somewhere else has a price, so it has to stay there: what is taken for a face once is not
/// followed, nor who comes to the door, nor a portrait on the wall when the person looks down for a moment.
#[derive(Default)]
struct Track {
    /// Every face, with the one that comes before it on the best way there.
    seen: Vec<(Us, Rect, Option<usize>)>,
    /// The best ways up to now, best first: what each is worth and its last face.
    ways: Vec<(f32, usize)>,
}
/// In good looks at a face.
const PRICE: f32 = 3.0;
const ENOUGH: f32 = 2.0;

impl Track {
    fn place(&self) -> Option<Rect> {
        self.ways.first().map(|(_, i)| self.seen[*i].1)
    }
    fn add(&mut self, t: Us, faces: &[Seen]) {
        let before = self.ways.len();
        for f in faces {
            let come = |(worth, i): &(f32, usize)| (worth - price(self.seen[*i].1, f.at), Some(*i));
            let ways = self.ways[..before].iter().map(come);
            let (worth, from) = ways.fold((0.0, None), |a, b| if b.0 > a.0 { b } else { a });
            self.ways.push((worth + f.worth(), self.seen.len()));
            self.seen.push((t, f.at, from));
        }
        self.ways.sort_by(|a, b| b.0.total_cmp(&a.0));
        // One for each place, and nobody is surrounded by more people than this.
        let mut kept: Vec<(f32, usize)> = vec![];
        for w in &self.ways {
            let place = self.seen[w.1].1;
            if kept.len() < 8 && !kept.iter().any(|k| price(self.seen[k.1].1, place) == 0.0) {
                kept.push(*w);
            }
        }
        self.ways = kept;
    }
    /// The way of the person, first look first. Empty when there is not enough of one.
    fn path(&self) -> Vec<(Us, Rect)> {
        let best = self.ways.first().filter(|w| w.0 >= ENOUGH).map(|w| w.1);
        let mut path: Vec<_> = std::iter::successors(best, |i| self.seen[*i].2)
            .map(|i| (self.seen[i].0, self.seen[i].1))
            .collect();
        path.reverse();
        path
    }
}
/// How far a place is from another, in sizes of the face, and how many times larger or smaller the face.
fn apart(a: Rect, b: Rect) -> (f32, f32) {
    let d: Vec2 = a.center() - b.center();
    let far = (d.x / a.w.max(b.w)).abs().max((d.y / a.h.max(b.h)).abs());
    (far, (a.h / b.h).max(b.h / a.h))
}
/// Of taking a face at `b` for the one that was at `a`: nothing while a head only moves.
fn price(a: Rect, b: Rect) -> f32 {
    let (far, size) = apart(a, b);
    PRICE * ((far - 0.5).max(0.0) / 2.0 + (size - 1.3).max(0.0)).min(1.0)
}

/// Only the changes of place, each with the average of the looks until the next one: a head is never quite still.
/// Two looks make a change, because now and then the detector is wrong about where a face ends.
fn places(path: &[(Us, Rect)]) -> Vec<FaceAt> {
    let mut out: Vec<FaceAt> = vec![];
    let mut looks = 0.0;
    let same = |a: Rect, b: Rect| {
        let (far, size) = apart(a, b);
        far < 0.2 && size < 1.2
    };
    for (i, &(t, at)) in path.iter().enumerate() {
        match out.last_mut() {
            Some(f) if same(f.at, at) => {
                looks += 1.0;
                let mix = |a: f32, b: f32| a + (b - a) / looks;
                f.at = Rect::new(
                    mix(f.at.x, at.x),
                    mix(f.at.y, at.y),
                    mix(f.at.w, at.w),
                    mix(f.at.h, at.h),
                );
            }
            Some(f) if path.get(i + 1).is_none_or(|next| same(f.at, next.1)) => {}
            _ => {
                looks = 1.0;
                out.push(FaceAt { t, at });
            }
        }
    }
    out
}

/// Where the face is along `length`, looking about once a second at what `film` shows at a moment.
pub fn follow(
    film: &mut dyn FnMut(Us) -> Result<Option<Arc<Nv12Frame>>>,
    length: Us,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Vec<FaceAt>> {
    /// An hour at one a second. A longer take is looked at less often, a short one more, or there would be nothing
    /// to decide with.
    const MOST: Us = 3600;
    const LEAST: Us = 10;
    let mut finder = Finder::new()?;
    let mut track = Track::default();
    let looks = (length / SEC).clamp(LEAST, MOST);
    // Looks without anybody, and whether the best face of the last one was not who is being followed.
    let (mut lost, mut elsewhere, mut last) = (0, false, None);
    for n in 0..looks {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled.into());
        }
        progress(n as f32 / looks as f32);
        let t = length * n / looks;
        let Some(f) = film(t)? else { continue };
        // The same picture, of a camera that stopped, says nothing new.
        if last.replace(f.pts) == Some(f.pts) {
            continue;
        }
        let place = track.place();
        let mut faces = match place {
            // All over now and then, or whoever is followed by mistake would be followed forever.
            Some(p) if !elsewhere && n % 10 != 0 => finder.near(&f, p),
            _ => vec![],
        };
        // The slow look is not for every second of an empty chair.
        if faces.is_empty() && (lost < 5 || n % 5 == 0) {
            faces = finder.whole(&f);
        }
        let best = faces.iter().max_by(|a, b| a.worth().total_cmp(&b.worth()));
        lost = if best.is_some() { 0 } else { lost + 1 };
        elsewhere = best.zip(place).is_some_and(|(b, p)| price(p, b.at) > 0.0);
        track.add(t, &faces);
    }
    progress(1.0);
    Ok(places(&track.path()))
}

#[cfg(test)]
#[path = "../tests/common/person.rs"]
mod person;
#[cfg(test)]
mod tests {
    use super::*;
    use takeo_core::time::to_secs;

    /// Somebody in the picture: the middle of the face and its height, 0..1.
    type Person = ((f32, f32), f32);
    const W: u32 = 640;
    const H: u32 = 360;

    /// What a camera sees: a wall with a window and a shelf, and people.
    fn room(people: &[Person]) -> Nv12Frame {
        // Decoders leave room at the end of the lines.
        let stride = W + 48;
        let mut f = Nv12Frame {
            width: W,
            height: H,
            pts: 0,
            y: vec![0; (stride * H) as usize],
            y_stride: stride,
            uv: vec![128; (stride * H / 2) as usize],
            uv_stride: stride,
            color: Default::default(),
        };
        for (i, p) in f.y.iter_mut().enumerate() {
            let (x, y) = (i as u32 % stride, i as u32 / stride);
            *p = match (x, y) {
                (W.., _) => 255,
                (430..=560, 40..=160) => 210,
                (40..=200, 250..=262) => 70,
                _ => 110 + (y / 12) as u8,
            };
        }
        for (middle, height) in people {
            person::draw(&mut f, *middle, *height);
        }
        f
    }
    /// The same with this much light.
    fn taken(room: &Nv12Frame, t: Us, light: f32) -> Nv12Frame {
        let mut f = room.clone();
        f.pts = t;
        f.y.iter_mut().for_each(|p| *p = (*p as f32 * light) as u8);
        person::grain(&mut f, t as u32);
        f
    }
    fn watch(length: Us, light: f32, scene: impl Fn(f64) -> Vec<Person>) -> Vec<FaceAt> {
        let mut now = (vec![], room(&[]));
        let film = &mut |t| {
            let people = scene(to_secs(t));
            if people != now.0 {
                now = (people.clone(), room(&people));
            }
            Ok(Some(Arc::new(taken(&now.1, t, light))))
        };
        let v = follow(film, length, &mut |_| {}, &AtomicBool::new(false)).unwrap();
        println!("{v:?}");
        v
    }
    /// Within 4% of the picture.
    fn is_at(f: &FaceAt, ((x, y), h): Person) -> bool {
        let (c, near) = (f.at.center(), |a: f32, b: f32| (a - b).abs() < 0.04);
        near(c.x, x) && near(c.y, y) && near(f.at.h, h)
    }

    #[test]
    fn a_still_person_is_one_place() {
        let sway = |t: f64| ((0.4 + 0.008 * (t * 1.7).sin() as f32, 0.45), 0.32);
        let v = watch(40 * SEC, 1.0, |t| vec![sway(t)]);
        assert!(v.len() <= 2 && v[0].t == 0, "{v:?}");
        assert!(v.iter().all(|f| is_at(f, ((0.4, 0.45), 0.32))));
        // Shorter than the seconds that there are to look at.
        assert_eq!(watch(3 * SEC, 1.0, |t| vec![sway(t)]).len(), 1);
    }

    #[test]
    fn who_walks_is_followed() {
        let walk = |t: f64| ((0.25 + 0.5 * ((t - 12.0) / 5.0).clamp(0.0, 1.0) as f32, 0.4), 0.3);
        let v = watch(30 * SEC, 1.0, |t| vec![walk(t)]);
        assert!(is_at(&v[0], walk(0.0)) && is_at(&v[v.len() - 1], walk(30.0)));
        assert!((2..=8).contains(&v.len()));
        for f in &v {
            assert!(is_at(f, walk(to_secs(f.t))), "{f:?}");
        }
        assert!((16 * SEC..=18 * SEC).contains(&v[v.len() - 1].t));
        // From one end to the other between two looks, and closer to the camera.
        let jump = |t: f64| match t < 12.0 {
            true => ((0.2, 0.5), 0.2),
            false => ((0.75, 0.45), 0.4),
        };
        let v = watch(24 * SEC, 1.0, |t| vec![jump(t)]);
        assert!(v.len() == 2 && is_at(&v[0], jump(0.0)) && is_at(&v[1], jump(20.0)));
        assert_eq!(v[1].t, 12 * SEC);
    }

    #[test]
    fn a_change_of_place_is_seen_twice() {
        let places = |sizes: &[f32]| {
            let looks = sizes.iter().enumerate();
            let looks = looks.map(|(i, h)| {
                (
                    i as Us * SEC,
                    Rect::from_center(Vec2::new(0.5, 0.45), h * 0.6, *h),
                )
            });
            places(&looks.collect::<Vec<_>>())
        };
        let still = places(&[0.4, 0.4, 0.4, 0.4]);
        assert_eq!(still.len(), 1);
        // Now and then the detector takes the hair for a part of the face, or the last look is at who gets up.
        assert_eq!(places(&[0.4, 0.4, 0.52, 0.4, 0.4]), still);
        assert_eq!(places(&[0.4, 0.4, 0.4, 0.52]), still);
        let closer = places(&[0.4, 0.4, 0.52, 0.52]);
        assert!(closer.len() == 2 && closer[1].t == 2 * SEC && closer[1].at.h == 0.52);
        assert_eq!(places(&[0.4]), still);
    }

    #[test]
    fn of_two_people_it_is_the_one_who_records() {
        let (teacher, other) = (((0.65, 0.45), 0.34), ((0.2, 0.35), 0.2));
        // The other one is there all the time. The teacher looks down at 10 s and again at 20 s.
        let down = |t: f64| (10.0..14.0).contains(&t) || (20.0..22.0).contains(&t);
        let v = watch(30 * SEC, 1.0, |t| match down(t) {
            true => vec![other],
            false => vec![other, teacher],
        });
        assert!(v.iter().all(|f| is_at(f, teacher)), "{v:?}");
        // Somebody helps with the camera and stays there, smaller, when the teacher comes.
        let v = watch(30 * SEC, 1.0, |t| match t < 4.0 {
            true => vec![other],
            false => vec![other, teacher],
        });
        assert!(is_at(&v[v.len() - 1], teacher), "{v:?}");
        assert!((4 * SEC..=11 * SEC).contains(&v[v.len() - 1].t), "{v:?}");
        // The teacher goes and does not come back.
        let v = watch(40 * SEC, 1.0, |t| match t < 10.0 {
            true => vec![other, teacher],
            false => vec![other],
        });
        assert!(v.len() == 2 && is_at(&v[0], teacher) && is_at(&v[1], other));
    }

    #[test]
    fn who_is_lost_and_comes_back() {
        let there = ((0.35, 0.5), 0.3);
        let away = |t: f64| (10.0..22.0).contains(&t);
        // Meanwhile something looks like a face for a second.
        let v = watch(32 * SEC, 1.0, |t| match t {
            t if (15.0..16.0).contains(&t) => vec![((0.8, 0.4), 0.3)],
            t if away(t) => vec![],
            _ => vec![there],
        });
        assert!(v.len() == 1 && is_at(&v[0], there), "{v:?}");
        // They come back to another place.
        let other = ((0.7, 0.45), 0.36);
        let v = watch(36 * SEC, 1.0, |t| match t {
            t if away(t) => vec![],
            t if t < 10.0 => vec![there],
            _ => vec![other],
        });
        assert!(v.len() == 2 && is_at(&v[0], there) && is_at(&v[1], other));
        assert!((22 * SEC..=25 * SEC).contains(&v[1].t));
    }

    #[test]
    fn nobody_is_nobody() {
        assert_eq!(watch(20 * SEC, 1.0, |_| vec![]), []);
        // Once is a mistake.
        let once = |t: f64| (7.0..8.0).contains(&t);
        let v = watch(20 * SEC, 1.0, |t| match once(t) {
            true => vec![((0.5, 0.5), 0.3)],
            false => vec![],
        });
        assert_eq!(v, []);
        // The lens is covered, and there are no pictures at all.
        assert_eq!(watch(10 * SEC, 0.0, |_| vec![]), []);
        let v = follow(&mut |_| Ok(None), 10 * SEC, &mut |_| {}, &AtomicBool::new(false));
        assert_eq!(v.unwrap(), []);
    }

    #[test]
    fn in_the_dark() {
        let there = ((0.55, 0.45), 0.34);
        let v = watch(12 * SEC, 0.16, |_| vec![there]);
        assert!(v.len() == 1 && is_at(&v[0], there), "{v:?}");
    }

    #[test]
    fn it_can_be_stopped() {
        let cancel = AtomicBool::new(false);
        let mut looks = 0;
        let film = &mut |t| {
            looks += 1;
            Ok(Some(Arc::new(taken(&room(&[]), t, 1.0))))
        };
        let stop = &mut |k| cancel.store(k >= 0.2, Ordering::Relaxed);
        let e = follow(film, 60 * SEC, stop, &cancel).unwrap_err();
        assert_eq!(e.downcast_ref::<Error>(), Some(&Error::Cancelled));
        assert_eq!(looks, 13);
        // What cannot be read is said.
        let film = &mut |_| Err(anyhow::anyhow!("estragado"));
        assert!(follow(film, SEC, &mut |_| {}, &AtomicBool::new(false)).is_err());
    }

    struct Bomb;
    impl Detector for Bomb {
        fn detect(&mut self, _: &ImageData) -> Vec<rustface::FaceInfo> {
            panic!("on purpose")
        }
        fn set_window_size(&mut self, _: u32) {}
        fn set_slide_window_step(&mut self, _: u32, _: u32) {}
        fn set_min_face_size(&mut self, _: u32) {}
        fn set_max_face_size(&mut self, _: u32) {}
        fn set_pyramid_scale_factor(&mut self, _: f32) {}
        fn set_score_thresh(&mut self, _: f64) {}
    }
    #[test]
    fn a_detector_that_breaks_is_replaced() {
        let mut finder = Finder::new().unwrap();
        finder.detector = Box::new(Bomb);
        let f = taken(&room(&[((0.5, 0.5), 0.3)]), 0, 1.0);
        assert!(finder.whole(&f).is_empty());
        assert_eq!(finder.whole(&f).len(), 1);
    }

    #[test]
    fn a_picture_of_any_shape_is_looked_at() {
        let mut finder = Finder::new().unwrap();
        for (w, h) in [(2, 2), (640, 30), (30, 640), (41, 41), (90, 640), (1920, 1080)] {
            let f = Nv12Frame {
                width: w,
                height: h,
                y: (0..w * h).map(|i| (i * 7 % 251) as u8).collect(),
                y_stride: w,
                uv: vec![],
                uv_stride: w,
                pts: 0,
                color: Default::default(),
            };
            finder.whole(&f);
            // Also around places that are not quite in it.
            for r in [
                Rect::UNIT,
                Rect::new(-0.3, 0.9, 0.4, 0.3),
                Rect::new(1.2, -0.2, 0.01, 0.01),
            ] {
                finder.near(&f, r);
            }
        }
    }
}
