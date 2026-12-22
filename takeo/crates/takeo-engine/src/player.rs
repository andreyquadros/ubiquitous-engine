//! The preview: which picture now, with its video frames decoded ahead and the sound as the clock.
//!
//! Nothing here makes the caller wait. The interface asks for the current picture as often as it likes; three
//! threads keep up with it: one prepares the scene and asks for video frames ahead of time, one mixes and
//! measures the sound after each edit, and one feeds the sound card.

use crate::decode::{Outlook, Pool, Shot};
use crate::sound::{default_device, Loudnesses, Opener, Speaker};
use crate::{ProjectDir, Result};
use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender};
use parking_lot::{Condvar, Mutex};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_core::model::Project;
use takeo_core::scene::{Frame, SceneContext, TelemetryMap, VideoRef};
use takeo_core::telemetry::Telemetry;
use takeo_core::time::{frame_to_us, Us, MS, SEC};
use takeo_core::timeline::TimelineMap;
use takeo_media::mixer::{AudioPool, Mixer};
use takeo_media::{DecodeOptions, Nv12Frame};
use takeo_render::FrameSource;

/// Pictures per second that are prepared.
const FPS: u32 = 60;
/// How far ahead the video is decoded while playing. Memory may shorten it.
const AHEAD: Us = 600 * MS;
/// Kept ready while paused, so that playing starts at once.
const AHEAD_PAUSED: Us = 150 * MS;
/// Decoded frames kept, in bytes. Half of it is for what comes, half for what has just passed.
const MEMORY: usize = 384 << 20;
/// Wait after the last edit before listening to the whole project again.
const QUIET: Duration = Duration::from_millis(1500);

/// Plays a project in real time: decodes ahead on its own threads, plays the mixed sound and answers "which
/// frame now?" without ever blocking the interface.
pub struct Player {
    shared: Arc<Shared>,
    speaker: Arc<Speaker>,
    mix: Option<Sender<Arc<Project>>>,
    source: Source,
    size: (u32, u32),
    duration: Us,
    project: Arc<Project>,
}

struct Shared {
    dir: ProjectDir,
    scene: Mutex<Arc<SceneContext>>,
    want: Mutex<Want>,
    wake: Condvar,
    cache: Mutex<Cache>,
    /// The last picture drawn lacked something.
    lacking: AtomicBool,
    repaint: AtomicBool,
    playing: AtomicBool,
    warnings: Mutex<Vec<String>>,
}
/// Orders for the thread that looks ahead.
struct Want {
    project: Option<Arc<Project>>,
    jumped: bool,
    side: u32,
    quit: bool,
}
impl Shared {
    fn warn(&self, w: String) {
        let mut all = self.warnings.lock();
        if !all.contains(&w) {
            tracing::warn!("{w}");
            all.push(w);
        }
    }
}

impl Player {
    pub fn new(dir: ProjectDir, p: Arc<Project>) -> Result<Self> {
        Self::with_output(dir, p, default_device())
    }
    fn with_output(dir: ProjectDir, p: Arc<Project>, open: Opener) -> Result<Self> {
        let mut hands = Hands::default();
        let mut warnings = vec![];
        let scene = Arc::new(SceneContext::new(
            p.clone(),
            &hands.of(&dir, &p, &mut |w| warnings.push(w)),
        ));
        let size = (1280, 720);
        let shared = Arc::new(Shared {
            dir: dir.clone(),
            want: Mutex::new(Want {
                project: None,
                jumped: true,
                side: decode_side(size),
                quit: false,
            }),
            wake: Condvar::new(),
            cache: Mutex::new(Cache::new(decode_side(size))),
            lacking: AtomicBool::new(true),
            repaint: AtomicBool::new(true),
            playing: AtomicBool::new(false),
            warnings: Mutex::new(warnings),
            scene: Mutex::new(scene.clone()),
        });
        let speaker = Arc::new(Speaker::new(open)?);
        let (tx, rx) = unbounded();
        // It only refuses after the receiver is dropped, below.
        let _ = tx.send(p.clone());
        let (a, b) = (shared.clone(), speaker.clone());
        std::thread::Builder::new()
            .name("takeo-ahead".into())
            .spawn(move || look_ahead(&a, &b, hands))?;
        let (a, b) = (shared.clone(), speaker.clone());
        std::thread::Builder::new()
            .name("takeo-mix".into())
            .spawn(move || mix(&a, &b, &rx))?;
        Ok(Self {
            source: Source {
                shared: shared.clone(),
                shown: HashMap::new(),
            },
            duration: scene.duration(),
            shared,
            speaker,
            mix: Some(tx),
            size,
            project: p,
        })
    }

    /// After an edit. Keeps the position and whatever was already decoded.
    pub fn set_project(&mut self, p: Arc<Project>) {
        if Arc::ptr_eq(&p, &self.project) {
            return;
        }
        self.duration = TimelineMap::new(&p).duration;
        if self.position() >= self.duration {
            let end = self.duration;
            self.seek(end);
        }
        self.project = p.clone();
        self.tell(|w| w.project = Some(p.clone()));
        if let Some(tx) = &self.mix {
            // The thread lives as long as this sender.
            let _ = tx.send(p);
        }
    }
    fn tell(&self, f: impl FnOnce(&mut Want)) {
        f(&mut self.shared.want.lock());
        self.shared.wake.notify_all();
    }
    /// From the current position, or from the start when it is at the end.
    pub fn play(&mut self) {
        if self.duration <= 0 || self.playing() {
            return;
        }
        let at = self.position();
        let at = if at >= self.duration { 0 } else { at };
        self.shared.playing.store(true, Ordering::Relaxed);
        self.speaker.play(at);
        self.tell(|w| w.jumped |= at == 0);
    }
    pub fn pause(&mut self) {
        let at = self.position();
        self.shared.playing.store(false, Ordering::Relaxed);
        self.speaker.pause();
        self.speaker.seek(at);
        self.shared.repaint.store(true, Ordering::Relaxed);
        self.tell(|w| w.jumped = true);
    }
    pub fn playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed) && self.speaker.position() < self.duration
    }
    pub fn seek(&mut self, t: Us) {
        let t = t.clamp(0, self.duration.max(0));
        if self.shared.playing.load(Ordering::Relaxed) && !self.playing() {
            // It had played to the end: moving away does not start it again.
            self.shared.playing.store(false, Ordering::Relaxed);
            self.speaker.pause();
        }
        self.speaker.seek(t);
        self.shared.repaint.store(true, Ordering::Relaxed);
        self.tell(|w| w.jumped = true);
    }
    /// Current timeline time; the sound card is the master clock while playing.
    pub fn position(&self) -> Us {
        self.speaker.position().clamp(0, self.duration.max(0))
    }
    pub fn duration(&self) -> Us {
        self.duration
    }
    /// Size of the preview in pixels, so decoding is no larger than what is shown.
    pub fn set_preview_size(&mut self, w: u32, h: u32) {
        let size = (w.clamp(2, 4096), h.clamp(2, 4096));
        if size == self.size {
            return;
        }
        self.size = size;
        self.shared.repaint.store(true, Ordering::Relaxed);
        let side = decode_side(size);
        self.tell(|w| {
            // A paused picture is decoded again at the new size.
            w.jumped |= w.side != side;
            w.side = side;
        });
    }
    /// The picture for now, and where its video frames are (the newest decoded one when the exact one is late).
    pub fn frame(&mut self) -> (Frame, &mut dyn FrameSource) {
        if self.shared.playing.load(Ordering::Relaxed) && !self.playing() {
            // The end: rests on the last picture.
            self.pause();
        }
        let scene = self.shared.scene.lock().clone();
        // Before looking for the frames, so that one that arrives meanwhile asks for another drawing.
        self.shared.lacking.store(false, Ordering::Release);
        self.shared.repaint.store(false, Ordering::Release);
        let (w, h) = fit(&scene.project, self.size);
        let frame = scene.frame(self.position(), w, h, true);
        (frame, &mut self.source)
    }
    /// True when a frame that was missing has arrived and the picture must be drawn again.
    pub fn needs_repaint(&self) -> bool {
        self.shared.repaint.load(Ordering::Acquire)
    }
    /// Files that cannot be read or heard, ready to show.
    pub fn warnings(&self) -> Vec<String> {
        self.shared.warnings.lock().clone()
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        self.speaker.pause();
        self.tell(|w| w.quit = true);
        drop(self.mix.take());
    }
}

/// The canvas of the project inside the area of the preview.
fn fit(p: &Project, (w, h): (u32, u32)) -> (u32, u32) {
    let (pw, ph) = p.output_size(1080);
    let k = (w as f64 / pw as f64).min(h as f64 / ph as f64);
    let even = |v: u32| ((v as f64 * k / 2.0).round() as u32 * 2).max(2);
    (even(pw), even(ph))
}
/// In steps, so that dragging the edge of the window does not reopen the files at every pixel.
fn decode_side((w, h): (u32, u32)) -> u32 {
    let side = w.max(h);
    [640, 960, 1280, 1920, 2560, 3840]
        .into_iter()
        .find(|s| *s >= side)
        .unwrap_or(4096)
}

/// The recorded movements, read once per file.
#[derive(Default)]
struct Hands(HashMap<String, Arc<Telemetry>>);
impl Hands {
    fn of(&mut self, dir: &ProjectDir, p: &Project, warn: &mut dyn FnMut(String)) -> TelemetryMap {
        let mut out = TelemetryMap::new();
        for t in &p.takes {
            let Some(path) = t.telemetry.as_ref().filter(|p| !p.is_empty()) else {
                continue;
            };
            let known = self.0.get(path).cloned();
            let tel = known.unwrap_or_else(|| {
                let tel = Arc::new(dir.read_telemetry(path).unwrap_or_else(|e| {
                    warn(format!(
                        "Os movimentos do mouse não puderam ser lidos ({path}): {e:#}"
                    ));
                    Telemetry::default()
                }));
                self.0.insert(path.clone(), tel.clone());
                tel
            });
            out.insert(t.id.clone(), tel);
        }
        out
    }
}

// ------------------------------------------------------------------------------------- decoded frames

struct Cached {
    shot: Shot,
    side: u32,
    age: u64,
}
struct Cache {
    /// By file and time of the frame.
    files: HashMap<String, BTreeMap<Us, Cached>>,
    bytes: usize,
    limit: usize,
    clock: u64,
    /// Size that is wanted now; frames of another size only fill in.
    side: u32,
}
fn weight(f: &Nv12Frame) -> usize {
    f.y.len() + f.uv.len()
}
impl Cache {
    fn new(side: u32) -> Self {
        Self {
            files: HashMap::new(),
            bytes: 0,
            limit: MEMORY,
            clock: 0,
            side,
        }
    }
    /// The frame on screen at `t`, and whether it is the exact one.
    fn get(&self, r: &VideoRef) -> Option<(&Shot, bool)> {
        let all = self.files.get(&r.path)?;
        let early = crate::decode::EARLY;
        let before = all.range(..=r.t.saturating_add(early)).next_back();
        if let Some((_, c)) = before.filter(|(_, c)| c.shot.covers(r.t)) {
            return Some((&c.shot, c.side == self.side));
        }
        // The first frame of the file also covers what comes before it.
        let after = all.range(r.t..).next();
        if let Some((_, c)) = after.filter(|(_, c)| c.shot.covers(r.t)) {
            return Some((&c.shot, c.side == self.side));
        }
        before.or(after).map(|(_, c)| (&c.shot, false))
    }
    fn has(&mut self, r: &VideoRef) -> bool {
        self.clock += 1;
        let Some((shot, true)) = self.get(r) else {
            return false;
        };
        let (pts, clock) = (shot.frame.pts, self.clock);
        if let Some(c) = self.files.get_mut(&r.path).and_then(|f| f.get_mut(&pts)) {
            c.age = clock;
        }
        true
    }
    fn put(&mut self, path: &str, shot: Shot, side: u32) {
        self.clock += 1;
        let (pts, w) = (shot.frame.pts, weight(&shot.frame));
        let c = Cached {
            shot,
            side,
            age: self.clock,
        };
        let old = self.files.entry(path.into()).or_default().insert(pts, c);
        self.bytes += w;
        self.bytes -= old.map_or(0, |o| weight(&o.shot.frame));
        // Frames arrive in the order they are played, so the oldest arrival is the furthest behind.
        while self.bytes > self.limit {
            let oldest = self
                .files
                .iter()
                .flat_map(|(p, f)| f.iter().map(move |(t, c)| (c.age, p, *t)))
                .min_by_key(|x| x.0)
                .map(|(_, p, t)| (p.clone(), t));
            let Some((p, t)) = oldest else { break };
            if let Some(c) = self.files.get_mut(&p).and_then(|f| f.remove(&t)) {
                self.bytes -= weight(&c.shot.frame);
            }
        }
    }
}

struct Source {
    shared: Arc<Shared>,
    /// Last frame given for each file: better an old picture than a hole.
    shown: HashMap<String, Arc<Nv12Frame>>,
}
impl FrameSource for Source {
    fn frame(&mut self, r: &VideoRef) -> Option<Arc<Nv12Frame>> {
        let found = self
            .shared
            .cache
            .lock()
            .get(r)
            .map(|(s, exact)| (s.frame.clone(), exact));
        if !matches!(found, Some((_, true))) {
            self.shared.lacking.store(true, Ordering::Release);
        }
        match found {
            Some((f, _)) => {
                self.shown.insert(r.path.clone(), f.clone());
                Some(f)
            }
            None => self.shown.get(&r.path).cloned(),
        }
    }
}

// --------------------------------------------------------------------------------------- looking ahead

/// Counts a request until it is answered or dropped.
struct Pending(Arc<AtomicUsize>);
impl Pending {
    fn new(n: &Arc<AtomicUsize>) -> Self {
        n.fetch_add(1, Ordering::Relaxed);
        Self(n.clone())
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn look_ahead(shared: &Arc<Shared>, speaker: &Speaker, mut hands: Hands) {
    let mut side = shared.want.lock().side;
    let options = |side| DecodeOptions { max_size: Some(side) };
    let mut pool = Pool::new(shared.dir.clone(), options(side));
    let mut scene = shared.scene.lock().clone();
    let mut outlook = Outlook::new(&scene, 0);
    // Next moment to prepare, and the grid it is on (0 = the exact position).
    let mut next: Us = 0;
    let pending = Arc::new(AtomicUsize::new(0));
    loop {
        let (project, jumped) = {
            let mut w = shared.want.lock();
            if w.project.is_none() && !w.jumped && !w.quit && w.side == side {
                let nap = if shared.playing.load(Ordering::Relaxed) || pending.load(Ordering::Relaxed) > 0 {
                    Duration::from_millis(8)
                } else {
                    Duration::from_millis(500)
                };
                shared.wake.wait_for(&mut w, nap);
            }
            if w.quit {
                return;
            }
            if w.side != side {
                side = w.side;
                pool.set_options(options(side));
                shared.cache.lock().side = side;
            }
            (w.project.take(), std::mem::take(&mut w.jumped))
        };
        let position = speaker.position();
        if let Some(p) = &project {
            let telemetry = hands.of(&shared.dir, p, &mut |w| shared.warn(w));
            scene = Arc::new(SceneContext::new(p.clone(), &telemetry));
            *shared.scene.lock() = scene.clone();
            shared.repaint.store(true, Ordering::Release);
        }
        if jumped {
            pool.abandon();
        }
        let playing = shared.playing.load(Ordering::Relaxed);
        if jumped || project.is_some() || next < position {
            next = position;
            outlook = Outlook::new(&scene, position);
        }
        let bytes_ahead = {
            let c = shared.cache.lock();
            let (n, b) = (c.files.values().map(BTreeMap::len).sum::<usize>(), c.bytes);
            b.checked_div(n).unwrap_or(side as usize * side as usize)
        };
        let room = (MEMORY / 2 / bytes_ahead.max(1)).max(4);
        let until = (position + if playing { AHEAD } else { AHEAD_PAUSED }).min(scene.duration() - 1);
        while next <= until.max(position) && pending.load(Ordering::Relaxed) < room {
            pool.tick();
            for r in scene.frame(next, 64, 64, false).videos() {
                if shared.cache.lock().has(&r) {
                    continue;
                }
                let guard = Pending::new(&pending);
                let (shared, path) = (shared.clone(), r.path.clone());
                pool.request(
                    &r,
                    Box::new(move |a| {
                        match a {
                            Ok(Some(shot)) => shared.cache.lock().put(&path, shot, side),
                            Ok(None) => shared.warn(format!("{path} não tem nenhum quadro.")),
                            Err(e) => shared.warn(format!("Não foi possível ler {path}: {e}")),
                        }
                        drop(guard);
                        if shared.lacking.swap(false, Ordering::AcqRel) {
                            shared.repaint.store(true, Ordering::Release);
                        }
                    }),
                );
            }
            outlook.advance(&scene, next, &mut pool);
            // Off the exact position and onto the grid of the pictures that follow.
            next = frame_to_us((next as i128 * FPS as i128 / SEC as i128) as u64 + 1, FPS).max(next + 1);
        }
    }
}

// ----------------------------------------------------------------------------------------------- sound

/// Prepares the sound of each version of the project, and measures it when things calm down.
fn mix(shared: &Shared, speaker: &Speaker, rx: &Receiver<Arc<Project>>) {
    let pool = AudioPool::new(Some(shared.dir.cache_dir()));
    let known = Loudnesses::of(&shared.dir);
    let mut unmeasured: Option<Mixer> = None;
    loop {
        let next = match &unmeasured {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(_) => rx.recv_timeout(QUIET),
        };
        let mut p = match next {
            Ok(p) => p,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                // Measuring uses every core: not while something plays.
                if !shared.playing.load(Ordering::Relaxed) {
                    unmeasured = unmeasured.and_then(|m| measure(shared, speaker, &known, m, rx));
                }
                continue;
            }
        };
        // Only the newest edit matters.
        while let Ok(newer) = rx.try_recv() {
            p = newer;
        }
        let map = TimelineMap::new(&p);
        let dir = &shared.dir;
        match Mixer::new(&pool, &p, &map, &|f| dir.resolve(f), &AtomicBool::new(false)) {
            Ok(mut m) => {
                for w in m.warnings() {
                    shared.warn(format!("Som deixado de fora: {w}"));
                }
                let l = known.get(m.fingerprint());
                if let Some(l) = l {
                    m.set_loudness(l);
                }
                speaker.set_mixer(m.twin());
                unmeasured = l.is_none().then_some(m);
            }
            Err(e) => shared.warn(format!("Não foi possível preparar o som: {e}")),
        }
    }
}
/// Gives the mixer back when it was interrupted and has to be tried again.
fn measure(
    shared: &Shared,
    speaker: &Speaker,
    known: &Loudnesses,
    mut m: Mixer,
    rx: &Receiver<Arc<Project>>,
) -> Option<Mixer> {
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                if shared.playing.load(Ordering::Relaxed) || !rx.is_empty() || shared.want.lock().quit {
                    cancel.store(true, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        });
        let r = known.ensure(&mut m, &mut |_| {}, &cancel);
        done.store(true, Ordering::Relaxed);
        match r {
            Ok(()) => {
                tracing::debug!(took = ?started.elapsed(), loudness = ?m.loudness(), "sound measured");
                speaker.set_loudness(m.fingerprint(), m.loudness());
                None
            }
            Err(_) if cancel.load(Ordering::Relaxed) => Some(m),
            Err(e) => {
                shared.warn(format!("Não foi possível medir o volume: {e:#}"));
                None
            }
        }
    })
}
