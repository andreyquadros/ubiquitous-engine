//! Where the person appears.

use super::tune;
use crate::editor::desk::{Desk, Sel};
use crate::editor::geometry::active;
use crate::editor::kit::{self, percent, Slide};
use crate::editor::stage::set_layout;
use crate::editor::text::*;
use crate::icons::regular as ic;
use crate::theme::Tokens;
use egui::{vec2, Painter, Rect, Ui};
use takeo_core::model::*;
use takeo_core::ops::EditOp;

const LAYOUTS: [(CameraLayout, K); 8] = [
    (
        CameraLayout::Corner {
            corner: Corner::BottomRight,
        },
        K::CornerBR,
    ),
    (
        CameraLayout::Corner {
            corner: Corner::BottomLeft,
        },
        K::CornerBL,
    ),
    (
        CameraLayout::Corner {
            corner: Corner::TopRight,
        },
        K::CornerTR,
    ),
    (
        CameraLayout::Corner {
            corner: Corner::TopLeft,
        },
        K::CornerTL,
    ),
    (CameraLayout::Split { camera_first: false }, K::SplitRight),
    (CameraLayout::Split { camera_first: true }, K::SplitLeft),
    (CameraLayout::Full, K::LayoutFull),
    (CameraLayout::Hidden, K::LayoutHidden),
];

fn picture(p: &Painter, r: Rect, l: CameraLayout, shape: CameraShape) {
    let s = r.shrink2(r.size() * vec2(0.12, 0.16));
    let screen = Tokens::BG4;
    let person = Tokens::FOCUS;
    let bubble = |p: &Painter, c: egui::Pos2| match shape {
        CameraShape::Circle => {
            p.circle_filled(c, 6.0, person);
        }
        CameraShape::Rounded => {
            p.rect_filled(Rect::from_center_size(c, vec2(11.0, 11.0)), 3, person);
        }
        CameraShape::Wide => {
            p.rect_filled(Rect::from_center_size(c, vec2(17.0, 10.0)), 2, person);
        }
    };
    match l {
        CameraLayout::Hidden => {
            p.rect_filled(s, 3, screen);
        }
        CameraLayout::Full => {
            p.rect_filled(s, 3, person);
            p.circle_filled(s.center() - vec2(0.0, 3.0), 4.5, Tokens::BG2);
            p.rect_filled(
                Rect::from_center_size(s.center() + vec2(0.0, 8.0), vec2(17.0, 9.0)),
                4,
                Tokens::BG2,
            );
        }
        CameraLayout::Split { camera_first } => {
            let w = s.width() * 0.34;
            let (a, b) = if camera_first {
                (s.with_max_x(s.left() + w), s.with_min_x(s.left() + w + 3.0))
            } else {
                (s.with_min_x(s.right() - w), s.with_max_x(s.right() - w - 3.0))
            };
            p.rect_filled(b, 3, screen);
            p.rect_filled(a, 3, person);
        }
        CameraLayout::Free { .. } | CameraLayout::Corner { .. } => {
            p.rect_filled(s, 3, screen);
            let q = s.shrink(9.0);
            let c = match l {
                CameraLayout::Corner { corner } => match corner {
                    Corner::TopLeft => q.left_top(),
                    Corner::TopRight => q.right_top(),
                    Corner::BottomLeft => q.left_bottom(),
                    Corner::BottomRight => q.right_bottom(),
                },
                _ => s.center(),
            };
            bubble(p, c);
        }
    }
}
fn layouts(ui: &mut Ui, now: CameraLayout, shape: CameraShape) -> Option<CameraLayout> {
    let mut chosen = None;
    kit::grid(ui, 4, 1.35, &LAYOUTS, |ui, size, (l, name)| {
        if kit::thumb(ui, size, now == *l, t(*name), |p, r| picture(p, r, *l, shape)).clicked() {
            chosen = Some(*l);
        }
    });
    chosen
}

pub fn show(ui: &mut Ui, d: &mut Desk) {
    if !d.p().takes.iter().any(|t| t.camera.is_some()) {
        kit::empty(ui, ic::WEBCAM, t(K::NoCamera), t(K::NoCameraHint));
        return;
    }
    let style = |camera| EditOp::SetCamera { camera };
    tune(d, d.p().camera.clone(), style, |c| {
        kit::switch(ui, t(K::ShowCamera), &mut c.enabled);
    });
    if !d.p().camera.enabled {
        return;
    }
    kit::title(ui, t(K::Placement));
    let span = active(d.doc.map(), &d.p().camera_spans, |s| &s.span, d.playhead).cloned();
    let now = span.as_ref().map_or(d.p().camera.layout, |s| s.layout);
    if let Some(l) = layouts(ui, now, d.p().camera.shape) {
        set_layout(d, l, None);
    }
    match span {
        Some(s) => {
            kit::note(ui, t(K::LayoutHere));
            if kit::wide(ui, t(K::EditMoment)).clicked() {
                d.select(Sel::Camera(s.id));
            }
        }
        None => {
            kit::note(ui, t(K::LayoutHint));
            if kit::wide(ui, &format!("{}  {}", ic::PLUS, t(K::CameraMomentHere))).clicked() {
                d.add_camera(CameraLayout::Full);
            }
        }
    }

    kit::title(ui, t(K::ShapeTitle));
    let def = CameraStyle::default();
    tune(d, d.p().camera.clone(), style, |c| {
        kit::segments(
            ui,
            t(K::ShapeTitle),
            &mut c.shape,
            &[
                (CameraShape::Circle, t(K::ShapeCircle)),
                (CameraShape::Rounded, t(K::ShapeRounded)),
                (CameraShape::Wide, t(K::ShapeWide)),
            ],
        );
        Slide {
            label: t(K::Size),
            range: (0.1, 0.6),
            default: def.size,
            step: 0.0,
            fmt: &percent,
        }
        .show(ui, &mut c.size);
        Slide {
            label: t(K::EdgeDistance),
            range: (0.0, 0.12),
            default: def.margin,
            step: 0.0,
            fmt: &|v| percent(v / 0.12),
        }
        .show(ui, &mut c.margin);
        Slide {
            label: t(K::Shadow),
            range: (0.0, 1.0),
            default: def.shadow,
            step: 0.0,
            fmt: &percent,
        }
        .show(ui, &mut c.shadow);
        Slide {
            label: t(K::Border),
            range: (0.0, 0.02),
            default: 0.0,
            step: 0.0,
            fmt: &|v| percent(v / 0.02),
        }
        .show(ui, &mut c.border);
    });
    if d.p().camera.border > 0.0 {
        let presets = super::palette(d.p());
        tune(d, d.p().camera.clone(), style, |c| {
            kit::color_row(ui, t(K::BorderColor), &mut c.border_color, &presets);
        });
    }
    ui.add_space(4.0);
    tune(d, d.p().camera.clone(), style, |c| {
        kit::switch(ui, t(K::Mirror), &mut c.mirror);
        kit::switch_hint(
            ui,
            t(K::ShrinkOnZoom),
            t(K::ShrinkOnZoomHint),
            &mut c.shrink_on_zoom,
        );
    });
}

pub fn moment(ui: &mut Ui, d: &mut Desk, id: &Id) {
    let Some(s) = d.p().camera_spans.iter().find(|s| s.id == *id).cloned() else {
        return;
    };
    kit::note(ui, t(K::MomentIntro));
    ui.add_space(4.0);
    if let Some(layout) = layouts(ui, s.layout, d.p().camera.shape) {
        d.doc.op(EditOp::PutCameraSpan {
            span: CameraSpan { layout, ..s },
        });
    }
}
