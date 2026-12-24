//! The pages that take the place of the choices on the card, and the notices that float over the controls.

use super::bar::{protect, shortcut_names, window};
use super::{notice_id, place, shown_display, Mode, Page, Shared, State, Thumb};
use crate::icons::regular as ic;
use crate::theme::{semibold, Tokens};
use crate::widgets::{elided, focus_ring, keycaps, message, segmented, Tone};
use egui::{
    pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Layout, Rect, Response, RichText, Role,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};
use std::sync::Arc;
use takeo_core::geom;

crate::messages! {
    Displays: "Qual tela?", "Which display?";
    Windows: "Qual janela?", "Which window?";
    Options: "Opções e atalhos", "Options and shortcuts";
    NoWindows: "Nenhuma janela aberta. Abra o programa que você quer gravar.", "No open windows. Open the program you want to record.";
    Looking: "Procurando…", "Looking…";
    Smooth: "Fluidez do vídeo", "Smoothness of the video";
    SmoothWhy: "60 deixa o mouse e as animações mais suaves. 30 gera arquivos menores.", "60 makes the mouse and the animations smoother. 30 makes smaller files.";
    Fps: "{n} quadros/s", "{n} fps";
    Shortcuts: "Atalhos em qualquer programa", "Shortcuts in any program";
    Change: "Para trocar um atalho, abra as Configurações do Takeo.", "To change a shortcut, open the Settings of Takeo.";
}

pub fn title(p: Page) -> &'static str {
    t(match p {
        Page::Displays => K::Displays,
        Page::Windows => K::Windows,
        Page::Options => K::Options,
    })
}
pub fn contents(ui: &mut Ui, sh: &Shared, p: Page) {
    match p {
        Page::Displays => displays(ui, sh),
        Page::Windows => windows(ui, sh),
        Page::Options => options(ui, sh),
    }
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
/// Everything that can be chosen, as many side by side as fit. Returns the one that was.
fn pictures(ui: &mut Ui, sh: &Shared, all: &[(Thumb, String, String)], now: Option<Thumb>) -> Option<Thumb> {
    const GAP: f32 = 14.0;
    let mut picked = None;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        // Room for the scroll bar and for the ring of the keyboard.
        ui.set_max_width(ui.available_width() - 12.0);
        let room = ui.available_width();
        let n = ((room + GAP) / (230.0 + GAP)).floor().max(1.0);
        let w = (room - GAP * (n - 1.0)) / n;
        // Two rows fit on the card.
        let size = vec2(w, w * 0.58 + 40.0);
        for some in all.chunks(n as usize) {
            ui.horizontal(|ui| {
                for (id, name, detail) in some {
                    if picture(ui, sh, *id, name, detail, size, now == Some(*id)).clicked() {
                        picked = Some(*id);
                    }
                }
            });
        }
    });
    picked
}
/// What to say in place of an empty list. True when there was something to say.
fn nothing(ui: &mut Ui, sh: &Shared, empty: bool) -> bool {
    let loaded = sh.state().loaded.clone();
    match loaded {
        Some(Err(e)) => message(ui, Tone::Bad, &e),
        None => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(16.0).color(Tokens::TEXT3));
                ui.label(t(K::Looking));
            });
        }
        Some(Ok(())) if empty => message(ui, Tone::Info, t(K::NoWindows)),
        _ => return false,
    }
    true
}

fn displays(ui: &mut Ui, sh: &Shared) {
    let (all, now) = {
        let s = sh.state();
        let all: Vec<_> = s
            .displays
            .iter()
            .map(|d| {
                let size = format!("{} × {}", d.width, d.height);
                (Thumb::Display(d.id), d.name.clone(), size)
            })
            .collect();
        (all, shown_display(&s).map(|d| Thumb::Display(d.id)))
    };
    if nothing(ui, sh, false) {
        return;
    }
    if let Some(Thumb::Display(id)) = pictures(ui, sh, &all, now) {
        {
            let mut s = sh.state();
            s.prefs.display = Some(id);
            s.prefs.mode = Mode::Display;
        }
        sh.open(None);
    }
}

fn windows(ui: &mut Ui, sh: &Shared) {
    let (all, now) = {
        let s = sh.state();
        let all: Vec<_> = s
            .windows
            .iter()
            .map(|w| {
                let app = if w.app == w.title { "" } else { &w.app };
                (Thumb::Window(w.id), w.title.clone(), app.to_owned())
            })
            .collect();
        (all, s.window.as_ref().map(|w| Thumb::Window(w.id)))
    };
    if nothing(ui, sh, all.is_empty()) {
        return;
    }
    if let Some(Thumb::Window(id)) = pictures(ui, sh, &all, now) {
        {
            let mut s = sh.state();
            let w = s.windows.iter().find(|w| w.id == id).cloned();
            s.prefs.window = w.as_ref().map(|w| (w.app.clone(), w.title.clone()));
            s.prefs.mode = Mode::Window;
            s.window = w;
        }
        sh.open(None);
    }
}

fn options(ui: &mut Ui, sh: &Shared) {
    let (mut fps, keys) = {
        let s = sh.state();
        (s.prefs.fps, s.shortcuts.clone())
    };
    let r = ui.max_rect();
    let head = |ui: &mut Ui, text: &str| {
        ui.label(RichText::new(text).font(semibold(14.0)).color(Tokens::TEXT));
    };
    let small = |ui: &mut Ui, text: &str| {
        ui.add(egui::Label::new(RichText::new(text).size(12.5).color(Tokens::TEXT3)).wrap());
    };
    let half = (r.width() - 40.0) / 2.0;
    let part = |ui: &mut Ui, x: f32, name: &str| {
        let at = Rect::from_min_size(pos2(x, r.top() + 4.0), vec2(half, r.height() - 4.0));
        ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(name))
    };
    {
        let ui = &mut part(ui, r.left(), "options");
        head(ui, t(K::Smooth));
        let (a, b) = (tf(K::Fps, &[("n", &30)]), tf(K::Fps, &[("n", &60)]));
        if segmented(ui, t(K::Smooth), &mut fps, &[(30, &a), (60, &b)]) {
            sh.state().prefs.fps = fps;
        }
        small(ui, t(K::SmoothWhy));
    }
    let ui = &mut part(ui, r.right() - half, "shortcuts");
    head(ui, t(K::Shortcuts));
    ui.spacing_mut().item_spacing.y = 4.0;
    for (a, name) in shortcut_names() {
        let keys = keys.keys(a);
        if keys.is_empty() {
            continue;
        }
        ui.horizontal(|ui| {
            ui.set_height(27.0);
            ui.label(RichText::new(name).size(13.0).color(Tokens::TEXT2));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| keycaps(ui, &keys));
        });
    }
    ui.add_space(6.0);
    small(ui, t(K::Change));
}

// ------------------------------------------------------------------------------------------- notice

/// Above the controls; below when there is no room.
fn position(s: &State, size: Vec2, k: f32) -> geom::Rect {
    let (w, h, gap) = (size.x * k, size.y * k, 10.0 * k);
    let bar = s.bar.at;
    let screen = place::display_at(&s.displays, bar).map_or(s.on_display, |d| d.bounds);
    let above = bar.y - h - gap;
    let y = if above < screen.y {
        bar.bottom() + gap
    } else {
        above
    };
    place::inside(screen, geom::Rect::new(bar.center().x - w / 2.0, y, w, h))
}
pub fn show_notice(ctx: &egui::Context, sh: &Arc<Shared>) -> Option<egui::ViewportId> {
    let (builder, sh) = {
        let s = sh.state();
        let (_, text) = s.current_notice()?;
        let size = notice_size(ctx, text);
        let k = place::units_of(place::display_at(&s.displays, s.bar.at).map_or(s.scale, |d| d.scale));
        let at = position(&s, size, k);
        let b = window("notice", size)
            .with_position(pos2(at.x / k, at.y / k))
            .with_mouse_passthrough(true)
            .with_active(false);
        (b, sh.clone())
    };
    ctx.show_viewport_deferred(notice_id(), builder, move |ui, class| {
        if !protect(ui.ctx()) {
            return;
        }
        if class != egui::ViewportClass::EmbeddedWindow {
            let s = sh.state();
            let k = place::Map::of(ui.ctx(), s.bar.at).k;
            let want = position(&s, ui.ctx().content_rect().size(), k);
            drop(s);
            place::hold(ui.ctx(), want);
        }
        notice(ui, &sh);
    });
    Some(notice_id())
}
const NOTICE: f32 = 440.0;
fn notice_size(ctx: &egui::Context, text: &str) -> Vec2 {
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
