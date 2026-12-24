//! Voice, computer and music.

use super::tune;
use crate::editor::desk::{Ask, Desk, Sel};
use crate::editor::kit::{self, percent, Slide};
use crate::editor::text::*;
use crate::icons::regular as ic;
use egui::Ui;
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::SEC;

const BEDS: [(&str, K); 3] = [
    ("builtin:calm", K::BedCalm),
    ("builtin:focus", K::BedFocus),
    ("builtin:upbeat", K::BedUpbeat),
];
/// What the common platforms play at.
const TARGET: f32 = -14.0;

/// One track under the whole video; when there is one already it changes what it plays.
pub fn put_music(d: &mut Desk, path: String) {
    let track = match d.p().music.first().cloned() {
        Some(t) => MusicTrack { path, offset: 0, ..t },
        None => MusicTrack {
            id: new_id("music"),
            span: Span::timeline(0, d.doc.duration()),
            path,
            ..Default::default()
        },
    };
    let sel = Sel::Music(track.id.clone());
    if d.doc.op(EditOp::PutMusic { track }) {
        d.select(sel);
    }
}

pub fn show(ui: &mut Ui, d: &mut Desk) {
    let set = |audio| EditOp::SetAudio { audio };
    let mic = d.p().takes.iter().any(|t| t.mic.is_some() || t.screen.has_audio);
    let system = d.p().takes.iter().any(|t| t.system.is_some());
    let volume = |label, ui: &mut Ui, v: &mut f32, default| {
        Slide {
            label,
            range: (0.0, 2.0),
            default,
            step: 0.0,
            fmt: &percent,
        }
        .show(ui, v);
    };
    let def = AudioSettings::default();
    kit::title(ui, t(K::Voice));
    if !mic {
        kit::note(ui, t(K::NoMic));
    }
    tune(d, d.p().audio.clone(), set, |a| {
        ui.add_enabled_ui(mic, |ui| {
            volume(t(K::Volume), ui, &mut a.mic_volume, def.mic_volume);
            kit::switch_hint(ui, t(K::Denoise), t(K::DenoiseHint), &mut a.denoise);
            kit::switch_hint(ui, t(K::Enhance), t(K::EnhanceHint), &mut a.enhance_voice);
        });
        if system {
            kit::title(ui, t(K::ComputerSound));
            volume(t(K::Volume), ui, &mut a.system_volume, def.system_volume);
        }
        kit::title(ui, t(K::WholeVideo));
        let mut on = a.loudness.is_some();
        if kit::switch_hint(ui, t(K::Loudness), t(K::LoudnessHint), &mut on).changed() {
            a.loudness = on.then_some(TARGET);
        }
    });

    kit::title(ui, t(K::LaneMusic));
    let now = d.p().music.first().map(|m| m.path.clone());
    let mut chosen = None;
    kit::grid(ui, 3, 2.0, &BEDS, |ui, size, (path, name)| {
        let on = now.as_deref() == Some(*path);
        let r = kit::tile(ui, size, on, t(*name), |p, r| {
            // Each bed drawn as it sounds: long waves, steady pulses, quick beats.
            let n = 13;
            for i in 0..n {
                let x = egui::lerp(r.x_range().shrink(10.0), i as f32 / (n - 1) as f32);
                let k = i as f32;
                let h = match *path {
                    "builtin:calm" => 0.35 + 0.3 * (k * 0.52).sin(),
                    "builtin:focus" => [0.55, 0.25, 0.4, 0.25][i % 4],
                    _ => [0.8, 0.3, 0.6, 0.45, 0.9][i % 5],
                } * r.height()
                    * 0.42;
                p.vline(
                    x,
                    egui::Rangef::new(r.center().y - h, r.center().y + h),
                    egui::Stroke::new(3.0, crate::theme::Tokens::MUSIC),
                );
            }
        });
        if r.clicked() {
            chosen = Some((*path).to_owned());
        }
    });
    if let Some(path) = chosen {
        put_music(d, path);
    }
    if kit::wide(ui, &format!("{}  {}", ic::MUSIC_NOTES, t(K::MusicFile))).clicked() {
        d.ask = Some(Ask::PickMusic);
    }
    for m in d.p().music.clone() {
        let name = crate::editor::timeline::music_label(&m.path);
        if kit::quiet(ui, &format!("{}  {name}", ic::SLIDERS_HORIZONTAL)).clicked() {
            d.select(Sel::Music(m.id));
        }
    }
    if d.p().music.is_empty() {
        kit::note(ui, t(K::MusicHint));
    }
}

pub fn track(ui: &mut Ui, d: &mut Desk, id: &Id) {
    let Some(m) = d.p().music.iter().find(|m| m.id == *id).cloned() else {
        return;
    };
    let def = MusicTrack::default();
    tune(
        d,
        m,
        |track| EditOp::PutMusic { track },
        |m| {
            Slide {
                label: t(K::Volume),
                range: (0.0, 1.0),
                default: def.volume,
                step: 0.0,
                fmt: &percent,
            }
            .show(ui, &mut m.volume);
            let mut duck = m.duck_db > 0.0;
            if kit::switch_hint(ui, t(K::Duck), t(K::DuckHint), &mut duck).changed() {
                m.duck_db = if duck { 12.0 } else { 0.0 };
            }
            if duck {
                Slide {
                    label: t(K::DuckAmount),
                    range: (3.0, 24.0),
                    default: 12.0,
                    step: 1.0,
                    fmt: &|v| format!("{v:.0} dB"),
                }
                .show(ui, &mut m.duck_db);
            }
            let secs = |v: i64| v as f32 / SEC as f32;
            for (v, name) in [(&mut m.fade_in, K::FadeIn), (&mut m.fade_out, K::FadeOut)] {
                let mut s = secs(*v);
                let r = Slide {
                    label: t(name),
                    range: (0.0, 6.0),
                    default: 1.0,
                    step: 0.1,
                    fmt: &|v| format!("{} s", crate::editor::doc::number(v as f64, 1)),
                }
                .show(ui, &mut s);
                if r.changed() {
                    *v = (s * SEC as f32) as i64;
                }
            }
            kit::switch(ui, t(K::Looped), &mut m.looped);
        },
    );
    if kit::wide(ui, t(K::MusicWhole)).clicked() {
        if let Some(mut track) = d.p().music.iter().find(|m| m.id == *id).cloned() {
            track.span = Span::timeline(0, d.doc.duration());
            d.doc.op(EditOp::PutMusic { track });
        }
    }
}
