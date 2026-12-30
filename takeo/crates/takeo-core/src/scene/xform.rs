//! Moving, scaling and fading things already described.

use super::draw::*;
use crate::geom::{Color, Rect, Vec2};

/// The canvas being drawn. Every length comes from `s`, its shorter side, so the preview and the export are the
/// same picture at different sizes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Canvas {
    pub w: f32,
    pub h: f32,
    pub s: f32,
}
impl Canvas {
    pub fn new(width: u32, height: u32) -> Self {
        let (w, h) = (width.max(1) as f32, height.max(1) as f32);
        Self { w, h, s: w.min(h) }
    }
    pub fn rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.w, self.h)
    }
    pub fn center(&self) -> Vec2 {
        Vec2::new(self.w / 2.0, self.h / 2.0)
    }
    /// 9:16, 4:5: made for a phone.
    pub fn tall(&self) -> bool {
        self.h > self.w * 1.05
    }
}

pub fn grow(r: Rect, d: f32) -> Rect {
    Rect::new(
        r.x - d,
        r.y - d,
        (r.w + 2.0 * d).max(0.0),
        (r.h + 2.0 * d).max(0.0),
    )
}
pub fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (w, h) = (a.right().min(b.right()) - x, a.bottom().min(b.bottom()) - y);
    (w > 0.0 && h > 0.0).then_some(Rect::new(x, y, w, h))
}
pub fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}
pub fn mix(a: Rect, b: Rect, k: f32) -> Rect {
    let f = |a: f32, b: f32| a + (b - a) * k;
    Rect::new(f(a.x, b.x), f(a.y, b.y), f(a.w, b.w), f(a.h, b.h))
}
pub fn covers(outer: Rect, inner: Rect, slack: f32) -> bool {
    outer.x <= inner.x + slack
        && outer.y <= inner.y + slack
        && outer.right() >= inner.right() - slack
        && outer.bottom() >= inner.bottom() - slack
}

pub fn fill(rect: Rect, radius: f32, color: Color) -> Shape {
    Shape {
        rect,
        radius,
        fill: Paint::Solid(color),
        ..Shape::default()
    }
}
pub fn disc(center: Vec2, radius: f32, color: Color) -> Shape {
    Shape {
        rect: Rect::from_center(center, radius * 2.0, radius * 2.0),
        ellipse: true,
        fill: Paint::Solid(color),
        ..Shape::default()
    }
}
pub fn ring(center: Vec2, radius: f32, width: f32, color: Color) -> Shape {
    Shape {
        rect: Rect::from_center(center, radius * 2.0, radius * 2.0),
        ellipse: true,
        fill: Paint::Solid(Color::CLEAR),
        stroke: Some((width, color)),
        ..Shape::default()
    }
}
/// Drop shadow of something floating at `height` (0..1) over the page, for a unit of `s` pixels.
pub fn drop_shadow(s: f32, alpha: f32) -> Shadow {
    Shadow {
        offset: Vec2::new(0.0, s * 0.35),
        blur: s * 0.5,
        spread: 0.0,
        color: Color::BLACK.alpha(alpha),
    }
}

pub fn fade(d: &mut Draw, k: f32) {
    match d {
        Draw::Shape(x) => x.opacity *= k,
        Draw::Mesh(x) => x.opacity *= k,
        Draw::Video(x) => x.opacity *= k,
        Draw::Image(x) => x.opacity *= k,
        Draw::Text(x) => x.opacity *= k,
        Draw::Line(x) => x.opacity *= k,
        Draw::Cursor(x) => x.opacity *= k,
        Draw::Backdrop(x) => x.opacity *= k,
        Draw::Spotlight(x) => x.dim *= k,
        Draw::Group(x) => x.opacity *= k,
    }
}

/// Scales around `pivot`, then moves. Text is resized rather than stretched, so its breaks stay the same.
pub fn transform(d: &mut Draw, pivot: Vec2, k: f32, by: Vec2) {
    let rect = |r: &mut Rect| *r = r.transformed(pivot, k, by);
    let point = |p: Vec2| pivot + (p - pivot) * k + by;
    let shadow = |s: &mut Option<Shadow>| {
        if let Some(s) = s {
            s.offset = s.offset * k;
            s.blur *= k;
            s.spread *= k;
        }
    };
    let stroke = |s: &mut Option<(f32, Color)>| {
        if let Some(s) = s {
            s.0 *= k;
        }
    };
    match d {
        Draw::Shape(x) => {
            rect(&mut x.rect);
            x.radius *= k;
            stroke(&mut x.stroke);
            shadow(&mut x.shadow);
        }
        Draw::Mesh(_) => {}
        Draw::Video(x) => {
            rect(&mut x.rect);
            x.radius *= k;
            x.corners = x.corners.map(|c| c.map(|r| r * k));
            x.blur *= k;
            stroke(&mut x.stroke);
            shadow(&mut x.shadow);
        }
        Draw::Image(x) => {
            rect(&mut x.rect);
            x.radius *= k;
            x.blur *= k;
        }
        Draw::Text(x) => {
            rect(&mut x.rect);
            x.size *= k;
            if let Some(b) = &mut x.background {
                b.pad = b.pad * k;
                b.radius *= k;
            }
            stroke(&mut x.outline);
            shadow(&mut x.shadow);
            for s in &mut x.spans {
                s.offset = s.offset * k;
                if let Some(p) = &mut s.pill {
                    p.1 *= k;
                    p.2 *= k;
                }
            }
        }
        Draw::Line(x) => {
            x.points.iter_mut().for_each(|p| *p = point(*p));
            x.width *= k;
            shadow(&mut x.shadow);
        }
        Draw::Cursor(x) => {
            x.at = point(x.at);
            x.size *= k;
            x.velocity = x.velocity * k;
        }
        Draw::Backdrop(x) => {
            rect(&mut x.rect);
            x.radius *= k;
            x.mode = match x.mode {
                BackdropMode::Blur(s) => BackdropMode::Blur(s * k),
                BackdropMode::Pixelate(s) => BackdropMode::Pixelate(s * k),
            };
        }
        Draw::Spotlight(x) => {
            rect(&mut x.rect);
            x.radius *= k;
            x.feather *= k;
        }
        Draw::Group(x) => {
            for l in &mut x.layers {
                transform(l, pivot, k, by);
            }
            if let Some((r, radius)) = &mut x.clip {
                rect(r);
                *radius *= k;
            }
            x.offset = x.offset * k;
            x.blur.pan = x.blur.pan * k;
            x.blur.center = point(x.blur.center);
        }
    }
}
pub fn transform_all(v: &mut [Draw], pivot: Vec2, k: f32, by: Vec2) {
    if k != 1.0 || by != Vec2::ZERO {
        v.iter_mut().for_each(|d| transform(d, pivot, k, by));
    }
}
pub fn fade_all(v: &mut [Draw], k: f32) {
    if k < 1.0 {
        v.iter_mut().for_each(|d| fade(d, k.max(0.0)));
    }
}
