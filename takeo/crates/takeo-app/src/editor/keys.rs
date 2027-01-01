//! Keyboard: what each key does and the sheet that lists them.

use super::kit;
use super::text::*;
use crate::theme::{display, Tokens};
use egui::{Align, Layout, RichText, Ui};

/// Written as the person sees it on this system.
pub fn command() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    }
}
/// Keys held together, and what they do.
type Line = (Vec<&'static str>, K);

fn groups() -> [(K, Vec<Line>); 4] {
    let c = command();
    [
        (
            K::KeysPlay,
            vec![
                (vec![t(K::KeySpace)], K::KeyPlay),
                (vec!["J", "K", "L"], K::KeyJkl),
                (vec!["←", "→"], K::KeyFrame),
                (vec!["Shift", "←", "→"], K::KeySecond),
                (vec!["Home", "End"], K::KeyEnds),
                (vec!["V"], K::Theater),
            ],
        ),
        (
            K::KeysEdit,
            vec![
                (vec!["S"], K::SplitHere),
                (vec!["Del"], K::KeyDelete),
                (vec!["I", "O"], K::KeyRange),
                (vec![c, "Z"], K::Undo),
                (vec![c, "Shift", "Z"], K::Redo),
                (vec!["Alt", "←", "→"], K::KeyNudge),
            ],
        ),
        (
            K::KeysAdd,
            vec![
                (vec!["Z"], K::ElZoom),
                (vec!["F"], K::LaneFull),
                (vec!["T"], K::ElText),
                (vec!["M"], K::Chapter),
                (vec!["P"], K::DrawHere),
                (vec!["B"], K::AddBoard),
            ],
        ),
        (
            K::KeysView,
            vec![
                (vec!["+", "-"], K::KeyZoomTimeline),
                (vec!["0"], K::FitAll),
                (vec![c, "E"], K::Export),
                (vec![c, "S"], K::KeySave),
                (vec!["Esc"], K::KeyEsc),
                (vec!["?"], K::KeyHelp),
            ],
        ),
    ]
}

pub fn sheet(ctx: &egui::Context) -> bool {
    let r = egui::Modal::new(egui::Id::unique("shortcuts"))
        .frame(super::sheet())
        .show(ctx, |ui| {
            ui.set_width(700.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t(K::Shortcuts))
                        .font(display(18.0))
                        .color(Tokens::TEXT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.button(t(K::Close)).clicked()
                })
                .inner
            })
            .inner
                | {
                    ui.add_space(6.0);
                    let g = groups();
                    kit::halves(ui, |c| {
                        for (i, (name, keys)) in g.iter().enumerate() {
                            group(&mut c[i % 2], t(*name), keys);
                        }
                    });
                    false
                }
        });
    r.inner || r.should_close()
}
fn group(ui: &mut Ui, name: &str, keys: &[(Vec<&str>, K)]) {
    kit::title(ui, name);
    ui.spacing_mut().item_spacing.y = 5.0;
    for (caps, what) in keys {
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            ui.label(RichText::new(t(*what)).color(Tokens::TEXT2));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for k in caps.iter().rev() {
                    kit::key_cap(ui, k);
                }
            });
        });
    }
}
