//! What floats on the screen while recording: the time, and in words how to stop, pause and start over, with the tools
//! below. It never appears in the recording.

use super::signs::{self, Part};
use super::{bar_id, notice, place, Ask, Phase, Shared, Spot, State};
use crate::icons::{fill, regular as ic};
use crate::said::sentence;
use crate::theme::{mono, semibold, Tokens};
use crate::widgets::{focus_ring, sized_button, Kind, Tone};
use egui::{
    pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Layout, Rect, Response, RichText, Role, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2, ViewportBuilder, ViewportCommand, WidgetInfo, WindowLevel,
};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::RecordStatus;
use takeo_core::geom;

crate::messages! {
    Stop: "Parar", "Stop";
    Pause: "Pausar", "Pause";
    Resume: "Continuar", "Resume";
    Restart: "Reiniciar", "Restart";
    Zoom: "Zoom aqui", "Zoom here";
    Pen: "Caneta", "Pen";
    Mouse: "Mouse", "Mouse";
    Board: "Quadro", "Board";
    Camera: "Câmera", "Camera";
    Show: "Mostrar", "Show";
    ShowMe: "Câmera: mostrar minha imagem", "Camera: show my image";
    Hide: "Esconder", "Hide";
    HideMe: "Câmera: esconder minha imagem", "Camera: hide my image";
    TurnOn: "Ligar", "Turn on";
    NoCamera: "Câmera: não está nesta gravação", "Camera: not in this recording";
    Discard: "Descartar", "Discard";
    DiscardAsk: "Descartar esta gravação?", "Discard this recording?";
    RestartAsk: "Recomeçar do zero?", "Start over from zero?";
    Loses: "O que foi gravado até agora será apagado.", "What was recorded so far will be deleted.";
    StartOver: "Recomeçar", "Start over";
    Keep: "Continuar gravando", "Keep recording";
    Back: "Voltar", "Back";
    Starting: "Preparando a gravação", "Getting ready";
    StartsIn: "Começa em {n}", "Starts in {n}";
    Cancel: "Cancelar", "Cancel";
    Saving: "Salvando a gravação", "Saving the recording";
    Clearing: "Apagando esta gravação", "Deleting this recording";
    Paused: "Em pausa", "Paused";
    Elapsed: "Tempo gravado", "Recorded time";
    Title: "{time} · {name}", "{time} · {name}";
}

pub const SIZE: Vec2 = vec2(546.0, 118.0);
/// Where the dots that move it are, and "Pausar": for a hand that comes from outside, in the rehearsal.
pub const GRIP: Vec2 = vec2(15.0, 59.0);
pub const PAUSE: Vec2 = vec2(348.0, 32.0);
/// Under what is born at the bottom of a display: the dock and the taskbar stay in front of our windows.
pub const BELOW: f32 = if cfg!(target_os = "macos") { 88.0 } else { 64.0 };

/// What moves a window, or is drawn upon. Without the focus that `click_and_drag` adds: Tab would stop where there is
/// nothing to see, nor to do.
pub const SURFACE: Sense = Sense::CLICK.union(Sense::DRAG);
/// Its window goes with the hand that drags it. True when it begins.
pub fn moves(surface: &Response) -> bool {
    let begins = surface.drag_started();
    #[cfg(windows)]
    follow(surface, crate::focus::hand());
    #[cfg(not(windows))]
    ask(surface, begins);
    begins
}
/// The system moves it. From there on it has the button, and may not say when it is released, as on a Mac.
#[cfg(not(windows))]
fn ask(surface: &Response, begins: bool) {
    // Asked for when the hand has already left, the window would follow the mouse until the next press.
    if begins && holds() {
        let ctx = &surface.ctx;
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        forget_hand(ctx);
    }
}
/// Where the hand and the window were, in points.
#[cfg(any(windows, test))]
#[derive(Clone, Copy)]
struct Grab {
    /// Or a finger.
    mouse: bool,
    hand: egui::Pos2,
    window: egui::Pos2,
    scale: f32,
}
/// The window goes where the hand is until it lets go: that of the mouse, in pixels of the desktop, or a finger. Windows
/// would do it, and takes the window back to where it was when it loses the keyboard before Windows has read that the
/// button is up: we give the keyboard back to the other program at that very moment.
#[cfg(any(windows, test))]
fn follow(surface: &Response, mouse: Option<Vec2>) {
    let ctx = &surface.ctx;
    let id = surface.id.with("grab");
    let (scale, inner, outer, press, touched, finger) = ctx.input(|i| {
        let v = i.viewport();
        // Only what came now: it is measured from the window, which was somewhere else before.
        let moved = i.events.iter().rev().find_map(|e| match e {
            egui::Event::PointerMoved(p) => Some(*p),
            _ => None,
        });
        (
            i.pixels_per_point,
            v.inner_rect,
            v.outer_rect,
            i.pointer.press_origin(),
            i.any_touches(),
            moved,
        )
    });
    let grab = ctx.data(|d| d.get_temp::<Grab>(id));
    // A finger may seem to stay for good when the system takes it away: it does not hold what the mouse began.
    let by_mouse = grab.map_or(mouse.is_some(), |g| g.mouse);
    let held = if by_mouse { mouse.is_some() } else { touched };
    if !(held && surface.dragged()) {
        ctx.data_mut(|d| d.remove::<Grab>(id));
        if surface.dragged() {
            forget_hand(ctx);
        }
        return;
    }
    let (Some(inner), Some(outer)) = (inner, outer) else {
        return;
    };
    let hand = if by_mouse {
        mouse.map(|h| (h / scale).to_pos2())
    } else {
        finger.map(|p| inner.min + p.to_vec2())
    };
    let Some(hand) = hand else { return };
    let from = |hand| Grab {
        mouse: by_mouse,
        hand,
        window: outer.min,
        scale,
    };
    let grab = match grab {
        Some(g) if g.scale == scale => g,
        // On a display of another scale it has another size, and goes on from where the system left it.
        Some(_) => from(hand),
        None => from(press.map_or(hand, |p| inner.min + p.to_vec2())),
    };
    ctx.data_mut(|d| d.insert_temp(id, grab));
    let to = grab.window + (hand - grab.hand);
    if to.distance(outer.min) > 0.1 {
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(to));
    }
    ctx.request_repaint();
}
/// The release may go to another program: egui would believe that the hand never left, and at the next press, wherever it
/// is, would go on with the same drag.
fn forget_hand(ctx: &egui::Context) {
    ctx.stop_dragging();
    ctx.input_mut(|i| i.pointer = Default::default());
}

/// The hand is still there. Only a Mac says it, and nobody is at the computer of the tests.
#[cfg(not(windows))]
fn holds() -> bool {
    cfg!(any(test, not(target_os = "macos"))) || crate::focus::pressing()
}

/// The left corner at the bottom: in sight, and out of the middle, where the lesson is. The other corner is for the
/// camera.
pub fn home(b: geom::Rect, k: f32) -> geom::Rect {
    let s = SIZE * k;
    let r = geom::Rect::new(b.x + 16.0 * k, b.bottom() - s.y - BELOW * k, s.x, s.y);
    place::inside(b, r)
}

/// Common to every small window of the recorder.
pub fn window(id: &str, size: Vec2) -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title(super::t(super::K::WindowTitle))
        .with_app_id(format!("app.ubiqx.takeo.{id}"))
        .with_inner_size(size)
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_window_level(WindowLevel::AlwaysOnTop)
}
/// Once per window: it must not be in the recording. (The capture also leaves our program out, because newer
/// versions of macOS do not obey this alone.) The same viewport is another window each time it is declared again.
/// False in its first pass, where nothing may be drawn: the order only arrives after it is painted.
#[must_use]
pub fn protect(ctx: &egui::Context) -> bool {
    let first = ctx.cumulative_frame_nr() == 0;
    if first {
        place::forget(ctx);
        ctx.send_viewport_cmd(ViewportCommand::ContentProtected(!takeo_capture::others_see()));
        crate::spaces::join(super::t(super::K::WindowTitle));
        ctx.request_repaint();
    }
    !first
}

pub fn show(ctx: &egui::Context, sh: &Arc<Shared>) -> egui::ViewportId {
    let (builder, hidden) = {
        let s = sh.state();
        // While drawing, the overlay owns every click over its display: the controls are drawn there instead.
        let hidden = embedded(&s);
        let b = window("bar", SIZE)
            .with_position(s.bar.born.min)
            // It must not take the keyboard from the program that is being presented.
            .with_active(false)
            .with_visible(!hidden);
        (b, hidden)
    };
    let sh = sh.clone();
    ctx.show_viewport_deferred(bar_id(), builder, move |ui, class| {
        let ctx = ui.ctx().clone();
        sh.controls_wait.store(false, Relaxed);
        if !protect(&ctx) {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            sh.close();
        }
        if class != egui::ViewportClass::EmbeddedWindow && !hidden {
            let mut s = sh.state();
            if s.bar.follow(&ctx) {
                s.keep_bar();
            }
        }
        if moves(&contents(ui, &sh)) {
            sh.give_back();
        }
        title(&ctx, &sh.state());
        let over = {
            let mut s = sh.state();
            let over = s.notice.is_some() && s.current_notice().is_none();
            if over {
                s.notice = None;
            }
            over
        };
        if over {
            // Its window closes, or says what was waiting.
            sh.wake();
        }
    });
    bar_id()
}
/// The time where the system shows the names of the windows. It changes once a second.
fn title(ctx: &egui::Context, s: &State) {
    if s.phase != Phase::Recording {
        return;
    }
    let time = clock(s.status.elapsed);
    let id = egui::Id::unique("bar-title");
    if ctx.data(|d| d.get_temp::<String>(id)).as_ref() != Some(&time) {
        let name = super::t(super::K::WindowTitle);
        let text = tf(K::Title, &[("time", &time), ("name", &name)]);
        ctx.send_viewport_cmd(ViewportCommand::Title(text));
        ctx.data_mut(|d| d.insert_temp(id, time));
    }
}
pub fn embedded(s: &State) -> bool {
    s.phase == Phase::Recording && s.pen.drawing && place::overlaps(s.bar.at, s.on_display)
}
impl State {
    /// Where the controls are, for the next recordings.
    pub fn keep_bar(&mut self) {
        self.prefs.bar_at = Spot::of(&self.displays, self.on_display, self.bar.at).or(self.prefs.bar_at);
    }
}

/// Also drawn inside the overlay. Returns the empty parts, which move it.
pub fn contents(ui: &mut Ui, sh: &Shared) -> Response {
    let full = ui.max_rect();
    // Registered first, so that everything else is on top of it.
    let bg = ui.interact(full, ui.unique_id().with("move"), SURFACE);
    sh.touched(ui, full);
    let (phase, paused) = {
        let s = sh.state();
        (s.phase, s.phase == Phase::Recording && s.status.paused)
    };
    // A pause that is forgotten costs a lesson: it changes the whole thing.
    let line = if paused {
        Stroke::new(2.0, Tokens::WARN)
    } else {
        Stroke::new(1.0, Tokens::BG4)
    };
    ui.painter()
        .rect(full.shrink(0.5), 18, Tokens::BG1, line, StrokeKind::Inside);
    let r = full.shrink2(vec2(12.0, 11.0));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r).id_salt("controls"));
    grip(&ui, pos2(r.left() + 3.0, r.center().y));
    let r = r.with_min_x(r.left() + 18.0);
    match phase {
        Phase::Recording => live(&mut ui, sh, r),
        Phase::Saving => waiting(&mut ui, sh, r, t(K::Saving), false),
        Phase::Countdown { until } => {
            let left = until.saturating_duration_since(Instant::now()).as_secs_f32();
            let text = tf(K::StartsIn, &[("n", &left.ceil().max(1.0))]);
            waiting(&mut ui, sh, r, &text, true)
        }
        Phase::Clearing => waiting(&mut ui, sh, r, t(K::Clearing), false),
        _ => waiting(&mut ui, sh, r, t(K::Starting), false),
    }
    // The time, the levels and the dot.
    ui.ctx().request_repaint_after(Duration::from_millis(80));
    bg
}
/// The dark pill that holds the tools of the drawing.
pub fn shell(ui: &mut Ui, full: Rect, add: impl FnOnce(&mut Ui)) {
    ui.painter().rect(
        full.shrink(0.5),
        18,
        Tokens::BG1,
        Stroke::new(1.0, Tokens::BG4),
        StrokeKind::Inside,
    );
    let mut ui = ui.new_child(UiBuilder::new().max_rect(full.shrink2(vec2(10.0, 8.0))));
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.horizontal_centered(add);
}
/// The whole window moves by any empty part; this only says so.
pub fn grip(ui: &Ui, at: egui::Pos2) {
    ui.painter().text(
        at,
        Align2::CENTER_CENTER,
        ic::DOTS_SIX_VERTICAL,
        FontId::proportional(17.0),
        Tokens::TEXT3,
    );
}

/// Icon over its name: nothing here depends on a tooltip, which would not fit in such a small window.
pub fn tile(ui: &mut Ui, icon: &str, text: &str, on: bool, tint: Color32) -> Response {
    named_tile(ui, icon, text, text, on, tint, 54.0)
}
/// `name` is what screen readers say, when the word on the tile is not enough.
fn named_tile(
    ui: &mut Ui,
    icon: &str,
    text: &str,
    name: &str,
    on: bool,
    tint: Color32,
    width: f32,
) -> Response {
    let label = ui.painter().layout_no_wrap(
        text.into(),
        FontId::proportional(11.0),
        if on { Tokens::TEXT } else { Tokens::TEXT2 },
    );
    let w = (label.size().x + 14.0).max(width);
    let (r, resp) = ui.allocate_exact_size(vec2(w, 50.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, name));
    let fill = match (on, resp.is_pointer_button_down_on() || resp.hovered()) {
        (true, _) => Tokens::BG3,
        (_, true) => Tokens::BG2,
        _ => Color32::TRANSPARENT,
    };
    let p = ui.painter();
    p.rect_filled(r, 10, fill);
    p.text(
        pos2(r.center().x, r.top() + 18.0),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(20.0),
        tint,
    );
    p.galley(
        pos2(r.center().x - label.size().x / 2.0, r.top() + 31.0),
        label,
        Tokens::TEXT2,
    );
    focus_ring(ui, &resp, r.shrink(1.0), 9);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn waiting(ui: &mut Ui, sh: &Shared, r: Rect, text: &str, cancel: bool) {
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r));
    ui.horizontal_centered(|ui| {
        ui.add_space(8.0);
        ui.add(egui::Spinner::new().size(22.0).color(Tokens::TEXT2));
        ui.add_space(8.0);
        ui.label(RichText::new(text).font(semibold(17.0)).color(Tokens::TEXT));
        if cancel {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(4.0);
                if sized_button(ui, Kind::Secondary, "", t(K::Cancel), vec2(110.0, 42.0)).clicked() {
                    sh.discard();
                }
            });
        }
    });
}

pub fn clock(us: i64) -> String {
    let s = us.max(0) / 1_000_000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn live(ui: &mut Ui, sh: &Shared, r: Rect) {
    const STATUS: f32 = 144.0;
    let (status, asking) = {
        let s = sh.state();
        (s.status.clone(), s.asking)
    };
    let line = |y: f32, h: f32| Rect::from_min_size(r.min + vec2(0.0, y), vec2(STATUS, h));
    time(ui, sh, line(4.0, 34.0), &status);
    // Nothing is heard in a pause.
    let level = |v: f32| if status.paused { 0.0 } else { v };
    signs::source(ui, sh, line(44.0, 24.0), Part::Mic, level(status.mic_level));
    signs::source(ui, sh, line(72.0, 24.0), Part::System, level(status.system_level));
    ui.painter().vline(
        r.left() + STATUS + 8.0,
        r.shrink2(vec2(0.0, 6.0)).y_range(),
        Stroke::new(1.0, Tokens::LINE),
    );
    let r = r.with_min_x(r.left() + STATUS + 17.0);
    if let Some(ask) = asking {
        return question(ui, sh, r, ask);
    }
    let mut up = ui.new_child(UiBuilder::new().max_rect(r.with_max_y(r.top() + 42.0)));
    up.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if sized_button(ui, Kind::Primary, fill::STOP, t(K::Stop), vec2(92.0, 42.0)).clicked() {
            sh.stop();
        }
        let (icon, k) = if status.paused {
            (fill::PLAY, K::Resume)
        } else {
            (fill::PAUSE, K::Pause)
        };
        // As wide in both states: the next button must not move under the hand.
        if sized_button(ui, Kind::Secondary, icon, t(k), vec2(119.0, 42.0)).clicked() {
            sh.pause();
        }
        let again = ic::ARROW_COUNTER_CLOCKWISE;
        if sized_button(ui, Kind::Secondary, again, t(K::Restart), vec2(113.0, 42.0)).clicked() {
            sh.ask(Ask::Restart);
        }
    });
    let mut down = ui.new_child(UiBuilder::new().max_rect(r.with_min_y(r.bottom() - 50.0)));
    down.horizontal_centered(|ui| tools(ui, sh));
}

/// The dot and the time, with a sign of what went wrong.
fn time(ui: &mut Ui, sh: &Shared, r: Rect, status: &RecordStatus) {
    let time = clock(status.elapsed);
    let said = format!(
        "{}: {time}",
        t(if status.paused { K::Paused } else { K::Elapsed })
    );
    let resp = ui.interact(r, ui.unique_id().with("time"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    let p = ui.painter();
    let dot = pos2(r.left() + 11.0, r.center().y);
    let write = |y: f32, text: &str, font: FontId, ink: Color32| {
        p.text(dot + vec2(17.0, y), Align2::LEFT_CENTER, text, font, ink);
    };
    if status.paused {
        for x in [-5.0, 1.5] {
            let bar = Rect::from_min_size(dot + vec2(x, -7.0), vec2(3.5, 14.0));
            p.rect_filled(bar, 1, Tokens::WARN);
        }
        write(-8.0, &time, mono(19.0), Tokens::WARN);
        write(10.0, t(K::Paused), semibold(12.5), Tokens::WARN);
    } else {
        let t = ui.input(|i| i.time);
        let k = (0.5 + 0.5 * (t * std::f64::consts::TAU / 1.6).sin()) as f32;
        p.circle_filled(dot, 7.0 + 4.0 * k, Tokens::REC.gamma_multiply(0.32));
        p.circle_filled(dot, 6.5, Tokens::REC);
        let size = if time.len() > 5 { 21.5 } else { 27.0 };
        write(0.0, &time, mono(size), Tokens::TEXT);
    }
    if let Some(w) = status.warnings.last() {
        let at = pos2(r.right() - 11.0, r.center().y);
        if warning(ui, at, &sentence(w)).clicked() {
            sh.notice(Tone::Warn, sentence(w));
        }
    }
}
/// A sign of what went wrong, which says it again when pressed.
fn warning(ui: &mut Ui, at: egui::Pos2, text: &str) -> Response {
    let r = Rect::from_center_size(at, Vec2::splat(22.0));
    let resp = ui.interact(r, ui.unique_id().with("warning"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    if resp.hovered() {
        ui.painter().rect_filled(r, 7, Tokens::BG3);
    }
    ui.painter().text(
        at,
        Align2::CENTER_CENTER,
        ic::WARNING_CIRCLE,
        FontId::proportional(17.0),
        Tokens::WARN,
    );
    focus_ring(ui, &resp, r.shrink(1.0), 7);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// What the person does on the screen while recording.
fn tools(ui: &mut Ui, sh: &Shared) {
    let (drawing, marks, board) = {
        let s = sh.state();
        (s.pen.drawing, s.pen.visible(), s.pen.board.is_some())
    };
    let tint = Tokens::TEXT2;
    ui.spacing_mut().item_spacing.x = 8.0;
    if tile(ui, ic::CROSSHAIR_SIMPLE, t(K::Zoom), false, tint).clicked() {
        sh.mark();
    }
    let on = drawing && !board;
    let icon = if on { ic::CURSOR } else { ic::PENCIL_SIMPLE };
    if tile(ui, icon, t(if on { K::Mouse } else { K::Pen }), false, tint).clicked() {
        sh.toggle_pen();
    }
    let ink = if board { Tokens::FOCUS } else { tint };
    if tile(ui, ic::CHALKBOARD_SIMPLE, t(K::Board), board, ink).clicked() {
        sh.toggle_board();
    }
    camera(ui, sh);
    if marks && !drawing {
        if tile(ui, ic::ERASER, super::overlay::clear_name(), false, tint).clicked() {
            sh.pen(|p, s| p.clear(s));
        }
    } else if tile(ui, ic::TRASH, t(K::Discard), false, tint).clicked() {
        sh.ask(Ask::Discard);
    }
}

/// Its sign is crossed while the camera is not in the video. Its word is what pressing it does.
fn camera(ui: &mut Ui, sh: &Shared) {
    // As wide in every state: the next button must not move under the hand.
    const WIDTH: f32 = 66.0;
    let (filming, hidden, coming, none, wrong) = {
        let s = sh.state();
        let coming = s.reminders.turning(Part::Camera);
        let (none, wrong) = (s.cameras.is_empty(), s.lost(Part::Camera));
        (s.parts.camera, s.face_hidden, coming, none, wrong)
    };
    let (word, name) = match (filming, hidden) {
        _ if coming => (signs::starting(), signs::starting()),
        (false, _) if none => (t(K::Camera), t(K::NoCamera)),
        (false, _) => (t(K::TurnOn), Part::Camera.turn_on()),
        (_, false) => (t(K::Hide), t(K::HideMe)),
        _ => (t(K::Show), t(K::ShowMe)),
    };
    let ink = match wrong {
        Some(_) => Tokens::WARN,
        None if filming || !none => Tokens::TEXT2,
        None => Tokens::TEXT3,
    };
    let icon = if coming { "" } else { Part::Camera.icon(filming) };
    let name: &str = match wrong {
        Some(m) => &format!("{name}. {}", notice::lost(m)),
        None => name,
    };
    ui.add_enabled_ui(filming || !none, |ui| {
        let tile = named_tile(ui, icon, word, name, false, ink, WIDTH);
        if coming {
            signs::turning(ui, tile.rect.center_top() + vec2(0.0, 18.0), 7.5);
        }
        if !tile.clicked() {
            return;
        }
        if filming {
            sh.show_face(hidden);
        } else {
            sh.turn_on(Part::Camera);
        }
    });
}

fn question(ui: &mut Ui, sh: &Shared, r: Rect, ask: Ask) {
    let (title, yes) = match ask {
        Ask::Discard => (K::DiscardAsk, K::Discard),
        Ask::Restart => (K::RestartAsk, K::StartOver),
    };
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r.shrink2(vec2(4.0, 2.0))));
    ui.spacing_mut().item_spacing = vec2(8.0, 3.0);
    ui.label(RichText::new(t(title)).font(semibold(15.0)).color(Tokens::TEXT));
    ui.label(RichText::new(t(K::Loses)).size(12.5).color(Tokens::TEXT2));
    ui.add_space(9.0);
    ui.horizontal(|ui| {
        if sized_button(ui, Kind::Danger, "", t(yes), vec2(104.0, 40.0)).clicked() {
            match ask {
                Ask::Discard => sh.discard(),
                Ask::Restart => sh.restart(),
            }
        }
        // In a pause it goes on paused.
        let no = if sh.state().status.paused {
            K::Back
        } else {
            K::Keep
        };
        let keep = sized_button(ui, Kind::Secondary, "", t(no), vec2(0.0, 40.0));
        if keep.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            sh.state().asking = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, TouchPhase};

    #[test]
    fn time_is_short_until_it_needs_hours() {
        assert_eq!(clock(-5), "00:00");
        assert_eq!(clock(83_400_000), "01:23");
        assert_eq!(clock(3_725_000_000), "1:02:05");
    }
    #[test]
    fn the_bar_is_born_inside_the_display_at_any_scale() {
        for (bounds, scale) in [
            (geom::Rect::new(0.0, 0.0, 1470.0, 956.0), 2.0),
            (geom::Rect::new(-3840.0, 0.0, 3840.0, 2160.0), 1.5),
            (geom::Rect::new(0.0, 0.0, 800.0, 600.0), 1.0),
        ] {
            let r = home(bounds, place::units_of(scale));
            assert!(r.x >= bounds.x && r.bottom() <= bounds.bottom(), "{r:?}");
        }
    }
    #[test]
    fn a_window_goes_where_the_mouse_goes() {
        let ctx = egui::Context::default();
        let full = Rect::from_min_size(egui::Pos2::ZERO, SIZE);
        // What it is told, being at `at` on a display of this scale, with the mouse at `hand`, in points.
        let pass = |at: egui::Pos2, scale: f32, hand: Option<egui::Pos2>, events: Vec<Event>| {
            let mut input = egui::RawInput {
                screen_rect: Some(full),
                events,
                ..Default::default()
            };
            let v = input.viewports.entry(egui::ViewportId::ROOT).or_default();
            v.native_pixels_per_point = Some(scale);
            let there = Some(full.translate(at.to_vec2()));
            (v.inner_rect, v.outer_rect) = (there, there);
            let id = egui::Id::unique("move");
            let mut out = ctx.run_ui(input, |ui| {
                follow(&ui.interact(full, id, SURFACE), hand.map(|h| h.to_vec2() * scale));
            });
            out.textures_delta.clear();
            let told = &out.viewport_output[&egui::ViewportId::ROOT].commands;
            told.iter().find_map(|c| match c {
                ViewportCommand::OuterPosition(p) => Some(*p),
                _ => None,
            })
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (born, dots) = (pos2(300.0, 200.0), GRIP.to_pos2());
        for _ in 0..2 {
            pass(born, 1.5, None, vec![Event::PointerMoved(dots)]);
            let press = vec![button(dots, true)];
            assert_eq!(pass(born, 1.5, Some(born + GRIP), press), None);
            // With everything that the hand walked until it was noticed.
            let walked = vec2(20.0, -30.0);
            let e = vec![Event::PointerMoved(dots + walked)];
            assert_eq!(
                pass(born, 1.5, Some(born + GRIP + walked), e),
                Some(born + walked)
            );
            let there = born + walked;
            assert_eq!(pass(there, 1.5, Some(there + GRIP), vec![]), None);
            // Out of the window nobody says where it is.
            let far = vec2(400.0, 100.0);
            assert_eq!(
                pass(there, 1.5, Some(there + GRIP + far), vec![]),
                Some(there + far)
            );
            // The other display has another scale: the system left it somewhere there, and it goes on from that.
            let (other, hand) = (pos2(900.0, 500.0), pos2(1000.0, 520.0));
            assert_eq!(pass(other, 1.0, Some(hand), vec![]), None);
            let more = vec2(-7.0, 9.0);
            assert_eq!(pass(other, 1.0, Some(hand + more), vec![]), Some(other + more));
            // The button is up before we are told, which may never happen, and is down again in another program.
            assert_eq!(pass(other, 1.0, None, vec![]), None);
            assert_eq!(pass(other, 1.0, Some(hand), vec![]), None);
            assert_eq!(pass(other, 1.0, None, vec![button(dots, false)]), None);
            assert_eq!(pass(other, 1.0, Some(hand), vec![]), None);
        }
        // A finger has no button, and says where it is only when it moves.
        let touch = |phase, pos, mut and: Vec<Event>| {
            let (device_id, id) = (egui::TouchDeviceId(1), egui::TouchId(1));
            let one = Event::Touch {
                device_id,
                id,
                phase,
                pos,
                force: None,
            };
            and.splice(0..0, [one, Event::PointerMoved(pos)]);
            and
        };
        for _ in 0..2 {
            let press = touch(TouchPhase::Start, dots, vec![button(dots, true)]);
            assert_eq!(pass(born, 1.5, None, press), None);
            let walked = vec2(20.0, -30.0);
            let moved = |by| touch(TouchPhase::Move, dots + by, vec![]);
            assert_eq!(pass(born, 1.5, None, moved(walked)), Some(born + walked));
            let there = born + walked;
            assert_eq!(pass(there, 1.5, None, vec![]), None);
            let more = vec2(5.0, 8.0);
            assert_eq!(pass(there, 1.5, None, moved(more)), Some(there + more));
            let up = vec![button(dots, false), Event::PointerGone];
            let up = touch(TouchPhase::End, dots, up);
            assert_eq!(pass(there + more, 1.5, None, up), None);
        }
        // One of which the end was never told does not hold what the mouse takes.
        pass(born, 1.5, None, touch(TouchPhase::Start, dots, vec![]));
        pass(born, 1.5, Some(born + GRIP), vec![button(dots, true)]);
        let e = vec![Event::PointerMoved(dots + vec2(9.0, 9.0))];
        let to = born + vec2(9.0, 9.0);
        assert_eq!(pass(born, 1.5, Some(to + GRIP), e), Some(to));
        assert_eq!(pass(to, 1.5, None, vec![]), None);
        assert_eq!(pass(to, 1.5, Some(pos2(900.0, 700.0)), vec![]), None);
    }
    #[cfg(not(windows))]
    #[test]
    fn a_window_moves_every_time_it_is_dragged() {
        let ctx = egui::Context::default();
        let full = Rect::from_min_size(egui::Pos2::ZERO, SIZE);
        // Whether the system was asked to move it, and whether the button is down after that.
        let pass = |e: Event| {
            let input = egui::RawInput {
                screen_rect: Some(full),
                events: vec![e],
                ..Default::default()
            };
            let id = egui::Id::unique("move");
            let mut out = ctx.run_ui(input, |ui| {
                moves(&ui.interact(full, id, SURFACE));
            });
            out.textures_delta.clear();
            let told = &out.viewport_output[&egui::ViewportId::ROOT].commands;
            let asked = told.contains(&ViewportCommand::StartDrag);
            (asked, ctx.input(|i| i.pointer.any_down()))
        };
        let to = |x: f32| Event::PointerMoved(pos2(x, 60.0));
        let button = |x: f32, pressed| Event::PointerButton {
            pos: pos2(x, 60.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for released in [false, false, true, true] {
            pass(to(50.0));
            assert_eq!(pass(button(50.0, true)), (false, true));
            assert_eq!(pass(to(90.0)), (true, false), "{released}");
            assert_eq!(pass(to(95.0)), (false, false));
            if released {
                assert_eq!(pass(button(95.0, false)), (false, false));
            }
        }
    }
}
