//! What an animated highlight says and how it looks.

use super::elements::color;
use crate::editor::geometry::SIZES;
use crate::editor::kit::{self, percent, Field, Slide};
use crate::editor::stage::text_field;
use crate::editor::text::*;
use crate::i18n::lang;
use crate::icons::regular as ic;
use crate::theme::Tokens;
use egui::{
    pos2, vec2, Color32, FontId, Id as UiId, Painter, Rect, Role, Sense, Stroke, Ui, Vec2, WidgetInfo,
};
use takeo_core::geom::Color;
use takeo_core::icons;
use takeo_core::model::{Highlight, HighlightLook, Id};

const LOOKS: [(HighlightLook, K, &str); 4] = [
    (HighlightLook::Phrase, K::HlPhrase, ic::QUOTES),
    (HighlightLook::Number, K::NumberLabel, ic::HASH),
    (HighlightLook::List, K::HlList, ic::LIST_NUMBERS),
    (HighlightLook::Compare, K::HlCompare, ic::ARROWS_LEFT_RIGHT),
];

pub fn show(ui: &mut Ui, h: &mut Highlight, id: &Id, brand: Color, presets: &[Color]) {
    kit::grid(ui, 4, 1.3, &LOOKS, |ui, size, (look, name, icon)| {
        let paint = |p: &Painter, r: Rect| {
            let font = FontId::proportional(20.0);
            p.text(r.center(), egui::Align2::CENTER_CENTER, *icon, font, Tokens::TEXT);
        };
        if kit::tile(ui, size, h.look == *look, t(*name), paint).clicked() {
            h.look = *look;
        }
    });
    let field = |id: UiId, label, rows| Field {
        id,
        label,
        hint: "",
        rows,
    };
    let own = |name: &str| UiId::unique((name.to_owned(), id));
    let one_line = |s: &str| s.split('\n').collect::<Vec<_>>().join(" ");
    match h.look {
        HighlightLook::Phrase => {
            if let Some(s) = field(text_field(), t(K::ElText), 3).labelled(ui, &h.text) {
                h.text = s;
            }
            kit::note(ui, t(K::HlMarks));
        }
        HighlightLook::Number => {
            if let Some(s) = field(text_field(), t(K::NumberLabel), 1).labelled(ui, &one_line(&h.text)) {
                h.text = s;
            }
        }
        HighlightLook::List => {
            if let Some(s) = field(text_field(), t(K::HlItems), 5).labelled(ui, &h.text) {
                h.text = s;
            }
        }
        HighlightLook::Compare => {
            let (old, new) = h.text.split_once('\n').unwrap_or((&h.text, ""));
            let (old, new) = (old.to_owned(), one_line(new));
            let before = field(text_field(), t(K::HlBefore), 1).labelled(ui, &old);
            let after = field(own("after"), t(K::HlAfter), 1).labelled(ui, &new);
            if before.is_some() || after.is_some() {
                h.text = format!("{}\n{}", before.unwrap_or(old), after.unwrap_or(new));
            }
        }
    }
    if let Some(s) = field(own("kicker"), t(K::CardKicker), 1).labelled(ui, &h.kicker) {
        h.kicker = s;
    }
    if let Some(s) = field(own("detail"), t(K::HlDetail), 1).labelled(ui, &h.detail) {
        h.detail = s;
    }
    ui.add_space(4.0);
    choose_icon(ui, &mut h.icon);
    color(ui, &mut h.color, brand, presets);

    kit::title(ui, t(K::HlPlace));
    kit::switch_hint(ui, t(K::HlFull), t(K::HlFullHint), &mut h.full);
    if !h.full {
        Slide {
            label: t(K::Size),
            range: SIZES,
            default: 1.0,
            step: 0.0,
            fmt: &percent,
        }
        .show(ui, &mut h.size);
        if h.at.is_none() {
            kit::note(ui, t(K::HlPlaceFound));
        } else if kit::wide(ui, t(K::HlPlaceFind)).clicked() {
            h.at = None;
        }
    }
}

/// `None` for one that does not exist, or for no icon.
fn name_of(icon: &str) -> Option<&'static str> {
    let i = NAMES.iter().find(|i| i.0 == icon)?;
    Some([i.1, i.2][lang() as usize])
}
fn paint(p: &Painter, r: Rect, icon: &str, c: Color32) {
    let side = r.width().min(r.height());
    let r = Rect::from_center_size(r.center(), Vec2::splat(side));
    let line = Stroke::new(side * icons::WEIGHT, c);
    for s in icons::strokes(icon).into_iter().flatten() {
        p.line(s.iter().map(|q| r.min + vec2(q.x, q.y) * side).collect(), line);
    }
}
/// The one there is, which opens all the others.
fn choose_icon(ui: &mut Ui, icon: &mut String) {
    const CELL: f32 = 34.0;
    const COLUMNS: usize = 7;
    const GAP: f32 = 6.0;
    let none = t(K::HlNoIcon);
    kit::row(ui, t(K::HlIcon), |ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(64.0, 30.0), Sense::click());
        let now = name_of(icon).unwrap_or(none);
        resp.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("{}: {now}", t(K::HlIcon))));
        let base = if resp.hovered() { Tokens::BG4 } else { Tokens::BG3 };
        ui.painter().rect_filled(r, 7, base);
        let at = Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), Vec2::splat(20.0));
        if icon.is_empty() {
            nothing(ui.painter(), at);
        } else {
            paint(ui.painter(), at, icon, Tokens::TEXT);
        }
        ui.painter().text(
            pos2(r.right() - 14.0, r.center().y),
            egui::Align2::CENTER_CENTER,
            ic::CARET_DOWN,
            FontId::proportional(12.0),
            Tokens::TEXT2,
        );
        kit::focus_ring(ui, r, &resp);
        egui::Popup::menu(&resp)
            .frame(egui::Frame::popup(ui.style()).inner_margin(10))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let width = COLUMNS as f32 * (CELL + GAP) + 6.0;
                ui.set_width(width);
                ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                egui::ScrollArea::vertical().max_height(272.0).show(ui, |ui| {
                    let all = std::iter::once("").chain(NAMES.iter().map(|i| i.0));
                    for row in all.collect::<Vec<_>>().chunks(COLUMNS) {
                        ui.horizontal(|ui| {
                            for name in row {
                                let on = icon == name;
                                let label = name_of(name).unwrap_or(none);
                                let r = kit::thumb(ui, Vec2::splat(CELL), on, label, |p, r| {
                                    let r = r.shrink(7.0);
                                    match name.is_empty() {
                                        true => nothing(p, r),
                                        false => paint(p, r, name, Tokens::TEXT),
                                    }
                                });
                                if r.clicked() {
                                    *icon = name.to_string();
                                    ui.close();
                                }
                            }
                        });
                    }
                });
            });
    });
}
fn nothing(p: &Painter, r: Rect) {
    let line = Stroke::new(1.5, Tokens::TEXT3);
    p.circle(r.center(), r.width() * 0.4, Color32::TRANSPARENT, line);
    let k = r.width() * 0.4 * std::f32::consts::FRAC_1_SQRT_2;
    p.line_segment([r.center() + vec2(-k, k), r.center() + vec2(k, -k)], line);
}

/// The icons there are, by subject, with what they are called.
const NAMES: [(&str, &str, &str); 110] = [
    ("star", "Estrela", "Star"),
    ("lightbulb", "Lâmpada", "Light bulb"),
    ("target", "Alvo", "Target"),
    ("trophy", "Troféu", "Trophy"),
    ("rocket", "Foguete", "Rocket"),
    ("zap", "Raio", "Lightning"),
    ("flame", "Fogo", "Flame"),
    ("sparkles", "Brilhos", "Sparkles"),
    ("flag", "Bandeira", "Flag"),
    ("megaphone", "Megafone", "Megaphone"),
    ("bell", "Sino", "Bell"),
    ("triangle-alert", "Atenção", "Warning"),
    ("info", "Informação", "Information"),
    ("circle-question-mark", "Pergunta", "Question"),
    ("quote", "Aspas", "Quotation marks"),
    ("check", "Certo", "Check"),
    ("circle-check", "Certo, no círculo", "Check, in a circle"),
    ("x", "Errado", "Cross"),
    ("circle-x", "Errado, no círculo", "Cross, in a circle"),
    ("thumbs-up", "Joinha", "Thumbs up"),
    ("heart", "Coração", "Heart"),
    ("gift", "Presente", "Gift"),
    ("puzzle", "Quebra-cabeça", "Puzzle"),
    ("brain", "Cérebro", "Brain"),
    ("eye", "Olho", "Eye"),
    ("clock", "Relógio", "Clock"),
    ("timer", "Cronômetro", "Stopwatch"),
    ("hourglass", "Ampulheta", "Hourglass"),
    ("calendar", "Calendário", "Calendar"),
    ("repeat", "Repetir", "Repeat"),
    ("refresh-cw", "Atualizar", "Refresh"),
    ("trending-up", "Em alta", "Going up"),
    ("trending-down", "Em queda", "Going down"),
    ("chart-column", "Gráfico de barras", "Bar chart"),
    ("chart-pie", "Gráfico de pizza", "Pie chart"),
    ("percent", "Porcentagem", "Percent"),
    ("calculator", "Calculadora", "Calculator"),
    ("scale", "Balança", "Scales"),
    ("banknote", "Dinheiro", "Money"),
    ("coins", "Moedas", "Coins"),
    ("piggy-bank", "Cofrinho", "Piggy bank"),
    ("wallet", "Carteira", "Wallet"),
    ("credit-card", "Cartão", "Card"),
    ("shopping-cart", "Carrinho", "Cart"),
    ("tag", "Etiqueta", "Tag"),
    ("list-checks", "Lista", "Checklist"),
    ("file-text", "Documento", "Document"),
    ("folder", "Pasta", "Folder"),
    ("book-open", "Livro", "Book"),
    ("graduation-cap", "Formatura", "Graduation cap"),
    ("pencil", "Lápis", "Pencil"),
    ("layers", "Camadas", "Layers"),
    ("link", "Link", "Link"),
    ("search", "Busca", "Search"),
    ("map-pin", "Lugar no mapa", "Place on a map"),
    ("arrow-right", "Seta", "Arrow"),
    ("monitor", "Monitor", "Monitor"),
    ("laptop", "Notebook", "Laptop"),
    ("smartphone", "Celular", "Smartphone"),
    ("phone", "Telefone", "Telephone"),
    ("keyboard", "Teclado", "Keyboard"),
    ("mouse-pointer-click", "Clique", "Click"),
    ("printer", "Impressora", "Printer"),
    ("database", "Banco de dados", "Database"),
    ("code", "Código", "Code"),
    ("terminal", "Terminal", "Terminal"),
    ("cloud", "Nuvem", "Cloud"),
    ("wifi", "Wi-Fi", "Wi-Fi"),
    ("globe", "Globo", "Globe"),
    ("download", "Baixar", "Download"),
    ("upload", "Enviar", "Upload"),
    ("save", "Salvar", "Save"),
    ("trash-2", "Lixeira", "Trash"),
    ("settings", "Engrenagem", "Gear"),
    ("wrench", "Chave inglesa", "Wrench"),
    ("lock", "Cadeado", "Lock"),
    ("key-round", "Chave", "Key"),
    ("shield-check", "Escudo", "Shield"),
    ("user", "Pessoa", "Person"),
    ("users", "Pessoas", "People"),
    ("handshake", "Aperto de mãos", "Handshake"),
    ("hand", "Mão", "Hand"),
    ("message-circle", "Mensagem", "Message"),
    ("mail", "E-mail", "E-mail"),
    ("mic", "Microfone", "Microphone"),
    ("camera", "Câmera", "Camera"),
    ("video", "Vídeo", "Video"),
    ("image", "Imagem", "Image"),
    ("music", "Música", "Music"),
    ("play", "Reproduzir", "Play"),
    ("house", "Casa", "House"),
    ("building-2", "Prédio", "Building"),
    ("car", "Carro", "Car"),
    ("truck", "Caminhão", "Truck"),
    ("tractor", "Trator", "Tractor"),
    ("plane", "Avião", "Plane"),
    ("leaf", "Folha", "Leaf"),
    ("sprout", "Broto", "Sprout"),
    ("sun", "Sol", "Sun"),
    ("droplet", "Gota", "Drop"),
    ("atom", "Átomo", "Atom"),
    ("flask-conical", "Frasco", "Flask"),
    ("microscope", "Microscópio", "Microscope"),
    ("dna", "DNA", "DNA"),
    ("stethoscope", "Estetoscópio", "Stethoscope"),
    ("dumbbell", "Halter", "Dumbbell"),
    ("utensils", "Talheres", "Cutlery"),
    ("bed", "Cama", "Bed"),
    ("baby", "Bebê", "Baby"),
    ("dog", "Cachorro", "Dog"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_icon_has_a_name_of_its_own() {
        let named: HashSet<&str> = NAMES.iter().map(|i| i.0).collect();
        assert_eq!(named, icons::names().collect());
        for names in [NAMES.map(|i| i.1), NAMES.map(|i| i.2)] {
            assert_eq!(
                names.iter().collect::<HashSet<_>>().len(),
                NAMES.len(),
                "two with the same name"
            );
        }
    }
}
