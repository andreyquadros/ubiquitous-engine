//! Captions: on or off, five looks shown alive, language, size and place.

use super::tune;
use crate::editor::desk::{Ask, Desk};
use crate::editor::kit::{self, percent, Slide};
use crate::editor::text::*;
use crate::icons::regular as ic;
use crate::theme::{display, Tokens};
use egui::{pos2, vec2, Align2, Color32, Painter, Rect, Ui};
use takeo_core::model::*;
use takeo_core::ops::EditOp;

/// Languages by their own name.
pub const LANGS: [(&str, &str); 6] = [
    ("pt", "Português"),
    ("en", "English"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
];
pub fn lang_name(code: &str) -> String {
    let short = code.split('-').next().unwrap_or(code);
    LANGS
        .iter()
        .find(|l| l.0 == short)
        .map_or_else(|| code.to_uppercase(), |l| l.1.to_owned())
}

const TEMPLATES: [(CaptionTemplate, K); 5] = [
    (CaptionTemplate::Karaoke, K::CapKaraoke),
    (CaptionTemplate::Pill, K::CapPill),
    (CaptionTemplate::Pop, K::CapPop),
    (CaptionTemplate::Reveal, K::CapReveal),
    (CaptionTemplate::Classic, K::CapClassic),
];

/// Three words with the third of a second each: enough to see how the template moves.
fn sample(p: &Painter, r: Rect, k: CaptionTemplate, now: usize, color: Color32, hi: Color32) {
    p.rect_filled(r, 8, Tokens::BG0);
    let words = t(K::CapSample).split(' ').collect::<Vec<_>>();
    let on = now % (words.len() + 1);
    if k == CaptionTemplate::Pop {
        let w = words[on.min(words.len() - 1)].to_uppercase();
        p.text(r.center(), Align2::CENTER_CENTER, w, display(22.0), hi);
        return;
    }
    let f = display(13.5);
    let galleys: Vec<_> = words
        .iter()
        .map(|w| p.layout_no_wrap((*w).to_owned(), f.clone(), color))
        .collect();
    let gap = 5.0;
    let total: f32 = galleys.iter().map(|g| g.size().x).sum::<f32>() + gap * (words.len() - 1) as f32;
    let mut x = r.center().x - total / 2.0;
    for (i, g) in galleys.into_iter().enumerate() {
        let at = pos2(x, r.center().y - g.size().y / 2.0);
        let q = Rect::from_min_size(at, g.size());
        x += g.size().x + gap;
        let mut c = color;
        match k {
            CaptionTemplate::Karaoke if i == on => c = hi,
            CaptionTemplate::Pill if i == on => {
                p.rect_filled(q.expand2(vec2(3.5, 1.5)), 5, hi);
                c = kit::col(kit::color(hi).readable_on());
            }
            CaptionTemplate::Reveal if i > on => c = color.gamma_multiply(0.12),
            _ => {}
        }
        p.galley_with_override_text_color(at, g, c);
    }
}

pub fn show(ui: &mut Ui, d: &mut Desk, ai: bool) {
    let set = |captions| EditOp::SetCaptions { captions };
    let spoken = d
        .p()
        .takes
        .iter()
        .any(|t| t.transcript.as_ref().is_some_and(|t| !t.words.is_empty()));
    if !spoken {
        kit::empty(ui, ic::SUBTITLES, t(K::NoCaptions), t(K::NoCaptionsHint));
        ui.vertical_centered(|ui| {
            if kit::strong(ui, t(K::AutoEdit)).clicked() {
                d.ask = Some(Ask::AutoEdit);
            }
        });
        return;
    }
    tune(d, d.p().captions.clone(), set, |c| {
        kit::switch(ui, t(K::ShowCaptions), &mut c.enabled);
    });
    if !d.p().captions.enabled {
        return;
    }
    kit::title(ui, t(K::CapStyle));
    let brand = d.p().brand.primary;
    let presets = super::palette(d.p());
    let time = ui.input(|i| i.time);
    let now = (time / 0.45) as usize;
    // Only the instant at which the word changes is worth a new picture.
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64(0.45 - time % 0.45 + 0.005));
    tune(d, d.p().captions.clone(), set, |c| {
        let hi = kit::col(c.highlight.unwrap_or(brand));
        let color = kit::col(c.color);
        let is = c.template;
        kit::grid(ui, 2, 2.1, &TEMPLATES, |ui, size, (k, name)| {
            let r = kit::tile(ui, size, is == *k, t(*name), |p, r| {
                sample(p, r, *k, now, color, hi)
            });
            if r.clicked() {
                c.template = *k;
            }
        });
        ui.add_space(4.0);
        Slide {
            label: t(K::Size),
            range: (0.025, 0.12),
            default: CaptionStyle::default().size,
            step: 0.0,
            fmt: &|v| percent(v / CaptionStyle::default().size),
        }
        .show(ui, &mut c.size);
        kit::segments(
            ui,
            t(K::Position),
            &mut c.position,
            &[
                (CaptionPosition::Top, t(K::PosTop)),
                (CaptionPosition::Middle, t(K::PosMiddle)),
                (CaptionPosition::Bottom, t(K::PosBottom)),
            ],
        );
        kit::color_row(ui, t(K::TextColor), &mut c.color, &presets);
        if matches!(
            c.template,
            CaptionTemplate::Karaoke | CaptionTemplate::Pill | CaptionTemplate::Pop
        ) {
            let mut v = c.highlight.unwrap_or(brand);
            if kit::color_row(ui, t(K::SpokenColor), &mut v, &presets) {
                c.highlight = (v != brand).then_some(v);
            }
        }
        Slide {
            label: t(K::BoxBehind),
            range: (0.0, 1.0),
            default: CaptionStyle::default().background,
            step: 0.0,
            fmt: &percent,
        }
        .show(ui, &mut c.background);
        super::choose(ui, t(K::Font), &mut c.font, &super::elements::FONTS);
        kit::switch(ui, t(K::Uppercase), &mut c.uppercase);
        let mut one = c.max_lines <= 1;
        if kit::switch(ui, t(K::OneLine), &mut one).changed() {
            c.max_lines = if one { 1 } else { 2 };
        }
    });

    kit::title(ui, t(K::Language));
    let mut said: Vec<String> = vec![];
    let mut have: Vec<String> = vec![];
    for take in &d.p().takes {
        if let Some(t) = take.transcript.as_ref().filter(|t| !t.words.is_empty()) {
            said.push(t.lang.clone());
        }
        have.extend(take.translations.iter().map(|t| t.lang.clone()));
    }
    have.sort();
    have.dedup();
    let original = said.first().cloned().unwrap_or_default();
    let name = if original.is_empty() {
        t(K::LangOriginal).to_owned()
    } else {
        tf(K::LangSpoken, &[("lang", &lang_name(&original))])
    };
    tune(d, d.p().captions.clone(), set, |c| {
        if ui.radio(c.lang.is_none(), name).clicked() {
            c.lang = None;
        }
        for l in &have {
            if ui.radio(c.lang.as_deref() == Some(l), lang_name(l)).clicked() {
                c.lang = Some(l.clone());
            }
        }
    });
    let short = |s: &str| s.split('-').next().unwrap_or(s).to_owned();
    if ai {
        ui.menu_button(format!("{}  {}", ic::TRANSLATE, t(K::TranslateTo)), |ui| {
            for (code, name) in LANGS {
                if short(&original) == code {
                    continue;
                }
                if ui.button(name).clicked() {
                    d.ask = Some(Ask::Translate(code.into()));
                    ui.close();
                }
            }
        });
    } else {
        super::elements::needs_ai(ui, d, t(K::TranslateNeedsAi));
    }
}
