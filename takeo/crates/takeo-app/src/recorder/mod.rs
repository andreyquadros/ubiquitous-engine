//! From choosing what to record to a finished take: source picker, floating bar, countdown, pen, whiteboard.
//!
//! The main window hides and small windows take its place, each one a deferred viewport that repaints alone. They
//! share [`State`] and talk to two threads: `worker` owns the recording, `loader` asks the system for lists,
//! thumbnails and levels. Nothing that takes time runs where the windows are drawn.

mod bar;
mod clean;
pub mod hotkeys;
pub mod ink;
pub mod level;
mod overlay;
mod panel;
mod place;
pub mod sound;
#[cfg(test)]
mod tests;
pub mod worker;

pub use bar::clock;

use crate::platform::{Meter, Platform};
use crate::said::said;
use crate::settings::{RecordPrefs, Settings};
use crate::widgets::Tone;
use crossbeam_channel::{unbounded, Receiver, Sender};
use hotkeys::Action;
use ink::Pen;
use parking_lot::{Mutex, MutexGuard};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::{
    CaptureError, DeviceInfo, DisplayInfo, Permission, PermissionState, RecordStatus, Source, WindowInfo,
};
use takeo_core::geom::Rect;
use takeo_core::ink::BoardStyle;
use takeo_core::model::Project;
use takeo_engine::ProjectDir;
use worker::{Event, Job, Request};

crate::messages! {
    WindowTitle: "Gravador do Takeo", "Takeo recorder";
    Take: "Gravação {when}", "Recording {when}";
    NeedScreen: "Libere a gravação da tela para continuar.", "Allow screen recording to continue.";
    NeedCamera: "Libere o uso da câmera para gravar com ela.", "Allow the camera to record with it.";
    NeedMic: "Libere o microfone para gravar a sua voz.", "Allow the microphone to record your voice.";
    NeedInput: "Libere o monitoramento de entrada para gravar os cliques e atalhos.", "Allow input monitoring to record clicks and shortcuts.";
    Gone: "A janela ou a tela escolhida não está mais aberta. Escolha outra.", "The window or display you chose is no longer open. Choose another.";
    DeviceLost: "Não foi possível usar {name}. Veja se outro programa está com ele.", "Could not use {name}. Check if another program is using it.";
    ChooseWindow: "Escolha uma janela.", "Choose a window.";
    ChooseArea: "Escolha uma área da tela.", "Choose an area of the screen.";
    NoDisplay: "Nenhuma tela foi encontrada.", "No display was found.";
    Marked: "Zoom marcado aqui", "Zoom marked here";
    Crashed: "A gravação parou por um erro interno. O que foi gravado está na pasta do projeto.", "Recording stopped because of an internal error. What was recorded is in the project folder.";
}

/// What went wrong, in the language of the interface.
pub fn explain(e: &CaptureError) -> String {
    match e {
        CaptureError::Permission(p) => t(match p {
            Permission::Screen => K::NeedScreen,
            Permission::Camera => K::NeedCamera,
            Permission::Microphone => K::NeedMic,
            Permission::Input => K::NeedInput,
        })
        .into(),
        CaptureError::SourceGone => t(K::Gone).into(),
        CaptureError::Device(name) => tf(K::DeviceLost, &[("name", &said(name))]),
        CaptureError::Backend(s) => said(s),
        CaptureError::Io(e) => said(e),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Display,
    Window,
    Area,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Setup,
    /// Choosing an area over the displays.
    Choosing,
    Countdown {
        until: Instant,
    },
    /// Waiting for the first frame.
    Starting,
    Recording,
    Saving,
}
impl Phase {
    /// Something would be lost by closing now.
    pub fn live(self) -> bool {
        matches!(self, Phase::Starting | Phase::Recording | Phase::Saving)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Popover {
    Displays,
    Windows,
    Camera,
    Mic,
    Options,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Thumb {
    Display(u64),
    Window(u64),
}

/// What the windows of the recorder show.
pub struct State {
    pub phase: Phase,
    pub mode: Mode,
    pub displays: Vec<DisplayInfo>,
    pub windows: Vec<WindowInfo>,
    pub cameras: Vec<DeviceInfo>,
    pub mics: Vec<DeviceInfo>,
    /// `None` until the lists arrive.
    pub loaded: Option<Result<(), String>>,
    pub thumbs: HashMap<Thumb, egui::TextureHandle>,
    pub display: Option<u64>,
    pub window: Option<WindowInfo>,
    /// Display and the part of it, 0..1.
    pub region: Option<(u64, Rect)>,
    pub prefs: RecordPrefs,
    /// Not granted yet; the system must allow it before recording.
    pub missing: Vec<Permission>,
    /// Which one is open and the horizontal centre of the button that opened it, in global units.
    pub popover: Option<(Popover, f32)>,
    pub notice: Option<(Tone, String, Instant)>,
    /// Where the bar is, in global units.
    pub bar: Rect,
    /// Where it was told to go; the person moves it freely afterwards.
    pub bar_to: Option<Rect>,
    /// The recorded area and the display it is on, in global units.
    pub area: Rect,
    pub on_display: Rect,
    pub scale: f32,
    /// What is being recorded, whatever the choices say now.
    source: Option<Source>,
    pub status: RecordStatus,
    pub pen: Pen,
    /// "Discard?" is waiting for an answer.
    pub discarding: bool,
    pub shortcuts: crate::settings::Shortcuts,
    /// The take goes to a project that already exists.
    pub adding_to: Option<String>,
    /// Closing was asked for.
    closed: bool,
}

/// Shared by the windows and the threads.
pub struct Shared {
    state: Mutex<State>,
    pub platform: Arc<dyn Platform>,
    ctx: egui::Context,
    jobs: Sender<Job>,
    loads: Sender<Load>,
    events: Sender<Event>,
    meter: Mutex<Option<Box<dyn Meter>>>,
    project: Option<ProjectDir>,
    settings: Mutex<Settings>,
}
enum Load {
    Sources,
    Devices,
    /// Opens the chosen microphone, or closes it.
    Meter,
    /// The recorded window or display may have moved.
    Track(Source),
    End,
}

pub fn bar_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("takeo-bar")
}
fn panel_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("takeo-panel")
}
fn overlay_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("takeo-overlay")
}
fn chooser_id(display: u64) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("takeo-chooser", display))
}

impl Shared {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock()
    }
    /// Every window, and the root, which decides which windows exist.
    fn wake(&self) {
        self.ctx.request_repaint_of(egui::ViewportId::ROOT);
        for id in [bar_id(), panel_id(), overlay_id()] {
            self.ctx.request_repaint_of(id);
        }
    }
    fn send(&self, e: Event) {
        let _ = self.events.send(e);
        self.wake();
    }
    fn job(&self, j: Job) {
        // Only fails when the thread is gone, which `Recorder::logic` notices.
        let _ = self.jobs.send(j);
    }
    fn load(&self, l: Load) {
        let _ = self.loads.send(l);
    }
    fn set_phase(&self, p: Phase) {
        self.state().phase = p;
        self.wake();
    }
    fn set_status(&self, new: RecordStatus) {
        let mut s = self.state();
        // Said once, when it happens; the bar keeps a sign of it.
        let known = s.status.warnings.len().min(new.warnings.len());
        if let Some(w) = new.warnings.get(known..).and_then(|w| w.last()) {
            s.notice = Some((Tone::Warn, said(w), Instant::now()));
            self.ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        s.status = new;
        drop(s);
        self.ctx.request_repaint_of(bar_id());
    }
    fn notice(&self, tone: Tone, text: String) {
        self.state().notice = Some((tone, text, Instant::now()));
        self.wake();
    }
    fn back_to_setup(&self, notice: Option<(Tone, String)>) {
        {
            let mut s = self.state();
            s.phase = Phase::Setup;
            s.status = RecordStatus::default();
            s.discarding = false;
            s.pen.leave(&mut |_| {});
            s.notice = notice.map(|(a, b)| (a, b, Instant::now()));
        }
        self.load(Load::Meter);
        self.load(Load::Sources);
        self.wake();
    }

    pub fn close(&self) {
        self.state().closed = true;
        self.wake();
    }
    /// Everything that depends on what the system allows. Also where it does not ask: there the person may have
    /// turned the microphone or the camera off for every program.
    fn check_permissions(&self) {
        let granted = |p| self.platform.permission(p) == PermissionState::Granted;
        let missing: Vec<_> = [Permission::Screen, Permission::Camera, Permission::Microphone]
            .into_iter()
            .filter(|p| !granted(*p))
            .collect();
        let before = std::mem::replace(&mut self.state().missing, missing.clone());
        if before.contains(&Permission::Screen) && !missing.contains(&Permission::Screen) {
            self.load(Load::Sources);
        }
        if before.contains(&Permission::Microphone) && !missing.contains(&Permission::Microphone) {
            self.load(Load::Meter);
        }
        if before != missing {
            self.wake();
        }
    }

    pub fn choose(&self, mode: Mode, anchor: f32) {
        let mut s = self.state();
        s.mode = mode;
        s.notice = None;
        s.popover = match mode {
            Mode::Display if s.displays.len() > 1 => toggled(s.popover, Popover::Displays, anchor),
            Mode::Display => None,
            Mode::Window => toggled(s.popover, Popover::Windows, anchor),
            Mode::Area => {
                s.phase = Phase::Choosing;
                None
            }
        };
        let reload = s.popover.is_some();
        drop(s);
        if reload {
            self.load(Load::Sources);
        }
        self.wake();
    }
    pub fn popover(&self, p: Popover, anchor: f32) {
        {
            let mut s = self.state();
            s.popover = toggled(s.popover, p, anchor);
        }
        self.load(Load::Devices);
        self.wake();
    }
    fn close_popover(&self) {
        self.state().popover = None;
        self.wake();
    }
    /// After changing the microphone.
    fn devices_changed(&self) {
        self.load(Load::Meter);
        self.wake();
    }

    pub fn record(&self) {
        let mut s = self.state();
        if s.phase != Phase::Setup {
            return;
        }
        let source = match source(&s) {
            Ok(v) => v,
            Err(k) => {
                s.notice = Some((Tone::Warn, t(k).into(), Instant::now()));
                drop(s);
                return self.wake();
            }
        };
        let Some((area, display)) = place(&s, &source) else {
            drop(s);
            return self.notice(Tone::Warn, t(K::Gone).into());
        };
        (s.area, s.on_display, s.scale) = (area, display.bounds, display.scale);
        s.source = Some(source.clone());
        // A device that disappeared since the last time falls back to the system's.
        let device = |on: bool, id: &Option<String>, all: &[DeviceInfo]| {
            on.then(|| chosen(id, all).map(|d| d.id.clone())).flatten()
        };
        let req = Box::new(Request {
            source,
            fps: s.prefs.fps,
            camera: device(s.prefs.camera_on, &s.prefs.camera, &s.cameras),
            mic: device(s.prefs.mic_on, &s.prefs.mic, &s.mics),
            system_audio: s.prefs.system_audio,
            project: self.project.clone(),
            name: tf(K::Take, &[("when", &now())]),
            settings: self.settings.lock().clone(),
        });
        // Never without the voice in silence: a whole lesson would be lost. The list has the button that allows it.
        let blocked = [
            (Permission::Microphone, Popover::Mic, req.mic.is_some()),
            (Permission::Camera, Popover::Camera, req.camera.is_some()),
        ]
        .into_iter()
        .find(|(p, _, wanted)| *wanted && s.missing.contains(p));
        if let Some((p, list, _)) = blocked {
            s.popover = Some((list, s.bar.center().x));
            drop(s);
            return self.notice(Tone::Warn, explain(&CaptureError::Permission(p)));
        }
        let at = Instant::now() + Duration::from_secs(u64::from(s.prefs.countdown.min(10)));
        s.phase = Phase::Countdown { until: at };
        s.popover = None;
        s.notice = None;
        s.status = RecordStatus::default();
        drop(s);
        // The recording opens the microphone itself.
        *self.meter.lock() = None;
        self.job(Job::Start { req, at });
        self.wake();
    }
    pub fn stop(&self) {
        {
            let mut s = self.state();
            if s.phase == Phase::Recording {
                s.phase = Phase::Saving;
                // The worker closes the drawing in the recording; here only the screen is cleaned.
                s.pen.leave(&mut |_| {});
            }
        }
        self.job(Job::Stop);
        self.wake();
    }
    pub fn discard(&self) {
        self.job(Job::Discard);
        self.wake();
    }
    pub fn pause(&self) {
        let paused = {
            let mut s = self.state();
            if s.phase != Phase::Recording {
                return;
            }
            // The answer comes with the next status; the button must not wait for it.
            s.status.paused = !s.status.paused;
            s.status.paused
        };
        self.job(if paused { Job::Pause } else { Job::Resume });
        self.wake();
    }
    pub fn mark(&self) {
        if self.state().phase == Phase::Recording {
            self.job(Job::Mark);
            self.notice(Tone::Good, t(K::Marked).into());
        }
    }
    /// Everything the pen does also goes to the recording.
    pub fn pen(&self, f: impl FnOnce(&mut Pen, ink::Send)) {
        let mut s = self.state();
        if s.phase != Phase::Recording {
            return;
        }
        f(&mut s.pen, &mut |e| self.job(Job::Draw(e)));
        drop(s);
        self.wake();
    }
    /// While the hand moves only the drawing repaints; the other windows have nothing new to show.
    fn pen_quiet(&self, f: impl FnOnce(&mut Pen, ink::Send)) {
        f(&mut self.state().pen, &mut |e| self.job(Job::Draw(e)));
    }
    pub fn toggle_pen(&self) {
        self.pen(|p, send| if p.drawing { p.rest(send) } else { p.start() });
    }
    pub fn toggle_board(&self) {
        self.pen(|p, send| {
            if p.board.is_some() {
                p.leave(send)
            } else {
                p.set_board(Some(BoardStyle::White), send)
            }
        });
    }
}

fn toggled(now: Option<(Popover, f32)>, p: Popover, anchor: f32) -> Option<(Popover, f32)> {
    (now.map(|n| n.0) != Some(p)).then_some((p, anchor))
}
/// The device with this id, or the system's.
fn chosen<'a>(id: &Option<String>, all: &'a [DeviceInfo]) -> Option<&'a DeviceInfo> {
    all.iter()
        .find(|d| Some(&d.id) == id.as_ref())
        .or_else(|| all.iter().find(|d| d.default))
        .or_else(|| all.first())
}
fn source(s: &State) -> Result<Source, K> {
    match s.mode {
        Mode::Display => Ok(Source::Display(shown_display(s).ok_or(K::NoDisplay)?.id)),
        Mode::Window => Ok(Source::Window(s.window.as_ref().ok_or(K::ChooseWindow)?.id)),
        Mode::Area => {
            let (display, rect) = s.region.ok_or(K::ChooseArea)?;
            Ok(Source::Region { display, rect })
        }
    }
}
fn shown_display(s: &State) -> Option<&DisplayInfo> {
    s.displays
        .iter()
        .find(|d| Some(d.id) == s.display)
        .or_else(|| s.displays.iter().find(|d| d.primary))
        .or_else(|| s.displays.first())
}
/// The recorded area on the desktop, and the display where most of it is.
fn place<'a>(s: &'a State, source: &Source) -> Option<(Rect, &'a DisplayInfo)> {
    match source {
        Source::Display(id) => s.displays.iter().find(|d| d.id == *id).map(|d| (d.bounds, d)),
        Source::Region { display, rect } => s
            .displays
            .iter()
            .find(|d| d.id == *display)
            .map(|d| (d.bounds.sub(*rect), d)),
        Source::Window(id) => {
            let w = s.windows.iter().chain(&s.window).find(|w| w.id == *id)?;
            let on = s
                .displays
                .iter()
                .find(|d| d.bounds.contains(w.bounds.center()))
                .or_else(|| s.displays.first())?;
            Some((w.bounds, on))
        }
    }
}
fn now() -> String {
    let n = chrono::Local::now();
    match crate::i18n::lang() {
        crate::i18n::Lang::PtBr => n.format("%d-%m-%Y %Hh%M").to_string(),
        crate::i18n::Lang::En => n.format("%Y-%m-%d %H.%M").to_string(),
    }
}

/// Answers what the windows need to know about the computer.
fn loader(sh: &Arc<Shared>, rx: &Receiver<Load>) {
    while let Ok(first) = rx.recv() {
        // Several requests of the same kind while the last one was being answered are one.
        let mut all = vec![first];
        all.extend(rx.try_iter());
        if all.iter().any(|l| matches!(l, Load::End)) {
            return;
        }
        let has = |f: fn(&Load) -> bool| all.iter().any(f);
        if has(|l| matches!(l, Load::Devices)) {
            let (cams, mics) = (sh.platform.cameras(), sh.platform.microphones());
            for e in [cams.as_ref().err(), mics.as_ref().err()].into_iter().flatten() {
                tracing::warn!("devices: {e}");
            }
            let mut s = sh.state();
            s.cameras = cams.unwrap_or_default();
            s.mics = mics.unwrap_or_default();
            drop(s);
            sh.wake();
        }
        if has(|l| matches!(l, Load::Meter)) {
            let mic = {
                let s = sh.state();
                let on =
                    s.phase == Phase::Setup && s.prefs.mic_on && !s.missing.contains(&Permission::Microphone);
                on.then(|| chosen(&s.prefs.mic, &s.mics).cloned()).flatten()
            };
            // The old one is released first: some devices accept only one listener.
            *sh.meter.lock() = None;
            let new = mic.and_then(|m| sh.platform.listen(&m));
            if sh.state().phase == Phase::Setup {
                *sh.meter.lock() = new;
            }
            sh.wake();
        }
        if has(|l| matches!(l, Load::Sources)) {
            sources(sh);
        }
        if let Some(Load::Track(source)) = all.iter().rev().find(|l| matches!(l, Load::Track(_))) {
            track(sh, source);
        }
    }
}
/// The drawing is relative to the recorded area, which moves with its window or its display.
fn track(sh: &Arc<Shared>, source: &Source) {
    let window = match source {
        Source::Window(id) => {
            let all = sh.platform.windows().unwrap_or_default();
            let Some(w) = all.into_iter().find(|w| w.id == *id) else {
                return;
            };
            Some(w)
        }
        _ => None,
    };
    let displays = sh.platform.displays().unwrap_or_default();
    let mut s = sh.state();
    if s.phase != Phase::Recording || displays.is_empty() {
        return;
    }
    s.displays = displays;
    s.window = window.or(s.window.take());
    let Some((mut area, d)) = place(&s, source) else {
        return;
    };
    let (on, scale) = (d.bounds, d.scale);
    if cfg!(target_os = "macos") && matches!(source, Source::Region { .. }) {
        // There the capture keeps the size of the region when the resolution changes.
        let from = (s.area.x - s.on_display.x, s.area.y - s.on_display.y);
        area = Rect::new(on.x + from.0, on.y + from.1, s.area.w, s.area.h);
    }
    if (s.area, s.on_display, s.scale) != (area, on, scale) {
        (s.area, s.on_display, s.scale) = (area, on, scale);
        drop(s);
        sh.wake();
    }
}
fn sources(sh: &Arc<Shared>) {
    let (displays, windows) = (sh.platform.displays(), sh.platform.windows());
    let wanted: Vec<Thumb> = {
        let mut s = sh.state();
        s.loaded = Some(match (&displays, &windows) {
            (Err(e), _) | (_, Err(e)) => Err(explain(e)),
            _ => Ok(()),
        });
        // Without the permission the bar already asks for it.
        if let (Some(Err(e)), false) = (&s.loaded, s.missing.contains(&Permission::Screen)) {
            s.notice = Some((Tone::Bad, e.clone(), Instant::now()));
        }
        s.displays = displays.unwrap_or_default();
        s.windows = windows.unwrap_or_default();
        if let Some(id) = s.window.as_ref().map(|w| w.id) {
            // Closed since it was chosen; or moved.
            s.window = s.windows.iter().find(|w| w.id == id).cloned();
        }
        if s.bar == Rect::default() {
            if let Some(d) = shown_display(&s) {
                let r = bar::home(d.bounds, place::units_of(d.scale));
                (s.bar, s.bar_to) = (r, Some(r));
            }
        }
        match s.popover.map(|p| p.0) {
            Some(Popover::Displays) => s.displays.iter().map(|d| Thumb::Display(d.id)).collect(),
            Some(Popover::Windows) => s.windows.iter().map(|w| Thumb::Window(w.id)).collect(),
            _ => vec![],
        }
    };
    sh.wake();
    for id in wanted {
        let src = match id {
            Thumb::Display(d) => Source::Display(d),
            Thumb::Window(w) => Source::Window(w),
        };
        match sh.platform.thumbnail(&src, 480) {
            Ok((w, h, px)) if px.len() == w as usize * h as usize * 4 => {
                let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
                let tex = sh
                    .ctx
                    .load_texture(format!("{id:?}"), img, egui::TextureOptions::LINEAR);
                sh.state().thumbs.insert(id, tex);
                sh.ctx.request_repaint_of(panel_id());
            }
            r => tracing::debug!("thumbnail of {id:?}: {:?}", r.err()),
        }
        if sh.state().popover.is_none() {
            break;
        }
    }
}

/// How the recorder ended.
pub enum Outcome {
    Closed,
    Finished {
        dir: ProjectDir,
        project: Box<Project>,
        note: Option<String>,
    },
    /// Nothing was lost, but it is only files in this folder.
    Failed {
        dir: Option<ProjectDir>,
        why: String,
    },
}

/// The side of the main window: which windows exist, and what comes out in the end.
pub struct Recorder {
    pub shared: Arc<Shared>,
    events: Receiver<Event>,
    worker: Option<std::thread::JoinHandle<()>>,
    checked: Option<Instant>,
    tracked: Instant,
    was_drawing: bool,
    front: Option<crate::focus::Front>,
    _everywhere: crate::spaces::Everywhere,
}
impl Recorder {
    pub fn open(
        ctx: &egui::Context,
        platform: Arc<dyn Platform>,
        settings: &Settings,
        project: Option<(ProjectDir, String)>,
    ) -> Self {
        let (jobs, jobs_rx) = unbounded();
        let (loads, loads_rx) = unbounded();
        let (events_tx, events) = unbounded();
        let (dir, name) = project.unzip();
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new(settings, name)),
            platform,
            ctx: ctx.clone(),
            jobs,
            loads,
            events: events_tx,
            meter: Mutex::default(),
            project: dir,
            settings: Mutex::new(settings.clone()),
        });
        let worker = spawn("takeo-record", {
            // The threads end when the recorder closes its side of the channels.
            let sh = shared.clone();
            move || worker::run(&sh, &jobs_rx)
        });
        spawn("takeo-loader", {
            let sh = shared.clone();
            move || loader(&sh, &loads_rx)
        });
        shared.check_permissions();
        shared.load(Load::Devices);
        shared.load(Load::Sources);
        shared.load(Load::Meter);
        Self {
            shared,
            events,
            worker,
            checked: None,
            tracked: Instant::now(),
            was_drawing: false,
            front: None,
            _everywhere: crate::spaces::Everywhere::enter(),
        }
    }
    pub fn phase(&self) -> Phase {
        self.shared.state().phase
    }
    pub fn action(&self, a: Action) {
        let sh = &self.shared;
        let phase = self.phase();
        match (a, phase) {
            (Action::Record, Phase::Setup) => sh.record(),
            (Action::Record, _) => sh.stop(),
            (Action::Pause, _) => sh.pause(),
            (Action::Mark, _) => sh.mark(),
            (Action::Pen, _) => sh.toggle_pen(),
            (Action::Board, _) => sh.toggle_board(),
            (Action::Clear, _) => sh.pen(|p, s| p.clear(s)),
            (Action::Leave, Phase::Choosing) => sh.set_phase(Phase::Setup),
            (Action::Leave, Phase::Countdown { .. }) => sh.discard(),
            (Action::Leave, _) => {
                sh.job(Job::Press);
                sh.pen(|p, s| p.leave(s))
            }
        }
    }
    /// Escape is ours now.
    pub fn wants_escape(&self) -> bool {
        let s = self.shared.state();
        s.pen.drawing || matches!(s.phase, Phase::Choosing | Phase::Countdown { .. })
    }
    /// Runs also while the main window is hidden. Copies what was chosen back to the settings.
    pub fn logic(&mut self, ctx: &egui::Context, settings: &mut Settings) -> Option<Outcome> {
        let (phase, closed, drawing, tracks) = {
            let s = self.shared.state();
            settings.record = s.prefs.clone();
            // A window is followed closely, but only while something is drawn on it.
            let tracks = match &s.source {
                Some(Source::Window(_)) if !s.pen.drawing && !s.pen.visible() => None,
                Some(w @ Source::Window(_)) => Some((w.clone(), Duration::from_millis(300))),
                other => other.clone().map(|d| (d, Duration::from_secs(1))),
            };
            (s.phase, s.closed, s.pen.drawing, tracks)
        };
        if let Ok(e) = self.events.try_recv() {
            return Some(match e {
                Event::Finished { dir, project, note } => Outcome::Finished { dir, project, note },
                Event::Failed { dir, why } => Outcome::Failed { dir: Some(dir), why },
            });
        }
        if phase.live() && self.worker.as_ref().is_none_or(|w| w.is_finished()) {
            return Some(Outcome::Failed {
                dir: None,
                why: t(K::Crashed).into(),
            });
        }
        if closed && !phase.live() {
            return Some(Outcome::Closed);
        }
        if drawing != self.was_drawing {
            self.was_drawing = drawing;
            if drawing {
                ctx.send_viewport_cmd_to(overlay_id(), egui::ViewportCommand::Focus);
            } else if let Some(f) = self.front.take() {
                crate::focus::restore(&f);
            }
        }
        match phase {
            Phase::Setup => {
                if self.checked.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
                    self.checked = Some(Instant::now());
                    self.shared.check_permissions();
                    if self
                        .shared
                        .state()
                        .popover
                        .is_some_and(|p| p.0 == Popover::Windows)
                    {
                        self.shared.load(Load::Sources);
                    }
                }
                ctx.request_repaint_after(Duration::from_millis(1100));
            }
            Phase::Recording => {
                if !drawing {
                    self.front = crate::focus::current().or(self.front.take());
                }
                if let Some((source, every)) = tracks {
                    if self.tracked.elapsed() > every {
                        self.tracked = Instant::now();
                        self.shared.load(Load::Track(source));
                    }
                }
                ctx.request_repaint_after(Duration::from_millis(400));
            }
            _ => {}
        }
        None
    }
    /// Declares the windows. A window that is not declared in a pass of the main window closes.
    pub fn show(&self, ctx: &egui::Context) {
        let sh = &self.shared;
        let (phase, popover, displays, ready, notice) = {
            let s = sh.state();
            let d: Vec<DisplayInfo> = if s.phase == Phase::Choosing {
                s.displays.clone()
            } else {
                vec![]
            };
            let notice = s.current_notice().is_some();
            (s.phase, s.popover, d, s.loaded.is_some(), notice)
        };
        // Until the displays are known there is no right place for the bar.
        if ready {
            bar::place_without_displays(ctx, &mut sh.state());
            bar::show(ctx, sh);
        }
        match (phase, popover) {
            (Phase::Setup, Some((p, _))) => panel::show(ctx, sh, p),
            (Phase::Setup | Phase::Recording, _) if notice => panel::show_notice(ctx, sh),
            _ => {}
        }
        for d in displays {
            overlay::show_chooser(ctx, sh, d);
        }
        if matches!(
            phase,
            Phase::Countdown { .. } | Phase::Starting | Phase::Recording
        ) {
            overlay::show(ctx, sh);
        }
        if ready {
            insist(ctx, bar_id());
        }
        // From here, because a window that is on another desktop is not drawn.
        crate::spaces::join(t(K::WindowTitle));
    }
}
/// A new window is only created in a pass that draws, and a main window that is hidden, or covered by the program that
/// is going to be recorded, does not draw: without asking for it, nothing at all would be on the screen.
fn insist(ctx: &egui::Context, id: egui::ViewportId) {
    if !ctx.embed_viewports() && !ctx.input(|i| i.raw.viewports.contains_key(&id)) {
        let root = egui::ViewportId::ROOT;
        ctx.send_viewport_cmd_to(root, egui::ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_of(root);
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        // The threads hold the shared state, which holds the channels: they have to be told to end.
        self.shared.job(Job::End);
        self.shared.load(Load::End);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}
fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> Option<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(f)
        .inspect_err(|e| tracing::error!("{name}: {e}"))
        .ok()
}

/// Time to read a line. An error stays until something else happens.
const NOTICE: Duration = Duration::from_secs(5);

impl State {
    pub fn current_notice(&self) -> Option<(Tone, &str)> {
        self.notice
            .as_ref()
            .filter(|(tone, _, at)| *tone == Tone::Bad || at.elapsed() < NOTICE)
            .map(|(tone, text, _)| (*tone, text.as_str()))
    }
    pub fn new(settings: &Settings, adding_to: Option<String>) -> Self {
        Self {
            phase: Phase::Setup,
            mode: Mode::Display,
            displays: vec![],
            windows: vec![],
            cameras: vec![],
            mics: vec![],
            loaded: None,
            thumbs: HashMap::new(),
            display: None,
            window: None,
            region: None,
            prefs: settings.record.clone(),
            missing: vec![],
            popover: None,
            notice: None,
            bar: Rect::default(),
            bar_to: None,
            area: Rect::default(),
            on_display: Rect::default(),
            scale: 1.0,
            source: None,
            status: RecordStatus::default(),
            pen: Pen::default(),
            discarding: false,
            shortcuts: settings.shortcuts.clone(),
            adding_to,
            closed: false,
        }
    }
}
