//! From the recording to the canvas at one instant: arrangement, smart crop and zoom put together.

use super::stage::{Cam, Stage};
use super::xform::{grow, intersect, mix, Canvas};
use super::zoom::Pose;
use super::{draw::MotionBlur, ease};
use crate::geom::{Rect, Vec2};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Where the whole recording would land, cropped parts included: maps any recorded point.
    pub full: Rect,
    /// Where it is actually seen.
    pub visible: Rect,
    /// `visible` plus the title bar.
    pub window: Rect,
    pub bar: f32,
    pub radius: f32,
    pub shadow: f32,
    pub overflow: f32,
    pub zoom: f32,
    pub tilt: Vec2,
    /// Pixels of the shorter side of the recording as if it filled the canvas, zoom included: the measure of
    /// what is drawn on it.
    pub unit: f32,
    pub cam: Option<Cam>,
    pub seam: Option<f32>,
}

/// Half size of what is seen of the content without zoom, in 0..1 of it: less than 0.5 where it is cropped.
pub fn half(region: Rect, aspect: f32) -> Vec2 {
    let r = region.w / region.h.max(1e-3) / aspect.max(1e-3);
    // Rounding must not turn a perfect fit into a crop.
    if (r - 1.0).abs() < 2e-3 {
        return Vec2::new(0.5, 0.5);
    }
    Vec2::new(0.5 * r.min(1.0), 0.5 * (1.0 / r).min(1.0))
}

impl View {
    /// `crop` is the part of the recording that is shown, `pan` the centre of the smart crop.
    pub fn new(
        cv: &Canvas,
        stage: &Stage,
        aspect: f32,
        crop: Rect,
        pan: Vec2,
        pose: &Pose,
        shrink: bool,
    ) -> Self {
        let pane = &stage.screen;
        let r = pane.rect;
        let half = half(r, aspect);
        let keep = |v: f32, h: f32| v.clamp(h, 1.0 - h);
        let base = Vec2::new(keep(pan.x, half.x), keep(pan.y, half.y));
        let c = pose.center(base, half);
        let s = pose.scale;
        let size = Vec2::new(r.w / (2.0 * half.x) * s, r.h / (2.0 * half.y) * s);
        let mid = r.center();
        let content = Rect::new(mid.x - c.x * size.x, mid.y - c.y * size.y, size.x, size.y);
        let room = mix(r, grow(cv.rect(), cv.s * 0.5), pane.overflow);
        let visible = intersect(content, room).unwrap_or(r);
        let grown = ease::lerp(1.0, s, pane.overflow);
        let bar = pane.bar * grown;
        let full = Rect::new(
            content.x - crop.x / crop.w * content.w,
            content.y - crop.y / crop.h * content.h,
            content.w / crop.w,
            content.h / crop.h,
        );
        // Out of the way as soon as the picture comes closer.
        let closer = ease::ramp(1.0, 1.35, s);
        let cam = stage.cam.map(|c| {
            let k = if shrink {
                1.0 - 0.3 * closer * c.bubble
            } else {
                1.0
            };
            Cam {
                rect: c.rect.transformed(c.rect.at(c.pivot), k, Vec2::ZERO),
                ..c
            }
        });
        Self {
            full,
            visible,
            window: Rect::new(visible.x, visible.y - bar, visible.w, visible.h + bar),
            bar,
            radius: pane.radius * grown,
            shadow: pane.shadow,
            overflow: pane.overflow,
            zoom: s,
            tilt: pose.tilt * pane.overflow,
            unit: (size.x.min(size.y) / s).min(cv.s) * s,
            cam,
            seam: stage.seam,
        }
    }
    pub fn at(&self, q: Vec2) -> Vec2 {
        self.full.at(q)
    }
    /// Part of the recorded frame seen in `visible`.
    pub fn uv(&self) -> Rect {
        let (f, v) = (self.full, self.visible);
        let x0 = ((v.x - f.x) / f.w).clamp(0.0, 1.0);
        let y0 = ((v.y - f.y) / f.h).clamp(0.0, 1.0);
        let x1 = ((v.right() - f.x) / f.w).clamp(x0, 1.0);
        let y1 = ((v.bottom() - f.y) / f.h).clamp(y0, 1.0);
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
    /// How the picture moved since `before`, one exposure ago.
    pub fn motion_from(&self, before: &View, cv: &Canvas) -> MotionBlur {
        let c = cv.center();
        let n = Vec2::new(
            (c.x - self.full.x) / self.full.w,
            (c.y - self.full.y) / self.full.h,
        );
        MotionBlur {
            pan: c - before.full.at(n),
            zoom: 1.0 - before.full.w / self.full.w,
            center: c,
        }
    }
}

/// Largest displacement on the canvas, in pixels.
pub fn blur_length(b: &MotionBlur, cv: &Canvas) -> f32 {
    b.pan.len() + b.zoom.abs() * Vec2::new(cv.w, cv.h).len() / 2.0
}
