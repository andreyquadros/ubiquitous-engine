//! Where the recording and the camera go, before any zoom: one arrangement per `CameraLayout`, and the
//! animated way from one to the next.

use super::ease;
use super::xform::{mix, Canvas};
use crate::geom::{Rect, Vec2};
use crate::model::{CameraLayout, CameraShape, Corner, Project, ScreenFit, WindowFrame};
use crate::time::{TimeRange, Us, MS};
use std::collections::BTreeSet;

/// What there is to show of a take.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Subject {
    /// Width over height of the part of the recording that is shown.
    pub aspect: f32,
    pub screen: bool,
    pub camera: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pane {
    /// Where the recording is seen, without the title bar above it.
    pub rect: Rect,
    /// 1: a zoom grows the picture over everything around it. 0: it stays inside `rect`.
    pub overflow: f32,
    /// Height of the title bar.
    pub bar: f32,
    pub radius: f32,
    pub shadow: f32,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cam {
    pub rect: Rect,
    /// Corner radius as a fraction of the shorter side.
    pub round: f32,
    pub opacity: f32,
    /// 1 floating over the screen, 0 part of the page.
    pub bubble: f32,
    /// How much of its outline shows: all of it, except where the camera fills the video.
    pub outline: f32,
    /// Point of `rect` (0..1) that stays still when it shrinks.
    pub pivot: Vec2,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stage {
    pub screen: Pane,
    pub cam: Option<Cam>,
    /// Height of the line between screen and camera when they are stacked: where captions go.
    pub seam: Option<f32>,
}

/// Title bar height as a fraction of the recording's shorter side.
fn bar_ratio(f: WindowFrame) -> f32 {
    match f {
        WindowFrame::None => 0.0,
        WindowFrame::MacLight | WindowFrame::MacDark => 0.044,
        WindowFrame::Browser => 0.064,
    }
}

fn contain(p: &Project, area: Rect, aspect: f32) -> Pane {
    let bar = bar_ratio(p.canvas.frame) * aspect.min(1.0);
    let window = area.fit(aspect / (1.0 + bar));
    let h = window.h / (1.0 + bar);
    let bleeds = p.canvas.padding < 0.004;
    Pane {
        rect: Rect::new(window.x, window.y + window.h - h, window.w, h),
        overflow: 1.0,
        bar: window.h - h,
        radius: if bleeds {
            0.0
        } else {
            p.canvas.radius * window.w.min(window.h)
        },
        shadow: p.canvas.shadow,
    }
}
fn bleed(rect: Rect) -> Pane {
    Pane {
        rect,
        overflow: 0.0,
        bar: 0.0,
        radius: 0.0,
        shadow: 0.0,
    }
}
fn window(p: &Pane) -> Rect {
    Rect::new(p.rect.x, p.rect.y - p.bar, p.rect.w, p.rect.h + p.bar)
}

/// What is in force at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub layout: CameraLayout,
    /// A presentation: the recording fills the canvas. `Some(false)` leaves the camera out.
    pub full: Option<bool>,
}
impl From<CameraLayout> for Look {
    fn from(layout: CameraLayout) -> Self {
        Self { layout, full: None }
    }
}

/// Layouts that make no difference are the same one, so nothing animates between them.
pub fn effective(l: CameraLayout, sub: &Subject) -> CameraLayout {
    match (sub.screen, sub.camera) {
        (_, false) => CameraLayout::Hidden,
        // There is nothing else to look at.
        (false, true) => CameraLayout::Full,
        _ => l,
    }
}

pub fn arrange(p: &Project, sub: &Subject, look: impl Into<Look>, cv: &Canvas) -> Stage {
    let look = look.into();
    let layout = match (look.full, look.layout) {
        (Some(false), _) => CameraLayout::Hidden,
        // The page they shared belongs to the slides now.
        (Some(true), CameraLayout::Split { .. }) => CameraLayout::Corner {
            corner: Corner::BottomRight,
        },
        (_, l) => l,
    };
    let style = &p.camera;
    let crop = p.canvas.fit == ScreenFit::SmartCrop;
    let inner = cv.rect().inset(p.canvas.padding * cv.s);
    let alone = if crop {
        bleed(cv.rect())
    } else if look.full.is_some() {
        // Whole, and not cropped to the shape of the canvas: slides have text up to their edges.
        Pane {
            overflow: 1.0,
            ..bleed(cv.rect().fit(sub.aspect))
        }
    } else {
        contain(p, inner, sub.aspect)
    };
    let mut stage = Stage {
        screen: alone,
        cam: None,
        seam: None,
    };
    let bubble = |center: &dyn Fn(f32, f32) -> (Vec2, Vec2)| {
        let m = style.margin * cv.s;
        let mut h = (style.size * cv.s).min(cv.h - 2.0 * m);
        let ratio = match style.shape {
            CameraShape::Circle | CameraShape::Rounded => 1.0,
            CameraShape::Wide => 16.0 / 9.0,
        };
        h = h.min((cv.w - 2.0 * m) / ratio).max(cv.s * 0.02);
        let (c, pivot) = center(h * ratio, h);
        Some(Cam {
            rect: Rect::from_center(c, h * ratio, h),
            round: 0.5 * style.roundness(),
            opacity: 1.0,
            bubble: 1.0,
            outline: 1.0,
            pivot,
        })
    };
    match effective(layout, sub) {
        CameraLayout::Hidden => {}
        CameraLayout::Corner { corner } => {
            stage.cam = bubble(&|w, h| {
                let m = style.margin * cv.s;
                let (right, bottom) = match corner {
                    Corner::TopLeft => (0.0, 0.0),
                    Corner::TopRight => (1.0, 0.0),
                    Corner::BottomLeft => (0.0, 1.0),
                    Corner::BottomRight => (1.0, 1.0),
                };
                let x = ease::lerp(m + w / 2.0, cv.w - m - w / 2.0, right);
                let y = ease::lerp(m + h / 2.0, cv.h - m - h / 2.0, bottom);
                (Vec2::new(x, y), Vec2::new(right, bottom))
            });
        }
        CameraLayout::Free { at } => {
            stage.cam = bubble(&|w, h| {
                let keep = |v: f32, len: f32, max: f32| {
                    v.clamp((len / 2.0).min(max / 2.0), (max - len / 2.0).max(max / 2.0))
                };
                let c = Vec2::new(keep(at.x * cv.w, w, cv.w), keep(at.y * cv.h, h, cv.h));
                (c, Vec2::new(0.5, 0.5))
            });
        }
        CameraLayout::Full => {
            stage.cam = Some(Cam {
                rect: cv.rect(),
                round: 0.0,
                opacity: 1.0,
                bubble: 0.0,
                outline: 0.0,
                pivot: Vec2::new(0.5, 0.5),
            });
        }
        CameraLayout::Split { camera_first } => {
            let (screen, cam) = split(p, sub, camera_first, cv, inner, crop);
            if cv.w <= cv.h {
                let (a, b) = if camera_first {
                    (cam, window(&screen))
                } else {
                    (window(&screen), cam)
                };
                stage.seam = Some((a.bottom() + b.y) / 2.0);
            }
            stage.cam = Some(Cam {
                rect: cam,
                round: (screen.radius / cam.w.min(cam.h).max(1.0)).min(0.5),
                opacity: 1.0,
                bubble: 0.0,
                outline: 1.0,
                pivot: Vec2::new(0.5, 0.5),
            });
            stage.screen = screen;
        }
    }
    stage
}

fn split(
    p: &Project,
    sub: &Subject,
    camera_first: bool,
    cv: &Canvas,
    inner: Rect,
    crop: bool,
) -> (Pane, Rect) {
    let stacked = cv.w <= cv.h;
    if crop {
        // Edge to edge, the recording a little larger.
        let part = |from: f32, len: f32| {
            if stacked {
                Rect::new(0.0, from * cv.h, cv.w, len * cv.h)
            } else {
                Rect::new(from * cv.w, 0.0, len * cv.w, cv.h)
            }
        };
        let k = if stacked { 0.6 } else { 0.66 };
        return if camera_first {
            (bleed(part(1.0 - k, k)), part(0.0, 1.0 - k))
        } else {
            (bleed(part(0.0, k)), part(k, 1.0 - k))
        };
    }
    let gap = (p.canvas.padding * 0.45).max(0.02) * cv.s;
    let mut pane;
    let cam;
    if stacked {
        pane = contain(
            p,
            Rect::new(inner.x, inner.y, inner.w, inner.h * 0.58),
            sub.aspect,
        );
        let win = window(&pane);
        let h = (inner.h - win.h - gap).min(inner.w).max(inner.h * 0.25);
        let top = inner.y + (inner.h - (win.h + gap + h)) / 2.0;
        let (cam_y, win_y) = if camera_first {
            (top, top + h + gap)
        } else {
            (top + win.h + gap, top)
        };
        pane.rect.y = win_y + pane.bar;
        cam = Rect::new(inner.x, cam_y, inner.w, h);
    } else {
        let w = inner.w * 0.31;
        pane = contain(
            p,
            Rect::new(inner.x, inner.y, inner.w - w - gap, inner.h),
            sub.aspect,
        );
        let win = window(&pane);
        let h = win.h.max(inner.h * 0.5).min(inner.h);
        let left = inner.x + (inner.w - (win.w + gap + w)) / 2.0;
        let (cam_x, win_x) = if camera_first {
            (left, left + w + gap)
        } else {
            (left + win.w + gap, left)
        };
        pane.rect.x = win_x;
        cam = Rect::new(cam_x, inner.y + (inner.h - h) / 2.0, w, h);
    }
    pane.overflow = 0.0;
    (pane, cam)
}

pub fn blend(a: &Stage, b: &Stage, k: f32) -> Stage {
    let f = |a: f32, b: f32| ease::lerp(a, b, k);
    let (x, y) = (&a.screen, &b.screen);
    // One that appears or leaves does it in place: a bubble pops, a full picture dissolves.
    let alone = |c: Cam, k: f32| {
        let s = if c.bubble > 0.5 {
            ease::lerp(0.7, 1.0, k)
        } else {
            ease::lerp(1.08, 1.0, k)
        };
        Cam {
            rect: c.rect.transformed(c.rect.center(), s, Vec2::ZERO),
            opacity: c.opacity * ease::ramp(0.0, 0.8, k),
            ..c
        }
    };
    Stage {
        screen: Pane {
            rect: mix(x.rect, y.rect, k),
            overflow: f(x.overflow, y.overflow),
            bar: f(x.bar, y.bar),
            radius: f(x.radius, y.radius),
            shadow: f(x.shadow, y.shadow),
        },
        cam: match (a.cam, b.cam) {
            (Some(a), Some(b)) => Some(Cam {
                rect: mix(a.rect, b.rect, k),
                round: f(a.round, b.round),
                opacity: f(a.opacity, b.opacity),
                bubble: f(a.bubble, b.bubble),
                outline: f(a.outline, b.outline),
                pivot: a.pivot.lerp(b.pivot, k),
            }),
            (Some(a), None) => Some(alone(a, 1.0 - k)),
            (None, Some(b)) => Some(alone(b, k)),
            (None, None) => None,
        },
        seam: if k < 0.5 { a.seam } else { b.seam },
    }
}

/// What is in force along the timeline.
#[derive(Debug, Clone)]
pub struct Schedule<T> {
    /// From when each one holds; the first holds since ever.
    points: Vec<(Us, T)>,
}
impl Schedule<Look> {
    pub fn both(cameras: &Schedule<CameraLayout>, full: &Schedule<Option<bool>>) -> Self {
        let look = |t: Us| Look {
            layout: cameras.settled(t),
            full: full.settled(t),
        };
        let mut times: Vec<Us> = cameras.points.iter().map(|p| p.0).collect();
        times.extend(full.points.iter().map(|p| p.0));
        times.sort_unstable();
        times.dedup();
        let mut s = Self {
            points: vec![(Us::MIN, look(Us::MIN))],
        };
        times.into_iter().skip(1).for_each(|t| s.push(t, look(t)));
        s
    }
}
impl<T: Copy + PartialEq> Schedule<T> {
    pub const MOVE: Us = 700 * MS;
    /// A layout seen for less than this would only flicker.
    pub const FLICKER: Us = 250 * MS;

    /// `spans` in the order of the document: where they overlap the last one wins.
    pub fn new(base: T, spans: &[(TimeRange, T)]) -> Self {
        let mut edges: Vec<(Us, bool, usize)> = vec![];
        for (i, (r, _)) in spans
            .iter()
            .enumerate()
            .filter(|(_, s)| s.0.len() >= Self::FLICKER)
        {
            edges.push((r.start, true, i));
            edges.push((r.end, false, i));
        }
        edges.sort_unstable();
        let mut active = BTreeSet::new();
        let mut out = Self {
            points: vec![(Us::MIN, base)],
        };
        let mut i = 0;
        while i < edges.len() {
            let t = edges[i].0;
            while i < edges.len() && edges[i].0 == t {
                if edges[i].1 {
                    active.insert(edges[i].2);
                } else {
                    active.remove(&edges[i].2);
                }
                i += 1;
            }
            out.push(t, active.last().map_or(base, |i| spans[*i].1));
        }
        out
    }
    fn push(&mut self, t: Us, v: T) {
        let points = &mut self.points;
        while points.len() > 1 && t - points[points.len() - 1].0 < Self::FLICKER {
            points.pop();
        }
        if points[points.len() - 1].1 != v {
            points.push((t, v));
        }
    }
    fn index(&self, t: Us) -> usize {
        // The first point is before every `t`.
        self.points.partition_point(|p| p.0 <= t).saturating_sub(1)
    }
    pub fn settled(&self, t: Us) -> T {
        self.points[self.index(t)].1
    }
    /// `(from, to, progress)` at `t`. Changes made before `since` (the start of the clip on screen) are over.
    pub fn at(&self, t: Us, since: Us) -> (T, T, f32) {
        // A change a couple of frames after the cut belongs to the cut.
        let settled = since.saturating_add(50 * MS);
        let t = t.max(settled);
        let i = self.index(t);
        let (start, to) = self.points[i];
        let Some(&(_, from)) = i.checked_sub(1).and_then(|i| self.points.get(i)) else {
            return (to, to, 1.0);
        };
        if start <= settled {
            return (to, to, 1.0);
        }
        let len = self
            .points
            .get(i + 1)
            .map_or(Self::MOVE, |n| (n.0 - start).min(Self::MOVE));
        let k = crate::motion::progress(t, start, len);
        (from, to, ease::spring(k))
    }
    /// Everything in force at some moment of `r`.
    pub fn during(&self, r: TimeRange) -> impl Iterator<Item = T> + '_ {
        self.points[self.index(r.start)..]
            .iter()
            .take_while(move |p| p.0 < r.end)
            .map(|p| p.1)
    }
}

#[cfg(test)]
mod tests {
    use super::super::xform::{covers, intersect};
    use super::*;
    use crate::time::SEC;

    const WIDE: Subject = Subject {
        aspect: 16.0 / 9.0,
        screen: true,
        camera: true,
    };
    fn corner(c: Corner) -> CameraLayout {
        CameraLayout::Corner { corner: c }
    }

    #[test]
    fn nothing_leaves_the_canvas_and_panels_do_not_overlap() {
        let layouts = [
            CameraLayout::Hidden,
            corner(Corner::TopLeft),
            corner(Corner::BottomRight),
            CameraLayout::Free {
                at: Vec2::new(0.0, 1.0),
            },
            CameraLayout::Full,
            CameraLayout::Split { camera_first: false },
            CameraLayout::Split { camera_first: true },
        ];
        for size in [
            (1920, 1080),
            (1080, 1920),
            (1080, 1080),
            (1080, 1350),
            (1440, 1080),
        ] {
            let cv = Canvas::new(size.0, size.1);
            for fit in [ScreenFit::Contain, ScreenFit::SmartCrop] {
                for frame in [WindowFrame::None, WindowFrame::Browser] {
                    for shape in [CameraShape::Circle, CameraShape::Rounded, CameraShape::Wide] {
                        for aspect in [16.0 / 9.0, 0.5, 3.2] {
                            for l in layouts {
                                let mut p = Project::default();
                                p.canvas.fit = fit;
                                p.canvas.frame = frame;
                                p.camera.shape = shape;
                                let sub = Subject { aspect, ..WIDE };
                                let s = arrange(&p, &sub, l, &cv);
                                let win = window(&s.screen);
                                assert!(covers(cv.rect(), win, 0.1), "{size:?} {l:?} {win:?}");
                                assert!(win.w > 1.0 && win.h > 1.0);
                                if fit == ScreenFit::Contain {
                                    let r = s.screen.rect;
                                    assert!((r.w / r.h / aspect - 1.0).abs() < 1e-3);
                                }
                                let Some(cam) = s.cam else { continue };
                                assert!(covers(cv.rect(), cam.rect, 0.1), "{size:?} {l:?} {cam:?}");
                                if matches!(l, CameraLayout::Split { .. }) {
                                    let hit = intersect(win, cam.rect).map_or(0.0, |r| r.w.min(r.h));
                                    assert!(hit < 0.1, "{size:?} {l:?} {win:?} {cam:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn the_last_span_wins_and_flickers_are_ignored() {
        let r = |a: f64, b: f64| TimeRange::new((a * SEC as f64) as Us, (b * SEC as f64) as Us);
        let split = CameraLayout::Split { camera_first: false };
        let s = Schedule::new(
            CameraLayout::Hidden,
            &[
                (r(1.0, 9.0), CameraLayout::Full),
                (r(3.0, 5.0), split),
                (r(9.1, 12.0), CameraLayout::Full),
                (r(15.0, 15.1), CameraLayout::Full),
            ],
        );
        let settled = |t: f64| s.at((t * SEC as f64) as Us, 0).1;
        assert_eq!(settled(0.5), CameraLayout::Hidden);
        assert_eq!(
            (settled(2.0), settled(4.0), settled(8.0)),
            (CameraLayout::Full, split, CameraLayout::Full)
        );
        assert_eq!(
            (settled(9.05), settled(13.0)),
            (CameraLayout::Full, CameraLayout::Hidden)
        );
        assert_eq!(settled(15.05), CameraLayout::Hidden);
        // Starts from where it was, ends where it goes, and does not animate over a clip change.
        assert_eq!(s.at(3 * SEC, 0), (CameraLayout::Full, split, 0.0));
        assert_eq!(s.at(4 * SEC, 0).2, 1.0);
        assert_eq!(s.at(3 * SEC + 100 * MS, 3 * SEC).2, 1.0);
    }
    #[test]
    fn a_screen_without_camera_ignores_the_camera_layouts() {
        let p = Project::default();
        let cv = Canvas::new(1920, 1080);
        let sub = Subject {
            camera: false,
            ..WIDE
        };
        let a = arrange(&p, &sub, CameraLayout::Hidden, &cv);
        for l in [CameraLayout::Full, CameraLayout::Split { camera_first: true }] {
            assert_eq!(arrange(&p, &sub, l, &cv), a);
        }
        let only = Subject {
            screen: false,
            ..WIDE
        };
        assert_eq!(
            arrange(&p, &only, corner(Corner::TopLeft), &cv).cam.unwrap().rect,
            cv.rect()
        );
    }
}
