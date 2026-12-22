//! The logo drawn as shapes, sharp at any size (same geometry as `assets/brand/generate.py`).

use crate::theme::Tokens;
use egui::{pos2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// The mark inside a square of side `size`.
pub fn mark(p: &Painter, at: Pos2, size: f32, ink: Color32) {
    let k = size / 1000.0;
    let pt = |x: f32, y: f32| pos2(at.x + x * k, at.y + y * k);
    let r = |v: f32| (v * k).round().clamp(0.0, 255.0) as u8;
    let bar = Rect::from_min_max(pt(60.0, 120.0), pt(552.0, 362.0));
    let stem = Rect::from_min_max(pt(346.0, 120.0), pt(552.0, 880.0));
    p.rect_filled(
        bar,
        CornerRadius {
            nw: r(64.0),
            ne: r(22.0),
            sw: r(64.0),
            se: 0,
        },
        ink,
    );
    p.rect_filled(
        stem,
        CornerRadius {
            nw: 0,
            ne: r(22.0),
            sw: r(64.0),
            se: r(64.0),
        },
        ink,
    );
    // Rounded triangle: a smaller one with a thick outline of the same colour.
    let points = vec![pt(636.0, 163.0), pt(870.0, 287.0), pt(636.0, 411.0)];
    p.add(Shape::convex_polygon(
        points.clone(),
        Tokens::ACCENT,
        Stroke::NONE,
    ));
    p.add(Shape::closed_line(
        points.clone(),
        Stroke::new(76.0 * k, Tokens::ACCENT),
    ));
    for c in points {
        p.circle_filled(c, 38.0 * k, Tokens::ACCENT);
    }
}

/// The mark as a widget.
pub fn show(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    mark(ui.painter(), r.min, size, Tokens::TEXT);
    resp
}
