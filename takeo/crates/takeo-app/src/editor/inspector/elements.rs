//! Texts, marks and everything else that goes over the picture.

use super::{choose, highlight, palette, ENTRANCES};
use crate::editor::add;
use crate::editor::desk::{Ask, Desk};
use crate::editor::doc::{length, number};
use crate::editor::kit::{self, percent, Field, Slide};
use crate::editor::stage::text_field;
use crate::editor::text::*;
use crate::icons::regular as ic;
use crate::theme::Tokens;
use egui::{Id as UiId, RichText, Ui};
use takeo_core::geom::Color;
use takeo_core::ink::BoardStyle;
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{Us, SEC};

pub const FONTS: [(FontFamily, &str); 3] = [
    (FontFamily::Inter, "Inter"),
    (FontFamily::Sora, "Sora"),
    (FontFamily::JetbrainsMono, "JetBrains Mono"),
];

pub fn needs_ai(ui: &mut Ui, d: &mut Desk, why: &str) {
    kit::note(ui, why);
    if kit::wide(ui, t(K::OpenSettings)).clicked() {
        d.ask = Some(Ask::OpenAiSettings);
    }
}

pub fn show(ui: &mut Ui, d: &mut Desk, ai: bool) {
    if d.p().clips.is_empty() {
        kit::empty(ui, ic::TEXTBOX, t(K::EmptyTrack), t(K::EmptyTrackHint));
        return;
    }
    kit::note(ui, t(K::ElementsHint));
    ui.add_space(4.0);
    add::tiles(ui, d);

    kit::title(ui, t(K::MotionTitle));
    if !ai {
        needs_ai(ui, d, t(K::MotionNeedsAi));
        return;
    }
    let id = UiId::unique("motion-prompt");
    let mut text: String = ui.data(|m| m.get_temp(id)).unwrap_or_default();
    ui.add(
        egui::TextEdit::multiline(&mut text)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10, 7))
            .hint_text(RichText::new(t(K::MotionHint)).color(Tokens::TEXT3)),
    )
    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, t(K::MotionTitle)));
    let ready = !text.trim().is_empty();
    ui.add_enabled_ui(ready, |ui| {
        if kit::wide(ui, &format!("{}  {}", ic::SPARKLE, t(K::MotionCreate))).clicked() {
            d.ask = Some(Ask::Motion(text.trim().to_owned()));
            text.clear();
        }
    });
    ui.data_mut(|m| m.insert_temp(id, text));
}

pub(super) fn color(ui: &mut Ui, v: &mut Option<Color>, brand: Color, presets: &[Color]) {
    let mut c = v.unwrap_or(brand);
    if kit::color_row(ui, t(K::Color), &mut c, presets) {
        *v = (c != brand).then_some(c);
    }
}
fn width(ui: &mut Ui, v: &mut f32) {
    Slide {
        label: t(K::Thickness),
        range: (0.002, 0.03),
        default: 0.006,
        step: 0.0,
        fmt: &|v| percent(v / 0.03),
    }
    .show(ui, v);
}

pub fn one(ui: &mut Ui, d: &mut Desk, id: &Id) {
    let Some(was) = d.p().overlays.iter().find(|o| o.id == *id).cloned() else {
        return;
    };
    let mut o = was.clone();
    let brand = d.p().brand.primary;
    let presets = palette(d.p());
    let mut ask = None;
    let field = |name: &str, label, rows| Field {
        id: UiId::unique((name.to_owned(), id)),
        label,
        hint: "",
        rows,
    };
    let main = |label, rows| Field {
        id: text_field(),
        label,
        hint: "",
        rows,
    };
    match &mut o.kind {
        OverlayKind::Text { text, style, .. } => {
            if let Some(s) = main(t(K::ElText), 3).show(ui, text) {
                *text = s;
            }
            Slide {
                label: t(K::Size),
                range: (0.02, 0.2),
                default: TextStyle::default().size,
                step: 0.0,
                fmt: &|v| percent(v / TextStyle::default().size),
            }
            .show(ui, &mut style.size);
            choose(ui, t(K::Font), &mut style.font, &FONTS);
            let mut heavy = style.weight >= 600;
            if kit::switch(ui, t(K::Bold), &mut heavy).changed() {
                style.weight = if heavy { 700 } else { 400 };
            }
            kit::segments(
                ui,
                t(K::AlignLabel),
                &mut style.align,
                &[
                    (Align::Left, t(K::AlignLeft)),
                    (Align::Center, t(K::AlignCenter)),
                    (Align::Right, t(K::AlignRight)),
                ],
            );
            color(ui, &mut style.color, d.p().brand.text, &presets);
            let mut boxed = style.background.is_some();
            if kit::switch(ui, t(K::BoxBehind), &mut boxed).changed() {
                style.background = boxed.then(|| Color::hex(0x12152D).alpha(0.85));
            }
            if let Some(b) = &mut style.background {
                kit::color_row(ui, t(K::BoxColor), b, &presets);
            }
        }
        OverlayKind::LowerThird {
            title,
            subtitle,
            right,
        } => {
            if let Some(s) = main(t(K::Name), 1).labelled(ui, title) {
                *title = s;
            }
            if let Some(s) = field("role", t(K::Role), 1).labelled(ui, subtitle) {
                *subtitle = s;
            }
            ui.add_space(4.0);
            kit::segments(
                ui,
                t(K::SideLabel),
                right,
                &[(false, t(K::AlignLeft)), (true, t(K::AlignRight))],
            );
        }
        OverlayKind::Callout { text, .. } => {
            if let Some(s) = main(t(K::ElText), 2).show(ui, text) {
                *text = s;
            }
            kit::note(ui, t(K::CalloutHint));
        }
        OverlayKind::Arrow {
            color: c, width: w, ..
        } => {
            color(ui, c, brand, &presets);
            width(ui, w);
        }
        OverlayKind::Outline {
            color: c,
            width: w,
            ellipse,
            ..
        } => {
            kit::segments(
                ui,
                t(K::ShapeTitle),
                ellipse,
                &[(false, t(K::ToolRect)), (true, t(K::ToolEllipse))],
            );
            color(ui, c, brand, &presets);
            width(ui, w);
        }
        OverlayKind::Spotlight { dim, .. } => {
            Slide {
                label: t(K::Darken),
                range: (0.1, 0.95),
                default: 0.6,
                step: 0.0,
                fmt: &percent,
            }
            .show(ui, dim);
        }
        OverlayKind::Redact { mode, .. } => {
            kit::note(ui, t(K::RedactHint));
            kit::segments(
                ui,
                t(K::ElRedact),
                mode,
                &[
                    (RedactMode::Blur, t(K::RedactBlur)),
                    (RedactMode::Pixelate, t(K::RedactPixel)),
                    (RedactMode::Solid, t(K::RedactSolid)),
                ],
            );
            // Blurred text can sometimes be read back.
            if *mode != RedactMode::Solid {
                kit::note(ui, t(K::RedactWarning));
            }
        }
        OverlayKind::Image { path, radius, .. } => {
            kit::row(ui, t(K::File), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(path.rsplit('/').next().unwrap_or(path)).color(Tokens::TEXT2),
                    )
                    .truncate(),
                )
            });
            if kit::wide(ui, t(K::ReplaceImage)).clicked() {
                ask = Some(Ask::ReplaceImage(id.clone()));
            }
            Slide {
                label: t(K::Corners),
                range: (0.0, 0.1),
                default: 0.0,
                step: 0.0,
                fmt: &|v| percent(v * 10.0),
            }
            .show(ui, radius);
        }
        OverlayKind::Step { number, .. } => {
            kit::row(ui, t(K::NumberLabel), |ui| {
                ui.add(egui::DragValue::new(number).range(0..=99))
                    .widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::SpinButton, true, t(K::NumberLabel))
                    });
            });
        }
        OverlayKind::ProgressBar { top, color: c } => {
            kit::segments(
                ui,
                t(K::Position),
                top,
                &[(true, t(K::PosTop)), (false, t(K::PosBottom))],
            );
            color(ui, c, brand, &presets);
        }
        OverlayKind::Ink { strokes } => {
            kit::note(ui, t(K::InkHint));
            let mut c = strokes.last().map_or(brand, |s| s.color);
            if kit::color_row(ui, t(K::Color), &mut c, &presets) {
                strokes.iter_mut().for_each(|s| s.color = c);
            }
            let now = strokes.last().map_or(0.007, |s| s.width);
            let mut w = now;
            width(ui, &mut w);
            if w != now {
                strokes.iter_mut().for_each(|s| s.width = w);
            }
        }
        OverlayKind::Board { style } => {
            kit::note(ui, t(K::BoardHint));
            kit::segments(
                ui,
                t(K::ElBoard),
                style,
                &[
                    (BoardStyle::White, t(K::BoardWhite)),
                    (BoardStyle::Grid, t(K::BoardGrid)),
                    (BoardStyle::Black, t(K::BoardBlack)),
                ],
            );
            if kit::wide(ui, &format!("{}  {}", ic::PEN_NIB, t(K::DrawOnBoard))).clicked() {
                ask = Some(Ask::Pen);
            }
        }
        OverlayKind::Motion { .. } => kit::note(ui, t(K::MotionNote)),
        OverlayKind::Highlight(h) => highlight::show(ui, h, id, brand, &presets),
    }

    let entrance = !matches!(
        o.kind,
        OverlayKind::Ink { .. }
            | OverlayKind::Redact { .. }
            | OverlayKind::ProgressBar { .. }
            | OverlayKind::Highlight(_)
    );
    if entrance {
        kit::title(ui, t(K::Entrance));
        let lines = matches!(
            o.kind,
            OverlayKind::Arrow { .. }
                | OverlayKind::Outline { .. }
                | OverlayKind::Text { .. }
                | OverlayKind::Callout { .. }
        );
        let names: Vec<(AnimationKind, &str)> = ENTRANCES
            .iter()
            .filter(|(k, _)| *k != AnimationKind::Draw || lines)
            .map(|(k, n)| (*k, t(*n)))
            .collect();
        choose(ui, t(K::Appears), &mut o.enter.kind, &names);
        let mut out = names.clone();
        out.retain(|n| n.0 != AnimationKind::Draw);
        choose(ui, t(K::Leaves), &mut o.exit.kind, &out);
    }
    if !matches!(o.kind, OverlayKind::Redact { .. }) {
        kit::title(ui, t(K::OnVideo));
        // Its movement is its own, with the time of each word: there is only having it or not.
        let mut moves = o.enter.kind != AnimationKind::None;
        let own = matches!(o.kind, OverlayKind::Highlight(_));
        if own && kit::switch(ui, t(K::HlMoves), &mut moves).changed() {
            (o.enter.kind, o.exit.kind) = match moves {
                true => (AnimationKind::Rise, AnimationKind::Fade),
                false => (AnimationKind::None, AnimationKind::None),
            };
        }
        Slide {
            label: t(K::Opacity),
            range: (0.05, 1.0),
            default: 1.0,
            step: 0.0,
            fmt: &percent,
        }
        .show(ui, &mut o.opacity);
    }
    // Moving between spaces would make it jump: only what has no place of its own may.
    let len: Us = d.doc.map().shown(&o).iter().map(|r| r.len()).sum();
    kit::note(ui, &tf(K::Lasts, &[("n", &length(len))]));
    if len > 0 && len < SEC / 2 {
        kit::note(ui, &tf(K::TooShort, &[("n", &number(0.5, 1))]));
    }
    if o != was {
        // What is written in one field is one step to undo, and what is written in the next one is another.
        let key = format!("panel {:?}", ui.memory(|m| m.focused()));
        d.doc
            .edit(&[EditOp::PutOverlay { overlay: Box::new(o) }], Some(&key));
    }
    if ask.is_some() {
        d.ask = ask;
    }
}
