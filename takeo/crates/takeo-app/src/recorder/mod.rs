//! From choosing what to record to a finished take: the card with every choice, the floating controls, the image of
//! the person, countdown, pen, whiteboard.
//!
//! The main window hides and small windows take its place, each one a deferred viewport that repaints alone. They
//! share [`State`] and talk to three threads: `worker` owns the recording, `camera` owns the camera before it, and
//! `loader` asks the system for lists, pictures and levels. Nothing that takes time runs where the windows are drawn.

mod bar;
mod camera;
mod clean;
pub mod hotkeys;
pub mod ink;
pub mod level;
mod notice;
mod overlay;
mod panel;
mod place;
mod remind;
mod setup;
mod signs;
pub mod sound;
#[cfg(test)]
mod tests;
mod trial;
pub mod worker;

pub use bar::clock;
pub use camera::FaceSize;
pub use place::Spot;
pub use remind::{remind_me, Reminder};

use crate::platform::{Meter, Platform};
use crate::said::sentence;
use crate::settings::{RecordPrefs, Settings};
use crate::widgets::Tone;
use camera::{Look, Order};
use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender};
use hotkeys::Action;
use ink::Pen;
use parking_lot::{Mutex, MutexGuard};
use place::Floating;
use remind::Reminders;
use serde::{Deserialize, Serialize};
use setup::Aside;
use signs::Part;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::watch::Watch;
use takeo_capture::{
    CameraView, CaptureError, DeviceInfo, DisplayInfo, Level, Missing, Parts, Permission, PermissionState,
    RecordStatus, Source, WindowInfo,
};
use takeo_core::geom::{Rect, Vec2};
use takeo_core::ink::BoardStyle;
use takeo_core::model::Project;
use takeo_engine::ProjectDir;
use trial::{Chime, Trial};
use worker::{Devices, Event, Job, Request};

crate::messages! {
    WindowTitle: "Gravador do Takeo", "Takeo recorder";
    Take: "Gravação {when}", "Recording {when}";
    NeedScreen: "Libere a gravação da tela para continuar.", "Allow screen recording to continue.";
    NeedCamera: "Libere o uso da câmera para gravar com ela.", "Allow the camera to record with it.";
    NeedMic: "Libere o microfone para gravar a sua voz.", "Allow the microphone to record your voice.";
    NeedInput: "Libere o monitoramento de entrada para gravar os cliques e atalhos.", "Allow input monitoring to record clicks and shortcuts.";
    Gone: "A janela ou a tela escolhida não está mais aberta. Escolha outra.", "The window or display you chose is no longer open. Choose another.";
    NotStarted: "A gravação não começou. {why}", "The recording did not start. {why}";
    Wait: "Um instante: ainda estou procurando a câmera e o microfone.", "One moment: I am still looking for the camera and the microphone.";
    ChooseWindow: "Escolha uma janela.", "Choose a window.";
    ChooseArea: "Escolha uma área da tela.", "Choose an area of the screen.";
    NoDisplay: "Nenhuma tela foi encontrada.", "No display was found.";
    Marked: "Zoom marcado aqui", "Zoom marked here";
    Instead: "Gravando com {names}, no lugar do que foi desconectado.", "Recording with {names}, in place of what was unplugged.";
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
        CaptureError::Device(why) => tf(K::NotStarted, &[("why", &sentence(why))]),
        CaptureError::Backend(s) => sentence(s),
        CaptureError::Io(e) => sentence(e),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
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
    /// Throwing the recording away, to start over or to give up.
    Clearing,
}
impl Phase {
    /// Something would be lost by closing now.
    pub fn live(self) -> bool {
        matches!(
            self,
            Phase::Starting | Phase::Recording | Phase::Saving | Phase::Clearing
        )
    }
}
/// What takes the place of the choices on the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Displays,
    Windows,
    Options,
}
/// What only happens after a second click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Discard,
    Restart,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Thumb {
    Display(u64),
    Window(u64),
}

/// What the windows of the recorder show.
pub struct State {
    pub phase: Phase,
    pub page: Option<Page>,
    pub displays: Vec<DisplayInfo>,
    pub windows: Vec<WindowInfo>,
    pub cameras: Vec<DeviceInfo>,
    pub mics: Vec<DeviceInfo>,
    /// Those two arrived. Until then, empty does not mean that there is none.
    pub listed: bool,
    /// The same for the displays and the windows.
    pub loaded: Option<Result<(), String>>,
    pub thumbs: HashMap<Thumb, egui::TextureHandle>,
    /// What is going to be recorded, as it was a moment ago.
    pub picture: Option<(Source, egui::TextureHandle)>,
    /// The longer side it has on the card, in pixels.
    pub picture_side: u32,
    /// The chosen one, while it is open.
    pub window: Option<WindowInfo>,
    pub prefs: RecordPrefs,
    /// Not granted yet; the system must allow it before recording.
    pub missing: Vec<Permission>,
    pub notice: Option<(Tone, String, Instant)>,
    pub look: Look,
    /// The sound of the computer cannot be heard.
    pub deaf: bool,
    pub trial: Option<Trial>,
    pub chime: Option<Chime>,
    pub aside: Aside,
    pub card: Floating,
    pub bar: Floating,
    /// The image of the person.
    pub face: Floating,
    pub face_hidden: bool,
    /// The recorded area and the display it is on, in global units.
    pub area: Rect,
    pub on_display: Rect,
    pub scale: f32,
    /// What is being recorded, whatever the choices say now.
    source: Option<Source>,
    pub devices: Devices,
    pub parts: Parts,
    /// On the card, only what is missing from the choices.
    pub status: RecordStatus,
    /// Of the card, and the microphone that it heard last.
    watched: (Watch, Option<String>),
    pub reminders: Reminders,
    /// A window of ours was pressed, and the program being presented needs its keyboard. It waits for the hand.
    give_back: bool,
    pub pen: Pen,
    pub asking: Option<Ask>,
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
    orders: Sender<Order>,
    events: Sender<Event>,
    /// The microphone that is open and what it hears.
    meter: Mutex<Option<(String, Box<dyn Meter>)>>,
    system: Mutex<Option<Box<dyn Level>>>,
    view: CameraView,
    /// The picture of the camera that was drawn last, and its number.
    texture: Mutex<Option<(u64, egui::TextureHandle)>>,
    project: Option<ProjectDir>,
    settings: Mutex<Settings>,
    /// The windows that exist: those of the last pass that declared them.
    windows: Mutex<Vec<egui::ViewportId>>,
    /// The controls were asked to be drawn, and were not yet.
    controls_wait: AtomicBool,
}
#[derive(PartialEq)]
enum Load {
    Sources,
    /// While recording: the card asks for them by itself.
    Devices,
    /// What is going to be recorded was changed.
    Picture,
    /// Opens the chosen microphone and the sound of the computer, or closes them.
    Sound,
    /// The recorded window or display may have moved.
    Track(Source),
    End,
}

fn card_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("takeo-card")
}
fn bar_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("takeo-bar")
}
fn face_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("takeo-face")
}
fn overlay_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("takeo-overlay")
}
fn notice_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("takeo-notice")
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
        self.controls_wait.store(true, Relaxed);
        for id in &*self.windows.lock() {
            self.ctx.request_repaint_of(*id);
        }
    }
    /// Draws one of the windows again, if it exists. For any other, egui makes one up: it opens empty, with a frame, over
    /// the lesson.
    fn repaint(&self, id: egui::ViewportId) {
        // Held while asking, so that it is not closed in the meantime.
        let windows = self.windows.lock();
        if windows.contains(&id) {
            if id == bar_id() {
                self.controls_wait.store(true, Relaxed);
            }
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
    fn order(&self, o: Order) {
        let _ = self.orders.send(o);
    }
    /// The hand on a window of ours, or on a part of one, that is `full`. What it presses there is not of the lesson,
    /// and the system gives the keyboard to the window that is pressed, on a button or not: the arrows of a slide show
    /// would stop working.
    fn touched(&self, ui: &egui::Ui, full: egui::Rect) {
        let (pressed, released) = ui.input(|i| (i.pointer.any_pressed(), i.pointer.any_released()));
        if pressed && ui.rect_contains_pointer(full) {
            self.job(Job::Press);
        }
        if released {
            self.give_back();
        }
    }
    fn give_back(&self) {
        self.state().give_back = true;
        self.wake();
    }
    fn set_phase(&self, p: Phase) {
        self.state().phase = p;
        if p == Phase::Setup {
            self.load(Load::Picture);
        }
        self.wake();
    }
    fn set_status(&self, new: RecordStatus) {
        let mut s = self.state();
        // Said once, when it happens; the bar keeps a sign of it.
        let known = s.status.warnings.len().min(new.warnings.len());
        if let Some(w) = new.warnings.get(known..).and_then(|w| w.last()) {
            s.notice = Some((Tone::Warn, sentence(w), Instant::now()));
            self.ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        let before = (s.parts, s.reminder());
        s.take_status(new);
        let same = before == (s.parts, s.reminder());
        drop(s);
        if same {
            self.repaint(bar_id());
        } else {
            self.wake();
        }
    }
    fn notice(&self, tone: Tone, text: String) {
        self.state().notice = Some((tone, text, Instant::now()));
        self.wake();
    }
    fn back_to_setup(&self, notice: Option<(Tone, String)>) {
        {
            let mut s = self.state();
            s.clean();
            s.phase = Phase::Setup;
            let s = &mut *s;
            s.card.again(&s.displays);
            if place::display_at(&s.displays, s.card.at).is_none() {
                // Its display was unplugged while it was closed.
                s.card = s.card_home().unwrap_or(s.card);
            }
            s.notice = notice.map(|(a, b)| (a, b, Instant::now()));
        }
        self.load(Load::Sources);
        self.load(Load::Sound);
        self.look_again();
    }

    /// While recording it does nothing, and is not remembered for later: starting over would close the recorder.
    pub fn close(&self) {
        let mut s = self.state();
        s.closed = !s.phase.live();
        drop(s);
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
        let before = {
            let mut s = self.state();
            if missing.len() < s.missing.len() {
                // It was given: the card comes back to the front.
                s.aside = Aside::No;
            }
            std::mem::replace(&mut s.missing, missing.clone())
        };
        if before == missing {
            return;
        }
        if before.contains(&Permission::Screen) && !missing.contains(&Permission::Screen) {
            self.load(Load::Sources);
        }
        self.load(Load::Sound);
        self.look_again();
    }

    /// A display, a window or an area. Goes on to ask which one when that is still to be said.
    pub fn choose(&self, mode: Mode) {
        let open = {
            let mut s = self.state();
            s.prefs.mode = mode;
            s.notice = None;
            source(&s).is_err() && !s.missing.contains(&Permission::Screen)
        };
        match mode {
            Mode::Window if open => self.open(Some(Page::Windows)),
            Mode::Area if open => self.mark_area(),
            _ => self.load(Load::Picture),
        }
        self.wake();
    }
    /// The displays are covered, for an area to be dragged on one of them.
    pub fn mark_area(&self) {
        if self.state().displays.is_empty() {
            return self.notice(Tone::Warn, t(K::NoDisplay).into());
        }
        self.set_phase(Phase::Choosing);
    }
    /// Opens a page of the card, or goes back to the choices.
    pub fn open(&self, page: Option<Page>) {
        self.state().page = page;
        self.load(Load::Sources);
        self.wake();
    }
    /// After changing what is heard. What was being tested is no longer the same.
    fn sound_changed(&self) {
        {
            let mut s = self.state();
            (s.trial, s.chime, s.deaf) = (None, None, false);
        }
        self.load(Load::Sound);
        self.wake();
    }

    pub fn record(&self) {
        let req = {
            let mut s = self.state();
            if s.phase != Phase::Setup {
                return;
            }
            let settings = self.settings.lock().clone();
            match s.request(self.project.clone(), settings) {
                Ok(req) => Ok((Box::new(req), s.count_down())),
                Err(why) => {
                    // The button that solves it is among the choices, and may be behind other windows.
                    (s.page, s.aside) = (None, Aside::No);
                    Err(why)
                }
            }
        };
        match req {
            Ok((req, at)) => self.job(Job::Start { req, at }),
            Err(why) => return self.notice(Tone::Warn, why),
        }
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
    /// The recording, or a countdown.
    pub fn discard(&self) {
        // The choices come back, and Windows only lets them have the keyboard if it is still ours.
        self.state().give_back = false;
        self.throw(Job::Discard);
    }
    /// The same recording from zero, with the countdown.
    pub fn restart(&self) {
        self.throw(Job::Restart);
    }
    fn throw(&self, j: Job) {
        {
            let mut s = self.state();
            s.asking = None;
            if s.phase == Phase::Recording {
                s.phase = Phase::Clearing;
                s.pen.leave(&mut |_| {});
            }
        }
        self.job(j);
        self.wake();
    }
    /// Shows the question where the controls are.
    pub fn ask(&self, a: Ask) {
        let mut s = self.state();
        if s.phase == Phase::Recording {
            s.asking = Some(a);
            drop(s);
            self.wake();
        }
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
    /// Escape: what is open on the screen, one thing at a time.
    fn leave(&self) {
        let asked = self.state().asking.take().is_some();
        if asked {
            self.wake();
        } else {
            self.pen(|p, s| p.leave(s));
        }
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

impl State {
    /// What was chosen, ready to be recorded, or why it cannot be. Says also where the small windows go.
    fn request(&mut self, project: Option<ProjectDir>, settings: Settings) -> Result<Request, String> {
        let needs = |p| explain(&CaptureError::Permission(p));
        if self.missing.contains(&Permission::Screen) {
            return Err(needs(Permission::Screen));
        }
        // The shortcut that opens the recorder also starts it, and may be pressed twice: what is on would be left out.
        if !self.listed && (self.prefs.camera_on || self.prefs.mic_on) {
            return Err(t(K::Wait).into());
        }
        let source = source(self).map_err(|k| t(k).to_owned())?;
        let (area, on) = place(self, &source)
            .map(|(area, d)| (area, d.clone()))
            .ok_or_else(|| t(K::Gone).to_owned())?;
        // A device that disappeared since the last time falls back to the system's.
        let device = |on: bool, id: &Option<String>, all: &[DeviceInfo]| {
            on.then(|| chosen(id, all).map(|d| d.id.clone())).flatten()
        };
        let devices = Devices {
            camera: device(self.prefs.camera_on, &self.prefs.camera, &self.cameras),
            mic: device(self.prefs.mic_on, &self.prefs.mic, &self.mics),
            system: self.prefs.system_audio,
        };
        // Never without the voice in silence: a whole lesson would be lost. The card has the button that allows it.
        for (p, wanted) in [
            (Permission::Microphone, devices.mic.is_some()),
            (Permission::Camera, devices.camera.is_some()),
        ] {
            if wanted && self.missing.contains(&p) {
                return Err(needs(p));
            }
        }
        // Who was without them because none was connected is asked again when it is so again.
        self.prefs.no_mic_is_fine &= devices.mic.is_none();
        self.prefs.no_camera_is_fine &= devices.camera.is_none();
        (self.area, self.on_display, self.scale) = (area, on.bounds, on.scale);
        self.source = Some(source.clone());
        self.devices = devices.clone();
        self.face_hidden = false;
        let k = place::units_of(on.scale);
        let bar = self.prefs.bar_at;
        let bar = bar.and_then(|s| s.on(&self.displays, &on, bar::SIZE));
        let bar = bar.unwrap_or_else(|| bar::home(on.bounds, k));
        let side = self.prefs.face_size.points();
        let face = self.prefs.face_at;
        let face = face.and_then(|s| s.on(&self.displays, &on, egui::Vec2::splat(side)));
        let face = face.unwrap_or_else(|| camera::home(on.bounds, side * k, k));
        self.bar = Floating::new(bar, k);
        self.face = Floating::new(self.beside_bar(face), k);
        Ok(Request {
            source,
            fps: self.prefs.fps,
            devices,
            remind: self.prefs.remind,
            project,
            settings,
        })
    }
    /// Of the take that was, nothing is left: time, warnings, drawing, a question or an answer.
    fn clean(&mut self) {
        self.status = RecordStatus::default();
        (self.asking, self.notice) = (None, None);
        (self.reminders, self.watched) = Default::default();
        self.pen.leave(&mut |_| {});
    }
    /// Starts it, and says when it ends.
    fn count_down(&mut self) -> Instant {
        // Nothing is measured while it counts, and what was wrong still is.
        let missing = std::mem::take(&mut self.status.missing);
        self.clean();
        self.status.missing = missing;
        (self.page, self.trial, self.chime, self.aside) = (None, None, None, Aside::No);
        self.parts = Parts {
            camera: self.devices.camera.is_some(),
            mic: self.devices.mic.is_some(),
            system: self.devices.system,
        };
        let at = Instant::now() + Duration::from_secs(u64::from(self.prefs.countdown.min(10)));
        self.phase = Phase::Countdown { until: at };
        at
    }
    /// The same recording again. What was unplugged in the meantime has another in its place, as on the card, which would
    /// show which one. When there is no other it does not begin, and says why: never without the voice in silence.
    fn count_down_again(&mut self) -> Instant {
        let ours = &mut self.devices;
        let others: Vec<(Part, String)> = [
            (Part::Camera, &mut ours.camera, &self.cameras),
            (Part::Mic, &mut ours.mic, &self.mics),
        ]
        .into_iter()
        .filter_map(|(part, id, all)| {
            let other = chosen(id, all).filter(|d| id.as_ref().is_some_and(|id| *id != d.id))?;
            *id = Some(other.id.clone());
            Some((part, other.name.clone()))
        })
        .collect();
        // What was wrong with the old one says nothing of this one.
        let same = |m: &Missing| others.iter().all(|o| o.0 != Part::of(*m));
        self.status.missing.retain(same);
        let at = self.count_down();
        if !others.is_empty() {
            let names: Vec<_> = others.into_iter().map(|o| o.1).collect();
            let text = tf(K::Instead, &[("names", &names.join(", "))]);
            // It is read after the countdown.
            self.notice = Some((Tone::Warn, text, at));
        }
        at
    }
}

/// The device with this id, or the system's.
fn chosen<'a>(id: &Option<String>, all: &'a [DeviceInfo]) -> Option<&'a DeviceInfo> {
    all.iter()
        .find(|d| Some(&d.id) == id.as_ref())
        .or_else(|| all.iter().find(|d| d.default))
        .or_else(|| all.first())
}
fn source(s: &State) -> Result<Source, K> {
    match s.prefs.mode {
        Mode::Display => Ok(Source::Display(shown_display(s).ok_or(K::NoDisplay)?.id)),
        Mode::Window => Ok(Source::Window(s.window.as_ref().ok_or(K::ChooseWindow)?.id)),
        Mode::Area => {
            let there = |r: &(u64, Rect)| s.displays.iter().any(|d| d.id == r.0);
            let (display, rect) = s.prefs.region.filter(there).ok_or(K::ChooseArea)?;
            Ok(Source::Region { display, rect })
        }
    }
}
fn shown_display(s: &State) -> Option<&DisplayInfo> {
    s.displays
        .iter()
        .find(|d| Some(d.id) == s.prefs.display)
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
            let on = place::display_at(&s.displays, w.bounds).or_else(|| s.displays.first())?;
            Some((w.bounds, on))
        }
    }
}
/// The name of a project that begins now.
fn take_name() -> String {
    let n = chrono::Local::now();
    let when = match crate::i18n::lang() {
        crate::i18n::Lang::PtBr => n.format("%d-%m-%Y %Hh%M"),
        crate::i18n::Lang::En => n.format("%Y-%m-%d %H.%M"),
    };
    tf(K::Take, &[("when", &when)])
}

/// While the card is open, what is plugged in, opened or moved appears by itself.
const LISTS: Duration = Duration::from_secs(2);
/// A picture a second is enough to recognise the right window, and costs little.
const PICTURE: Duration = Duration::from_secs(1);

/// Answers what the windows need to know about the computer.
fn loader(sh: &Arc<Shared>, rx: &Receiver<Load>) {
    let (mut lists, mut picture_at) = (Instant::now(), Instant::now());
    loop {
        let first = if sh.state().phase == Phase::Setup {
            rx.recv_deadline(lists.min(picture_at))
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        if first == Err(RecvTimeoutError::Disconnected) {
            return;
        }
        // Several requests of the same kind while the last one was being answered are one.
        let all: Vec<Load> = first.into_iter().chain(rx.try_iter()).collect();
        if all.contains(&Load::End) {
            // Here, where nobody waits: the windows, which also hold them, are let go by the interface.
            sh.stop_listening();
            return;
        }
        let (setup, due) = (sh.state().phase == Phase::Setup, Instant::now() >= lists);
        // The displays come first: until they are known, there is no right place for the card.
        if setup && due || all.contains(&Load::Sources) {
            sources(sh);
        }
        if due && (setup || all.contains(&Load::Devices)) {
            devices(sh);
            lists = Instant::now() + LISTS;
        }
        if setup && due || all.contains(&Load::Sound) {
            listen(sh);
        }
        let changed = all.contains(&Load::Picture) || all.contains(&Load::Sources);
        if sh.state().phase == Phase::Setup && (changed || Instant::now() >= picture_at) {
            picture_at = Instant::now() + picture(sh);
        }
        if let Some(Load::Track(source)) = all.iter().rev().find(|l| matches!(l, Load::Track(_))) {
            track(sh, source);
        }
    }
}
fn devices(sh: &Shared) {
    let (cameras, mics) = (sh.platform.cameras(), sh.platform.microphones());
    for e in [cameras.as_ref().err(), mics.as_ref().err()]
        .into_iter()
        .flatten()
    {
        tracing::debug!("devices: {e}");
    }
    let (cameras, mics) = (cameras.unwrap_or_default(), mics.unwrap_or_default());
    let mut s = sh.state();
    if (s.listed, &s.cameras, &s.mics) != (true, &cameras, &mics) {
        (s.listed, s.cameras, s.mics) = (true, cameras, mics);
        drop(s);
        sh.look_again();
    }
}
/// Opens what should be heard now and is not, and closes what should not.
fn listen(sh: &Shared) {
    let (mic, system) = {
        let s = sh.state();
        let allowed = |p| s.phase == Phase::Setup && !s.missing.contains(&p);
        let mic = (s.prefs.mic_on && allowed(Permission::Microphone))
            .then(|| chosen(&s.prefs.mic, &s.mics).cloned())
            .flatten();
        // Also while it is left out, to tell when something plays: it is the only thing heard without being chosen.
        let system = (s.prefs.system_audio || s.prefs.remind) && !s.deaf && allowed(Permission::Screen);
        (mic, system)
    };
    let open = sh.meter.lock().as_ref().map(|m| m.0.clone());
    if open != mic.as_ref().map(|m| m.id.clone()) {
        // The old one is released first: some devices accept only one listener.
        close(&sh.meter);
        let new = mic.and_then(|m| Some((m.id.clone(), sh.platform.listen(&m)?)));
        sh.state().trial = None;
        let mut now = sh.meter.lock();
        // The recording may have begun in the meantime, and opens the microphone itself.
        if sh.state().phase == Phase::Setup {
            *now = new;
        }
        drop(now);
        sh.wake();
    }
    if !system {
        close(&sh.system);
    } else if sh.system.lock().is_none() {
        match sh.platform.listen_system() {
            Ok(l) => {
                let mut now = sh.system.lock();
                if sh.state().phase == Phase::Setup {
                    *now = Some(l);
                }
            }
            Err(e) => {
                tracing::warn!("sound of the computer: {e}");
                sh.state().deaf = true;
            }
        }
        sh.wake();
    }
}
/// Closing takes its time, and the windows, which read the levels, must not wait for it.
fn close<T>(what: &Mutex<Option<T>>) {
    let old = what.lock().take();
    drop(old);
}
impl Shared {
    /// The recording opens the microphone and the sound of the computer itself.
    fn stop_listening(&self) {
        close(&self.meter);
        close(&self.system);
    }
}
/// Shows what is going to be recorded, and says how long to wait for the next time: a slow computer has other things
/// to do.
fn picture(sh: &Shared) -> Duration {
    let started = Instant::now();
    let (source, side) = {
        let s = sh.state();
        let hidden = s.page.is_some() || s.missing.contains(&Permission::Screen);
        (source(&s).ok().filter(|_| !hidden), s.picture_side.max(480))
    };
    let Some(source) = source else {
        return PICTURE;
    };
    match sh.platform.thumbnail(&source, side) {
        Ok((w, h, px)) if px.len() == w as usize * h as usize * 4 => {
            let size = [w as usize, h as usize];
            let img = egui::ColorImage::from_rgba_unmultiplied(size, &px);
            let old = sh.state().picture.clone().map(|p| p.1);
            let tex = match old.filter(|t| t.resolution() == size) {
                Some(mut t) => {
                    t.set_partial([0, 0], img, egui::TextureOptions::LINEAR);
                    t
                }
                None => sh.ctx.load_texture("picture", img, egui::TextureOptions::LINEAR),
            };
            sh.state().picture = Some((source, tex));
            sh.repaint(card_id());
        }
        r => tracing::debug!("picture of {source:?}: {:?}", r.err()),
    }
    PICTURE.max(started.elapsed() * 10)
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
/// What can be recorded, with its pictures when a page shows them.
fn sources(sh: &Arc<Shared>) {
    let (displays, windows) = (sh.platform.displays(), sh.platform.windows());
    let loaded = Some(match (&displays, &windows) {
        (Err(e), _) | (_, Err(e)) => Err(explain(e)),
        _ => Ok(()),
    });
    let (displays, windows) = (displays.unwrap_or_default(), windows.unwrap_or_default());
    let (changed, page, wanted): (_, _, Vec<Thumb>) = {
        let mut s = sh.state();
        let changed = (&s.loaded, &s.displays, &s.windows) != (&loaded, &displays, &windows);
        // Said once. Without the permission the card already explains it.
        if let (Some(Err(e)), false) = (&loaded, s.missing.contains(&Permission::Screen)) {
            if s.loaded != loaded {
                s.notice = Some((Tone::Bad, e.clone(), Instant::now()));
            }
        }
        let had = place::display_at(&s.displays, s.card.at).is_some();
        (s.loaded, s.displays, s.windows) = (loaded, displays, windows);
        s.window = s.find_window();
        // The first time, and when the display where it was is unplugged.
        let lost = had && place::display_at(&s.displays, s.card.at).is_none();
        if let Some(home) = s.card_home().filter(|_| lost || s.card == Floating::NOWHERE) {
            if lost {
                s.card.go(home.at);
            } else {
                s.card = home;
            }
        }
        let wanted = match s.page {
            Some(Page::Displays) => s.displays.iter().map(|d| Thumb::Display(d.id)).collect(),
            Some(Page::Windows) => s.windows.iter().map(|w| Thumb::Window(w.id)).collect(),
            _ => vec![],
        };
        (changed, s.page, wanted)
    };
    if changed {
        sh.wake();
    }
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
                sh.repaint(card_id());
            }
            r => tracing::debug!("thumbnail of {id:?}: {:?}", r.err()),
        }
        if sh.state().page != page {
            break;
        }
    }
}
impl State {
    /// The card in the middle of the chosen display.
    fn card_home(&self) -> Option<Floating> {
        let d = shown_display(self)?;
        let k = place::units_of(d.scale);
        Some(Floating::new(setup::home(d.bounds, k), k))
    }
    /// The chosen window as it is now. One that was closed, now or in another day, is found again by its name, or when
    /// its program has only one.
    fn find_window(&self) -> Option<WindowInfo> {
        let same = |w: &&WindowInfo| self.window.as_ref().is_some_and(|now| now.id == w.id);
        if let Some(w) = self.windows.iter().find(same) {
            return Some(w.clone());
        }
        let (app, title) = self.prefs.window.as_ref()?;
        let of_app = || self.windows.iter().filter(|w| w.app == *app);
        let named = of_app().find(|w| w.title == *title);
        let only = of_app().next().filter(|_| of_app().count() == 1);
        named.or(only).cloned()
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
    /// A window of ours has the keyboard because the person is using it.
    typing: bool,
    /// The program that gets it back afterwards.
    front: Option<crate::focus::Front>,
    /// How much the person enlarged the letters of the main window.
    zoom: f32,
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
        let (orders, orders_rx) = unbounded();
        let (events_tx, events) = unbounded();
        let (dir, name) = project.unzip();
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new(settings, name)),
            platform,
            ctx: ctx.clone(),
            jobs,
            loads,
            orders,
            events: events_tx,
            meter: Mutex::default(),
            system: Mutex::default(),
            view: CameraView::default(),
            texture: Mutex::default(),
            project: dir,
            settings: Mutex::new(settings.clone()),
            windows: Mutex::default(),
            controls_wait: AtomicBool::default(),
        });
        shared.check_permissions();
        // Our windows were measured to fit on a small display: with larger letters they would be cut.
        let zoom = ctx.zoom_factor();
        ctx.set_zoom_factor(1.0);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let worker = spawn("takeo-record", {
            // The threads end when the recorder closes its side of the channels.
            let sh = shared.clone();
            move || worker::run(&sh, &jobs_rx)
        });
        spawn("takeo-loader", {
            let sh = shared.clone();
            move || loader(&sh, &loads_rx)
        });
        spawn("takeo-camera", {
            let sh = shared.clone();
            move || camera::run(&sh, &orders_rx)
        });
        Self {
            shared,
            events,
            worker,
            checked: None,
            tracked: Instant::now(),
            typing: true,
            front: crate::focus::current(),
            zoom,
            _everywhere: crate::spaces::Everywhere::enter(),
        }
    }
    pub fn phase(&self) -> Phase {
        self.shared.state().phase
    }
    /// The system has the window of the card.
    pub fn on_screen(&self, ctx: &egui::Context) -> bool {
        exists(ctx, card_id())
    }
    /// Where the dots that move the controls are on the desktop, and "Pausar".
    pub fn handles(&self) -> [Vec2; 2] {
        let at = self.shared.state().bar.at;
        let k = at.w / bar::SIZE.x;
        [bar::GRIP, bar::PAUSE].map(|p| Vec2::new(at.x + p.x * k, at.y + p.y * k))
    }
    /// And the button that only closes the notice.
    pub fn fine_at(&self, ctx: &egui::Context) -> Option<Vec2> {
        notice::fine_at(ctx, &self.shared.state())
    }
    /// Where the notice with buttons is on the desktop, while there is one.
    pub fn asking_at(&self, ctx: &egui::Context) -> Option<Rect> {
        notice::asking_at(ctx, &self.shared.state())
    }
    /// How many times each window was drawn. The first ones are the controls.
    pub fn drawn(&self, ctx: &egui::Context) -> [(&'static str, u64); 5] {
        let all = [
            ("controls", bar_id()),
            ("image", face_id()),
            ("overlay", overlay_id()),
            ("notice", notice_id()),
            ("card", card_id()),
        ];
        all.map(|(name, id)| {
            let times = if exists(ctx, id) {
                ctx.cumulative_frame_nr_for(id)
            } else {
                0
            };
            (name, times)
        })
    }
    pub fn action(&self, a: Action) {
        let sh = &self.shared;
        let phase = self.phase();
        match (a, phase) {
            (Action::Record, Phase::Setup) => sh.record(),
            (Action::Record, _) => sh.stop(),
            (Action::Pause, _) => sh.pause(),
            // Only opens the question: a key that repeats must not answer it.
            (Action::Restart, _) => sh.ask(Ask::Restart),
            (Action::Mark, _) => sh.mark(),
            (Action::Pen, _) => sh.toggle_pen(),
            (Action::Board, _) => sh.toggle_board(),
            (Action::Clear, _) => sh.pen(|p, s| p.clear(s)),
            (Action::Leave, Phase::Choosing) => sh.set_phase(Phase::Setup),
            (Action::Leave, Phase::Countdown { .. }) => sh.discard(),
            (Action::Leave, _) => {
                sh.job(Job::Press);
                sh.leave();
            }
        }
    }
    /// Escape is ours now.
    pub fn wants_escape(&self) -> bool {
        let s = self.shared.state();
        match s.phase {
            // The question may have come from a shortcut, with the presentation in front: there Escape would end it.
            Phase::Recording => s.pen.drawing || s.asking.is_some(),
            p => matches!(p, Phase::Choosing | Phase::Countdown { .. }),
        }
    }
    /// Runs also while the main window is hidden. Copies what was chosen back to the settings.
    pub fn logic(&mut self, ctx: &egui::Context, settings: &mut Settings) -> Option<Outcome> {
        let (phase, closed, drawing, tracks, give_back, holds, wants_devices) = {
            let mut s = self.shared.state();
            settings.record = s.prefs.clone();
            let give_back = s.give_back && !crate::focus::pressing();
            s.give_back &= !give_back;
            let holds = s.give_back;
            // A window is followed closely, but only while something is drawn on it.
            let tracks = match &s.source {
                Some(Source::Window(_)) if !s.pen.drawing && !s.pen.visible() => None,
                Some(w @ Source::Window(_)) => Some((w.clone(), Duration::from_millis(300))),
                other => other.clone().map(|d| (d, Duration::from_secs(1))),
            };
            let wants = s.wants_devices();
            (s.phase, s.closed, s.pen.drawing, tracks, give_back, holds, wants)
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
        let typing = drawing || matches!(phase, Phase::Setup | Phase::Choosing);
        if drawing && !self.typing {
            ctx.send_viewport_cmd_to(overlay_id(), egui::ViewportCommand::Focus);
        }
        if self.typing && !typing {
            if let Some(f) = self.front.take() {
                crate::focus::restore(&f);
            }
        }
        self.typing = typing;
        // After the last moment of a recording the main window comes, and Windows only lets it if we have the keyboard.
        if give_back && !typing && phase != Phase::Saving {
            if let Some(f) = &self.front {
                crate::focus::restore(f);
            }
        }
        if holds {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
        if !drawing && matches!(phase, Phase::Setup | Phase::Recording) {
            self.front = crate::focus::current().or(self.front.take());
        }
        let check = self.checked.is_none_or(|t| t.elapsed() > Duration::from_secs(1));
        if check {
            self.checked = Some(Instant::now());
        }
        match phase {
            Phase::Setup => {
                if check {
                    self.shared.check_permissions();
                }
                ctx.request_repaint_after(Duration::from_millis(1100));
            }
            Phase::Recording => {
                if check {
                    self.shared.ask_again();
                }
                if check && wants_devices {
                    self.shared.load(Load::Devices);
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
    /// Declares the windows, and keeps which ones they are. A window that is not declared in a pass of the main window
    /// closes.
    pub fn show(&self, ctx: &egui::Context) {
        let sh = &self.shared;
        let (phase, displays, ready, notice, face) = {
            let s = sh.state();
            let d: Vec<DisplayInfo> = if s.phase == Phase::Choosing {
                s.displays.clone()
            } else {
                vec![]
            };
            (
                s.phase,
                d,
                s.loaded.is_some(),
                notice::wanted(&s),
                camera::shown(&s),
            )
        };
        let mut windows = vec![];
        if matches!(phase, Phase::Setup | Phase::Choosing) {
            // Until the displays are known there is no right place for the card.
            if ready {
                setup::place_without_displays(ctx, &mut sh.state());
                windows.push(setup::show(ctx, sh));
                insist(ctx, card_id());
            }
            windows.extend(displays.into_iter().map(|d| overlay::show_chooser(ctx, sh, d)));
        } else {
            if phase != Phase::Saving {
                windows.push(overlay::show(ctx, sh));
            }
            if face {
                windows.push(camera::show(ctx, sh));
            }
            windows.push(bar::show(ctx, sh));
            if notice {
                windows.extend(notice::show(ctx, sh));
            }
            insist(ctx, bar_id());
        }
        *sh.windows.lock() = windows;
        // From here, because a window that is on another desktop is not drawn.
        crate::spaces::join(t(K::WindowTitle));
    }
}
fn exists(ctx: &egui::Context, id: egui::ViewportId) -> bool {
    ctx.input(|i| i.raw.viewports.contains_key(&id))
}
/// A new window is only created in a pass that draws, and a main window that is hidden, or covered by the program that
/// is going to be recorded, does not draw: without asking for it, nothing at all would be on the screen.
fn insist(ctx: &egui::Context, id: egui::ViewportId) {
    if !ctx.embed_viewports() && !exists(ctx, id) {
        let root = egui::ViewportId::ROOT;
        ctx.send_viewport_cmd_to(root, egui::ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_of(root);
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        // They close now: a thread that is still ending must not call one back.
        self.shared.windows.lock().clear();
        self.shared.ctx.set_zoom_factor(self.zoom);
        self.shared.ctx.options_mut(|o| o.zoom_with_keyboard = true);
        {
            // A test that is playing stops.
            let mut s = self.shared.state();
            (s.trial, s.chime) = (None, None);
        }
        // The threads hold the shared state, which holds the channels: they have to be told to end.
        self.shared.job(Job::End);
        self.shared.load(Load::End);
        self.shared.order(Order::End);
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
            page: None,
            displays: vec![],
            windows: vec![],
            cameras: vec![],
            mics: vec![],
            listed: false,
            loaded: None,
            thumbs: HashMap::new(),
            picture: None,
            picture_side: 0,
            window: None,
            prefs: settings.record.clone(),
            missing: vec![],
            notice: None,
            look: Look::Off,
            deaf: false,
            trial: None,
            chime: None,
            aside: Aside::No,
            card: Floating::NOWHERE,
            bar: Floating::NOWHERE,
            face: Floating::NOWHERE,
            face_hidden: false,
            area: Rect::default(),
            on_display: Rect::default(),
            scale: 1.0,
            source: None,
            devices: Devices::default(),
            parts: Parts::default(),
            status: RecordStatus::default(),
            watched: Default::default(),
            reminders: Reminders::default(),
            give_back: false,
            pen: Pen::default(),
            asking: None,
            shortcuts: settings.shortcuts.clone(),
            adding_to,
            closed: false,
        }
    }
}
