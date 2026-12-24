//! Widgets of the editor. All of them have a name for screen readers, show the focus and work with the keyboard.

use crate::theme::{mono, semibold, Tokens};
use crate::widgets::{color_button, mixer};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Key, Layout, Modifiers,
    Painter, Rect, Response, RichText, Role, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, Vec2,
    WidgetInfo,
};
use takeo_core::geom::Color;

pub const ROW: f32 = 32.0;
const R: u8 = 8;

pub fn col(c: Color) -> Color32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(b(c.r), b(c.g), b(c.b), b(c.a))
}
pub fn color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let f = |v: u8| v as f32 / 255.0;
    Color::rgba(f(r), f(g), f(b), f(a))
}
pub fn focus_ring(ui: &Ui, r: Rect, resp: &Response) {
    if resp.has_focus() {
        ui.painter().rect_stroke(
            r.expand(2.0),
            CornerRadius::same(R + 2),
            Stroke::new(1.5, Tokens::FOCUS),
            StrokeKind::Outside,
        );
    }
}
/// Text cut with an ellipsis at `width`, or nothing when only a scrap of it would fit.
pub fn elided(p: &Painter, at: Pos, text: &str, font: FontId, color: Color32, width: f32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = width.max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let g = p.layout_job(job);
    let r = at.1.anchor_size(at.0, g.size());
    // Two letters and an ellipsis say nothing.
    let stub = g.elided && g.rows.first().is_none_or(|r| r.glyphs.len() < 4);
    if !stub {
        p.galley(r.min, g, color);
    }
    r
}
pub type Pos = (egui::Pos2, Align2);

/// Title of a group of controls.
pub fn title(ui: &mut Ui, text: &str) {
    // The first of a page needs no distance from what is above.
    let first = ui.min_rect().height() < 2.0;
    ui.add_space(if first { 0.0 } else { 14.0 });
    ui.label(RichText::new(text).font(semibold(13.0)).color(Tokens::TEXT));
    ui.add_space(2.0);
}
pub fn note(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(Tokens::TEXT3)).wrap());
}

/// The value is the bar: label on the left, number on the right. Drag, arrows (Shift for finer steps) and double
/// click to go back to `default`.
pub struct Slide<'a> {
    pub label: &'a str,
    pub range: (f32, f32),
    pub default: f32,
    pub step: f32,
    pub fmt: &'a dyn Fn(f32) -> String,
}
impl Slide<'_> {
    pub fn show(&self, ui: &mut Ui, v: &mut f32) -> Response {
        let (rect, mut resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
        let (lo, hi) = self.range;
        let before = *v;
        let span = (hi - lo).max(f32::EPSILON);
        let pad = 5.0;
        if resp.dragged() || (resp.is_pointer_button_down_on() && resp.drag_started()) || resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                let k = ((p.x - rect.left() - pad) / (rect.width() - 2.0 * pad)).clamp(0.0, 1.0);
                *v = lo + k * span;
                if self.step > 0.0 {
                    *v = ((*v / self.step).round() * self.step).clamp(lo, hi);
                }
            }
        }
        if resp.double_clicked() {
            *v = self.default;
        }
        if resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let step = if self.step > 0.0 { self.step } else { span / 50.0 };
            let (l, r, fine) = ui.input(|i| {
                (
                    i.num_presses(Key::ArrowLeft),
                    i.num_presses(Key::ArrowRight),
                    i.modifiers.shift && self.step == 0.0,
                )
            });
            *v = (*v + (r as f32 - l as f32) * if fine { step / 5.0 } else { step }).clamp(lo, hi);
        }
        if *v != before {
            resp.mark_changed();
        }
        let text = (self.fmt)(*v);
        let (now, name) = (*v as f64, self.label);
        resp.widget_info(|| {
            let mut i = WidgetInfo::slider(ui.is_enabled(), now, name);
            i.current_text_value = Some((self.fmt)(now as f32));
            i
        });
        let hot = resp.hovered() || resp.dragged() || resp.has_focus();
        let p = ui.painter();
        p.rect_filled(rect, R, Tokens::BG2);
        let k = ((*v - lo) / span).clamp(0.0, 1.0);
        let x = rect.left() + pad + k * (rect.width() - 2.0 * pad);
        let filled = Rect::from_min_max(rect.min, pos2(x + 2.0, rect.bottom())).intersect(rect);
        if k > 0.0 {
            p.with_clip_rect(filled.intersect(ui.clip_rect())).rect_filled(
                rect,
                R,
                if hot { Tokens::BG4 } else { Tokens::BG3 },
            );
        }
        let value = p.text(
            pos2(rect.right() - 11.0, rect.center().y),
            Align2::RIGHT_CENTER,
            text,
            FontId::proportional(12.0),
            Tokens::TEXT2,
        );
        let name = elided(
            p,
            (pos2(rect.left() + 11.0, rect.center().y), Align2::LEFT_CENTER),
            self.label,
            FontId::proportional(12.5),
            Tokens::TEXT,
            value.left() - rect.left() - 19.0,
        );
        // Under the words the edge of the filled part is enough; a line there would cross them out.
        if hot || ![name, value].iter().any(|w| w.expand(3.0).x_range().contains(x)) {
            p.rect_filled(
                Rect::from_center_size(pos2(x, rect.center().y), vec2(2.0, 14.0)),
                1,
                if hot { Tokens::FOCUS } else { Tokens::TEXT3 },
            );
        }
        focus_ring(ui, rect, &resp);
        resp.on_hover_cursor(CursorIcon::ResizeHorizontal)
    }
}
pub fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

/// A row with a label and a switch; the whole row can be clicked.
pub fn switch(ui: &mut Ui, label: &str, on: &mut bool) -> Response {
    switch_hint(ui, label, "", on)
}
pub fn switch_hint(ui: &mut Ui, label: &str, hint: &str, on: &mut bool) -> Response {
    let w = ui.available_width();
    let text_w = w - 48.0;
    let name = ui
        .painter()
        .layout(label.to_owned(), FontId::proportional(13.0), Tokens::TEXT, text_w);
    let sub = (!hint.is_empty()).then(|| {
        ui.painter()
            .layout(hint.to_owned(), FontId::proportional(11.5), Tokens::TEXT3, text_w)
    });
    let h = name.size().y + sub.as_ref().map_or(0.0, |s| s.size().y + 2.0);
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, (h + 10.0).max(28.0)), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let state = *on;
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), state, label));
    let top = rect.center().y - h / 2.0;
    let name_h = name.size().y;
    let p = ui.painter();
    p.galley(pos2(rect.left(), top), name, Tokens::TEXT);
    if let Some(s) = sub {
        p.galley(pos2(rect.left(), top + name_h + 2.0), s, Tokens::TEXT3);
    }
    let pill = Rect::from_center_size(pos2(rect.right() - 17.0, top + name_h / 2.0), vec2(32.0, 18.0));
    let k = ui.ctx().animate_bool(resp.id, state);
    let base = if resp.hovered() { Tokens::BG4 } else { Tokens::BG3 };
    p.rect_filled(pill, 9, base.lerp_to_gamma(Tokens::FOCUS, k));
    p.circle_filled(
        pos2(
            egui::lerp(pill.left() + 9.0..=pill.right() - 9.0, k),
            pill.center().y,
        ),
        6.5,
        Tokens::TEXT2.lerp_to_gamma(Tokens::BG0, k),
    );
    focus_ring(ui, pill, &resp);
    resp
}

/// Up to four options side by side, more in rows of three. `label` names the group for screen readers.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, label: &str, v: &mut T, options: &[(T, &str)]) -> bool {
    let columns = if options.len() > 4 {
        3
    } else {
        options.len().max(1)
    };
    let h = ROW - 6.0;
    let size = vec2(
        ui.available_width(),
        h * options.len().div_ceil(columns) as f32 + 6.0,
    );
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, R, Tokens::BG2);
    let w = (rect.width() - 6.0) / columns as f32;
    let mut changed = false;
    for (i, (opt, text)) in options.iter().enumerate() {
        let at = vec2((i % columns) as f32 * w, (i / columns) as f32 * h);
        let r = Rect::from_min_size(rect.min + vec2(3.0, 3.0) + at, vec2(w, h));
        let resp = ui.interact(r, ui.scope_id().with((label, i)), Sense::click());
        let on = *v == *opt;
        resp.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, format!("{label}: {text}"))
        });
        if on {
            ui.painter().rect_filled(r, 6, Tokens::BG4);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 6, Tokens::BG3);
        }
        let c = if on { Tokens::TEXT } else { Tokens::TEXT2 };
        elided(
            ui.painter(),
            (r.center(), Align2::CENTER_CENTER),
            text,
            FontId::proportional(12.5),
            c,
            w - 8.0,
        );
        focus_ring(ui, r.shrink(1.0), &resp);
        if resp.clicked() && !on {
            *v = *opt;
            changed = true;
        }
    }
    changed
}

/// A line of controls of different heights with their middles aligned; `ui.horizontal` hangs the first ones too high.
pub fn line<T>(ui: &mut Ui, height: f32, f: impl FnOnce(&mut Ui) -> T) -> T {
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), f)
        .inner
}

/// The buttons at the end of a dialog, from the right.
pub fn actions<T>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> T) -> T {
    let size = vec2(ui.available_width(), 34.0);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), f)
        .inner
}
/// Two columns far enough apart to be read as two.
pub fn halves(ui: &mut Ui, f: impl FnOnce(&mut [Ui])) {
    ui.scope(|ui| {
        let x = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 32.0);
        ui.columns(2, |c| {
            c.iter_mut().for_each(|c| c.spacing_mut().item_spacing.x = x);
            f(c);
        });
    });
}

/// A picture to choose, with its name below.
pub fn tile(
    ui: &mut Ui,
    size: Vec2,
    selected: bool,
    label: &str,
    paint: impl FnOnce(&Painter, Rect),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size + vec2(0.0, 20.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), selected, label));
    let r = Rect::from_min_size(rect.min, size);
    frame(ui, r, selected, &resp, paint);
    // A long name gets a little smaller before it loses letters.
    let wide = |f: f32| {
        let font = FontId::proportional(f);
        ui.painter()
            .layout_no_wrap(label.into(), font, Tokens::TEXT)
            .size()
            .x
    };
    let font = [11.0, 10.5, 10.0]
        .into_iter()
        .find(|f| wide(*f) <= size.x + 7.0)
        .unwrap_or(10.0);
    elided(
        ui.painter(),
        (pos2(r.center().x, r.bottom() + 11.0), Align2::CENTER_CENTER),
        label,
        FontId::proportional(font),
        if selected { Tokens::TEXT } else { Tokens::TEXT2 },
        size.x + 7.0,
    );
    resp
}
/// The same without the text, which becomes a tooltip.
pub fn thumb(
    ui: &mut Ui,
    size: Vec2,
    selected: bool,
    label: &str,
    paint: impl FnOnce(&Painter, Rect),
) -> Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), selected, label));
    frame(ui, r, selected, &resp, paint);
    resp.on_hover_text(label)
}
fn frame(ui: &Ui, r: Rect, selected: bool, resp: &Response, paint: impl FnOnce(&Painter, Rect)) {
    let p = ui.painter();
    p.rect_filled(r, R, Tokens::BG2);
    // Inside the line around it, so nothing shows outside the round corners.
    paint(&ui.painter_at(r.shrink(0.75).intersect(ui.clip_rect())), r);
    let line = if selected {
        // A gap, for the pictures that have the colour of the line.
        let gap = Stroke::new(1.5, Tokens::BG1);
        p.rect_stroke(r.shrink(2.0), R - 2, gap, StrokeKind::Inside);
        Stroke::new(2.0, Tokens::FOCUS)
    } else if resp.hovered() {
        Stroke::new(1.0, Tokens::TEXT3)
    } else {
        Stroke::new(1.0, Tokens::LINE)
    };
    p.rect_stroke(r, R, line, StrokeKind::Inside);
    focus_ring(ui, r, resp);
}
/// Lays out equal cells in as many columns as fit; `f` gets the size of the picture.
pub fn grid<T>(ui: &mut Ui, columns: usize, ratio: f32, items: &[T], mut f: impl FnMut(&mut Ui, Vec2, &T)) {
    let gap = 8.0;
    let w = ((ui.available_width() - gap * (columns as f32 - 1.0)) / columns as f32).floor();
    let size = vec2(w, (w / ratio).round());
    for row in items.chunks(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for i in row {
                f(ui, size, i);
            }
        });
    }
}

/// Quiet button that fills the width.
pub fn wide(ui: &mut Ui, text: &str) -> Response {
    ui.add_sized(
        [ui.available_width(), ROW],
        egui::Button::new(RichText::new(text).size(13.0)).fill(Tokens::BG2),
    )
}
/// It stands out among those: what Takeo does by itself.
pub fn automatic(ui: &mut Ui, text: &str) -> Response {
    ui.add_sized(
        [ui.available_width(), 36.0],
        egui::Button::new(text)
            .fill(Tokens::BG3)
            .wrap_mode(egui::TextWrapMode::Extend),
    )
}
/// The confirming button of a step that is not *the* action of the screen: coral stays for that one.
pub fn strong(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).font(semibold(13.0)).color(Tokens::BG0))
            .fill(Tokens::FOCUS)
            .stroke(Stroke::NONE)
            .min_size(vec2(0.0, ROW)),
    )
}
/// No frame until the pointer is on it.
pub fn quiet(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(Tokens::TEXT2))
            .frame_when_inactive(false)
            .min_size(vec2(0.0, 28.0)),
    )
}
/// Icon with a state (a tool, a panel that is open).
pub fn icon_toggle(ui: &mut Ui, icon: &str, label: &str, on: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, label));
    let bg = if on {
        Tokens::BG4
    } else if resp.hovered() {
        Tokens::BG3
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(r, R, bg);
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(17.0),
        if on { Tokens::TEXT } else { Tokens::TEXT2 },
    );
    focus_ring(ui, r.shrink(1.0), &resp);
    resp.on_hover_text(label)
}

/// A field whose text belongs to the document. While it has the focus it keeps its own copy: the document cleans
/// what it receives, and a space being typed must not disappear under the cursor. Returns the new text.
pub struct Field<'a> {
    pub id: Id,
    pub label: &'a str,
    pub hint: &'a str,
    /// 1 is a single line.
    pub rows: usize,
}
impl Field<'_> {
    pub fn show(&self, ui: &mut Ui, value: &str) -> Option<String> {
        let focused = ui.memory(|m| m.has_focus(self.id));
        let kept: Option<String> = focused.then(|| ui.data(|d| d.get_temp(self.id))).flatten();
        let mut s = kept.unwrap_or_else(|| value.to_owned());
        let edit = if self.rows <= 1 {
            TextEdit::singleline(&mut s)
        } else {
            TextEdit::multiline(&mut s).desired_rows(self.rows)
        };
        let resp = ui.add(
            edit.id(self.id)
                .hint_text(RichText::new(self.hint).color(Tokens::TEXT3))
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(10, 7)),
        );
        let label = self.label;
        resp.widget_info(|| WidgetInfo::labeled(Role::TextInput, ui.is_enabled(), label));
        let changed = resp.changed();
        if resp.has_focus() {
            ui.data_mut(|d| d.insert_temp(self.id, s.clone()));
        } else {
            ui.data_mut(|d| d.remove::<String>(self.id));
        }
        changed.then_some(s)
    }
    /// With its name above.
    pub fn labelled(&self, ui: &mut Ui, value: &str) -> Option<String> {
        caption(ui, self.label);
        self.show(ui, value)
    }
}
pub fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).size(12.0).color(Tokens::TEXT2));
}

/// Label on the left, something on the right.
pub fn row<T>(ui: &mut Ui, label: &str, f: impl FnOnce(&mut Ui) -> T) -> T {
    ui.horizontal(|ui| {
        ui.set_min_height(ROW);
        ui.label(RichText::new(label).size(13.0).color(Tokens::TEXT));
        ui.with_layout(Layout::right_to_left(Align::Center), f).inner
    })
    .inner
}
/// A colour that can be changed, with the palette of the brand at hand.
pub fn color_row(ui: &mut Ui, label: &str, v: &mut Color, presets: &[Color]) -> bool {
    row(ui, label, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let mut changed = false;
        let mut c = col(*v);
        let r = ui.scope(|ui| {
            ui.spacing_mut().interact_size = vec2(24.0, 24.0);
            color_button(ui, &mut c)
        });
        let name = label.to_owned();
        r.inner
            .widget_info(|| WidgetInfo::labeled(Role::ColorWell, true, &name));
        if r.inner.changed() {
            *v = color(c);
            changed = true;
        }
        for (i, preset) in presets.iter().enumerate().rev() {
            if dot(ui, *preset, *v == *preset, &format!("{label} {}", i + 1)).clicked() {
                *v = *preset;
                changed = true;
            }
        }
        changed
    })
}
/// Samples of colour always in sight: `None` is no colour at all, and the last one opens every other.
pub fn swatches(
    ui: &mut Ui,
    label: &str,
    other: &str,
    now: Option<Color>,
    items: &[(Option<Color>, &str)],
) -> Option<Option<Color>> {
    const CELL: f32 = 24.0;
    const COLUMNS: usize = 8;
    let rows = (items.len() + 1).div_ceil(COLUMNS) as f32;
    let size = vec2(ui.available_width(), rows * (CELL + 6.0) - 6.0);
    let (all, _) = ui.allocate_exact_size(size, Sense::hover());
    let step = (all.width() - CELL) / (COLUMNS - 1) as f32;
    let base = ui.scope_id().with(label);
    let sample = |i: usize, on: bool, name: &str| {
        let at = vec2((i % COLUMNS) as f32 * step, (i / COLUMNS) as f32 * (CELL + 6.0));
        let r = Rect::from_min_size(all.min + at, Vec2::splat(CELL));
        let resp = ui.interact(r, base.with(i), Sense::click());
        let full = format!("{label}: {name}");
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, &full));
        if on || resp.hovered() || resp.has_focus() {
            let c = if on || resp.has_focus() {
                Tokens::FOCUS
            } else {
                Tokens::TEXT3
            };
            ui.painter().circle_stroke(r.center(), 11.5, Stroke::new(1.5, c));
        }
        resp.on_hover_text(name)
    };
    let mut chosen = None;
    for (i, (c, name)) in items.iter().enumerate() {
        let resp = sample(i, now == *c, name);
        let (p, at) = (ui.painter(), resp.rect.center());
        let edge = Stroke::new(1.0, Color32::from_white_alpha(50));
        match c {
            Some(c) => {
                p.circle(at, 9.0, col(*c), edge);
            }
            None => {
                p.circle(at, 9.0, Tokens::BG2, Stroke::new(1.0, Tokens::TEXT3));
                let d = vec2(5.0, -5.0);
                p.line_segment([at - d, at + d], Stroke::new(1.5, Tokens::DANGER));
            }
        }
        if resp.clicked() {
            chosen = Some(*c);
        }
    }
    let own = now.filter(|_| items.iter().all(|i| i.0 != now));
    let resp = sample(items.len(), own.is_some(), other);
    rainbow(ui.painter(), resp.rect.center(), 9.0);
    if let Some(c) = own {
        ui.painter()
            .circle(resp.rect.center(), 5.5, col(c), Stroke::new(1.5, Tokens::BG1));
    }
    let mut c = col(now.unwrap_or(Color::WHITE));
    if mixer(&resp, &mut c) {
        chosen = Some(Some(color(c)));
    }
    chosen
}
/// Every hue around a white middle.
fn rainbow(p: &Painter, c: egui::Pos2, r: f32) {
    let mut m = egui::Mesh::default();
    m.colored_vertex(c, Color32::WHITE);
    for i in 0..=24 {
        let k = i as f32 / 24.0;
        let hue = egui::ecolor::Hsva::new(k, 0.85, 1.0, 1.0);
        m.colored_vertex(c + Vec2::angled(k * std::f32::consts::TAU) * r, hue.into());
    }
    for i in 1..=24 {
        m.add_triangle(0, i, i + 1);
    }
    p.add(m);
    // A mesh has a hard edge.
    p.circle_stroke(c, r, Stroke::new(1.5, Tokens::BG1));
}
/// A round sample of a colour.
pub fn dot(ui: &mut Ui, c: Color, on: bool, label: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, label));
    ui.painter().circle(
        r.center(),
        8.0,
        col(c),
        Stroke::new(1.0, Color32::from_white_alpha(50)),
    );
    if on || resp.hovered() || resp.has_focus() {
        let s = if on || resp.has_focus() {
            Tokens::FOCUS
        } else {
            Tokens::TEXT3
        };
        ui.painter().circle_stroke(r.center(), 10.5, Stroke::new(1.5, s));
    }
    resp
}

/// Centred message for a panel with nothing in it yet.
pub fn empty(ui: &mut Ui, icon: &str, head: &str, body: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(28.0);
        ui.label(RichText::new(icon).size(26.0).color(Tokens::TEXT3));
        ui.add_space(4.0);
        ui.label(RichText::new(head).font(semibold(14.0)).color(Tokens::TEXT));
        ui.set_max_width(250.0);
        note(ui, body);
        ui.add_space(8.0);
    });
}
pub fn key_cap(ui: &mut Ui, text: &str) {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), mono(11.5), Tokens::TEXT);
    let (r, _) = ui.allocate_exact_size(vec2((g.size().x + 14.0).max(24.0), 22.0), Sense::hover());
    ui.painter().rect(
        r,
        5,
        Tokens::BG3,
        Stroke::new(1.0, Tokens::BG4),
        StrokeKind::Inside,
    );
    ui.painter().galley(r.center() - g.size() / 2.0, g, Tokens::TEXT);
}
/// Progress without a number says that something is happening; with one, how much is left.
pub fn bar(ui: &mut Ui, label: &str, k: Option<f32>) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::ProgressIndicator, true, label);
        i.value = k.map(|k| k as f64);
        i
    });
    ui.painter().rect_filled(r, 3, Tokens::BG3);
    if let Some(k) = k {
        let mut f = r;
        f.set_width((r.width() * k.clamp(0.0, 1.0)).max(6.0));
        ui.painter().rect_filled(f, 3, Tokens::FOCUS);
    }
}

/// Two-colour gradient, for samples of backgrounds. `angle` as in the document.
pub fn gradient(p: &Painter, r: Rect, a: Color32, b: Color32, angle: f32) {
    let d = Vec2::angled(angle.to_radians());
    let half = (r.width() * d.x.abs() + r.height() * d.y.abs()) / 2.0;
    let mut m = egui::Mesh::default();
    const N: u32 = 8;
    for j in 0..=N {
        for i in 0..=N {
            let q = pos2(
                egui::lerp(r.x_range(), i as f32 / N as f32),
                egui::lerp(r.y_range(), j as f32 / N as f32),
            );
            let k = ((q - r.center()).dot(d) / half.max(1e-3) + 1.0) / 2.0;
            m.colored_vertex(q, a.lerp_to_gamma(b, k.clamp(0.0, 1.0)));
        }
    }
    for j in 0..N {
        for i in 0..N {
            let k = j * (N + 1) + i;
            m.add_triangle(k, k + 1, k + N + 2);
            m.add_triangle(k, k + N + 2, k + N + 1);
        }
    }
    p.add(m);
    round_off(p, r);
}
/// Soft blobs, for samples of the moving background.
pub fn blobs(p: &Painter, r: Rect, colors: &[Color]) {
    let c = |i: usize| colors.get(i).copied().map_or(Tokens::BG2, col);
    p.rect_filled(r, R, c(0));
    let s = r.width().max(r.height());
    for (i, at) in [
        (1usize, vec2(0.25, 0.2)),
        (2, vec2(0.85, 0.75)),
        (3, vec2(0.1, 0.95)),
    ] {
        if i >= colors.len() {
            continue;
        }
        let center = r.min + at * r.size();
        let mut m = egui::Mesh::default();
        m.colored_vertex(center, c(i));
        for k in 0..=24 {
            let a = k as f32 / 24.0 * std::f32::consts::TAU;
            m.colored_vertex(center + Vec2::angled(a) * s * 0.62, Color32::TRANSPARENT);
        }
        for k in 1..=24 {
            m.add_triangle(0, k, k + 1);
        }
        p.add(m);
    }
    round_off(p, r);
}
/// Meshes have square corners: paints the panel over them.
fn round_off(p: &Painter, r: Rect) {
    let rad = R as f32;
    for (corner, sx, sy) in [
        (r.left_top(), 1.0, 1.0),
        (r.right_top(), -1.0, 1.0),
        (r.right_bottom(), -1.0, -1.0),
        (r.left_bottom(), 1.0, -1.0),
    ] {
        let c = corner + vec2(sx * rad, sy * rad);
        let mut m = egui::Mesh::default();
        m.colored_vertex(corner, Tokens::BG1);
        for i in 0..=6 {
            let a = i as f32 / 6.0 * std::f32::consts::FRAC_PI_2;
            m.colored_vertex(c - vec2(sx * a.cos(), sy * a.sin()) * (rad - 0.7), Tokens::BG1);
        }
        for i in 1..=6 {
            m.add_triangle(0, i, i + 1);
        }
        p.add(Shape::mesh(m));
    }
}

/// Whether single-key shortcuts may act: nobody is typing.
pub fn keys_free(ui: &Ui) -> bool {
    !ui.ctx().text_edit_focused()
}
pub fn pressed(ui: &Ui, m: Modifiers, k: Key) -> bool {
    ui.input_mut(|i| i.consume_key(m, k))
}
