//! The first screen: one big way to start and the projects that already exist.

use crate::icons::{fill, regular as ic};
use crate::library::{Entry, Found, Library};
use crate::prefs::Tab;
use crate::said::sentence;
use crate::theme::{display, semibold, Tokens};
use crate::update::{self, Update};
use crate::widgets::{button, elided, focus_ring, message, sized_button, text_field, Kind, Tone};
use egui::{
    pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Frame, Layout, Margin, Panel, Rect, RichText,
    Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};
use std::path::PathBuf;
use std::time::SystemTime;

crate::messages! {
    Record: "Gravar", "Record";
    RecordHelp: "Escolha uma tela, uma janela ou uma área. A edição sai pronta no final.", "Pick a display, a window or an area. The edit is ready when you finish.";
    Open: "Abrir vídeo ou projeto", "Open video or project";
    Settings: "Configurações", "Settings";
    Projects: "Projetos", "Projects";
    Search: "Buscar projeto", "Search projects";
    NothingFound: "Nenhum projeto com “{text}”.", "No project matches “{text}”.";
    EmptyTitle: "Seu primeiro vídeo começa aqui", "Your first video starts here";
    Step1: "Grave a tela", "Record your screen";
    Step1Help: "Com câmera e microfone, se quiser. Desenhe na tela ou abra o quadro branco durante a gravação.", "With camera and microphone if you like. Draw on the screen or open the whiteboard while you record.";
    Step2: "Receba o vídeo editado", "Get the edited video";
    Step2Help: "Pausas cortadas, zoom onde você clica e legendas, sem mexer em nada.", "Pauses cut, zoom where you click, and captions, without touching a thing.";
    Step3: "Ajuste e exporte em 4K", "Adjust and export in 4K";
    Step3Help: "Mude o que quiser na linha do tempo e salve o arquivo.", "Change anything on the timeline and save the file.";
    DropHint: "Já tem um vídeo? Arraste para esta janela.", "Already have a video? Drag it onto this window.";
    Drop: "Solte para editar", "Drop to edit";
    MissingHelp: "A pasta foi movida ou apagada", "The folder was moved or deleted";
    Damaged: "Não abre", "Does not open";
    Loading: "Abrindo…", "Opening…";
    More: "Mais ações para {name}", "More actions for {name}";
    ShowFolder: "Mostrar na pasta", "Show in folder";
    Forget: "Remover da lista", "Remove from list";
    Today: "hoje", "today";
    Yesterday: "ontem", "yesterday";
    DaysAgo: "há {n} dias", "{n} days ago";
    Interrupted: "Uma gravação foi interrompida", "A recording was interrupted";
    InterruptedHelp: "O que já estava gravado em “{name}” pode ser recuperado.", "What was already recorded in “{name}” can be recovered.";
    Recover: "Recuperar", "Recover";
    OpenProject: "Abrir {name}", "Open {name}";
}

pub enum Act {
    Record,
    Pick,
    Open(PathBuf),
    Settings(Tab),
    Forget(PathBuf),
    Reveal(PathBuf),
    Recover(PathBuf),
    /// In the new version.
    Restart,
}

pub struct Home<'a> {
    pub library: &'a Library,
    pub query: &'a mut String,
    /// The shortcut that starts, as keys.
    pub keys: Vec<String>,
    pub update: &'a mut Update,
    /// New versions take over by themselves.
    pub automatic: bool,
}

const SIDE: f32 = 296.0;
const COVER_W: f32 = 236.0;
const GAP: f32 = 20.0;

impl Home<'_> {
    pub fn ui(&mut self, ui: &mut Ui) -> Option<Act> {
        let mut act = None;
        Panel::left("side")
            .exact_size(SIDE)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(Tokens::BG1).inner_margin(Margin::same(24)))
            .show(ui, |ui| self.side(ui, &mut act));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(Tokens::BG0))
            .show(ui, |ui| self.projects(ui, &mut act));
        act
    }

    fn side(&mut self, ui: &mut Ui, act: &mut Option<Act>) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 9.0;
            crate::brand::show(ui, 26.0);
            ui.label(RichText::new("Takeo").font(display(20.0)).color(Tokens::TEXT));
        });
        ui.add_space(28.0);
        if record_key(ui, &self.keys).clicked() {
            *act = Some(Act::Record);
        }
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(t(K::RecordHelp)).size(12.5).color(Tokens::TEXT3)).wrap());
        ui.add_space(18.0);
        let wide = vec2(ui.available_width(), 38.0);
        if sized_button(ui, Kind::Secondary, ic::FOLDER_OPEN, t(K::Open), wide).clicked() {
            *act = Some(Act::Pick);
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            // Without a box, it is the icon that lines up with the rest.
            let all = ui.max_rect();
            let at = Rect::from_min_max(pos2(all.left() - 14.0, all.bottom() - 34.0), all.max);
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(at));
            if button(&mut ui, Kind::Ghost, ic::GEAR, t(K::Settings)).clicked() {
                *act = Some(Act::Settings(Tab::General));
            }
            if version(&mut ui, self.update).clicked() {
                *act = Some(Act::Settings(Tab::About));
            }
        });
    }

    fn projects(&mut self, ui: &mut Ui, act: &mut Option<Act>) {
        let entries = &self.library.entries;
        let margin = Margin::symmetric(32, 24);
        if entries.is_empty() && self.library.interrupted.is_empty() {
            Frame::new().inner_margin(margin).show(ui, |ui| {
                if let Some(a) = update::banner(ui, self.update, self.automatic) {
                    *act = Some(a);
                }
                empty(ui);
            });
            return;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            Frame::new().inner_margin(margin).show(ui, |ui| {
                if let Some(a) = update::banner(ui, self.update, self.automatic) {
                    *act = Some(a);
                }
                for p in &self.library.interrupted {
                    interrupted(ui, p, act);
                    ui.add_space(20.0);
                }
                if entries.is_empty() {
                    return;
                }
                ui.horizontal(|ui| {
                    ui.set_height(36.0);
                    ui.label(
                        RichText::new(t(K::Projects))
                            .font(display(20.0))
                            .color(Tokens::TEXT),
                    );
                    if entries.len() > 6 || !self.query.is_empty() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            text_field(ui, self.query, t(K::Search), t(K::Search), 220.0, false);
                        });
                    }
                });
                ui.add_space(12.0);
                let q = self.query.trim().to_lowercase();
                let found: Vec<&Entry> = entries
                    .iter()
                    .filter(|e| q.is_empty() || e.name().to_lowercase().contains(&q))
                    .collect();
                if found.is_empty() {
                    message(
                        ui,
                        Tone::Info,
                        &tf(K::NothingFound, &[("text", &self.query.trim())]),
                    );
                }
                grid(ui, &found, act);
            });
        });
    }
}

/// The one bold thing of the screen.
fn record_key(ui: &mut Ui, keys: &[String]) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 112.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, t(K::Record)));
    let down = resp.is_pointer_button_down_on();
    let hot = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
    let p = ui.painter();
    // A key with depth: it goes down when pressed.
    let lip = 5.0;
    let face = Rect::from_min_size(
        r.min + vec2(0.0, if down { lip - 1.0 } else { 0.0 }),
        r.size() - vec2(0.0, lip),
    );
    p.rect_filled(
        Rect::from_min_max(r.min + vec2(0.0, 20.0), r.max),
        18,
        Color32::from_rgb(0xA8, 0x2E, 0x1C),
    );
    let fill_color = if down {
        Tokens::ACCENT_DOWN
    } else {
        Tokens::ACCENT.lerp_to_gamma(Tokens::ACCENT_HOT, hot)
    };
    p.rect_filled(face, 18, fill_color);
    let ink = Tokens::ON_ACCENT;
    p.text(
        face.min + vec2(20.0, 32.0),
        Align2::LEFT_CENTER,
        fill::RECORD,
        FontId::proportional(28.0),
        ink,
    );
    p.text(
        face.min + vec2(20.0, 76.0),
        Align2::LEFT_CENTER,
        t(K::Record),
        display(26.0),
        ink,
    );
    p.text(
        pos2(face.right() - 18.0, face.top() + 30.0),
        Align2::RIGHT_CENTER,
        keys.join(" + "),
        semibold(12.0),
        ink,
    );
    focus_ring(ui, &resp, r, 18);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn empty(ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    let w = full.width().min(520.0);
    let at = Rect::from_center_size(full.center(), vec2(w, 400.0f32.min(full.height())));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(at));
    ui.label(
        RichText::new(t(K::EmptyTitle))
            .font(display(24.0))
            .color(Tokens::TEXT),
    );
    ui.add_space(22.0);
    let steps = [
        (ic::MONITOR, K::Step1, K::Step1Help),
        (ic::MAGIC_WAND, K::Step2, K::Step2Help),
        (ic::EXPORT, K::Step3, K::Step3Help),
    ];
    let last = steps.len() - 1;
    for (i, (icon, title, help)) in steps.into_iter().enumerate() {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            let (r, _) = ui.allocate_exact_size(vec2(42.0, 84.0), Sense::hover());
            let c = r.min + Vec2::splat(21.0);
            // The line ties them: it is one path, in this order.
            if i < last {
                ui.painter()
                    .vline(c.x, c.y + 21.0..=r.bottom() + 8.0, Stroke::new(1.5, Tokens::BG3));
            }
            ui.painter().circle_filled(c, 21.0, Tokens::BG2);
            ui.painter().text(
                c,
                Align2::CENTER_CENTER,
                icon,
                FontId::proportional(20.0),
                Tokens::FOCUS,
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.add_space(2.0);
                ui.label(RichText::new(t(title)).font(semibold(15.0)).color(Tokens::TEXT));
                ui.add(egui::Label::new(RichText::new(t(help)).size(13.5).color(Tokens::TEXT2)).wrap());
            });
        });
    }
    ui.add_space(10.0);
    ui.label(RichText::new(t(K::DropHint)).size(12.5).color(Tokens::TEXT3));
}

fn interrupted(ui: &mut Ui, path: &std::path::Path, act: &mut Option<Act>) {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let help = tf(K::InterruptedHelp, &[("name", &name)]);
    if card(ui, t(K::Interrupted), &help, t(K::Recover), "") == Some(true) {
        *act = Some(Act::Recover(path.into()));
    }
}
/// Something to decide, above the projects. An empty button is not there. Returns whether the answer was `yes`.
pub fn card(ui: &mut Ui, title: &str, help: &str, yes: &str, no: &str) -> Option<bool> {
    let mut answer = None;
    Frame::new()
        .fill(Tokens::BG2)
        .corner_radius(12)
        .inner_margin(Margin::symmetric(18, 14))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 40.0),
                Layout::right_to_left(Align::Center),
                |ui| {
                    for (kind, text, is_yes) in [(Kind::Secondary, yes, true), (Kind::Ghost, no, false)] {
                        if !text.is_empty() && button(ui, kind, "", text).clicked() {
                            answer = Some(is_yes);
                        }
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let title = RichText::new(title).font(semibold(14.0)).color(Tokens::TEXT);
                        if help.is_empty() {
                            // Alone, it is in line with the buttons.
                            ui.add_space(11.0);
                            ui.label(title);
                            return;
                        }
                        ui.label(title);
                        ui.add(egui::Label::new(RichText::new(help).size(12.5).color(Tokens::TEXT2)).wrap());
                    });
                },
            );
        });
    answer
}

/// Discreet, always in the same place, and the way to what is new.
fn version(ui: &mut Ui, update: &Update) -> egui::Response {
    let name = update.name();
    let g = ui
        .painter()
        .layout_no_wrap(name.clone(), FontId::proportional(12.0), Color32::PLACEHOLDER);
    let r = Align2::RIGHT_CENTER.anchor_size(ui.max_rect().right_center(), g.size());
    let resp = ui.interact(
        r.expand2(vec2(6.0, 8.0)),
        ui.unique_id().with("version"),
        Sense::click(),
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    if update.waits() {
        let dot = r.left_center() - vec2(10.0, 0.0);
        ui.painter().circle_filled(dot, 3.5, Tokens::FOCUS);
    }
    let ink = if resp.hovered() {
        Tokens::TEXT
    } else {
        Tokens::TEXT3
    };
    ui.painter().galley(r.min, g, ink);
    focus_ring(ui, &resp, resp.rect, 6);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn grid(ui: &mut Ui, found: &[&Entry], act: &mut Option<Act>) {
    let w = ui.available_width();
    let n = (((w + GAP) / (COVER_W + GAP)).floor() as usize).max(1);
    let cell = (w - GAP * (n - 1) as f32) / n as f32;
    let size = vec2(cell, cell * 9.0 / 16.0 + 54.0);
    ui.spacing_mut().item_spacing = vec2(GAP, 18.0);
    for line in found.chunks(n) {
        ui.horizontal(|ui| {
            for e in line {
                project(ui, e, size, act);
            }
        });
    }
}

fn project(ui: &mut Ui, e: &Entry, size: Vec2, act: &mut Option<Act>) {
    let name = e.name();
    let opens = matches!(e.found, Found::Ready { .. });
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, opens, tf(K::OpenProject, &[("name", &name)])));
    let pic = Rect::from_min_size(r.min, vec2(size.x, size.x * 9.0 / 16.0));
    let p = ui.painter();
    p.rect_filled(pic, 10, Tokens::BG2);
    if let Some(tex) = &e.cover {
        // Fills the frame, whatever the shape of the video.
        let s = tex.resolution_vec2();
        let k = (pic.width() / s.x.max(1.0)).max(pic.height() / s.y.max(1.0));
        let part = vec2(pic.width() / (s.x * k), pic.height() / (s.y * k));
        let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
        p.add(egui::epaint::RectShape::filled(pic, 10, Color32::WHITE).with_texture(tex.id(), uv));
    } else {
        let icon = match e.found {
            Found::Missing | Found::Damaged(_) => ic::WARNING_CIRCLE,
            _ => ic::FILM_STRIP,
        };
        p.text(
            pic.center(),
            Align2::CENTER_CENTER,
            icon,
            FontId::proportional(28.0),
            Tokens::BG4,
        );
    }
    if resp.hovered() && opens {
        p.rect_stroke(pic, 10, Stroke::new(2.0, Tokens::FOCUS), StrokeKind::Inside);
    }
    focus_ring(ui, &resp, pic, 10);
    let line = |y: f32, h: f32| {
        Rect::from_min_size(pos2(r.left() + 2.0, pic.bottom() + y), vec2(r.width() - 36.0, h))
    };
    let faded = if opens { Tokens::TEXT } else { Tokens::TEXT3 };
    elided(
        ui.painter(),
        line(9.0, 18.0),
        Align2::LEFT_CENTER,
        &name,
        semibold(13.5),
        faded,
    );
    let (detail, color) = detail(&e.found);
    elided(
        ui.painter(),
        line(28.0, 16.0),
        Align2::LEFT_CENTER,
        &detail,
        FontId::proportional(12.0),
        color,
    );
    if resp.clicked() && opens {
        *act = Some(Act::Open(e.path.clone()));
    }
    let resp = match &e.found {
        Found::Damaged(why) => resp.on_hover_text(sentence(why)),
        Found::Missing => resp.on_hover_text(e.path.to_string_lossy()),
        _ => resp.on_hover_cursor(CursorIcon::PointingHand),
    };
    let mut items = |ui: &mut Ui| {
        ui.set_min_width(170.0);
        if e.found != Found::Missing && ui.button(t(K::ShowFolder)).clicked() {
            *act = Some(Act::Reveal(e.path.clone()));
        }
        if ui.button(t(K::Forget)).clicked() {
            *act = Some(Act::Forget(e.path.clone()));
        }
    };
    resp.context_menu(&mut items);
    // The same menu without the right button, for who does not know it is there and for the keyboard.
    let at = Rect::from_min_size(pos2(r.right() - 30.0, pic.bottom() + 11.0), Vec2::splat(30.0));
    let more = ui.interact(at, ui.unique_id().with(&e.path), Sense::click());
    more.widget_info(|| WidgetInfo::labeled(Role::Button, true, tf(K::More, &[("name", &name)])));
    if more.hovered() {
        ui.painter().rect_filled(at, 8, Tokens::BG3);
    }
    ui.painter().text(
        at.center(),
        Align2::CENTER_CENTER,
        ic::DOTS_THREE,
        FontId::proportional(20.0),
        if more.hovered() {
            Tokens::TEXT
        } else {
            Tokens::TEXT3
        },
    );
    focus_ring(ui, &more, at.shrink(1.0), 7);
    egui::Popup::menu(&more).show(items);
}

fn detail(f: &Found) -> (String, Color32) {
    match f {
        Found::Loading => (t(K::Loading).into(), Tokens::TEXT3),
        Found::Missing => (t(K::MissingHelp).into(), Tokens::WARN),
        Found::Damaged(_) => (t(K::Damaged).into(), Tokens::WARN),
        Found::Ready {
            duration, changed, ..
        } => {
            let d = crate::recorder::clock(*duration);
            let when = changed.map(when).unwrap_or_default();
            (format!("{d}   {when}").trim_end().into(), Tokens::TEXT3)
        }
    }
}
fn when(at: SystemTime) -> String {
    let at: chrono::DateTime<chrono::Local> = at.into();
    let days = (chrono::Local::now().date_naive() - at.date_naive()).num_days();
    match days {
        i64::MIN..=0 => t(K::Today).into(),
        1 => t(K::Yesterday).into(),
        2..=6 => tf(K::DaysAgo, &[("n", &days)]),
        _ => match crate::i18n::lang() {
            crate::i18n::Lang::PtBr => at.format("%d/%m/%Y").to_string(),
            crate::i18n::Lang::En => at.format("%Y-%m-%d").to_string(),
        },
    }
}

/// Over everything while files are held above the window.
pub fn drop_target(ctx: &egui::Context) {
    let r = ctx.content_rect();
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("drop"),
    ));
    p.rect_filled(r, 0, Tokens::BG0.gamma_multiply(0.86));
    p.rect_stroke(
        r.shrink(18.0),
        20,
        Stroke::new(3.0, Tokens::FOCUS),
        StrokeKind::Inside,
    );
    p.text(
        r.center() - vec2(0.0, 30.0),
        Align2::CENTER_CENTER,
        ic::FILM_STRIP,
        FontId::proportional(46.0),
        Tokens::FOCUS,
    );
    p.text(
        r.center() + vec2(0.0, 24.0),
        Align2::CENTER_CENTER,
        t(K::Drop),
        display(24.0),
        Tokens::TEXT,
    );
}
