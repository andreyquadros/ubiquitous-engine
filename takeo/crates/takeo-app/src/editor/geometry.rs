//! What is where on the picture: turns the description of the drawn frame back into places that can be grabbed, and
//! a movement of the hand back into numbers of the document. No drawing here.

use takeo_core::geom::{Rect, Vec2};
use takeo_core::model::*;
use takeo_core::scene::{Draw, Frame, Panel, Video};
use takeo_core::time::Us;
use takeo_core::timeline::TimelineMap;

/// Places in pixels of the drawn frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Places {
    pub canvas: Rect,
    /// Where the whole recording lands, zoom included. `None` over a card.
    pub screen: Option<Rect>,
    pub camera: Option<Rect>,
    /// Of the highlights that are not over the whole picture: the drawing finds the place and the size of each one.
    pub panels: Vec<Panel>,
}

/// A picture of a file on the frame.
#[derive(Clone, Copy)]
struct Shown<'a> {
    video: &'a Video,
    rect: Rect,
    /// The same with the outline of the camera, which is a shape just under it.
    outer: Rect,
}

fn videos<'a>(layers: &'a [Draw], offset: Vec2, scale: f32, c: Vec2, out: &mut Vec<Shown<'a>>) {
    let place = |r: Rect| r.transformed(c, scale, offset);
    let mut under = None;
    for d in layers {
        match d {
            Draw::Video(video) if video.blur <= 0.0 => {
                let around = |r: &Rect| r.w >= video.rect.w && r.center().dist(video.rect.center()) < 0.5;
                out.push(Shown {
                    video,
                    rect: place(video.rect),
                    outer: place(under.filter(around).unwrap_or(video.rect)),
                });
            }
            Draw::Group(g) => videos(
                &g.layers,
                Vec2::new(offset.x + g.offset.x * scale, offset.y + g.offset.y * scale),
                scale * g.scale,
                c,
                out,
            ),
            _ => {}
        }
        under = match d {
            Draw::Shape(s) => Some(s.rect),
            _ => None,
        };
    }
}

impl Places {
    pub fn of(frame: &Frame, take: Option<&Take>) -> Self {
        let canvas = Rect::new(0.0, 0.0, frame.width as f32, frame.height as f32);
        let mut found = vec![];
        videos(&frame.layers, Vec2::ZERO, 1.0, canvas.center(), &mut found);
        let last = |path: &str| found.iter().rev().find(|f| f.video.source.path == path).copied();
        let screen = take
            .and_then(|t| last(&t.screen.path))
            .filter(|f| f.video.uv.w > 1e-4 && f.video.uv.h > 1e-4)
            .map(|Shown { video, rect: r, .. }| {
                let uv = video.uv;
                let (w, h) = (r.w / uv.w, r.h / uv.h);
                Rect::new(r.x - uv.x * w, r.y - uv.y * h, w, h)
            });
        let camera = take
            .and_then(|t| t.camera.as_ref())
            .and_then(|c| last(&c.path))
            .map(|f| f.outer);
        Self {
            canvas,
            screen,
            camera,
            panels: frame.panels.clone(),
        }
    }
    /// What can be grabbed of an element that is on this picture.
    pub fn shape(&self, o: &Overlay) -> Shape {
        let OverlayKind::Highlight(h) = &o.kind else {
            return shape(&o.kind);
        };
        let Some(Panel { rect: r, size, .. }) = self.panels.iter().find(|p| p.id == o.id) else {
            return Shape::Fixed;
        };
        let (w, tall) = (self.canvas.w.max(1.0), self.canvas.h.max(1.0));
        // Under the hand it is already there, while the picture is still on its way.
        let mid = h.at.unwrap_or(Vec2::new(r.center().x / w, r.center().y / tall));
        Shape::Panel {
            rect: Rect::from_center(mid, r.w / w, r.h / tall),
            // One that found its place by itself may have been made smaller for it, and is taken as it is seen.
            size: if h.at.is_some() { h.size } else { *size },
        }
    }
    /// The rectangle in which the coordinates of an element of this space go from 0 to 1.
    pub fn space(&self, s: Space) -> Option<Rect> {
        match s {
            Space::Canvas => Some(self.canvas),
            Space::Screen => self.screen,
        }
    }
}

/// These have a place of their own, whatever the document says.
pub fn space_of(o: &Overlay) -> Space {
    match o.kind {
        OverlayKind::LowerThird { .. } | OverlayKind::ProgressBar { .. } | OverlayKind::Highlight(_) => {
            Space::Canvas
        }
        _ => o.space,
    }
}

/// What can be grabbed of an element, 0..1 of its space.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Box(Rect),
    /// Grows as a whole around its middle: its proportions are those of what is written in it.
    Panel {
        rect: Rect,
        size: f32,
    },
    /// Ends of an arrow, or the point and the label of a callout.
    Pair(Vec2, Vec2),
    Point(Vec2),
    /// Nothing to move.
    Fixed,
}
impl Shape {
    /// The box around it, when it is one, and what of it can be pulled.
    pub fn sides(&self) -> Option<(Rect, &'static [(i8, i8)])> {
        match self {
            Shape::Box(r) => Some((*r, &GRIPS)),
            Shape::Panel { rect, .. } => Some((*rect, &CORNERS)),
            _ => None,
        }
    }
}
fn shape(k: &OverlayKind) -> Shape {
    match k {
        OverlayKind::Text { rect, .. }
        | OverlayKind::Outline { rect, .. }
        | OverlayKind::Spotlight { rect, .. }
        | OverlayKind::Redact { rect, .. }
        | OverlayKind::Image { rect, .. }
        | OverlayKind::Motion { rect, .. } => Shape::Box(*rect),
        OverlayKind::Callout { at, label_at, .. } => Shape::Pair(*at, *label_at),
        OverlayKind::Arrow { from, to, .. } => Shape::Pair(*from, *to),
        OverlayKind::Step { at, .. } => Shape::Point(*at),
        OverlayKind::Ink { strokes } => {
            let mut pts = strokes.iter().flat_map(|s| &s.points).map(|p| p.at());
            let Some(first) = pts.next() else {
                return Shape::Fixed;
            };
            let (a, b) = pts.fold((first, first), |(a, b), p| {
                (
                    Vec2::new(a.x.min(p.x), a.y.min(p.y)),
                    Vec2::new(b.x.max(p.x), b.y.max(p.y)),
                )
            });
            Shape::Box(Rect::new(a.x, a.y, b.x - a.x, b.y - a.y))
        }
        OverlayKind::LowerThird { .. }
        | OverlayKind::ProgressBar { .. }
        | OverlayKind::Board { .. }
        | OverlayKind::Highlight(_) => Shape::Fixed,
    }
}
pub fn set_shape(k: &mut OverlayKind, s: &Shape) {
    match (k, s) {
        (
            OverlayKind::Text { rect, .. }
            | OverlayKind::Outline { rect, .. }
            | OverlayKind::Spotlight { rect, .. }
            | OverlayKind::Redact { rect, .. }
            | OverlayKind::Image { rect, .. }
            | OverlayKind::Motion { rect, .. },
            Shape::Box(r),
        ) => *rect = *r,
        (OverlayKind::Callout { at, label_at, .. }, Shape::Pair(a, b)) => (*at, *label_at) = (*a, *b),
        (OverlayKind::Arrow { from, to, .. }, Shape::Pair(a, b)) => (*from, *to) = (*a, *b),
        (OverlayKind::Step { at, .. }, Shape::Point(p)) => *at = *p,
        (OverlayKind::Highlight(h), Shape::Panel { rect, size }) => {
            (h.at, h.size) = (Some(rect.center()), *size)
        }
        (k @ OverlayKind::Ink { .. }, Shape::Box(to)) => {
            let Shape::Box(from) = shape(k) else { return };
            let OverlayKind::Ink { strokes } = k else { return };
            // A straight line has no height to stretch.
            let kx = if from.w > 1e-4 { to.w / from.w } else { 1.0 };
            let ky = if from.h > 1e-4 { to.h / from.h } else { 1.0 };
            for p in strokes.iter_mut().flat_map(|s| &mut s.points) {
                p.x = to.x + (p.x - from.x) * kx;
                p.y = to.y + (p.y - from.y) * ky;
            }
        }
        _ => {}
    }
}

/// Part of a shape under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grip {
    Body,
    /// Which edges move: -1 left/top, 1 right/bottom, 0 none.
    Edge(i8, i8),
    First,
    Second,
}
pub const GRIPS: [(i8, i8); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
];
pub const CORNERS: [(i8, i8); 4] = [(-1, -1), (1, -1), (1, 1), (-1, 1)];
/// Smallest side a box can be dragged to, 0..1.
const MIN: f32 = 0.02;
/// How small and how large a highlight can be made.
pub const SIZES: (f32, f32) = (0.5, 2.0);

/// `s` after moving `grip` by `d` (0..1 of the space). At least a corner of it stays on the picture.
pub fn moved(s: &Shape, grip: Grip, d: Vec2) -> Shape {
    let keep = |r: Rect| {
        Rect::new(
            r.x.clamp(-r.w + 0.03, 0.97),
            r.y.clamp(-r.h + 0.03, 0.97),
            r.w,
            r.h,
        )
    };
    let inside = |p: Vec2| Vec2::new(p.x.clamp(0.0, 1.0), p.y.clamp(0.0, 1.0));
    match (s, grip) {
        (Shape::Box(r), Grip::Edge(ex, ey)) => {
            let edge = |e: i8, at: f32, len: f32, d: f32| match e {
                -1 => {
                    let n = (at + d).min(at + len - MIN);
                    (n, at + len - n)
                }
                1 => (at, (len + d).max(MIN)),
                _ => (at, len),
            };
            let (x, w) = edge(ex, r.x, r.w, d.x);
            let (y, h) = edge(ey, r.y, r.h, d.y);
            Shape::Box(Rect::new(x, y, w, h))
        }
        (Shape::Box(r), _) => Shape::Box(keep(Rect::new(r.x + d.x, r.y + d.y, r.w, r.h))),
        (Shape::Panel { rect: r, size }, Grip::Edge(ex, ey)) => {
            // As far from the middle as the hand took the corner, along the diagonal.
            let corner = Vec2::new(ex as f32 * r.w / 2.0, ey as f32 * r.h / 2.0);
            let to = corner + d;
            let k =
                (to.x * corner.x + to.y * corner.y) / (corner.x * corner.x + corner.y * corner.y).max(1e-6);
            let new = (size * k).clamp(SIZES.0, SIZES.1);
            Shape::Panel {
                rect: Rect::from_center(r.center(), r.w * new / size, r.h * new / size),
                size: new,
            }
        }
        (Shape::Panel { rect: r, size }, _) => Shape::Panel {
            rect: Rect::from_center(inside(r.center() + d), r.w, r.h),
            size: *size,
        },
        (Shape::Pair(a, b), Grip::First) => Shape::Pair(inside(*a + d), *b),
        (Shape::Pair(a, b), Grip::Second) => Shape::Pair(*a, inside(*b + d)),
        (Shape::Pair(a, b), _) => Shape::Pair(inside(*a + d), inside(*b + d)),
        (Shape::Point(p), _) => Shape::Point(inside(*p + d)),
        (Shape::Fixed, _) => Shape::Fixed,
    }
}

/// Pulls a box towards the centre and the margins of its space. Returns the correction and the guides to draw.
pub fn snap(r: Rect, tol: Vec2) -> (Vec2, Option<f32>, Option<f32>) {
    let axis = |at: f32, len: f32, tol: f32| {
        [
            (0.5 - (at + len / 2.0), 0.5),
            (0.05 - at, 0.05),
            (0.95 - (at + len), 0.95),
        ]
        .into_iter()
        .filter(|(d, _)| d.abs() < tol)
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
    };
    let (x, y) = (axis(r.x, r.w, tol.x), axis(r.y, r.h, tol.y));
    (
        Vec2::new(x.map_or(0.0, |v| v.0), y.map_or(0.0, |v| v.0)),
        x.map(|v| v.1),
        y.map(|v| v.1),
    )
}

/// Where the camera goes when its centre is dropped at `at` (0..1 of the canvas): near a corner, that corner.
pub fn camera_drop(at: Vec2, size: Vec2, margin: Vec2) -> CameraLayout {
    let corner = |right: bool, bottom: bool| {
        Vec2::new(
            if right {
                1.0 - margin.x - size.x / 2.0
            } else {
                margin.x + size.x / 2.0
            },
            if bottom {
                1.0 - margin.y - size.y / 2.0
            } else {
                margin.y + size.y / 2.0
            },
        )
    };
    for (c, right, bottom) in [
        (Corner::TopLeft, false, false),
        (Corner::TopRight, true, false),
        (Corner::BottomLeft, false, true),
        (Corner::BottomRight, true, true),
    ] {
        let p = corner(right, bottom);
        if (p.x - at.x).abs() < 0.05 && (p.y - at.y).abs() < 0.07 {
            return CameraLayout::Corner { corner: c };
        }
    }
    CameraLayout::Free {
        at: Vec2::new(at.x.clamp(0.0, 1.0), at.y.clamp(0.0, 1.0)),
    }
}

/// The span on screen at `t`, the last one of the document when several are, as the scene does.
pub fn active<'a, T>(map: &TimelineMap, list: &'a [T], span: impl Fn(&T) -> &Span, t: Us) -> Option<&'a T> {
    list.iter()
        .rev()
        .find(|e| map.resolve(span(e)).iter().any(|r| r.contains(t)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Position of `p` inside `r`, 0..1.
    fn unit(r: Rect, p: Vec2) -> Vec2 {
        Vec2::new((p.x - r.x) / r.w, (p.y - r.y) / r.h)
    }
    use takeo_core::scene::{Group, VideoRef};

    fn video(path: &str, rect: Rect, uv: Rect) -> Draw {
        Draw::Video(Video {
            uv,
            ..Video::new(
                VideoRef {
                    path: path.into(),
                    t: 0,
                },
                rect,
            )
        })
    }
    fn take() -> Take {
        Take {
            screen: MediaRef::new("screen.mp4"),
            camera: Some(MediaRef::new("camera.mp4")),
            ..Default::default()
        }
    }

    #[test]
    fn a_zoomed_recording_maps_back_to_the_whole_of_it() {
        // Zoomed twice on the centre: half of it fills 100..900.
        let frame = Frame {
            width: 1000,
            height: 500,
            panels: vec![],
            layers: vec![
                Draw::Video(Video {
                    blur: 30.0,
                    ..Video::new(
                        VideoRef {
                            path: "screen.mp4".into(),
                            t: 0,
                        },
                        Rect::new(0.0, 0.0, 1000.0, 500.0),
                    )
                }),
                Draw::Group(Group {
                    layers: vec![video(
                        "screen.mp4",
                        Rect::new(100.0, 50.0, 800.0, 400.0),
                        Rect::new(0.25, 0.25, 0.5, 0.5),
                    )],
                    ..Default::default()
                }),
                video("camera.mp4", Rect::new(10.0, 10.0, 50.0, 50.0), Rect::UNIT),
            ],
        };
        let p = Places::of(&frame, Some(&take()));
        assert_eq!(p.screen, Some(Rect::new(-300.0, -150.0, 1600.0, 800.0)));
        assert_eq!(p.camera, Some(Rect::new(10.0, 10.0, 50.0, 50.0)));
        let c = unit(p.screen.unwrap(), Vec2::new(500.0, 250.0));
        assert!((c.x - 0.5).abs() < 1e-6 && (c.y - 0.5).abs() < 1e-6);
    }
    #[test]
    fn the_outline_is_part_of_the_camera_and_a_shadow_is_not_part_of_the_recording() {
        let shape = |r: Rect| {
            Draw::Shape(takeo_core::scene::Shape {
                rect: r,
                ..Default::default()
            })
        };
        let (window, camera) = (
            Rect::new(0.0, 0.0, 800.0, 400.0),
            Rect::new(60.0, 60.0, 80.0, 80.0),
        );
        let outer = camera.inset(-10.0);
        let both = vec![shape(outer), video("camera.mp4", camera, Rect::UNIT)];
        let faded = Draw::Group(Group {
            layers: both.clone(),
            opacity: 0.5,
            ..Default::default()
        });
        for over in [both, vec![faded]] {
            let mut layers = vec![shape(window.inset(-5.0)), video("screen.mp4", window, Rect::UNIT)];
            layers.extend(over);
            let p = Places::of(
                &Frame {
                    width: 1000,
                    height: 500,
                    layers,
                    panels: vec![],
                },
                Some(&take()),
            );
            assert_eq!((p.screen, p.camera), (Some(window), Some(outer)));
        }
    }
    #[test]
    fn over_a_card_there_is_no_recording() {
        let p = Places::of(
            &Frame {
                width: 10,
                height: 10,
                ..Default::default()
            },
            None,
        );
        assert_eq!(p.space(Space::Screen), None);
    }
    #[test]
    fn an_edge_never_crosses_the_opposite_one() {
        let s = Shape::Box(Rect::new(0.2, 0.2, 0.3, 0.3));
        let Shape::Box(r) = moved(&s, Grip::Edge(-1, 1), Vec2::new(0.9, -0.9)) else {
            panic!()
        };
        assert!(r.w >= MIN && r.h >= MIN, "{r:?}");
        assert!((r.right() - 0.5).abs() < 1e-6, "the other side stays: {r:?}");
        assert_eq!(r.y, 0.2);
    }
    #[test]
    fn a_drawing_moves_and_stretches_as_one() {
        use takeo_core::ink::{InkPoint, InkStroke};
        let pt = |x, y| InkPoint { t: 0, x, y };
        let mut k = OverlayKind::Ink {
            strokes: vec![
                InkStroke {
                    points: vec![pt(0.1, 0.1), pt(0.3, 0.1)],
                    ..Default::default()
                },
                InkStroke {
                    points: vec![pt(0.2, 0.5)],
                    ..Default::default()
                },
            ],
        };
        set_shape(&mut k, &Shape::Box(Rect::new(0.5, 0.0, 0.4, 0.4)));
        let Shape::Box(r) = shape(&k) else { panic!() };
        assert!(
            (r.x - 0.5).abs() < 1e-5 && (r.w - 0.4).abs() < 1e-5 && (r.h - 0.4).abs() < 1e-5,
            "{r:?}"
        );
        let OverlayKind::Ink { strokes } = k else { panic!() };
        assert!((strokes[1].points[0].x - 0.7).abs() < 1e-5);
    }
    #[test]
    fn the_camera_falls_into_the_corner_it_is_near() {
        let size = Vec2::new(0.135, 0.24);
        let m = Vec2::new(0.02, 0.035);
        assert_eq!(
            camera_drop(Vec2::new(0.9, 0.83), size, m),
            CameraLayout::Corner {
                corner: Corner::BottomRight
            }
        );
        assert!(matches!(
            camera_drop(Vec2::new(0.5, 0.5), size, m),
            CameraLayout::Free { .. }
        ));
    }
}
