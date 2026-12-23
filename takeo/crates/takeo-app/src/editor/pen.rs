//! Drawing on the stopped picture. Strokes live here until "done", then become one element of the video that is
//! drawn again with the rhythm of the hand, minus the time spent thinking.

use super::desk::{Desk, Sel};
use super::kit;
use super::text::*;
use crate::icons::regular as ic;
use crate::theme::Tokens;
use crate::widgets::icon_button;
use egui::{vec2, Color32, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2};
use takeo_core::geom::{self, Color};
use takeo_core::ink::{InkPoint, InkStroke, InkTool};
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{secs, TimeRange, Us, MS, SEC};

pub const COLORS: [u32; 6] = [0xFF5A36, 0xFFD23F, 0x35D07F, 0x4AA8FF, 0xFFFFFF, 0x14172E];
const WIDTHS: [f32; 3] = [0.004, 0.007, 0.013];
/// Longer pauses between strokes play as this.
const PAUSE: Us = 300 * MS;
/// How long the finished drawing stays.
const HOLD: Us = 3 * SEC;

pub struct Pen {
    tool: InkTool,
    color: Color,
    width: usize,
    pub strokes: Vec<InkStroke>,
    /// Clock of the interface when the current stroke began, and the time it has in the drawing.
    began: Option<(f64, Us)>,
    pub space: Space,
}
pub enum PenEnd {
    Going,
    Cancel,
    Done,
}

impl Pen {
    pub fn new(d: &Desk) -> Self {
        // On a whiteboard the drawing belongs to the board.
        let board = super::geometry::active(d.doc.map(), &d.p().overlays, |o| &o.span, d.playhead)
            .filter(|o| matches!(o.kind, OverlayKind::Board { .. }));
        let dark_ink = matches!(
            board.map(|b| &b.kind),
            Some(OverlayKind::Board {
                style: takeo_core::ink::BoardStyle::White | takeo_core::ink::BoardStyle::Grid
            })
        );
        Self {
            tool: InkTool::Pen,
            color: Color::hex(if dark_ink { COLORS[5] } else { COLORS[0] }),
            width: 1,
            strokes: vec![],
            began: None,
            space: board.map_or(Space::Screen, |b| b.space),
        }
    }
    fn clock(&self) -> Us {
        self.strokes.last().map_or(0, |s| s.end() + PAUSE)
    }

    pub fn toolbar(&mut self, ui: &mut Ui) -> PenEnd {
        let mut end = PenEnd::Going;
        egui::Frame::new()
            .fill(Tokens::BG2)
            .stroke(Stroke::new(1.0, Tokens::BG4))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    for (tool, icon, label) in [
                        (InkTool::Pen, ic::PEN_NIB, K::ToolPen),
                        (InkTool::Highlighter, ic::HIGHLIGHTER, K::ToolHighlighter),
                        (InkTool::Line, ic::LINE_SEGMENT, K::ToolLine),
                        (InkTool::Arrow, ic::ARROW_UP_RIGHT, K::ElArrow),
                        (InkTool::Rect, ic::RECTANGLE, K::ToolRect),
                        (InkTool::Ellipse, ic::CIRCLE, K::ToolEllipse),
                    ] {
                        if kit::icon_toggle(ui, icon, t(label), self.tool == tool).clicked() {
                            self.tool = tool;
                        }
                    }
                    ui.add_space(6.0);
                    for (i, c) in COLORS.iter().enumerate() {
                        let c = Color::hex(*c);
                        let name = tf(K::ColorN, &[("n", &(i + 1))]);
                        if kit::dot(ui, c, self.color == c, &name).clicked() {
                            self.color = c;
                        }
                    }
                    ui.add_space(6.0);
                    for (i, w) in WIDTHS.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(vec2(24.0, 30.0), egui::Sense::click());
                        let on = self.width == i;
                        resp.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::RadioButton,
                                true,
                                on,
                                tf(K::WidthN, &[("n", &(i + 1))]),
                            )
                        });
                        let c = if on {
                            Tokens::TEXT
                        } else if resp.hovered() {
                            Tokens::TEXT2
                        } else {
                            Tokens::TEXT3
                        };
                        ui.painter().circle_filled(r.center(), 1.5 + w * 330.0, c);
                        kit::focus_ring(ui, r.shrink(3.0), &resp);
                        if resp.clicked() {
                            self.width = i;
                        }
                    }
                    ui.add_space(6.0);
                    let any = !self.strokes.is_empty();
                    if ui
                        .add_enabled_ui(any, |ui| icon_button(ui, ic::ARROW_U_UP_LEFT, t(K::UndoStroke)))
                        .inner
                        .clicked()
                    {
                        self.strokes.pop();
                    }
                    if ui.button(t(K::Cancel)).clicked() {
                        end = PenEnd::Cancel;
                    }
                    if ui
                        .add_enabled_ui(any, |ui| kit::strong(ui, t(K::Done)))
                        .inner
                        .clicked()
                    {
                        end = PenEnd::Done;
                    }
                });
            });
        end
    }

    /// `area` is where the coordinates of the drawing go from 0 to 1, in points.
    pub fn draw(&mut self, ui: &Ui, resp: &egui::Response, area: Rect) {
        let now = ui.input(|i| i.time);
        let at = |p: Pos2| {
            geom::Vec2::new(
                ((p.x - area.left()) / area.width().max(1.0)).clamp(0.0, 1.0),
                ((p.y - area.top()) / area.height().max(1.0)).clamp(0.0, 1.0),
            )
        };
        if self.began.is_none() && (resp.drag_started() || resp.is_pointer_button_down_on()) {
            if let Some(p) = ui
                .input(|i| i.pointer.press_origin())
                .or(resp.interact_pointer_pos())
            {
                let t = self.clock();
                let p = at(p);
                self.began = Some((now, t));
                self.strokes.push(InkStroke {
                    tool: self.tool,
                    color: self.color,
                    width: WIDTHS[self.width.min(WIDTHS.len() - 1)],
                    points: vec![InkPoint { t, x: p.x, y: p.y }],
                    erased: None,
                });
            }
        }
        if let (Some((start, base)), Some(s), Some(p)) =
            (self.began, self.strokes.last_mut(), resp.interact_pointer_pos())
        {
            let p = at(p);
            let t = base + secs(now - start);
            let freehand = matches!(s.tool, InkTool::Pen | InkTool::Highlighter);
            let far = s.points.last().is_none_or(|l| {
                let d = vec2((l.x - p.x) * area.width(), (l.y - p.y) * area.height());
                d.length() > 1.2
            });
            if freehand && far {
                s.points.push(InkPoint { t, x: p.x, y: p.y });
            } else if !freehand && far {
                s.points.truncate(1);
                s.points.push(InkPoint {
                    t: t.max(base + 1),
                    x: p.x,
                    y: p.y,
                });
            }
        }
        if !resp.is_pointer_button_down_on() && !resp.dragged() {
            if self.began.take().is_some() {
                // A single click is a dot with the pen and nothing with the rest.
                if self
                    .strokes
                    .last()
                    .is_some_and(|s| s.points.len() < 2 && s.tool != InkTool::Pen)
                {
                    self.strokes.pop();
                }
            }
        }
        for s in &self.strokes {
            stroke(ui.painter(), s, area);
        }
    }

    /// One element that begins at the needle.
    pub fn commit(self, d: &mut Desk) {
        let Some(last) = self.strokes.iter().map(|s| s.end()).max() else {
            return;
        };
        let end = d.doc.duration();
        let start = d.playhead.min(end - (last + SEC)).max(0);
        let r = TimeRange::new(start, (start + last + HOLD).min(end));
        let map = d.doc.map();
        let span = match map.at(start) {
            Some(s) if s.take.is_some() => {
                Span::take_point(s.take.as_deref().unwrap_or_default(), s.to_source(start), r.len())
            }
            _ => Span::timeline(r.start, r.end),
        };
        let overlay = Overlay {
            span,
            space: self.space,
            kind: OverlayKind::Ink {
                strokes: self.strokes,
            },
            enter: Animation {
                kind: AnimationKind::None,
                duration: 0,
            },
            exit: Animation {
                kind: AnimationKind::Fade,
                duration: 250 * MS,
            },
            ..Default::default()
        };
        let sel = Sel::Overlay(overlay.id.clone());
        if d.doc.op(EditOp::PutOverlay {
            overlay: Box::new(overlay),
        }) {
            d.select(sel);
            // The needle goes to where the drawing is complete, so it does not seem to vanish.
            d.go((start + last + 50 * MS).min(r.end - 1));
        }
    }
}

fn stroke(p: &Painter, s: &InkStroke, area: Rect) {
    let pt = |q: &InkPoint| area.min + vec2(q.x * area.width(), q.y * area.height());
    let mut w = (s.width * area.height()).max(1.0);
    let mut c = kit::col(s.color);
    let pts: Vec<Pos2> = s.points.iter().map(pt).collect();
    let (Some(a), Some(b)) = (pts.first().copied(), pts.last().copied()) else {
        return;
    };
    match s.tool {
        InkTool::Pen | InkTool::Highlighter => {
            if s.tool == InkTool::Highlighter {
                w *= 4.0;
                c = c.gamma_multiply(0.38);
            } else {
                p.circle_filled(a, w / 2.0, c);
                p.circle_filled(b, w / 2.0, c);
            }
            p.add(Shape::line(pts, Stroke::new(w, c)));
        }
        InkTool::Line => {
            p.line_segment([a, b], Stroke::new(w, c));
        }
        InkTool::Arrow => arrow(p, a, b, w, c),
        InkTool::Rect => {
            p.rect_stroke(
                Rect::from_two_pos(a, b),
                w,
                Stroke::new(w, c),
                egui::StrokeKind::Middle,
            );
        }
        InkTool::Ellipse => {
            let r = Rect::from_two_pos(a, b);
            p.add(egui::epaint::EllipseShape::stroke(
                r.center(),
                r.size() / 2.0,
                Stroke::new(w, c),
            ));
        }
    }
}
pub fn arrow(p: &Painter, a: Pos2, b: Pos2, w: f32, c: Color32) {
    let d = b - a;
    if d.length() < 1.0 {
        return;
    }
    let u = d.normalized();
    let h = (w * 4.0).min(d.length());
    let n = Vec2::new(-u.y, u.x);
    let neck = b - u * h;
    p.line_segment([a, neck + u], Stroke::new(w, c));
    p.add(Shape::convex_polygon(
        vec![b, neck + n * h * 0.5, neck - n * h * 0.5],
        c,
        Stroke::NONE,
    ));
}
