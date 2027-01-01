//! The automatic edit: what it may do, how far it is, and what it did.

use super::desk::Desk;
use super::doc::length;
use super::engine::Engine;
use super::kit;
use super::text::*;
use crate::icons::regular as ic;
use crate::prefs;
use crate::said::{said, sentence};
use crate::theme::{display, semibold, Tokens};
use egui::{Align, Layout, RichText, Ui};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use takeo_core::autoedit::{AutoEditOptions, AutoEditReport};
use takeo_core::time::{Us, MS, SEC};
use takeo_engine::{AutoOutcome, AutoRequest, Stage, Transcriber};

enum News {
    At(Stage, f32),
    End(Box<Result<AutoOutcome, String>>),
}
struct Running {
    rx: Receiver<News>,
    cancel: Arc<AtomicBool>,
    stage: Stage,
    done: f32,
    /// Steps this run has, in order.
    steps: Vec<Stage>,
    stopping: bool,
}
enum State {
    /// Choosing what it may do.
    Options {
        note: String,
    },
    Running(Running),
    Summary {
        report: AutoEditReport,
        said: String,
        warnings: Vec<String>,
    },
    Failed(String),
}
#[derive(Default)]
pub struct Auto {
    state: Option<State>,
}
impl Drop for Auto {
    fn drop(&mut self) {
        if let Some(State::Running(r)) = &self.state {
            r.cancel.store(true, Relaxed);
        }
    }
}

impl Auto {
    pub fn running(&self) -> bool {
        matches!(self.state, Some(State::Running(_)))
    }
    /// The result replaces the whole document, and until its summary is closed "undo all" refers to it.
    pub fn holds(&self) -> bool {
        matches!(self.state, Some(State::Running(_) | State::Summary { .. }))
    }
    pub fn ask(&mut self) {
        if self.state.is_none() {
            self.state = Some(State::Options { note: String::new() });
        }
    }
    pub fn start(&mut self, ctx: &egui::Context, d: &mut Desk, engine: &Arc<dyn Engine>, req: AutoRequest) {
        d.play = Some(false);
        // Its undo would be lost in the result.
        d.toast = None;
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut steps = vec![Stage::Analyzing];
        if req.transcriber != Transcriber::Off {
            steps.push(Stage::Transcribing);
        }
        steps.push(Stage::Editing);
        if req.ai.is_some() {
            steps.push(Stage::Directing);
        }
        let (engine, dir, p, stop, ctx) = (
            engine.clone(),
            d.doc.dir.clone(),
            d.doc.p().clone(),
            cancel.clone(),
            ctx.clone(),
        );
        std::thread::spawn(move || {
            let news = |n| {
                // Nobody listens any more when the project was closed.
                let _ = tx.send(n);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            };
            let r = engine.auto_edit(&dir, &p, &req, &mut |s, k| news(News::At(s, k)), &stop);
            news(News::End(Box::new(r.map_err(|e| said(&e)))));
        });
        self.state = Some(State::Running(Running {
            rx,
            cancel,
            stage: Stage::Analyzing,
            done: 0.0,
            steps,
            stopping: false,
        }));
    }

    pub fn poll(&mut self, d: &mut Desk) {
        let Some(State::Running(r)) = &mut self.state else {
            return;
        };
        let end = loop {
            match r.rx.try_recv() {
                Ok(News::At(s, k)) => (r.stage, r.done) = (s, k.clamp(0.0, 1.0)),
                Ok(News::End(x)) => break *x,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => break Err(t(K::AutoStopped).into()),
            }
        };
        if r.stopping {
            self.state = None;
            return;
        }
        self.state = Some(match end {
            Ok(o) => {
                d.doc.replace(o.project);
                d.tidy();
                d.go(0);
                let mut warnings: Vec<String> = o.warnings.iter().map(said).collect();
                for w in o.report.warnings.iter().map(said) {
                    if !warnings.contains(&w) {
                        warnings.push(w);
                    }
                }
                State::Summary {
                    report: o.report,
                    said: o.summary,
                    warnings,
                }
            }
            Err(e) => State::Failed(e),
        });
    }

    /// `true` when the person chose to begin, with what the director should know.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        d: &mut Desk,
        options: &mut AutoEditOptions,
        ai: bool,
    ) -> Option<String> {
        let state = self.state.as_mut()?;
        let mut close = false;
        let mut begin = None;
        let r = egui::Modal::new(egui::Id::unique("auto"))
            .frame(super::sheet())
            .show(ctx, |ui| {
                ui.set_width(460.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                match state {
                    State::Options { note } => {
                        head(ui, ic::MAGIC_WAND, t(K::AutoEdit), t(K::AutoIntro));
                        let camera = d.p().takes.iter().any(|t| t.camera.is_some());
                        choices(ui, options, camera);
                        if ai {
                            kit::caption(ui, t(K::AutoNote));
                            ui.add(
                                egui::TextEdit::multiline(note)
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY)
                                    .margin(egui::Margin::symmetric(10, 7))
                                    .hint_text(RichText::new(t(K::AutoNoteHint)).color(Tokens::TEXT3)),
                            )
                            .widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::TextInput, true, t(K::AutoNote))
                            });
                        }
                        ui.add_space(6.0);
                        kit::actions(ui, |ui| {
                            if kit::strong(ui, t(K::AutoBegin)).clicked() {
                                begin = Some(note.trim().to_owned());
                            }
                            if ui.button(t(K::Cancel)).clicked() {
                                close = true;
                            }
                            kit::note(ui, t(K::AutoKeeps));
                        });
                    }
                    State::Running(r) => running(ui, r),
                    State::Summary {
                        report,
                        said,
                        warnings,
                    } => {
                        summary(ui, report, said, warnings);
                        ui.add_space(10.0);
                        kit::actions(ui, |ui| {
                            if kit::strong(ui, t(K::SeeResult)).clicked() {
                                close = true;
                                d.play = Some(true);
                            }
                            if ui.button(t(K::UndoAll)).clicked() {
                                d.undo();
                                close = true;
                            }
                        });
                    }
                    State::Failed(e) => {
                        head(ui, ic::WARNING_CIRCLE, t(K::AutoFailed), &sentence(e));
                        ui.add_space(6.0);
                        kit::actions(ui, |ui| {
                            close = ui.button(t(K::Close)).clicked();
                        });
                    }
                }
            });
        // While it works, a click outside or Escape must not lose the progress.
        if (close || r.should_close()) && !matches!(state, State::Running(_)) {
            self.state = None;
            // For what was waiting.
            ctx.request_repaint();
        }
        if begin.is_some() {
            self.state = None;
        }
        begin
    }
}

fn head(ui: &mut Ui, icon: &str, title: &str, text: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon).size(20.0).color(Tokens::FOCUS));
        ui.label(RichText::new(title).font(display(18.0)).color(Tokens::TEXT));
    });
    ui.add(egui::Label::new(RichText::new(text).color(Tokens::TEXT2)).wrap());
    ui.add_space(4.0);
}

/// How long the mouse has to be still for the camera to take the screen of whoever just talks.
pub fn stillness(ui: &mut Ui, still: &mut Us) {
    kit::caption(ui, t(K::MouseStill));
    let all = [5, 8, 15, 30].map(|n| (n * SEC, tf(K::SecondsN, &[("n", &n)])));
    let all = all.each_ref().map(|(v, name)| (*v, name.as_str()));
    kit::segments(ui, t(K::MouseStill), still, &all);
}

/// `camera`: whether the person was filmed. In the settings the same choices, with the same names, are for every video.
fn choices(ui: &mut Ui, o: &mut AutoEditOptions, camera: bool) {
    kit::halves(ui, |c| {
        use prefs::{t, K};
        let ui = &mut c[0];
        ui.spacing_mut().item_spacing.y = 2.0;
        kit::switch(ui, t(K::Silences), &mut o.cut_silences);
        kit::switch(ui, t(K::Fillers), &mut o.remove_fillers);
        kit::switch(ui, t(K::Retakes), &mut o.remove_retakes);
        let mut fast = o.idle_speed > 1.0;
        if kit::switch(ui, t(K::Idle), &mut fast).changed() {
            o.idle_speed = if fast { 4.0 } else { 1.0 };
        }
        kit::switch(ui, t(K::Music), &mut o.music);
        let ui = &mut c[1];
        ui.spacing_mut().item_spacing.y = 2.0;
        kit::switch(ui, t(K::Zooms), &mut o.zooms);
        kit::switch(ui, t(K::Full), &mut o.full_screen);
        kit::switch(ui, t(K::Layouts), &mut o.camera_layouts);
        kit::switch(ui, t(K::Captions), &mut o.captions);
        kit::switch(ui, t(K::Highlights), &mut o.highlights);
        kit::switch(ui, t(K::Opening), &mut o.opening_card);
    });
    if o.cut_silences {
        ui.add_space(4.0);
        // Which pauses count, by the rhythm they leave.
        let mut pace = match o.min_silence / MS {
            ..=500 => 2,
            501..=900 => 1,
            _ => 0,
        };
        kit::caption(ui, t(K::OptRhythm));
        if kit::segments(
            ui,
            t(K::OptRhythm),
            &mut pace,
            &[(0, t(K::PaceCalm)), (1, t(K::PaceNormal)), (2, t(K::PaceFast))],
        ) {
            (o.min_silence, o.padding) =
                [(1200 * MS, 250 * MS), (700 * MS, 140 * MS), (400 * MS, 90 * MS)][pace];
        }
    }
    if camera && o.camera_layouts {
        ui.add_space(4.0);
        kit::switch(ui, prefs::t(prefs::K::Talk), &mut o.talk_full);
        if o.talk_full {
            stillness(ui, &mut o.talk_after);
        }
    }
}

fn running(ui: &mut Ui, r: &mut Running) {
    head(ui, ic::MAGIC_WAND, t(K::AutoRunning), t(K::AutoRunningHint));
    let now = r.steps.iter().position(|s| *s == r.stage).unwrap_or(0);
    for (i, s) in r.steps.iter().enumerate() {
        let name = t(match s {
            Stage::Analyzing => K::StageAnalyze,
            Stage::Transcribing => K::StageTranscribe,
            Stage::Editing => K::StageEdit,
            Stage::Directing => K::StageDirect,
        });
        ui.horizontal(|ui| {
            ui.set_min_height(26.0);
            let (icon, c) = match i.cmp(&now) {
                std::cmp::Ordering::Less => (ic::CHECK_CIRCLE, Tokens::OK),
                std::cmp::Ordering::Equal => (ic::CIRCLE, Tokens::FOCUS),
                _ => (ic::CIRCLE, Tokens::BG4),
            };
            if i == now {
                ui.add(egui::Spinner::new().size(16.0).color(c));
            } else {
                ui.label(RichText::new(icon).size(17.0).color(c));
            }
            let text = RichText::new(name);
            ui.label(match i.cmp(&now) {
                std::cmp::Ordering::Less => text.color(Tokens::TEXT2),
                std::cmp::Ordering::Equal => text.font(semibold(13.0)).color(Tokens::TEXT),
                _ => text.color(Tokens::TEXT3),
            });
            if i == now && r.done > 0.0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(kit::percent(r.done))
                            .font(crate::theme::mono(12.0))
                            .color(Tokens::TEXT2),
                    );
                });
            }
        });
    }
    ui.add_space(4.0);
    let all = (now as f32 + r.done) / r.steps.len().max(1) as f32;
    kit::bar(ui, t(K::AutoRunning), Some(all));
    ui.add_space(8.0);
    kit::actions(ui, |ui| {
        if r.stopping {
            ui.label(RichText::new(t(K::Stopping)).color(Tokens::TEXT2));
        } else if ui.button(t(K::Cancel)).clicked() {
            r.stopping = true;
            r.cancel.store(true, Relaxed);
        }
    });
}

fn summary(ui: &mut Ui, r: &AutoEditReport, said: &str, warnings: &[String]) {
    let saved = r.original - r.edited;
    let text = if saved > 1_000_000 {
        tf(
            K::SummaryShorter,
            &[("from", &length(r.original)), ("to", &length(r.edited))],
        )
    } else {
        t(K::SummaryReady).into()
    };
    head(ui, ic::CHECK_CIRCLE, t(K::AutoDone), &text);
    let facts = [
        (r.silences_cut, K::DidSilence, K::DidSilences, ic::WAVEFORM),
        (r.fillers_cut, K::DidFiller, K::DidFillers, ic::SCISSORS),
        (
            r.retakes_cut,
            K::DidRetake,
            K::DidRetakes,
            ic::CLOCK_COUNTER_CLOCKWISE,
        ),
        (r.sped_up, K::DidFast, K::DidFasts, ic::GAUGE),
        (r.zooms, K::DidZoom, K::DidZooms, ic::MAGNIFYING_GLASS_PLUS),
        (r.camera, K::DidCamera, K::DidCameras, ic::USER_RECTANGLE),
        (r.highlights, K::DidHighlight, K::DidHighlights, ic::MEGAPHONE),
    ];
    for (n, one, many, icon) in facts.into_iter().filter(|f| f.0 > 0) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon).size(16.0).color(Tokens::TEXT2));
            let text = if n == 1 {
                t(one).to_owned()
            } else {
                tf(many, &[("n", &n)])
            };
            ui.label(RichText::new(text).color(Tokens::TEXT));
        });
    }
    if !said.is_empty() {
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(ic::SPARKLE).size(16.0).color(Tokens::FOCUS));
            ui.add(egui::Label::new(RichText::new(said).color(Tokens::TEXT)).wrap());
        });
    }
    if !warnings.is_empty() {
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(Tokens::BG2)
            .corner_radius(8)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for w in warnings {
                    warning(ui, w);
                }
            });
    }
}
pub fn warning(ui: &mut Ui, w: &str) {
    ui.horizontal_top(|ui| {
        ui.label(RichText::new(ic::INFO).size(15.0).color(Tokens::WARN));
        ui.add(egui::Label::new(RichText::new(w).color(Tokens::TEXT2)).wrap());
    });
}
