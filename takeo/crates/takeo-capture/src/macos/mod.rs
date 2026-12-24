//! macOS backend (13 and later): ScreenCaptureKit for the picture and the sound of the system, AVFoundation for
//! camera and microphone, one hardware encoder per track.
//!
//! The rules that keep it alive: an Objective-C exception aborts the process, so preconditions are checked before
//! each call; constants and functions newer than macOS 13 are never linked; every callback and thread drains its
//! own autorelease pool.

mod av;
mod input;
mod permissions;
mod sink;
mod sources;
mod stream;
#[cfg(test)]
mod tests;
mod view;

use crate::common::{join_for, until, Backend, BackendFiles, Devices, Session, Shared, Slot, Viewer};
use crate::{rules, *};
use av::{Device, Kind, To};
use input::Input;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
use sink::{Ear, Sink, Track};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use stream::{Follow, Plan, Streams};
use takeo_media::apple::{has_picture, host_now_ns, LiveWriter, Tags, VideoSpec};
use takeo_media::VideoCodec;

pub use permissions::{request as request_permission, state as permission};
pub use sources::{displays, thumbnail, windows};

fn be(e: impl std::fmt::Display) -> CaptureError {
    CaptureError::Backend(e.to_string())
}
fn rect(r: CGRect) -> Rect {
    Rect::new(
        r.origin.x as f32,
        r.origin.y as f32,
        r.size.width as f32,
        r.size.height as f32,
    )
}
/// Answer of an asynchronous system call. Never forever: the capture services do hang at times.
fn wait<T>(rx: &mpsc::Receiver<T>, secs: u64, what: &str) -> Result<T> {
    rx.recv_timeout(Duration::from_secs(secs))
        .map_err(|_| be(format!("o sistema não respondeu ({what})")))
}
fn granted(p: Permission) -> bool {
    permission(p) == PermissionState::Granted
}

pub fn preview_camera(id: &str, view: CameraView) -> Result<Box<dyn Send>> {
    if !granted(Permission::Camera) {
        return Err(CaptureError::Permission(Permission::Camera));
    }
    let (viewer, pictures) = Viewer::start(view, view::small)?;
    let to = To {
        view: Some(pictures),
        ..To::default()
    };
    let camera = Keeper::start(Kind::Camera, id, to)?;
    // An iPhone takes its time.
    viewer.first(8)?;
    Ok(Box::new((camera, viewer)))
}
/// The sound with which people test it is our own.
pub fn listen_system() -> Result<Box<dyn Level>> {
    listen(true)
}
fn listen(ourselves: bool) -> Result<Box<dyn Level>> {
    if !granted(Permission::Screen) {
        return Err(CaptureError::Permission(Permission::Screen));
    }
    autoreleasepool(|_| Ok(Box::new(stream::listen(ourselves)?) as Box<dyn Level>))
}
pub fn cameras() -> Result<Vec<DeviceInfo>> {
    av::devices(Kind::Camera)
}
pub fn microphones() -> Result<Vec<DeviceInfo>> {
    av::devices(Kind::Microphone)
}

pub fn start(cfg: RecordConfig) -> Result<Session> {
    for (needed, p) in [
        (true, Permission::Screen),
        (cfg.camera.is_some(), Permission::Camera),
        (cfg.mic.is_some(), Permission::Microphone),
    ] {
        if needed && !granted(p) {
            return Err(CaptureError::Permission(p));
        }
    }
    autoreleasepool(|_| {
        let plan = Plan::new(&cfg, cfg.fps.clamp(1, 120))?;
        let files = Files::new(&cfg);
        let r = run(cfg, plan, &files);
        if r.is_err() {
            files.remove();
        }
        r
    })
}

struct Files {
    screen: PathBuf,
    camera: PathBuf,
    sound: [PathBuf; 2],
}
impl Files {
    fn new(cfg: &RecordConfig) -> Self {
        let f = |name: &str| cfg.dir.join(format!("{}-{name}", cfg.prefix));
        Self {
            screen: f("screen.mp4"),
            camera: f("camera.mp4"),
            // The names `Session::shared` gives them.
            sound: [f("mic.wav"), f("system.wav")],
        }
    }
    fn remove(&self) {
        for f in [&self.screen, &self.camera].into_iter().chain(&self.sound) {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// From here on there are files to remove when something fails.
fn run(cfg: RecordConfig, plan: Plan, files: &Files) -> Result<Session> {
    let fps = cfg.fps.clamp(1, 120);
    let shared = Session::shared(&cfg, plan.area, plan.scale);
    let mut spec = VideoSpec {
        path: files.screen.clone(),
        width: plan.width,
        height: plan.height,
        fps,
        codec: VideoCodec::H264,
        bitrate: 0,
        tags: Tags::Bt709,
    };
    let hevc = spec.effective_codec() == VideoCodec::Hevc;
    spec.bitrate = rules::bitrate(plan.width, plan.height, fps, hevc);
    let writer = LiveWriter::create(spec).map_err(be)?;
    let sink = Arc::new(Sink::new(&shared, writer, files.camera.clone()));
    let extras = Arc::new(Extras {
        shared: shared.clone(),
        sink: sink.clone(),
        view: cfg.view.clone().unwrap_or_default(),
        mic: Slot::default(),
        camera: Slot::default(),
        sound: Slot::default(),
    });
    // From now on a failure drops `mac`, which stops whatever is running.
    let mut mac = Mac {
        sink: sink.clone(),
        size: (plan.width, plan.height),
        files: (files.screen.clone(), files.camera.clone()),
        extras: extras.clone(),
        streams: None,
        input: None,
        ticker: None,
        _awake: Awake::new(),
        done: false,
    };
    // Devices first, because they take long to start: when the screen comes in, everything is already flowing.
    if let Some(id) = &cfg.mic {
        extras.turn_on(Extra::Mic(id.clone()))?;
    }
    if let Some(id) = &cfg.camera {
        extras.turn_on(Extra::Camera(id.clone()))?;
    }
    if cfg.system_audio && !plan.with_sound {
        if let Err(e) = extras.turn_on(Extra::System) {
            shared.health.warn(format!("som do computador: {e}"));
        }
    }
    let whole = match cfg.source {
        Source::Display(id) => u32::try_from(id).ok(),
        _ => None,
    };
    let input = Input::start(shared.telemetry.clone(), whole)?;
    if !input.keys {
        shared
            .health
            .warn("sem a permissão de Monitoramento de Entrada, atalhos e rolagem não são gravados");
    }
    mac.input = Some(input);
    let ear = plan.with_sound.then(|| Ear::system(&shared));
    if let Some(e) = &ear {
        e.feed.works(SYSTEM)?;
    }
    mac.streams = Some(Streams::start(&plan, &sink, ear)?);
    until(10, || sink.clock.anchored() || sink.health.failure().is_some());
    if !sink.clock.anchored() {
        return Err(be(sink.health.failure().unwrap_or_else(|| {
            if matches!(plan.follow, Follow::Window(_)) {
                "a janela não mostrou nenhuma imagem; ela está minimizada?".into()
            } else {
                "nenhuma imagem da tela em 10 s".into()
            }
        })));
    }
    mac.ticker = Some(Ticker::start(sink, Some(plan.follow))?);
    Ok(Session::new(cfg, shared, Box::new(mac), extras))
}

/// The only source of its track.
const SYSTEM: &str = "system";
/// What can be turned on in the middle.
struct Extras {
    shared: Shared,
    sink: Arc<Sink>,
    view: CameraView,
    mic: Slot<Keeper>,
    camera: Slot<(Keeper, Option<Viewer>)>,
    /// When it does not come with the picture.
    sound: Slot<Streams>,
}
impl Extras {
    fn turn_on_inner(&self, what: Extra) -> Result<()> {
        match what {
            Extra::Mic(id) => {
                let ear = Ear::mic(&self.shared);
                let to = To {
                    ear: Some(ear.clone()),
                    ..To::default()
                };
                let keeper = Keeper::start(Kind::Microphone, &id, to)?;
                ear.feed.works(&id)?;
                self.mic.put(|| Ok(keeper))
            }
            Extra::Camera(id) => {
                // To be seen is a comfort: without it the recording goes on.
                let (viewer, view) = Viewer::start(self.view.clone(), view::small).ok().unzip();
                let to = To {
                    sink: Some(self.sink.clone()),
                    view,
                    ear: None,
                };
                let keeper = Keeper::start(Kind::Camera, &id, to)?;
                // An iPhone takes its time, but the recording waits for this one when it is at its start.
                let late = self.shared.clock.anchored();
                let secs = if late { 8 } else { 3 };
                until(secs, || self.sink.camera().is_some() || self.camera.over());
                self.camera.put(|| {
                    let why = match self.sink.camera() {
                        Some(true) => return Ok((keeper, viewer)),
                        Some(false) => "a imagem da câmera não pode ser gravada",
                        None if late => "a câmera não envia imagens",
                        None => {
                            let what = "a câmera ainda não enviou nenhuma imagem";
                            self.shared.health.warn(what);
                            return Ok((keeper, viewer));
                        }
                    };
                    drop(keeper);
                    self.sink.forget_camera();
                    Err(CaptureError::Device(why.into()))
                })?;
                self.shared.health.camera.store(true, Relaxed);
                Ok(())
            }
            Extra::System => {
                let ear = Ear::system(&self.shared);
                let streams = stream::sound(ear.clone())?;
                ear.feed.works(SYSTEM)?;
                self.sound.put(|| Ok(streams))
            }
        }
    }
}
impl Devices for Extras {
    fn turn_on(&self, what: Extra) -> Result<()> {
        autoreleasepool(|_| self.turn_on_inner(what))
    }
    fn listen(&self) -> Result<Box<dyn Level>> {
        listen(false)
    }
}

/// While it lives the system neither sleeps, nor turns the screen off, nor slows our timers down because the
/// window of the app is hidden.
struct Awake(Retained<ProtocolObject<dyn NSObjectProtocol>>);
// SAFETY: an opaque token; NSProcessInfo is documented as thread-safe.
unsafe impl Send for Awake {}
impl Awake {
    fn new() -> Self {
        Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiated | NSActivityOptions::IdleDisplaySleepDisabled,
            &NSString::from_str("Gravação da tela"),
        ))
    }
}
impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: the token that `beginActivity` returned, ended once.
        autoreleasepool(|_| unsafe { NSProcessInfo::processInfo().endActivity(&self.0) });
    }
}

/// Owns a camera or a microphone, on a thread because starting one takes up to 2 s, and brings it back when it
/// disappears: a loose cable must not cost the voice of the rest of the lesson.
struct Keeper {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Keeper {
    /// Returns when the device works, which takes long with an iPhone that has to wake up. One that hangs is left to its
    /// thread, which turns it off if it ever answers.
    fn start(kind: Kind, id: &str, to: To) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, started) = mpsc::channel();
        let (quit, id) = (stop.clone(), id.to_string());
        let thread = std::thread::Builder::new()
            .name("takeo-device".into())
            .spawn(move || {
                let mut device = match Device::start(kind, &id, to.clone()) {
                    Ok(d) => Some(d),
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                };
                let _ = tx.send(Ok(()));
                let (mut gone, mut tried) = (Instant::now(), Instant::now());
                while !quit.load(Relaxed) {
                    autoreleasepool(|_| {
                        if device.as_ref().is_some_and(|d| !d.alive()) {
                            to.lost(kind);
                            device = None;
                            (gone, tried) = (Instant::now(), Instant::now());
                        } else if device.is_none() && tried.elapsed() > Duration::from_secs(1) {
                            let all = av::devices(kind).unwrap_or_default();
                            // Another camera would be another picture; another microphone is still the voice.
                            let any = kind == Kind::Microphone;
                            device = rules::stand_ins(&id, &all, gone.elapsed(), any)
                                .into_iter()
                                .find_map(|id| Some((id, Device::start(kind, id, to.clone()).ok()?)))
                                .map(|(id, device)| {
                                    if let Some(e) = &to.ear {
                                        let _ = e.feed.works(id);
                                    }
                                    device
                                });
                            tried = Instant::now();
                        }
                    });
                    std::thread::park_timeout(Duration::from_millis(100));
                }
            })?;
        let me = Self {
            stop,
            thread: Some(thread),
        };
        wait(&started, 20, kind.name())??;
        Ok(me)
    }
}
impl Drop for Keeper {
    /// After this the device is off and no sample arrives any more, or its driver has hung.
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            join_for(t, Duration::from_secs(5), "device");
        }
    }
}

/// Keeps still pictures alive and follows what is recorded.
struct Ticker {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Ticker {
    fn start(sink: Arc<Sink>, follow: Option<Follow>) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let quit = stop.clone();
        // A window is followed closely, or the cursor would lag behind while it is dragged.
        let window = matches!(follow, Some(Follow::Window(_)));
        let period = Duration::from_millis(if window { 33 } else { 100 });
        let thread = std::thread::Builder::new()
            .name("takeo-ticker".into())
            .spawn(move || {
                let mut seen = Instant::now();
                while !quit.load(Relaxed) && sink.health.failure().is_none() {
                    autoreleasepool(|_| {
                        sink.heartbeat();
                        match follow {
                            Some(Follow::Window(id)) => {
                                if let Some(b) = sources::window_bounds(id) {
                                    seen = Instant::now();
                                    sink.source_at(b);
                                } else if seen.elapsed() > Duration::from_secs(1) {
                                    sink.die("a janela gravada foi fechada");
                                }
                            }
                            // Another resolution, or another place among the displays.
                            Some(Follow::Display(id, part)) => {
                                if let Some(b) = sources::display_bounds(id) {
                                    sink.source_at(rules::display_area(rect(b), part));
                                }
                            }
                            None => {}
                        }
                    });
                    std::thread::sleep(period);
                }
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}
impl Drop for Ticker {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if self.thread.take().is_some_and(|t| t.join().is_err()) {
            tracing::error!("the ticker of the recording died");
        }
    }
}

struct Mac {
    sink: Arc<Sink>,
    size: (u32, u32),
    /// Screen and camera.
    files: (PathBuf, PathBuf),
    extras: Arc<Extras>,
    streams: Option<Streams>,
    input: Option<Input>,
    ticker: Option<Ticker>,
    _awake: Awake,
    done: bool,
}
impl Mac {
    /// Nothing reaches the sink, nor whoever looks at the camera, after this.
    fn silence(&mut self) {
        self.ticker = None;
        self.streams = None;
        self.extras.sound.end();
        self.extras.mic.end();
        self.extras.camera.end();
        self.input = None;
    }
}
impl Backend for Mac {
    fn now_ns(&self) -> i64 {
        host_now_ns()
    }
    fn paused(&mut self, paused: bool) {
        if paused {
            return;
        }
        if self.sink.health.failure().is_some() {
            // There is nothing left to record: the clock must not run on.
            self.sink.clock.pause(host_now_ns());
        } else {
            autoreleasepool(|_| self.sink.resumed());
        }
    }
    fn stop(&mut self, end: Us) -> Result<BackendFiles> {
        self.done = true;
        self.silence();
        let end = end.saturating_mul(1000);
        let (screen, camera) = (
            self.sink.close(Track::Screen, end),
            self.sink.close(Track::Camera, end),
        );
        if let Some(e) = screen.error {
            if !has_picture(&self.files.0) {
                return Err(be(e));
            }
            self.sink.health.warn(e);
        }
        let mut files = BackendFiles {
            screen: self.files.0.clone(),
            width: self.size.0,
            height: self.size.1,
            camera: None,
        };
        let usable = match camera.error {
            Some(e) => {
                self.sink.health.warn(format!("câmera: {e}"));
                has_picture(&self.files.1)
            }
            None => true,
        };
        if let Some(offset) = camera.offset.filter(|_| usable) {
            files.camera = Some((self.files.1.clone(), offset));
        }
        Ok(files)
    }
}
impl Drop for Mac {
    /// Only when the recording could not start.
    fn drop(&mut self) {
        if !self.done {
            self.silence();
            self.sink.abandon();
        }
    }
}
