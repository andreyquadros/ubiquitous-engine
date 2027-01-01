//! The camera's picture on the page: which part of it is seen, its outline and its shadow.

use super::draw::*;
use super::ease;
use super::face::FacePath;
use super::screen::file_time;
use super::stage::Cam;
use super::xform::Canvas;
use crate::geom::{Rect, Vec2};
use crate::model::{CameraStyle, MediaRef, Take};
use crate::time::Us;

/// Everything the camera adds to the page at `src` (take time), back to front.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    style: &CameraStyle,
    take: &Take,
    media: &MediaRef,
    faces: Option<&FacePath>,
    src: Us,
    cam: &Cam,
    cv: &Canvas,
    out: &mut Vec<Draw>,
) {
    let short = cam.rect.w.min(cam.rect.h);
    let radius = cam.round * short;
    let face = faces.filter(|_| style.center_face).and_then(|f| f.at(src));
    let mut picture = Video {
        uv: framing(
            take.camera_aspect(),
            cam.rect.w / cam.rect.h.max(1e-3),
            face,
            style.zoom,
        ),
        radius,
        mirror: style.mirror,
        shadow: shadow(style, style.shadow * cam.bubble, short),
        opacity: cam.opacity,
        ..Video::new(
            VideoRef {
                path: media.path.clone(),
                t: file_time(src, media.offset),
            },
            cam.rect,
        )
    };
    let width = (style.border * cv.s * cam.outline).min(short * 0.45);
    let color = style.border_color;
    let tint = color.a < 1.0 && style.border_color_to.is_none();
    if width < 0.05 || tint {
        // A translucent one lets the picture through, so it goes over it.
        picture.stroke = (tint && width > 0.0).then_some((width, color));
        out.push(Draw::Video(picture));
        return;
    }
    // Under the picture and not over it: a line over its edge lets the picture through along the whole contour.
    let outline = Shape {
        rect: cam.rect,
        radius,
        fill: match style.border_color_to {
            Some(to) => Paint::Linear {
                from: color,
                to,
                angle: 45.0,
            },
            None => Paint::Solid(color),
        },
        shadow: picture.shadow.take(),
        ..Shape::default()
    };
    // What is inside the outline stays where it was without it.
    let (x, y) = (width / cam.rect.w, width / cam.rect.h);
    picture.uv = picture.uv.sub(Rect::new(x, y, 1.0 - 2.0 * x, 1.0 - 2.0 * y));
    picture.rect = cam.rect.inset(width);
    picture.radius = (radius - width).max(0.0);
    if cam.opacity >= 1.0 {
        out.extend([Draw::Shape(outline), Draw::Video(picture)]);
        return;
    }
    // Faded one by one, the outline would show through the picture.
    picture.opacity = 1.0;
    out.push(Draw::Group(Group {
        layers: vec![Draw::Shape(outline), Draw::Video(picture)],
        opacity: cam.opacity,
        ..Group::default()
    }));
}

/// A dark colour is a shadow, soft and a little below; a light one shines all around, because light does not fall.
pub fn shadow(style: &CameraStyle, strength: f32, short: f32) -> Option<Shadow> {
    let c = style.shadow_color;
    let glow = ease::ramp(0.2, 0.55, c.r.max(c.g).max(c.b));
    let side = |dark: f32, light: f32| ease::lerp(dark, light, glow);
    (strength > 0.0).then(|| Shadow {
        offset: Vec2::new(0.0, short * side(0.05, 0.0)),
        blur: short * side(0.08, 0.07),
        spread: short * side(0.0, 0.02),
        color: c.alpha(side(0.6, 0.9) * strength),
    })
}

/// Part of the camera's picture (0..1) that fills a place `shape` wide by 1 tall. `aspect` is the picture's own.
///
/// With a `face`, it is the part that has it in the middle, a little above half the height. A picture of the shape
/// of its place has no room to move, so it comes closer, by the least that does it; and it comes closer to a face
/// that would look small, but never so close that the face is cut. `zoom` is the least the person wants.
pub fn framing(aspect: f32, shape: f32, face: Option<Rect>, zoom: f32) -> Rect {
    /// A webcam has no pixels to spare: past this the face stays as centred as the picture allows.
    const CLOSEST: f32 = 1.6;
    /// Share of the height that a face should have, from the eyebrows to the chin.
    const FACE: f32 = 0.28;
    /// The most of its place that a face may take: any closer, only to centre it, would cut its edges.
    const LARGE: f32 = 0.7;
    /// Where its middle may be in the height, and where it is when there is room: the eyes near the upper third.
    const HIGH: f32 = 0.38;
    const LOW: f32 = 0.5;
    const BEST: f32 = 0.43;
    let r = shape / aspect.max(1e-3);
    let (w, h) = (r.min(1.0), (1.0 / r).min(1.0));
    let (mut c, mut z) = (Vec2::new(0.5, 0.5), zoom.max(1.0));
    if let Some(f) = face {
        c = f.center();
        let need = (w / (2.0 * c.x.min(1.0 - c.x)).max(1e-3))
            .max(h * HIGH / c.y.max(1e-3))
            .max(h * (1.0 - LOW) / (1.0 - c.y).max(1e-3))
            .max(h * FACE / f.h.max(1e-3));
        let fits = LARGE * (w / f.w.max(1e-3)).min(h / f.h.max(1e-3));
        z = z.max(need.min(CLOSEST).min(fits));
        c.y += (0.5 - BEST) * h / z;
    }
    let (w, h) = (w / z, h / z);
    Rect::new(
        (c.x - w / 2.0).clamp(0.0, 1.0 - w),
        (c.y - h / 2.0).clamp(0.0, 1.0 - h),
        w,
        h,
    )
}
