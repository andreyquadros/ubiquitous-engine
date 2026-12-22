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
