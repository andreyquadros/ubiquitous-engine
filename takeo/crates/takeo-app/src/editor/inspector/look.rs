//! Format, background and frame.

use super::tune;
use crate::editor::desk::{Ask, Desk};
use crate::editor::engine::Engine;
use crate::editor::kit::{self, percent, Slide};
use crate::editor::text::*;
use crate::i18n::lang;
use crate::icons::regular as ic;
use crate::said::said;
use crate::theme::Tokens;
use egui::epaint::RectShape;
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, FontId, Id, Painter, Pos2, Rect, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui,
};
use std::path::Path;
use takeo_core::geom::Color;
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_scenery::{Category, Scenery};

pub const ASPECTS: [(Aspect, &str); 6] = [
    (Aspect::Wide, "16:9"),
    (Aspect::Vertical, "9:16"),
    (Aspect::Square, "1:1"),
    (Aspect::Portrait, "4:5"),
    (Aspect::Classic, "4:3"),
    (Aspect::Source, ""),
];
fn ratio(a: Aspect) -> f32 {
    match a {
        Aspect::Wide => 16.0 / 9.0,
        Aspect::Vertical => 9.0 / 16.0,
        Aspect::Square => 1.0,
        Aspect::Portrait => 0.8,
        Aspect::Classic => 4.0 / 3.0,
        Aspect::Source => 1.6,
    }
}
/// A wide recording on an upright video only works when it fills the picture and follows the pointer.
pub fn set_aspect(d: &mut Desk, a: Aspect) {
    let mut canvas = d.p().canvas.clone();
    let upright = |a| matches!(a, Aspect::Vertical | Aspect::Portrait);
    if upright(a) != upright(canvas.aspect) {
        canvas.fit = if upright(a) {
            ScreenFit::SmartCrop
        } else {
            ScreenFit::Contain
        };
    }
    canvas.aspect = a;
    if canvas != d.p().canvas {
        d.doc.op(EditOp::SetCanvas { canvas });
    }
}

fn mesh(c: [u32; 4]) -> Background {
    Background::Mesh {
        colors: c.map(Color::hex).to_vec(),
        speed: 1.0,
    }
}
fn slope(a: u32, b: u32, angle: f32) -> Background {
    Background::Gradient {
        from: Color::hex(a),
        to: Color::hex(b),
        angle,
    }
}
/// Chosen by eye next to light and dark recordings.
fn presets() -> Vec<(K, Background)> {
    vec![
        (K::BgTakeo, Background::default()),
        (K::BgAurora, mesh([0x0B2B3C, 0x1FA67A, 0x3B6FE0, 0x06121F])),
        (K::BgDusk, mesh([0x2A1140, 0xE0568B, 0xFFB26B, 0x140A2B])),
        (K::BgOcean, mesh([0x0A2A66, 0x2F9BFF, 0x7CE0FF, 0x07163A])),
        (K::BgPeach, mesh([0xFFD9C2, 0xFFB4A2, 0xF6E7FF, 0xFFE9D6])),
        (K::BgMist, mesh([0xDDE5F2, 0xC4D2F5, 0xF3EAF7, 0xE9EEF7])),
        (K::BgIndigo, slope(0x3A45C4, 0x14183F, 60.0)),
        (K::BgCoral, slope(0xFF8A5C, 0xE8412B, 45.0)),
        (K::BgForest, slope(0x1E7A5C, 0x0B2A2B, 70.0)),
        (K::BgPaper, slope(0xF7F7FB, 0xE3E6F0, 90.0)),
        (
            K::BgInk,
            Background::Solid {
                color: Color::hex(0x0D1022),
            },
        ),
        (
            K::BgBlur,
            Background::BlurredScreen {
                blur: 0.06,
                dim: 0.35,
            },
        ),
    ]
}
pub fn sample(p: &egui::Painter, r: Rect, b: &Background) {
    match b {
        Background::Solid { color } => {
            p.rect_filled(r, 8, kit::col(*color));
        }
        Background::Gradient { from, to, angle } => {
            kit::gradient(p, r, kit::col(*from), kit::col(*to), *angle)
        }
        Background::Mesh { colors, .. } => kit::blobs(p, r, colors),
        Background::Image { .. } => {
            p.rect_filled(r, 8, Tokens::BG3);
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                ic::IMAGE,
                FontId::proportional(20.0),
                Tokens::TEXT2,
            );
        }
        Background::BlurredScreen { .. } => {
            // A window over its own blurred self.
            kit::blobs(p, r, &[0x3C4466, 0x6A78B8, 0x9AA6D8, 0x262B47].map(Color::hex));
            let w = Rect::from_center_size(r.center(), r.size() * vec2(0.56, 0.56));
            p.rect_filled(w, 3, Color32::from_rgb(0xE8, 0xEB, 0xF7));
            p.rect_filled(
                Rect::from_min_size(w.min, vec2(w.width(), 4.0)),
                2,
                Color32::from_rgb(0xB9, 0xC1, 0xE0),
            );
        }
    }
}

/// The landscapes of one category at a time: the one that the person looks at, or that of the landscape in use when
/// this changes (another project, an undo, the assistant). Returns the path of the one that was clicked.
fn landscapes(ui: &mut Ui, now: &str) -> Option<String> {
    let id = Id::unique("landscapes");
    let used = takeo_scenery::from_path(now);
    let slug = used.map_or("", |s| s.slug);
    let (before, mut shown) = ui.data(|d| d.get_temp(id)).unwrap_or(("", Category::Mountains));
    if let Some(s) = used.filter(|_| slug != before) {
        shown = s.category;
    }
    let options: Vec<_> = takeo_scenery::categories()
        .map(|c| (c[0].category, c[0].category.name()[lang() as usize]))
        .collect();
    kit::segments(ui, t(K::Landscapes), &mut shown, &options);
    ui.data_mut(|d| d.insert_temp(id, (slug, shown)));
    let some = takeo_scenery::categories().find(|c| c[0].category == shown);
    let mut pick = None;
    kit::grid(ui, 2, 16.0 / 9.0, some.unwrap_or_default(), |ui, size, s| {
        let name = s.name[lang() as usize];
        if kit::thumb(ui, size, slug == s.slug, name, |p, r| thumbnail(p, r, s)).clicked() {
            pick = Some(s.path());
        }
    });
    pick
}
/// Made once, for the size it is seen at.
fn thumbnail(p: &Painter, r: Rect, s: &Scenery) {
    let ctx = p.ctx();
    let [w, h] = [r.width(), r.height()].map(|v| (v * ctx.pixels_per_point()).round() as u32);
    let id = Id::unique(("landscape", s.slug, w));
    let known: Option<TextureHandle> = ctx.data(|d| d.get_temp(id));
    let texture = known.unwrap_or_else(|| {
        let img = image::load_from_memory(s.thumb).unwrap_or_default();
        let img = img
            .resize_exact(w, h, image::imageops::FilterType::Triangle)
            .into_rgb8();
        let img = ColorImage::from_rgb([w as usize, h as usize], &img);
        let texture = ctx.load_texture(s.slug, img, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    p.add(RectShape::filled(r, 8, Color32::WHITE).with_texture(texture.id(), whole));
}

/// Offers the background of this video to the next recordings.
fn always(ui: &mut Ui, d: &mut Desk, engine: &dyn Engine, always: &mut Option<Background>) {
    let now = d.p().canvas.background.clone();
    // They already start with this one.
    if always.is_none() && now == Background::default() {
        return;
    }
    // Each one has its own copy of a picture of the person, with the same name.
    let named = |b: &Background| match b {
        Background::Image { path, .. } => {
            let name = Path::new(path).file_name().unwrap_or_default();
            b.picture(name.to_string_lossy().into_owned())
        }
        _ => b.clone(),
    };
    let mut on = always.as_ref().map(named) == Some(named(&now));
    if !kit::switch_hint(ui, t(K::BgAlways), t(K::BgAlwaysHint), &mut on).changed() {
        return;
    }
    let mut new = on.then_some(now);
    if let Some(Background::Image { path, .. }) = &mut new {
        if !path.starts_with(takeo_scenery::PREFIX) {
            match engine.keep(&d.doc.dir.resolve(path)) {
                Ok(kept) => *path = kept.to_string_lossy().into_owned(),
                Err(e) => return d.complain(said(&e)),
            }
        }
    }
    *always = new;
}

pub fn show(ui: &mut Ui, d: &mut Desk, engine: &dyn Engine, default: &mut Option<Background>) {
    kit::title(ui, t(K::Format));
    let now = d.p().canvas.clone();
    let mut chosen = None;
    kit::grid(ui, 6, 0.86, &ASPECTS, |ui, size, (a, name)| {
        let name = if *a == Aspect::Source {
            t(K::AspectSource)
        } else {
            name
        };
        let r = kit::tile(ui, size, now.aspect == *a, name, |p, r| {
            let side = r.width() * 0.58;
            let k = ratio(*a);
            let s = if k >= 1.0 {
                vec2(side, side / k)
            } else {
                vec2(side * k, side)
            };
            p.rect_stroke(
                Rect::from_center_size(r.center(), s),
                2,
                Stroke::new(1.5, Tokens::TEXT2),
                StrokeKind::Middle,
            );
        });
        if r.clicked() {
            chosen = Some(*a);
        }
    });
    if let Some(a) = chosen {
        set_aspect(d, a);
    }
    let canvas = |canvas| EditOp::SetCanvas { canvas };
    tune(d, d.p().canvas.clone(), canvas, |c| {
        kit::segments(
            ui,
            t(K::FitLabel),
            &mut c.fit,
            &[
                (ScreenFit::Contain, t(K::FitContain)),
                (ScreenFit::SmartCrop, t(K::FitFollow)),
            ],
        );
    });
    if d.p().canvas.fit == ScreenFit::SmartCrop {
        kit::note(ui, t(K::FitFollowHint));
    }

    kit::title(ui, t(K::Background));
    let bg = d.p().canvas.background.clone();
    let mut pick: Option<Background> = None;
    kit::caption(ui, t(K::Landscapes));
    let path = match &bg {
        Background::Image { path, .. } => path,
        _ => "",
    };
    if let Some(path) = landscapes(ui, path) {
        pick = Some(bg.picture(path));
    }
    kit::caption(ui, t(K::Colors));
    let presets = presets();
    kit::grid(ui, 4, 1.45, &presets, |ui, size, (name, b)| {
        let on = match (b, &bg) {
            (Background::BlurredScreen { .. }, Background::BlurredScreen { .. }) => true,
            (Background::Mesh { colors: a, .. }, Background::Mesh { colors: b, .. }) => a == b,
            (a, b) => a == b,
        };
        if kit::thumb(ui, size, on, t(*name), |p, r| sample(p, r, b)).clicked() {
            pick = Some(b.clone());
        }
    });
    if let Some(background) = pick {
        tune(d, d.p().canvas.clone(), canvas, |c| c.set_background(background));
        d.doc.seal();
    }
    if kit::wide(ui, &format!("{}  {}", ic::IMAGE, t(K::BgImage))).clicked() {
        d.ask = Some(Ask::PickBackground);
    }
    egui::CollapsingHeader::new(t(K::Adjust))
        .id_salt("background")
        .show_unindented(ui, |ui| background(ui, d));
    always(ui, d, engine, default);

    // Smart crop fills the picture: there is no window to frame.
    if d.p().canvas.fit == ScreenFit::Contain {
        kit::title(ui, t(K::FrameTitle));
        let def = Canvas::default();
        tune(d, d.p().canvas.clone(), canvas, |c| {
            Slide {
                label: t(K::Padding),
                range: (0.0, 0.25),
                default: def.padding,
                step: 0.0,
                fmt: &|v| percent(v / 0.25),
            }
            .show(ui, &mut c.padding);
            Slide {
                label: t(K::Corners),
                range: (0.0, 0.08),
                default: def.radius,
                step: 0.0,
                fmt: &|v| percent(v / 0.08),
            }
            .show(ui, &mut c.radius);
            Slide {
                label: t(K::Shadow),
                range: (0.0, 1.0),
                default: def.shadow,
                step: 0.0,
                fmt: &percent,
            }
            .show(ui, &mut c.shadow);
            ui.add_space(4.0);
            let frames = [
                (WindowFrame::None, K::FrameNone),
                (WindowFrame::MacDark, K::FrameDark),
                (WindowFrame::MacLight, K::FrameLight),
                (WindowFrame::Browser, K::FrameBrowser),
            ];
            let now = c.frame;
            kit::grid(ui, 4, 1.35, &frames, |ui, size, (f, name)| {
                if kit::tile(ui, size, now == *f, t(*name), |p, r| window(p, r, *f)).clicked() {
                    c.frame = *f;
                }
            });
        });
    }
}

fn background(ui: &mut Ui, d: &mut Desk) {
    let presets = super::palette(d.p());
    tune(
        d,
        d.p().canvas.clone(),
        |canvas| EditOp::SetCanvas { canvas },
        |c| match &mut c.background {
            Background::Solid { color } => {
                kit::color_row(ui, t(K::Color), color, &presets);
            }
            Background::Gradient { from, to, angle } => {
                kit::color_row(ui, t(K::ColorFrom), from, &presets);
                kit::color_row(ui, t(K::ColorTo), to, &presets);
                Slide {
                    label: t(K::Direction),
                    range: (0.0, 360.0),
                    default: 45.0,
                    step: 5.0,
                    fmt: &|v| format!("{v:.0}°"),
                }
                .show(ui, angle);
            }
            Background::Mesh { colors, speed } => {
                for (i, c) in colors.iter_mut().enumerate() {
                    kit::color_row(ui, &tf(K::ColorN, &[("n", &(i + 1))]), c, &[]);
                }
                Slide {
                    label: t(K::Movement),
                    range: (0.0, 3.0),
                    default: 1.0,
                    step: 0.0,
                    fmt: &|v| percent(v),
                }
                .show(ui, speed);
            }
            Background::Image { blur, dim, .. } => {
                Slide {
                    label: t(K::Blur),
                    range: (0.0, 0.3),
                    default: 0.0,
                    step: 0.0,
                    fmt: &|v| percent(v / 0.3),
                }
                .show(ui, blur);
                Slide {
                    label: t(K::Darken),
                    range: (0.0, 0.6),
                    default: 0.0,
                    step: 0.0,
                    fmt: &percent,
                }
                .show(ui, dim);
            }
            Background::BlurredScreen { blur, dim } => {
                Slide {
                    label: t(K::Blur),
                    range: (0.0, 0.1),
                    default: 0.06,
                    step: 0.0,
                    fmt: &|v| percent(v * 10.0),
                }
                .show(ui, blur);
                Slide {
                    label: t(K::Darken),
                    range: (0.0, 1.0),
                    default: 0.35,
                    step: 0.0,
                    fmt: &percent,
                }
                .show(ui, dim);
            }
        },
    );
}

fn window(p: &egui::Painter, r: Rect, f: WindowFrame) {
    let w = Rect::from_center_size(r.center() + vec2(0.0, 1.0), r.size() * vec2(0.68, 0.62));
    let (body, bar) = match f {
        WindowFrame::MacDark => (Tokens::BG4, Color32::from_rgb(0x4B, 0x52, 0x80)),
        WindowFrame::MacLight | WindowFrame::Browser => (
            Color32::from_rgb(0xC9, 0xCE, 0xE4),
            Color32::from_rgb(0xF1, 0xF2, 0xFA),
        ),
        WindowFrame::None => (Tokens::BG4, Tokens::BG4),
    };
    p.rect_filled(w, 3, body);
    if f == WindowFrame::None {
        return;
    }
    let h = if f == WindowFrame::Browser { 11.0 } else { 7.0 };
    let top = Rect::from_min_size(w.min, vec2(w.width(), h));
    p.rect_filled(
        top,
        egui::CornerRadius {
            nw: 3,
            ne: 3,
            sw: 0,
            se: 0,
        },
        bar,
    );
    for i in 0..3 {
        let c = [0xFF5F57, 0xFEBC2E, 0x28C840][i];
        p.circle_filled(
            pos2(w.left() + 5.0 + i as f32 * 4.0, w.top() + 3.6),
            1.3,
            kit::col(Color::hex(c)),
        );
    }
    if f == WindowFrame::Browser {
        p.rect_filled(
            Rect::from_min_size(w.min + vec2(18.0, 5.5), vec2(w.width() - 24.0, 3.5)),
            2,
            body,
        );
    }
}
