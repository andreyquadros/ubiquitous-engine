//! How the person appears, and where.

use super::portrait::{self, CORAL, VIOLET};
use super::tune;
use crate::editor::auto;
use crate::editor::desk::{Ask, Desk, Sel};
use crate::editor::doc::number;
use crate::editor::geometry::active;
use crate::editor::kit::{self, percent, Slide};
use crate::editor::stage::set_layout;
use crate::editor::text::*;
use crate::icons::regular as ic;
use crate::settings::Settings;
use crate::theme::Tokens;
use crate::widgets::link;
use egui::{vec2, Painter, Rect, Ui};
use takeo_core::geom::Color;
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{TimeRange, Us, SEC};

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

const SHAPES: [(CameraShape, K); 3] = [
    (CameraShape::Circle, K::ShapeRound),
    (CameraShape::Rounded, K::ShapeSquare),
    (CameraShape::Wide, K::ShapeWide),
];
/// Colours that stand out over a lesson, after those of the brand.
const TONES: [(u32, K); 12] = [
    (0xFFFFFF, K::ToneWhite),
    (0x000000, K::ToneBlack),
    (0x9CA3AF, K::ToneGray),
    (0xEF4444, K::ToneRed),
    (0xFB923C, K::ToneOrange),
    (0xFACC15, K::ToneYellow),
    (0x22C55E, K::ToneGreen),
    (0x2DD4BF, K::ToneTeal),
    (0x38BDF8, K::ToneSky),
    (0x3B82F6, K::ToneBlue),
    (0x8B5CF6, K::TonePurple),
    (0xF472B6, K::TonePink),
];
type Tones = Vec<(Option<Color>, &'static str)>;
fn tones(p: &Project) -> Tones {
    let fixed = TONES.map(|(c, name)| (Some(Color::hex(c)), t(name)));
    let mut all: Tones = vec![
        (Some(p.brand.primary), t(K::Tone1)),
        (Some(p.brand.secondary), t(K::Tone2)),
    ];
    all.dedup_by_key(|c| c.0);
    all.retain(|c| fixed.iter().all(|f| f.0 != c.0));
    all.extend(fixed);
    all
}
/// The same with a way to have none, for what may not be there.
fn or_none(none: K, tones: &Tones) -> Tones {
    let mut all = vec![(None, t(none))];
    all.extend(tones);
    all
}

fn change(d: &mut Desk, f: impl FnOnce(&mut CameraStyle)) {
    tune(d, d.p().camera.clone(), |camera| EditOp::SetCamera { camera }, f);
}

pub fn show(ui: &mut Ui, d: &mut Desk, settings: &mut Settings) {
    if !d.p().takes.iter().any(|t| t.camera.is_some()) {
        kit::empty(ui, ic::WEBCAM, t(K::NoCamera), t(K::NoCameraHint));
        return;
    }
    change(d, |c| {
        kit::switch(ui, t(K::ShowCamera), &mut c.enabled);
    });
    if !d.p().camera.enabled {
        return;
    }
    let was = d.p().camera.clone();
    kit::title(ui, t(K::LooksTitle));
    change(d, |c| {
        kit::grid(ui, 4, 1.0, &portrait::ready(), |ui, size, (name, look)| {
            let paint = |p: &Painter, r| portrait::draw(p, r, look);
            if kit::tile(ui, size, portrait::alike(c, look), t(*name), paint).clicked() {
                portrait::dress(c, look);
            }
        });
    });
    // Side by side it takes the shape of its half, and nothing goes around one that fills the video.
    if !matches!(
        was.layout,
        CameraLayout::Corner { .. } | CameraLayout::Free { .. }
    ) {
        kit::note(ui, t(K::LookWhole));
    }
    shape(ui, d);
    let tones = tones(d.p());
    outline(ui, d, &tones);
    shadow(ui, d, &tones);
    place(ui, d);
    let look = CameraStyle {
        layout: was.layout,
        ..d.p().camera.clone()
    };
    if look != was && !d.playing {
        if let Some(t) = in_sight(d) {
            d.show(t);
        }
    }
    face(ui, d);
    talk(ui, d, settings);
    ui.add_space(14.0);
    change(d, |c| {
        kit::switch(ui, t(K::Mirror), &mut c.mirror);
        kit::switch_hint(
            ui,
            t(K::ShrinkOnZoom),
            t(K::ShrinkOnZoomHint),
            &mut c.shrink_on_zoom,
        );
    });
    always(ui, d, settings);
}

/// The nearest moment in which the look is seen, when it is not at the needle. A project opens over a card, and
/// what is clicked there, or where the camera fills the video, would seem to do nothing.
fn in_sight(d: &Desk) -> Option<Us> {
    let (p, map) = (d.p(), d.doc.map());
    // Placed only once: there may be hours to look through.
    let moments = p.camera_spans.iter();
    let moments: Vec<_> = moments.map(|s| (map.resolve(&s.span), s.layout)).collect();
    let alone = p.full_spans.iter().filter(|s| !s.camera);
    let alone: Vec<TimeRange> = alone.flat_map(|s| map.resolve(&s.span)).collect();
    let seen = |t: Us| {
        let here = |r: &TimeRange| r.contains(t);
        let moment = moments.iter().rfind(|m| m.0.iter().any(here));
        let layout = moment.map_or(p.camera.layout, |m| m.1);
        let filmed = map.at(t).is_some_and(|s| {
            let (take, t) = (s.take.as_deref().and_then(|id| p.take(id)), s.to_source(t));
            take.is_some_and(|k| k.camera.is_some() && !k.without_camera().any(|r| r.contains(t)))
        });
        filmed && !matches!(layout, CameraLayout::Full | CameraLayout::Hidden) && !alone.iter().any(here)
    };
    if seen(d.playhead) {
        return None;
    }
    // In its first second and in the last one the camera may be on its way.
    let still = |t: &Us| [t - SEC, *t, t + SEC].into_iter().all(seen);
    (1..=map.duration / SEC)
        .flat_map(|k| [d.playhead + k * SEC, d.playhead - k * SEC])
        .find(still)
}

fn shape(ui: &mut Ui, d: &mut Desk) {
    kit::title(ui, t(K::ShapeTitle));
    change(d, |c| {
        kit::grid(ui, 3, 1.25, &SHAPES, |ui, size, (shape, name)| {
            let look = CameraStyle {
                shape: *shape,
                ..c.clone()
            };
            let paint = |p: &Painter, r| portrait::draw(p, r, &look);
            if kit::tile(ui, size, c.shape == *shape, t(*name), paint).clicked() {
                c.shape = *shape;
            }
        });
        if c.shape == CameraShape::Circle {
            return;
        }
        let plain = CameraStyle {
            corners: None,
            ..c.clone()
        };
        let mut round = c.roundness();
        let corners = Slide {
            label: t(K::Corners),
            range: (0.0, 1.0),
            default: plain.roundness(),
            step: 0.0,
            fmt: &|v| {
                if v < 0.005 {
                    t(K::Straight).into()
                } else {
                    percent(v)
                }
            },
        };
        if corners.show(ui, &mut round).changed() {
            c.corners = Some(round);
        }
    });
}

fn outline(ui: &mut Ui, d: &mut Desk, tones: &Tones) {
    kit::title(ui, t(K::Border));
    change(d, |c| {
        let now = (c.border > 0.0).then_some(c.border_color);
        let (name, other) = (t(K::Border), t(K::ToneOther));
        match kit::swatches(ui, name, other, now, &or_none(K::NoBorder, tones)) {
            Some(Some(color)) => {
                c.border_color = color;
                if c.border <= 0.0 {
                    c.border = CameraStyle::OUTLINE;
                }
            }
            Some(None) => (c.border, c.border_color_to) = (0.0, None),
            None => {}
        }
        const THICKEST: f32 = 0.03;
        Slide {
            label: t(K::Thickness),
            range: (0.0, THICKEST),
            default: CameraStyle::OUTLINE,
            step: 0.0,
            fmt: &|v| percent(v / THICKEST),
        }
        .show(ui, &mut c.border);
        if c.border <= 0.0 {
            return;
        }
        let mut two = c.border_color_to.is_some();
        if kit::switch(ui, t(K::TwoColors), &mut two).changed() {
            let other = if c.border_color == VIOLET { CORAL } else { VIOLET };
            c.border_color_to = two.then_some(other);
        }
        if c.border_color_to.is_some() {
            let other = t(K::ToneOther);
            if let Some(to) = kit::swatches(ui, t(K::ColorTo), other, c.border_color_to, tones) {
                c.border_color_to = to;
            }
        }
    });
}

fn shadow(ui: &mut Ui, d: &mut Desk, tones: &Tones) {
    kit::title(ui, t(K::Shadow));
    let usual = CameraStyle::default().shadow;
    change(d, |c| {
        let now = (c.shadow > 0.0).then_some(c.shadow_color);
        let (name, other) = (t(K::Shadow), t(K::ToneOther));
        match kit::swatches(ui, name, other, now, &or_none(K::NoShadow, tones)) {
            Some(Some(color)) => {
                c.shadow_color = color;
                if c.shadow <= 0.0 {
                    c.shadow = usual;
                }
            }
            Some(None) => c.shadow = 0.0,
            None => {}
        }
        Slide {
            label: t(K::Intensity),
            range: (0.0, 1.0),
            default: usual,
            step: 0.0,
            fmt: &percent,
        }
        .show(ui, &mut c.shadow);
    });
    kit::note(ui, t(K::GlowHint));
}

fn place(ui: &mut Ui, d: &mut Desk) {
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
    let def = CameraStyle::default();
    change(d, |c| {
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
    });
}

fn face(ui: &mut Ui, d: &mut Desk) {
    kit::title(ui, t(K::FaceTitle));
    change(d, |c| {
        kit::switch_hint(ui, t(K::CenterFace), t(K::CenterFaceHint), &mut c.center_face);
        Slide {
            label: t(K::Closeness),
            range: (1.0, 2.5),
            default: 1.0,
            step: 0.0,
            fmt: &|v| format!("{}×", number(v as f64, 1)),
        }
        .show(ui, &mut c.zoom);
    });
    if !d.p().camera.center_face {
        return;
    }
    let p = d.doc.p().clone();
    let mut faces = p.takes.iter().filter(|t| t.camera.is_some()).map(|t| &t.faces);
    if faces.clone().any(|f| f.is_none()) {
        if d.looking {
            kit::note(ui, t(K::FindingFace));
        } else if kit::wide(ui, t(K::FindFace)).clicked() {
            d.ask = Some(Ask::Face);
        }
    } else if faces.all(|f| f.as_ref().is_some_and(|f| f.is_empty())) {
        kit::note(ui, t(K::NoFace));
    }
}

/// The part of the automatic edit that gives the screen to the person, alone.
fn talk(ui: &mut Ui, d: &mut Desk, settings: &mut Settings) {
    // Who already takes the whole video, or is not in it, has nowhere to come from.
    let layout = d.p().camera.layout;
    if matches!(layout, CameraLayout::Full | CameraLayout::Hidden) {
        return;
    }
    kit::title(ui, t(K::LayoutFull));
    auto::stillness(ui, &mut settings.auto.talk_after);
    if kit::automatic(ui, t(K::TalkCut)).clicked() {
        d.ask = Some(Ask::Talk);
    }
    kit::note(ui, t(K::TalkHint));
}

/// The look of this camera as that of the next recordings.
fn always(ui: &mut Ui, d: &mut Desk, settings: &mut Settings) {
    let now = &d.p().camera;
    // Where it is comes with it: they would all start without the lesson, or without the person.
    if matches!(now.layout, CameraLayout::Full | CameraLayout::Hidden) {
        return;
    }
    ui.add_space(8.0);
    if settings.camera.as_ref() == Some(now) {
        kit::note(ui, t(K::AlwaysLookOn));
        if link(ui, t(K::AlwaysLookOff)).clicked() {
            settings.camera = None;
        }
    } else if link(ui, t(K::AlwaysLook))
        .on_hover_text(t(K::AlwaysLookHint))
        .clicked()
    {
        settings.camera = Some(now.clone());
        d.say(t(K::AlwaysLookOn), false);
    }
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
