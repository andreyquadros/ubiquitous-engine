//! Pointer, clicks and shortcuts.

use super::tune;
use crate::editor::desk::Desk;
use crate::editor::doc::number;
use crate::editor::kit::{self, percent, Slide};
use crate::editor::text::*;
use crate::theme::{semibold, Tokens};
use egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2};
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{Us, SEC};

fn arrow(p: &Painter, at: Pos2, h: f32, skin: CursorSkin) {
    let (fill, line) = match skin {
        CursorSkin::Dark => (Color32::BLACK, Color32::WHITE),
        CursorSkin::Light => (Color32::WHITE, Color32::BLACK),
        CursorSkin::Dot => {
            p.circle(
                at + vec2(h * 0.3, h * 0.4),
                h * 0.3,
                Color32::from_white_alpha(120),
                Stroke::new(1.5, Color32::WHITE),
            );
            return;
        }
    };
    let pts: Vec<Pos2> = [
        (0.0, 0.0),
        (0.0, 0.82),
        (0.2, 0.64),
        (0.33, 0.95),
        (0.46, 0.89),
        (0.33, 0.6),
        (0.58, 0.58),
    ]
    .iter()
    .map(|(x, y)| at + vec2(*x, *y) * h)
    .collect();
    // Not convex: the outline is one path and the fill two pieces.
    p.add(Shape::convex_polygon(
        vec![pts[0], pts[1], pts[2], pts[5], pts[6]],
        fill,
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![pts[2], pts[3], pts[4], pts[5]],
        fill,
        Stroke::NONE,
    ));
    p.add(Shape::closed_line(pts, Stroke::new(1.4, line)));
}
fn effect(p: &Painter, r: Rect, e: ClickEffect, c: Color32) {
    let at = r.center();
    match e {
        ClickEffect::None => {}
        ClickEffect::Ripple => {
            p.circle(at, 13.0, c.gamma_multiply(0.35), Stroke::new(1.5, c));
        }
        ClickEffect::Rings => {
            for (i, a) in [(7.0, 1.0), (12.0, 0.6), (17.0, 0.3)] {
                p.circle_stroke(at, i, Stroke::new(1.5, c.gamma_multiply(a)));
            }
        }
        ClickEffect::Burst => {
            for i in 0..8 {
                let d = Vec2::angled(i as f32 / 8.0 * std::f32::consts::TAU);
                p.line_segment([at + d * 8.0, at + d * 15.0], Stroke::new(2.0, c));
            }
        }
        ClickEffect::Spotlight => {
            p.rect_filled(r, 8, Color32::from_black_alpha(130));
            p.circle_filled(at, 13.0, Color32::from_white_alpha(50));
        }
    }
    arrow(p, at, 15.0, CursorSkin::Dark);
}

pub fn show(ui: &mut Ui, d: &mut Desk) {
    let style = |cursor| EditOp::SetCursor { cursor };
    let def = CursorStyle::default();
    let brand = d.p().brand.primary;
    if !d.p().takes.iter().any(|t| t.telemetry.is_some()) {
        kit::note(ui, t(K::NoPointer));
    }
    tune(d, d.p().cursor.clone(), style, |c| {
        kit::switch(ui, t(K::ShowPointer), &mut c.visible);
    });
    if d.p().cursor.visible {
        let presets = super::palette(d.p());
        tune(d, d.p().cursor.clone(), style, |c| {
            let skins = [
                (CursorSkin::Dark, K::SkinDark),
                (CursorSkin::Light, K::SkinLight),
                (CursorSkin::Dot, K::SkinDot),
            ];
            let now = c.skin;
            kit::grid(ui, 3, 1.75, &skins, |ui, size, (s, name)| {
                let r = kit::tile(ui, size, now == *s, t(*name), |p, r| {
                    arrow(p, r.center() - vec2(8.0, 12.0), 27.0, *s)
                });
                if r.clicked() {
                    c.skin = *s;
                }
            });
            Slide {
                label: t(K::Size),
                range: (0.6, 4.0),
                default: def.size,
                step: 0.1,
                fmt: &|v| format!("{}×", number(v as f64, 1)),
            }
            .show(ui, &mut c.size);
            Slide {
                label: t(K::Smoothing),
                range: (0.0, 1.0),
                default: def.smoothing,
                step: 0.0,
                fmt: &percent,
            }
            .show(ui, &mut c.smoothing);
            Slide {
                label: t(K::Sway),
                range: (0.0, 1.0),
                default: def.sway,
                step: 0.0,
                fmt: &percent,
            }
            .show(ui, &mut c.sway);
            Slide {
                label: t(K::MotionBlur),
                range: (0.0, 1.0),
                default: def.motion_blur,
                step: 0.0,
                fmt: &percent,
            }
            .show(ui, &mut c.motion_blur);
            let mut hide = c.hide_after > 0;
            if kit::switch(ui, t(K::HideIdle), &mut hide).changed() {
                c.hide_after = if hide { 3 * SEC } else { 0 as Us };
            }

            kit::title(ui, t(K::Clicks));
            let effects = [
                (ClickEffect::None, K::AnimNone),
                (ClickEffect::Ripple, K::ClickRipple),
                (ClickEffect::Rings, K::ClickRings),
                (ClickEffect::Burst, K::ClickBurst),
                (ClickEffect::Spotlight, K::ElSpotlight),
            ];
            let color = kit::col(c.click_color.unwrap_or(brand));
            let now = c.click;
            kit::grid(ui, 5, 1.0, &effects, |ui, size, (e, name)| {
                if kit::tile(ui, size, now == *e, t(*name), |p, r| effect(p, r, *e, color)).clicked() {
                    c.click = *e;
                }
            });
            if c.click != ClickEffect::None {
                let mut v = c.click_color.unwrap_or(brand);
                if kit::color_row(ui, t(K::Color), &mut v, &presets) {
                    c.click_color = (v != brand).then_some(v);
                }
            }
            Slide {
                label: t(K::ClickSound),
                range: (0.0, 1.0),
                default: 0.0,
                step: 0.0,
                fmt: &|v| {
                    if v < 0.005 {
                        t(K::Off).into()
                    } else {
                        percent(v)
                    }
                },
            }
            .show(ui, &mut c.click_sound);
        });
    }

    kit::title(ui, t(K::Shortcuts));
    tune(
        d,
        d.p().keys.clone(),
        |keys| EditOp::SetKeys { keys },
        |k| {
            kit::switch_hint(ui, t(K::ShowShortcuts), t(K::ShortcutsHint), &mut k.enabled);
            if !k.enabled {
                return;
            }
            sample(ui);
            Slide {
                label: t(K::Size),
                range: (0.5, 2.5),
                default: 1.0,
                step: 0.05,
                fmt: &percent,
            }
            .show(ui, &mut k.size);
            kit::segments(
                ui,
                t(K::Position),
                &mut k.position,
                &[
                    (CaptionPosition::Top, t(K::PosTop)),
                    (CaptionPosition::Middle, t(K::PosMiddle)),
                    (CaptionPosition::Bottom, t(K::PosBottom)),
                ],
            );
        },
    );
}
fn sample(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 8, Tokens::BG0);
    let mut x = r.center().x - 45.0;
    for (k, w) in [("Ctrl", 46.0), ("K", 28.0)] {
        let q = Rect::from_min_size(pos2(x, r.center().y - 13.0), vec2(w, 26.0));
        p.rect(
            q,
            6,
            Color32::from_white_alpha(28),
            Stroke::new(1.0, Color32::from_white_alpha(60)),
            egui::StrokeKind::Inside,
        );
        p.text(
            q.center(),
            Align2::CENTER_CENTER,
            k,
            semibold(13.0),
            Color32::WHITE,
        );
        x += w + 7.0;
    }
}
