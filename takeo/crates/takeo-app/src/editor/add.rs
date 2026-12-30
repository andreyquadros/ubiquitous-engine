//! Everything that can be put on the video, offered in the same words and order wherever it appears.

use super::desk::{Ask, Desk};
use super::kit;
use super::text::*;
use super::timeline::overlay_icon;
use crate::icons::regular as ic;
use crate::theme::{semibold, Tokens};
use egui::{RichText, Ui};
use takeo_core::geom::{Rect, Vec2};
use takeo_core::ink::BoardStyle;
use takeo_core::model::*;
use takeo_core::time::SEC;

/// Something to add: a place in the menu, a tile in the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thing {
    Text,
    Highlight,
    LowerThird,
    Callout,
    Arrow,
    Outline,
    Spotlight,
    Redact,
    Step,
    Image,
    Progress,
    Pen,
    Board,
}
pub const THINGS: [Thing; 13] = [
    Thing::Text,
    Thing::Highlight,
    Thing::LowerThird,
    Thing::Callout,
    Thing::Arrow,
    Thing::Outline,
    Thing::Spotlight,
    Thing::Redact,
    Thing::Step,
    Thing::Image,
    Thing::Progress,
    Thing::Pen,
    Thing::Board,
];
impl Thing {
    pub fn name(self) -> &'static str {
        t(match self {
            Thing::Text => K::ElText,
            Thing::Highlight => K::ElHighlight,
            Thing::LowerThird => K::ElLowerThird,
            Thing::Callout => K::ElCallout,
            Thing::Arrow => K::ElArrow,
            Thing::Outline => K::ElOutline,
            Thing::Spotlight => K::ElSpotlight,
            Thing::Redact => K::ElRedact,
            Thing::Step => K::ElStep,
            Thing::Image => K::ElImage,
            Thing::Progress => K::ElProgress,
            Thing::Pen => K::ElInk,
            Thing::Board => K::ElBoard,
        })
    }
    pub fn icon(self) -> &'static str {
        match self {
            Thing::Pen => ic::PEN_NIB,
            Thing::Image => ic::IMAGE,
            t => overlay_icon(&t.kind(1).unwrap_or(OverlayKind::Board {
                style: BoardStyle::White,
            })),
        }
    }
    /// `None` when it first needs something from the person: a file, a drawing.
    fn kind(self, step: u32) -> Option<OverlayKind> {
        Some(match self {
            Thing::Text => OverlayKind::Text {
                rect: Rect::new(0.25, 0.4, 0.5, 0.2),
                text: t(K::NewText).into(),
                style: TextStyle::default(),
            },
            Thing::Highlight => OverlayKind::Highlight(Highlight {
                text: t(K::NewHighlight).into(),
                icon: "star".into(),
                ..Default::default()
            }),
            Thing::LowerThird => OverlayKind::LowerThird {
                title: t(K::NewName).into(),
                subtitle: t(K::NewRole).into(),
                right: false,
            },
            Thing::Callout => OverlayKind::Callout {
                at: Vec2::new(0.5, 0.5),
                label_at: Vec2::new(0.68, 0.3),
                text: t(K::NewCallout).into(),
            },
            Thing::Arrow => OverlayKind::Arrow {
                from: Vec2::new(0.35, 0.65),
                to: Vec2::new(0.5, 0.5),
                color: None,
                width: 0.008,
            },
            Thing::Outline => OverlayKind::Outline {
                rect: Rect::new(0.35, 0.35, 0.3, 0.3),
                color: None,
                width: 0.006,
                ellipse: false,
            },
            Thing::Spotlight => OverlayKind::Spotlight {
                rect: Rect::new(0.3, 0.3, 0.4, 0.4),
                dim: 0.6,
            },
            Thing::Redact => OverlayKind::Redact {
                rect: Rect::new(0.38, 0.44, 0.24, 0.12),
                mode: RedactMode::Blur,
            },
            Thing::Step => OverlayKind::Step {
                at: Vec2::new(0.5, 0.5),
                number: step,
            },
            Thing::Progress => OverlayKind::ProgressBar {
                top: false,
                color: None,
            },
            Thing::Board => OverlayKind::Board {
                style: BoardStyle::White,
            },
            Thing::Image | Thing::Pen => return None,
        })
    }
    pub fn add(self, d: &mut Desk) {
        if d.p().clips.is_empty() {
            return;
        }
        // Badges count by themselves.
        let step = 1 + d
            .p()
            .overlays
            .iter()
            .filter_map(|o| match o.kind {
                OverlayKind::Step { number, .. } => Some(number),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        let Some(kind) = self.kind(step) else {
            d.ask = Some(if self == Thing::Pen {
                Ask::Pen
            } else {
                Ask::PickImage
            });
            return;
        };
        let (space, len) = match self {
            Thing::Text | Thing::LowerThird | Thing::Progress => (Space::Canvas, 4 * SEC),
            // Read word by word.
            Thing::Highlight => (Space::Canvas, 5 * SEC),
            Thing::Board => (Space::Screen, 8 * SEC),
            _ => (Space::Screen, 4 * SEC),
        };
        d.add_overlay(kind, space, len);
    }
}

pub fn board(d: &mut Desk) {
    d.ask = Some(Ask::Board);
}

pub fn menu(ui: &mut Ui, d: &mut Desk) {
    let text = RichText::new(format!("{}  {}", ic::PLUS, t(K::Add))).font(semibold(13.0));
    ui.menu_button(text, |ui| {
        ui.set_width(344.0);
        let head = |ui: &mut Ui, k| {
            ui.add_space(4.0);
            ui.label(RichText::new(t(k)).size(11.5).color(Tokens::TEXT3));
        };
        let pair = |ui: &mut Ui, entries: &[(&str, &str, &str)]| {
            let mut hit = None;
            ui.columns(2, |c| {
                for (i, (icon, text, key)) in entries.iter().enumerate() {
                    let ui = &mut c[i % 2];
                    let mut b = egui::Button::new(format!("{icon}   {text}"))
                        .truncate()
                        .min_size(egui::vec2(ui.available_width(), 28.0));
                    if !key.is_empty() {
                        b = b.shortcut_text(RichText::new(*key).color(Tokens::TEXT3));
                    }
                    if ui.add(b).clicked() {
                        hit = Some(i);
                        ui.close();
                    }
                }
            });
            hit
        };
        head(ui, K::MenuMoments);
        let moments = [
            (ic::MAGNIFYING_GLASS_PLUS, t(K::ElZoom), "Z"),
            (ic::CORNERS_OUT, t(K::LaneFull), "F"),
            (ic::USER_RECTANGLE, t(K::LaneCamera), ""),
            (ic::FLAG, t(K::Chapter), "M"),
        ];
        match pair(ui, &moments) {
            Some(0) => d.add_zoom(),
            Some(1) => d.add_full(),
            Some(2) => d.add_camera(CameraLayout::Full),
            Some(_) => d.add_chapter(),
            None => {}
        }
        head(ui, K::MenuOnPicture);
        let things = THINGS.map(|th| {
            let key = match th {
                Thing::Text => "T",
                Thing::Pen => "P",
                Thing::Board => "B",
                _ => "",
            };
            (th.icon(), th.name(), key)
        });
        if let Some(i) = pair(ui, &things) {
            THINGS[i].add(d);
        }
        head(ui, K::MenuTrack);
        let parts = [
            (ic::CARDS, t(K::Card), ""),
            (ic::MUSIC_NOTES, t(K::LaneMusic), ""),
            (ic::FILE_VIDEO, t(K::ImportVideo), ""),
            (crate::icons::fill::RECORD, t(K::RecordMore), ""),
        ];
        match pair(ui, &parts) {
            Some(0) => add_card_here(d),
            Some(1) => {
                d.tab = super::desk::Tab::Sound;
                d.select(super::desk::Sel::None);
            }
            Some(2) => d.ask = Some(Ask::PickVideo),
            Some(_) => d.ask = Some(Ask::Record),
            None => {}
        }
    });
}

/// Between two clips when the needle is near their border, otherwise after the clip on screen.
pub fn add_card_here(d: &mut Desk) {
    let map = d.doc.map();
    let index = map.at(d.playhead).map_or(0, |s| s.clip);
    let index = match map.clip_range(index) {
        Some(r) if d.playhead - r.start < r.len() / 2 => index,
        Some(_) => index + 1,
        None => 0,
    };
    let card = Card {
        title: t(K::NewTitle).into(),
        ..Default::default()
    };
    d.add_card(index, card);
}

/// The same things as tiles, for the panel.
pub fn tiles(ui: &mut Ui, d: &mut Desk) {
    let mut chosen = None;
    kit::grid(ui, 3, 1.55, &THINGS, |ui, size, th| {
        let r = kit::tile(ui, size, false, th.name(), |p, r| {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                th.icon(),
                egui::FontId::proportional(22.0),
                Tokens::TEXT,
            );
        });
        if r.clicked() {
            chosen = Some(*th);
        }
    });
    if let Some(th) = chosen {
        th.add(d);
    }
}
