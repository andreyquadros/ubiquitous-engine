//! Asking for changes in plain words. The answer comes with edits that are applied at once, listed below it and
//! undone together.

use super::desk::{Ask, Desk};
use super::doc::describe;
use super::engine::Engine;
use super::kit;
use super::text::*;
use crate::icons::regular as ic;
use crate::said::{said, sentence};
use crate::theme::{semibold, Tokens};
use crate::widgets::icon_button;
use egui::{vec2, Align, Key, Layout, Modifiers, RichText, Role, Ui, WidgetInfo};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use takeo_ai::{AiConfig, AssistantReply, ChatMessage};
use takeo_core::model::Project;

struct Line {
    msg: ChatMessage,
    /// What it did, in words.
    did: Vec<String>,
    /// Version of the document right after: while it is still the current one, a click undoes everything.
    rev: Option<u64>,
    failed: bool,
    /// The person gave up on it: it must not be asked again together with the next message.
    cancelled: bool,
}
struct Asking {
    /// The version it was asked about: the edits it proposes are in the time of that one.
    about: Arc<Project>,
    rx: Receiver<Result<AssistantReply, String>>,
    cancel: Arc<AtomicBool>,
}
#[derive(Default)]
pub struct Assistant {
    lines: Vec<Line>,
    text: String,
    asking: Option<Asking>,
    to_end: bool,
}
impl Drop for Assistant {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Assistant {
    pub fn busy(&self) -> bool {
        self.asking.is_some()
    }
    pub fn cancel(&mut self) {
        if let Some(a) = self.asking.take() {
            a.cancel.store(true, Relaxed);
            // While it thinks, the last line is the question.
            if let Some(l) = self.lines.last_mut() {
                l.cancelled = true;
            }
        }
    }

    pub fn send(
        &mut self,
        ctx: &egui::Context,
        d: &Desk,
        engine: &Arc<dyn Engine>,
        cfg: AiConfig,
        text: String,
    ) {
        self.cancel();
        self.lines.push(Line {
            msg: ChatMessage {
                from_user: true,
                text,
            },
            did: vec![],
            rev: None,
            failed: false,
            cancelled: false,
        });
        self.to_end = true;
        let history: Vec<ChatMessage> = self
            .lines
            .iter()
            .filter(|l| !l.failed && !l.cancelled)
            .map(|l| l.msg.clone())
            .collect();
        let (tx, rx) = channel();
        let about = d.doc.p().clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let (engine, p, at, stop, ctx) = (
            engine.clone(),
            about.clone(),
            d.playhead,
            cancel.clone(),
            ctx.clone(),
        );
        let about = p.clone();
        std::thread::spawn(move || {
            let r = engine.chat(cfg, &p, &history, at, &stop).map_err(|e| said(&e));
            // Nobody listens when it was cancelled.
            let _ = tx.send(r);
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
        self.asking = Some(Asking { about, rx, cancel });
    }

    pub fn poll(&mut self, d: &mut Desk) {
        let Some(a) = &self.asking else { return };
        let r = match a.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(t(K::AskStopped).into()),
        };
        let changed = !Arc::ptr_eq(&a.about, d.doc.p()) && a.about != *d.doc.p();
        self.asking = None;
        self.to_end = true;
        let mut line = Line {
            msg: ChatMessage {
                from_user: false,
                text: String::new(),
            },
            did: vec![],
            rev: None,
            failed: false,
            cancelled: false,
        };
        match r {
            Ok(reply) if changed && !reply.ops.is_empty() => {
                line.msg.text = t(K::VideoChanged).into();
                line.failed = true;
            }
            Ok(reply) => {
                // The only part of the answer that is ours: the note that it was cut off.
                let (own, note) = match reply.text.rfind("\n\n(") {
                    Some(i) => reply.text.split_at(i),
                    None => (reply.text.as_str(), ""),
                };
                line.msg.text = format!("{own}{}", said(note));
                if !reply.ops.is_empty() {
                    if d.doc.edit(&reply.ops, None) {
                        line.did = reply.ops.iter().map(describe).collect();
                        line.rev = Some(d.doc.rev());
                        d.tidy();
                    } else {
                        let why = d.doc.error.take().unwrap_or_default();
                        line.msg.text = tf(K::ReplyNotApplied, &[("why", &why)]);
                        line.failed = true;
                    }
                }
            }
            Err(e) => {
                line.msg.text = sentence(e);
                line.failed = true;
            }
        }
        self.lines.push(line);
    }

    pub fn ui(&mut self, ui: &mut Ui, d: &mut Desk, engine: &Arc<dyn Engine>, cfg: Option<AiConfig>) {
        let Some(cfg) = cfg else {
            invitation(ui, d);
            return;
        };
        let height = 92.0;
        let area = ui.available_rect_before_wrap();
        let list = area.with_max_y(area.bottom() - height);
        let mut l = ui.new_child(egui::UiBuilder::new().max_rect(list));
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .id_salt("chat")
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(&mut l, |ui| {
                ui.set_width(ui.available_width() - 6.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                if self.lines.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(t(K::AssistantHello))
                            .font(semibold(14.0))
                            .color(Tokens::TEXT),
                    );
                    kit::note(ui, t(K::AssistantHint));
                    ui.add_space(2.0);
                    for k in [K::Idea1, K::Idea2, K::Idea3, K::Idea4] {
                        let r = ui.add_sized(
                            [ui.available_width(), 34.0],
                            egui::Button::new(RichText::new(t(k)).color(Tokens::TEXT2))
                                .fill(Tokens::BG2)
                                .wrap(),
                        );
                        if r.clicked() {
                            chosen = Some(t(k).to_owned());
                        }
                    }
                }
                for l in &self.lines {
                    line(ui, d, l);
                }
                if self.asking.is_some() {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0).color(Tokens::TEXT3));
                        ui.label(RichText::new(t(K::Thinking)).color(Tokens::TEXT2));
                        if kit::quiet(ui, t(K::Cancel)).clicked() {
                            self.cancel();
                        }
                    });
                }
                if std::mem::take(&mut self.to_end) {
                    ui.scroll_to_cursor(Some(Align::BOTTOM));
                }
            });

        let mut b =
            ui.new_child(egui::UiBuilder::new().max_rect(area.with_min_y(area.bottom() - height + 8.0)));
        egui::Frame::new()
            .fill(Tokens::BG2)
            .corner_radius(10)
            .stroke(egui::Stroke::new(1.0, Tokens::LINE))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(&mut b, |ui| {
                let id = egui::Id::unique("assistant-input");
                // Enter sends and Shift + Enter breaks the line; taken before the field sees it.
                let enter = ui.memory(|m| m.has_focus(id))
                    && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                let r = ui.add(
                    egui::TextEdit::multiline(&mut self.text)
                        .id(id)
                        .frame(egui::Frame::NONE)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                        .hint_text(RichText::new(t(K::AssistantField)).color(Tokens::TEXT3)),
                );
                r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t(K::AssistantField)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ready = !self.text.trim().is_empty() && self.asking.is_none();
                    let send = ui
                        .add_enabled_ui(ready, |ui| icon_button(ui, ic::PAPER_PLANE_TILT, t(K::Send)))
                        .inner
                        .clicked();
                    if ready && (send || enter) {
                        chosen = Some(self.text.trim().to_owned());
                    }
                });
            });
        if let Some(text) = chosen {
            self.text.clear();
            self.send(ui.ctx(), d, engine, cfg, text);
        }
    }
}

fn line(ui: &mut Ui, d: &mut Desk, l: &Line) {
    let mine = l.msg.from_user;
    let layout = if mine {
        Layout::right_to_left(Align::Min)
    } else {
        Layout::left_to_right(Align::Min)
    };
    let w = ui.available_width();
    ui.with_layout(layout, |ui| {
        let fill = if mine { Tokens::BG3 } else { Tokens::BG2 };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(11, 8))
            .show(ui, |ui| {
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.set_max_width(w * if mine { 0.8 } else { 1.0 } - 24.0);
                    if l.failed {
                        ui.label(
                            RichText::new(format!("{}  {}", ic::WARNING_CIRCLE, t(K::AskFailed)))
                                .color(Tokens::WARN),
                        );
                    }
                    if !l.msg.text.is_empty() {
                        ui.add(egui::Label::new(RichText::new(&l.msg.text).color(Tokens::TEXT)).wrap());
                    }
                    if l.cancelled {
                        kit::note(ui, t(K::AskCancelled));
                    }
                    if !l.did.is_empty() {
                        ui.add_space(4.0);
                        for x in l.did.iter().take(6) {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("{}  {x}", ic::CHECK))
                                        .size(12.0)
                                        .color(Tokens::OK),
                                )
                                .wrap(),
                            );
                        }
                        if l.did.len() > 6 {
                            let n = l.did.len() - 6;
                            kit::note(ui, &tf(K::AndMore, &[("n", &n)]));
                        }
                        if l.rev == Some(d.doc.rev()) {
                            ui.add_space(2.0);
                            if ui
                                .button(format!("{}  {}", ic::ARROW_U_UP_LEFT, t(K::UndoAll)))
                                .clicked()
                            {
                                d.undo();
                            }
                        }
                    }
                });
            });
    });
}

fn invitation(ui: &mut Ui, d: &mut Desk) {
    kit::empty(
        ui,
        ic::CHAT_CIRCLE_DOTS,
        t(K::AssistantOff),
        t(K::AssistantOffHint),
    );
    ui.vertical_centered(|ui| {
        if kit::strong(ui, t(K::OpenSettings)).clicked() {
            d.ask = Some(Ask::OpenAiSettings);
        }
        ui.add_space(12.0);
        ui.set_max_width(ui.available_width().min(260.0));
        ui.allocate_space(vec2(0.0, 0.0));
        kit::note(ui, t(K::AssistantOffRest));
    });
}
