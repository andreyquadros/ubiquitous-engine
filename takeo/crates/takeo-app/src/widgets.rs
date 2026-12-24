use crate::theme::{semibold, Tokens};
use egui::{Button, Response, RichText, Role, Ui, Vec2, WidgetInfo};

/// Square icon button. Always takes a label: it becomes the tooltip, the accessible name and the kittest query.
pub fn icon_button(ui: &mut Ui, icon: &str, label: &str) -> Response {
    let r = ui.add(
        Button::new(RichText::new(icon).size(17.0))
            .min_size(Vec2::splat(30.0))
            .frame_when_inactive(false),
    );
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    r.on_hover_text(label)
}

pub fn primary(ui: &mut Ui, text: String) -> Response {
    ui.add(
        Button::new(RichText::new(text).font(semibold(13.0)).color(Tokens::ON_ACCENT))
            .fill(Tokens::ACCENT)
            .stroke(egui::Stroke::NONE),
    )
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).font(semibold(12.0)).color(Tokens::TEXT2));
}

/// Label + slider + value. `labelled_by` gives the slider its accessible name (kittest fails on unnamed widgets).
pub fn slider(
    ui: &mut Ui,
    label: &str,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    fmt: impl Fn(f32) -> String,
) -> Response {
    use egui::{vec2, Align, Layout, Slider};
    ui.horizontal(|ui| {
        let l = ui
            .allocate_ui_with_layout(vec2(58.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(58.0);
                ui.label(label)
            })
            .inner;
        ui.spacing_mut().slider_width = 124.0;
        // The handle radius is interact_size.y / 2.5: shrink it for the slider only.
        let r = ui
            .scope(|ui| {
                ui.spacing_mut().interact_size.y = 17.0;
                ui.add(Slider::new(v, range).show_value(false))
            })
            .inner
            .labelled_by(l.id);
        ui.label(
            RichText::new(fmt(*v))
                .font(crate::theme::mono(11.0))
                .color(Tokens::TEXT3),
        );
        r
    })
    .inner
}

// ------------------------------------------------------------------------------------------- shell

use crate::recorder::ink::color32;
use crate::theme::{mono, RADIUS};
use egui::ecolor::HsvaGamma;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Layout, Rect, Sense, Stroke,
    StrokeKind,
};
use takeo_core::geom::Color;

/// Every control of the shell shows where the keyboard is in the same way.
pub fn focus_ring(ui: &Ui, resp: &Response, rect: Rect, radius: u8) {
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(radius.saturating_add(2)),
            Stroke::new(1.5, Tokens::FOCUS),
            StrokeKind::Outside,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The one main action of the screen.
    Primary,
    Secondary,
    /// No box until the pointer is over it.
    Ghost,
    Danger,
}

/// Button of the shell and the recorder. `icon` may be empty; `text` is what screen readers say.
pub fn button(ui: &mut Ui, kind: Kind, icon: &str, text: &str) -> Response {
    sized_button(ui, kind, icon, text, vec2(0.0, 34.0))
}
pub fn sized_button(ui: &mut Ui, kind: Kind, icon: &str, text: &str, min: Vec2) -> Response {
    let on = ui.is_enabled();
    let ink = match kind {
        _ if !on => Tokens::TEXT3,
        Kind::Primary => Tokens::ON_ACCENT,
        Kind::Danger => Tokens::DANGER,
        _ => Tokens::TEXT,
    };
    let p = ui.painter();
    let label = p.layout_no_wrap(text.into(), semibold(13.0), ink);
    let glyph = (!icon.is_empty()).then(|| p.layout_no_wrap(icon.into(), FontId::proportional(17.0), ink));
    let gap = if glyph.is_some() { 8.0 } else { 0.0 };
    let content = label.size().x + gap + glyph.as_ref().map_or(0.0, |g| g.size().x);
    let size = vec2((content + 28.0).max(min.x), min.y);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, on, text));
    let (hot, down) = (resp.hovered(), resp.is_pointer_button_down_on());
    let (fill, line) = match kind {
        Kind::Primary if !on => (Tokens::BG3, Color32::TRANSPARENT),
        Kind::Primary if down => (Tokens::ACCENT_DOWN, Color32::TRANSPARENT),
        Kind::Primary if hot => (Tokens::ACCENT_HOT, Color32::TRANSPARENT),
        Kind::Primary => (Tokens::ACCENT, Color32::TRANSPARENT),
        Kind::Ghost if down => (Tokens::BG4, Color32::TRANSPARENT),
        Kind::Ghost if hot => (Tokens::BG3, Color32::TRANSPARENT),
        Kind::Ghost => (Color32::TRANSPARENT, Color32::TRANSPARENT),
        _ if down => (Tokens::BG4, Tokens::BG4),
        _ if hot => (Tokens::BG3, Tokens::BG4),
        _ => (Tokens::BG2, Tokens::LINE),
    };
    let p = ui.painter();
    p.rect(rect, RADIUS, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    let mut x = rect.center().x - content / 2.0;
    if let Some(g) = glyph {
        p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g.clone(), ink);
        x += g.size().x + gap;
    }
    p.galley(pos2(x, rect.center().y - label.size().y / 2.0), label, ink);
    focus_ring(ui, &resp, rect, RADIUS);
    if on {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// On/off. The text that explains it stays with the caller, but the name is needed here too.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let v = *on;
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), v, name));
    let k = ui.ctx().animate_bool_responsive(resp.id, v);
    let off = if resp.hovered() { Tokens::BG4 } else { Tokens::BG3 };
    let p = ui.painter();
    p.rect_filled(rect, 11, off.lerp_to_gamma(Tokens::SELECT, k));
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, k);
    p.circle_filled(
        pos2(x, rect.center().y),
        8.0,
        Tokens::TEXT.gamma_multiply(0.7 + 0.3 * k),
    );
    focus_ring(ui, &resp, rect, 11);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A few exclusive choices, all visible.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, name: &str, v: &mut T, options: &[(T, &str)]) -> bool {
    let galleys: Vec<_> = options
        .iter()
        .map(|(value, text)| {
            let ink = if *v == *value { Tokens::TEXT } else { Tokens::TEXT2 };
            ui.painter()
                .layout_no_wrap((*text).into(), FontId::proportional(13.0), ink)
        })
        .collect();
    // Measured first: inside a layout that goes from the right, the options would come out backwards.
    let width = galleys.iter().map(|g| g.size().x + 26.0).sum::<f32>() + 4.0;
    let (all, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    ui.painter().rect(
        all,
        RADIUS + 1,
        Tokens::BG0,
        Stroke::new(1.0, Tokens::LINE),
        StrokeKind::Inside,
    );
    let mut x = all.left() + 3.0;
    let mut changed = false;
    for (i, ((value, text), g)) in options.iter().zip(galleys).enumerate() {
        let on = *v == *value;
        let r = Rect::from_min_size(pos2(x, all.top() + 3.0), vec2(g.size().x + 24.0, 28.0));
        x = r.right() + 2.0;
        let resp = ui.interact(r, ui.unique_id().with((name, i)), Sense::click());
        let full = format!("{name}: {text}");
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, &full));
        if on || resp.hovered() {
            ui.painter()
                .rect_filled(r, RADIUS - 1, if on { Tokens::BG4 } else { Tokens::BG2 });
        }
        ui.painter().galley(r.center() - g.size() / 2.0, g, Tokens::TEXT);
        focus_ring(ui, &resp, r.shrink(1.0), RADIUS - 2);
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !on {
            *v = *value;
            changed = true;
        }
    }
    changed
}

/// One line of the settings: what it is and what it does on the left, the control on the right.
pub fn row<R>(ui: &mut Ui, title: &str, help: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_width();
    ui.add_space(12.0);
    let id = ui.unique_id().with(("row", title));
    // The text is known only after the control takes its place; its height comes from the pass before.
    let height = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0).max(34.0);
    let out = ui
        .allocate_ui_with_layout(vec2(width, height), Layout::right_to_left(Align::Center), |ui| {
            let out = control(ui);
            ui.add_space(16.0);
            let text = |s: &str, size: f32, color| {
                let mut job = egui::text::LayoutJob::simple(
                    s.into(),
                    FontId::proportional(size),
                    color,
                    ui.available_width(),
                );
                job.halign = Align::Min;
                ui.painter().layout_job(job)
            };
            let title_g = text(title, 14.0, Tokens::TEXT);
            let help_g = (!help.is_empty()).then(|| text(help, 12.5, Tokens::TEXT3));
            let h = title_g.size().y + help_g.as_ref().map_or(0.0, |g| 4.0 + g.size().y);
            if ui.data(|d| d.get_temp::<f32>(id)) != Some(h) {
                ui.data_mut(|d| d.insert_temp(id, h));
                if h > height {
                    ui.ctx().request_discard("height of a row");
                }
            }
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
            resp.widget_info(|| {
                let sep = if help.is_empty() { "" } else { ". " };
                WidgetInfo::labeled(Role::Label, true, format!("{title}{sep}{help}"))
            });
            let below = r.min + vec2(0.0, title_g.size().y + 4.0);
            ui.painter().galley(r.min, title_g, Tokens::TEXT);
            if let Some(g) = help_g {
                ui.painter().galley(below, g, Tokens::TEXT3);
            }
            out
        })
        .inner;
    ui.add_space(12.0);
    hairline(ui);
    out
}
pub fn hairline(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0, Tokens::LINE);
}

/// Text that opens something.
pub fn link(ui: &mut Ui, text: &str) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(text.into(), FontId::proportional(13.0), Tokens::FOCUS);
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(0.0, 6.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Link, ui.is_enabled(), text));
    let at = pos2(r.left(), r.center().y - g.size().y / 2.0);
    let line = at.y + g.size().y;
    if resp.hovered() {
        ui.painter()
            .hline(r.x_range(), line, Stroke::new(1.0, Tokens::FOCUS));
    }
    ui.painter().galley(at, g, Tokens::FOCUS);
    focus_ring(ui, &resp, r, 2);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A shortcut as keys: `Ctrl Alt R`.
pub fn keycaps(ui: &mut Ui, keys: &[String]) {
    let all: Vec<_> = keys
        .iter()
        .map(|k| ui.painter().layout_no_wrap(k.clone(), mono(11.0), Tokens::TEXT2))
        .collect();
    let wide = |g: &std::sync::Arc<egui::Galley>| (g.size().x + 10.0).max(20.0);
    let width = all.iter().map(|g| wide(g) + 4.0).sum::<f32>() - 4.0;
    let (r, resp) = ui.allocate_exact_size(vec2(width.max(0.0), 20.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, keys.join(" ")));
    let mut x = r.left();
    for g in all {
        let k = Rect::from_min_size(pos2(x, r.top()), vec2(wide(&g), 20.0));
        x = k.right() + 4.0;
        ui.painter().rect(
            k,
            5,
            Tokens::BG2,
            Stroke::new(1.0, Tokens::BG4),
            StrokeKind::Inside,
        );
        ui.painter().galley(k.center() - g.size() / 2.0, g, Tokens::TEXT2);
    }
}

/// How much of a meter a level fills. Speech sits around -20 dB: on a linear scale the bar would hardly move.
pub fn loudness(level: f32) -> f32 {
    let db = 20.0 * level.max(1e-4).log10();
    ((db + 50.0) / 50.0).clamp(0.0, 1.0)
}
/// Sound level, 0..1. Loud is a colour of its own because a clipped voice cannot be repaired.
pub fn meter(p: &egui::Painter, r: Rect, level: f32) {
    let k = loudness(level);
    let n = 5;
    let gap = 2.0;
    let w = (r.width() - gap * (n - 1) as f32) / n as f32;
    for i in 0..n {
        let lit = k * n as f32 > i as f32 + 0.25;
        let c = match (lit, i) {
            (false, _) => Tokens::BG4,
            (true, 4) => Tokens::WARN,
            _ => Tokens::OK,
        };
        let h = r.height() * (0.35 + 0.65 * (i + 1) as f32 / n as f32);
        let x = r.left() + i as f32 * (w + gap);
        p.rect_filled(
            Rect::from_min_max(
                pos2(x, r.center().y - h / 2.0),
                pos2(x + w, r.center().y + h / 2.0),
            ),
            1,
            c,
        );
    }
}

/// Bar from 0 to 1.
pub fn progress(ui: &mut Ui, k: f32, width: f32, name: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let k = if k.is_finite() { k.clamp(0.0, 1.0) } else { 0.0 };
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::ProgressIndicator, true, name);
        i.value = Some(f64::from(k));
        i
    });
    ui.painter().rect_filled(r, 3, Tokens::BG3);
    let full = Rect::from_min_size(r.min, vec2((r.width() * k).max(6.0), r.height()));
    ui.painter().rect_filled(full, 3, Tokens::SELECT);
}

/// Text cut with an ellipsis at the width of `r`.
pub fn elided(p: &egui::Painter, r: Rect, align: Align2, text: &str, font: FontId, color: Color32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width().max(0.0));
    let g = p.layout_job(job);
    let at = align.align_size_within_rect(g.size(), r);
    p.galley(at.min, g, color);
    at
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Info,
    Good,
    Warn,
    Bad,
}
impl Tone {
    pub fn color(self) -> Color32 {
        match self {
            Tone::Info => Tokens::FOCUS,
            Tone::Good => Tokens::OK,
            Tone::Warn => Tokens::WARN,
            Tone::Bad => Tokens::DANGER,
        }
    }
    pub fn icon(self) -> &'static str {
        use crate::icons::regular as ic;
        match self {
            Tone::Good => ic::CHECK,
            _ => ic::WARNING_CIRCLE,
        }
    }
}
/// A short message next to what it is about.
pub fn message(ui: &mut Ui, tone: Tone, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new(tone.icon()).size(15.0).color(tone.color()));
        ui.add(egui::Label::new(RichText::new(text).size(12.5).color(Tokens::TEXT2)).wrap());
    });
}

/// Single line of text with the height of the buttons.
pub fn text_field(ui: &mut Ui, v: &mut String, name: &str, hint: &str, width: f32, secret: bool) -> Response {
    let r = ui.add(
        egui::TextEdit::singleline(v)
            .password(secret)
            .hint_text(RichText::new(hint).color(Tokens::TEXT3))
            .margin(egui::Margin::symmetric(10, 8))
            .desired_width(width - 20.0),
    );
    // egui already says the role (a password is not read aloud) and the text; only the name is missing.
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(name));
    r
}

/// Drop-down with the look of the other controls. `current` is the text shown closed.
pub fn select<R>(
    ui: &mut Ui,
    name: &str,
    current: &str,
    width: f32,
    items: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    ui.spacing_mut().interact_size.y = 34.0;
    let out = egui::ComboBox::from_id_salt(name)
        .icon(|ui, r, v, _| {
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                crate::icons::regular::CARET_DOWN,
                FontId::proportional(12.0),
                v.fg_stroke.color.gamma_multiply(0.7),
            );
        })
        .width(width)
        .height(320.0)
        .truncate()
        .selected_text(RichText::new(current).color(Tokens::TEXT))
        .show_ui(ui, |ui| {
            ui.spacing_mut().button_padding = vec2(10.0, 7.0);
            items(ui)
        });
    let full = format!("{name}: {current}");
    out.response
        .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &full));
    out.inner
}

crate::messages! {
    Hue: "Cor", "Color";
    Tone: "Força e luz", "Strength and light";
    Code: "Código da cor", "Color code";
}

pub fn color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let f = |v: u8| v as f32 / 255.0;
    Color::rgba(f(r), f(g), f(b), f(a))
}
/// A sample that opens every other colour. The one of egui speaks English and in numbers.
pub fn color_button(ui: &mut Ui, c: &mut Color) -> Response {
    let (r, mut resp) = ui.allocate_exact_size(ui.spacing().interact_size, Sense::click());
    let line = Stroke::new(1.0, Color32::from_white_alpha(50));
    ui.painter()
        .rect(r.shrink(1.0), 6, color32(*c), line, StrokeKind::Inside);
    focus_ring(ui, &resp, r, 6);
    if mixer(&resp, c) {
        resp.mark_changed();
    }
    resp
}
/// Of the square, and of all that is below it.
const SIDE: f32 = 220.0;
/// Every colour, opened by a click on `from`: how strong and how light in the square, which one in the bar below,
/// or its code.
pub fn mixer(from: &Response, c: &mut Color) -> bool {
    let (before, key) = (*c, from.id.with("mixer"));
    let room = egui::Frame::popup(&from.ctx.global_style()).inner_margin(12);
    egui::Popup::menu(from)
        .frame(room)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            let now = color32(*c);
            // Grey has no hue and black has no strength: what they had is kept for when they change.
            let kept = ui.data(|d| d.get_temp::<HsvaGamma>(key));
            let was = kept
                .filter(|h| Color32::from(*h) == now)
                .unwrap_or_else(|| now.into());
            let mut new = was;
            let all = HsvaGamma::from(Color32::RED);
            surface(ui, t(K::Tone), 130.0, &mut new.s, Some(&mut new.v), |s, v| {
                HsvaGamma {
                    h: was.h,
                    s,
                    v,
                    a: 1.0,
                }
            });
            surface(ui, t(K::Hue), 16.0, &mut new.h, None, |h, _| HsvaGamma {
                h,
                ..all
            });
            if new != was {
                *c = color(new.into());
                ui.data_mut(|d| d.insert_temp(key, new));
            }
            // That of a school is a code, which nobody finds by hand in the square.
            let line = Layout::left_to_right(Align::Center);
            ui.allocate_ui_with_layout(vec2(SIDE, 34.0), line, |ui| {
                ui.label(RichText::new(t(K::Code)).size(12.0).color(Tokens::TEXT2));
                let id = key.with("code");
                // Not written again under the cursor of who is typing.
                let typed: Option<String> = ui.data(|d| d.get_temp(id));
                let mut code = typed.unwrap_or_else(|| c.to_hex());
                let field = text_field(ui, &mut code, t(K::Code), "", f32::INFINITY, false);
                // On its way to six digits it is not three or four of another colour.
                let whole = code.trim().trim_start_matches('#').len() >= 6;
                if let Some(new) = Color::parse(&code).filter(|_| whole && field.changed()) {
                    *c = new;
                }
                if field.has_focus() {
                    ui.data_mut(|d| d.insert_temp(id, code));
                } else {
                    ui.data_mut(|d| d.remove::<String>(id));
                }
            });
        });
    *c != before
}
/// Where a point chooses one or two things from 0 to 1, by hand or with the arrows.
fn surface(
    ui: &mut Ui,
    name: &str,
    height: f32,
    x: &mut f32,
    y: Option<&mut f32>,
    color: impl Fn(f32, f32) -> HsvaGamma,
) {
    let (r, resp) = ui.allocate_exact_size(vec2(SIDE, height), Sense::click_and_drag());
    let now = *x as f64;
    resp.widget_info(|| WidgetInfo::slider(true, now, name));
    let arrows = |less: Key, more: Key| {
        let presses = |k| ui.input(|i| i.num_presses(k)) as f32;
        if resp.has_focus() {
            (presses(more) - presses(less)) * 0.02
        } else {
            0.0
        }
    };
    let hand = resp.interact_pointer_pos();
    let across = hand.map_or(*x, |p| (p.x - r.left()) / r.width());
    *x = (across + arrows(Key::ArrowLeft, Key::ArrowRight)).clamp(0.0, 1.0);
    let up = y.map_or(0.5, |y| {
        let up = hand.map_or(*y, |p| (r.bottom() - p.y) / r.height());
        *y = (up + arrows(Key::ArrowDown, Key::ArrowUp)).clamp(0.0, 1.0);
        *y
    });
    if resp.has_focus() {
        let keep = egui::EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, keep));
    }
    let at = |u: f32, v: f32| pos2(r.left() + u * r.width(), r.bottom() - v * r.height());
    const N: u32 = 24;
    let mut m = egui::Mesh::default();
    for i in 0..=N {
        for j in 0..=N {
            let (u, v) = (i as f32 / N as f32, j as f32 / N as f32);
            m.colored_vertex(at(u, v), color(u, v).into());
            if i < N && j < N {
                let k = i * (N + 1) + j;
                m.add_triangle(k, k + 1, k + N + 1);
                m.add_triangle(k + 1, k + N + 1, k + N + 2);
            }
        }
    }
    let p = ui.painter();
    p.add(m);
    focus_ring(ui, &resp, r, 4);
    p.circle(at(*x, up), 7.0, color(*x, up), Stroke::new(2.0, Color32::WHITE));
}
