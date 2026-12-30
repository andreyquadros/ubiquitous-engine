//! Chapters and the text that goes with the video.

use super::tune;
use crate::editor::desk::{Ask, Desk, Sel};
use crate::editor::doc::clock;
use crate::editor::kit::{self, Field};
use crate::editor::text::*;
use crate::icons::regular as ic;
use crate::theme::{mono, Tokens};
use egui::{RichText, Ui};
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{Us, SEC};

/// Chapters that are in the video, in order.
pub fn chapters(d: &Desk) -> Vec<(Us, Chapter)> {
    let map = d.doc.map();
    let mut v: Vec<(Us, Chapter)> = d
        .p()
        .chapters
        .iter()
        .filter_map(|c| {
            let at = match &c.at.anchor {
                Anchor::Timeline => c.at.start,
                Anchor::Take { take } | Anchor::TakePoint { take } => {
                    map.source_to_timeline_or_next(take, c.at.start)?
                }
            };
            Some((at, c.clone()))
        })
        .collect();
    v.sort_by_key(|c| c.0);
    v
}
/// The description with the list of chapters, as the video sites read it. They ignore the whole list when the
/// first one is not at zero, when there are fewer than three or when one lasts under ten seconds.
pub fn publish_text(d: &Desk) -> String {
    let m = &d.p().meta;
    let mut s = m.description.trim().to_owned();
    let list = chapters(d);
    if list.len() >= 2 {
        if !s.is_empty() {
            s += "\n\n";
        }
        for (i, (at, c)) in list.iter().enumerate() {
            let at = if i == 0 && *at < 5 * SEC { 0 } else { *at };
            if i == 0 && at > 0 {
                s += &format!("0:00 {}\n", t(K::Opening0));
            }
            s += &format!("{} {}\n", clock(at, false), c.title);
        }
    }
    if !m.tags.is_empty() {
        if !s.is_empty() {
            s = s.trim_end().to_owned() + "\n\n";
        }
        let tags: Vec<String> = m
            .tags
            .iter()
            .map(|t| format!("#{}", t.split_whitespace().collect::<String>()))
            .collect();
        s += &tags.join(" ");
    }
    s.trim().to_owned()
}

pub fn show(ui: &mut Ui, d: &mut Desk, ai: bool) {
    let set = |meta| EditOp::SetMeta { meta };
    if ai {
        if kit::wide(ui, &format!("{}  {}", ic::SPARKLE, t(K::WriteForMe))).clicked() {
            d.ask = Some(Ask::Metadata);
        }
        kit::note(ui, t(K::WriteForMeHint));
    }
    tune(d, d.p().meta.clone(), set, |m| {
        let title = Field {
            id: egui::Id::unique("meta-title"),
            label: t(K::Title),
            hint: t(K::MetaTitleHint),
            rows: 1,
        };
        if let Some(s) = title.labelled(ui, &m.title) {
            m.title = s;
        }
        let text = Field {
            id: egui::Id::unique("meta-description"),
            label: t(K::Description),
            hint: t(K::DescriptionHint),
            rows: 6,
        };
        if let Some(s) = text.labelled(ui, &m.description) {
            m.description = s;
        }
        let tags = Field {
            id: egui::Id::unique("meta-tags"),
            label: t(K::Tags),
            hint: t(K::TagsHint),
            rows: 1,
        };
        if let Some(s) = tags.labelled(ui, &m.tags.join(", ")) {
            m.tags = s
                .split(',')
                .map(|t| t.trim().trim_start_matches('#').to_owned())
                .filter(|t| !t.is_empty())
                .collect();
        }
    });
    if kit::wide(ui, &format!("{}  {}", ic::COPY, t(K::CopyAll))).clicked() {
        let title = d.p().meta.title.trim().to_owned();
        let body = publish_text(d);
        ui.ctx().copy_text(format!("{title}\n\n{body}").trim().to_owned());
        d.say(t(K::Copied), false);
    }

    kit::title(ui, t(K::Chapters));
    let list = chapters(d);
    if list.is_empty() {
        kit::note(ui, t(K::ChaptersHint));
    }
    for (at, c) in list {
        kit::line(ui, 34.0, |ui| {
            let time = RichText::new(clock(at, false))
                .font(mono(12.0))
                .color(Tokens::FOCUS);
            let r = ui.add(egui::Button::new(time).frame_when_inactive(false));
            let label = format!("{}: {}", t(K::GoThere), c.title);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
            if r.clicked() {
                d.go(at);
            }
            rename(ui, d, &c, 38.0);
            if crate::widgets::icon_button(ui, ic::X, &format!("{}: {}", t(K::Remove), c.title)).clicked() {
                d.doc.op(EditOp::Remove { id: c.id.clone() });
            }
        });
    }
    if kit::wide(ui, &format!("{}  {}", ic::PLUS, t(K::ChapterHere))).clicked() {
        d.add_chapter();
    }
}
fn rename(ui: &mut Ui, d: &mut Desk, c: &Chapter, right: f32) {
    let f = Field {
        id: egui::Id::unique(("chapter-title", &c.id)),
        label: t(K::ChapterTitle),
        hint: "",
        rows: 1,
    };
    let gap = if right > 0.0 {
        ui.spacing().item_spacing.x
    } else {
        0.0
    };
    let w = ui.available_width() - right - gap;
    let r = ui
        .scope(|ui| {
            ui.set_max_width(w);
            f.show(ui, &c.title)
        })
        .inner;
    if let Some(title) = r {
        let chapter = Chapter { title, ..c.clone() };
        d.doc.edit(&[EditOp::PutChapter { chapter }], Some("panel"));
    }
}

pub fn chapter(ui: &mut Ui, d: &mut Desk, id: &Id) {
    let Some((at, c)) = chapters(d).into_iter().find(|c| c.1.id == *id) else {
        return;
    };
    kit::caption(ui, t(K::ChapterTitle));
    rename(ui, d, &c, 0.0);
    kit::note(ui, &tf(K::ChapterAt, &[("at", &clock(at, false))]));
    if kit::wide(ui, t(K::AllChapters)).clicked() {
        d.select(Sel::None);
        d.tab = crate::editor::desk::Tab::Publish;
    }
}
