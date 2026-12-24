//! Windows backend.
//!
//! Threads of a recording: the capture (the only one that talks to the graphics card), the writer of the screen
//! file, one per sound, two for the camera, one for the input, and one that keeps our windows out of the picture.
//! They share the clock of `common` and little else. Every time comes from `QueryPerformanceCounter`.

mod audio;
mod camera;
mod input;
mod rules;
mod screen;
mod sources;

use crate::common::{
    join_for, AudioTrack, Backend, BackendFiles, Devices, Health, Session, SessionClock, Shared, Slot,
    TelemetryBuilder,
};
use crate::*;
use rules::{covered_area, region_px, FrameGate};
use screen::{Copy, Frames, Target};
use sources::{rect, Monitor, Physical, Unseen};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_media::os::d3d::*;
use takeo_media::os::mp4;
use takeo_media::os::pixels::*;
use takeo_media::os::sys::{self, err, out, qpc_hns, Runtime, ThreadCtx, HNS};
use takeo_media::os::writer::{Mp4Writer, Pool, WriterConfig};
use takeo_media::VideoCodec;
use windows::core::w;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Media::MediaFoundation::IMFSample;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Power::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;

pub use sources::{displays, permission, request_permission, thumbnail, windows};

pub fn preview_camera(id: &str, view: CameraView) -> Result<Box<dyn Send>> {
    Ok(Box::new(camera::preview(camera::by_id(id), view)?))
}
/// The sound with which people test it is our own.
pub fn listen_system() -> Result<Box<dyn Level>> {
    Ok(Box::new(audio::listen(true)?))
}
pub fn cameras() -> Result<Vec<DeviceInfo>> {
    camera::cameras().map_err(backend)
}
pub fn microphones() -> Result<Vec<DeviceInfo>> {
    audio::microphones().map_err(backend)
}

fn backend(e: sys::Error) -> CaptureError {
    CaptureError::Backend(e.to_string())
}
fn now_ns() -> i64 {
    qpc_hns() * 100
}
/// The counter goes on while the computer sleeps; the other clock does not.
fn now_and_asleep() -> (i64, i64) {
    let mut awake = 0;
    // SAFETY: writes one number, which outlives the call.
    let ok = unsafe { QueryUnbiasedInterruptTime(&mut awake) }.as_bool();
    let now = now_ns();
    (now, if ok { now - awake as i64 * 100 } else { 0 })
}

/// Finishes a live file and turns the crash-safe container into an ordinary one.
fn close_file(w: Mp4Writer, end: i64) -> sys::Result<()> {
    let (path, fragmented) = (w.config().path.clone(), w.config().fragmented);
    let r = w.finish(end, Duration::from_secs(8));
    if fragmented {
        match mp4::index_fragments(&path) {
            Ok(done) => tracing::debug!(done, path = %path.display(), "index"),
            // Still a good file, only slower to open.
            Err(e) => tracing::warn!("index of {}: {e}", path.display()),
        }
    }
    r
}

/// Windows 11 slows down programs whose window is hidden or minimised, which is where a recorder spends its life.
struct FullSpeed;
impl FullSpeed {
    fn set(control: u32) {
        let s = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: control,
            StateMask: 0,
        };
        // SAFETY: the struct has the declared size and outlives the call. Older systems refuse it.
        let _ = unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                &raw const s as *const _,
                size_of_val(&s) as u32,
            )
        };
    }
    fn enter() -> Self {
        // SAFETY: paired with `timeEndPeriod` in `drop`.
        unsafe { timeBeginPeriod(1) };
        Self::set(
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        );
        Self
    }
}
impl Drop for FullSpeed {
    fn drop(&mut self) {
        // SAFETY: undoes `enter`.
        unsafe { timeEndPeriod(1) };
        // Nothing controlled: the system decides again.
        Self::set(0);
    }
}

// ----------------------------------------------------------------------------------------------- start

/// What is recorded and where it is.
#[derive(Debug, Clone)]
enum Subject {
    Display(u64, Option<Rect>),
    Window(u64),
}
impl Subject {
    fn crop(&self, whole: (u32, u32)) -> PxRect {
        let all = PxRect::new(0, 0, whole.0, whole.1);
        let part = match self {
            Self::Display(_, Some(r)) => region_px(*r, whole),
            _ => None,
        };
        part.map_or(all, |(x, y, w, h)| PxRect::new(x, y, w, h))
            .clamp_to(whole.0, whole.1)
    }
}
/// The part of a monitor that is recorded, in global coordinates.
fn part(m: &Monitor, s: &Subject) -> PxRect {
    let c = s.crop((m.bounds.w, m.bounds.h));
    PxRect::new(m.bounds.x + c.x, m.bounds.y + c.y, c.w, c.h)
}

pub fn start(cfg: RecordConfig) -> Result<Session> {
    let _px = Physical::enter();
    let _rt = Runtime::new().map_err(backend)?;
    let speed = FullSpeed::enter();

    let subject = match &cfg.source {
        Source::Display(id) => Subject::Display(*id, None),
        Source::Region { display, rect } => Subject::Display(*display, Some(*rect)),
        Source::Window(id) => Subject::Window(*id),
    };
    let (target, bounds, scale) = match &subject {
        Subject::Display(id, region) => {
            let m = sources::monitor(*id)?;
            if region.is_some_and(|r| region_px(r, (m.bounds.w, m.bounds.h)).is_none()) {
                return Err(sources::failed("área de gravação vazia"));
            }
            (Target::Monitor(m.handle), part(&m, &subject), m.scale)
        }
        Subject::Window(id) => {
            let h = sources::hwnd(*id);
            if !sources::exists(h) {
                return Err(CaptureError::SourceGone);
            }
            if sources::minimised(h) {
                return Err(sources::failed("a janela está minimizada"));
            }
            let b = sources::window_bounds(h).ok_or(CaptureError::SourceGone)?;
            // SAFETY: takes any window; zero when it has just been closed.
            let dpi = unsafe { ::windows::Win32::UI::HiDpi::GetDpiForWindow(h) };
            (Target::Window(h.0 as isize), b, dpi.max(96) as f32 / 96.0)
        }
    };

    // Before the first picture, or it would show the program that records.
    let mut unseen = Unseen::default();
    let hidden = unseen.refresh();

    let frames = Frames::open(target).map_err(|e| match &subject {
        Subject::Window(id) if !sources::exists(sources::hwnd(*id)) => CaptureError::SourceGone,
        _ => backend(e),
    })?;
    let src = subject.crop(frames.size());
    let fps = cfg.fps.clamp(1, 240);
    let (width, height) = fit_h264(even(src.w), even(src.h), fps);
    let drawn = |r: PxRect| {
        let d = letterbox((r.w, r.h), (width, height));
        covered_area(rect(r), rect(d), (width, height))
    };

    let shared = Session::shared(&cfg, drawn(bounds), scale);
    shared.clock.watch_sleep(Box::new(now_and_asleep));
    let health = shared.health.clone();
    if !hidden {
        health.warn("esta versão do Windows não consegue esconder o próprio gravador do vídeo");
    }
    if frames.cursor_drawn() {
        health.warn("esta versão do Windows grava o ponteiro do mouse junto com a imagem");
    }
    let file = |name: &str| cfg.dir.join(format!("{}-{name}", cfg.prefix));
    let (screen, camera) = (file("screen.mp4"), file("camera.mp4"));
    let extras = Arc::new(Extras {
        shared: shared.clone(),
        view: cfg.view.clone().unwrap_or_default(),
        file: camera.clone(),
        camera: Slot::default(),
        mic: Slot::default(),
        system: Slot::default(),
    });
    let mut r = Recorder {
        speed: Some(speed),
        stop: Arc::default(),
        clock: shared.clock.clone(),
        health: health.clone(),
        capture: None,
        writer: None,
        extras: extras.clone(),
        input: None,
        guard: None,
        screen: screen.clone(),
        size: (width, height),
    };
    let follow = Area {
        subject,
        out: (width, height),
    };
    match r.launch(&cfg, &shared, frames, unseen, follow, fps) {
        Ok(()) => Ok(Session::new(cfg, shared, Box::new(r), extras)),
        Err(e) => {
            // Everything lets go of the files before they are deleted.
            r.halt();
            drop(
                r.writer
                    .take()
                    .and_then(|t| join_for(t, Duration::from_secs(5), "writer")),
            );
            drop(r);
            let _ = (shared.mic.finish(), shared.system.finish());
            for left in [screen, camera, file("mic.wav"), file("system.wav")] {
                let _ = std::fs::remove_file(left);
            }
            Err(e)
        }
    }
}

/// What can be turned on in the middle.
struct Extras {
    shared: Shared,
    view: CameraView,
    /// Of the camera.
    file: PathBuf,
    camera: Slot<camera::Capture>,
    mic: Slot<audio::Capture>,
    system: Slot<audio::Capture>,
}
impl Extras {
    fn hear(
        &self,
        input: audio::Input,
        id: &str,
        track: &Arc<AudioTrack>,
        slot: &Slot<audio::Capture>,
    ) -> Result<()> {
        let feed = track.feed();
        let capture = audio::Capture::start(input, feed.clone(), self.shared.health.clone())?;
        feed.works(id)?;
        slot.put(|| Ok(capture))
    }
}
impl Devices for Extras {
    fn turn_on(&self, what: Extra) -> Result<()> {
        let _rt = Runtime::new().map_err(backend)?;
        let shared = &self.shared;
        match what {
            Extra::Camera(id) => {
                let record = camera::Capture::start(
                    camera::by_id(&id),
                    self.file.clone(),
                    shared.clock.clone(),
                    shared.health.clone(),
                    self.view.clone(),
                )?;
                self.camera.put(record)?;
                shared.health.camera.store(true, Relaxed);
                Ok(())
            }
            Extra::Mic(id) => {
                let one = Some(id.clone()).filter(|id| !id.is_empty() && id != "default");
                self.hear(audio::Input::Microphone(one), &id, &shared.mic, &self.mic)
            }
            Extra::System => self.hear(audio::Input::System, "system", &shared.system, &self.system),
        }
    }
    fn listen(&self) -> Result<Box<dyn Level>> {
        Ok(Box::new(audio::listen(false)?))
    }
}

/// Keeps the telemetry on the recorded part.
struct Area {
    subject: Subject,
    out: (u32, u32),
}

struct Recorder {
    speed: Option<FullSpeed>,
    stop: Arc<AtomicBool>,
    clock: Arc<SessionClock>,
    health: Arc<Health>,
    capture: Option<JoinHandle<()>>,
    writer: Option<JoinHandle<Mp4Writer>>,
    extras: Arc<Extras>,
    input: Option<input::Tracker>,
    guard: Option<JoinHandle<()>>,
    screen: PathBuf,
    size: (u32, u32),
}
impl Recorder {
    fn launch(
        &mut self,
        cfg: &RecordConfig,
        shared: &Shared,
        frames: Frames,
        mut unseen: Unseen,
        area: Area,
        fps: u32,
    ) -> Result<()> {
        let thread = |name: &str| std::thread::Builder::new().name(name.into());
        let stop = self.stop.clone();
        self.guard = Some(thread("takeo-own-windows").spawn(move || {
            // Menus and floating bars of ours open during the recording too.
            while !stop.load(Acquire) {
                unseen.refresh();
                std::thread::sleep(Duration::from_millis(100));
            }
        })?);

        let enc = Mp4Writer::create(
            &WriterConfig {
                path: self.screen.clone(),
                width: self.size.0,
                height: self.size.1,
                fps,
                bitrate: suggested_bitrate(self.size.0, self.size.1, fps),
                codec: VideoCodec::H264,
                audio: false,
                fragmented: true,
                live: true,
            },
            Some(frames.d3d()),
        )
        .map_err(backend)?;
        let pool = enc.pool();
        let load = Arc::new(Load::default());
        let (tx, rx) = mpsc::channel();
        self.writer = Some(thread("takeo-screen-file").spawn({
            let (load, health, clock) = (load.clone(), shared.health.clone(), shared.clock.clone());
            move || {
                let _com = ThreadCtx::enter(w!("Capture"));
                write(enc, rx, &load, &health, &clock)
            }
        })?);

        if let Some(id) = &cfg.camera {
            self.extras.turn_on(Extra::Camera(id.clone()))?;
        }
        if let Some(id) = &cfg.mic {
            self.extras.turn_on(Extra::Mic(id.clone()))?;
        }
        if cfg.system_audio {
            // A computer without a sound card still records its screen.
            if let Err(e) = self.extras.turn_on(Extra::System) {
                tracing::warn!("system sound: {e}");
                shared
                    .health
                    .warn("o som do computador não está disponível e não será gravado");
            }
        }
        let follow = match area.subject {
            Subject::Window(window) => Some(input::Follow {
                window,
                out: area.out,
            }),
            Subject::Display(..) => None,
        };
        let whole = match cfg.source {
            Source::Display(id) => Some(id),
            _ => None,
        };
        match input::Tracker::start(shared.telemetry.clone(), follow, whole) {
            Ok(t) => self.input = Some(t),
            Err(e) => {
                tracing::warn!("input: {e}");
                shared.health.warn("os movimentos do mouse não serão gravados");
            }
        }

        let (first_tx, first) = mpsc::channel();
        let capture = Loop {
            d3d: frames.d3d().clone(),
            frames,
            conv: Convert::new(pool, area.out),
            area,
            fps,
            clock: shared.clock.clone(),
            telemetry: shared.telemetry.clone(),
            health: shared.health.clone(),
            stop: self.stop.clone(),
            load,
            tx,
            checked: Instant::now(),
            misses: 0,
        };
        self.capture = Some(thread("takeo-screen").spawn(move || {
            let _px = Physical::enter();
            let _com = ThreadCtx::enter(w!("Capture"));
            // SAFETY: acts on this thread, and ends with it: the screen must not turn off during a recording.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
            capture.run(first_tx);
        })?);
        match first.recv_timeout(Duration::from_secs(8)) {
            Ok(()) => Ok(()),
            Err(_) => Err(sources::failed(
                &shared
                    .health
                    .failure()
                    .unwrap_or_else(|| "nenhuma imagem chegou da tela".into()),
            )),
        }
    }
    /// Stops everything that produces, in the order that loses the least.
    fn halt(&mut self) {
        self.stop.store(true, Release);
        self.input = None;
        self.extras.mic.end();
        self.extras.system.end();
        if let Some(t) = self.capture.take() {
            join_for(t, Duration::from_secs(5), "capture");
        }
        if let Some(t) = self.guard.take() {
            join_for(t, Duration::from_secs(2), "own windows");
        }
    }
}
impl Backend for Recorder {
    fn now_ns(&self) -> i64 {
        now_ns()
    }
    fn paused(&mut self, paused: bool) {
        // After a failure there is nothing to go on with, and the video must not get a frozen tail.
        if !paused && self.health.failure().is_some() {
            self.clock.pause(now_ns());
        }
    }
    fn stop(&mut self, end: Us) -> Result<BackendFiles> {
        let end = end.saturating_mul(10);
        self.halt();
        let enc = self
            .writer
            .take()
            .and_then(|t| join_for(t, Duration::from_secs(10), "screen writer"))
            .ok_or_else(|| sources::failed("a gravação da tela não pôde ser encerrada"))?;
        let closed = close_file(enc, end);
        let camera = self.extras.camera.end();
        let camera = camera.and_then(|c| c.finish(end, &self.health));
        self.speed = None;
        if let Err(e) = closed {
            // Disk full, driver lost: what was written up to there may be a whole hour of work.
            if !readable(&self.screen) {
                return Err(backend(e));
            }
            tracing::error!("screen file: {e}");
            self.health
                .warn("o fim da gravação da tela pode estar incompleto");
        }
        Ok(BackendFiles {
            screen: self.screen.clone(),
            width: self.size.0,
            height: self.size.1,
            camera,
        })
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        self.halt();
        self.extras.camera.end();
    }
}
fn readable(path: &Path) -> bool {
    takeo_media::os::probe(path).is_ok_and(|i| i.duration > 0 && i.width > 0)
}

// ---------------------------------------------------------------------------------------------- screen

/// Pictures on their way to the file. More than this and they are lost: better that than all the memory.
const BACKLOG: u64 = 30;
#[derive(Default)]
struct Load {
    queued: AtomicU64,
    encoding: AtomicU64,
}
struct Picture(IMFSample, i64);
// SAFETY: the sample moves from the capture to the writer, never used by both.
unsafe impl Send for Picture {}

fn write(
    mut enc: Mp4Writer,
    rx: mpsc::Receiver<Picture>,
    load: &Load,
    health: &Health,
    clock: &SessionClock,
) -> Mp4Writer {
    loop {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(Picture(s, t)) => {
                load.queued.fetch_sub(1, Relaxed);
                if let Err(e) = enc.write(s, t) {
                    tracing::error!("screen file: {e}");
                    clock.pause(now_ns());
                    health.fail(format!("não foi possível continuar gravando o vídeo: {e}"));
                    // Dropping the receiver stops the capture.
                    return enc;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return enc,
        }
        // Also while nothing comes: that is how the capture learns that there is room again.
        load.encoding.store(enc.backlog(), Relaxed);
    }
}

/// A still screen produces no pictures. Repeating the last one closes the fragments, which is what survives a crash,
/// and keeps the places to seek to close together.
const HEARTBEAT: i64 = HNS / 2;

struct Loop {
    d3d: D3d,
    frames: Frames,
    conv: Convert,
    area: Area,
    fps: u32,
    clock: Arc<SessionClock>,
    telemetry: Arc<TelemetryBuilder>,
    health: Arc<Health>,
    stop: Arc<AtomicBool>,
    load: Arc<Load>,
    tx: mpsc::Sender<Picture>,
    checked: Instant,
    misses: u32,
}
impl Loop {
    fn run(mut self, first: mpsc::Sender<()>) {
        // Released only after the reason is written down: `start` wakes up when the last one goes.
        let _waiting = first.clone();
        let why = match self.record(first) {
            Ok(None) => return,
            Ok(Some(why)) => why.to_string(),
            Err(e) => format!("a captura da tela parou: {e}"),
        };
        // The recording ends here, not when somebody notices.
        self.clock.pause(now_ns());
        tracing::warn!("{why}");
        self.health.fail(why);
    }
    /// Take time in 100 ns units.
    fn time(&self) -> i64 {
        self.clock.position(now_ns()) / 100
    }

    /// Returns why it ended by itself, or nothing when it was asked to stop.
    fn record(&mut self, first: mpsc::Sender<()>) -> sys::Result<Option<&'static str>> {
        let mut own = Copy::new();
        let mut gate = FrameGate::new(self.fps);
        let mut first = Some(first);
        let mut size = self.frames.size();
        let mut stuck: Option<Instant> = None;
        while !self.stop.load(Acquire) {
            // The event of the system comes only to threads with a queue of messages, and not always there.
            if self.frames.closed() || self.gone() {
                return Ok(Some(match self.area.subject {
                    Subject::Window(_) => "a janela gravada foi fechada",
                    Subject::Display(..) => "o monitor gravado foi desconectado",
                }));
            }
            // During a pause too: what is held then is what the screen shows when it ends.
            let fresh = self.frames.poll()?;
            if self.clock.paused() {
                stuck = None;
                self.frames.wait(20)?;
                continue;
            }
            let now = self.time();
            let due = gate.next_due();
            let stamp = if fresh && now >= due {
                let area = &self.area;
                let Some(shown) = self.frames.take(|s| area.subject.crop(s), &mut own)? else {
                    continue;
                };
                if self.frames.size() != size {
                    size = self.frames.size();
                    self.moved();
                }
                if !self.clock.anchored() {
                    self.clock.anchor(now_ns());
                }
                // When it was shown, unless that was before the start or inside a pause.
                self.clock
                    .map(shown.saturating_mul(100))
                    .map_or(now, |t| (t / 100).min(now))
            } else if own.tex.is_some() && now - gate.last() > HEARTBEAT {
                // A little back, so that a picture shown just before is not older than this one.
                now - HNS / 20
            } else {
                let wait = if fresh { (due - now) / 10_000 + 1 } else { 50 };
                self.frames.wait(wait.clamp(1, 50) as u32)?;
                continue;
            };
            if own.valid.0 < 2 || own.valid.1 < 2 {
                continue;
            }
            let full = self.load.queued.load(Relaxed) + self.load.encoding.load(Relaxed) > BACKLOG;
            let picture = if full {
                None
            } else {
                self.conv.picture(&self.d3d, &own)?
            };
            // The slot is used in any case, or a full queue would be asked again without rest.
            let t = gate.emit(now, stamp);
            let Some(s) = picture else {
                self.health.dropped.fetch_add(1, Relaxed);
                if stuck.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(10) {
                    return Ok(Some("o codificador de vídeo parou de responder"));
                }
                continue;
            };
            stuck = None;
            self.load.queued.fetch_add(1, Relaxed);
            if self.tx.send(Picture(s, t)).is_err() {
                // The writer has already said why.
                return Ok(Some("a gravação do vídeo parou"));
            }
            self.health.frames.fetch_add(1, Relaxed);
            if let Some(f) = first.take() {
                let _ = f.send(());
            }
        }
        Ok(None)
    }
    fn gone(&mut self) -> bool {
        match &self.area.subject {
            Subject::Window(id) => !sources::exists(sources::hwnd(*id)),
            Subject::Display(id, _) => {
                // Not on every turn, and twice in a row: a monitor vanishes for a moment while its mode changes.
                if self.checked.elapsed() < Duration::from_secs(1) {
                    return false;
                }
                self.checked = Instant::now();
                self.misses = if sources::monitor(*id).is_ok() {
                    0
                } else {
                    self.misses + 1
                };
                self.misses > 2
            }
        }
    }
    /// The resolution changed. Windows are followed by the input thread.
    fn moved(&self) {
        let Subject::Display(id, _) = &self.area.subject else {
            return;
        };
        if let Ok(m) = sources::monitor(*id) {
            let r = part(&m, &self.area.subject);
            let d = letterbox((r.w, r.h), self.area.out);
            self.telemetry
                .set_area(covered_area(rect(r), rect(d), self.area.out));
        }
    }
}

/// The copy of the screen to NV12: straight to a texture of the encoder, or read back, or all of it in memory.
struct Convert {
    pool: Option<Pool>,
    out: (u32, u32),
    /// For the size of the copy, which may grow.
    card: Option<Converter>,
    broken: bool,
    nv12: Option<(ID3D11Texture2D, ID3D11Texture2D)>,
    bgra: Option<(ID3D11Texture2D, (u32, u32))>,
    buf: Vec<u8>,
}
// SAFETY: moves once, to the capture thread, before it is used.
unsafe impl Send for Convert {}
impl Convert {
    fn new(pool: Option<Pool>, out: (u32, u32)) -> Self {
        Self {
            pool,
            out,
            card: None,
            broken: false,
            nv12: None,
            bgra: None,
            buf: vec![],
        }
    }
    /// `None` when the encoder has not given back any texture yet.
    fn picture(&mut self, d: &D3d, own: &Copy) -> sys::Result<Option<IMFSample>> {
        let tex = out(own.tex.as_ref(), "textura")?;
        let from = PxRect::new(0, 0, even(own.valid.0), even(own.valid.1));
        let to = letterbox((from.w, from.h), self.out);
        if d.video && !self.broken {
            if self.pool.is_some() {
                match self.pool_picture(d, tex, own.size, from, to) {
                    Ok(s) => return Ok(s),
                    Err(e) => {
                        // The encoders of the cards take memory too.
                        tracing::warn!("textures refused, reading back from now on: {e}");
                        self.pool = None;
                    }
                }
            }
            match self.read_back(d, tex, own.size, from, to) {
                Ok(s) => return Ok(Some(s)),
                Err(e) => {
                    tracing::warn!("conversion on the card failed, in memory from now on: {e}");
                    self.broken = true;
                }
            }
        }
        self.in_memory(d, tex, own, to).map(Some)
    }
    fn converter(&mut self, d: &D3d, src: (u32, u32)) -> sys::Result<&mut Converter> {
        if self.card.as_ref().is_none_or(|c| c.src != src) {
            self.card = Some(Converter::new(d, Input::Bgra, src, self.out)?);
        }
        out(self.card.as_mut(), "conversor")
    }
    fn pool_picture(
        &mut self,
        d: &D3d,
        tex: &ID3D11Texture2D,
        size: (u32, u32),
        from: PxRect,
        to: PxRect,
    ) -> sys::Result<Option<IMFSample>> {
        let Some((s, target, slice)) = out(self.pool.as_ref(), "texturas")?.acquire()? else {
            return Ok(None);
        };
        self.converter(d, size)?
            .convert((tex, 0), from, (&target, slice), to)?;
        Ok(Some(s))
    }
    fn read_back(
        &mut self,
        d: &D3d,
        tex: &ID3D11Texture2D,
        size: (u32, u32),
        from: PxRect,
        to: PxRect,
    ) -> sys::Result<IMFSample> {
        let (w, h) = self.out;
        if self.nv12.is_none() {
            self.nv12 = Some((
                d.texture(w, h, DXGI_FORMAT_NV12, TexUse::Render)?,
                d.texture(w, h, DXGI_FORMAT_NV12, TexUse::Readback)?,
            ));
        }
        let (target, staging) = out(self.nv12.clone(), "textura")?;
        self.converter(d, size)?
            .convert((tex, 0), from, (&target, 0), to)?;
        let mut ok = false;
        let s = d.read_back(&target, 0, &staging, |b, pitch| {
            sys::memory_sample(w as usize * h as usize * 3 / 2, |o| {
                let (y, uv) = b.split_at((pitch * h as usize).min(b.len()));
                ok = pack_nv12((y, pitch), (uv, pitch), (w as usize, h as usize), o);
            })
        })??;
        if ok {
            Ok(s)
        } else {
            Err(err("quadro incompleto"))
        }
    }
    /// Virtual machines have no video processor.
    fn in_memory(
        &mut self,
        d: &D3d,
        tex: &ID3D11Texture2D,
        own: &Copy,
        to: PxRect,
    ) -> sys::Result<IMFSample> {
        if self.bgra.as_ref().is_none_or(|b| b.1 != own.size) {
            let t = d.texture(
                own.size.0,
                own.size.1,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                TexUse::Readback,
            )?;
            self.bgra = Some((t, own.size));
        }
        let staging = &out(self.bgra.as_ref(), "textura")?.0;
        let (buf, size) = (&mut self.buf, self.out);
        let ok = d.read_back(tex, 0, staging, |b, pitch| {
            bgra_to_nv12(b, pitch, own.valid, size, to, buf)
        })?;
        if !ok {
            return Err(err("quadro incompleto"));
        }
        sys::memory_sample(self.buf.len(), |o| o.copy_from_slice(&self.buf))
    }
}
