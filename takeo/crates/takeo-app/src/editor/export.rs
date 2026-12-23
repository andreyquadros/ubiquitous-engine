//! Turning the project into a file: a choice of destination, the few settings that matter, progress and what to do
//! with the result.

use super::desk::Desk;
use super::doc::{length, number};
use super::engine::{Engine, Export};
use super::files::{file_name, Dialogs};
use super::kit;
use super::text::*;
use crate::icons::regular as ic;
use crate::theme::{display, mono, semibold, Tokens};
use egui::{
    vec2, Align, Align2, FontId, Layout, Rect, RichText, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{secs, to_secs, Us};
use takeo_engine::ExportProgress;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Hd,
    Uhd,
    Vertical,
    Small,
    Gif,
}
const PRESETS: [(Preset, &str, K, K); 5] = [
    (Preset::Uhd, ic::YOUTUBE_LOGO, K::PreUhd, K::PreUhdHint),
    (Preset::Hd, ic::YOUTUBE_LOGO, K::PreHd, K::PreHdHint),
    (
        Preset::Vertical,
        ic::DEVICE_MOBILE,
        K::PreVertical,
        K::PreVerticalHint,
    ),
    (Preset::Small, ic::PAPER_PLANE_TILT, K::PreSmall, K::PreSmallHint),
    (Preset::Gif, ic::GIF, K::PreGif, K::PreGifHint),
];
impl Preset {
    pub fn settings(self, now: &ExportSettings) -> ExportSettings {
        let base = ExportSettings {
            format: ExportFormat::Mp4H264,
            fps: 60,
            quality: Quality::High,
            ..now.clone()
        };
        match self {
            Preset::Hd => ExportSettings {
                resolution: 1080,
                ..base
            },
            Preset::Uhd => ExportSettings {
                resolution: 2160,
                ..base
            },
            // Watched without sound more often than not.
            Preset::Vertical => ExportSettings {
                resolution: 1080,
                fps: 30,
                burn_captions: true,
                ..base
            },
            Preset::Small => ExportSettings {
                resolution: 720,
                fps: 30,
                quality: Quality::Draft,
                ..base
            },
            Preset::Gif => ExportSettings {
                format: ExportFormat::Gif,
                resolution: 480,
                fps: 15,
                burn_captions: true,
                sidecar_captions: false,
                ..base
            },
        }
    }
}
/// What is exported: for the vertical preset, a copy of the project in that shape. The document stays as it is.
pub fn shaped(p: &Project, preset: Option<Preset>, s: &ExportSettings) -> Project {
    let mut p = p.clone();
    if preset == Some(Preset::Vertical) && !matches!(p.canvas.aspect, Aspect::Vertical | Aspect::Portrait) {
        p.canvas.aspect = Aspect::Vertical;
        p.canvas.fit = ScreenFit::SmartCrop;
    }
    p.export = s.clone();
    p
}
/// Bytes the file will have, more or less.
pub fn estimate(p: &Project, s: &ExportSettings, duration: Us) -> f64 {
    let (w, h) = p.output_size(s.resolution);
    let secs = to_secs(duration);
    if s.format == ExportFormat::Gif {
        // Almost still pictures of a screen, of which only what changes is stored.
        return w as f64 * h as f64 * s.fps as f64 * secs * 0.045;
    }
    let codec = takeo_engine::video_codec(s.format, w, h);
    let video = takeo_engine::bitrate(w, h, s.fps, s.quality, codec) as f64;
    (video + 192e3) * secs / 8.0
}
pub fn bytes(v: f64) -> String {
    match v {
        v if v < 1e6 => format!("{} KB", number((v / 1e3).max(1.0), 0)),
        v if v < 1e9 => format!("{} MB", number(v / 1e6, if v < 1e7 { 1 } else { 0 })),
        v => format!("{} GB", number(v / 1e9, 1)),
    }
}

struct Running {
    /// `None` while it is being prepared: reading a long recording takes a while.
    job: Option<Box<dyn Export>>,
    /// Brings the job, or why there is none. Dropping it cancels a job that nobody received.
    rx: Receiver<Result<Box<dyn Export>, String>>,
    began: Instant,
    stopping: bool,
}
impl Running {
    fn progress(&self) -> ExportProgress {
        self.job.as_ref().map(|j| j.progress()).unwrap_or_default()
    }
}
enum State {
    Options,
    Running(Running),
    Done {
        file: PathBuf,
        took: Duration,
        warnings: Vec<String>,
    },
    Failed(String),
}
pub struct Exporter {
    pub shown: bool,
    state: State,
    preset: Option<Preset>,
    settings: ExportSettings,
    saving: Option<Receiver<Option<PathBuf>>>,
}
impl Exporter {
    pub fn new(settings: ExportSettings) -> Self {
        Self {
            shown: false,
            state: State::Options,
            preset: None,
            settings,
            saving: None,
        }
    }
    pub fn open(&mut self, d: &mut Desk) {
        d.play = Some(false);
        self.shown = true;
        // A new visit after a finished one starts over; one that is running is shown again.
        if !matches!(self.state, State::Running(_)) {
            self.state = State::Options;
            self.settings = d.p().export.clone();
            self.preset = PRESETS
                .iter()
                .map(|x| x.0)
                .find(|x| *x != Preset::Vertical && x.settings(&self.settings) == self.settings);
            if matches!(d.p().canvas.aspect, Aspect::Vertical | Aspect::Portrait) {
                self.preset = Some(Preset::Vertical);
            }
        }
    }
    pub fn progress(&self) -> Option<ExportProgress> {
        match &self.state {
            State::Running(r) => Some(r.progress()),
            _ => None,
        }
    }
    /// Dropping the job cancels it.
    pub fn stop(&mut self) {
        self.saving = None;
        if matches!(self.state, State::Running(_)) {
            self.state = State::Options;
            self.shown = false;
        }
    }
    pub fn start(&mut self, ctx: &egui::Context, d: &mut Desk, engine: &Arc<dyn Engine>, file: PathBuf) {
        let p = shaped(d.p(), self.preset, &self.settings);
        // The next export of this project starts from the same choices.
        if d.p().export != self.settings {
            d.doc.op(EditOp::SetExport {
                export: self.settings.clone(),
            });
        }
        let (tx, rx) = channel();
        let (engine, dir, s, ctx) = (
            engine.clone(),
            d.doc.dir.clone(),
            self.settings.clone(),
            ctx.clone(),
        );
        std::thread::spawn(move || {
            let _ = tx.send(
                engine
                    .export(&dir, Arc::new(p), &s, &file)
                    .map_err(|e| format!("{e:#}")),
            );
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
        self.state = State::Running(Running {
            job: None,
            rx,
            began: Instant::now(),
            stopping: false,
        });
    }
    /// Also while the dialog is closed.
    pub fn poll(&mut self, ctx: &egui::Context, d: &mut Desk, engine: &Arc<dyn Engine>) {
        if let Some(rx) = &self.saving {
            match rx.try_recv() {
                Ok(file) => {
                    self.saving = None;
                    if let Some(f) = file {
                        self.start(ctx, d, engine, f);
                    }
                }
                Err(TryRecvError::Disconnected) => self.saving = None,
                Err(_) => {}
            }
        }
        let State::Running(r) = &mut self.state else {
            return;
        };
        if r.job.is_none() {
            let failed = match r.rx.try_recv() {
                _ if r.stopping => {
                    self.state = State::Options;
                    return;
                }
                Ok(Ok(job)) => {
                    r.job = Some(job);
                    None
                }
                Ok(Err(e)) => Some(e),
                Err(TryRecvError::Disconnected) => Some(t(K::WorkStopped).into()),
                Err(TryRecvError::Empty) => return,
            };
            if let Some(e) = failed {
                self.state = State::Failed(e);
                self.shown = true;
                return;
            }
        }
        let p = r.progress();
        let Some(done) = p.done else {
            ctx.request_repaint_after(Duration::from_millis(150));
            return;
        };
        let (took, stopped) = (r.began.elapsed(), r.stopping);
        self.state = match done {
            _ if stopped => State::Options,
            Ok(file) => State::Done {
                file,
                took,
                warnings: p.warnings,
            },
            Err(e) => State::Failed(e),
        };
        if !stopped {
            self.shown = true;
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, d: &mut Desk, frame: &eframe::Frame, dialogs: &Dialogs) {
        if !self.shown {
            return;
        }
        let mut close = false;
        let r = egui::Modal::new(egui::Id::unique("export"))
            .frame(super::sheet())
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                match &mut self.state {
                    State::Options => {
                        ui.set_width(640.0);
                        let go;
                        (close, go) = options(ui, d, &mut self.preset, &mut self.settings);
                        if go && self.saving.is_none() {
                            let title = d.p().meta.title.trim();
                            let name = file_name(if title.is_empty() { &d.p().name } else { title });
                            let ext = if self.settings.format == ExportFormat::Gif {
                                "gif"
                            } else {
                                "mp4"
                            };
                            self.saving = Some((dialogs.save)(frame, ctx, t(K::ExportVideo), &name, ext));
                        }
                    }
                    State::Running(r) => {
                        ui.set_width(440.0);
                        close = running(ui, r);
                    }
                    State::Done { file, took, warnings } => {
                        ui.set_width(440.0);
                        head(ui, ic::CHECK_CIRCLE, Tokens::OK, t(K::ExportDone));
                        let size = std::fs::metadata(&*file).map_or(0.0, |m| m.len() as f64);
                        let name = file
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        ui.add(egui::Label::new(RichText::new(name).color(Tokens::TEXT)).truncate());
                        let took = length(secs(took.as_secs_f64()));
                        kit::note(
                            ui,
                            &tf(K::ExportFacts, &[("size", &bytes(size)), ("time", &took)]),
                        );
                        for w in warnings {
                            super::auto::warning(ui, w);
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if kit::strong(ui, &format!("{}  {}", ic::FOLDER_OPEN, t(K::ShowInFolder)))
                                .clicked()
                            {
                                if let Err(e) = (dialogs.reveal)(file) {
                                    d.complain(e.to_string());
                                }
                            }
                            if ui.button(format!("{}  {}", ic::COPY, t(K::CopyTexts))).clicked() {
                                let m = d.p().meta.title.trim().to_owned();
                                let body = super::inspector::publish_text(d);
                                ui.ctx().copy_text(format!("{m}\n\n{body}").trim().to_owned());
                                d.say(t(K::Copied), false);
                            }
                            kit::actions(ui, |ui| {
                                close = ui.button(t(K::Close)).clicked();
                            });
                        });
                    }
                    State::Failed(e) => {
                        ui.set_width(440.0);
                        head(ui, ic::WARNING_CIRCLE, Tokens::WARN, t(K::ExportFailed));
                        ui.add(egui::Label::new(RichText::new(e.as_str()).color(Tokens::TEXT2)).wrap());
                        ui.add_space(6.0);
                        let mut again = false;
                        kit::actions(ui, |ui| {
                            again = kit::strong(ui, t(K::TryAgain)).clicked();
                            close = ui.button(t(K::Close)).clicked();
                        });
                        if again {
                            self.state = State::Options;
                        }
                    }
                }
            });
        if close || r.should_close() {
            self.shown = false;
        }
    }
}

fn head(ui: &mut Ui, icon: &str, c: egui::Color32, title: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon).size(20.0).color(c));
        ui.label(RichText::new(title).font(display(18.0)).color(Tokens::TEXT));
    });
}

fn options(ui: &mut Ui, d: &Desk, preset: &mut Option<Preset>, s: &mut ExportSettings) -> (bool, bool) {
    let (mut close, mut go) = (false, false);
    ui.label(
        RichText::new(t(K::ExportVideo))
            .font(display(18.0))
            .color(Tokens::TEXT),
    );
    ui.add_space(4.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 22.0;
        ui.vertical(|ui| {
            ui.set_width(280.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            for (p, icon, name, hint) in PRESETS {
                if choice(ui, *preset == Some(p), icon, t(name), t(hint)).clicked() {
                    *preset = Some(p);
                    *s = p.settings(s);
                }
            }
        });
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            let before = s.clone();
            let gif = s.format == ExportFormat::Gif;
            kit::caption(ui, t(K::Resolution));
            let sizes: &[(u32, &str)] = if gif {
                &[(360, "360p"), (480, "480p"), (720, "720p")]
            } else {
                &[(720, "720p"), (1080, "1080p"), (1440, "1440p"), (2160, "4K")]
            };
            kit::segments(ui, t(K::Resolution), &mut s.resolution, sizes);
            kit::caption(ui, t(K::Smoothness));
            let rates: &[(u32, &str)] = if gif {
                &[(10, "10"), (15, "15"), (25, "25")]
            } else {
                &[(24, "24"), (30, "30"), (60, "60")]
            };
            kit::segments(ui, t(K::Smoothness), &mut s.fps, rates);
            if !gif {
                kit::caption(ui, t(K::QualityLabel));
                kit::segments(
                    ui,
                    t(K::QualityLabel),
                    &mut s.quality,
                    &[
                        (Quality::Draft, t(K::QDraft)),
                        (Quality::Standard, t(K::QStandard)),
                        (Quality::High, t(K::QHigh)),
                        (Quality::Max, t(K::QMax)),
                    ],
                );
                ui.add_space(4.0);
                let mut hevc = s.format == ExportFormat::Mp4Hevc;
                if kit::switch_hint(ui, t(K::Hevc), t(K::HevcHint), &mut hevc).changed() {
                    s.format = if hevc {
                        ExportFormat::Mp4Hevc
                    } else {
                        ExportFormat::Mp4H264
                    };
                }
            }
            // Choosing by hand leaves the preset, except the one that also changes the shape.
            if *s != before && *preset != Some(Preset::Vertical) {
                *preset = None;
            }
            if !d.doc.cues().is_empty() {
                ui.add_space(4.0);
                kit::switch(ui, t(K::BurnCaptions), &mut s.burn_captions);
                if !gif {
                    kit::switch_hint(
                        ui,
                        t(K::SideCaptions),
                        t(K::SideCaptionsHint),
                        &mut s.sidecar_captions,
                    );
                }
            }
        });
    });
    ui.add_space(8.0);
    let duration = d.doc.duration();
    ui.horizontal(|ui| {
        let p = shaped(d.p(), *preset, s);
        let (w, h) = p.output_size(s.resolution);
        let facts = tf(
            K::Estimate,
            &[
                ("size", &bytes(estimate(&p, s, duration))),
                ("time", &length(duration)),
                ("w", &w),
                ("h", &h),
            ],
        );
        ui.label(RichText::new(facts).size(12.5).color(Tokens::TEXT2));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let ready = duration > 0;
            let b = egui::Button::new(
                RichText::new(format!("{}  {}", ic::EXPORT, t(K::Export)))
                    .font(semibold(14.0))
                    .color(Tokens::ON_ACCENT),
            )
            .fill(Tokens::ACCENT)
            .stroke(Stroke::NONE)
            .min_size(vec2(120.0, 36.0));
            go = ui.add_enabled(ready, b).clicked();
            close = ui
                .add(egui::Button::new(t(K::Cancel)).min_size(vec2(0.0, 36.0)))
                .clicked();
        });
    });
    (close, go)
}

fn choice(ui: &mut Ui, on: bool, icon: &str, name: &str, hint: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
    let p = ui.painter();
    let fill = if on || resp.hovered() {
        Tokens::BG3
    } else {
        Tokens::BG2
    };
    p.rect(
        r,
        9,
        fill,
        if on {
            Stroke::new(2.0, Tokens::FOCUS)
        } else {
            Stroke::new(1.0, Tokens::LINE)
        },
        StrokeKind::Inside,
    );
    p.text(
        r.left_center() + vec2(24.0, 0.0),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(20.0),
        if on { Tokens::FOCUS } else { Tokens::TEXT2 },
    );
    let x = r.left() + 46.0;
    let w = r.right() - x - 10.0;
    kit::elided(
        p,
        (egui::pos2(x, r.center().y - 9.0), Align2::LEFT_CENTER),
        name,
        semibold(13.5),
        Tokens::TEXT,
        w,
    );
    kit::elided(
        p,
        (egui::pos2(x, r.center().y + 9.0), Align2::LEFT_CENTER),
        hint,
        FontId::proportional(11.5),
        Tokens::TEXT2,
        w,
    );
    kit::focus_ring(ui, r, &resp);
    resp
}

fn running(ui: &mut Ui, r: &mut Running) -> bool {
    let p = r.progress();
    head(ui, ic::EXPORT, Tokens::FOCUS, t(K::Exporting));
    let k = p.frames as f32 / p.total.max(1) as f32;
    ui.add_space(2.0);
    ui.label(
        RichText::new(kit::percent(k))
            .font(display(34.0))
            .color(Tokens::TEXT),
    );
    // Measuring the sound comes first and has its own pace.
    let shown = match p.preparing {
        Some(k) => Some(k),
        None => (p.total > 0).then_some(k),
    };
    kit::bar(ui, t(K::Exporting), shown);
    ui.horizontal(|ui| {
        // The first moments say nothing about the rest.
        let left = p.total.saturating_sub(p.frames) as f64 / (p.speed as f64).max(0.01);
        let text = if p.preparing.is_some() {
            t(K::PreparingSound).into()
        } else if p.speed > 0.1 && r.began.elapsed() > Duration::from_secs(2) {
            tf(K::TimeLeft, &[("n", &length(secs(left)))])
        } else {
            t(K::Preparing).into()
        };
        ui.label(RichText::new(text).color(Tokens::TEXT2));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if p.speed > 0.1 {
                let speed = tf(K::FramesPerSecond, &[("n", &number(p.speed as f64, 0))]);
                ui.label(RichText::new(speed).font(mono(12.0)).color(Tokens::TEXT3))
                    .on_hover_text(p.encoder.as_str());
            }
        });
    });
    kit::note(ui, t(K::ExportKeepsGoing));
    ui.add_space(6.0);
    let mut close = false;
    kit::actions(ui, |ui| {
        close = kit::strong(ui, t(K::KeepEditing)).clicked();
        if r.stopping {
            ui.label(RichText::new(t(K::Stopping)).color(Tokens::TEXT2));
        } else if ui.button(t(K::CancelExport)).clicked() {
            r.stopping = true;
            if let Some(j) = &r.job {
                j.cancel();
            }
        }
    });
    close
}

/// The export running behind, in the top bar. A click opens it.
pub fn chip(ui: &mut Ui, p: &ExportProgress) -> bool {
    let k = p.frames as f32 / p.total.max(1) as f32;
    let (r, resp) = ui.allocate_exact_size(vec2(138.0, 28.0), Sense::click());
    let text = format!("{} {}", t(K::Exporting), kit::percent(k));
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &text));
    let painter = ui.painter();
    painter.rect_filled(r, 8, Tokens::BG2);
    painter
        .with_clip_rect(Rect::from_min_size(r.min, vec2(r.width() * k, r.height())))
        .rect_filled(r, 8, Tokens::FOCUS.gamma_multiply(0.35));
    painter.text(
        r.center(),
        Align2::CENTER_CENTER,
        &text,
        FontId::proportional(12.0),
        Tokens::TEXT,
    );
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_say_what_they_do() {
        let now = ExportSettings::default();
        let s = Preset::Uhd.settings(&now);
        assert_eq!((s.resolution, s.fps), (2160, 60));
        let p = Project::default();
        assert_eq!(p.output_size(s.resolution), (3840, 2160));
        let v = Preset::Vertical.settings(&now);
        let copy = shaped(&p, Some(Preset::Vertical), &v);
        assert_eq!(copy.output_size(v.resolution), (1080, 1920));
        assert_eq!(copy.canvas.fit, ScreenFit::SmartCrop);
        assert_eq!(p.canvas, Canvas::default(), "the document keeps its shape");
    }
    #[test]
    fn the_estimate_grows_with_what_is_asked() {
        let p = Project::default();
        let e = |x: Preset| estimate(&p, &x.settings(&ExportSettings::default()), 60_000_000);
        assert!(e(Preset::Small) < e(Preset::Hd) && e(Preset::Hd) < e(Preset::Uhd));
        // One minute of 4K60 at some 50 Mbit/s.
        assert!((250e6..600e6).contains(&e(Preset::Uhd)), "{}", e(Preset::Uhd));
    }
}
