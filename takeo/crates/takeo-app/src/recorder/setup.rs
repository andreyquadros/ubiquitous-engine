//! The card before recording: what will be recorded, who will be seen and what will be heard, all of it alive, so that
//! nobody finds out at the end of a lesson that it was the wrong microphone.

use super::bar::{grip, moves, protect, window, SURFACE};
use super::camera::{portrait, Look};
use super::signs::{self, Part};
use super::trial::{Chime, Trial};
use super::{card_id, chosen, panel, place, shown_display, source, Mode, Page, Phase, Shared, State};
use crate::icons::{fill, regular as ic};
use crate::recorder::hotkeys::Action;
use crate::theme::{display, semibold, Tokens};
use crate::widgets::{
    button, elided, focus_ring, icon_button, keycaps, keys_width, message, meter, segmented, select,
    sized_button, switch, Kind, Tone,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Frame, Layout, Margin, Rect, Response, RichText,
    Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand, WidgetInfo,
    WindowLevel,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::{DeviceInfo, Permission};
use takeo_core::geom;

crate::messages! {
    New: "Nova gravação", "New recording";
    More: "Gravar mais em {name}", "Record more in {name}";
    Close: "Fechar o gravador", "Close the recorder";
    Back: "Voltar", "Back";
    Display: "Tela", "Display";
    Window: "Janela", "Window";
    Area: "Área", "Area";
    ChangeDisplay: "Trocar de tela", "Change display";
    ChangeWindow: "Trocar de janela", "Change window";
    ChangeArea: "Marcar de novo", "Mark again";
    NoWindow: "Escolha a janela que você quer gravar.", "Choose the window you want to record.";
    PickWindow: "Escolher janela", "Choose window";
    NoArea: "Marque na tela a parte que você quer gravar.", "Mark the part of the screen you want to record.";
    PickArea: "Marcar área", "Mark area";
    Looking: "Procurando…", "Looking…";
    NeedScreen: "Falta liberar a gravação da tela", "Screen recording is not allowed yet";
    NeedScreen1: "1. Clique em Liberar e ligue o Takeo na lista que abrir.", "1. Click Allow and turn Takeo on in the list that opens.";
    NeedScreen2: "2. O macOS pede para fechar e abrir o Takeo de novo. Aceite: nada se perde.", "2. macOS asks to quit and reopen Takeo. Accept: nothing is lost.";
    NeedScreen3: "Já ligou e o aviso continua? Feche o Takeo e abra de novo.", "Already on and this is still here? Quit Takeo and open it again.";
    Allow: "Liberar", "Allow";
    AllowCamera: "Liberar a câmera", "Allow the camera";
    AllowMic: "Liberar o microfone", "Allow the microphone";
    Camera: "Câmera", "Camera";
    CameraOn: "Gravar com a câmera", "Record with the camera";
    CameraWhy: "Falta permissão para usar a câmera.", "Takeo is not allowed to use the camera.";
    NoCamera: "Nenhuma câmera conectada. Ligue uma e ela aparece aqui.", "No camera connected. Plug one in and it appears here.";
    CameraFailed: "A câmera não abriu. Veja se outro programa está com ela.", "The camera did not open. Check if another program is using it.";
    CameraDark: "A imagem está escura: a câmera pode estar tampada.", "The picture is dark: the camera may be covered.";
    Again: "Tentar de novo", "Try again";
    Mic: "Microfone", "Microphone";
    MicOn: "Gravar o microfone", "Record the microphone";
    MicWhy: "Falta permissão para usar o microfone.", "Takeo is not allowed to use the microphone.";
    NoMic: "Nenhum microfone conectado. Ligue um e ele aparece aqui.", "No microphone connected. Plug one in and it appears here.";
    MicLevel: "Nível do microfone", "Microphone level";
    MicHint: "Fale e veja a barra se mexer.", "Speak and watch the bar move.";
    MicOff: "O vídeo vai ficar sem a sua voz.", "The video will not have your voice.";
    MicMuted: "O microfone está mudo. Tire do mudo ou troque.", "The mic is muted. Unmute it or choose another.";
    Test: "Testar", "Test";
    StopTest: "Parar o teste", "Stop the test";
    Speak: "Fale alguma coisa… {n}", "Say something… {n}";
    Listen: "Ouvindo de volta…", "Playing it back…";
    MicDone: "Você se ouviu? Então está tudo certo.", "Did you hear yourself? Then all is well.";
    MicSilence: "Não ouvi nada. O microfone pode estar mudo, ou é outro da lista.", "I heard nothing. The microphone may be muted, or it is another one on the list.";
    NoSpeaker: "Não consegui tocar o som. Veja a saída de som do computador.", "I could not play the sound. Check the sound output of the computer.";
    System: "Som do computador", "Computer sound";
    SystemOn: "Gravar o som do computador", "Record the computer sound";
    SystemLevel: "Nível do som do computador", "Computer sound level";
    SystemHint: "Vídeos e músicas que você tocar entram na gravação.", "Videos and music you play go into the recording.";
    SystemOff: "O vídeo vai ficar sem o som do computador.", "The video will not have the computer sound.";
    SystemPlays: "O computador está tocando som agora, e ele vai ficar de fora.", "The computer is playing sound now, and it will be left out.";
    TurnOn: "Ligar", "Turn on";
    SystemWhy: "Usa a mesma permissão da gravação da tela.", "It uses the same permission as screen recording.";
    SystemFailed: "Não consegui ouvir o som do computador.", "I could not hear the computer sound.";
    Chime: "Tocar um som", "Play a sound";
    ChimePlaying: "Tocando… a barra tem que se mexer.", "Playing… the bar has to move.";
    ChimeHeard: "Ouvi. O som do computador vai para o vídeo.", "I heard it. This sound goes into the video.";
    ChimeSilence: "Não ouvi. Confira o volume e a saída de som.", "I heard nothing. Check the volume and output.";
    Countdown: "Contagem", "Countdown";
    None: "Sem", "None";
    Seconds: "{n} s", "{n} s";
    Options: "Opções e atalhos", "Options";
    Record: "Gravar", "Record";
    RecordMore: "Gravar mais", "Record more";
}

pub const SIZE: Vec2 = vec2(860.0, 540.0);
const HEAD: f32 = 54.0;
pub const FOOT: f32 = 74.0;
const PAD: f32 = 20.0;
/// The column of the devices.
const RIGHT: f32 = 352.0;

/// Centred between what the systems put at the top and at the bottom of a display, and always whole.
pub fn home(b: geom::Rect, k: f32) -> geom::Rect {
    let (above, below) = if cfg!(target_os = "macos") {
        (38.0 * k, 80.0 * k)
    } else {
        (0.0, 48.0 * k)
    };
    let room = geom::Rect::new(b.x, b.y + above, b.w, b.h - above - below);
    let fits = |want: f32, room: f32| (want * k).min(room - 24.0 * k);
    geom::Rect::from_center(room.center(), fits(SIZE.x, room.w), fits(SIZE.y, room.h))
}
/// The system gave no display, for lack of permission or by a failure: the card still has to appear, to say so.
pub fn place_without_displays(ctx: &egui::Context, s: &mut State) {
    if s.card != place::Floating::NOWHERE {
        return;
    }
    let (size, scale) = ctx.input(|i| (i.viewport().monitor_size, i.viewport().native_pixels_per_point));
    let size = size
        .filter(|v| v.x > 0.0 && v.y > 0.0)
        .unwrap_or(vec2(1280.0, 720.0));
    let k = place::units_of(scale.unwrap_or(1.0));
    let all = geom::Rect::new(0.0, 0.0, size.x * k, size.y * k);
    s.card = place::Floating::new(home(all, k), k);
}

/// The settings of the system would open under a window that is always on top. After sending somebody there, the card
/// lets the others come over it until they return.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Aside {
    #[default]
    No,
    Asked,
    Away,
}
impl Shared {
    /// Asks the system for a permission.
    pub fn allow(&self, p: Permission) {
        self.state().aside = Aside::Asked;
        self.wake();
        self.platform.request_permission(p);
    }
}
/// Back on top when the person comes back to it.
fn returned(ctx: &egui::Context, sh: &Shared) {
    let focused = ctx.input(|i| i.viewport().focused);
    let mut s = sh.state();
    s.aside = match (s.aside, focused) {
        (Aside::Asked, Some(false)) => Aside::Away,
        (Aside::Away, Some(true)) => {
            ctx.request_repaint_of(egui::ViewportId::ROOT);
            Aside::No
        }
        (a, _) => a,
    };
}

pub fn show(ctx: &egui::Context, sh: &Arc<Shared>) -> egui::ViewportId {
    let builder = {
        let s = sh.state();
        window("card", s.card.born.size())
            .with_position(s.card.born.min)
            // The main window is hidden: without this there would be no way back to a card that was covered.
            .with_taskbar(true)
            .with_visible(s.phase == Phase::Setup)
            .with_window_level(if s.aside == Aside::No {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            })
    };
    let sh = sh.clone();
    ctx.show_viewport_deferred(card_id(), builder, move |ui, class| {
        let ctx = ui.ctx().clone();
        if !protect(&ctx) {
            // It may have been called from another program, and has keys of its own.
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            sh.close();
        }
        if class != egui::ViewportClass::EmbeddedWindow {
            sh.state().card.follow(&ctx);
            returned(&ctx, &sh);
        }
        moves(&contents(ui, &sh));
    });
    card_id()
}

/// Returns the empty parts, which move the card.
pub fn contents(ui: &mut Ui, sh: &Arc<Shared>) -> Response {
    let full = ui.max_rect();
    // Registered first, so that everything else is on top of it.
    let bg = ui.interact(full, ui.unique_id().with("move"), SURFACE);
    let page = sh.state().page;
    sh.look_over((ui.input(|i| i.time) * 1e6) as i64);
    // A list that is open takes this Escape for itself.
    if !egui::Popup::is_any_open(ui.ctx()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        match page {
            Some(_) => sh.open(None),
            None => sh.close(),
        }
    }
    let line = Stroke::new(1.0, Tokens::BG4);
    ui.painter()
        .rect(full.shrink(0.5), 20, Tokens::BG1, line, StrokeKind::Inside);
    let inner = full.shrink2(vec2(PAD, 0.0));
    let foot = inner.with_min_y(inner.bottom() - FOOT);
    let mut body = Rect::from_min_max(
        pos2(inner.left(), inner.top() + HEAD),
        pos2(inner.right(), foot.top() - 14.0),
    );
    let piece = |ui: &mut Ui, r: Rect, name: &str| ui.new_child(UiBuilder::new().max_rect(r).id_salt(name));
    head(&mut piece(ui, inner.with_max_y(body.top()), "head"), sh, page);
    ui.painter().hline(
        full.shrink(1.0).x_range(),
        foot.top(),
        Stroke::new(1.0, Tokens::LINE),
    );
    body.max.y -= banner(ui, sh, body);
    let mut inside = piece(ui, body, "body");
    if let Some(p) = page {
        panel::contents(&mut inside, sh, p);
    } else {
        let left = body.with_max_x(body.right() - RIGHT - PAD);
        scene(&mut piece(&mut inside, left, "scene"), sh);
        let right = body.with_min_x(body.right() - RIGHT);
        devices(&mut piece(&mut inside, right, "devices"), sh);
    }
    // The levels, and what they tell.
    ui.ctx().request_repaint_after(Duration::from_millis(50));
    // Last: Tab goes through the card in the order in which it is drawn.
    footer(&mut piece(ui, foot, "foot"), sh);
    bg
}

fn head(ui: &mut Ui, sh: &Shared, page: Option<Page>) {
    let r = ui.max_rect();
    grip(ui, pos2(r.left() + 2.0, r.center().y));
    let title = match (page, &sh.state().adding_to) {
        (Some(p), _) => panel::title(p).to_owned(),
        (None, Some(name)) => tf(K::More, &[("name", name)]),
        (None, None) => t(K::New).into(),
    };
    ui.horizontal_centered(|ui| {
        ui.add_space(18.0);
        if page.is_some() {
            if button(ui, Kind::Secondary, ic::ARROW_LEFT, t(K::Back)).clicked() {
                sh.open(None);
            }
            ui.add_space(8.0);
        }
        let room = Rect::from_min_max(
            pos2(ui.cursor().left(), r.top()),
            pos2(r.right() - 44.0, r.bottom()),
        );
        let resp = ui.interact(room, ui.unique_id().with("title"), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
        let (p, font) = (ui.painter(), display(17.0));
        elided(p, room, Align2::LEFT_CENTER, &title, font, Tokens::TEXT);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, ic::X, t(K::Close)).clicked() {
                sh.close();
            }
        });
    });
}

/// What went wrong or is missing, above the button that has to be pressed again. Returns the height it takes.
fn banner(ui: &mut Ui, sh: &Shared, body: Rect) -> f32 {
    let Some((tone, text)) = sh.state().current_notice().map(|(a, b)| (a, b.to_owned())) else {
        return 0.0;
    };
    let g = ui.painter().layout(
        text.clone(),
        FontId::proportional(13.0),
        Tokens::TEXT,
        body.width() - 54.0,
    );
    let h = g.size().y + 20.0;
    let r = body.with_min_y(body.bottom() - h);
    let p = ui.painter();
    p.rect(
        r,
        10,
        Tokens::BG2,
        Stroke::new(1.0, tone.color().gamma_multiply(0.55)),
        StrokeKind::Inside,
    );
    p.text(
        pos2(r.left() + 20.0, r.center().y),
        Align2::CENTER_CENTER,
        tone.icon(),
        FontId::proportional(18.0),
        tone.color(),
    );
    p.galley(
        pos2(r.left() + 38.0, r.center().y - g.size().y / 2.0),
        g,
        Tokens::TEXT,
    );
    let resp = ui.interact(r, ui.unique_id().with("notice"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Alert, true, &text));
    ui.ctx().request_repaint_after(Duration::from_millis(500));
    h + 12.0
}

// ------------------------------------------------------------------------------- what is recorded

fn scene(ui: &mut Ui, sh: &Shared) {
    let r = ui.max_rect();
    const TABS: f32 = 42.0;
    const NAME: f32 = 34.0;
    let mode = sh.state().prefs.mode;
    let w = (r.width() - 16.0) / 3.0;
    for (i, (m, icon, k)) in [
        (Mode::Display, ic::MONITOR, K::Display),
        (Mode::Window, ic::APP_WINDOW, K::Window),
        (Mode::Area, ic::SELECTION, K::Area),
    ]
    .into_iter()
    .enumerate()
    {
        let at = pos2(r.left() + i as f32 * (w + 8.0), r.top());
        let at = Rect::from_min_size(at, vec2(w, TABS));
        if tab(ui, at, icon, t(k), mode == m).clicked() {
            sh.choose(m);
        }
    }
    let stage = Rect::from_min_max(
        pos2(r.left(), r.top() + TABS + 10.0),
        pos2(r.right(), r.bottom() - NAME - 8.0),
    );
    stage_of(ui, sh, stage);
    named(ui, sh, r.with_min_y(r.bottom() - NAME));
}
fn tab(ui: &mut Ui, r: Rect, icon: &str, text: &str, on: bool) -> Response {
    let resp = ui.interact(r, ui.unique_id().with(text), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, text));
    let (back, line, ink) = match (on, resp.hovered()) {
        (true, _) => (Tokens::BG3, Tokens::FOCUS, Tokens::TEXT),
        (_, true) => (Tokens::BG3, Tokens::BG4, Tokens::TEXT),
        _ => (Tokens::BG2, Tokens::LINE, Tokens::TEXT2),
    };
    let p = ui.painter();
    let width = if on { 1.5 } else { 1.0 };
    p.rect(r, 10, back, Stroke::new(width, line), StrokeKind::Inside);
    let g = p.layout_no_wrap(text.into(), semibold(13.5), ink);
    let x = r.center().x - (g.size().x + 26.0) / 2.0;
    p.text(
        pos2(x + 9.0, r.center().y),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(18.0),
        if on { Tokens::FOCUS } else { ink },
    );
    p.galley(pos2(x + 26.0, r.center().y - g.size().y / 2.0), g, ink);
    focus_ring(ui, &resp, r, 10);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// The picture of what will be recorded with the person in its corner, or what is missing for there to be one.
fn stage_of(ui: &mut Ui, sh: &Shared, r: Rect) {
    ui.painter().rect_filled(r, 12, Tokens::BG0);
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r.shrink(18.0)).id_salt("stage"));
    let (blocked, source, picture, loaded, mode) = {
        let mut s = sh.state();
        // The picture comes with the pixels that are going to be seen, and no more.
        s.picture_side = (r.width().max(r.height()) * ui.ctx().pixels_per_point()) as u32;
        (
            s.missing.contains(&Permission::Screen),
            source(&s).ok(),
            s.picture.clone(),
            s.loaded.clone(),
            s.prefs.mode,
        )
    };
    let picture = picture.filter(|p| source.as_ref() == Some(&p.0) && !blocked);
    let mut seen = r;
    if blocked {
        need_screen(&mut ui, sh, r);
    } else if let Some((_, tex)) = picture {
        let size = tex.resolution_vec2();
        let k = (r.width() / size.x.max(1.0)).min(r.height() / size.y.max(1.0));
        seen = Rect::from_center_size(r.center(), size * k);
        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter()
            .add(egui::epaint::RectShape::filled(seen, 10, Color32::WHITE).with_texture(tex.id(), all));
        let edge = Stroke::new(1.0, Tokens::LINE);
        ui.painter().rect_stroke(seen, 10, edge, StrokeKind::Inside);
    } else {
        match (mode, loaded, source) {
            (Mode::Window, _, None) => empty(&mut ui, ic::APP_WINDOW, K::NoWindow, K::PickWindow, || {
                sh.open(Some(Page::Windows))
            }),
            (Mode::Area, _, None) => empty(&mut ui, ic::SELECTION, K::NoArea, K::PickArea, || sh.mark_area()),
            (_, Some(Err(e)), _) => message(&mut ui, Tone::Bad, &e),
            _ => {
                let at = Rect::from_center_size(r.center(), vec2(120.0, 24.0));
                let mut ui = ui.new_child(UiBuilder::new().max_rect(at));
                ui.horizontal_centered(|ui| {
                    ui.add(egui::Spinner::new().size(18.0).color(Tokens::TEXT3));
                    ui.label(RichText::new(t(K::Looking)).color(Tokens::TEXT3));
                });
            }
        }
    }
    myself(&mut ui, sh, seen);
}
/// A mode that still needs a choice.
fn empty(ui: &mut Ui, icon: &str, why: K, act: K, go: impl FnOnce()) {
    let r = ui.max_rect();
    let c = r.center();
    ui.painter().text(
        c - vec2(0.0, 52.0),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(34.0),
        Tokens::BG4,
    );
    ui.painter().text(
        c - vec2(0.0, 12.0),
        Align2::CENTER_CENTER,
        t(why),
        FontId::proportional(13.5),
        Tokens::TEXT2,
    );
    let at = Rect::from_center_size(c + vec2(0.0, 30.0), vec2(r.width(), 38.0));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(at));
    ui.vertical_centered(|ui| {
        if sized_button(ui, Kind::Secondary, "", t(act), vec2(150.0, 38.0)).clicked() {
            go();
        }
    });
}
/// Without this permission nothing can be recorded, but the camera and the microphone can still be chosen and tested.
fn need_screen(ui: &mut Ui, sh: &Shared, r: Rect) {
    let tight = r.height() < 260.0;
    let (gap, large, size, tall) = if tight {
        (3.0, 15.0, 12.5, 32.0)
    } else {
        (12.0, 17.0, 14.0, 38.0)
    };
    ui.spacing_mut().item_spacing.y = gap;
    if tight {
        // The image of the person stays in the corner.
        ui.set_max_width(r.width() - 140.0);
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(ic::MONITOR).size(large + 5.0).color(Tokens::WARN));
        let title = RichText::new(t(K::NeedScreen)).font(semibold(large));
        ui.label(title.color(Tokens::TEXT));
    });
    for (k, ink) in [
        (K::NeedScreen1, Tokens::TEXT2),
        (K::NeedScreen2, Tokens::TEXT2),
        (K::NeedScreen3, Tokens::TEXT3),
    ] {
        ui.add(egui::Label::new(RichText::new(t(k)).size(size).color(ink)).wrap());
    }
    if sized_button(ui, Kind::Primary, "", t(K::Allow), vec2(130.0, tall)).clicked() {
        sh.allow(Permission::Screen);
    }
}
/// The round image over the picture, where the video will have it.
fn myself(ui: &mut Ui, sh: &Shared, on: Rect) {
    let (look, dark) = {
        let s = sh.state();
        if !s.prefs.camera_on || s.cameras.is_empty() || s.missing.contains(&Permission::Camera) {
            return;
        }
        (s.look, s.lost(Part::Camera).is_some())
    };
    // Larger than in the video: it is also the test of the camera.
    let radius = (on.width().min(on.height()) * 0.2).clamp(38.0, 60.0);
    let at = on.max - Vec2::splat(radius + 12.0);
    let resp = ui.interact(
        Rect::from_center_size(at, Vec2::splat(radius * 2.0)),
        ui.unique_id().with("me"),
        Sense::hover(),
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, super::camera::mine()));
    let failed = look == Look::Failed;
    if !failed && sh.view.latest().is_some() {
        portrait(ui.painter(), sh, at, radius, look == Look::Live);
        if dark {
            beside(ui, on, at, radius, t(K::CameraDark));
        }
        return;
    }
    let p = ui.painter();
    p.circle(at, radius, Tokens::BG2, Stroke::new(2.0, Tokens::BG4));
    if failed {
        let font = FontId::proportional(26.0);
        p.text(at, Align2::CENTER_CENTER, ic::WEBCAM_SLASH, font, Tokens::WARN);
    } else {
        let r = Rect::from_center_size(at, Vec2::splat(24.0));
        egui::Spinner::new().color(Tokens::TEXT2).paint_at(ui, r);
    }
}

/// What is wrong with the image, on its left.
fn beside(ui: &Ui, on: Rect, at: egui::Pos2, radius: f32, text: &str) {
    let p = ui.painter();
    p.circle_stroke(at, radius, Stroke::new(3.0, Tokens::WARN));
    let room = at.x - radius - 10.0 - on.left() - 12.0;
    let font = FontId::proportional(13.0);
    let g = p.layout(text.into(), font, Tokens::TEXT, (room - 50.0).min(230.0));
    let size = g.size() + vec2(50.0, 20.0);
    let right = at - vec2(radius + 10.0, 0.0);
    let r = Rect::from_min_size(right - vec2(size.x, size.y / 2.0), size);
    let line = Stroke::new(1.0, Tokens::WARN.gamma_multiply(0.55));
    p.rect(r, 10, Tokens::BG1, line, StrokeKind::Inside);
    let sign = pos2(r.left() + 20.0, r.center().y);
    let font = FontId::proportional(18.0);
    p.text(sign, Align2::CENTER_CENTER, Tone::Warn.icon(), font, Tokens::WARN);
    p.galley(r.min + vec2(38.0, 10.0), g, Tokens::TEXT);
    let resp = ui.interact(r, ui.unique_id().with("dark"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Alert, true, text));
}

/// What is chosen, in words, and the way to choose another.
fn named(ui: &mut Ui, sh: &Shared, r: Rect) {
    let (name, detail, change) = {
        let s = sh.state();
        let display = shown_display(&s);
        match s.prefs.mode {
            Mode::Display => (
                display.map(|d| d.name.clone()).unwrap_or_default(),
                display
                    .map(|d| format!("{} × {}", d.width, d.height))
                    .unwrap_or_default(),
                (s.displays.len() > 1).then_some((K::ChangeDisplay, Some(Page::Displays))),
            ),
            Mode::Window => (
                s.window.as_ref().map(|w| w.title.clone()).unwrap_or_default(),
                s.window.as_ref().map(|w| w.app.clone()).unwrap_or_default(),
                s.window.as_ref().map(|_| (K::ChangeWindow, Some(Page::Windows))),
            ),
            Mode::Area => {
                let part = s
                    .prefs
                    .region
                    .and_then(|(id, r)| Some((s.displays.iter().find(|d| d.id == id)?, r)));
                let size = |(d, r): (&takeo_capture::DisplayInfo, geom::Rect)| {
                    let px = |k: f32, n: u32| (k * n as f32).round();
                    (
                        d.name.clone(),
                        format!("{} × {}", px(r.w, d.width), px(r.h, d.height)),
                    )
                };
                let (name, detail) = part.map(size).unwrap_or_default();
                (name, detail, part.map(|_| (K::ChangeArea, None)))
            }
        }
    };
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r).id_salt("name"));
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if let Some((k, page)) = change {
            if button(ui, Kind::Secondary, "", t(k)).clicked() {
                match page {
                    Some(p) => sh.open(Some(p)),
                    None => sh.mark_area(),
                }
            }
            ui.add_space(4.0);
        }
        let room = r.with_max_x(ui.cursor().right()).shrink2(vec2(2.0, 0.0));
        if !name.is_empty() {
            let resp = ui.interact(room, ui.unique_id().with("chosen"), Sense::hover());
            resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{name}, {detail}")));
        }
        let p = ui.painter();
        let half = |k: f32| {
            let y = r.top() + r.height() * k;
            Rect::from_center_size(pos2(room.center().x, y), vec2(room.width(), 18.0))
        };
        let align = Align2::LEFT_CENTER;
        elided(p, half(0.27), align, &name, semibold(13.0), Tokens::TEXT);
        let font = FontId::proportional(12.0);
        elided(p, half(0.77), align, &detail, font, Tokens::TEXT3);
    });
}

// ---------------------------------------------------------------------------------------- devices

/// Space between the lines of a section, and whether the explanations fit.
#[derive(Clone, Copy)]
struct Air {
    pad: i8,
    gap: f32,
    hints: bool,
}

fn devices(ui: &mut Ui, sh: &Arc<Shared>) {
    // A camera that does not open needs lines to say why.
    let failed = sh.state().look == Look::Failed;
    let air = if ui.max_rect().height() >= 384.0 && !failed {
        Air {
            pad: 10,
            gap: 8.0,
            hints: true,
        }
    } else {
        Air {
            pad: 7,
            gap: 6.0,
            hints: false,
        }
    };
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = air.gap;
        section(ui, air, |ui| camera(ui, sh));
        section(ui, air, |ui| mic(ui, sh, air));
        section(ui, air, |ui| system(ui, sh, air));
    });
}
fn section(ui: &mut Ui, air: Air, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(Tokens::BG2)
        .stroke(Stroke::new(1.0, Tokens::LINE))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(14, air.pad))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}
/// The name of a section and its switch. True when it was turned.
fn title(ui: &mut Ui, icon: &str, text: &str, name: &str, on: &mut bool) -> bool {
    let before = *on;
    ui.horizontal(|ui| {
        ui.set_height(24.0);
        ui.spacing_mut().item_spacing.x = 9.0;
        let ink = if *on { Tokens::FOCUS } else { Tokens::TEXT3 };
        ui.label(RichText::new(icon).size(19.0).color(ink));
        ui.label(RichText::new(text).font(semibold(14.0)).color(Tokens::TEXT));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| switch(ui, on, name));
    });
    before != *on
}
/// The list of the devices of a kind. Returns the one that was picked.
fn pick(ui: &mut Ui, name: &str, all: &[DeviceInfo], now: &Option<String>) -> Option<String> {
    let now = chosen(now, all);
    let current = now.map_or("", |d| d.name.as_str());
    let mut picked = None;
    ui.scope(|ui| {
        let width = ui.available_width();
        select(ui, name, current, width, |ui| {
            for d in all {
                let on = now.is_some_and(|n| n.id == d.id);
                if ui.selectable_label(on, &d.name).clicked() {
                    picked = Some(d.id.clone());
                }
            }
        });
    });
    picked
}
/// There is no device of a kind, or nobody knows yet.
fn none(ui: &mut Ui, listed: bool, why: K) {
    if listed {
        message(ui, Tone::Info, t(why));
    } else {
        hint(ui, t(K::Looking));
    }
}
/// What is wrong with a device, and the button that solves it.
fn trouble(ui: &mut Ui, why: &str, solve: &str) -> bool {
    let mut clicked = false;
    let width = ui.available_width();
    ui.allocate_ui_with_layout(vec2(width, 34.0), Layout::right_to_left(Align::Center), |ui| {
        clicked = button(ui, Kind::Secondary, "", solve).clicked();
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            message(ui, Tone::Warn, why);
        });
    });
    clicked
}

fn camera(ui: &mut Ui, sh: &Shared) {
    let (all, listed, mut on, now, blocked, failed) = {
        let s = sh.state();
        (
            s.cameras.clone(),
            s.listed,
            s.prefs.camera_on,
            s.prefs.camera.clone(),
            s.missing.contains(&Permission::Camera),
            s.look == Look::Failed,
        )
    };
    let icon = if on { ic::WEBCAM } else { ic::WEBCAM_SLASH };
    if title(ui, icon, t(K::Camera), t(K::CameraOn), &mut on) {
        sh.state().prefs.turn_camera(on);
        sh.look_again();
        if on && blocked {
            sh.allow(Permission::Camera);
        }
    }
    if on && blocked {
        if trouble(ui, t(K::CameraWhy), t(K::AllowCamera)) {
            sh.allow(Permission::Camera);
        }
        return;
    }
    if all.is_empty() {
        return none(ui, listed, K::NoCamera);
    }
    let failed = failed && on;
    let mut picked = None;
    let line = vec2(ui.available_width(), 34.0);
    ui.allocate_ui_with_layout(line, Layout::right_to_left(Align::Center), |ui| {
        if failed && button(ui, Kind::Secondary, "", t(K::Again)).clicked() {
            sh.retry_camera();
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            picked = pick(ui, t(K::Camera), &all, &now);
        });
    });
    if failed {
        message(ui, Tone::Warn, t(K::CameraFailed));
    }
    if let Some(id) = picked {
        {
            let mut s = sh.state();
            s.prefs.camera = Some(id);
            s.prefs.turn_camera(true);
        }
        sh.look_again();
    }
}

fn mic(ui: &mut Ui, sh: &Arc<Shared>, air: Air) {
    let (all, listed, mut on, now, blocked, trial, muted) = {
        let s = sh.state();
        (
            s.mics.clone(),
            s.listed,
            s.prefs.mic_on,
            s.prefs.mic.clone(),
            s.missing.contains(&Permission::Microphone),
            s.trial,
            s.lost(Part::Mic).is_some(),
        )
    };
    let icon = if on { ic::MICROPHONE } else { ic::MICROPHONE_SLASH };
    if title(ui, icon, t(K::Mic), t(K::MicOn), &mut on) {
        sh.state().prefs.turn_mic(on);
        sh.sound_changed();
        if on && blocked {
            sh.allow(Permission::Microphone);
        }
    }
    if on && blocked {
        if trouble(ui, t(K::MicWhy), t(K::AllowMic)) {
            sh.allow(Permission::Microphone);
        }
        return;
    }
    if all.is_empty() {
        return none(ui, listed, K::NoMic);
    }
    if let Some(id) = pick(ui, t(K::Mic), &all, &now) {
        {
            let mut s = sh.state();
            s.prefs.mic = Some(id);
            s.prefs.turn_mic(true);
        }
        sh.sound_changed();
    }
    let level = sh.meter.lock().as_ref().map_or(0.0, |m| m.1.level());
    let testing = matches!(trial, Some(Trial::Speak { .. } | Trial::Listen { .. }));
    let act = t(if testing { K::StopTest } else { K::Test });
    if hears(ui, t(K::MicLevel), on.then_some(level), act, on) {
        sh.try_mic();
    }
    let now = Instant::now();
    let (tone, text) = match trial {
        Some(Trial::Speak { until }) => {
            let left = until.saturating_duration_since(now).as_secs_f32();
            let n = left.ceil().max(1.0);
            (None, tf(K::Speak, &[("n", &n)]))
        }
        Some(Trial::Listen { .. }) => (None, t(K::Listen).into()),
        // Without anybody asking for a test.
        _ if muted => (Some(Tone::Warn), t(K::MicMuted).into()),
        Some(Trial::Done) => (Some(Tone::Good), t(K::MicDone).into()),
        Some(Trial::Silence) => (Some(Tone::Warn), t(K::MicSilence).into()),
        Some(Trial::NoSpeaker) => (Some(Tone::Warn), t(K::NoSpeaker).into()),
        None if !air.hints => return,
        None => return hint(ui, t(if on { K::MicHint } else { K::MicOff })),
    };
    said(ui, tone, &text);
}

fn system(ui: &mut Ui, sh: &Arc<Shared>, air: Air) {
    let (mut on, chime, blocked, deaf, plays) = {
        let s = sh.state();
        (
            s.prefs.system_audio,
            s.chime,
            s.missing.contains(&Permission::Screen),
            s.deaf,
            s.lost(Part::System).is_some(),
        )
    };
    let icon = if on { ic::SPEAKER_HIGH } else { ic::SPEAKER_SLASH };
    if title(ui, icon, t(K::System), t(K::SystemOn), &mut on) {
        sh.state().prefs.system_audio = on;
        sh.sound_changed();
    }
    if on && blocked {
        return hint(ui, t(K::SystemWhy));
    }
    if on && deaf {
        if trouble(ui, t(K::SystemFailed), t(K::Again)) {
            sh.sound_changed();
        }
        return;
    }
    if plays {
        if trouble(ui, t(K::SystemPlays), t(K::TurnOn)) {
            sh.state().prefs.system_audio = true;
            sh.sound_changed();
        }
        return;
    }
    // It takes a moment to open. Until then a sound would seem not to arrive.
    let level = sh.system.lock().as_ref().filter(|_| on).map(|s| s.level());
    let ready = level.is_some() && chime != Some(Chime::Playing);
    if hears(ui, t(K::SystemLevel), level, t(K::Chime), ready) {
        sh.play_chime();
    }
    match chime {
        Some(Chime::Playing) => said(ui, None, t(K::ChimePlaying)),
        Some(Chime::Heard) => said(ui, Some(Tone::Good), t(K::ChimeHeard)),
        Some(Chime::Silence) => said(ui, Some(Tone::Warn), t(K::ChimeSilence)),
        Some(Chime::NoSpeaker) => said(ui, Some(Tone::Warn), t(K::NoSpeaker)),
        None if air.hints => hint(ui, t(if on { K::SystemHint } else { K::SystemOff })),
        None => {}
    }
}

/// A level and the button that proves it. `None` when it is off.
fn hears(ui: &mut Ui, name: &str, level: Option<f32>, act: &str, ready: bool) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.set_height(34.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_enabled_ui(ready, |ui| {
                // As wide as the longest of them, so that the two tests line up.
                clicked = sized_button(ui, Kind::Secondary, "", act, vec2(118.0, 34.0)).clicked();
            });
            ui.add_space(4.0);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
            resp.widget_info(|| {
                let mut i = WidgetInfo::labeled(Role::Meter, level.is_some(), name);
                i.value = level.map(f64::from);
                i
            });
            meter(ui.painter(), r, level.unwrap_or(0.0));
        });
    });
    clicked
}
fn hint(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(Tokens::TEXT3)).wrap());
}
/// How a test is going.
fn said(ui: &mut Ui, tone: Option<Tone>, text: &str) {
    match tone {
        Some(tone) => message(ui, tone, text),
        None => {
            ui.label(RichText::new(text).font(semibold(13.0)).color(Tokens::TEXT));
        }
    }
}

// ----------------------------------------------------------------------------------------- footer

fn footer(ui: &mut Ui, sh: &Shared) {
    let (mut countdown, keys, adding, page, blocked) = {
        let s = sh.state();
        (
            s.prefs.countdown,
            s.shortcuts.keys(Action::Record),
            s.adding_to.is_some(),
            s.page,
            s.missing.contains(&Permission::Screen),
        )
    };
    ui.horizontal_centered(|ui| {
        ui.label(RichText::new(t(K::Countdown)).size(13.0).color(Tokens::TEXT2));
        let (three, five) = (tf(K::Seconds, &[("n", &3)]), tf(K::Seconds, &[("n", &5)]));
        let options = [(0, t(K::None)), (3, three.as_str()), (5, five.as_str())];
        if segmented(ui, t(K::Countdown), &mut countdown, &options) {
            sh.state().prefs.countdown = countdown;
        }
        ui.add_space(6.0);
        if button(ui, Kind::Ghost, ic::SLIDERS_HORIZONTAL, t(K::Options)).clicked() {
            sh.open((page != Some(Page::Options)).then_some(Page::Options));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let act = t(if adding { K::RecordMore } else { K::Record });
            if record_button(ui, act, !blocked).clicked() {
                sh.record();
            }
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(90.0, 20.0), Sense::hover());
            signs::glance(ui, sh, r);
            ui.add_space(8.0);
            // A longer shortcut would cover the options, where it also is.
            if keys_width(ui, &keys) < ui.available_width() {
                keycaps(ui, &keys);
            }
        });
    });
}
/// The one thing that everything above is for. While it is not `ready` it stands back for the button that has to be
/// pressed first, and says why when it is pressed all the same.
fn record_button(ui: &mut Ui, text: &str, ready: bool) -> Response {
    let ink = if ready { Tokens::ON_ACCENT } else { Tokens::TEXT2 };
    let g = ui.painter().layout_no_wrap(text.into(), semibold(16.0), ink);
    let size = vec2((g.size().x + 74.0).max(168.0), 48.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let back = match (ready, resp.is_pointer_button_down_on(), resp.hovered()) {
        (false, _, over) => [Tokens::BG3, Tokens::BG4][usize::from(over)],
        (_, true, _) => Tokens::ACCENT_DOWN,
        (.., true) => Tokens::ACCENT_HOT,
        _ => Tokens::ACCENT,
    };
    let p = ui.painter();
    p.rect_filled(r, 14, back);
    let x = r.center().x - (g.size().x + 30.0) / 2.0;
    p.text(
        pos2(x + 10.0, r.center().y),
        Align2::CENTER_CENTER,
        fill::RECORD,
        FontId::proportional(20.0),
        ink,
    );
    p.galley(pos2(x + 30.0, r.center().y - g.size().y / 2.0), g, ink);
    focus_ring(ui, &resp, r, 14);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_is_centred_and_whole_on_every_display() {
        // In points: two laptops of Apple, a large display, and 1920 x 1080 and 1366 x 768 enlarged by Windows.
        let all = [
            (1470.0, 956.0, 2.0),
            (1280.0, 800.0, 2.0),
            (2560.0, 1440.0, 1.0),
            (1536.0, 864.0, 1.25),
            (1280.0, 720.0, 1.5),
            (960.0, 540.0, 2.0),
            (911.0, 512.0, 1.5),
        ];
        // A Mac has none of the last two, and leaves less room at the top and at the bottom.
        let some = if cfg!(target_os = "macos") { 5 } else { 7 };
        for (w, h, scale) in all.into_iter().take(some) {
            let k = place::units_of(scale);
            let b = geom::Rect::new(-w * k, 100.0, w * k, h * k);
            let r = home(b, k);
            assert!((r.center().x - b.center().x).abs() < 0.01, "{r:?}");
            assert!(r.x > b.x && r.right() < b.right(), "{r:?}");
            assert!(r.y > b.y && r.bottom() < b.bottom() - 40.0 * k, "{r:?}");
            // All of its columns fit.
            assert!(r.w / k > 600.0 && r.h / k > 400.0, "{w}x{h} at {scale}: {r:?}");
        }
        // The one of the smallest Mac is not reduced.
        let r = home(geom::Rect::new(0.0, 0.0, 1280.0, 800.0), 1.0);
        assert_eq!((r.w, r.h), (SIZE.x, SIZE.y));
    }
}
