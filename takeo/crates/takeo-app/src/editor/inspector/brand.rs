//! Colours, font and logo that titles, captions and marks take by default.

use super::{choose, elements::FONTS, tune};
use crate::editor::desk::{Ask, Desk};
use crate::editor::kit::{self, Field};
use crate::editor::text::*;
use crate::icons::regular as ic;
use crate::theme::Tokens;
use egui::{RichText, Ui};
use takeo_core::geom::Color;
use takeo_core::ops::EditOp;

const PAIRS: [(u32, u32); 6] = [
    (0xFF5A36, 0x4B5BFF),
    (0x7A5CFF, 0xFF7AC6),
    (0x0FA37F, 0x0B4F6C),
    (0x2F6BFF, 0x20C7F2),
    (0xFFB020, 0xF0532D),
    (0xE5484D, 0x5B2333),
];

pub fn show(ui: &mut Ui, d: &mut Desk) {
    kit::note(ui, t(K::BrandHint));
    let set = |brand| EditOp::SetBrand { brand };
    tune(d, d.p().brand.clone(), set, |b| {
        let f = Field {
            id: egui::Id::unique("brand-name"),
            label: t(K::BrandName),
            hint: t(K::BrandNameHint),
            rows: 1,
        };
        if let Some(s) = f.labelled(ui, &b.name) {
            b.name = s;
        }
        kit::title(ui, t(K::Colors));
        kit::grid(ui, 6, 1.0, &PAIRS, |ui, size, (x, y)| {
            let (x, y) = (Color::hex(*x), Color::hex(*y));
            let on = b.primary == x && b.secondary == y;
            let name = format!("{} {}", x.to_hex(), y.to_hex());
            if kit::thumb(ui, size, on, &name, |p, r| {
                kit::gradient(p, r, kit::col(x), kit::col(y), 45.0)
            })
            .clicked()
            {
                (b.primary, b.secondary) = (x, y);
            }
        });
        kit::color_row(ui, t(K::ColorMain), &mut b.primary, &[]);
        kit::color_row(ui, t(K::ColorSecond), &mut b.secondary, &[]);
        kit::color_row(ui, t(K::TextColor), &mut b.text, &[]);
        kit::title(ui, t(K::Font));
        choose(ui, t(K::Font), &mut b.font, &FONTS);
        kit::title(ui, t(K::Logo));
    });
    match d.p().brand.logo.clone() {
        Some(path) => {
            let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
            kit::row(ui, "", |ui| {
                if crate::widgets::icon_button(ui, ic::TRASH, t(K::Remove)).clicked() {
                    tune(d, d.p().brand.clone(), set, |b| b.logo = None);
                }
                if ui.button(t(K::Replace)).clicked() {
                    d.ask = Some(Ask::PickLogo);
                }
                ui.add(egui::Label::new(RichText::new(name).color(Tokens::TEXT2)).truncate());
            });
        }
        None => {
            if kit::wide(ui, &format!("{}  {}", ic::IMAGE, t(K::LogoPick))).clicked() {
                d.ask = Some(Ask::PickLogo);
            }
            kit::note(ui, t(K::LogoHint));
        }
    }
}
