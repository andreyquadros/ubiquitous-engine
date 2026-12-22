//! Zoom and presentation moments.

use super::tune;
use crate::editor::desk::{Ask, Desk};
use crate::editor::doc::{length, number};
use crate::editor::kit::{self, Slide};
use crate::editor::text::*;
use crate::icons::regular as ic;
use crate::theme::Tokens;
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, StrokeKind, Ui};
use takeo_core::geom::Vec2;
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{Us, MS};

const MAX: f32 = 5.0;
fn times(v: f32) -> String {
    format!("{}×", number(v as f64, 1))
}
/// Arrival and departure, by name.
const PACES: [(Us, Us, K); 3] = [
    (1000 * MS, 1100 * MS, K::PaceCalm),
    (650 * MS, 750 * MS, K::PaceNormal),
    (320 * MS, 420 * MS, K::PaceFast),
];
fn pace_of(z: &Zoom) -> usize {
    (0..3)
        .min_by_key(|i| (PACES[*i].0 - z.ease_in).abs())
        .unwrap_or(1)
}
fn pace(ui: &mut Ui, now: Option<usize>) -> Option<usize> {
    let mut i = now.unwrap_or(9);
    kit::segments(
        ui,
        t(K::Pace),
        &mut i,
        &[(0, t(K::PaceCalm)), (1, t(K::PaceNormal)), (2, t(K::PaceFast))],
    )
    .then_some(i)
}

pub fn show(ui: &mut Ui, d: &mut Desk) {
    kit::note(ui, t(K::ZoomIntro));
    ui.add_space(6.0);
    let zooms = d.p().zooms.clone();
    let recorded = d.p().takes.iter().any(|t| t.telemetry.is_some());
    let scale = if zooms.is_empty() {
        1.8
    } else {
        zooms.iter().map(|z| z.scale).sum::<f32>() / zooms.len() as f32
    };
    if recorded {
        let text = if zooms.is_empty() {
            K::ZoomAuto
        } else {
            K::ZoomAutoAgain
        };
        if ui
            .add_sized(
                [ui.available_width(), 36.0],
                egui::Button::new(format!("{}  {}", ic::SPARKLE, t(text))).fill(Tokens::BG3),
            )
            .clicked()
        {
            d.ask = Some(Ask::AutoZoom(scale));
        }
    }
    if kit::wide(ui, &format!("{}  {}", ic::PLUS, t(K::ZoomHere))).clicked() {
        d.add_zoom();
    }

    if !zooms.is_empty() {
        kit::title(ui, t(K::ZoomAll));
        let mut new = zooms.clone();
        let mut s = scale;
        let slide = Slide {
            label: t(K::Strength),
            range: (1.1, 3.5),
            default: 1.8,
            step: 0.05,
            fmt: &times,
        };
        if slide.show(ui, &mut s).changed() {
            new.iter_mut().for_each(|z| z.scale = s);
        }
        let paces: Vec<usize> = zooms.iter().map(pace_of).collect();
        let same = paces.windows(2).all(|w| w[0] == w[1]).then(|| paces[0]);
        if let Some(i) = pace(ui, same) {
            new.iter_mut()
                .for_each(|z| (z.ease_in, z.ease_out) = (PACES[i].0, PACES[i].1));
        }
        let follow = |z: &Zoom| z.focus == ZoomFocus::FollowCursor;
        let mut all = zooms.iter().all(follow);
        if kit::switch(ui, t(K::FollowAll), &mut all).changed() && all {
            new.iter_mut().for_each(|z| z.focus = ZoomFocus::FollowCursor);
        }
        if new != zooms {
            let ops: Vec<EditOp> = new
                .into_iter()
                .zip(&zooms)
                .filter(|(a, b)| a != *b)
                .map(|(zoom, _)| EditOp::PutZoom { zoom })
                .collect();
            d.doc.edit(&ops, Some("panel"));
        }
    }

    kit::title(ui, t(K::LaneFull));
    kit::note(ui, t(K::FullIntro));
    if kit::wide(ui, &format!("{}  {}", ic::CORNERS_OUT, t(K::FullHere))).clicked() {
        d.add_full();
    }
}

pub fn one(ui: &mut Ui, d: &mut Desk, id: &Id) {
    let Some(z) = d.p().zooms.iter().find(|z| z.id == *id).cloned() else {
        return;
    };
    let from = d.doc.map().resolve(&z.span).first().copied();
    let at = d.playhead;
    let telemetry = d.p().takes.iter().any(|t| t.telemetry.is_some());
    let ratio = d
        .p()
        .takes
        .first()
        .map_or(16.0 / 9.0, |t| t.width.max(1) as f32 / t.height.max(1) as f32);
    tune(
        d,
        z,
        |zoom| EditOp::PutZoom { zoom },
        |z| {
            let mut fixed = matches!(z.focus, ZoomFocus::Fixed { .. });
            if kit::segments(
                ui,
                t(K::ZoomFocus),
                &mut fixed,
                &[(false, t(K::FocusFollow)), (true, t(K::FocusFixed))],
            ) {
                z.focus = if fixed {
                    ZoomFocus::Fixed {
                        at: Vec2::new(0.5, 0.5),
                    }
                } else {
                    ZoomFocus::FollowCursor
                };
            }
            match &mut z.focus {
                ZoomFocus::Fixed { at } => {
                    pad(ui, at, z.scale, ratio);
                    kit::note(ui, t(K::FocusFixedHint));
                }
                ZoomFocus::FollowCursor => kit::note(
                    ui,
                    t(if telemetry {
                        K::FocusFollowHint
                    } else {
                        K::FocusNoPointer
                    }),
                ),
            }
            ui.add_space(6.0);
            Slide {
                label: t(K::Strength),
                range: (1.1, MAX),
                default: 1.8,
                step: 0.05,
                fmt: &times,
            }
            .show(ui, &mut z.scale);
            kit::caption(ui, t(K::Pace));
            if let Some(i) = pace(ui, Some(pace_of(z))) {
                (z.ease_in, z.ease_out) = (PACES[i].0, PACES[i].1);
            }
            kit::caption(ui, t(K::Tilt));
            let mut side = if z.tilt.x < -0.1 {
                1
            } else if z.tilt.x > 0.1 {
                2
            } else {
                0
            };
            if kit::segments(
                ui,
                t(K::Tilt),
                &mut side,
                &[(0, t(K::TiltNone)), (1, t(K::TiltLeft)), (2, t(K::TiltRight))],
            ) {
                z.tilt = [Vec2::ZERO, Vec2::new(-9.0, 3.0), Vec2::new(9.0, 3.0)][side];
            }
        },
    );
    if let Some(r) = from {
        ui.add_space(6.0);
        kit::note(ui, &tf(K::Lasts, &[("n", &length(r.len()))]));
        if !r.contains(at) && kit::wide(ui, t(K::GoThere)).clicked() {
            d.go(r.start + r.len() / 2);
        }
    }
}

/// A small screen where the area that will be seen can be dragged.
fn pad(ui: &mut Ui, at: &mut Vec2, scale: f32, ratio: f32) {
    let w = ui.available_width();
    let (r, mut resp) =
        ui.allocate_exact_size(vec2(w, (w / ratio).clamp(60.0, 220.0)), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, t(K::FocusPad)));
    if let Some(p) = resp
        .interact_pointer_pos()
        .filter(|_| resp.is_pointer_button_down_on() || resp.clicked())
    {
        let q = (p - r.min) / r.size();
        let new = Vec2::new(q.x.clamp(0.0, 1.0), q.y.clamp(0.0, 1.0));
        if new != *at {
            *at = new;
            resp.mark_changed();
        }
    }
    let p = ui.painter();
    p.rect_filled(r, 8, Tokens::BG0);
    for i in 1..3 {
        let k = i as f32 / 3.0;
        let line = Stroke::new(1.0, Tokens::LINE);
        p.vline(egui::lerp(r.x_range(), k), r.y_range(), line);
        p.hline(r.x_range(), egui::lerp(r.y_range(), k), line);
    }
    let half = 0.5 / scale.max(1.0);
    let c = pos2(
        r.left() + at.x.clamp(half, 1.0 - half) * r.width(),
        r.top() + at.y.clamp(half, 1.0 - half) * r.height(),
    );
    let seen = Rect::from_center_size(c, r.size() / scale.max(1.0));
    p.rect(
        seen,
        4,
        Tokens::ZOOM.gamma_multiply(0.28),
        Stroke::new(1.5, Tokens::ZOOM.lerp_to_gamma(Color32::WHITE, 0.4)),
        StrokeKind::Inside,
    );
    p.circle_filled(
        pos2(r.left() + at.x * r.width(), r.top() + at.y * r.height()),
        3.5,
        Color32::WHITE,
    );
    kit::focus_ring(ui, r, &resp);
}

pub fn full(ui: &mut Ui, d: &mut Desk, id: &Id) {
    let Some(f) = d.p().full_spans.iter().find(|z| z.id == *id).cloned() else {
        return;
    };
    kit::note(ui, t(K::FullIntro));
    let has_camera = d.p().takes.iter().any(|t| t.camera.is_some());
    let len: Us = d.doc.map().resolve(&f.span).iter().map(|r| r.len()).sum();
    if has_camera {
        tune(
            d,
            f,
            |span| EditOp::PutFullSpan { span },
            |f| {
                kit::switch(ui, t(K::FullKeepCamera), &mut f.camera);
            },
        );
    }
    kit::note(ui, &tf(K::Lasts, &[("n", &length(len))]));
}
