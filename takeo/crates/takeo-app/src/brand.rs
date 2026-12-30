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
    // The inner corner is round too: the piece between it and an arc, as a fan from the corner.
    let mut fillet = egui::Mesh::default();
    let mut edge = vec![];
    fillet.colored_vertex(pt(346.0, 362.0), ink);
    for i in 0..=8u8 {
        let a = std::f32::consts::FRAC_PI_2 * f32::from(i) / 8.0;
        let at = pt(316.0 + 30.0 * a.sin(), 392.0 - 30.0 * a.cos());
        fillet.colored_vertex(at, ink);
        edge.push(at);
        if i > 0 {
            fillet.add_triangle(0, u32::from(i), u32::from(i) + 1);
        }
    }
    p.add(Shape::mesh(fillet));
    // A mesh has hard edges: the line softens this one like the others.
    p.add(Shape::line(edge, Stroke::new(1.0 / p.pixels_per_point(), ink)));
    let arm = [(598.0, 100.0, 38.0), (950.0, 287.0, 44.0), (598.0, 474.0, 38.0)];
    let arm = arm.map(|(x, y, r)| (pt(x, y), r * k));
    p.add(Shape::convex_polygon(rounded(&arm), Tokens::ACCENT, Stroke::NONE));
}
/// A convex polygon with the corners replaced by arcs of the given radii.
fn rounded(corners: &[(Pos2, f32)]) -> Vec<Pos2> {
    let n = corners.len();
    let mut out = vec![];
    for (i, &(p, r)) in corners.iter().enumerate() {
        let a = (corners[(i + n - 1) % n].0 - p).normalized();
        let b = (corners[(i + 1) % n].0 - p).normalized();
        let half = a.dot(b).clamp(-1.0, 1.0).acos() / 2.0;
        let middle = p + (a + b).normalized() * (r / half.sin().max(0.01));
        let (from, to) = (
            p + a * (r / half.tan()) - middle,
            p + b * (r / half.tan()) - middle,
        );
        for s in 0..=8u8 {
            let v = from + (to - from) * (f32::from(s) / 8.0);
            out.push(middle + v.normalized() * r);
        }
    }
    out
}

/// The mark as a widget.
pub fn show(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    mark(ui.painter(), r.min, size, Tokens::TEXT);
    resp
}
