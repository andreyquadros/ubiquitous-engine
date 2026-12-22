//! `MotionScene`: layers with keyframes, drawn inside a rectangle.

use super::draw::*;
use super::text::{fit, typed, Type};
use super::xform::{disc, fill};
use crate::geom::{Color, Rect, Vec2};
use crate::model::{Align, BrandKit};
use crate::motion::{sample, MotionScene, MotionShape};

/// `k` runs 0..1 over the element's time on screen.
pub fn draw(scene: &MotionScene, area: Rect, k: f32, brand: &BrandKit, comma: bool, out: &mut Vec<Draw>) {
    let short = area.w.min(area.h);
    for l in &scene.layers {
        let opacity = sample(&l.opacity, k, 1.0).clamp(0.0, 1.0);
        let scale = sample(&l.scale, k, 1.0).max(0.0);
        if opacity <= 0.001 || scale <= 0.001 {
            continue;
        }
        let at = area.at(sample(&l.position, k, Vec2::new(0.5, 0.5)));
        let rotation = sample(&l.rotation, k, 0.0);
        let written = sample(&l.draw, k, 1.0).clamp(0.0, 1.0);
        let color = l.color.unwrap_or(brand.primary);
        let shape = |size: Vec2, stroke: f32| {
            let rect = Rect::from_center(at, size.x * area.w * scale, size.y * area.h * scale);
            Shape {
                rotation,
                opacity,
                stroke: (stroke > 0.0).then_some((stroke * short * scale, color)),
                ..fill(rect, 0.0, if stroke > 0.0 { Color::CLEAR } else { color })
            }
        };
        // Width for a text centred, or starting or ending, where the layer comes to rest: a scene drawn for a wide
        // box must not spill out of a narrow one. It does not follow the movement, or the size would wobble.
        let room = |align: Align| {
            let x = sample(&l.position, 1.0, Vec2::new(0.5, 0.5)).x;
            let free = match align {
                Align::Left => 1.0 - x,
                Align::Center => 2.0 * x.min(1.0 - x),
                Align::Right => x,
            };
            // Closer to the edge than this it sticks out on purpose.
            area.w * if free < 0.15 { 1.0 } else { free.min(1.0) }
        };
        let text = |t: &str, size: f32, font, weight, align, written: f32| {
            let ty = Type::new(font, weight, size * area.h).lh(1.18);
            let f = fit(t, ty, room(align), f32::MAX, 24);
            let whole = f.plain(color).pop().map(|s| s.text).unwrap_or_default();
            // `at` is the centre of the text, or the edge it is aligned to.
            let mut b = f.block(
                at.x,
                at.y - f.h / 2.0,
                align,
                typed(&whole, written, color, weight),
            );
            b.scale = scale;
            b.rotation = rotation;
            b.opacity = opacity;
            b
        };
        match &l.shape {
            MotionShape::Rect { size, radius, stroke } => {
                let mut s = shape(*size, *stroke);
                s.radius = (radius * short * scale).min(s.rect.w.min(s.rect.h) / 2.0);
                out.push(Draw::Shape(s));
            }
            MotionShape::Ellipse { size, stroke } => {
                let mut s = shape(*size, *stroke);
                s.ellipse = true;
                out.push(Draw::Shape(s));
            }
            MotionShape::Line { points, width, arrow } => {
                let (sin, cos) = rotation.to_radians().sin_cos();
                let points: Vec<Vec2> = points
                    .iter()
                    .map(|p| {
                        let p = Vec2::new(p.x * area.w, p.y * area.h) * scale;
                        at + Vec2::new(p.x * cos - p.y * sin, p.x * sin + p.y * cos)
                    })
                    .collect();
                let w = width * short * scale;
                match points.len() {
                    0 => {}
                    1 => out.push(Draw::Shape(Shape {
                        opacity,
                        ..disc(points[0], w / 2.0, color)
                    })),
                    _ => out.push(Draw::Line(Line {
                        points,
                        width: w,
                        color,
                        arrow: *arrow,
                        draw: written,
                        shadow: None,
                        opacity,
                    })),
                }
            }
            MotionShape::Text {
                text: t,
                size,
                font,
                weight,
                align,
            } => {
                let b = text(t, *size, *font, *weight, *align, written);
                if !b.spans.is_empty() {
                    out.push(Draw::Text(b));
                }
            }
            MotionShape::Counter {
                from,
                to,
                prefix,
                suffix,
                decimals,
                size,
            } => {
                let v = from + (to - from) * f64::from(written);
                let t = format!("{prefix}{}{suffix}", number(v, *decimals, comma));
                // Fitted with the longest number it will show, so it does not shrink while it counts.
                let widest = [*from, *to]
                    .map(|v| format!("{prefix}{}{suffix}", number(v, *decimals, comma)))
                    .into_iter()
                    .max_by_key(|s| s.chars().count())
                    .unwrap_or_default();
                let whole = widest.replace(char::is_whitespace, "\u{a0}");
                let ty = Type::new(brand.font, 750, size * area.h);
                let size =
                    fit(&whole, ty, room(Align::Center) * 0.98, f32::MAX, 1).ty.size / area.h.max(1e-3);
                let t = t.replace(char::is_whitespace, "\u{a0}");
                out.push(Draw::Text(text(&t, size, brand.font, 750, Align::Center, 1.0)));
            }
        }
    }
}

/// `1.234,5` (Portuguese) or `1,234.5`.
pub fn number(v: f64, decimals: u8, comma: bool) -> String {
    let s = format!("{:.*}", decimals as usize, v.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let (thousand, point) = if comma { ('.', ',') } else { (',', '.') };
    let mut out = String::new();
    if v < 0.0 && s.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        out.push('-');
    }
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(thousand);
        }
        out.push(c);
    }
    if !frac.is_empty() {
        out.push(point);
        out.push_str(frac);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{Ease, Key, MotionLayer};

    #[test]
    fn numbers_read_as_in_the_language() {
        assert_eq!(number(1234567.891, 2, true), "1.234.567,89");
        assert_eq!(number(-1234.0, 0, false), "-1,234");
        assert_eq!(number(-0.001, 1, true), "0,0");
        assert_eq!(number(999.0, 0, true), "999");
    }
    #[test]
    fn the_counter_counts_along_draw() {
        let l = MotionLayer {
            shape: MotionShape::Counter {
                from: 0.0,
                to: 200.0,
                prefix: "+".into(),
                suffix: " %".into(),
                decimals: 0,
                size: 0.4,
            },
            draw: vec![
                Key {
                    t: 0.0,
                    v: 0.0,
                    ease: Ease::Linear,
                },
                Key {
                    t: 1.0,
                    v: 1.0,
                    ease: Ease::Linear,
                },
            ],
            ..Default::default()
        };
        let scene = MotionScene { layers: vec![l] };
        let at = |k| {
            let mut v = vec![];
            draw(
                &scene,
                Rect::new(0.0, 0.0, 400.0, 200.0),
                k,
                &BrandKit::default(),
                true,
                &mut v,
            );
            let Draw::Text(t) = v.remove(0) else { panic!() };
            (
                t.spans.iter().map(|s| s.text.as_str()).collect::<String>(),
                t.size,
            )
        };
        assert_eq!(at(0.5).0, "+100\u{a0}%");
        assert_eq!(at(0.0).1, at(1.0).1);
    }
    #[test]
    fn text_stays_in_a_narrow_box_without_changing_size_as_it_moves() {
        let key = |t, x| Key {
            t,
            v: Vec2::new(x, 0.5),
            ease: Ease::Linear,
        };
        let scene = MotionScene {
            layers: vec![MotionLayer {
                shape: MotionShape::Text {
                    text: "faturamento".into(),
                    size: 0.3,
                    font: Default::default(),
                    weight: 800,
                    align: Align::Center,
                },
                position: vec![key(0.0, 0.5), key(1.0, 0.8)],
                ..Default::default()
            }],
        };
        let area = Rect::new(100.0, 0.0, 300.0, 600.0);
        let at = |k| {
            let mut v = vec![];
            draw(&scene, area, k, &BrandKit::default(), true, &mut v);
            let Draw::Text(t) = v.remove(0) else { panic!() };
            t
        };
        let (a, b) = (at(0.0), at(1.0));
        assert_eq!(a.size, b.size);
        let half = crate::scene::text::width("faturamento", b.font, 800, b.size) / 2.0;
        assert!(b.rect.center().x + half <= area.right() + 0.1);
    }
}
