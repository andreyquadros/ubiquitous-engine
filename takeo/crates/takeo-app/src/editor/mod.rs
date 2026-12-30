//! The editor of one project: preview, timeline, inspector, assistant and export.

mod add;
mod assistant;
mod auto;
mod desk;
mod doc;
mod engine;
mod export;
mod files;
mod geometry;
mod inspector;
mod keys;
mod kit;
mod pen;
mod preview;
mod stage;
#[cfg(test)]
mod tests;
mod text;
mod timeline;
mod transcript;
mod work;

use crate::app::{Go, Shell};
use crate::icons::regular as ic;
use crate::said::{said, sentence};
use crate::settings::Settings;
use crate::theme::{semibold, Tokens};
use crate::widgets::icon_button;
use desk::{Ask, Desk, Sel, Side, Tab, Toast};
use doc::{Doc, SaveState};
use egui::{
    vec2, Align, Align2, Color32, Frame, Key, Layout, Margin, Modifiers, Panel, RichText, Stroke, Ui,
};
use engine::{Engine, Native};
use files::Dialogs;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use takeo_ai::AiConfig;
use takeo_core::autoedit::AutoEditOptions;
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{Us, SEC};
use takeo_core::timeline::{keep_music, TimelineMap};
use takeo_engine::{AutoRequest, ProjectDir};
use text::*;

pub struct Editor {
    desk: Desk,
    engine: Arc<dyn Engine>,
    dialogs: Dialogs,
    preview: preview::Preview,
    stage: stage::Stage,
    timeline: timeline::Timeline,
    transcript: transcript::TranscriptPanel,
    assistant: assistant::Assistant,
    auto: auto::Auto,
    exporter: export::Exporter,
    /// A window of the system that is open, and what for.
    picking: Option<(Ask, Receiver<Option<PathBuf>>)>,
    work: work::Work,
    /// Warnings of the preview that were already shown.
    warned: Vec<String>,
    /// Version of the document the preview has.
    shown: u64,
    help: bool,
    /// While only the video is shown: whether the window already filled the screen.
    screen_before: Option<bool>,
    /// The panel on the left was never chosen by the person: it opens by itself where there is room.
    side_free: bool,
    /// The name of the project while it is being typed.
    naming: Option<String>,
}

/// The surface of a dialog.
fn sheet() -> Frame {
    Frame::new()
        .fill(Tokens::BG1)
        .stroke(Stroke::new(1.0, Tokens::BG4))
        .corner_radius(14)
        .inner_margin(24)
        .shadow(egui::Shadow {
            offset: [0, 18],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha(130),
        })
}

impl Editor {
    /// With `auto`, starts the automatic edit at once and shows its progress.
    pub fn open(
        ctx: &egui::Context,
        shell: &Shell,
        dir: ProjectDir,
        project: Project,
        auto: bool,
    ) -> anyhow::Result<Self> {
        let request = auto.then(|| shell.auto_request());
        Ok(Self::open_with(
            ctx,
            &shell.gpu,
            Arc::new(Native),
            dir,
            project,
            request,
        ))
    }
    fn open_with(
        ctx: &egui::Context,
        gpu: &egui_wgpu::RenderState,
        engine: Arc<dyn Engine>,
        dir: ProjectDir,
        project: Project,
        auto: Option<AutoRequest>,
    ) -> Self {
        let doc = Doc::new(engine.clone(), dir.clone(), project);
        let preview = preview::Preview::new(gpu, ctx.clone(), engine.clone(), dir, doc.p().clone());
        let mut e = Self {
            exporter: export::Exporter::new(doc.p().export.clone()),
            shown: doc.rev(),
            desk: Desk::new(doc),
            engine,
            dialogs: Dialogs::default(),
            preview,
            stage: Default::default(),
            timeline: Default::default(),
            transcript: Default::default(),
            assistant: Default::default(),
            auto: Default::default(),
            picking: None,
            work: Default::default(),
            warned: vec![],
            help: false,
            screen_before: None,
            side_free: true,
            naming: None,
        };
        if let Some(r) = auto {
            e.edit_added(ctx, r);
        }
        e
    }
    /// The automatic edit of a recording that has just arrived. The rest of the video may already have its edit, which
    /// nobody asked to redo.
    fn edit_added(&mut self, ctx: &egui::Context, mut r: AutoRequest) {
        let p = self.desk.doc.p();
        // Nothing was ever done to a project of which everything has just been recovered.
        let raw = |c: &Clip| {
            *c == Clip {
                id: c.id.clone(),
                ..Clip::take(c.take_id().unwrap_or_default(), c.range.start, c.range.end)
            }
        };
        let raw = p.clips.iter().all(raw) && p.takes.iter().all(|t| t.transcript.is_none());
        r.only = p
            .takes
            .last()
            .filter(|_| p.clips.len() > 1 && !raw)
            .map(|t| t.id.clone());
        if r.only.is_some() {
            r.ai = None;
        }
        self.auto_edit(ctx, r);
    }
    fn auto_edit(&mut self, ctx: &egui::Context, r: AutoRequest) {
        // It does the same over its own cuts, and nobody waits for a film to be read twice.
        self.work.stop_looking();
        self.auto.start(ctx, &mut self.desk, &self.engine, r);
    }

    pub fn dir(&self) -> &std::path::Path {
        &self.desk.doc.dir.dir
    }
    #[cfg(test)]
    pub fn project(&self) -> &Project {
        self.desk.p()
    }
    #[cfg(test)]
    pub fn put(&mut self, p: Project) {
        self.desk.doc.replace(p);
    }
    /// A recording joined the project on the disk: its takes come to the document that is open, which may be ahead
    /// of the file, and they are edited by themselves.
    pub fn recorded(&mut self, ctx: &egui::Context, shell: &Shell, saved: &Project) {
        let mut p = Project::clone(self.desk.p());
        let new: Vec<&Take> = saved
            .takes
            .iter()
            .filter(|t| p.takes.iter().all(|o| o.id != t.id))
            .collect();
        let of_new =
            |c: &&Clip| matches!(&c.source, ClipSource::Take { take } if new.iter().any(|t| t.id == *take));
        p.clips.extend(saved.clips.iter().filter(of_new).cloned());
        p.takes.extend(new.into_iter().cloned());
        let now = TimelineMap::new(&p).duration;
        keep_music(&mut p.music, self.desk.doc.duration(), now);
        self.desk.doc.replace(p);
        self.edit_added(ctx, shell.auto_request());
        self.sync();
    }

    /// Channels and state machines; also runs while the window is hidden.
    pub fn logic(&mut self, ctx: &egui::Context, _shell: &mut Shell) {
        let d = &mut self.desk;
        d.doc.autosave(ctx);
        self.auto.poll(d);
        self.exporter.poll(ctx, d, &self.engine);
        // What arrives during the automatic edit goes on top of its result, or it would be replaced with it.
        if !self.auto.holds() {
            self.assistant.poll(d);
            // In the middle of a gesture it would cut its undo step in two.
            if ctx.input(|i| !i.pointer.any_down() && !i.pointer.any_released()) {
                self.work.poll(d);
            }
        }
        if let Some((what, rx)) = &self.picking {
            match rx.try_recv() {
                Ok(file) => {
                    let what = what.clone();
                    self.picking = None;
                    if let Some(f) = file {
                        self.work.import(ctx, d, &self.engine, what, f);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.picking = None,
                Err(_) => {}
            }
        }
        self.sync();
    }
    /// Hands the current version of the document to the preview.
    fn sync(&mut self) {
        if self.shown != self.desk.doc.rev() {
            self.shown = self.desk.doc.rev();
            self.preview.set_project(self.desk.doc.p().clone());
            let end = self.desk.doc.duration();
            if self.desk.playhead >= end {
                self.desk.show(end);
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame, shell: &mut Shell) -> Option<Go> {
        let now = self.preview.poll();
        // The preview hears at the end of the pass where the needle went before it.
        if self.desk.seek.is_none() {
            self.desk.playhead = now.position.min(self.desk.doc.duration());
        }
        self.desk.playing = now.playing;
        for w in self.preview.warnings() {
            if !self.warned.contains(&w) {
                self.desk.complain(said(&w));
                self.warned.push(w);
            }
        }
        self.keys(ui);

        let ai = shell.ai();
        let mut go = None;
        if self.stage.theater {
            self.transcript.unseen(&mut self.desk);
            egui::CentralPanel::no_frame().show(ui, |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0, Color32::BLACK);
                self.stage.ui(ui, &mut self.desk, &mut self.preview, &now);
            });
        } else {
            self.panels(ui, &now, ai.clone(), &mut shell.settings, &mut go);
            let d = &self.desk;
            let camera = &d.p().camera;
            if !camera.enabled || !camera.center_face {
                self.work.face_unused();
            } else if d.tab == Tab::Camera && d.sel == Sel::None && !self.auto.holds() {
                // Whoever comes to dress the camera sees it with the face in the middle, without asking.
                self.work.face(ui.ctx(), &self.desk, &self.engine, false);
            }
            self.desk.looking = self.work.looking();
        }

        let ctx = ui.ctx().clone();
        self.fill_screen(&ctx);
        if let Some(note) = self
            .auto
            .ui(&ctx, &mut self.desk, &mut shell.settings.auto, ai.is_some())
        {
            let mut req = shell.auto_request();
            if let Some((_, o)) = &mut req.ai {
                o.instructions = note;
            }
            self.auto_edit(&ctx, req);
        }
        self.exporter.ui(&ctx, &mut self.desk, frame, &self.dialogs);
        if self.help && keys::sheet(&ctx) {
            self.help = false;
        }
        self.toast(ui);
        self.drop_hint(&ctx);
        let later = std::mem::take(&mut self.work.later);
        self.bring(&ctx, later);
        if let Some(a) = self.desk.ask.take() {
            self.attend(&ctx, frame, a, ai, &shell.settings.auto, &mut go);
        }
        if let Some(e) = self.desk.doc.error.take() {
            self.desk.complain(e);
        }

        // A gesture is one undo step, and it ends when the button comes up.
        if ui.input(|i| !i.pointer.any_down()) && !ctx.egui_wants_keyboard_input() {
            self.desk.doc.seal();
        }
        self.sync();
        if let Some(t) = self.desk.seek.take() {
            self.timeline.show_time(t);
            self.preview.seek(t);
        }
        if let Some(on) = self.desk.play.take() {
            self.preview.set_playing(on);
        }
        self.desk.doc.autosave(&ctx);
        go
    }

    /// Watching the video alone takes the whole screen, and gives it back as it was.
    fn fill_screen(&mut self, ctx: &egui::Context) {
        let command = |on| ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        match (self.stage.theater, self.screen_before) {
            (true, None) => {
                let was = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                self.screen_before = Some(was);
                command(true);
            }
            (false, Some(was)) => {
                self.screen_before = None;
                command(was);
            }
            _ => {}
        }
    }

    fn panels(
        &mut self,
        ui: &mut Ui,
        now: &preview::Now,
        ai: Option<AiConfig>,
        settings: &mut Settings,
        go: &mut Option<Go>,
    ) {
        let size = ui.available_size();
        let side = self.desk.side;
        Panel::top(egui::Id::unique("bar"))
            .exact_size(52.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(Tokens::BG1)
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ui, |ui| self.bar(ui, go));
        Panel::bottom(egui::Id::unique("timeline"))
            .resizable(true)
            .default_size((size.y * 0.36).clamp(200.0, 360.0))
            .size_range(170.0..=(size.y * 0.55).max(200.0))
            .frame(Frame::new().fill(Tokens::BG1))
            .show(ui, |ui| self.timeline.ui(ui, &mut self.desk, &self.engine));
        Panel::right(egui::Id::unique("inspector"))
            .resizable(false)
            .exact_size(inspector::WIDTH)
            .frame(Frame::new().fill(Tokens::BG1))
            .show(ui, |ui| {
                inspector::show(ui, &mut self.desk, ai.is_some(), &*self.engine, settings)
            });
        // A click on a caption asks for its words.
        self.side_free &= self.desk.side == side;
        if self.side_free {
            let roomy = size.x >= 1240.0;
            self.desk.side = (roomy && !self.desk.p().clips.is_empty()).then_some(Side::Transcript);
        }
        // In a small window the pen needs the room.
        let squeezed = self.stage.pen.is_some() && size.x < 1240.0;
        let side = self.desk.side.filter(|_| !squeezed);
        if side != Some(Side::Transcript) {
            self.transcript.unseen(&mut self.desk);
        }
        if let Some(side) = side {
            Panel::left(egui::Id::unique("side"))
                .resizable(true)
                .default_size(if size.x < 1240.0 { 240.0 } else { 300.0 })
                .size_range(230.0..=420.0)
                .frame(Frame::new().fill(Tokens::BG1).inner_margin(Margin {
                    left: 14,
                    right: 8,
                    top: 8,
                    bottom: 8,
                }))
                .show(ui, |ui| self.side(ui, side, ai));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, Tokens::BG0);
            self.stage.ui(ui, &mut self.desk, &mut self.preview, now);
        });
    }

    fn side(&mut self, ui: &mut Ui, side: Side, ai: Option<AiConfig>) {
        let row = vec2(ui.available_width(), 34.0);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, ic::X, t(K::ClosePanel)).clicked() {
                self.desk.side = None;
                self.side_free = false;
            }
            let mut s = side;
            let options = [
                (Side::Transcript, t(K::TranscriptTab)),
                (Side::Assistant, t(K::AssistantTab)),
            ];
            if kit::segments(ui, t(K::SidePanel), &mut s, &options) {
                self.desk.side = Some(s);
                self.side_free = false;
            }
        });
        ui.add_space(6.0);
        match side {
            Side::Transcript => self.transcript.ui(ui, &mut self.desk),
            Side::Assistant => self.assistant.ui(ui, &mut self.desk, &self.engine, ai),
        }
    }

    // ------------------------------------------------------------------------------------- top bar

    fn bar(&mut self, ui: &mut Ui, go: &mut Option<Go>) {
        ui.spacing_mut().item_spacing.x = 4.0;
        let full = ui.available_width();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let text = RichText::new(format!("{}  {}", ic::EXPORT, t(K::Export)))
                .font(semibold(13.5))
                .color(Tokens::ON_ACCENT);
            let b = egui::Button::new(text)
                .fill(Tokens::ACCENT)
                .stroke(Stroke::NONE)
                .min_size(vec2(108.0, 34.0));
            let ready = self.desk.doc.duration() > 0;
            if let Some(p) = self.exporter.progress() {
                if export::chip(ui, &p) {
                    self.exporter.shown = true;
                }
            } else if ui
                .add_enabled(ready, b)
                .on_hover_text(format!("{} E", keys::command()))
                .clicked()
            {
                self.exporter.open(&mut self.desk);
            }
            ui.add_space(6.0);
            let text = format!("{}  {}", ic::MAGIC_WAND, t(K::AutoEdit));
            let wand = egui::Button::new(RichText::new(text).font(semibold(13.0)))
                .fill(Tokens::BG3)
                .min_size(vec2(0.0, 34.0));
            if ui.add_enabled(ready, wand).clicked() {
                self.desk.ask = Some(Ask::AutoEdit);
            }
            ui.add_space(6.0);
            if icon_button(ui, ic::KEYBOARD, t(K::Shortcuts)).clicked() {
                self.help = true;
            }
            let on = self.desk.side == Some(Side::Assistant);
            if kit::icon_toggle(ui, ic::CHAT_CIRCLE_DOTS, t(K::AssistantTab), on).clicked() {
                self.desk.side = (!on).then_some(Side::Assistant);
                self.side_free = false;
            }
            let on = self.desk.side == Some(Side::Transcript);
            if kit::icon_toggle(ui, ic::ARTICLE, t(K::TranscriptTab), on).clicked() {
                self.desk.side = (!on).then_some(Side::Transcript);
                self.side_free = false;
            }
            self.work.chip(ui);

            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if icon_button(ui, ic::CARET_LEFT, t(K::Projects)).clicked() {
                    *go = Some(Go::Home);
                }
                self.name(ui, full);
                self.saved(ui);
                ui.add_space(8.0);
                let undo = self.desk.doc.can_undo();
                let redo = self.desk.doc.can_redo();
                let b = |ui: &mut Ui, on, icon, k| {
                    ui.add_enabled_ui(on, |ui| icon_button(ui, icon, t(k)))
                        .inner
                        .clicked()
                };
                if b(ui, undo, ic::ARROW_U_UP_LEFT, K::Undo) {
                    self.desk.undo();
                }
                if b(ui, redo, ic::ARROW_U_UP_RIGHT, K::Redo) {
                    self.desk.redo();
                }
            });
        });
    }
    /// The name looks like a title and is a field.
    fn name(&mut self, ui: &mut Ui, full: f32) {
        let editing = self.naming.is_some();
        let mut s = self.naming.take().unwrap_or_else(|| self.desk.p().name.clone());
        let g = ui
            .painter()
            .layout_no_wrap(s.clone(), semibold(14.0), Tokens::TEXT);
        let most = (full - 760.0).clamp(90.0, 340.0);
        let r = ui.add(
            egui::TextEdit::singleline(&mut s)
                .id(egui::Id::unique("project-name"))
                .font(semibold(14.0))
                .align(Align2::LEFT_CENTER)
                .desired_width((g.size().x + 6.0).clamp(60.0, most))
                .margin(Margin::symmetric(8, 6))
                .frame(if editing {
                    Frame::new().fill(Tokens::BG2).corner_radius(7)
                } else {
                    Frame::NONE
                }),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, t(K::ProjectName)));
        let given_up = ui.input(|i| i.key_pressed(Key::Escape));
        if r.has_focus() || (editing && !given_up) {
            self.naming = Some(s);
        }
        if !r.has_focus() {
            self.rename();
        }
        r.on_hover_text(t(K::RenameHint));
    }
    /// What was typed as the name of the project is its name.
    fn rename(&mut self) {
        let Some(s) = self.naming.take() else { return };
        let s = s.trim();
        if !s.is_empty() && s != self.desk.p().name {
            self.desk.doc.op(EditOp::Rename { name: s.into() });
        }
    }
    /// Quiet when all is well, plain when it is not.
    fn saved(&mut self, ui: &mut Ui) {
        let small = |s: &str, c| RichText::new(s.to_owned()).size(12.0).color(c);
        match self.desk.doc.state() {
            SaveState::Saved => {
                ui.label(small(ic::CHECK, Tokens::TEXT3))
                    .on_hover_text(t(K::Saved));
            }
            SaveState::Pending | SaveState::Saving => {
                ui.label(small(t(K::Saving), Tokens::TEXT3));
            }
            SaveState::Failed(e) => {
                let text = format!("{}  {}", ic::WARNING_CIRCLE, t(K::NotSaved));
                let b = egui::Button::new(small(&text, Tokens::WARN)).frame_when_inactive(false);
                if ui.add(b).on_hover_text(sentence(e)).clicked() {
                    // Tries again now, and the toast says why if it fails.
                    if let Err(e) = self.desk.doc.save() {
                        self.desk.complain(said(&e));
                    }
                }
            }
        }
    }

    // -------------------------------------------------------------------------- toasts, drops, requests

    fn toast(&mut self, ui: &Ui) {
        let Some(k) = &self.desk.toast else { return };
        let left = Toast::TIME.saturating_sub(k.since.elapsed());
        if left.is_zero() {
            self.desk.toast = None;
            return;
        }
        ui.ctx().request_repaint_after(left);
        let undo = k.undo == Some(self.desk.doc.rev());
        let (text, bad) = (k.text.clone(), k.bad);
        let bottom = ui.ctx().content_rect().bottom();
        let y = (bottom * 0.62).max(bottom - 400.0);
        let (mut close, mut back) = (false, false);
        egui::Area::new(egui::Id::unique("toast"))
            .order(egui::Order::Tooltip)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(ui.ctx().content_rect().center().x, y))
            .show(ui.ctx(), |ui| {
                sheet().inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if bad {
                            ui.label(RichText::new(ic::WARNING_CIRCLE).size(16.0).color(Tokens::WARN));
                        }
                        ui.scope(|ui| {
                            ui.set_max_width(460.0);
                            ui.add(
                                egui::Label::new(RichText::new(&text).color(Tokens::TEXT)).wrap_mode(
                                    if text.chars().count() > 70 {
                                        egui::TextWrapMode::Wrap
                                    } else {
                                        egui::TextWrapMode::Extend
                                    },
                                ),
                            );
                        });
                        if undo {
                            back = ui.button(t(K::Undo)).clicked();
                        }
                        if bad {
                            close = icon_button(ui, ic::X, t(K::Close)).clicked();
                        }
                    });
                });
            });
        if back {
            self.desk.undo();
        }
        if close {
            self.desk.toast = None;
        }
    }

    /// Files held over the window. The shell hands them over when they are dropped.
    fn drop_hint(&self, ctx: &egui::Context) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let r = ctx.content_rect();
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("drop"),
        ));
        p.rect_filled(r, 0, Tokens::BG0.gamma_multiply(0.82));
        p.rect_stroke(
            r.shrink(18.0),
            16,
            Stroke::new(2.0, Tokens::FOCUS),
            egui::StrokeKind::Inside,
        );
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            t(K::DropHere),
            crate::theme::display(20.0),
            Tokens::TEXT,
        );
    }
    /// Files dropped on the window or chosen in the shell's menu.
    pub fn import(&mut self, files: Vec<PathBuf>) {
        self.work.later.extend(files);
    }
    fn bring(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        for f in files {
            let what = if files::has(&f, files::IMAGES) {
                Ask::PickImage
            } else if files::has(&f, files::SOUNDS) {
                Ask::PickMusic
            } else if files::has(&f, files::VIDEOS) {
                Ask::PickVideo
            } else {
                let name = f
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.desk.complain(tf(K::UnknownFile, &[("name", &name)]));
                continue;
            };
            self.work.import(ctx, &self.desk, &self.engine, what, f);
        }
    }

    fn attend(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        ask: Ask,
        ai: Option<AiConfig>,
        auto: &AutoEditOptions,
        go: &mut Option<Go>,
    ) {
        let d = &mut self.desk;
        match ask {
            Ask::PickBackground | Ask::PickImage | Ask::PickLogo | Ask::ReplaceImage(_) => {
                self.pick(ctx, frame, ask, K::Images, files::IMAGES)
            }
            Ask::PickMusic => self.pick(ctx, frame, ask, K::Sounds, files::SOUNDS),
            Ask::PickVideo => self.pick(ctx, frame, ask, K::Videos, files::VIDEOS),
            Ask::Record => *go = Some(Go::Record(Some(d.doc.dir.clone()))),
            Ask::OpenAiSettings => *go = Some(Go::Settings(crate::prefs::Tab::Ai)),
            Ask::AutoEdit => self.auto.ask(),
            Ask::AutoZoom(scale) => self.work.zooms(ctx, d, &self.engine, scale),
            Ask::Face => self.work.face(ctx, d, &self.engine, true),
            Ask::Talk => self.work.talk(ctx, d, &self.engine, auto),
            Ask::Pen => match self.stage.pen.take() {
                Some(pen) => {
                    pen.commit(d);
                    d.drawing = false;
                }
                None => self.stage.take_pen(d),
            },
            Ask::Board => {
                add::Thing::Board.add(d);
                // Whoever opens a board wants to write on it. What was already drawn goes on the board.
                if self.stage.pen.as_ref().is_none_or(|p| p.strokes.is_empty()) {
                    self.stage.take_pen(d);
                }
            }
            Ask::Translate(_) | Ask::Metadata | Ask::Motion(_) => match ai {
                Some(cfg) => self.work.ask(ctx, d, &self.engine, cfg, ask),
                // The key was removed meanwhile.
                None => d.complain(t(K::AssistantOff)),
            },
        }
    }
    fn pick(&mut self, ctx: &egui::Context, frame: &eframe::Frame, ask: Ask, name: K, ext: &[&str]) {
        if self.picking.is_none() {
            self.picking = Some((ask, (self.dialogs.open)(frame, ctx, t(name), ext)));
        }
    }

    // ---------------------------------------------------------------------------------------- keyboard

    fn keys(&mut self, ui: &Ui) {
        if ui.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        let (none, cmd, shift) = (Modifiers::NONE, Modifiers::COMMAND, Modifiers::SHIFT);
        let typing = !kit::keys_free(ui) || self.transcript.typing(ui);
        let hit = |m, k| ui.input_mut(|i| i.consume_key(m, k));
        if hit(cmd, Key::E) && self.desk.doc.duration() > 0 {
            self.exporter.open(&mut self.desk);
        }
        if hit(cmd, Key::S) {
            match self.save() {
                Ok(()) => self.desk.say(t(K::Saved), false),
                Err(e) => self.desk.complain(said(&e)),
            }
        }
        let d = &mut self.desk;
        if typing || d.drawing {
            return;
        }
        if hit(cmd | shift, Key::Z) || hit(cmd, Key::Y) {
            d.redo();
        }
        if hit(cmd, Key::Z) {
            d.undo();
        }
        // A button that has the focus is pressed with the space bar.
        let free = ui.memory(|m| m.focused().is_none());
        if free && hit(none, Key::Space) {
            stage::toggle(d);
        }
        if hit(none, Key::K) {
            d.play = Some(false);
        }
        if hit(none, Key::L) {
            if d.playing {
                d.go(d.playhead + 5 * SEC);
            } else {
                stage::toggle(d);
            }
        }
        if hit(none, Key::J) {
            d.go(d.playhead - 5 * SEC);
        }
        // From the number of the frame: adding rounded lengths would drift away from the frames.
        let grid = |t: Us, by: Us| ((t * 30 + SEC / 2) / SEC + by) * SEC / 30;
        // With words chosen, Shift + arrows belong to the transcript.
        for (key, by) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
            if free && ui.input(|i| i.modifiers.is_none()) && hit(none, key) {
                d.go(grid(d.playhead, by));
            }
            if free
                && !self.transcript.has_choice()
                && ui.input(|i| i.modifiers.shift_only())
                && hit(shift, key)
            {
                d.go(d.playhead + by * SEC);
            }
        }
        if hit(none, Key::Home) {
            d.go(0);
        }
        if hit(none, Key::End) {
            d.go(d.doc.duration());
        }
        if ui.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Text(s) if s == "?"))
        }) {
            self.help = true;
        }
        if self.stage.theater {
            if hit(none, Key::Escape) || hit(none, Key::V) {
                self.stage.theater = false;
            }
            return;
        }
        if hit(none, Key::V) {
            self.stage.theater = true;
        }
        if d.p().clips.is_empty() {
            return;
        }
        if hit(none, Key::S) {
            d.split();
        }
        let chosen = d.range.is_some() || d.sel != Sel::None;
        if chosen && (hit(none, Key::Delete) || hit(none, Key::Backspace)) {
            match d.sel.clone() {
                // What is hidden cannot be deleted again: the key brings it back.
                Sel::Cut { take, range } if d.range.is_none() => d.restore(&take, range),
                _ => d.delete(),
            }
        }
        if chosen && hit(none, Key::Escape) {
            d.select(Sel::None);
        }
        for (key, f) in [
            (Key::Z, Desk::add_zoom as fn(&mut Desk)),
            (Key::F, Desk::add_full),
            (Key::M, Desk::add_chapter),
            (Key::T, |d| add::Thing::Text.add(d)),
            (Key::B, add::board),
            (Key::P, |d| d.ask = Some(Ask::Pen)),
        ] {
            if hit(none, key) {
                f(d);
                match d.sel {
                    Sel::Zoom(_) | Sel::Full(_) => d.tab = Tab::Zoom,
                    Sel::Overlay(_) => d.tab = Tab::Elements,
                    Sel::Chapter(_) => d.tab = Tab::Publish,
                    _ => {}
                }
            }
        }
        self.timeline.keys(ui, &mut self.desk);
    }

    /// Saves what is pending. Called before leaving the project and before the program ends.
    pub fn save(&mut self) -> anyhow::Result<()> {
        // What is still being typed is part of it.
        self.rename();
        self.transcript.keep(&mut self.desk);
        self.desk.doc.save()
    }
    /// The automatic edit is at work, or what it did is on the screen.
    pub fn summing_up(&self) -> bool {
        self.auto.holds()
    }
    /// The disk refused the last changes.
    pub fn unsaved(&self) -> bool {
        self.desk.doc.refused()
    }
    /// What would be lost by leaving now, ready to show.
    pub fn busy(&self) -> Option<String> {
        if self.exporter.progress().is_some() {
            return Some(t(K::BusyExport).into());
        }
        if self.auto.running() {
            return Some(t(K::BusyAuto).into());
        }
        if let Some(what) = self.work.busy() {
            return Some(tf(K::BusyWork, &[("what", &what)]));
        }
        self.assistant.busy().then(|| t(K::BusyAssistant).into())
    }
    pub fn pause(&mut self) {
        self.desk.play = None;
        self.preview.set_playing(false);
    }
    /// Gives up everything that is running: nothing changes the project after this, except the person.
    pub fn stop(&mut self) {
        self.exporter.stop();
        if self.auto.running() {
            self.auto = Default::default();
        }
        self.work = Default::default();
        self.assistant.cancel();
        self.picking = None;
    }
}
