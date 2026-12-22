//! The lists that open from the bar, each in a small window of its own above it.

use super::bar::{blocked, card, protect, shortcut_names, window};
use super::{panel_id, place, shown_display, Popover, Shared, State, Thumb};
use crate::icons::regular as ic;
use crate::theme::{semibold, Tokens};
use crate::widgets::{elided, focus_ring, keycaps, message, segmented, Tone};
use egui::{
    pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Layout, Rect, Response, RichText, Role,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};
use std::sync::Arc;
use takeo_capture::Permission;
use takeo_core::geom;

crate::messages! {
    Displays: "Qual tela?", "Which display?";
    Windows: "Qual janela?", "Which window?";
    NoWindows: "Nenhuma janela aberta. Abra o programa que você quer gravar.", "No open windows. Open the program you want to record.";
    Looking: "Procurando…", "Looking…";
    Camera: "Câmera", "Camera";
    Mic: "Microfone", "Microphone";
    NoCamera: "Sem câmera", "No camera";
    NoMic: "Sem microfone", "No microphone";
    NoneFound: "Nada conectado. Ligue o aparelho e abra esta lista de novo.", "Nothing connected. Plug it in and open this list again.";
    CameraWhy: "O macOS ainda não deixou o Takeo usar a câmera.", "macOS has not let Takeo use the camera yet.";
    MicWhy: "O macOS ainda não deixou o Takeo usar o microfone.", "macOS has not let Takeo use the microphone yet.";
    Countdown: "Contagem", "Countdown";
    None: "Sem", "None";
    Seconds: "{n} s", "{n} s";
    Smooth: "Fluidez", "Smoothness";
    Fps: "{n} quadros/s", "{n} fps";
    Shortcuts: "Atalhos durante a gravação", "Shortcuts while recording";
}

fn size(p: Popover, s: &State) -> Vec2 {
    let rows = |n: usize| 84.0 + 38.0 * (n.max(1) as f32 + 1.0);
    let extra = |p| if s.missing.contains(&p) { 84.0 } else { 0.0 };
    match p {
        Popover::Displays => vec2(520.0, 62.0 + 186.0 * s.displays.len().div_ceil(2) as f32),
        Popover::Windows => vec2(690.0, 460.0),
        Popover::Camera => vec2(320.0, rows(s.cameras.len()) - 26.0 + extra(Permission::Camera)),
        Popover::Mic => vec2(320.0, rows(s.mics.len()) - 26.0 + extra(Permission::Microphone)),
        Popover::Options => vec2(380.0, 356.0),
    }
}
/// Above the bar, under the button that opened it; below when there is no room.
fn position(s: &State, size: Vec2, anchor: f32, k: f32) -> geom::Rect {
    let (w, h, gap) = (size.x * k, size.y * k, 10.0 * k);
    let above = geom::Rect::new(anchor - w / 2.0, s.bar.y - h - gap, w, h);
    let screen = s
        .displays
        .iter()
        .find(|d| d.bounds.contains(s.bar.center()))
        .map_or(s.on_display, |d| d.bounds);
    if above.y < screen.y {
        return place::inside(
            screen,
            geom::Rect {
                y: s.bar.bottom() + gap,
                ..above
            },
        );
    }
    place::inside(screen, above)
}

pub fn show(ctx: &egui::Context, sh: &Arc<Shared>, p: Popover) {
    let (builder, sh) = {
        let s = sh.state();
        let size = size(p, &s);
        let k = place::units_of(shown_display(&s).map_or(1.0, |d| d.scale));
        let at = position(&s, size, s.popover.map_or(s.bar.center().x, |p| p.1), k);
        (
            window("panel", size).with_position(pos2(at.x / k, at.y / k)),
            sh.clone(),
        )
    };
    ctx.show_viewport_deferred(panel_id(), builder, move |ui, class| {
        protect(ui.ctx());
        if class != egui::ViewportClass::EmbeddedWindow {
            let s = sh.state();
            let full = ui.ctx().content_rect();
            let k = place::Map::of(ui.ctx(), s.bar).k;
            let want = position(&s, full.size(), s.popover.map_or(s.bar.center().x, |p| p.1), k);
            drop(s);
            place::hold(ui.ctx(), want);
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
            sh.close_popover();
        }
        contents(ui, &sh, p);
    });
}

pub fn contents(ui: &mut Ui, sh: &Shared, p: Popover) {
    let full = ui.max_rect();
    card().show(ui, |ui| {
        ui.set_min_size(full.size() - vec2(30.0, 30.0));
        ui.set_max_size(full.size() - vec2(30.0, 30.0));
        match p {
            Popover::Displays => displays(ui, sh),
            Popover::Windows => windows(ui, sh),
            Popover::Camera => cameras(ui, sh),
            Popover::Mic => mics(ui, sh),
            Popover::Options => options(ui, sh),
        }
    });
}

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(semibold(14.0)).color(Tokens::TEXT));
    ui.add_space(4.0);
}

/// Picture of a display or window with its name below.
fn picture(ui: &mut Ui, sh: &Shared, id: Thumb, name: &str, detail: &str, size: Vec2, on: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let full = if detail.is_empty() {
        name.to_owned()
    } else {
        format!("{name}, {detail}")
    };
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &full));
    let p = ui.painter();
    let pic = Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - 40.0));
    p.rect_filled(pic, 8, Tokens::BG0);
    let tex = sh.state().thumbs.get(&id).cloned();
    if let Some(tex) = tex {
        let s = tex.resolution_vec2();
        let k = (pic.width() / s.x.max(1.0)).min(pic.height() / s.y.max(1.0));
        let at = Rect::from_center_size(pic.center(), s * k);
        p.add(
            egui::epaint::RectShape::filled(at, 6, Color32::WHITE)
                .with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
        );
    } else {
        p.text(
            pic.center(),
            Align2::CENTER_CENTER,
            if matches!(id, Thumb::Display(_)) {
                ic::MONITOR
            } else {
                ic::APP_WINDOW
            },
            FontId::proportional(26.0),
            Tokens::BG4,
        );
    }
    if on || resp.hovered() {
        let c = if on { Tokens::FOCUS } else { Tokens::TEXT3 };
        p.rect_stroke(pic, 8, Stroke::new(2.0, c), StrokeKind::Inside);
    }
    let line = |y: f32| {
        Rect::from_min_size(
            pos2(r.left() + 2.0, pic.bottom() + y),
            vec2(r.width() - 4.0, 17.0),
        )
    };
    elided(
        p,
        line(5.0),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(13.0),
        Tokens::TEXT,
    );
    elided(
        p,
        line(21.0),
        Align2::LEFT_CENTER,
        detail,
        FontId::proportional(11.5),
        Tokens::TEXT3,
    );
    focus_ring(ui, &resp, pic, 8);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
/// What to say in place of an empty list. True when there was something to say.
fn nothing(ui: &mut Ui, sh: &Shared, empty: bool, why: &str) -> bool {
    let loaded = sh.state().loaded.clone();
    match loaded {
        Some(Err(e)) => message(ui, Tone::Bad, &e),
        None => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(16.0).color(Tokens::TEXT3));
                ui.label(t(K::Looking));
            });
        }
        Some(Ok(())) if empty => message(ui, Tone::Info, why),
        _ => return false,
    }
    true
}

fn displays(ui: &mut Ui, sh: &Shared) {
    title(ui, t(K::Displays));
    let (all, now) = {
        let s = sh.state();
        (s.displays.clone(), shown_display(&s).map(|d| d.id))
    };
    if nothing(ui, sh, all.is_empty(), "") {
        return;
    }
    let mut picked = None;
    egui::Grid::new("displays")
        .spacing(vec2(14.0, 10.0))
        .show(ui, |ui| {
            for (i, d) in all.iter().enumerate() {
                let detail = format!("{} × {}", d.width, d.height);
                let on = now == Some(d.id);
                if picture(
                    ui,
                    sh,
                    Thumb::Display(d.id),
                    &d.name,
                    &detail,
                    vec2(238.0, 176.0),
                    on,
                )
                .clicked()
                {
                    picked = Some(d.id);
                }
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    if let Some(id) = picked {
        sh.state().display = Some(id);
        sh.close_popover();
    }
}

fn windows(ui: &mut Ui, sh: &Shared) {
    title(ui, t(K::Windows));
    let (all, now) = {
        let s = sh.state();
        (s.windows.clone(), s.window.as_ref().map(|w| w.id))
    };
    if nothing(ui, sh, all.is_empty(), t(K::NoWindows)) {
        return;
    }
    let mut picked = None;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        egui::Grid::new("windows")
            .spacing(vec2(12.0, 12.0))
            .show(ui, |ui| {
                for (i, w) in all.iter().enumerate() {
                    let detail = if w.app == w.title { "" } else { &w.app };
                    let on = now == Some(w.id);
                    if picture(
                        ui,
                        sh,
                        Thumb::Window(w.id),
                        &w.title,
                        detail,
                        vec2(206.0, 158.0),
                        on,
                    )
                    .clicked()
                    {
                        picked = Some(w.clone());
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
    });
    if picked.is_some() {
        sh.state().window = picked;
        sh.close_popover();
    }
}

/// One line of a list with a mark on the chosen one.
fn choice(ui: &mut Ui, text: &str, on: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, text));
    if resp.hovered() || on {
        ui.painter()
            .rect_filled(r, 8, if on { Tokens::BG3 } else { Tokens::BG2 });
    }
    let line = Rect::from_min_max(r.min + vec2(10.0, 0.0), r.max - vec2(34.0, 0.0));
    elided(
        ui.painter(),
        line,
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(13.5),
        if on { Tokens::TEXT } else { Tokens::TEXT2 },
    );
    if on {
        ui.painter().text(
            pos2(r.right() - 18.0, r.center().y),
            Align2::CENTER_CENTER,
            ic::CHECK,
            FontId::proportional(15.0),
            Tokens::FOCUS,
        );
    }
    focus_ring(ui, &resp, r, 8);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn cameras(ui: &mut Ui, sh: &Shared) {
    title(ui, t(K::Camera));
    ui.spacing_mut().item_spacing.y = 4.0;
    let (all, prefs, missing) = {
        let s = sh.state();
        (
            s.cameras.clone(),
            s.prefs.clone(),
            s.missing.contains(&Permission::Camera),
        )
    };
    let now = super::chosen(&prefs.camera, &all)
        .map(|d| d.id.clone())
        .filter(|_| prefs.camera_on);
    let mut picked = None;
    if choice(ui, t(K::NoCamera), now.is_none()) {
        picked = Some(None);
    }
    for d in &all {
        if choice(ui, &d.name, now.as_ref() == Some(&d.id)) {
            picked = Some(Some(d.id.clone()));
        }
    }
    if all.is_empty() {
        message(ui, Tone::Info, t(K::NoneFound));
    } else if missing {
        ui.add_space(6.0);
        blocked(ui, sh, Permission::Camera, t(K::CameraWhy));
    }
    if let Some(p) = picked {
        if p.is_some() && missing {
            sh.platform.request_permission(Permission::Camera);
        }
        let mut s = sh.state();
        s.prefs.camera_on = p.is_some();
        s.prefs.camera = p.or(s.prefs.camera.take());
        drop(s);
        sh.close_popover();
    }
}
fn mics(ui: &mut Ui, sh: &Shared) {
    title(ui, t(K::Mic));
    ui.spacing_mut().item_spacing.y = 4.0;
    let (all, prefs, missing) = {
        let s = sh.state();
        (
            s.mics.clone(),
            s.prefs.clone(),
            s.missing.contains(&Permission::Microphone),
        )
    };
    let now = super::chosen(&prefs.mic, &all)
        .map(|d| d.id.clone())
        .filter(|_| prefs.mic_on);
    let mut picked = None;
    if choice(ui, t(K::NoMic), now.is_none()) {
        picked = Some(None);
    }
    for d in &all {
        if choice(ui, &d.name, now.as_ref() == Some(&d.id)) {
            picked = Some(Some(d.id.clone()));
        }
    }
    if all.is_empty() {
        message(ui, Tone::Info, t(K::NoneFound));
    } else if missing {
        ui.add_space(6.0);
        blocked(ui, sh, Permission::Microphone, t(K::MicWhy));
    }
    if let Some(p) = picked {
        if p.is_some() && missing {
            sh.platform.request_permission(Permission::Microphone);
        }
        let mut s = sh.state();
        s.prefs.mic_on = p.is_some();
        s.prefs.mic = p.or(s.prefs.mic.take());
        drop(s);
        sh.close_popover();
        sh.devices_changed();
    }
}

fn options(ui: &mut Ui, sh: &Shared) {
    let (mut prefs, keys) = {
        let s = sh.state();
        (s.prefs.clone(), s.shortcuts.clone())
    };
    let line = |ui: &mut Ui, name: &str, add: &mut dyn FnMut(&mut Ui)| {
        ui.horizontal(|ui| {
            ui.set_height(36.0);
            ui.label(RichText::new(name).size(13.5).color(Tokens::TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| add(ui));
        });
    };
    line(ui, t(K::Countdown), &mut |ui| {
        let (three, five) = (tf(K::Seconds, &[("n", &3)]), tf(K::Seconds, &[("n", &5)]));
        segmented(
            ui,
            t(K::Countdown),
            &mut prefs.countdown,
            &[(0, t(K::None)), (3, &three), (5, &five)],
        );
    });
    line(ui, t(K::Smooth), &mut |ui| {
        let (a, b) = (tf(K::Fps, &[("n", &30)]), tf(K::Fps, &[("n", &60)]));
        segmented(ui, t(K::Smooth), &mut prefs.fps, &[(30, &a), (60, &b)]);
    });
    ui.add_space(10.0);
    ui.label(
        RichText::new(t(K::Shortcuts))
            .font(semibold(13.0))
            .color(Tokens::TEXT2),
    );
    ui.add_space(2.0);
    for (a, name) in shortcut_names() {
        let keys = keys.keys(a);
        if keys.is_empty() {
            continue;
        }
        ui.horizontal(|ui| {
            ui.set_height(24.0);
            ui.label(RichText::new(name).size(13.0).color(Tokens::TEXT2));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // The layout goes from the right: a frame of its own keeps the keys in order.
                ui.allocate_ui_with_layout(vec2(130.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                    keycaps(ui, &keys)
                });
            });
        });
    }
    let mut s = sh.state();
    if s.prefs != prefs {
        s.prefs = prefs;
        drop(s);
        sh.wake();
    }
}

// ------------------------------------------------------------------------------------------- notice

pub fn show_notice(ctx: &egui::Context, sh: &Arc<Shared>) {
    let (builder, sh) = {
        let s = sh.state();
        let Some((tone, text)) = s.current_notice() else {
            return;
        };
        let size = notice_size(ctx, text, tone);
        let k = place::units_of(shown_display(&s).map_or(1.0, |d| d.scale));
        let at = position(&s, size, s.bar.center().x, k);
        let b = window("notice", size)
            .with_position(pos2(at.x / k, at.y / k))
            .with_mouse_passthrough(true)
            .with_active(false);
        (b, sh.clone())
    };
    let id = egui::ViewportId::from_hash_of("takeo-notice");
    ctx.show_viewport_deferred(id, builder, move |ui, class| {
        protect(ui.ctx());
        if class != egui::ViewportClass::EmbeddedWindow {
            let s = sh.state();
            let k = place::Map::of(ui.ctx(), s.bar).k;
            let want = position(&s, ui.ctx().content_rect().size(), s.bar.center().x, k);
            drop(s);
            place::hold(ui.ctx(), want);
        }
        notice(ui, &sh);
    });
}
const NOTICE: f32 = 440.0;
fn notice_size(ctx: &egui::Context, text: &str, _tone: Tone) -> Vec2 {
    let g = ctx.fonts_mut(|f| {
        f.layout(
            text.into(),
            FontId::proportional(13.0),
            Tokens::TEXT,
            NOTICE - 60.0,
        )
    });
    vec2(g.size().x + 60.0, g.size().y + 26.0)
}
pub fn notice(ui: &mut Ui, sh: &Shared) {
    let s = sh.state();
    let Some((tone, text)) = s.current_notice() else {
        return;
    };
    let r = ui.max_rect();
    let p = ui.painter();
    p.rect(
        r.shrink(0.5),
        13,
        Tokens::BG2,
        Stroke::new(1.0, Tokens::BG4),
        StrokeKind::Inside,
    );
    let g = p.layout(
        text.into(),
        FontId::proportional(13.0),
        Tokens::TEXT,
        r.width() - 54.0,
    );
    p.text(
        pos2(r.left() + 24.0, r.center().y),
        Align2::CENTER_CENTER,
        tone.icon(),
        FontId::proportional(18.0),
        tone.color(),
    );
    p.galley(
        pos2(r.left() + 42.0, r.center().y - g.size().y / 2.0),
        g,
        Tokens::TEXT,
    );
    let resp = ui.interact(r, ui.unique_id().with("notice"), Sense::hover());
    let text = text.to_owned();
    resp.widget_info(|| WidgetInfo::labeled(Role::Alert, true, &text));
}
