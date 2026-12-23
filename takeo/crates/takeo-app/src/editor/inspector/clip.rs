//! A clip of the main track, a title card or something that was cut out.

use super::choose;
use crate::editor::desk::Desk;
use crate::editor::doc::{length, number};
use crate::editor::kit::{self, percent, Field, Slide};
use crate::editor::text::*;
use crate::icons::regular as ic;
use egui::Ui;
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{TimeRange, MS, SEC};

const TEMPLATES: [(CardTemplate, K); 5] = [
    (CardTemplate::Rise, K::CardRise),
    (CardTemplate::Sweep, K::CardSweep),
    (CardTemplate::Typewriter, K::CardType),
    (CardTemplate::Burst, K::CardBurst),
    (CardTemplate::Minimal, K::CardMinimal),
];

pub fn show(ui: &mut Ui, d: &mut Desk, id: &Id) {
    let Some(index) = d.p().clips.iter().position(|c| c.id == *id) else {
        return;
    };
    let c = d.p().clips[index].clone();
    match &c.source {
        ClipSource::Card { card } => card_page(ui, d, &c, card),
        ClipSource::Take { .. } => take_page(ui, d, &c),
    }
    // Between this and the one before.
    if index > 0 {
        kit::title(ui, t(K::TransitionTitle));
        let mut kind = c.transition.as_ref().map(|t| t.kind);
        let names = [
            (None, t(K::AnimNone)),
            (Some(TransitionKind::Crossfade), t(K::TrFade)),
            (Some(TransitionKind::DipToBlack), t(K::TrBlack)),
            (Some(TransitionKind::SlideLeft), t(K::TrSlide)),
            (Some(TransitionKind::SlideUp), t(K::TrSlideUp)),
            (Some(TransitionKind::ZoomThrough), t(K::TrZoom)),
            (Some(TransitionKind::Wipe), t(K::TrWipe)),
        ];
        let mut secs = c
            .transition
            .as_ref()
            .map_or(0.5, |t| t.duration as f32 / SEC as f32);
        let mut changed = choose(ui, t(K::TransitionIn), &mut kind, &names);
        if kind.is_some() {
            changed |= Slide {
                label: t(K::Duration),
                range: (0.2, 1.5),
                default: 0.5,
                step: 0.05,
                fmt: &|v| format!("{} s", number(v as f64, 2)),
            }
            .show(ui, &mut secs)
            .changed();
        }
        if changed {
            let transition = kind.map(|kind| Transition {
                kind,
                duration: (secs * SEC as f32) as i64,
            });
            let op = EditOp::SetTransition {
                id: c.id.clone(),
                transition,
            };
            d.doc.edit(&[op], Some("panel"));
        }
    }
}

fn take_page(ui: &mut Ui, d: &mut Desk, c: &Clip) {
    let cuts = c.cuts.iter().filter(|k| !k.dismissed);
    let hidden: i64 = cuts
        .clone()
        .filter_map(|k| k.range.intersect(&c.range))
        .map(|r| r.len())
        .sum();
    if hidden > 0 {
        let n = cuts.count();
        kit::note(ui, &tf(K::ClipCuts, &[("n", &n), ("time", &length(hidden))]));
        if kit::wide(
            ui,
            &format!("{}  {}", ic::CLOCK_COUNTER_CLOCKWISE, t(K::RestoreAll)),
        )
        .clicked()
        {
            if let Some(take) = c.take_id().map(str::to_owned) {
                d.restore(&take, c.range);
            }
        }
    }
    kit::title(ui, t(K::Speed));
    // The speed in force, when the clip has a single one.
    let covering = c
        .speeds
        .last()
        .filter(|s| s.range.start <= c.range.start && s.range.end >= c.range.end && c.speeds.len() == 1);
    let mut speed = match covering {
        Some(s) => (s.speed * 100.0).round() as i32,
        None if c.speeds.is_empty() => 100,
        None => 0,
    };
    if kit::segments(
        ui,
        t(K::Speed),
        &mut speed,
        &[
            (50, "0,5×".replace(',', dec()).as_str()),
            (100, "1×"),
            (150, "1,5×".replace(',', dec()).as_str()),
            (200, "2×"),
            (400, "4×"),
        ],
    ) {
        d.doc.op(EditOp::SetSpeed {
            id: c.id.clone(),
            speed: speed as f64 / 100.0,
        });
    }
    kit::title(ui, t(K::TabSound));
    let mut v = c.volume;
    if (Slide {
        label: t(K::Volume),
        range: (0.0, 2.0),
        default: 1.0,
        step: 0.0,
        fmt: &percent,
    })
    .show(ui, &mut v)
    .changed()
    {
        d.doc.edit(
            &[EditOp::SetClipVolume {
                id: c.id.clone(),
                volume: v,
            }],
            Some("panel"),
        );
    }
    if let Some(take) = c.take_id().and_then(|t| d.p().take(t)).cloned() {
        crop(ui, d, &take);
    }
}
fn dec() -> &'static str {
    match crate::i18n::lang() {
        crate::i18n::Lang::PtBr => ",",
        crate::i18n::Lang::En => ".",
    }
}

/// Hides strips of the recording, such as the browser's tabs.
fn crop(ui: &mut Ui, d: &mut Desk, take: &Take) {
    kit::title(ui, t(K::CropTitle));
    let r = take.crop;
    let mut side = [r.y, 1.0 - r.bottom(), r.x, 1.0 - r.right()];
    let before = side;
    for (v, name) in side
        .iter_mut()
        .zip([K::CropTop, K::CropBottom, K::CropLeft, K::CropRight])
    {
        Slide {
            label: t(name),
            range: (0.0, 0.4),
            default: 0.0,
            step: 0.0,
            fmt: &percent,
        }
        .show(ui, v);
    }
    if side != before {
        let [top, bottom, left, right] = side;
        let crop = takeo_core::geom::Rect::new(left, top, 1.0 - left - right, 1.0 - top - bottom);
        d.doc.edit(
            &[EditOp::SetCrop {
                take: take.id.clone(),
                crop,
            }],
            Some("panel"),
        );
    }
}

fn card_page(ui: &mut Ui, d: &mut Desk, c: &Clip, card: &Card) {
    let mut new = card.clone();
    let field = |name, label, hint| Field {
        id: egui::Id::unique((name, &c.id)),
        label,
        hint,
        rows: 1,
    };
    for (v, name, label, hint) in [
        (&mut new.kicker, "kicker", t(K::CardKicker), t(K::CardKickerHint)),
        (&mut new.title, "title", t(K::Title), t(K::NewTitle)),
        (
            &mut new.subtitle,
            "subtitle",
            t(K::Subtitle),
            t(K::CardSubtitleHint),
        ),
    ] {
        if let Some(s) = field(name, label, hint).labelled(ui, v) {
            *v = s;
        }
    }
    let now = new.template;
    let names = TEMPLATES.map(|(v, k)| (v, t(k)));
    kit::title(ui, t(K::CardStyle));
    choose(ui, t(K::CardAnimation), &mut new.template, &names);
    let mut own = new.background.is_some();
    if kit::switch_hint(ui, t(K::CardOwnBg), t(K::CardOwnBgHint), &mut own).changed() {
        new.background = own.then(|| Background::Solid {
            color: d.p().brand.primary,
        });
    }
    if let Some(Background::Solid { color }) = &mut new.background {
        kit::color_row(ui, t(K::Color), color, &super::palette(d.p()));
    }
    let restyled = now != new.template;
    if new != *card {
        d.doc.edit(
            &[EditOp::UpdateCard {
                id: c.id.clone(),
                card: new,
            }],
            Some("panel"),
        );
    }
    if restyled {
        // Shows the new entrance from the start.
        if let Some(r) = d
            .p()
            .clips
            .iter()
            .position(|x| x.id == c.id)
            .and_then(|i| d.doc.map().clip_range(i))
        {
            d.go(r.start);
            d.play = Some(true);
        }
    }
    let mut secs = c.range.len() as f32 / SEC as f32;
    if (Slide {
        label: t(K::Duration),
        range: (1.0, 10.0),
        default: 3.5,
        step: 0.1,
        fmt: &|v| format!("{} s", number(v as f64, 1)),
    })
    .show(ui, &mut secs)
    .changed()
    {
        let end = c.range.start + (secs * 1000.0) as i64 * MS;
        d.doc.edit(
            &[EditOp::TrimClip {
                id: c.id.clone(),
                start: c.range.start,
                end,
            }],
            Some("panel"),
        );
    }
}

pub fn cut(ui: &mut Ui, d: &mut Desk, take: &Id, range: TimeRange) {
    kit::note(ui, &tf(K::CutExplained, &[("n", &length(range.len()))]));
    // What was said there helps to decide.
    let said: Vec<String> = d
        .p()
        .take(take)
        .and_then(|t| t.transcript.as_ref())
        .map(|t| {
            t.words
                .iter()
                .filter(|w| range.contains((w.start + w.end) / 2))
                .map(|w| w.text.clone())
                .collect()
        })
        .unwrap_or_default();
    if !said.is_empty() {
        egui::Frame::new()
            .fill(crate::theme::Tokens::BG2)
            .corner_radius(8)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(format!("“{}”", said.join(" ")));
            });
    }
    ui.add_space(4.0);
    if kit::wide(ui, &format!("{}  {}", ic::CLOCK_COUNTER_CLOCKWISE, t(K::Restore))).clicked() {
        d.restore(take, range);
    }
}
