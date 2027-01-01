//! Design tokens, embedded fonts and egui style.
use egui::epaint::text::VariationCoords;
use egui::style::{HandleShape, Selection, WidgetVisuals, Widgets};
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Margin, Shadow, Stroke,
    TextStyle, Theme, Vec2, Visuals,
};
use std::sync::Arc;

pub struct Tokens;
#[rustfmt::skip]
impl Tokens {
    // Neutrals carry the indigo of the brand.
    pub const BG0: Color32 = Color32::from_rgb(0x0B, 0x0E, 0x22); // window / stage
    pub const BG1: Color32 = Color32::from_rgb(0x12, 0x15, 0x2D); // panels
    pub const BG2: Color32 = Color32::from_rgb(0x1A, 0x1E, 0x3B); // cards, inputs, lanes
    pub const BG3: Color32 = Color32::from_rgb(0x25, 0x2A, 0x4E); // hover
    pub const BG4: Color32 = Color32::from_rgb(0x33, 0x3A, 0x66); // pressed
    pub const LINE: Color32 = Color32::from_rgb(0x26, 0x2B, 0x4B);
    pub const TEXT: Color32 = Color32::from_rgb(0xF1, 0xF2, 0xFA);
    pub const TEXT2: Color32 = Color32::from_rgb(0xB4, 0xB9, 0xD6);
    pub const TEXT3: Color32 = Color32::from_rgb(0x8A, 0x90, 0xB4);
    /// Coral is the triangle of the logo: only for the one main action of a screen, and for recording.
    pub const ACCENT: Color32 = Color32::from_rgb(0xFF, 0x5A, 0x36);
    pub const ACCENT_HOT: Color32 = Color32::from_rgb(0xFF, 0x74, 0x55);
    pub const ACCENT_DOWN: Color32 = Color32::from_rgb(0xE8, 0x41, 0x2B);
    pub const ON_ACCENT: Color32 = Color32::from_rgb(0x1E, 0x06, 0x02);
    pub const REC: Color32 = Self::ACCENT;
    /// Selection, focus, links and values.
    pub const FOCUS: Color32 = Color32::from_rgb(0x9A, 0xA4, 0xFF);
    /// What is turned on: the indigo of the brand, strong enough for white on top.
    pub const SELECT: Color32 = Color32::from_rgb(0x5B, 0x67, 0xE8);
    pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x7A);
    pub const OK: Color32 = Color32::from_rgb(0x4F, 0xCB, 0x8E);
    pub const WARN: Color32 = Color32::from_rgb(0xF2, 0xB6, 0x4C);
    pub const VIDEO: Color32 = Color32::from_rgb(0x4A, 0x5C, 0xD6);
    pub const AUDIO: Color32 = Color32::from_rgb(0x2C, 0x9A, 0x74);
    pub const MUSIC: Color32 = Color32::from_rgb(0x8A, 0x5B, 0xD0);
    pub const CAPTION: Color32 = Color32::from_rgb(0xC8, 0x8E, 0x2E);
    pub const ZOOM: Color32 = Color32::from_rgb(0xC4, 0x57, 0x86);
    pub const OVERLAY: Color32 = Color32::from_rgb(0x2F, 0x8F, 0xB8);
}

pub const RADIUS: u8 = 8;

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("ui-semibold".into()))
}
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

static INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Variable.ttf");
static SORA: &[u8] = include_bytes!("../assets/fonts/Sora-Variable.ttf");
static JBMONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Variable.ttf");

/// The same variable TTF is registered once per weight; `from_static` means the bytes are never copied.
pub fn font_definitions() -> FontDefinitions {
    let mut f = FontDefinitions::empty();
    let mut face = |name: &str, bytes: &'static [u8], axes: &[(&[u8; 4], f32)]| {
        let tweak = FontTweak {
            coords: VariationCoords::new(axes.iter().map(|(t, v)| (*t, *v))),
            ..Default::default()
        };
        f.font_data.insert(
            name.to_owned(),
            Arc::new(FontData::from_static(bytes).tweak(tweak)),
        );
    };
    face("inter-430", INTER, &[(b"wght", 430.0)]);
    face("inter-600", INTER, &[(b"wght", 600.0)]);
    face("sora-600", SORA, &[(b"wght", 600.0)]);
    face("jbmono-450", JBMONO, &[(b"wght", 450.0)]);

    f.families
        .insert(FontFamily::Proportional, vec!["inter-430".into()]);
    f.families.insert(
        FontFamily::Monospace,
        vec!["jbmono-450".into(), "inter-430".into()],
    );
    // Regular icons go second in Proportional, so "{icon} text" works in any label.
    crate::icons::regular::add_to_fonts(&mut f);
    crate::icons::fill::add_as_family(&mut f);
    // Our regular and fill lists are disjoint, so the fill face can be a plain fallback too: no per-call family switch.
    let fill = f
        .families
        .keys()
        .find_map(|k| match k {
            FontFamily::Name(n) if n.ends_with("::fill") => Some(n.to_string()),
            _ => None,
        })
        .expect("fill icons");
    f.families.get_mut(&FontFamily::Proportional).unwrap().push(fill);
    // Families derived from Proportional, with another text face first, keep the icon fallback.
    let tail: Vec<String> = f.families[&FontFamily::Proportional][1..].to_vec();
    for (family, first) in [("ui-semibold", "inter-600"), ("display", "sora-600")] {
        let mut v = vec![first.to_owned()];
        v.extend(tail.iter().cloned());
        v.push("inter-430".into());
        f.families.insert(FontFamily::Name(family.into()), v);
    }
    f
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(font_definitions());
    // Dark only: otherwise egui follows the OS theme and would show its stock light style.
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.style_mut_of(Theme::Dark, |s| {
        s.visuals = visuals();
        s.text_styles = [
            (TextStyle::Heading, display(18.0)),
            (TextStyle::Body, FontId::proportional(13.0)),
            (TextStyle::Button, FontId::proportional(13.0)),
            (TextStyle::Small, FontId::proportional(11.0)),
            (TextStyle::Monospace, mono(12.0)),
        ]
        .into();
        let sp = &mut s.spacing;
        sp.item_spacing = Vec2::new(8.0, 8.0);
        sp.button_padding = Vec2::new(10.0, 6.0);
        sp.interact_size = Vec2::new(32.0, 28.0);
        sp.window_margin = Margin::same(16);
        sp.menu_margin = Margin::same(6);
        sp.slider_width = 150.0;
        sp.slider_rail_height = 4.0;
        sp.icon_width = 16.0;
        sp.icon_width_inner = 9.0;
        sp.combo_width = 120.0;
        s.interaction.tooltip_delay = 0.35;
        // Labels steal drags otherwise (text selection), which is wrong for a tool UI.
        s.interaction.selectable_labels = false;
        s.animation_time = 0.10;
    });
    // A slow hand presses a button too, and so does a quick one on a computer that is busy recording. Only the menu of a
    // long touch is lost, which has a button of its own.
    ctx.options_mut(|o| o.input_options.max_click_duration = f64::INFINITY);
}

fn visuals() -> Visuals {
    let r = CornerRadius::same(RADIUS);
    let w = |fill: Color32, line: Color32, text: Color32| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0, line),
        corner_radius: r,
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    };
    let mut v = Visuals::dark();
    v.widgets = Widgets {
        noninteractive: w(Tokens::BG1, Tokens::LINE, Tokens::TEXT2),
        inactive: w(Tokens::BG2, Tokens::LINE, Tokens::TEXT),
        hovered: w(Tokens::BG3, Tokens::BG4, Tokens::TEXT),
        active: w(Tokens::BG4, Tokens::FOCUS, Tokens::TEXT),
        open: w(Tokens::BG3, Tokens::BG4, Tokens::TEXT),
    };
    v.selection = Selection {
        bg_fill: Tokens::FOCUS.linear_multiply(0.30),
        stroke: Stroke::new(1.0, Tokens::FOCUS),
    };
    v.hyperlink_color = Tokens::FOCUS;
    v.faint_bg_color = Tokens::BG2;
    v.extreme_bg_color = Tokens::BG0;
    v.text_edit_bg_color = Some(Tokens::BG0);
    v.weak_text_color = Some(Tokens::TEXT3);
    v.warn_fg_color = Tokens::WARN;
    v.error_fg_color = Tokens::DANGER;
    v.panel_fill = Tokens::BG1;
    v.window_fill = Tokens::BG2;
    v.window_stroke = Stroke::new(1.0, Tokens::BG4);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    v.slider_trailing_fill = true;
    v.handle_shape = HandleShape::Circle;
    v
}
