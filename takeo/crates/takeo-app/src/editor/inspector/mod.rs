//! The panel on the right: what is selected or, with nothing selected, one page of the whole video's settings.

mod brand;
mod camera;
mod captions;
mod clip;
mod elements;
mod highlight;
mod look;
mod pointer;
pub mod portrait;
mod publish;
mod sound;
mod zoom;

pub use captions::lang_name;
pub use look::{set_aspect, ASPECTS};
pub use publish::publish_text;
pub use sound::put_music;

use super::desk::{Desk, Sel, Tab};
use super::engine::Engine;
use super::kit;
use super::text::*;
use super::timeline::{layout_label, music_label, overlay_icon, overlay_label};
use crate::icons::regular as ic;
use crate::settings::Settings;
use crate::theme::{semibold, Tokens};
use crate::widgets::icon_button;
use egui::{vec2, Align, Align2, FontId, Frame, Layout, Margin, Rect, RichText, Role, Sense, Ui, WidgetInfo};
use takeo_core::model::*;
use takeo_core::ops::EditOp;

pub const WIDTH: f32 = 330.0;
const RAIL: f32 = 62.0;

const TABS: [(Tab, &str, K); 9] = [
    (Tab::Look, ic::PAINT_BRUSH, K::TabLook),
    (Tab::Zoom, ic::MAGNIFYING_GLASS_PLUS, K::ElZoom),
    (Tab::Camera, ic::USER_RECTANGLE, K::LaneCamera),
    (Tab::Pointer, ic::CURSOR_CLICK, K::TabPointer),
    (Tab::Captions, ic::SUBTITLES, K::LaneCaptions),
    (Tab::Elements, ic::TEXTBOX, K::LaneElements),
    (Tab::Sound, ic::WAVEFORM, K::TabSound),
    (Tab::Brand, ic::PALETTE, K::TabBrand),
    (Tab::Publish, ic::TAG, K::TabPublish),
];

/// Runs controls over a copy of a part of the project and turns what changed into one edit.
pub(super) fn tune<T: Clone + PartialEq>(
    d: &mut Desk,
    now: T,
    op: impl FnOnce(T) -> EditOp,
    f: impl FnOnce(&mut T),
) {
    let mut new = now.clone();
    f(&mut new);
    if new != now {
        d.doc.edit(&[op(new)], Some("panel"));
    }
}

/// `ai`: whether there is an assistant to ask things of.
pub fn show(ui: &mut Ui, d: &mut Desk, ai: bool, engine: &dyn Engine, settings: &mut Settings) {
    let area = ui.available_rect_before_wrap();
    let rail = Rect::from_min_max(egui::pos2(area.right() - RAIL, area.top()), area.max);
    let body = Rect::from_min_max(area.min, egui::pos2(rail.left(), area.bottom()));
    ui.painter()
        .rect_filled(rail, 0.0, Tokens::BG0.lerp_to_gamma(Tokens::BG1, 0.5));
    let mut r = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rail)
            .layout(Layout::top_down(Align::Center)),
    );
    tabs(&mut r, d);
    let mut b = ui.new_child(egui::UiBuilder::new().max_rect(body));
    b.set_clip_rect(body.intersect(ui.clip_rect()));
    header(&mut b, d);
    egui::ScrollArea::vertical()
        .id_salt(("inspector", d.tab as u8, d.sel.id()))
        .auto_shrink(false)
        .show(&mut b, |ui| {
            Frame::new()
                .inner_margin(Margin {
                    left: 16,
                    right: 14,
                    top: 0,
                    bottom: 28,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 7.0;
                    page(ui, d, ai, engine, settings);
                });
        });
    ui.advance_cursor_after_rect(area);
}

fn tabs(ui: &mut Ui, d: &mut Desk) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(6.0);
    let h = ((ui.available_height() - 6.0) / TABS.len() as f32).clamp(35.0, 56.0);
    egui::ScrollArea::vertical()
        .id_salt("tabs")
        .auto_shrink(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            for (tab, icon, name) in TABS {
                let (r, resp) = ui.allocate_exact_size(vec2(RAIL, h), Sense::click());
                let on = d.tab == tab && !matches!(d.sel, Sel::Clip(_) | Sel::Cut { .. });
                resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, t(name)));
                let q = r.shrink2(vec2(5.0, 2.0));
                if on {
                    ui.painter().rect_filled(q, 8, Tokens::BG3);
                } else if resp.hovered() {
                    ui.painter().rect_filled(q, 8, Tokens::BG2);
                }
                let c = if on { Tokens::TEXT } else { Tokens::TEXT2 };
                let tall = h > 46.0;
                ui.painter().text(
                    q.center() - vec2(0.0, if tall { 8.0 } else { 7.0 }),
                    Align2::CENTER_CENTER,
                    icon,
                    FontId::proportional(if tall { 19.0 } else { 16.0 }),
                    c,
                );
                kit::elided(
                    ui.painter(),
                    (
                        q.center() + vec2(0.0, if tall { 13.0 } else { 9.5 }),
                        Align2::CENTER_CENTER,
                    ),
                    t(name),
                    FontId::proportional(10.0),
                    c,
                    RAIL - 4.0,
                );
                kit::focus_ring(ui, q.shrink(1.0), &resp);
                if resp.clicked() {
                    d.tab = tab;
                    d.select(Sel::None);
                }
            }
        });
}

/// Name of the page or of what is selected, with what can be done to it.
fn header(ui: &mut Ui, d: &mut Desk) {
    let (icon, name) = match named(d) {
        Some(v) => v,
        None => {
            let name = TABS.iter().find(|x| x.0 == d.tab).map_or("", |x| t(x.2));
            ("", name.to_owned())
        }
    };
    Frame::new()
        .inner_margin(Margin {
            left: 16,
            right: 10,
            top: 8,
            bottom: 4,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            kit::line(ui, 34.0, |ui| {
                if !icon.is_empty() {
                    ui.label(RichText::new(icon).size(16.0).color(Tokens::FOCUS));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if d.sel != Sel::None {
                        if icon_button(ui, ic::X, t(K::Close)).clicked() {
                            d.select(Sel::None);
                        }
                        if d.sel.id().is_some() && icon_button(ui, ic::TRASH, t(K::Remove)).clicked() {
                            d.delete();
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(name).font(semibold(15.0)).color(Tokens::TEXT))
                                .truncate(),
                        );
                    });
                });
            });
        });
}
fn named(d: &Desk) -> Option<(&'static str, String)> {
    let p = d.p();
    Some(match &d.sel {
        Sel::None => return None,
        Sel::Clip(id) => {
            let c = p.clips.iter().find(|c| c.id == *id)?;
            match &c.source {
                ClipSource::Card { .. } => (ic::CARDS, t(K::Card).into()),
                ClipSource::Take { take } => (
                    ic::MONITOR,
                    p.take(take)
                        .map(|t| t.name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| t(K::Recording).into()),
                ),
            }
        }
        Sel::Cut { .. } => (ic::SCISSORS, t(K::CutTitle).into()),
        Sel::Zoom(_) => (ic::MAGNIFYING_GLASS_PLUS, t(K::ElZoom).into()),
        Sel::Full(_) => (ic::CORNERS_OUT, t(K::LaneFull).into()),
        Sel::Camera(id) => {
            let c = p.camera_spans.iter().find(|c| c.id == *id)?;
            (ic::USER_RECTANGLE, layout_label(&c.layout).into())
        }
        Sel::Overlay(id) => {
            let o = p.overlays.iter().find(|o| o.id == *id)?;
            (overlay_icon(&o.kind), overlay_label(&o.kind))
        }
        Sel::Music(id) => {
            let m = p.music.iter().find(|m| m.id == *id)?;
            (ic::MUSIC_NOTES, music_label(&m.path))
        }
        Sel::Chapter(_) => (ic::FLAG, t(K::Chapter).into()),
    })
}

fn page(ui: &mut Ui, d: &mut Desk, ai: bool, engine: &dyn Engine, settings: &mut Settings) {
    match d.sel.clone() {
        Sel::Clip(id) => return clip::show(ui, d, &id),
        Sel::Cut { take, range } => return clip::cut(ui, d, &take, range),
        Sel::Zoom(id) => return zoom::one(ui, d, &id),
        Sel::Full(id) => return zoom::full(ui, d, &id),
        Sel::Camera(id) => return camera::moment(ui, d, &id),
        Sel::Overlay(id) => return elements::one(ui, d, &id),
        Sel::Music(id) => return sound::track(ui, d, &id),
        Sel::Chapter(id) => return publish::chapter(ui, d, &id),
        Sel::None => {}
    }
    match d.tab {
        Tab::Look => look::show(ui, d, engine, &mut settings.background),
        Tab::Zoom => zoom::show(ui, d),
        Tab::Camera => camera::show(ui, d, settings),
        Tab::Pointer => pointer::show(ui, d),
        Tab::Captions => captions::show(ui, d, ai),
        Tab::Elements => elements::show(ui, d, ai),
        Tab::Sound => sound::show(ui, d),
        Tab::Brand => brand::show(ui, d),
        Tab::Publish => publish::show(ui, d, ai),
    }
}

/// Colours that suit the video: those of the brand and a few that work on anything.
pub(super) fn palette(p: &Project) -> Vec<takeo_core::geom::Color> {
    use takeo_core::geom::Color;
    let mut v = vec![
        p.brand.primary,
        p.brand.secondary,
        Color::WHITE,
        Color::hex(0x12152D),
    ];
    v.dedup();
    v.truncate(4);
    v
}
/// How something appears: the same choice for texts, images and drawings.
pub(super) const ENTRANCES: [(AnimationKind, K); 7] = [
    (AnimationKind::None, K::AnimNone),
    (AnimationKind::Fade, K::AnimFade),
    (AnimationKind::Rise, K::AnimRise),
    (AnimationKind::Pop, K::AnimPop),
    (AnimationKind::SlideLeft, K::AnimSlideLeft),
    (AnimationKind::SlideRight, K::AnimSlideRight),
    (AnimationKind::Draw, K::AnimDraw),
];
pub(super) fn choose<T: PartialEq + Copy>(
    ui: &mut Ui,
    label: &str,
    v: &mut T,
    options: &[(T, &str)],
) -> bool {
    let now = options.iter().find(|o| o.0 == *v).map_or("", |o| o.1);
    let mut changed = false;
    kit::row(ui, label, |ui| {
        let r = egui::ComboBox::from_id_salt(label)
            .selected_text(now)
            .width(130.0)
            .show_ui(ui, |ui| {
                for (o, name) in options {
                    if ui.selectable_label(*v == *o, *name).clicked() && *v != *o {
                        *v = *o;
                        changed = true;
                    }
                }
            });
        r.response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("{label}: {now}")));
    });
    changed
}
