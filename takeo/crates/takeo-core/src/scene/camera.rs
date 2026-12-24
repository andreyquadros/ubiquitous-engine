//! The camera's picture on the page: which part of it is seen, its outline and its shadow.

use super::draw::*;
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
    let face = faces.filter(|_| style.center_face).and_then(|f| f.at(src));
    out.push(Draw::Video(Video {
        uv: framing(
            take.camera_aspect(),
            cam.rect.w / cam.rect.h.max(1e-3),
            face,
            style.zoom,
        ),
        radius: cam.round * short,
        mirror: style.mirror,
        shadow: (style.shadow * cam.bubble > 0.0).then(|| Shadow {
            offset: Vec2::new(0.0, short * 0.05),
            blur: short * 0.08,
            spread: 0.0,
            color: style.shadow_color.alpha(0.6 * style.shadow * cam.bubble),
        }),
        stroke: (style.border > 0.0 && cam.round > 0.0).then_some((style.border * cv.s, style.border_color)),
        opacity: cam.opacity,
        ..Video::new(
            VideoRef {
                path: media.path.clone(),
                t: file_time(src, media.offset),
            },
            cam.rect,
        )
    }));
}

/// Part of the camera's picture (0..1) that fills a place `shape` wide by 1 tall. `aspect` is the picture's own.
pub fn framing(aspect: f32, shape: f32, _face: Option<Rect>, zoom: f32) -> Rect {
    let r = shape / aspect.max(1e-3);
    let z = zoom.max(1.0);
    Rect::UNIT.sub(Rect::from_center(
        Vec2::new(0.5, 0.5),
        r.min(1.0) / z,
        (1.0 / r).min(1.0) / z,
    ))
}
