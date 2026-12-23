//! The floating bar: what to record before, and the controls during. It never appears in the recording.

use super::{bar_id, chosen, panel_id, place, shown_display, Mode, Phase, Popover, Shared, State};
use crate::icons::{fill, regular as ic};
use crate::recorder::hotkeys::Action;
use crate::theme::{mono, semibold, Tokens};
use crate::widgets::{button, elided, focus_ring, meter, sized_button, Kind, Tone};
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Frame, Margin, Rect, Response, RichText, Role, Sense,
    Stroke, Ui, Vec2, ViewportBuilder, ViewportCommand, WidgetInfo, WindowLevel,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::{DeviceInfo, Permission};
use takeo_core::geom;

crate::messages! {
    Display: "Tela", "Display";
    Window: "Janela", "Window";
    Area: "Área", "Area";
    Camera: "Câmera", "Camera";
    Mic: "Microfone", "Microphone";
    System: "Som do PC", "PC audio";
    SystemMac: "Som do Mac", "Mac audio";
    Off: "Desligada", "Off";
    OffM: "Desligado", "Off";
    On: "Ligado", "On";
    NoCamera: "Nenhuma", "None found";
    NoMic: "Nenhum", "None found";
    Blocked: "Sem permissão", "Not allowed";
    Options: "Opções", "Options";
    Record: "Gravar", "Record";
    RecordMore: "Gravar mais", "Record more";
    Stop: "Parar", "Stop";
    Pause: "Pausar", "Pause";
    Resume: "Continuar", "Resume";
    Zoom: "Zoom aqui", "Zoom here";
    Pen: "Caneta", "Pen";
    Mouse: "Mouse", "Mouse";
    Board: "Quadro", "Board";
    Discard: "Descartar", "Discard";
    DiscardAsk: "Descartar esta gravação?", "Discard this recording?";
    Keep: "Continuar gravando", "Keep recording";
    Close: "Fechar o gravador", "Close the recorder";
    Starting: "Preparando a gravação", "Getting ready";
    StartsIn: "Começa em {n}", "Starts in {n}";
    Cancel: "Cancelar", "Cancel";
    Saving: "Salvando a gravação", "Saving the recording";
    Paused: "Em pausa", "Paused";
    Allow: "Liberar", "Allow";
    NeedScreen: "O Takeo precisa da sua permissão para gravar a tela.", "Takeo needs your permission to record the screen.";
    NeedScreenHelp: "Ligue o Takeo na lista que vai abrir. O macOS pode pedir para reabrir o programa.", "Turn Takeo on in the list that opens. macOS may ask you to reopen the app.";
    Elapsed: "Tempo gravado", "Recorded time";
}

pub const SETUP: Vec2 = vec2(904.0, 68.0);
pub const LIVE: Vec2 = vec2(604.0, 68.0);

pub fn size(phase: Phase) -> Vec2 {
    match phase {
        Phase::Setup | Phase::Choosing => SETUP,
        _ => LIVE,
    }
}
/// Near the bottom, centred, above the dock and the taskbar.
pub fn home(b: geom::Rect, k: f32) -> geom::Rect {
    let s = SETUP * k;
    let r = geom::Rect::new(b.center().x - s.x / 2.0, b.bottom() - s.y - 96.0 * k, s.x, s.y);
    place::inside(b, r)
}

fn native_scale(ctx: &egui::Context) -> f32 {
    ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0)
}
/// The system gave no display, for lack of permission or by a failure: the bar still has to appear, to say so.
pub fn place_without_displays(ctx: &egui::Context, s: &mut State) {
    if s.bar != geom::Rect::default() {
        return;
    }
    let size = ctx
        .input(|i| i.viewport().monitor_size)
        .filter(|v| v.x > 0.0 && v.y > 0.0)
        .unwrap_or(vec2(1280.0, 720.0));
    let k = place::units_of(native_scale(ctx));
    let bounds = geom::Rect::new(0.0, 0.0, size.x * k, size.y * k);
    let r = home(bounds, k);
    (s.bar, s.bar_to) = (r, Some(r));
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
        ctx.send_viewport_cmd(ViewportCommand::ContentProtected(true));
        crate::spaces::join(super::t(super::K::WindowTitle));
        ctx.request_repaint();
    }
    !first
}

pub fn show(ctx: &egui::Context, sh: &Arc<Shared>) {
    let (builder, hidden) = {
        let s = sh.state();
        let k = place::units_of(shown_display(&s).map_or_else(|| native_scale(ctx), |d| d.scale));
        let at = pos2(s.bar.x / k, s.bar.y / k);
        // While drawing, the overlay owns every click over its display: the bar is drawn there instead.
        let hidden = s.phase == Phase::Choosing || embedded(&s);
        (
            window("bar", size(s.phase))
                .with_position(ctx.data_mut(|d| {
                    // Only the first position counts: afterwards the person moves the bar.
                    *d.get_temp_mut_or_insert_with(egui::Id::unique("bar-born"), || at)
                }))
                .with_visible(!hidden),
            hidden,
        )
    };
    let sh = sh.clone();
    ctx.show_viewport_deferred(bar_id(), builder, move |ui, class| {
        let ctx = ui.ctx().clone();
        if !protect(&ctx) {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            sh.close();
        }
        if class != egui::ViewportClass::EmbeddedWindow && !hidden {
            follow(&ctx, &sh);
        }
        contents(ui, &sh);
        let mut s = sh.state();
        match s.phase {
            Phase::Setup if s.prefs.mic_on => ctx.request_repaint_after(Duration::from_millis(66)),
            Phase::Recording | Phase::Countdown { .. } => {
                ctx.request_repaint_after(Duration::from_millis(100))
            }
            _ => {}
        }
        if s.notice.is_some() && s.current_notice().is_none() {
            s.notice = None;
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    });
}
pub fn embedded(s: &State) -> bool {
    s.phase == Phase::Recording && s.pen.drawing && place::overlaps(s.bar, s.on_display)
}
/// Keeps `State::bar` and the real window in agreement.
fn follow(ctx: &egui::Context, sh: &Shared) {
    let mut s = sh.state();
    let now = place::Map::of(ctx, s.bar).global_rect(ctx.content_rect());
    // The window changes size with the phase; its centre stays.
    let want = size(s.phase);
    let k = now.w / ctx.content_rect().width().max(1.0);
    // The centre is the one from before: the system may already have applied the new size from the left edge.
    let wrong = |w: f32| (w - want.x * k).abs() > 1.5;
    if (wrong(now.w) || wrong(s.bar.w)) && s.bar_to.is_none() {
        let c = s.bar.center();
        s.bar_to = Some(geom::Rect::from_center(c, want.x * k, want.y * k));
    }
    match s.bar_to {
        Some(to) => {
            s.bar = to;
            if place::hold(ctx, to) {
                s.bar_to = None;
            }
        }
        None if now != s.bar => {
            s.bar = now;
            ctx.request_repaint_of(panel_id());
        }
        None => {}
    }
}

/// Also drawn inside the overlay.
pub fn contents(ui: &mut Ui, sh: &Shared) {
    let full = ui.max_rect();
    // Registered first, so that everything else is on top of it.
    let bg = ui.interact(full, ui.unique_id().with("move"), Sense::click_and_drag());
    if bg.drag_started() && ui.ctx().viewport_id() == bar_id() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(full) {
        sh.job(super::Job::Press);
    }
    shell(ui, full, |ui| {
        let phase = sh.state().phase;
        match phase {
            Phase::Setup | Phase::Choosing => setup(ui, sh),
            Phase::Countdown { until } => {
                let left = until.saturating_duration_since(Instant::now()).as_secs_f32();
                waiting(ui, sh, &tf(K::StartsIn, &[("n", &left.ceil().max(1.0))]), true)
            }
            Phase::Starting => waiting(ui, sh, t(K::Starting), false),
            Phase::Saving => waiting(ui, sh, t(K::Saving), false),
            Phase::Recording => live(ui, sh),
        }
    });
}
/// The dark pill that holds the controls.
pub fn shell(ui: &mut Ui, full: Rect, add: impl FnOnce(&mut Ui)) {
    ui.painter().rect(
        full.shrink(0.5),
        18,
        Tokens::BG1,
        Stroke::new(1.0, Tokens::BG4),
        egui::StrokeKind::Inside,
    );
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(full.shrink2(vec2(10.0, 8.0))));
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.horizontal_centered(add);
}

fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(13.0, 30.0), Sense::hover());
    ui.painter()
        .vline(r.center().x, r.y_range(), Stroke::new(1.0, Tokens::LINE));
}
fn grip(ui: &mut Ui) {
    let (r, resp) = ui.allocate_exact_size(vec2(18.0, 40.0), Sense::hover());
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        ic::DOTS_SIX_VERTICAL,
        FontId::proportional(17.0),
        Tokens::TEXT3,
    );
    resp.on_hover_cursor(CursorIcon::Grab);
}

/// Icon over its name: nothing here depends on a tooltip, which would not fit in such a small window.
pub fn tile(ui: &mut Ui, icon: &str, text: &str, on: bool, tint: Color32) -> Response {
    let label = ui.painter().layout_no_wrap(
        text.into(),
        FontId::proportional(11.0),
        if on { Tokens::TEXT } else { Tokens::TEXT2 },
    );
    let w = (label.size().x + 14.0).max(54.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, 50.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, text));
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

/// What a device is set to: small name above, choice below, and it opens a list.
fn device(
    ui: &mut Ui,
    icon: &str,
    name: &str,
    value: &str,
    on: bool,
    level: Option<f32>,
    opens: bool,
) -> Response {
    let w = if opens { 156.0 } else { 116.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(w, 50.0), Sense::click());
    let full = format!("{name}: {value}");
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &full));
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, 10, Tokens::BG2);
    }
    let ink = if on { Tokens::TEXT } else { Tokens::TEXT3 };
    p.text(
        pos2(r.left() + 20.0, r.center().y),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(20.0),
        ink,
    );
    let right = r.right() - if opens { 20.0 } else { 6.0 };
    let line = |y: f32| {
        Rect::from_min_max(
            pos2(r.left() + 38.0, r.top() + y),
            pos2(right, r.top() + y + 18.0),
        )
    };
    let named = elided(
        p,
        line(6.0),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(11.0),
        Tokens::TEXT3,
    );
    if let Some(l) = level {
        meter(
            p,
            Rect::from_min_size(pos2(named.right() + 7.0, r.top() + 9.0), vec2(26.0, 11.0)),
            l,
        );
    }
    elided(
        p,
        line(24.0),
        Align2::LEFT_CENTER,
        value,
        FontId::proportional(13.0),
        ink,
    );
    if opens {
        p.text(
            pos2(r.right() - 11.0, r.center().y),
            Align2::CENTER_CENTER,
            ic::CARET_DOWN,
            FontId::proportional(11.0),
            Tokens::TEXT3,
        );
    }
    focus_ring(ui, &resp, r.shrink(1.0), 9);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn round_icon(ui: &mut Ui, icon: &str, name: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    if resp.hovered() {
        ui.painter().rect_filled(r, 10, Tokens::BG3);
    }
    let ink = if resp.hovered() {
        Tokens::TEXT
    } else {
        Tokens::TEXT2
    };
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(18.0),
        ink,
    );
    focus_ring(ui, &resp, r.shrink(1.0), 9);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn setup(ui: &mut Ui, sh: &Shared) {
    let (mode, prefs, missing, cam, mic, adding, open) = {
        let s = sh.state();
        let name = |id: &Option<String>, all: &[DeviceInfo]| chosen(id, all).map(|d| d.name.clone());
        (
            s.mode,
            s.prefs.clone(),
            s.missing.clone(),
            name(&s.prefs.camera, &s.cameras),
            name(&s.prefs.mic, &s.mics),
            s.adding_to.is_some(),
            s.popover.map(|p| p.0),
        )
    };
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        if open.is_some() {
            sh.close_popover();
        } else {
            sh.close();
        }
    }
    grip(ui);
    if round_icon(ui, ic::X, t(K::Close)).clicked() {
        sh.close();
    }
    if missing.contains(&Permission::Screen) {
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(8.0);
            ui.label(
                RichText::new(t(K::NeedScreen))
                    .font(semibold(13.5))
                    .color(Tokens::TEXT),
            );
            ui.label(
                RichText::new(t(K::NeedScreenHelp))
                    .size(12.0)
                    .color(Tokens::TEXT3),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if sized_button(ui, Kind::Primary, "", t(K::Allow), vec2(120.0, 46.0)).clicked() {
                sh.platform.request_permission(Permission::Screen);
            }
        });
        return;
    }
    divider(ui);
    // Where the list opens, in global units.
    let map = place::Map::of(ui.ctx(), sh.state().bar);
    let anchor = |r: &Response| map.global(r.rect.center()).x;
    for (m, icon, k) in [
        (Mode::Display, ic::MONITOR, K::Display),
        (Mode::Window, ic::APP_WINDOW, K::Window),
        (Mode::Area, ic::SELECTION, K::Area),
    ] {
        let on = mode == m;
        let tint = if on { Tokens::FOCUS } else { Tokens::TEXT2 };
        let r = tile(ui, icon, t(k), on, tint);
        if r.clicked() {
            sh.choose(m, anchor(&r));
        }
    }
    divider(ui);
    let camera_ok = !missing.contains(&Permission::Camera);
    let on = prefs.camera_on && cam.is_some() && camera_ok;
    let value = match (&cam, prefs.camera_on) {
        (_, true) if !camera_ok => t(K::Blocked).into(),
        (None, _) => t(K::NoCamera).into(),
        (_, false) => t(K::Off).into(),
        (Some(n), true) => n.clone(),
    };
    let r = device(
        ui,
        if on { ic::WEBCAM } else { ic::WEBCAM_SLASH },
        t(K::Camera),
        &value,
        on,
        None,
        true,
    );
    if r.clicked() {
        sh.popover(Popover::Camera, anchor(&r));
    }
    let mic_ok = !missing.contains(&Permission::Microphone);
    let on = prefs.mic_on && mic.is_some() && mic_ok;
    let value = match (&mic, prefs.mic_on) {
        (_, true) if !mic_ok => t(K::Blocked).into(),
        (None, _) => t(K::NoMic).into(),
        (_, false) => t(K::OffM).into(),
        (Some(n), true) => n.clone(),
    };
    let level = on.then(|| sh.meter.lock().as_ref().map_or(0.0, |m| m.level()));
    let r = device(
        ui,
        if on { ic::MICROPHONE } else { ic::MICROPHONE_SLASH },
        t(K::Mic),
        &value,
        on,
        level,
        true,
    );
    if r.clicked() {
        sh.popover(Popover::Mic, anchor(&r));
    }
    let on = prefs.system_audio;
    let r = device(
        ui,
        if on { ic::SPEAKER_HIGH } else { ic::SPEAKER_SLASH },
        t(if cfg!(target_os = "macos") {
            K::SystemMac
        } else {
            K::System
        }),
        t(if on { K::On } else { K::OffM }),
        on,
        None,
        false,
    );
    if r.clicked() {
        sh.state().prefs.system_audio = !on;
        sh.wake();
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let text = t(if adding { K::RecordMore } else { K::Record });
        if sized_button(ui, Kind::Primary, fill::RECORD, text, vec2(112.0, 46.0)).clicked() {
            sh.record();
        }
        ui.add_space(2.0);
        let r = round_icon(ui, ic::SLIDERS_HORIZONTAL, t(K::Options));
        if r.clicked() {
            sh.popover(Popover::Options, anchor(&r));
        }
    });
}

fn waiting(ui: &mut Ui, sh: &Shared, text: &str, cancel: bool) {
    grip(ui);
    ui.add_space(8.0);
    ui.add(egui::Spinner::new().size(18.0).color(Tokens::TEXT2));
    ui.add_space(8.0);
    ui.label(RichText::new(text).font(semibold(14.0)).color(Tokens::TEXT));
    if cancel {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if sized_button(ui, Kind::Secondary, "", t(K::Cancel), vec2(100.0, 46.0)).clicked() {
                sh.discard();
            }
        });
    }
}

pub fn clock(us: i64) -> String {
    let s = us.max(0) / 1_000_000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn live(ui: &mut Ui, sh: &Shared) {
    let (status, drawing, marks, board, discarding, mic) = {
        let s = sh.state();
        (
            s.status.clone(),
            s.pen.drawing,
            s.pen.visible(),
            s.pen.board.is_some(),
            s.discarding,
            s.prefs.mic_on && !s.mics.is_empty(),
        )
    };
    grip(ui);
    if discarding {
        ui.add_space(6.0);
        ui.label(
            RichText::new(t(K::DiscardAsk))
                .font(semibold(14.0))
                .color(Tokens::TEXT),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if sized_button(ui, Kind::Danger, "", t(K::Discard), vec2(96.0, 42.0)).clicked() {
                sh.discard();
            }
            if sized_button(ui, Kind::Secondary, "", t(K::Keep), vec2(0.0, 42.0)).clicked() {
                sh.state().discarding = false;
            }
        });
        return;
    }
    let time = clock(status.elapsed);
    let (r, resp) = ui.allocate_exact_size(vec2(88.0, 50.0), Sense::hover());
    let said = format!("{}: {time}", t(K::Elapsed));
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    let p = ui.painter();
    let y = if status.paused || mic {
        r.top() + 17.0
    } else {
        r.center().y
    };
    let dot = pos2(r.left() + 8.0, y);
    if status.paused {
        for x in [-3.0, 1.0] {
            p.rect_filled(
                Rect::from_min_size(dot + vec2(x, -4.5), vec2(2.5, 9.0)),
                1,
                Tokens::WARN,
            );
        }
    } else {
        p.circle_filled(dot, 4.5, Tokens::REC);
    }
    p.text(
        pos2(r.left() + 20.0, y),
        Align2::LEFT_CENTER,
        &time,
        mono(17.0),
        Tokens::TEXT,
    );
    let under = Rect::from_min_size(pos2(r.left() + 20.0, r.top() + 32.0), vec2(64.0, 12.0));
    if status.paused {
        elided(
            p,
            under,
            Align2::LEFT_CENTER,
            t(K::Paused),
            FontId::proportional(11.0),
            Tokens::WARN,
        );
    } else if mic {
        p.text(
            pos2(under.left() + 5.0, under.center().y),
            Align2::CENTER_CENTER,
            ic::MICROPHONE,
            FontId::proportional(12.0),
            Tokens::TEXT3,
        );
        meter(
            p,
            Rect::from_min_size(under.min + vec2(15.0, 0.5), vec2(34.0, 11.0)),
            status.mic_level,
        );
    }
    divider(ui);
    let tint = Tokens::TEXT2;
    let (icon, k) = if status.paused {
        (fill::PLAY, K::Resume)
    } else {
        (fill::PAUSE, K::Pause)
    };
    if tile(ui, icon, t(k), false, tint).clicked() {
        sh.pause();
    }
    if tile(ui, ic::CROSSHAIR_SIMPLE, t(K::Zoom), false, tint).clicked() {
        sh.mark();
    }
    let on = drawing && !board;
    if tile(
        ui,
        if on { ic::CURSOR } else { ic::PENCIL_SIMPLE },
        t(if on { K::Mouse } else { K::Pen }),
        false,
        tint,
    )
    .clicked()
    {
        sh.toggle_pen();
    }
    if tile(
        ui,
        ic::CHALKBOARD_SIMPLE,
        t(K::Board),
        board,
        if board { Tokens::FOCUS } else { tint },
    )
    .clicked()
    {
        sh.toggle_board();
    }
    if marks && !drawing {
        if round_icon(ui, ic::ERASER, super::overlay::clear_name()).clicked() {
            sh.pen(|p, s| p.clear(s));
        }
    } else if round_icon(ui, ic::TRASH, t(K::Discard)).clicked() {
        sh.state().discarding = true;
    }
    if let Some(w) = status.warnings.last() {
        if round_icon(ui, ic::WARNING_CIRCLE, w).clicked() {
            sh.notice(Tone::Warn, crate::said::said(w));
        }
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if sized_button(ui, Kind::Primary, fill::STOP, t(K::Stop), vec2(98.0, 46.0)).clicked() {
            sh.stop();
        }
    });
}

/// The shortcuts that matter now, for the options.
pub fn shortcut_names() -> [(Action, &'static str); 6] {
    [
        (Action::Record, t(K::Record)),
        (Action::Pause, t(K::Pause)),
        (Action::Mark, t(K::Zoom)),
        (Action::Pen, t(K::Pen)),
        (Action::Board, t(K::Board)),
        (Action::Clear, super::overlay::clear_name()),
    ]
}

/// Frame of the lists that open from the bar.
pub fn card() -> Frame {
    Frame::new()
        .fill(Tokens::BG1)
        .stroke(Stroke::new(1.0, Tokens::BG4))
        .corner_radius(16)
        .inner_margin(Margin::same(14))
}
/// The permission that a device needs, with what to do about it.
pub fn blocked(ui: &mut Ui, sh: &Shared, p: Permission, why: &str) {
    crate::widgets::message(ui, Tone::Warn, why);
    ui.add_space(2.0);
    if button(ui, Kind::Secondary, "", t(K::Allow)).clicked() {
        sh.platform.request_permission(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
