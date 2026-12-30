//! What was drawn by hand: pen, highlighter, marks and whiteboards.

use super::draw::*;
use super::xform::*;
use crate::geom::{Color, Rect, Vec2};
use crate::ink::{BoardStyle, InkStroke, InkTool};
use crate::time::Us;

/// Every stroke as it is `at` after the start of the drawing. `area` is where 0..1 lands.
pub fn strokes(strokes: &[InkStroke], at: Us, area: Rect, out: &mut Vec<Draw>) {
    for s in strokes {
        let points = s.visible(at);
        let (Some(first), Some(last)) = (points.first().copied(), points.last().copied()) else {
            continue;
        };
        let width = s.width * area.h;
        let line = |points: Vec<Vec2>, color: Color, arrow: bool| {
            Draw::Line(Line {
                points,
                width,
                color,
                arrow,
                draw: 1.0,
                shadow: None,
                opacity: 1.0,
            })
        };
        let color = match s.tool {
            InkTool::Highlighter => s.color.fade(0.4),
            _ => s.color,
        };
        // In fractions, so that the preview and the export have the same shape.
        let still = (last - first).len() < 1e-4;
        match s.tool {
            InkTool::Pen | InkTool::Highlighter => {
                let path = smooth(&points);
                out.push(if path.len() < 2 {
                    Draw::Shape(disc(area.at(first), width / 2.0, color))
                } else {
                    line(path.into_iter().map(|p| area.at(p)).collect(), color, false)
                });
            }
            _ if still => {}
            InkTool::Line | InkTool::Arrow => out.push(line(
                vec![area.at(first), area.at(last)],
                color,
                s.tool == InkTool::Arrow,
            )),
            InkTool::Rect | InkTool::Ellipse => {
                let (a, b) = (area.at(first), area.at(last));
                // The hand drew the middle of the line, and strokes are drawn inside the edge.
                let rect = grow(
                    Rect::new(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs()),
                    width / 2.0,
                );
                out.push(Draw::Shape(Shape {
                    ellipse: s.tool == InkTool::Ellipse,
                    stroke: Some((width, color)),
                    ..fill(rect, width.min(rect.w.min(rect.h) / 2.0), Color::CLEAR)
                }));
            }
        }
    }
}

/// A curve through the samples of a hand: a fast one leaves them far apart, and straight pieces would show in 4K.
fn smooth(points: &[Vec2]) -> Vec<Vec2> {
    /// Distance below which samples say nothing new, and longest straight piece.
    const NEAR: f32 = 0.0006;
    const PIECE: f32 = 0.006;
    let mut p: Vec<Vec2> = Vec::with_capacity(points.len());
    for q in points {
        if p.last().is_none_or(|l| (*q - *l).len() >= NEAR) {
            p.push(*q);
        }
    }
    if p.len() < 3 {
        return p;
    }
    let mut out = vec![p[0]];
    for i in 0..p.len() - 1 {
        let (a, b) = (p[i], p[i + 1]);
        let before = if i == 0 { a } else { p[i - 1] };
        let after = p.get(i + 2).copied().unwrap_or(b);
        let len = (b - a).len();
        let n = ((len / PIECE).ceil() as usize).clamp(1, 24);
        // Hermite with tangents no longer than the piece: next to a long one, a short piece must not loop.
        let tangent = |v: Vec2| {
            let l = v.len();
            if l > len {
                v * (len / l)
            } else {
                v
            }
        };
        let (m0, m1) = (tangent((b - before) * 0.5), tangent((after - a) * 0.5));
        for j in 1..=n {
            let t = j as f32 / n as f32;
            let (t2, t3) = (t * t, t * t * t);
            out.push(
                a * (2.0 * t3 - 3.0 * t2 + 1.0)
                    + m0 * (t3 - 2.0 * t2 + t)
                    + b * (3.0 * t2 - 2.0 * t3)
                    + m1 * (t3 - t2),
            );
        }
    }
    out
}

/// Covers `visible`, whose corners are rounded (only the lower ones when `under_bar`). The grid is written on
/// `area` and moves with it.
pub fn board(
    style: BoardStyle,
    area: Rect,
    visible: Rect,
    radius: f32,
    under_bar: bool,
    opacity: f32,
    out: &mut Vec<Draw>,
) {
    let page = style.background();
    let mut v = vec![Draw::Shape(fill(visible, radius, page))];
    if under_bar && radius > 0.0 {
        let top = Rect::new(visible.x, visible.y, visible.w, visible.h / 2.0);
        v.push(Draw::Shape(fill(top, 0.0, page)));
    }
    if style == BoardStyle::Grid {
        let color = Color::hex(0x171B45).alpha(0.09);
        let (step, w) = (area.h / 18.0, area.h * 0.0013);
        // How much shorter a line is at `d` from a rounded edge.
        let bite = |d: f32| {
            let k = (radius - d).clamp(0.0, radius);
            radius - (radius * radius - k * k).max(0.0).sqrt()
        };
        let lines = |from: f32, a: f32, b: f32| {
            // `max` for a degenerate area; the limit is only a stop for absurd zooms.
            let step = step.max(1e-3);
            let first = ((a - from) / step).ceil();
            (0..400)
                .map(move |i| from + (first + i as f32) * step)
                .take_while(move |x| *x < b)
        };
        for x in lines(
            area.x + (area.w % step.max(1e-3)) / 2.0,
            visible.x,
            visible.right(),
        ) {
            let cut = bite((x - visible.x).min(visible.right() - x));
            let top = if under_bar { 0.0 } else { cut };
            let line = Rect::new(x - w / 2.0, visible.y + top, w, visible.h - top - cut);
            v.push(Draw::Shape(fill(line, 0.0, color)));
        }
        for y in lines(area.y, visible.y, visible.bottom()) {
            let upper = y - visible.y;
            let cut = bite(if under_bar {
                visible.bottom() - y
            } else {
                upper.min(visible.bottom() - y)
            });
            let line = Rect::new(visible.x + cut, y - w / 2.0, visible.w - 2.0 * cut, w);
            v.push(Draw::Shape(fill(line, 0.0, color)));
        }
    }
    if opacity >= 0.999 {
        out.append(&mut v);
    } else {
        // As one sheet: faded one by one, the lines would show through the page.
        out.push(Draw::Group(Group {
            layers: v,
            opacity,
            ..Group::default()
        }));
    }
}
