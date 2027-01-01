//! What every operating system shares: one clock for all tracks, gapless audio files, telemetry and the
//! `Recording` handle. A backend only has to deliver samples stamped with the host clock.

// The development backend uses only part of what the real ones need.
#![cfg_attr(target_os = "linux", allow(dead_code))]

use crate::watch::{Now, Watch};
use crate::{
    CameraView, CaptureError, Extra, InkEvent, Level, Parts, Permission, PermissionState, RecordConfig,
    RecordStatus, Recording, Result, Starts,
};
use crossbeam_channel::Sender;
use parking_lot::Mutex;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_core::geom::{Rect, Vec2};
use takeo_core::ink::{BoardSpan, InkPoint, InkStroke, InkTool};
use takeo_core::model::{new_id, MediaRef, Take};
use takeo_core::telemetry::{
    Button, Click, CursorSample, CursorShape, FullscreenChange, KeyPress, Scroll, ShapeChange, Telemetry,
};
use takeo_core::time::{TimeRange, Us, MS, SEC};
use takeo_media::{ColorSpace, Nv12Frame};

/// Host clock to take time. One instance is shared by screen, camera, audio and telemetry, so the tracks are
/// in sync by construction and a pause cuts all of them alike. Any monotonic nanosecond clock serves, as long as
/// every track of a recording uses the same one.
#[derive(Default)]
pub struct SessionClock(Mutex<ClockState>);
#[derive(Default)]
struct ClockState {
    t0: Option<i64>,
    pauses: Vec<(i64, Option<i64>)>,
    sleep: Option<Sleep>,
}
/// The host clock now, and how much of its time the computer spent asleep, in nanoseconds.
type Awake = Box<dyn Fn() -> (i64, i64) + Send>;
struct Sleep {
    read: Awake,
    last: (i64, i64),
}
impl ClockState {
    /// Time asleep since the last look becomes a pause. The capture looks many times a second, so it begins where
    /// the last look was.
    fn wake(&mut self) {
        let Some(s) = &mut self.sleep else { return };
        let now = (s.read)();
        let (from, before) = std::mem::replace(&mut s.last, now);
        let asleep = now.1 - before;
        let open = self.pauses.last().is_some_and(|p| p.1.is_none());
        // The two clocks of the system tick apart: less than this is only their difference.
        if asleep > 1_000_000_000 && self.t0.is_some() && !open {
            self.pauses.push((from, Some((from + asleep).min(now.0))));
        }
    }
}
impl SessionClock {
    /// For a host clock that goes on while the computer sleeps, when nothing is recorded. The one of macOS stops.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn watch_sleep(&self, read: Awake) {
        let last = read();
        self.0.lock().sleep = Some(Sleep { read, last });
    }
    /// Called with the first screen frame; later calls are ignored.
    pub fn anchor(&self, host_ns: i64) {
        let mut s = self.0.lock();
        s.wake();
        s.t0.get_or_insert(host_ns);
    }
    pub fn anchored(&self) -> bool {
        self.0.lock().t0.is_some()
    }
    pub fn pause(&self, host_ns: i64) {
        let mut s = self.0.lock();
        s.wake();
        if s.pauses.last().is_none_or(|p| p.1.is_some()) {
            s.pauses.push((host_ns, None));
        }
    }
    pub fn resume(&self, host_ns: i64) {
        let mut s = self.0.lock();
        s.wake();
        if let Some((a, b @ None)) = s.pauses.last_mut() {
            *b = Some(host_ns.max(*a));
        }
    }
    pub fn paused(&self) -> bool {
        self.0.lock().pauses.last().is_some_and(|p| p.1.is_none())
    }
    /// Take time (ns) of a sample, or `None` if it was captured before the start or during a pause. It decides by
    /// capture time, so what is delivered late around a pause still lands right, and the result strictly
    /// increases: the system encoders die on a timestamp that does not.
    pub fn map(&self, host_ns: i64) -> Option<i64> {
        let mut s = self.0.lock();
        s.wake();
        let mut t = host_ns.checked_sub(s.t0?)?;
        for &(a, b) in &s.pauses {
            if host_ns < a {
                break;
            }
            match b {
                Some(b) if host_ns >= b => t -= b - a,
                _ => return None,
            }
        }
        (t >= 0).then_some(t)
    }
    /// Like `map` but total: 0 before the start, frozen inside a pause.
    pub fn position(&self, host_ns: i64) -> i64 {
        let mut s = self.0.lock();
        s.wake();
        let Some(t0) = s.t0 else { return 0 };
        let mut t = host_ns - t0;
        for &(a, b) in &s.pauses {
            if host_ns < a {
                break;
            }
            t -= b.unwrap_or(host_ns).min(host_ns) - a;
        }
        t.max(0)
    }
}

// --------------------------------------------------------------------------------------------- audio

pub const RATE: u32 = 48_000;

/// Turns stamped chunks into one gapless stream: missing time becomes silence, overlaps are trimmed and jitter
/// below the tolerance is ignored. A quiet computer may deliver no system audio at all.
struct Aligner {
    /// The first is the time where the file begins.
    next: i64,
}
#[derive(Debug, PartialEq)]
struct Place {
    silence: usize,
    skip: usize,
}
impl Aligner {
    const TOLERANCE: i64 = RATE as i64 / 50;
    fn place(&mut self, t_ns: i64, frames: usize) -> Place {
        let d = ns_to_frames(t_ns) - self.next;
        let p = if d > Self::TOLERANCE {
            Place {
                silence: d as usize,
                skip: 0,
            }
        } else if d < -Self::TOLERANCE {
            Place {
                silence: 0,
                skip: ((-d) as usize).min(frames),
            }
        } else {
            Place { silence: 0, skip: 0 }
        };
        self.next += (p.silence + frames - p.skip) as i64;
        p
    }
}
fn ns_to_frames(ns: i64) -> i64 {
    (ns as i128 * RATE as i128 / 1_000_000_000) as i64
}

/// Writes one audio track as 16-bit stereo 48 kHz WAV. WAV on purpose: if the computer loses power, everything
/// but the header survives, and the header is refreshed every few seconds.
///
/// Every recording has one for each sound, but the file only exists from the moment a device works: what was left out
/// may be turned on in the middle.
pub struct AudioTrack {
    clock: Arc<SessionClock>,
    path: PathBuf,
    file: Mutex<AudioFile>,
    level: Peak,
    /// Who gives the sound: the turn of its `Feed`, and the device. No device when nobody does.
    source: Mutex<(u32, Option<String>)>,
    turns: AtomicU32,
    began: Arc<Mutex<Option<Us>>>,
    lost: AtomicU64,
    trouble: Trouble,
}
enum AudioFile {
    Closed,
    Open(Sender<(i64, Vec<f32>)>, JoinHandle<std::io::Result<u64>>),
    /// The recording is over. A device that comes too late begins nothing.
    Over,
}
impl AudioTrack {
    pub fn new(path: PathBuf, clock: Arc<SessionClock>) -> Self {
        Self {
            clock,
            path,
            file: Mutex::new(AudioFile::Closed),
            level: Peak::default(),
            source: Mutex::default(),
            turns: AtomicU32::new(0),
            began: Arc::default(),
            lost: AtomicU64::new(0),
            trouble: Trouble::default(),
        }
    }
    /// For a device that is about to start.
    pub fn feed(self: &Arc<Self>) -> Feed {
        Feed {
            track: self.clone(),
            turn: self.turns.fetch_add(1, Relaxed) + 1,
        }
    }
    /// The device that gives the sound now, by its id.
    pub fn source(&self) -> Option<String> {
        self.source.lock().1.clone()
    }
    /// Take time of the first sample, when that is not the beginning: a file opened in the middle of a take does not
    /// carry the hours before it as silence.
    pub fn began(&self) -> Option<Us> {
        *self.began.lock()
    }
    fn open(&self) -> std::io::Result<()> {
        let mut file = self.file.lock();
        if !matches!(*file, AudioFile::Closed) {
            return Ok(());
        }
        let late = self.clock.anchored();
        let begin = || {
            let mut wav = WavWriter::new(File::create(&self.path)?)?;
            wav.trouble = self.trouble.clone();
            let began = self.began.clone();
            // About ten seconds of buffers: the callback of the audio device must never wait for the disk.
            let (tx, rx) = crossbeam_channel::bounded::<(i64, Vec<f32>)>(1000);
            let write = move || {
                let mut al = (!late).then_some(Aligner { next: 0 });
                for (t, pcm) in rx {
                    let p = al
                        .get_or_insert_with(|| {
                            *began.lock() = Some(t / 1000);
                            Aligner {
                                next: ns_to_frames(t),
                            }
                        })
                        .place(t, pcm.len() / 2);
                    wav.silence(p.silence);
                    wav.write(&pcm[p.skip * 2..]);
                }
                wav.finish()
            };
            let thread = std::thread::Builder::new()
                .name("takeo-audio".into())
                .spawn(write)?;
            Ok((tx, thread))
        };
        let (tx, thread) = begin().inspect_err(|_: &std::io::Error| {
            let _ = std::fs::remove_file(&self.path);
        })?;
        *file = AudioFile::Open(tx, thread);
        Ok(())
    }
    fn push(&self, host_ns: i64, pcm: &[f32]) {
        self.level.push(pcm.iter().fold(0f32, |m, v| m.max(v.abs())));
        let frames = pcm.len() / 2;
        // A chunk that starts before the anchor but ends after it: drop only the early part.
        let Some((t, skip)) = (0..frames).step_by(48).find_map(|i| {
            Some((
                self.clock.map(host_ns + i as i64 * 1_000_000_000 / RATE as i64)?,
                i,
            ))
        }) else {
            return;
        };
        if let AudioFile::Open(tx, _) = &*self.file.lock() {
            if tx.try_send((t, pcm[skip * 2..frames * 2].to_vec())).is_err() {
                self.lost.fetch_add(1, Relaxed);
            }
        }
    }
    pub fn level(&self) -> f32 {
        self.level.now()
    }
    /// The sound is not reaching the disk now: why. It goes on by itself when the disk lets it.
    pub fn trouble(&self) -> Option<String> {
        self.trouble.lock().clone()
    }
    /// `None` when not a single sample arrived, and then there is no file either.
    pub fn finish(&self) -> Result<Option<MediaRef>> {
        let file = std::mem::replace(&mut *self.file.lock(), AudioFile::Over);
        let AudioFile::Open(tx, thread) = file else {
            return Ok(None);
        };
        drop(tx);
        let written = thread
            .join()
            .map_err(|_| CaptureError::Backend("a gravação do áudio foi interrompida".into()))??;
        let lost = self.lost.load(Relaxed);
        if lost > 0 {
            tracing::warn!(lost, path = %self.path.display(), "audio chunks lost: disk too slow");
        }
        if written == 0 {
            let _ = std::fs::remove_file(&self.path);
            return Ok(None);
        }
        Ok(Some(MediaRef {
            offset: self.began().unwrap_or(0),
            ..MediaRef::new(file_name(&self.path))
        }))
    }
}

/// How one device gives its sound to a track. Another one may take its place in the middle of a take: the one before
/// goes on until the new one works, and is no longer heard after that.
#[derive(Clone)]
pub struct Feed {
    track: Arc<AudioTrack>,
    turn: u32,
}
impl Feed {
    /// The device works: the track is its own from now on.
    pub fn works(&self, device: &str) -> std::io::Result<()> {
        self.track.open()?;
        let mut source = self.track.source.lock();
        if source.0 <= self.turn {
            *source = (self.turn, Some(device.into()));
            // What is left there was heard by another one.
            self.track.level.clear();
        }
        Ok(())
    }
    /// It gives nothing any more, and nobody looks for it.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn gone(&self) {
        let mut source = self.track.source.lock();
        if source.0 == self.turn {
            source.1 = None;
        }
    }
    /// Interleaved stereo f32 at 48 kHz; `host_ns` is the capture time of the first sample.
    pub fn push(&self, host_ns: i64, pcm: &[f32]) {
        if self.track.source.lock().0 == self.turn {
            self.track.push(host_ns, pcm);
        }
    }
}

/// Every write says where it goes, so one that failed half way (the disk was full for a moment) is simply done again.
struct WavWriter<F> {
    f: F,
    /// Samples that are not on the disk yet, and where they go, in bytes of sound.
    buf: Vec<u8>,
    at: u64,
    /// Sound on the disk without a doubt.
    safe: u64,
    /// After a failure the next try waits for this much in the buffer.
    due: usize,
    header_at: u64,
    trouble: Trouble,
}
/// Why the last write failed, while it does.
type Trouble = Arc<Mutex<Option<String>>>;
impl<F: Write + Seek> WavWriter<F> {
    const HEADER: u64 = 44;
    const CHUNK: usize = 256 << 10;
    /// Over 40 s of waiting for the disk. Past this the oldest sound is lost, or a long recording would fill the memory.
    const MOST: usize = 8 << 20;
    fn new(f: F) -> std::io::Result<Self> {
        let mut w = Self {
            f,
            buf: vec![],
            at: 0,
            safe: 0,
            due: Self::CHUNK,
            header_at: 0,
            trouble: Trouble::default(),
        };
        w.header()?;
        Ok(w)
    }
    fn header(&mut self) -> std::io::Result<()> {
        // Sizes saturate: a file past 4 GB (over six hours) is still read to its end by our own reader.
        let data = u32::try_from(self.safe).unwrap_or(u32::MAX - 36);
        let mut h = Vec::with_capacity(Self::HEADER as usize);
        h.extend(b"RIFF");
        h.extend((data + 36).to_le_bytes());
        h.extend(b"WAVEfmt ");
        h.extend(16u32.to_le_bytes());
        h.extend(1u16.to_le_bytes());
        h.extend(2u16.to_le_bytes());
        h.extend(RATE.to_le_bytes());
        h.extend((RATE * 4).to_le_bytes());
        h.extend(4u16.to_le_bytes());
        h.extend(16u16.to_le_bytes());
        h.extend(b"data");
        h.extend(data.to_le_bytes());
        self.f.seek(SeekFrom::Start(0))?;
        self.f.write_all(&h)?;
        self.header_at = self.safe;
        Ok(())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.f.seek(SeekFrom::Start(Self::HEADER + self.at))?;
        self.f.write_all(&self.buf)?;
        self.at += self.buf.len() as u64;
        self.safe = self.at;
        self.buf.clear();
        if self.safe - self.header_at > 20 * RATE as u64 {
            self.header()?;
        }
        Ok(())
    }
    fn add(&mut self, bytes: impl IntoIterator<Item = u8>) {
        self.buf.extend(bytes);
        if self.buf.len() < self.due {
            return;
        }
        match self.flush() {
            Ok(()) => {
                self.due = Self::CHUNK;
                *self.trouble.lock() = None;
            }
            Err(e) => {
                let mut t = self.trouble.lock();
                if t.is_none() {
                    tracing::error!("audio file: {e}");
                }
                *t = Some(e.to_string());
                if self.buf.len() >= Self::MOST {
                    // Skipped in the file too, where it reads as silence: what comes after stays in step.
                    self.at += self.buf.len() as u64;
                    self.buf.clear();
                }
                self.due = self.buf.len() + Self::CHUNK;
            }
        }
    }
    fn write(&mut self, pcm: &[f32]) {
        self.add(
            pcm.iter()
                .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()),
        );
    }
    fn silence(&mut self, mut frames: usize) {
        while frames > 0 {
            let n = frames.min(1024);
            self.add(std::iter::repeat_n(0, n * 4));
            frames -= n;
        }
    }
    /// Frames in the file. An error only when there is nothing in it: a track without its end is still a voice.
    fn finish(mut self) -> std::io::Result<u64> {
        let r = self.flush().and_then(|()| self.header());
        match r {
            Err(e) if self.safe == 0 => Err(e),
            Err(e) => {
                tracing::error!("the end of an audio file was lost: {e}");
                if let Err(e) = self.header() {
                    tracing::warn!("header of an audio file: {e}");
                }
                Ok(self.safe / 4)
            }
            Ok(()) => Ok(self.safe / 4),
        }
    }
}

// ----------------------------------------------------------------------------------------- telemetry

/// Input as the system reports it, in global desktop coordinates.
#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    Move(Vec2),
    Down(Button, Vec2),
    Up(Button),
    Scroll(f32),
    /// Only shortcuts and named keys. Backends must turn everything else into `Typing`.
    Key(Vec<String>),
    /// Something was typed; what, is not recorded.
    Typing,
    Shape(CursorShape),
    /// The window in front covers (or stopped covering) its whole display.
    Fullscreen(bool),
}

fn erase_all(ink: &mut [InkStroke], t: Us) {
    for s in ink.iter_mut().filter(|s| s.erased.is_none()) {
        s.erased = Some(t);
    }
}

/// Collects input and converts it to positions inside the recorded area.
pub struct TelemetryBuilder {
    clock: Arc<SessionClock>,
    state: Mutex<TelemetryState>,
}
struct TelemetryState {
    area: Rect,
    /// The last stroke is still under the pen.
    drawing: bool,
    /// Since the last copy on the disk.
    changed: bool,
    out: Telemetry,
}
impl TelemetryBuilder {
    /// `area` is the recorded rectangle in global coordinates.
    pub fn new(clock: Arc<SessionClock>, area: Rect, scale: f32) -> Self {
        Self {
            clock,
            state: Mutex::new(TelemetryState {
                area,
                drawing: false,
                changed: false,
                out: Telemetry {
                    scale,
                    ..Default::default()
                },
            }),
        }
    }
    /// The recorded window moved.
    pub fn set_area(&self, area: Rect) {
        self.state.lock().area = area;
    }
    pub fn push(&self, host_ns: i64, e: InputEvent) {
        let mut s = self.state.lock();
        // A button released, or a shape changed, during a pause still matters afterwards.
        let t = match (self.clock.map(host_ns), &e) {
            (Some(t), _) => t,
            (None, InputEvent::Up(_) | InputEvent::Shape(_) | InputEvent::Fullscreen(_)) => {
                self.clock.position(host_ns)
            }
            _ => return,
        } / 1000;
        s.changed = true;
        let area = s.area;
        let norm = |p: Vec2| Vec2::new((p.x - area.x) / area.w.max(1.0), (p.y - area.y) / area.h.max(1.0));
        let o = &mut s.out;
        match e {
            InputEvent::Move(p) => {
                let p = norm(p);
                // Resting cursors are sampled ten times a second at most: a long take stays small.
                let keep = o.cursor.last().is_none_or(|l| {
                    t > l.t && ((l.x - p.x).abs() + (l.y - p.y).abs() > 1e-5 || t - l.t > 100 * MS)
                });
                if keep {
                    o.cursor.push(CursorSample { t, x: p.x, y: p.y });
                }
            }
            InputEvent::Down(button, p) => {
                let p = norm(p);
                if Rect::UNIT.contains(p) {
                    o.clicks.push(Click {
                        t,
                        x: p.x,
                        y: p.y,
                        button,
                        up: t,
                    });
                }
            }
            InputEvent::Up(button) => {
                if let Some(c) = o.clicks.iter_mut().rev().find(|c| c.button == button) {
                    if c.up == c.t {
                        c.up = t.max(c.t);
                    }
                }
            }
            InputEvent::Scroll(dy) => match o.scrolls.last_mut() {
                Some(l) if t - l.t < 50 * MS => l.dy += dy,
                _ => o.scrolls.push(Scroll { t, dy }),
            },
            InputEvent::Key(keys) => {
                if !keys.is_empty() {
                    o.keys.push(KeyPress { t, keys });
                }
            }
            InputEvent::Typing => {
                if o.typing.last().is_none_or(|l| t - l > 200 * MS) {
                    o.typing.push(t);
                }
            }
            InputEvent::Fullscreen(on) => {
                if o.fullscreen.last().map_or(on, |l| l.on != on) {
                    o.fullscreen.push(FullscreenChange { t, on });
                }
            }
            InputEvent::Shape(shape) => {
                if o.shapes.last().is_none_or(|l| l.shape != shape) {
                    o.shapes.push(ShapeChange { t, shape });
                }
            }
        }
    }
    pub fn draw(&self, host_ns: i64, e: InkEvent) {
        let mut s = self.state.lock();
        s.changed = true;
        let t = self.clock.position(host_ns) / 1000;
        let area = s.area;
        let norm = |p: Vec2| Vec2::new((p.x - area.x) / area.w.max(1.0), (p.y - area.y) / area.h.max(1.0));
        let TelemetryState { out: o, drawing, .. } = &mut *s;
        match e {
            // During a pause people draw too, usually to prepare the picture: it shows up ready on resume.
            InkEvent::Begin {
                tool,
                color,
                width,
                at,
            } => {
                let p = norm(at);
                *drawing = true;
                o.ink.push(InkStroke {
                    tool,
                    color,
                    width: if width.is_finite() {
                        width.clamp(0.0005, 0.2)
                    } else {
                        0.006
                    },
                    points: vec![InkPoint { t, x: p.x, y: p.y }],
                    erased: None,
                });
            }
            InkEvent::Extend(at) => {
                let Some(stroke) = o.ink.last_mut().filter(|_| *drawing) else {
                    return;
                };
                let p = norm(at);
                let point = InkPoint { t, x: p.x, y: p.y };
                let freehand = matches!(stroke.tool, InkTool::Pen | InkTool::Highlighter);
                if !freehand {
                    stroke.points.truncate(1);
                    stroke.points.push(point);
                } else if stroke
                    .points
                    .last()
                    .is_none_or(|l| (l.x - p.x).abs() + (l.y - p.y).abs() > 5e-4)
                {
                    stroke.points.push(point);
                }
            }
            InkEvent::End => *drawing = false,
            InkEvent::Undo => {
                *drawing = false;
                if let Some(i) = o.ink.iter().rposition(|i| i.erased.is_none()) {
                    o.ink[i].erased = Some(t);
                }
            }
            InkEvent::Clear => {
                *drawing = false;
                erase_all(&mut o.ink, t);
            }
            InkEvent::Board(style) => {
                *drawing = false;
                if let Some(open) = o.boards.last_mut().filter(|b| b.end == Us::MAX) {
                    if Some(open.style) == style {
                        return;
                    }
                    open.end = t;
                    // Another style is the same board: the drawing stays.
                    if style.is_none() {
                        erase_all(&mut o.ink, t);
                    }
                } else if style.is_some() {
                    // Marks made for the screen make no sense on the board.
                    erase_all(&mut o.ink, t);
                }
                if let Some(style) = style {
                    o.boards.push(BoardSpan {
                        start: t,
                        end: Us::MAX,
                        style,
                    });
                }
            }
        }
    }
    pub fn mark(&self, host_ns: i64) {
        let t = self.clock.position(host_ns) / 1000;
        let mut s = self.state.lock();
        s.changed = true;
        s.out.marks.push(t);
    }
    /// What there is until now, if it changed since the last time. A board that is open stays open: whoever reads
    /// this lost the end of the recording, and it lasts until then.
    fn so_far(&self) -> Option<Telemetry> {
        let mut s = self.state.lock();
        std::mem::take(&mut s.changed).then(|| Self::ordered(s.out.clone()))
    }
    pub fn finish(&self) -> Telemetry {
        let mut o = std::mem::take(&mut self.state.lock().out);
        let end = self.clock.position(i64::MAX) / 1000;
        for b in o.boards.iter_mut().filter(|b| b.end == Us::MAX) {
            b.end = end;
        }
        Self::ordered(o)
    }
    /// Events of different kinds come from different threads.
    fn ordered(mut o: Telemetry) -> Telemetry {
        o.boards.retain(|b| b.end > b.start);
        o.ink.retain(|s| s.erased.is_none_or(|e| e > s.start()));
        o.fullscreen.sort_by_key(|s| s.t);
        o.cursor.sort_by_key(|s| s.t);
        o.clicks.sort_by_key(|s| s.t);
        o.scrolls.sort_by_key(|s| s.t);
        o.keys.sort_by_key(|s| s.t);
        o.shapes.sort_by_key(|s| s.t);
        o.typing.sort_unstable();
        o.marks.sort_unstable();
        o
    }
}

// ------------------------------------------------------------------------------ seen and heard, not recorded

/// What a plane of a picture has of interest: `N` bytes of each sample, `at` these places of its `step` bytes.
#[derive(Clone, Copy)]
pub struct Plane<'a, const N: usize> {
    pub bytes: &'a [u8],
    pub stride: usize,
    pub size: (usize, usize),
    pub step: usize,
    pub at: [usize; N],
}
impl<const N: usize> Plane<'_, N> {
    /// Packed, in another size. Each sample is the mean of four of the piece it stands for, so the work is the same
    /// for every camera. `None` when the memory is shorter than the picture.
    fn resized(&self, (w, h): (usize, usize)) -> Option<Vec<u8>> {
        let (from_w, from_h) = self.size;
        let row = (from_w.checked_sub(1)? * self.step).checked_add(self.at.into_iter().max()? + 1)?;
        let need = self
            .stride
            .checked_mul(from_h.checked_sub(1)?)?
            .checked_add(row)?;
        if self.bytes.len() < need {
            return None;
        }
        // At a quarter and at three quarters of the piece.
        let pick = |i: usize, from: usize, to: usize| [i * 4 + 1, i * 4 + 3].map(|q| q * from / (to * 4));
        let columns: Vec<_> = (0..w)
            .map(|x| pick(x, from_w, w).map(|c| c * self.step))
            .collect();
        let mut out = Vec::with_capacity(w * h * N);
        for y in 0..h {
            let [a, b] = pick(y, from_h, h).map(|r| &self.bytes[r * self.stride..]);
            for [l, r] in &columns {
                out.extend(self.at.map(|k| {
                    let sum = a[l + k] as u16 + a[r + k] as u16 + b[l + k] as u16 + b[r + k] as u16;
                    ((sum + 2) / 4) as u8
                }));
            }
        }
        Some(out)
    }
}

/// Size and opaque RGBA of a picture that is only shown.
pub type Small = (u32, u32, Vec<u8>);
/// Enough for a circle of 300 points on a Retina display. What is smaller stays as it is.
fn small_size((w, h): (usize, usize)) -> (usize, usize) {
    let k = (640.0 / w.max(h) as f64).min(1.0);
    let side = |v: usize| ((v as f64 * k).round() as usize).max(1);
    (side(w), side(h))
}
/// `uv` has half the width of `y`, rounded up, and any height: every layout of a camera's colours.
pub fn small_yuv(y: Plane<1>, uv: Plane<2>, color: ColorSpace) -> Option<Small> {
    let (w, h) = small_size(y.size);
    let (width, height, half) = (w as u32, h as u32, w.div_ceil(2));
    let f = Nv12Frame {
        width,
        height,
        pts: 0,
        y: y.resized((w, h))?,
        y_stride: width,
        uv: uv.resized((half, h.div_ceil(2)))?,
        uv_stride: half as u32 * 2,
        color,
    };
    Some((width, height, takeo_media::convert::nv12_to_rgba(&f).ok()?))
}
/// Red, green, blue and anything. Windows itself turns such cameras into the other kind.
#[cfg_attr(windows, allow(dead_code))]
pub fn small_rgb(p: Plane<4>) -> Option<Small> {
    let (w, h) = small_size(p.size);
    let mut rgba = p.resized((w, h))?;
    // Nobody promises an alpha in the picture of a camera.
    rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    Some((w as u32, h as u32, rgba))
}

/// Leaves the pictures of a camera in a view, on a thread of its own: a callback of the system or the thread that
/// reads the camera only passes them on, and one that comes too soon is skipped.
pub struct Viewer {
    /// Closing it ends the thread, also when a driver that hangs never lets go of the other channel.
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    shown: Arc<AtomicBool>,
}
impl Viewer {
    /// Every picture of an ordinary camera, one in two of a camera of 60.
    const PACE: Duration = Duration::from_millis(25);
    /// A camera takes seconds to wake up. Meanwhile the last picture stays, of whoever had it before.
    const FIRST: Duration = Duration::from_secs(6);
    /// After this without a new one the picture goes: a camera without its cable would leave a frozen face.
    const STILL: Duration = Duration::from_secs(2);

    /// The pictures go in with `try_send`, which never waits.
    pub fn start<T: Send + 'static>(
        view: CameraView,
        small: fn(T) -> Option<Small>,
    ) -> std::io::Result<(Self, Sender<T>)> {
        let (tx, pictures) = crossbeam_channel::bounded(0);
        let (stop, stopped) = crossbeam_channel::bounded::<()>(0);
        let shown = Arc::new(AtomicBool::new(false));
        // While the thread holds one too, a camera that is gone looks like one that sends nothing.
        let (seen, open) = (shown.clone(), tx.clone());
        let thread = std::thread::Builder::new()
            .name("takeo-camera-view".into())
            .spawn(move || {
                let _open = open;
                let mut wait = Self::FIRST;
                loop {
                    crossbeam_channel::select! {
                        recv(stopped) -> _ => return,
                        recv(pictures) -> p => {
                            let from = Instant::now();
                            if let Some((w, h, rgba)) = p.ok().and_then(small) {
                                view.show(w, h, rgba);
                                seen.store(true, Relaxed);
                                wait = Self::STILL;
                            }
                            std::thread::sleep(Self::PACE.saturating_sub(from.elapsed()));
                        }
                        default(wait) => view.clear(),
                    }
                }
            })?;
        let me = Self {
            stop: Some(stop),
            thread: Some(thread),
            shown,
        };
        Ok((me, tx))
    }
    /// Waits for the first picture.
    pub fn first(&self, secs: u64) -> Result<()> {
        if until(secs, || self.shown.load(Relaxed)) {
            Ok(())
        } else {
            Err(CaptureError::Device("a câmera não envia imagens".into()))
        }
    }
}
impl Drop for Viewer {
    /// After this the view belongs to somebody else. Its last picture stays.
    fn drop(&mut self) {
        self.stop = None;
        if self.thread.take().is_some_and(|t| t.join().is_err()) {
            tracing::error!("the thread that shows the camera died");
        }
    }
}

/// A level that falls gently, with the time and not with the samples: a quiet computer may send none.
#[derive(Clone, Default)]
pub struct Peak(Arc<Mutex<Option<(f32, Instant)>>>);
impl Peak {
    /// Sound comes in pieces of some 20 ms, and one may be late: a steady one would flicker if it fell between them.
    const HOLD: Duration = Duration::from_millis(50);

    pub fn push(&self, v: f32) {
        self.push_at(v, Instant::now());
    }
    fn push_at(&self, v: f32, now: Instant) {
        // What is quieter counts when the level has fallen that far.
        if v >= self.at(now) {
            *self.0.lock() = Some((v.min(1.0), now));
        }
    }
    pub fn now(&self) -> f32 {
        self.at(Instant::now())
    }
    fn clear(&self) {
        *self.0.lock() = None;
    }
    /// As the meter of the microphone falls, which hears a hundred times a second.
    fn at(&self, now: Instant) -> f32 {
        self.0.lock().map_or(0.0, |(v, from)| {
            let falling = now.saturating_duration_since(from).saturating_sub(Self::HOLD);
            v * 0.88f32.powf(falling.as_secs_f32() * 100.0)
        })
    }
}
/// The peak, and what must live for it to go on.
impl<T: Send> Level for (Peak, T) {
    fn level(&self) -> f32 {
        self.0.now()
    }
}

pub fn until(secs: u64, mut ok: impl FnMut() -> bool) -> bool {
    let from = Instant::now();
    while !ok() {
        if from.elapsed() > Duration::from_secs(secs) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}
/// Joins a thread that a bad driver may keep for ever. After `limit` it is left behind.
pub fn join_for<T>(t: JoinHandle<T>, limit: Duration, what: &str) -> Option<T> {
    let until = Instant::now() + limit;
    while !t.is_finished() {
        if Instant::now() > until {
            tracing::error!("thread still busy, left behind: {what}");
            return None;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    t.join()
        .inspect_err(|_| tracing::error!("thread panicked: {what}"))
        .ok()
}

// --------------------------------------------------------------------------------- turned on in the middle

/// What can be turned on while it records. Both calls may take seconds, on a thread that nobody waits for: what is ready
/// only when the recording is over turns itself off (see `Slot`).
pub trait Devices: Send + Sync {
    /// Returns when it is being recorded, or why it is not.
    fn turn_on(&self, what: Extra) -> Result<()>;
    /// How loud the computer is, without our own sounds.
    fn listen(&self) -> Result<Box<dyn Level>>;
    fn permission(&self, p: Permission) -> PermissionState {
        crate::permission(p)
    }
}

/// Where a device stays while it records.
pub struct Slot<T>(Mutex<(Option<T>, bool)>);
impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self(Mutex::new((None, false)))
    }
}
impl<T> Slot<T> {
    /// `make` has the last of the work, with the device in it. When the recording is over it does not run: the device
    /// goes with it, and nothing is left behind. The one that was here is let go of only then, which takes a while.
    pub fn put(&self, make: impl FnOnce() -> Result<T>) -> Result<()> {
        let mut s = self.0.lock();
        if s.1 {
            return Ok(());
        }
        let old = s.0.replace(make()?);
        drop(s);
        drop(old);
        Ok(())
    }
    /// The recording is over.
    pub fn end(&self) -> Option<T> {
        let mut s = self.0.lock();
        s.1 = true;
        s.0.take()
    }
    #[cfg_attr(windows, allow(dead_code))]
    pub fn over(&self) -> bool {
        self.0.lock().1
    }
}

/// Hears whether the computer plays something while its sound is left out.
struct Ears {
    level: Arc<Mutex<Option<Box<dyn Level>>>>,
    /// Closing it ends the thread, which is never waited for: what it opens may take long, or hang.
    _stop: Sender<()>,
}
impl Ears {
    const EVERY: Duration = Duration::from_millis(300);
    /// A computer may have no sound now, and get headphones later.
    const AGAIN: Duration = Duration::from_secs(15);

    fn start(devices: Arc<dyn Devices>, system: Arc<AudioTrack>) -> Self {
        let level = Arc::<Mutex<Option<Box<dyn Level>>>>::default();
        let (stop, stopped) = crossbeam_channel::bounded(0);
        let heard = level.clone();
        let listen = move || {
            let mut failed: Option<Instant> = None;
            while let Err(crossbeam_channel::RecvTimeoutError::Timeout) = stopped.recv_timeout(Self::EVERY) {
                let (left_out, on) = (system.source().is_none(), heard.lock().is_some());
                if on && !left_out {
                    let old = heard.lock().take();
                    drop(old);
                } else if !on && left_out && failed.is_none_or(|t| t.elapsed() > Self::AGAIN) {
                    match devices.listen() {
                        Ok(l) => *heard.lock() = Some(l),
                        Err(e) => {
                            tracing::debug!("whether the computer plays something is not known: {e}");
                            failed = Some(Instant::now());
                        }
                    }
                }
            }
            let last = heard.lock().take();
            drop(last);
        };
        let thread = std::thread::Builder::new().name("takeo-listen".into());
        if let Err(e) = thread.spawn(listen) {
            tracing::warn!("listening thread: {e}");
        }
        Self { level, _stop: stop }
    }
    /// `None` when it is not known.
    fn level(&self) -> Option<f32> {
        self.level.lock().as_ref().map(|l| l.level())
    }
}

// ------------------------------------------------------------------------------------------- session

/// Shared by the backend's callbacks.
#[derive(Clone)]
pub struct Shared {
    pub clock: Arc<SessionClock>,
    pub mic: Arc<AudioTrack>,
    pub system: Arc<AudioTrack>,
    pub telemetry: Arc<TelemetryBuilder>,
    pub health: Arc<Health>,
}
impl Shared {
    fn parts(&self) -> Parts {
        Parts {
            camera: self.health.camera.load(Relaxed),
            mic: self.mic.source().is_some(),
            system: self.system.source().is_some(),
        }
    }
    fn starts(&self) -> Starts {
        Starts {
            camera: *self.health.camera_at.lock(),
            mic: self.mic.began(),
            system: self.system.began(),
            camera_gaps: self.health.gaps(),
        }
    }
}
#[derive(Default)]
pub struct Health {
    pub frames: AtomicU64,
    pub dropped: AtomicU64,
    /// There is a camera. One that was unplugged is still there: its backend waits for it.
    pub camera: AtomicBool,
    /// Take time of the first picture of the camera, once there is one.
    pub camera_at: Mutex<Option<Us>>,
    film: Mutex<Film>,
    failure: Mutex<Option<String>>,
    warnings: Mutex<Vec<String>>,
}
/// What came from the camera.
#[derive(Default)]
struct Film {
    /// Take time of the newest picture in its file, and when it came.
    last: Option<(Us, Instant)>,
    /// The stretches in which there was none.
    gaps: Vec<TimeRange>,
}
impl Health {
    /// More than the slowest camera takes between two pictures in the dark.
    const UNPLUGGED: Us = 2 * SEC;

    /// There is a picture of the camera at `t`, in take time. The end of the recording counts as one.
    pub fn filmed(&self, t: Us) {
        let mut film = self.film.lock();
        let before = film.last.replace((t, Instant::now()));
        if let Some((from, _)) = before.filter(|l| t - l.0 > Self::UNPLUGGED) {
            film.gaps.push(TimeRange::new(from, t));
        }
    }
    /// So far. The one that has not ended goes on to the end of what is recorded, which in a pause is right there.
    fn gaps(&self) -> Vec<TimeRange> {
        const PATIENCE: Duration = Duration::from_micros(Health::UNPLUGGED as u64);
        let film = self.film.lock();
        let open = film.last.filter(|l| l.1.elapsed() > PATIENCE);
        let open = open.map(|l| TimeRange::new(l.0, Us::MAX));
        film.gaps.iter().copied().chain(open).collect()
    }
    /// Of one that did not turn on.
    #[cfg(any(target_os = "macos", test))]
    pub fn forget_camera(&self) {
        *self.camera_at.lock() = None;
        *self.film.lock() = Default::default();
    }
    /// The recording cannot go on; only the first reason is kept.
    pub fn fail(&self, why: impl Into<String>) {
        self.failure.lock().get_or_insert(why.into());
    }
    pub fn failure(&self) -> Option<String> {
        self.failure.lock().clone()
    }
    pub fn warn(&self, what: impl Into<String>) {
        let what = what.into();
        let mut w = self.warnings.lock();
        if !w.contains(&what) {
            w.push(what);
        }
    }
    /// Somebody asked for it and waits for the answer: said again when it fails again.
    fn did_not_turn_on(&self, what: &str, e: CaptureError) {
        let why = match e {
            // Begins with the name of the device on some systems.
            CaptureError::Device(e) => ["câmera: ", "microfone: "]
                .iter()
                .find_map(|name| e.strip_prefix(name))
                .unwrap_or(&e)
                .into(),
            CaptureError::Permission(_) => "o sistema não deu permissão".into(),
            e => e.to_string(),
        };
        self.warnings.lock().push(format!("{what} não ligou: {why}"));
    }
}

/// Writes aside and renames, so that a crash or a full disk never costs the copy that was there.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let r = File::create(&tmp)
        .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&tmp, path));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}
fn telemetry_path(dir: &Path, prefix: &str) -> PathBuf {
    dir.join(format!("{prefix}-telemetry.json"))
}
fn write_telemetry(dir: &Path, prefix: &str, t: &Telemetry) -> std::io::Result<()> {
    write_whole(&telemetry_path(dir, prefix), &serde_json::to_vec(t)?)
}
/// Exists until the take is in its project: a full disk may keep it out.
fn starts_path(dir: &Path, prefix: &str) -> PathBuf {
    dir.join(format!("{prefix}-starts.json"))
}
fn write_starts(dir: &Path, prefix: &str, s: &Starts) -> std::io::Result<()> {
    let s = serde_json::json!({
        "camera": s.camera,
        "mic": s.mic,
        "system": s.system,
        "camera_gaps": s.camera_gaps,
    });
    write_whole(&starts_path(dir, prefix), s.to_string().as_bytes())
}
pub fn forget_starts(dir: &Path, prefix: &str) {
    let _ = std::fs::remove_file(starts_path(dir, prefix));
}
pub fn starts(dir: &Path, prefix: &str) -> Starts {
    let read = || serde_json::from_slice(&std::fs::read(starts_path(dir, prefix)).ok()?).ok();
    let v: serde_json::Value = read().unwrap_or_default();
    Starts {
        // Only the camera could begin later once, and it was a number alone.
        camera: v.as_i64().or(v["camera"].as_i64()),
        mic: v["mic"].as_i64(),
        system: v["system"].as_i64(),
        camera_gaps: serde_json::from_value(v["camera_gaps"].clone()).unwrap_or_default(),
    }
}

/// Copies to the disk what is only in memory: neither the pointer nor what is drawn is in the picture, so without
/// them a crash would leave a lesson without its whiteboard.
struct Saver {
    stop: Option<crossbeam_channel::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}
impl Saver {
    const EVERY: Duration = Duration::from_secs(10);
    /// What a crash can take away, however slow the disk was the last time.
    const AT_MOST: Duration = Duration::from_secs(60);
    /// How late a device began is worth its whole track, and it is a line.
    const STARTS: Duration = Duration::from_secs(1);
    fn start(cfg: &RecordConfig, shared: &Shared, every: Duration) -> Self {
        let (stop, stopped) = crossbeam_channel::bounded(0);
        let (dir, prefix) = (cfg.dir.clone(), cfg.prefix.clone());
        let shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("takeo-telemetry".into())
            .spawn(move || {
                let (mut wait, mut last, mut known) = (every, Instant::now(), Starts::default());
                while let Err(crossbeam_channel::RecvTimeoutError::Timeout) =
                    stopped.recv_timeout(wait.min(Self::STARTS))
                {
                    let warn = |e| tracing::warn!("copy of the telemetry: {e}");
                    let now = shared.starts();
                    if now != known {
                        match write_starts(&dir, &prefix, &now) {
                            Ok(()) => known = now,
                            Err(e) => warn(e),
                        }
                    }
                    if last.elapsed() < wait {
                        continue;
                    }
                    let from = Instant::now();
                    if let Some(t) = shared.telemetry.so_far() {
                        let _ = write_telemetry(&dir, &prefix, &t).map_err(warn);
                    }
                    (wait, last) = (Self::next(every, from.elapsed()), Instant::now());
                }
            })
            .inspect_err(|e| tracing::error!("telemetry thread: {e}"))
            .ok();
        Self {
            stop: Some(stop),
            thread,
        }
    }
    /// How long to wait after a copy that took `took`. It grows with the recording: after some hours it is
    /// written less often.
    fn next(every: Duration, took: Duration) -> Duration {
        every.max(took * 100).min(Self::AT_MOST)
    }
}
impl Drop for Saver {
    fn drop(&mut self) {
        self.stop = None;
        if self.thread.take().is_some_and(|t| t.join().is_err()) {
            tracing::error!("the telemetry thread died");
        }
    }
}

/// What a backend leaves on disk.
#[derive(Debug, Clone, Default)]
pub struct BackendFiles {
    /// Video only.
    pub screen: PathBuf,
    pub width: u32,
    pub height: u32,
    pub camera: Option<(PathBuf, Us)>,
}
/// The part that belongs to each system. Every sample it produces is stamped with `now_ns`' clock.
pub trait Backend: Send {
    fn now_ns(&self) -> i64;
    /// Hints: the clock already discards what is captured during a pause.
    fn paused(&mut self, _paused: bool) {}
    /// Closes the files. The last screen frame must last until `end` (take time).
    fn stop(&mut self, end: Us) -> Result<BackendFiles>;
}

pub struct Session {
    pub cfg: RecordConfig,
    pub shared: Shared,
    pub backend: Box<dyn Backend>,
    pub devices: Arc<dyn Devices>,
    /// Turned on by somebody, and not there yet.
    starting: Arc<Mutex<Parts>>,
    /// Not when nobody wants to be told.
    ears: Option<Ears>,
    /// And the microphone that it hears.
    watch: Mutex<(Watch, Option<String>)>,
    saver: Option<Saver>,
    stopped: bool,
}
impl Session {
    /// Creates the shared parts for a configuration. `area` in global coordinates.
    pub fn shared(cfg: &RecordConfig, area: Rect, scale: f32) -> Shared {
        let clock = Arc::new(SessionClock::default());
        let track = |name: &str| {
            let path = cfg.dir.join(format!("{}-{name}.wav", cfg.prefix));
            Arc::new(AudioTrack::new(path, clock.clone()))
        };
        Shared {
            mic: track("mic"),
            system: track("system"),
            telemetry: Arc::new(TelemetryBuilder::new(clock.clone(), area, scale)),
            health: Arc::default(),
            clock,
        }
    }
    /// Everything in `cfg` is already being recorded.
    pub fn new(
        cfg: RecordConfig,
        shared: Shared,
        backend: Box<dyn Backend>,
        devices: Arc<dyn Devices>,
    ) -> Self {
        Self {
            saver: Some(Saver::start(&cfg, &shared, Saver::EVERY)),
            ears: (cfg.mind_system).then(|| Ears::start(devices.clone(), shared.system.clone())),
            devices,
            starting: Arc::default(),
            watch: Mutex::default(),
            cfg,
            shared,
            backend,
            stopped: false,
        }
    }
    /// How loud the computer is while its sound is left out, when that is known.
    fn hears(&self) -> Option<f32> {
        self.ears.as_ref()?.level()
    }
    fn finish(&mut self) -> Result<Take> {
        self.stopped = true;
        let now = self.backend.now_ns();
        // Freezes the clock: whatever is still in flight is not part of the take.
        self.shared.clock.pause(now);
        let end = self.shared.clock.position(now) / 1000;
        let files = self.backend.stop(end);
        self.saver = None;
        let telemetry = self.shared.telemetry.finish();
        let (dir, prefix) = (&self.cfg.dir, &self.cfg.prefix);
        let tel_path = telemetry_path(dir, prefix);
        if let Err(e) = write_telemetry(dir, prefix, &telemetry) {
            // The last copy, a few seconds old, is still there. The video is worth more than the pointer.
            tracing::error!("telemetry: {e}");
            self.shared.health.warn(format!("movimentos do mouse: {e}"));
        }
        // Also when the video is lost: nothing may write after this. A track that failed is only a warning.
        let close = |t: &AudioTrack, what: &str| {
            t.finish().unwrap_or_else(|e| {
                self.shared.health.warn(format!("{what}: {e}"));
                None
            })
        };
        let mic = close(&self.shared.mic, "microfone");
        let system = close(&self.shared.system, "som do computador");
        let files = files?;
        if end <= 0 || !files.screen.exists() {
            return Err(CaptureError::Backend(
                self.shared
                    .health
                    .failure()
                    .unwrap_or_else(|| "nenhuma imagem foi gravada".into()),
            ));
        }
        self.shared.health.filmed(end);
        Ok(Take {
            id: new_id("take"),
            camera_gaps: std::mem::take(&mut self.shared.health.film.lock().gaps),
            screen: MediaRef::new(file_name(&files.screen)),
            camera: files.camera.map(|(p, offset)| MediaRef {
                offset,
                ..MediaRef::new(file_name(&p))
            }),
            mic,
            system,
            duration: end,
            width: files.width,
            height: files.height,
            fps: self.cfg.fps,
            telemetry: tel_path.is_file().then(|| file_name(&tel_path)),
            ..Default::default()
        })
    }
}
fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Recording for Session {
    fn pause(&mut self) -> Result<()> {
        self.shared.clock.pause(self.backend.now_ns());
        self.backend.paused(true);
        Ok(())
    }
    fn resume(&mut self) -> Result<()> {
        self.shared.clock.resume(self.backend.now_ns());
        self.backend.paused(false);
        Ok(())
    }
    fn mark(&mut self) {
        self.shared.telemetry.mark(self.backend.now_ns());
    }
    fn draw(&mut self, e: InkEvent) {
        self.shared.telemetry.draw(self.backend.now_ns(), e);
    }
    fn add(&mut self, what: Extra) -> Result<()> {
        let parts = self.shared.parts();
        type Part = fn(&mut Parts) -> &mut bool;
        let (part, needs, there, name): (Part, _, _, _) = match &what {
            Extra::Camera(_) => (|p| &mut p.camera, Permission::Camera, parts.camera, "a câmera"),
            Extra::Mic(id) => {
                let same = self.shared.mic.source().as_ref() == Some(id);
                (|p| &mut p.mic, Permission::Microphone, same, "o microfone")
            }
            Extra::System => (
                |p| &mut p.system,
                Permission::Screen,
                parts.system,
                "o som do computador",
            ),
        };
        if there || *part(&mut self.starting.lock()) {
            return Ok(());
        }
        if self.devices.permission(needs) != PermissionState::Granted {
            return Err(CaptureError::Permission(needs));
        }
        *part(&mut self.starting.lock()) = true;
        let (devices, starting) = (self.devices.clone(), self.starting.clone());
        let health = self.shared.health.clone();
        let view = self.cfg.view.clone().filter(|_| matches!(what, Extra::Camera(_)));
        std::thread::Builder::new()
            .name("takeo-turn-on".into())
            .spawn(move || {
                if let Err(e) = devices.turn_on(what) {
                    tracing::warn!("{name}: {e}");
                    // A picture that is still there would be of a camera that films no more.
                    if let Some(v) = view {
                        v.clear();
                    }
                    health.did_not_turn_on(name, e);
                }
                *part(&mut starting.lock()) = false;
            })
            .inspect_err(|_| *part(&mut self.starting.lock()) = false)?;
        Ok(())
    }
    fn status(&self) -> RecordStatus {
        let h = &self.shared.health;
        for (track, what) in [
            (&self.shared.mic, "o som do microfone"),
            (&self.shared.system, "o som do computador"),
        ] {
            if let Some(why) = track.trouble() {
                h.warn(format!("{what} não está sendo guardado: {why}"));
            }
        }
        let elapsed = self.shared.clock.position(self.backend.now_ns()) / 1000;
        let (paused, parts) = (self.shared.clock.paused(), self.shared.parts());
        let mic_level = self.shared.mic.level();
        let missing = {
            let mut w = self.watch.lock();
            let (watch, heard) = &mut *w;
            let mic = self.shared.mic.source();
            let same = *heard == mic;
            *heard = mic;
            // The time of the take stands still during a pause, and the microphone goes on from where it was. What
            // played or was dark before it may be over after it: that is found out again.
            let view = self.cfg.view.as_ref().filter(|_| parts.camera && !paused);
            // A camera that is on and sends nothing shows nothing, which is not the same as not knowing.
            let picture = view.map(|v| v.latest().unwrap_or_default());
            let said = watch.see(
                elapsed,
                Now {
                    mic: (parts.mic && same).then_some(mic_level),
                    system: self.hears().filter(|_| !parts.system && !paused),
                    camera: picture.as_deref(),
                },
            );
            if paused {
                vec![]
            } else {
                said
            }
        };
        RecordStatus {
            elapsed,
            paused,
            mic_level,
            system_level: self.shared.system.level(),
            frames: h.frames.load(Relaxed),
            dropped: h.dropped.load(Relaxed),
            failure: h.failure.lock().clone(),
            warnings: h.warnings.lock().clone(),
            parts,
            missing,
        }
    }
    fn stop(mut self: Box<Self>) -> Result<Take> {
        self.finish()
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if !self.stopped {
            if let Err(e) = self.finish() {
                tracing::error!("closing an abandoned recording: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Missing;
    use std::sync::atomic::AtomicI64;
    use takeo_core::geom::Color;
    use takeo_core::ink::BoardStyle;
    use takeo_media::Matrix;
    const S: i64 = 1_000_000_000;

    #[test]
    fn the_time_asleep_is_not_in_the_take() {
        let c = SessionClock::default();
        let host = Arc::new(Mutex::new((100 * S, 40 * S)));
        let h = host.clone();
        c.watch_sleep(Box::new(move || *h.lock()));
        let at = |now: i64, asleep: i64| *host.lock() = (now, asleep);
        // Before the first picture it does not matter.
        at(200 * S, 130 * S);
        c.anchor(200 * S);
        at(210 * S, 130 * S + S / 100);
        assert_eq!(c.position(210 * S), 10 * S);
        // An hour with the lid closed.
        at(3811 * S, 3730 * S);
        assert_eq!(c.map(209 * S), Some(9 * S), "captured before, delivered after");
        assert_eq!(c.map(1000 * S), None);
        let gone = 3600 * S - S / 100;
        assert_eq!(c.position(3811 * S), 11 * S + S / 100);
        assert_eq!(c.map(3812 * S), Some(3612 * S - gone));
        // During a pause the time was already out.
        c.pause(3812 * S);
        at(9000 * S, 8000 * S);
        c.resume(9000 * S);
        at(9001 * S, 8000 * S);
        assert_eq!(c.map(9001 * S), Some(3613 * S - gone));
        assert!(!c.paused());
    }

    #[test]
    fn a_pause_is_cut_out_of_the_clock() {
        let c = SessionClock::default();
        assert_eq!(c.map(5), None);
        c.anchor(100);
        assert_eq!((c.map(99), c.map(100), c.map(150)), (None, Some(0), Some(50)));
        c.pause(200);
        assert_eq!((c.map(199), c.map(200), c.position(900)), (Some(99), None, 100));
        c.resume(1000);
        // Captured before the pause, delivered after it.
        assert_eq!(
            (c.map(199), c.map(999), c.map(1000), c.map(1010)),
            (Some(99), None, Some(100), Some(110))
        );
    }

    fn tenth(v: f32) -> Vec<f32> {
        vec![v; RATE as usize / 10 * 2]
    }
    /// The left side of a finished file.
    fn heard(wav: &Path) -> Vec<i16> {
        let b = std::fs::read(wav).unwrap();
        let data = u32::from_le_bytes(b[40..44].try_into().unwrap()) as usize;
        assert_eq!(data, b.len() - 44);
        b[44..]
            .chunks(4)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    }

    #[test]
    fn audio_gaps_become_silence_and_pauses_disappear() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(SessionClock::default());
        let path = dir.path().join("a.wav");
        let t = AudioTrack::new(path.clone(), clock.clone());
        t.open().unwrap();
        clock.anchor(10 * S);
        let tone = tenth(0.5);
        t.push(10 * S - S / 20, &tone); // half of it precedes the start
        t.push(11 * S, &tone);
        clock.pause(11 * S + S / 10);
        t.push(12 * S, &tone); // paused: ignored
        clock.resume(20 * S);
        t.push(20 * S, &tone);
        assert!(t.level() > 0.4);
        let r = t.finish().unwrap().unwrap();
        assert_eq!((r.path.as_str(), r.offset), ("a.wav", 0));
        let pcm = heard(&path);
        // 1.0 s + 0.1 s before the pause + 0.1 s after it.
        assert!((pcm.len() as i64 - 57_600).abs() < 100, "{}", pcm.len());
        assert!(pcm[1000] > 16_000 && pcm[24_000] == 0 && pcm[48_100] > 16_000 && pcm[57_000] > 16_000);
    }

    #[test]
    fn a_silent_track_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        let t = AudioTrack::new(p.clone(), Arc::default());
        t.open().unwrap();
        assert!(p.exists() && t.finish().unwrap().is_none());
        assert!(!p.exists());
        t.open().unwrap();
        assert!(!p.exists(), "it is over");
    }

    #[test]
    fn telemetry_is_relative_to_the_recorded_area() {
        let clock = Arc::new(SessionClock::default());
        clock.anchor(0);
        let b = TelemetryBuilder::new(clock.clone(), Rect::new(100.0, 100.0, 200.0, 100.0), 2.0);
        b.push(S, InputEvent::Move(Vec2::new(200.0, 150.0)));
        b.push(S + 1000, InputEvent::Move(Vec2::new(200.0, 150.0)));
        b.push(2 * S, InputEvent::Down(Button::Left, Vec2::new(150.0, 125.0)));
        b.push(2 * S + 1, InputEvent::Down(Button::Right, Vec2::new(0.0, 0.0))); // outside
        clock.pause(2 * S + S / 2);
        b.push(3 * S, InputEvent::Up(Button::Left));
        b.push(3 * S, InputEvent::Move(Vec2::new(0.0, 0.0)));
        let t = b.finish();
        assert_eq!(
            t.cursor,
            vec![CursorSample {
                t: 1_000_000,
                x: 0.5,
                y: 0.5
            }]
        );
        assert_eq!(t.clicks.len(), 1);
        assert_eq!((t.clicks[0].x, t.clicks[0].up), (0.25, 2_500_000));
    }

    /// The light of a device: how many are on.
    struct Light(Arc<AtomicU32>);
    impl Light {
        fn on(count: &Arc<AtomicU32>) -> Self {
            count.fetch_add(1, Relaxed);
            Self(count.clone())
        }
    }
    impl Drop for Light {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Relaxed);
        }
    }
    /// A computer whose devices take as long to start as the test wants, and whose clock it moves.
    struct Fake {
        dir: PathBuf,
        fails: bool,
        now: AtomicI64,
        shared: Shared,
        /// What each device that is starting ends in.
        answers: crossbeam_channel::Receiver<Result<()>>,
        lights: Arc<AtomicU32>,
        feeds: Mutex<Vec<Feed>>,
        slots: [Slot<Light>; 3],
        /// Nobody gave the permission.
        denied: AtomicBool,
        /// How loud the computer is; opening it waits while this is held.
        plays: Mutex<f32>,
    }
    impl Devices for Fake {
        fn turn_on(&self, what: Extra) -> Result<()> {
            let light = Light::on(&self.lights);
            self.answers.recv().unwrap()?;
            let play = |id: &str, track: &Arc<AudioTrack>| {
                let feed = track.feed();
                feed.works(id)?;
                self.feeds.lock().push(feed);
                Ok::<_, CaptureError>(())
            };
            let [camera, mic, system] = &self.slots;
            match what {
                Extra::Camera(_) => {
                    camera.put(|| Ok(light))?;
                    self.shared.health.camera.store(true, Relaxed);
                }
                Extra::Mic(id) => {
                    play(&id, &self.shared.mic)?;
                    mic.put(|| Ok(light))?;
                }
                Extra::System => {
                    play("system", &self.shared.system)?;
                    system.put(|| Ok(light))?;
                }
            }
            Ok(())
        }
        fn listen(&self) -> Result<Box<dyn Level>> {
            struct Meter {
                level: f32,
                _on: Light,
            }
            impl Level for Meter {
                fn level(&self) -> f32 {
                    self.level
                }
            }
            let _on = Light::on(&self.lights);
            let level = *self.plays.lock();
            Ok(Box::new(Meter { level, _on }))
        }
        fn permission(&self, _: Permission) -> PermissionState {
            if self.denied.load(Relaxed) {
                PermissionState::Unknown
            } else {
                PermissionState::Granted
            }
        }
    }
    impl Backend for Arc<Fake> {
        fn now_ns(&self) -> i64 {
            self.now.load(Relaxed)
        }
        fn stop(&mut self, _: Us) -> Result<BackendFiles> {
            self.slots.iter().for_each(|s| drop(s.end()));
            if self.fails {
                return Err(CaptureError::Backend("x".into()));
            }
            let screen = self.dir.join("take-1-screen.mp4");
            std::fs::write(&screen, "video")?;
            Ok(BackendFiles {
                screen,
                ..Default::default()
            })
        }
    }
    /// Began at 0 and is now at 20 s.
    fn recording(dir: &Path, fails: bool) -> (Session, Arc<Fake>, Sender<Result<()>>) {
        begun(dir, fails, true)
    }
    fn begun(dir: &Path, fails: bool, mind_system: bool) -> (Session, Arc<Fake>, Sender<Result<()>>) {
        let cfg = RecordConfig {
            source: crate::Source::Display(0),
            fps: 30,
            camera: None,
            mic: None,
            system_audio: false,
            mind_system,
            dir: dir.into(),
            prefix: "take-1".into(),
            view: Some(CameraView::default()),
        };
        let shared = Session::shared(&cfg, Rect::new(0.0, 0.0, 200.0, 100.0), 1.0);
        shared.clock.anchor(0);
        let (answer, answers) = crossbeam_channel::unbounded();
        let fake = Arc::new(Fake {
            dir: dir.into(),
            fails,
            now: AtomicI64::new(20 * S),
            shared: shared.clone(),
            answers,
            lights: Arc::default(),
            feeds: Mutex::default(),
            slots: Default::default(),
            denied: AtomicBool::new(false),
            plays: Mutex::new(0.0),
        });
        let s = Session::new(cfg, shared, Box::new(fake.clone()), fake.clone());
        (s, fake, answer)
    }
    fn session(dir: &Path, fails: bool) -> Session {
        recording(dir, fails).0
    }
    impl Fake {
        fn at(&self, secs: f64) {
            self.now.store((secs * S as f64) as i64, Relaxed);
        }
        /// The device that was the `n`th to start gives a tenth of a second of sound at a time, from one to the other.
        fn gives(&self, n: usize, v: f32, (from, to): (f64, f64)) {
            let feed = self.feeds.lock()[n].clone();
            for i in 0..((to - from) * 10.0).round() as i64 {
                feed.push((from * S as f64) as i64 + i * S / 10, &tenth(v));
            }
        }
        fn lights(&self) -> u32 {
            self.lights.load(Relaxed)
        }
    }
    fn soon(what: &str, ok: impl FnMut() -> bool) {
        assert!(until(10, ok), "never: {what}");
    }
    fn files(dir: &Path) -> Vec<String> {
        let names = std::fs::read_dir(dir).unwrap();
        let mut all: Vec<_> = names.map(|f| file_name(&f.unwrap().path())).collect();
        all.sort();
        all
    }
    const MIC: fn(&str) -> Extra = |id| Extra::Mic(id.into());

    #[test]
    fn what_was_forgotten_is_recorded_from_the_moment_it_is_turned_on() {
        let t = tempfile::tempdir().unwrap();
        let (mut s, fake, answer) = recording(t.path(), false);
        fake.at(3600.0);
        assert_eq!(s.status().parts, Parts::default());
        // Impatient people press more than once.
        for _ in 0..3 {
            s.add(MIC("a")).unwrap();
            s.add(Extra::System).unwrap();
        }
        assert_eq!(s.status().parts, Parts::default(), "on their way");
        (0..2).for_each(|_| answer.send(Ok(())).unwrap());
        let both = Parts {
            camera: false,
            mic: true,
            system: true,
        };
        soon("both sounds", || s.status().parts == both);
        soon("turned on", || *s.starting.lock() == Parts::default());
        s.add(MIC("a")).unwrap();
        s.add(Extra::System).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(fake.feeds.lock().len(), 2, "each only once");
        // The first to start is not always the first that was asked.
        let mic = (0..2).find(|i| Arc::ptr_eq(&fake.feeds.lock()[*i].track, &fake.shared.mic));
        fake.gives(mic.unwrap(), 0.5, (3605.25, 3607.25));
        assert!(s.status().mic_level > 0.4 && s.status().system_level == 0.0);
        fake.gives(1 - mic.unwrap(), 0.25, (3606.0, 3607.0));
        fake.at(3608.0);
        let take = s.finish().unwrap();
        let (mic, system) = (take.mic.unwrap(), take.system.unwrap());
        assert_eq!((mic.path.as_str(), mic.offset), ("take-1-mic.wav", 3_605_250_000));
        assert_eq!(
            (system.path.as_str(), system.offset),
            ("take-1-system.wav", 3_606_000_000)
        );
        assert_eq!(heard(&t.path().join(&mic.path)), vec![16384; 96_000]);
        assert_eq!(heard(&t.path().join(&system.path)), vec![8192; 48_000]);
        drop(s);
        soon("the lights off", || fake.lights() == 0);
    }

    #[test]
    fn a_late_microphone_is_in_step_with_pauses_before_during_and_after() {
        let t = tempfile::tempdir().unwrap();
        let (mut s, fake, answer) = recording(t.path(), false);
        s.pause().unwrap();
        fake.at(50.0);
        s.resume().unwrap();
        fake.at(60.0);
        s.pause().unwrap();
        s.add(MIC("a")).unwrap();
        answer.send(Ok(())).unwrap();
        soon("the microphone", || s.status().parts.mic);
        // Take time: 20 s and 10 s. What is said during the pause does not count, whenever it began.
        fake.gives(0, 0.1, (61.0, 70.0));
        fake.at(70.0);
        s.resume().unwrap();
        fake.gives(0, 0.5, (70.0, 72.0));
        fake.at(72.0);
        s.pause().unwrap();
        fake.gives(0, 0.1, (72.0, 80.0));
        fake.at(80.0);
        s.resume().unwrap();
        // The device had nothing for half a second.
        fake.gives(0, 0.25, (80.5, 81.0));
        fake.at(81.0);
        let take = s.finish().unwrap();
        assert_eq!(
            (take.duration, take.mic.unwrap().offset),
            (33_000_000, 30_000_000)
        );
        let pcm = heard(&t.path().join("take-1-mic.wav"));
        let parts = [vec![16384; 96_000], vec![0; 24_000], vec![8192; 24_000]];
        assert!(pcm == parts.concat(), "{} samples", pcm.len());
    }

    #[test]
    fn a_device_that_is_still_starting_when_it_ends_leaves_nothing() {
        // Stopped, abandoned, and stopped with a disk that is full.
        for (stop, fails) in [(true, false), (false, false), (true, true)] {
            let t = tempfile::tempdir().unwrap();
            let (mut s, fake, answer) = recording(t.path(), fails);
            for what in [Extra::Camera("c".into()), MIC("a"), Extra::System] {
                s.add(what).unwrap();
            }
            soon("three devices on", || fake.lights() >= 3);
            let from = Instant::now();
            if !stop {
                drop(s);
            } else if let Ok(take) = Box::new(s).stop() {
                assert!(take.camera.is_none() && take.mic.is_none() && take.system.is_none());
            } else {
                assert!(fails);
            }
            assert!(from.elapsed() < Duration::from_secs(5), "it waited for them");
            // They wake up when nobody is there, and even give something.
            (0..3).for_each(|_| answer.send(Ok(())).unwrap());
            soon("the lights off", || fake.lights() == 0);
            soon("both sounds", || fake.feeds.lock().len() == 2);
            fake.gives(0, 0.5, (21.0, 22.0));
            fake.gives(1, 0.5, (21.0, 22.0));
            let left = files(t.path());
            let expected = ["take-1-screen.mp4", "take-1-telemetry.json"];
            assert_eq!(left, expected[fails as usize..]);
        }
    }

    #[test]
    fn why_it_did_not_turn_on_is_said_each_time_and_the_permission_is_asked_for() {
        let t = tempfile::tempdir().unwrap();
        let (mut s, fake, answer) = recording(t.path(), false);
        fake.denied.store(true, Relaxed);
        for (what, needs) in [
            (Extra::Camera("c".into()), Permission::Camera),
            (MIC("a"), Permission::Microphone),
        ] {
            let e = s.add(what).unwrap_err();
            assert!(matches!(e, CaptureError::Permission(p) if p == needs));
        }
        fake.denied.store(false, Relaxed);
        let view = s.cfg.view.clone().unwrap();
        let mut warnings = vec![];
        for (what, e, said) in [
            (
                Extra::Camera("c".into()),
                CaptureError::Device("câmera: o dispositivo não está conectado".into()),
                "a câmera não ligou: o dispositivo não está conectado",
            ),
            (
                Extra::Camera("c".into()),
                CaptureError::Device("câmera: o dispositivo não está conectado".into()),
                "a câmera não ligou: o dispositivo não está conectado",
            ),
            (
                MIC("a"),
                CaptureError::Permission(Permission::Microphone),
                "o microfone não ligou: o sistema não deu permissão",
            ),
            (
                Extra::System,
                CaptureError::Backend("o sistema não respondeu (início da captura)".into()),
                "o som do computador não ligou: o sistema não respondeu (início da captura)",
            ),
        ] {
            let camera = matches!(what, Extra::Camera(_));
            s.add(what).unwrap();
            view.show(8, 8, vec![200; 256]);
            answer.send(Err(e)).unwrap();
            warnings.push(said.to_string());
            soon(said, || s.status().warnings == warnings);
            soon("over", || *s.starting.lock() == Parts::default());
            assert_eq!(s.status().parts, Parts::default());
            assert_eq!(
                view.latest().is_none(),
                camera,
                "a face that nobody films any more"
            );
        }
        // Now it is there.
        s.add(Extra::Camera("c".into())).unwrap();
        answer.send(Ok(())).unwrap();
        soon("the camera", || s.status().parts.camera);
        let take = s.finish().unwrap();
        assert!(take.mic.is_none() && files(t.path()).len() == 2);
    }

    #[test]
    fn another_microphone_goes_on_in_the_same_track() {
        let t = tempfile::tempdir().unwrap();
        let (mut s, fake, answer) = recording(t.path(), false);
        let change = |s: &mut Session, id: &str, works: bool| {
            s.add(MIC(id)).unwrap();
            // The one before is heard until this one works.
            let at = fake.now_ns() as f64 / S as f64;
            let before = fake.feeds.lock().len().checked_sub(1);
            if let Some(n) = before {
                fake.gives(n, 0.5, (at, at + 1.0));
            }
            let answer = answer.send(match works {
                true => Ok(()),
                false => Err(CaptureError::Device(
                    "microfone: o dispositivo não está conectado".into(),
                )),
            });
            answer.unwrap();
            soon("the answer", || *s.starting.lock() == Parts::default());
            fake.at(at + 1.0);
        };
        change(&mut s, "a", true);
        change(&mut s, "b", false);
        assert_eq!(fake.shared.mic.source().as_deref(), Some("a"));
        change(&mut s, "b", true);
        assert_eq!(fake.shared.mic.source().as_deref(), Some("b"));
        assert_eq!(s.status().warnings.len(), 1);
        // Both send for a moment, and then only the new one is there: its light and the one of the listener.
        fake.gives(0, 0.1, (23.0, 24.0));
        fake.gives(1, 0.25, (23.0, 24.0));
        soon("the old one off", || {
            fake.slots[1].0.lock().0.is_some() && fake.lights() <= 2
        });
        fake.at(24.0);
        let take = s.finish().unwrap();
        assert_eq!(take.mic.unwrap().offset, 21_000_000);
        let pcm = heard(&t.path().join("take-1-mic.wav"));
        let parts = [vec![16384; 96_000], vec![8192; 48_000]];
        assert!(pcm == parts.concat(), "{} samples", pcm.len());
    }

    /// Who does not want to be told is not listened to for it.
    #[test]
    fn nobody_listens_to_the_computer_when_nobody_wants_to_know() {
        let t = tempfile::tempdir().unwrap();
        let on = [true, false].map(|wanted| {
            let dir = t.path().join(wanted.to_string());
            std::fs::create_dir(&dir).unwrap();
            let (s, fake, _answer) = begun(&dir, false, wanted);
            *fake.plays.lock() = 0.5;
            // Three times what it takes to begin.
            let until = Instant::now() + Ears::EVERY * 3;
            while Instant::now() < until && fake.lights() == 0 {
                std::thread::sleep(Duration::from_millis(20));
            }
            fake.at(30.0);
            (s.hears(), fake.lights())
        });
        assert!(on[0].0.is_some() && on[0].1 == 1, "{on:?}");
        assert_eq!(on[1], (None, 0));
    }

    #[test]
    fn what_is_missing_is_said_while_it_records_and_not_during_a_pause() {
        let t = tempfile::tempdir().unwrap();
        let (mut s, fake, answer) = recording(t.path(), false);
        *fake.plays.lock() = 0.5;
        // Looks ten times a second for so long, while the microphone gives this.
        let look = |s: &Session, secs: f64, mic: Option<(usize, f32)>| {
            let mut said = vec![];
            let from = fake.now_ns() as f64 / S as f64;
            for i in 1..=(secs * 10.0) as i32 {
                let at = from + i as f64 / 10.0;
                if let Some((n, v)) = mic {
                    fake.gives(n, v, (at - 0.1, at));
                }
                fake.at(at);
                said = s.status().missing;
            }
            said
        };
        soon("listening", || s.hears().is_some());
        assert_eq!(look(&s, 2.0, None), []);
        assert_eq!(look(&s, 2.0, None), [Missing::Playing]);
        s.pause().unwrap();
        assert_eq!(look(&s, 10.0, None), []);
        s.resume().unwrap();
        assert_eq!(look(&s, 1.0, None), [], "it may be over");
        assert_eq!(look(&s, 3.0, None), [Missing::Playing]);
        s.add(Extra::System).unwrap();
        answer.send(Ok(())).unwrap();
        soon("the sound", || s.status().parts.system);
        assert_eq!(s.status().missing, []);
        soon("nobody listens any more", || s.hears().is_none());

        s.add(MIC("a")).unwrap();
        answer.send(Ok(())).unwrap();
        soon("the microphone", || s.status().parts.mic);
        assert_eq!(look(&s, 4.0, None), []);
        s.pause().unwrap();
        assert_eq!(look(&s, 60.0, None), []);
        s.resume().unwrap();
        assert_eq!(
            look(&s, 2.0, None),
            [Missing::Muted],
            "of a device that sends nothing"
        );
        assert_eq!(look(&s, 14.0, Some((1, 0.002))), []);
        assert_eq!(look(&s, 2.0, Some((1, 0.002))), [Missing::NoVoice]);
        s.add(MIC("b")).unwrap();
        answer.send(Ok(())).unwrap();
        soon("the other one", || {
            fake.shared.mic.source().as_deref() == Some("b")
        });
        assert_eq!(look(&s, 4.0, None), [], "nothing is known of it");
        assert_eq!(
            look(&s, 2.0, None),
            [Missing::Muted],
            "the last sound was of the one before"
        );
        assert_eq!(look(&s, 13.0, Some((2, 0.002))), []);

        let view = s.cfg.view.clone().unwrap();
        view.show(8, 8, vec![0; 256]);
        assert_eq!(look(&s, 1.0, Some((2, 0.002))), [], "the camera is off");
        s.add(Extra::Camera("c".into())).unwrap();
        answer.send(Ok(())).unwrap();
        soon("the camera", || s.status().parts.camera);
        assert_eq!(look(&s, 4.0, None), [Missing::NoVoice, Missing::Dark]);
        view.show(8, 8, vec![200; 256]);
        assert_eq!(look(&s, 1.0, None), [Missing::NoVoice]);
        // Its cable came loose: whoever shows the pictures takes away the last one.
        view.clear();
        assert_eq!(look(&s, 4.0, None), [Missing::NoVoice, Missing::Dark]);
        s.finish().unwrap();
    }

    #[test]
    fn a_computer_that_takes_long_to_be_heard_delays_nothing() {
        let t = tempfile::tempdir().unwrap();
        let (mut s, fake, _answer) = recording(t.path(), false);
        let hangs = fake.plays.lock();
        soon("opening", || fake.lights() == 1);
        let from = Instant::now();
        assert_eq!(s.status().missing, []);
        s.finish().unwrap();
        drop(s);
        assert!(from.elapsed() < Duration::from_secs(5), "{:?}", from.elapsed());
        drop(hangs);
        soon("it is let go", || fake.lights() == 0);
    }

    #[test]
    fn a_camera_without_its_cable_says_from_when_to_when() {
        let t = tempfile::tempdir().unwrap();
        let (mut s, _fake, _answer) = recording(t.path(), false);
        // Pictures each tenth of a second. One second without any is only a computer that is busy.
        for n in (0..=50).chain(60..=80).chain(130..=150) {
            s.shared.health.filmed(n * 100 * MS);
        }
        let gone = [(8, 13), (15, 20)].map(|(a, b)| TimeRange::new(a * SEC, b * SEC));
        assert_eq!(s.finish().unwrap().camera_gaps, gone);
        // Turned off, or one that was never there.
        let (mut s, ..) = recording(t.path(), false);
        s.shared.health.filmed(SEC);
        s.shared.health.forget_camera();
        assert_eq!(s.finish().unwrap().camera_gaps, []);
    }

    #[test]
    fn where_each_file_begins_survives_a_crash() {
        let t = tempfile::tempdir().unwrap();
        let (mut s, fake, answer) = recording(t.path(), false);
        s.saver = Some(Saver::start(&s.cfg, &s.shared, Duration::from_millis(5)));
        assert_eq!(starts(t.path(), "take-1"), Starts::default());
        s.add(MIC("a")).unwrap();
        answer.send(Ok(())).unwrap();
        soon("the microphone", || s.status().parts.mic);
        fake.gives(0, 0.5, (31.5, 32.0));
        let mut then = Starts {
            mic: Some(31_500_000),
            ..Default::default()
        };
        soon("the microphone on the disk", || {
            starts(t.path(), "take-1") == then
        });
        *s.shared.health.camera_at.lock() = Some(40_000_000);
        then.camera = Some(40_000_000);
        soon("the camera on the disk", || starts(t.path(), "take-1") == then);
        // It lost its cable once, and then again.
        let filmed = |t| s.shared.health.filmed(t);
        [40, 41, 45].into_iter().for_each(|t| filmed(t * SEC));
        let gone = |from, end| TimeRange::new(from * SEC, end);
        then.camera_gaps = vec![gone(41, 45 * SEC), gone(45, Us::MAX)];
        soon("the cable on the disk", || starts(t.path(), "take-1") == then);
        s.finish().unwrap();
        assert_eq!(starts(t.path(), "take-1"), then, "it has no project yet");
        forget_starts(t.path(), "take-1");
        assert_eq!(starts(t.path(), "take-1"), Starts::default());
        // What the first versions wrote was only the camera.
        let write = |s: &str| std::fs::write(starts_path(t.path(), "take-1"), s).unwrap();
        write("1500000");
        let old = Starts {
            camera: Some(1_500_000),
            ..Default::default()
        };
        assert_eq!(starts(t.path(), "take-1"), old);
        write("{\"camera\": ");
        assert_eq!(starts(t.path(), "take-1"), Starts::default());
    }
    fn on_disk(dir: &Path) -> Option<Telemetry> {
        serde_json::from_slice(&std::fs::read(telemetry_path(dir, "take-1")).ok()?).ok()
    }

    #[test]
    fn a_slow_disk_does_not_put_off_the_next_copy_for_minutes() {
        let next = |took: u64| Saver::next(Saver::EVERY, Duration::from_millis(took)).as_secs();
        assert_eq!([5, 300, 5_000].map(next), [10, 30, 60]);
    }

    #[test]
    fn what_a_crash_leaves_behind_has_the_pointer_and_the_drawing() {
        let t = tempfile::tempdir().unwrap();
        let mut s = session(t.path(), false);
        s.saver = Some(Saver::start(&s.cfg, &s.shared, Duration::from_millis(5)));
        let until = |what: &str, ok: &dyn Fn(Telemetry) -> bool| {
            let from = Instant::now();
            while !on_disk(t.path()).is_some_and(ok) {
                // It is there at once, unless a busy disk made the copy before this one slow.
                assert!(from.elapsed() < Saver::AT_MOST * 2, "never on the disk: {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let tel = &s.shared.telemetry;
        tel.push(S, InputEvent::Move(Vec2::new(100.0, 50.0)));
        tel.draw(2 * S, InkEvent::Board(Some(BoardStyle::White)));
        // Without the end of the recording there is no end of the board either.
        until("the board", &|t| {
            t.cursor.len() == 1 && t.boards.first().is_some_and(|b| b.end == Us::MAX)
        });
        let begin = InkEvent::Begin {
            tool: InkTool::Pen,
            color: Color::WHITE,
            width: 0.01,
            at: Vec2::ZERO,
        };
        tel.draw(3 * S, begin);
        until("the stroke", &|t| t.ink.len() == 1);
        tel.mark(4 * S);
        until("the mark", &|t| t.marks == [4_000_000]);
        let take = s.finish().unwrap();
        assert_eq!(take.telemetry.as_deref(), Some("take-1-telemetry.json"));
        assert_eq!(on_disk(t.path()).unwrap().boards[0].end, 20_000_000);
        assert_eq!(files(t.path()).len(), 2);
    }

    #[test]
    fn a_recording_is_named_by_its_project() {
        let t = tempfile::tempdir().unwrap();
        let take = session(t.path(), false).finish().unwrap();
        // The name of its files is not one for people.
        assert_eq!((&*take.name, &*take.screen.path), ("", "take-1-screen.mp4"));
    }

    #[test]
    fn a_video_that_could_not_be_closed_still_has_its_telemetry() {
        let t = tempfile::tempdir().unwrap();
        let mut s = session(t.path(), true);
        s.shared.telemetry.mark(4 * S);
        assert!(s.finish().is_err());
        assert_eq!(on_disk(t.path()).unwrap().marks, [4_000_000]);
    }

    #[test]
    fn drawing_and_whiteboard_are_kept_as_data() {
        let clock = Arc::new(SessionClock::default());
        clock.anchor(0);
        let b = TelemetryBuilder::new(clock.clone(), Rect::new(0.0, 0.0, 200.0, 100.0), 1.0);
        let begin = |tool| InkEvent::Begin {
            tool,
            color: Color::WHITE,
            width: 0.01,
            at: Vec2::new(20.0, 10.0),
        };
        b.draw(S, InkEvent::Extend(Vec2::ZERO)); // no stroke under the pen
        b.draw(S, begin(InkTool::Arrow));
        for i in 1..5 {
            b.draw(
                S + i * 1_000_000,
                InkEvent::Extend(Vec2::new(20.0 + i as f32, 50.0)),
            );
        }
        b.draw(2 * S, InkEvent::End);
        b.draw(2 * S, InkEvent::Extend(Vec2::new(200.0, 100.0)));
        b.draw(3 * S, begin(InkTool::Pen));
        b.draw(4 * S, InkEvent::Undo);
        b.draw(5 * S, InkEvent::Board(Some(BoardStyle::White)));
        b.draw(6 * S, begin(InkTool::Pen));
        b.draw(7 * S, InkEvent::Board(Some(BoardStyle::Black)));
        clock.pause(9 * S);
        b.draw(10 * S, begin(InkTool::Pen));
        b.draw(10 * S, InkEvent::Undo);
        let t = b.finish();
        let us = |s: i64| s * 1_000_000;
        assert_eq!(t.ink.len(), 3, "drawn and undone during the pause: never existed");
        assert_eq!(t.ink[0].points.len(), 2);
        assert_eq!((t.ink[0].points[1].x, t.ink[0].points[1].y), (0.12, 0.5));
        assert_eq!(
            t.ink[0].erased,
            Some(us(5)),
            "the board wipes the marks of the screen"
        );
        assert_eq!(t.ink[1].erased, Some(us(4)));
        assert_eq!(t.ink[2].erased, None, "changing the board keeps the drawing");
        let boards: Vec<_> = t.boards.iter().map(|b| (b.start, b.end, b.style)).collect();
        assert_eq!(
            boards,
            [
                (us(5), us(7), BoardStyle::White),
                (us(7), us(9), BoardStyle::Black)
            ]
        );
    }

    /// What the standards say of a colour, as (Y, Cb, Cr).
    const YUV: [(Matrix, bool, [[u8; 3]; 3]); 4] = [
        (
            Matrix::Bt601,
            false,
            [[81, 90, 240], [145, 54, 34], [41, 240, 110]],
        ),
        (
            Matrix::Bt601,
            true,
            [[76, 85, 255], [150, 44, 21], [29, 255, 107]],
        ),
        (
            Matrix::Bt709,
            false,
            [[63, 102, 240], [173, 42, 26], [32, 240, 118]],
        ),
        (
            Matrix::Bt709,
            true,
            [[54, 99, 255], [182, 30, 12], [18, 255, 116]],
        ),
    ];
    const RGB: [[u8; 3]; 3] = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
    /// Samples of `S` bytes, with padding that must not be read and nothing after the last row.
    fn plane<const S: usize>(
        (w, h): (usize, usize),
        stride: usize,
        sample: impl Fn(usize, usize) -> [u8; S],
    ) -> Vec<u8> {
        let mut b = vec![123; stride * (h - 1) + w * S];
        for (y, row) in b.chunks_mut(stride).enumerate() {
            for (x, p) in row.chunks_exact_mut(S).take(w).enumerate() {
                p.copy_from_slice(&sample(x, y));
            }
        }
        b
    }

    #[test]
    fn every_layout_of_a_camera_keeps_its_colours() {
        // Three bands of colour, in a picture of odd sizes.
        let (w, h) = (961, 541);
        let (cw, ch) = (481, 271);
        let bands = |p: Small, what: &str| {
            assert_eq!((p.0, p.1), (640, 360), "{what}");
            for (i, want) in RGB.into_iter().enumerate() {
                for (x, y) in [(20, 3), (100, 180), (180, 359)] {
                    let at = (y * 640 + i * 214 + x) * 4;
                    let got = &p.2[at..at + 4];
                    let near = got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 4);
                    assert!(near && got[3] == 255, "{what}: {got:?}, not {want:?}");
                }
            }
        };
        for (matrix, full_range, yuv) in YUV {
            let what = format!("{matrix:?} {full_range}");
            let color = ColorSpace { matrix, full_range };
            let of = |x: usize| yuv[x * 3 / w];
            let y = plane((w, h), 1024, |x, _| [of(x)[0]]);
            let uv = plane((cw, ch), 1024, |x, _| [of(x * 2)[1], of(x * 2)[2]]);
            let nv12 = |uv| {
                let y = Plane {
                    bytes: &y,
                    stride: 1024,
                    size: (w, h),
                    step: 1,
                    at: [0],
                };
                let uv = Plane {
                    bytes: uv,
                    stride: 1024,
                    size: (cw, ch),
                    step: 2,
                    at: [0, 1],
                };
                small_yuv(y, uv, color)
            };
            bands(nv12(&uv).unwrap(), &what);
            assert_eq!(nv12(&uv[1..]), None, "not a whole plane");
            // Four bytes for two pixels: the colours first, or the luma.
            let uyvy = plane((cw, h), 2000, |x, _| [1, 0, 2, 0].map(|k| of(x * 2)[k]));
            let yuyv = plane((cw, h), 2000, |x, _| [0, 1, 0, 2].map(|k| of(x * 2)[k]));
            for (bytes, y_at, uv_at) in [(&uyvy, 1, [0, 2]), (&yuyv, 0, [1, 3])] {
                let y = Plane {
                    bytes,
                    stride: 2000,
                    size: (w, h),
                    step: 2,
                    at: [y_at],
                };
                let uv = Plane {
                    bytes,
                    stride: 2000,
                    size: (cw, h),
                    step: 4,
                    at: uv_at,
                };
                bands(small_yuv(y, uv, color).unwrap(), &what);
            }
        }
        let bgra = plane((w, h), 3900, |x, _| {
            let [r, g, b] = RGB[x * 3 / w];
            [b, g, r, 0]
        });
        let p = Plane {
            bytes: &bgra,
            stride: 3900,
            size: (w, h),
            step: 4,
            at: [2, 1, 0, 3],
        };
        bands(small_rgb(p).unwrap(), "BGRA");
        assert_eq!(
            small_rgb(Plane {
                size: (w, h + 1),
                ..p
            }),
            None
        );
        assert_eq!(small_rgb(Plane { size: (0, h), ..p }), None);
        assert_eq!(
            small_rgb(Plane {
                stride: usize::MAX,
                ..p
            }),
            None
        );
    }

    #[test]
    fn a_picture_is_never_enlarged_and_its_fine_lines_become_grey() {
        for (from, to) in [
            ((1920, 1080), (640, 360)),
            ((1080, 1920), (360, 640)),
            ((1760, 1328), (640, 483)),
            ((320, 240), (320, 240)),
            ((641, 1), (640, 1)),
            ((5000, 1), (640, 1)),
            ((1, 1), (1, 1)),
        ] {
            assert_eq!(small_size(from), to);
        }
        let lines = |size: (usize, usize)| {
            let bytes = &plane(size, size.0 * 4, |x, y| [[0, 200][(x + y) % 2]; 4]);
            small_rgb(Plane {
                bytes,
                stride: size.0 * 4,
                size,
                step: 4,
                at: [0, 1, 2, 3],
            })
            .unwrap()
        };
        assert!(lines((1280, 720)).2.chunks(4).all(|p| p == [100, 100, 100, 255]));
        let same = lines((5, 3));
        assert_eq!(
            (same.0, same.1, same.2[0], same.2[4], same.2[20]),
            (5, 3, 0, 200, 200)
        );
    }

    #[test]
    fn whoever_gives_a_picture_never_waits() {
        // How many it takes of all that are offered for this long.
        let feed = |tx: &Sender<u8>, ms: u64| {
            let (from, mut taken, mut offered) = (Instant::now(), 0u8, 0u32);
            while from.elapsed() < Duration::from_millis(ms) {
                taken += tx.try_send(taken + 1).is_ok() as u8;
                offered += 1;
                std::thread::sleep(Duration::from_millis(1));
            }
            (taken, offered)
        };
        let view = CameraView::default();
        let slow = |n: u8| {
            std::thread::sleep(Duration::from_millis(60));
            Some((1, 1, vec![n; 4]))
        };
        let (viewer, tx) = Viewer::start(view.clone(), slow).unwrap();
        assert!(viewer.first(0).is_err() && view.latest().is_none());
        let (taken, offered) = feed(&tx, 700);
        assert!((3..=12).contains(&taken), "{taken}");
        assert!(offered > 36, "{offered}: some of them waited");
        drop(viewer);
        let last = view.latest().unwrap();
        assert_eq!(
            (last.rgba[0], last.number),
            (taken, taken as u64),
            "the last one stays"
        );
        // A camera that hangs may wake up when somebody else has the view.
        assert!(tx.try_send(99).is_err());

        let (viewer, tx) = Viewer::start(view.clone(), |n| Some((1, 1, vec![n; 4]))).unwrap();
        // Never more than it should. A busy computer may take fewer, but not in every half second.
        let enough = (0..20).any(|_| {
            let (taken, _) = feed(&tx, 500);
            assert!(taken <= 21, "{taken} in half a second");
            taken >= 5
        });
        drop(viewer);
        assert!(enough, "hardly a picture in ten seconds");
    }

    #[test]
    fn a_frozen_face_goes_away_and_a_camera_that_wakes_up_is_waited_for() {
        let view = CameraView::default();
        view.show(1, 1, vec![7; 4]);
        let (viewer, tx) = Viewer::start(view.clone(), |n: u8| (n > 0).then(|| (1, 1, vec![n; 4]))).unwrap();
        let give = |n: u8| {
            while tx.try_send(n).is_err() {
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        std::thread::sleep(Viewer::STILL + Duration::from_millis(300));
        assert_eq!(
            view.latest().unwrap().rgba,
            [7; 4],
            "of the preview that came before"
        );
        give(0);
        std::thread::sleep(Duration::from_millis(60));
        assert!(
            viewer.first(0).is_err(),
            "a picture nobody can read is not a picture"
        );
        give(8);
        let from = Instant::now();
        while view.latest().is_some() {
            assert!(from.elapsed() < Viewer::FIRST, "frozen");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(viewer.first(0).is_ok() && from.elapsed() > Viewer::STILL - Duration::from_millis(100));
        give(9);
        std::thread::sleep(Duration::from_millis(100));
        let back = view.latest().unwrap();
        // Whoever draws them tells them apart by the number.
        assert_eq!((back.rgba[0], back.number), (9, 3));
    }

    #[test]
    fn a_level_falls_by_itself() {
        let p = Peak::default();
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        assert_eq!(p.at(t), 0.0);
        for n in (0..=200).step_by(20) {
            p.push_at(0.5, ms(n));
            for later in [0, 10, 19, 40] {
                assert_eq!(p.at(ms(n + later)), 0.5, "a steady sound does not flicker");
            }
        }
        for n in (220..=260).step_by(20) {
            p.push_at(0.1, ms(n));
        }
        assert!(
            (p.at(ms(260)) - 0.44).abs() < 1e-4,
            "a peak is not forgotten at once, nor kept by what is quieter"
        );
        assert!((0.1..0.4).contains(&p.at(ms(300))) && p.at(ms(1000)) < 1e-3);
        p.push_at(f32::NAN, ms(1000));
        assert!(p.at(ms(1000)) < 1e-3);
        p.push_at(7.0, ms(1010));
        assert_eq!(p.at(ms(1010)), 1.0);
        // Two threads may see the clock in another order.
        assert_eq!(p.at(ms(900)), 1.0);
    }

    /// A file on a disk that somebody else may fill.
    #[derive(Default, Clone)]
    struct Disk(Arc<Mutex<(Vec<u8>, usize)>>, usize);
    impl Seek for Disk {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            let SeekFrom::Start(at) = to else {
                return Err(std::io::ErrorKind::Unsupported.into());
            };
            self.1 = at as usize;
            Ok(at)
        }
    }
    impl Write for Disk {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let (data, room) = &mut *self.0.lock();
            // As much as fits, like a real one: a write may stop half way.
            let n = b.len().min(room.saturating_sub(self.1));
            if n == 0 && !b.is_empty() {
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            data.resize(data.len().max(self.1 + n), 0);
            data[self.1..self.1 + n].copy_from_slice(&b[..n]);
            self.1 += n;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_disk_that_is_full_for_a_moment_costs_nothing() {
        let disk = Disk::default();
        disk.0.lock().1 = usize::MAX;
        let mut w = WavWriter::new(disk.clone()).unwrap();
        let second = |v: f32| vec![v; RATE as usize * 2];
        (0..3).for_each(|_| w.write(&second(0.25)));
        let full = disk.0.lock().0.len() + 1001;
        disk.0.lock().1 = full;
        (0..3).for_each(|_| w.write(&second(0.5)));
        assert!(w.trouble.lock().is_some());
        disk.0.lock().1 = usize::MAX;
        (0..3).for_each(|_| w.write(&second(0.75)));
        assert_eq!(*w.trouble.lock(), None);
        assert_eq!(w.finish().unwrap(), 9 * RATE as u64);
        let b = &disk.0.lock().0;
        assert_eq!(b.len(), 44 + 9 * RATE as usize * 4);
        let at = |s: f32| {
            let i = 44 + (s * RATE as f32) as usize * 4;
            i16::from_le_bytes([b[i], b[i + 1]])
        };
        assert_eq!([at(1.5), at(4.5), at(7.5)], [8192, 16384, 24575]);
    }

    #[test]
    fn a_disk_that_stays_full_leaves_what_was_recorded_and_bounded_memory() {
        let disk = Disk::default();
        disk.0.lock().1 = usize::MAX;
        let mut w = WavWriter::new(disk.clone()).unwrap();
        let second = vec![0.25; RATE as usize * 2];
        (0..10).for_each(|_| w.write(&second));
        let full = disk.0.lock().0.len();
        disk.0.lock().1 = full;
        for _ in 0..100 {
            w.write(&second);
            assert!(w.buf.len() <= WavWriter::<Disk>::MOST + second.len() * 2);
        }
        let header = |b: &[u8]| u32::from_le_bytes(b[40..44].try_into().unwrap()) as usize;
        // The disk has room again after more than what waits: the rest keeps its place, the hole is silent.
        disk.0.lock().1 = usize::MAX;
        (0..3).for_each(|_| w.write(&second));
        disk.0.lock().1 = 0;
        w.write(&second);
        let kept = w.finish().unwrap() as usize;
        let b = &disk.0.lock().0;
        assert!(
            (112 * RATE as usize..=114 * RATE as usize).contains(&kept),
            "{kept}"
        );
        assert!(header(b) >= 100 * RATE as usize * 4 && header(b) <= kept * 4);
        let at =
            |s: usize| i16::from_le_bytes([b[44 + s * RATE as usize * 4], b[45 + s * RATE as usize * 4]]);
        assert_eq!([at(5), at(20), at(111)], [8192, 0, 8192]);
    }
}
