//! The camera in miniature, drawn from its style: what a click would give is seen before it.

use crate::editor::kit::{self, col};
use crate::editor::text::K;
use egui::epaint::{tessellator::path::rounded_rectangle, PathShape, PathStroke, RoundedRect};
use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use std::f32::consts::{FRAC_1_SQRT_2, TAU};
use takeo_core::geom::Color;
use takeo_core::model::{CameraShape, CameraStyle};
use takeo_core::scene::camera_shadow;

pub const CORAL: Color = Color::hex(0xFF5A36);
pub const VIOLET: Color = Color::hex(0x7C4DFF);

/// Shapes, corners, outlines and shadows that go well together, ready to use.
pub fn ready() -> [(K, CameraStyle); 8] {
    let clean = CameraStyle::default();
    let line = |border: f32, border_color: Color| CameraStyle {
        border,
        border_color,
        ..clean.clone()
    };
    let square = CameraShape::Rounded;
    [
        (K::LookClean, clean.clone()),
        (K::LookWhite, line(0.009, Color::WHITE)),
        (K::LookCoral, line(0.009, CORAL)),
        (
            K::LookGradient,
            CameraStyle {
                border_color_to: Some(VIOLET),
                ..line(0.012, Color::hex(0xFF7A3D))
            },
        ),
        (
            K::LookNeon,
            CameraStyle {
                shape: square,
                border_color_to: Some(Color::hex(0xE879F9)),
                shadow: 0.9,
                shadow_color: VIOLET,
                ..line(0.006, Color::hex(0x22D3EE))
            },
        ),
        (
            K::LookCard,
            CameraStyle {
                shape: CameraShape::Wide,
                shadow: 0.6,
                ..line(0.009, Color::WHITE)
            },
        ),
        (
            K::LookFrame,
            CameraStyle {
                shape: square,
                corners: Some(0.0),
                ..line(0.009, Color::hex(0xFFB020))
            },
        ),
        (
            K::LookSubtle,
            CameraStyle {
                shape: square,
                shadow: 0.2,
                ..clean.clone()
            },
        ),
    ]
}
/// Gives a camera the shape of another and what goes around it. Where it is and how large are its own.
pub fn dress(c: &mut CameraStyle, like: &CameraStyle) {
    c.shape = like.shape;
    c.corners = like.corners;
    (c.border, c.border_color, c.border_color_to) = (like.border, like.border_color, like.border_color_to);
    (c.shadow, c.shadow_color) = (like.shadow, like.shadow_color);
}
/// Whether two cameras look the same: the colour of an outline that is not there does not count.
pub fn alike(a: &CameraStyle, b: &CameraStyle) -> bool {
    let line = |c: &CameraStyle| (c.border > 0.0).then_some((c.border, c.border_color, c.border_color_to));
    let shade = |c: &CameraStyle| (c.shadow > 0.0).then_some((c.shadow, c.shadow_color));
    (a.shape, a.roundness()) == (b.shape, b.roundness()) && line(a) == line(b) && shade(a) == shade(b)
}

/// What two convex outlines have in common; both go around clockwise.
fn common(mut a: Vec<Pos2>, b: &[Pos2]) -> Vec<Pos2> {
    for (i, p) in b.iter().enumerate() {
        let along = b[(i + 1) % b.len()] - *p;
        // Positive on the inner side of this edge.
        let side = |q: Pos2| along.x * (q.y - p.y) - along.y * (q.x - p.x);
        let mut kept = vec![];
        for (j, q) in a.iter().enumerate() {
            let next = a[(j + 1) % a.len()];
            let (k, n) = (side(*q), side(next));
            if k >= 0.0 {
                kept.push(*q);
            }
            if k * n < 0.0 {
                kept.push(q.lerp(next, k / (k - n)));
            }
        }
        a = kept;
    }
    a
}

/// A person in the camera of this style, over a page on which light and dark lines stand out.
pub fn draw(p: &Painter, tile: Rect, style: &CameraStyle) {
    let rgb = |v: u32| col(Color::hex(v));
    kit::gradient(p, tile, rgb(0x8791DB), rgb(0x5560B4), 90.0);
    let room = tile.width().min(tile.height());
    let size = match style.shape {
        CameraShape::Wide => vec2(0.8, 0.45) * room,
        CameraShape::Circle | CameraShape::Rounded => Vec2::splat(0.64 * room),
    };
    let r = Rect::from_center_size(tile.center(), size);
    let (c, h) = (r.center(), r.height());
    let radius = 0.5 * h * style.roundness();
    if let Some(s) = camera_shadow(style, style.shadow, h) {
        let shadow = egui::Shadow {
            offset: [0, s.offset.y.round() as i8],
            // The whole width of the soft edge, instead of its deviation.
            blur: (3.0 * s.blur).round() as u8,
            spread: s.spread.round() as u8,
            color: col(s.color),
        };
        p.add(shadow.as_shape(r, radius));
    }
    let mut edge = vec![];
    rounded_rectangle(&mut edge, RoundedRect::new(r, radius));
    let fill = |points, color| p.add(Shape::convex_polygon(points, color, Stroke::NONE));
    fill(edge.clone(), rgb(0xD5DEEA));
    let shoulders = (0..32)
        .map(|i| c + vec2(0.0, 0.52 * h) + vec2(0.37, 0.33) * h * Vec2::angled(i as f32 / 32.0 * TAU))
        .collect();
    fill(common(shoulders, &edge), rgb(0x2F6F73));
    p.circle_filled(pos2(c.x, c.y - 0.1 * h), 0.21 * h, rgb(0x4A2F22));
    p.circle_filled(pos2(c.x, c.y - 0.04 * h), 0.155 * h, rgb(0xE8B48E));
    if style.border <= 0.0 {
        return;
    }
    // Thicker than in the video, or it would be lost in so small a picture.
    let width = (6.5 * style.border * h).max(1.2);
    let (from, to) = (
        style.border_color,
        style.border_color_to.unwrap_or(style.border_color),
    );
    // As in the video, each colour is reached where the outline ends on the diagonal.
    let reach = (size.x - 2.0 * radius + size.y - 2.0 * radius) * FRAC_1_SQRT_2 + 2.0 * radius;
    let paint = move |_: Rect, q: Pos2| -> Color32 {
        let k = (q - c).dot(Vec2::splat(FRAC_1_SQRT_2)) / reach + 0.5;
        col(from.lerp(to, k.clamp(0.0, 1.0)))
    };
    p.add(PathShape {
        points: edge,
        closed: true,
        fill: Color32::TRANSPARENT,
        stroke: PathStroke::new_uv(width, paint).inside(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ready_look_is_recognized_whatever_the_place_of_the_camera() {
        let all = ready();
        for (i, (_, look)) in all.iter().enumerate() {
            let mut c = CameraStyle {
                size: 0.4,
                mirror: false,
                zoom: 1.5,
                border_color_to: Some(VIOLET),
                corners: Some(0.9),
                ..Default::default()
            };
            dress(&mut c, look);
            assert_eq!((c.size, c.mirror, c.zoom), (0.4, false, 1.5));
            let same: Vec<usize> = (0..all.len()).filter(|j| alike(&c, &all[*j].1)).collect();
            assert_eq!(same, [i], "each looks like itself and like no other");
        }
        // The colour of what is not there does not count.
        let hidden = CameraStyle {
            border_color: CORAL,
            ..Default::default()
        };
        assert!(alike(&hidden, &all[0].1));
    }

    #[test]
    fn the_shoulders_stay_inside_the_shape() {
        let mut edge = vec![];
        let r = Rect::from_center_size(pos2(50.0, 50.0), Vec2::splat(40.0));
        rounded_rectangle(&mut edge, RoundedRect::new(r, 20.0));
        let wide = vec![
            pos2(0.0, 60.0),
            pos2(100.0, 60.0),
            pos2(100.0, 100.0),
            pos2(0.0, 100.0),
        ];
        let cut = common(wide, &edge);
        assert!(cut.len() > 6);
        assert!(
            cut.iter().all(|q| q.distance(r.center()) < 20.01 && q.y > 59.99),
            "{cut:?}"
        );
    }
}
