//! What every operating system shares: one clock for all tracks, gapless audio files, telemetry and the
//! `Recording` handle. A backend only has to deliver samples stamped with the host clock.

// The development backend uses only part of what the real ones need.
#![cfg_attr(target_os = "linux", allow(dead_code))]

use crate::{
    CameraView, CaptureError, Extra, InkEvent, Level, Parts, RecordConfig, RecordStatus, Recording, Result,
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
use takeo_core::time::{Us, MS};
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
pub struct AudioTrack {
    tx: Option<crossbeam_channel::Sender<(i64, Vec<f32>)>>,
    thread: Option<JoinHandle<std::io::Result<u64>>>,
    clock: Arc<SessionClock>,
    path: PathBuf,
    level: Arc<AtomicU32>,
    lost: AtomicU64,
    trouble: Trouble,
}
impl AudioTrack {
    pub fn create(path: &Path, clock: Arc<SessionClock>) -> std::io::Result<Self> {
        let mut wav = WavWriter::new(File::create(path)?)?;
        let trouble = wav.trouble.clone();
        // About ten seconds of buffers: the callback of the audio device must never wait for the disk.
        let (tx, rx) = crossbeam_channel::bounded::<(i64, Vec<f32>)>(1000);
        let thread = std::thread::Builder::new()
            .name("takeo-audio".into())
            .spawn(move || {
                let mut al = Aligner { next: 0 };
                for (t, pcm) in rx {
                    let p = al.place(t, pcm.len() / 2);
                    wav.silence(p.silence);
                    wav.write(&pcm[p.skip * 2..]);
                }
                wav.finish()
            })?;
        Ok(Self {
            tx: Some(tx),
            thread: Some(thread),
            clock,
            path: path.into(),
            level: Arc::default(),
            lost: AtomicU64::new(0),
            trouble,
        })
    }
    /// Interleaved stereo f32 at 48 kHz; `host_ns` is the capture time of the first sample.
    pub fn push(&self, host_ns: i64, pcm: &[f32]) {
        let peak = pcm.iter().fold(0f32, |m, v| m.max(v.abs())).min(1.0);
        // Falls slowly, so the meter can be read at the rate of the interface.
        let shown = f32::from_bits(self.level.load(Relaxed)) * 0.85;
        self.level.store(peak.max(shown).to_bits(), Relaxed);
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
        if let Some(tx) = &self.tx {
            if tx.try_send((t, pcm[skip * 2..frames * 2].to_vec())).is_err() {
                self.lost.fetch_add(1, Relaxed);
            }
        }
    }
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Relaxed))
    }
    /// The source is gone: the level is zero, not the last one. On Windows the track gets silence instead.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn silent(&self) {
        self.level.store(0f32.to_bits(), Relaxed);
    }
    /// The sound is not reaching the disk now: why. It goes on by itself when the disk lets it.
    pub fn trouble(&self) -> Option<String> {
        self.trouble.lock().clone()
    }
    /// `None` when not a single sample arrived. The file is removed in that case.
    pub fn finish(mut self) -> Result<Option<MediaRef>> {
        drop(self.tx.take());
        let written = match self.thread.take().map(JoinHandle::join) {
            Some(Ok(r)) => r?,
            _ => {
                return Err(CaptureError::Backend(
                    "a gravação do áudio foi interrompida".into(),
                ))
            }
        };
        let lost = self.lost.load(Relaxed);
        if lost > 0 {
            tracing::warn!(lost, path = %self.path.display(), "audio chunks lost: disk too slow");
        }
        if written == 0 {
            let _ = std::fs::remove_file(&self.path);
            return Ok(None);
        }
        Ok(Some(MediaRef::new(file_name(&self.path))))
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
    pub fn push(&self, v: f32) {
        self.push_at(v, Instant::now());
    }
    fn push_at(&self, v: f32, now: Instant) {
        let shown = self.at(now);
        *self.0.lock() = Some((v.clamp(0.0, 1.0).max(shown), now));
    }
    /// As the meter of the microphone falls, which hears a hundred times a second.
    fn at(&self, now: Instant) -> f32 {
        self.0.lock().map_or(0.0, |(v, from)| {
            v * 0.88f32.powf(now.saturating_duration_since(from).as_secs_f32() * 100.0)
        })
    }
}
/// The peak, and what must live for it to go on.
impl<T: Send> Level for (Peak, T) {
    fn level(&self) -> f32 {
        self.0.at(Instant::now())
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

// ------------------------------------------------------------------------------------------- session

/// Shared by the backend's callbacks.
#[derive(Clone)]
pub struct Shared {
    pub clock: Arc<SessionClock>,
    pub mic: Option<Arc<AudioTrack>>,
    pub system: Option<Arc<AudioTrack>>,
    pub telemetry: Arc<TelemetryBuilder>,
    pub health: Arc<Health>,
}
#[derive(Default)]
pub struct Health {
    pub frames: AtomicU64,
    pub dropped: AtomicU64,
    /// Take time of the first picture of the camera, once there is one.
    pub camera_at: Mutex<Option<Us>>,
    failure: Mutex<Option<String>>,
    warnings: Mutex<Vec<String>>,
}
impl Health {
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
/// Exists only while recording: afterwards it is in the take.
fn camera_at_path(dir: &Path, prefix: &str) -> PathBuf {
    dir.join(format!("{prefix}-starts.json"))
}
pub fn camera_offset(dir: &Path, prefix: &str) -> Option<Us> {
    serde_json::from_slice(&std::fs::read(camera_at_path(dir, prefix)).ok()?).ok()
}

/// Copies to the disk what is only in memory: neither the pointer nor what is drawn is in the picture, so without
/// them a crash would leave a lesson without its whiteboard.
struct Saver {
    stop: Option<crossbeam_channel::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}
impl Saver {
    const EVERY: Duration = Duration::from_secs(10);
    fn start(cfg: &RecordConfig, shared: &Shared, every: Duration) -> Self {
        let (stop, stopped) = crossbeam_channel::bounded(0);
        let (dir, prefix) = (cfg.dir.clone(), cfg.prefix.clone());
        let (telemetry, health) = (shared.telemetry.clone(), shared.health.clone());
        let thread = std::thread::Builder::new()
            .name("takeo-telemetry".into())
            .spawn(move || {
                let (mut wait, mut camera) = (every, None);
                while let Err(crossbeam_channel::RecvTimeoutError::Timeout) = stopped.recv_timeout(wait) {
                    let from = Instant::now();
                    let at = *health.camera_at.lock();
                    let r = match at.filter(|_| at != camera) {
                        Some(t) => write_whole(&camera_at_path(&dir, &prefix), t.to_string().as_bytes()),
                        None => Ok(()),
                    };
                    if r.is_ok() {
                        camera = at;
                    }
                    let r = r.and_then(|()| match telemetry.so_far() {
                        Some(t) => write_telemetry(&dir, &prefix, &t),
                        None => Ok(()),
                    });
                    if let Err(e) = r {
                        tracing::warn!("copy of the telemetry: {e}");
                    }
                    // It grows with the recording: after some hours it is written less often.
                    wait = every.max(from.elapsed() * 100);
                }
            })
            .inspect_err(|e| tracing::error!("telemetry thread: {e}"))
            .ok();
        Self {
            stop: Some(stop),
            thread,
        }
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
    saver: Option<Saver>,
    stopped: bool,
}
impl Session {
    /// Creates the shared parts for a configuration. `area` in global coordinates.
    pub fn shared(cfg: &RecordConfig, area: Rect, scale: f32) -> Result<Shared> {
        let clock = Arc::new(SessionClock::default());
        let track = |on: bool, name: &str| -> Result<Option<Arc<AudioTrack>>> {
            if !on {
                return Ok(None);
            }
            let path = cfg.dir.join(format!("{}-{name}.wav", cfg.prefix));
            Ok(Some(Arc::new(AudioTrack::create(&path, clock.clone())?)))
        };
        Ok(Shared {
            mic: track(cfg.mic.is_some(), "mic")?,
            system: track(cfg.system_audio, "system")?,
            telemetry: Arc::new(TelemetryBuilder::new(clock.clone(), area, scale)),
            health: Arc::default(),
            clock,
        })
    }
    pub fn new(cfg: RecordConfig, shared: Shared, backend: Box<dyn Backend>) -> Self {
        Self {
            saver: Some(Saver::start(&cfg, &shared, Saver::EVERY)),
            cfg,
            shared,
            backend,
            stopped: false,
        }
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
        let files = files?;
        if end <= 0 || !files.screen.exists() {
            return Err(CaptureError::Backend(
                self.shared
                    .health
                    .failure()
                    .unwrap_or_else(|| "nenhuma imagem foi gravada".into()),
            ));
        }
        // A track that failed is a warning, not a reason to lose the video.
        let close = |t: Option<Arc<AudioTrack>>, what: &str| -> Option<MediaRef> {
            let t = unwrap_arc(t?)?;
            match t.finish() {
                Ok(r) => r,
                Err(e) => {
                    self.shared.health.warn(format!("{what}: {e}"));
                    None
                }
            }
        };
        let mic = close(self.shared.mic.take(), "microfone");
        let system = close(self.shared.system.take(), "som do sistema");
        let _ = std::fs::remove_file(camera_at_path(&self.cfg.dir, &self.cfg.prefix));
        Ok(Take {
            id: new_id("take"),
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
/// Backends must drop their clones in `stop`; one that leaks costs its track, not a deadlock.
fn unwrap_arc(mut a: Arc<AudioTrack>) -> Option<AudioTrack> {
    for _ in 0..100 {
        match Arc::try_unwrap(a) {
            Ok(t) => return Some(t),
            Err(back) => a = back,
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    tracing::error!("audio track still shared after stop");
    None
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
    fn add(&mut self, _what: Extra) -> Result<()> {
        Err(CaptureError::Backend(
            "não é possível ligar isso durante a gravação".into(),
        ))
    }
    fn status(&self) -> RecordStatus {
        let h = &self.shared.health;
        for (track, what) in [
            (&self.shared.mic, "o som do microfone"),
            (&self.shared.system, "o som do sistema"),
        ] {
            if let Some(why) = track.as_ref().and_then(|t| t.trouble()) {
                h.warn(format!("{what} não está sendo guardado: {why}"));
            }
        }
        RecordStatus {
            elapsed: self.shared.clock.position(self.backend.now_ns()) / 1000,
            paused: self.shared.clock.paused(),
            mic_level: self.shared.mic.as_ref().map_or(0.0, |t| t.level()),
            system_level: self.shared.system.as_ref().map_or(0.0, |t| t.level()),
            frames: h.frames.load(Relaxed),
            dropped: h.dropped.load(Relaxed),
            failure: h.failure.lock().clone(),
            warnings: h.warnings.lock().clone(),
            parts: Parts {
                camera: self.cfg.camera.is_some(),
                mic: self.shared.mic.is_some(),
                system: self.shared.system.is_some(),
            },
            missing: vec![],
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

    #[test]
    fn audio_gaps_become_silence_and_pauses_disappear() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(SessionClock::default());
        let t = AudioTrack::create(&dir.path().join("a.wav"), clock.clone()).unwrap();
        clock.anchor(10 * S);
        let tone = vec![0.5f32; 48_000 / 10 * 2];
        t.push(10 * S - S / 20, &tone); // half of it precedes the start
        t.push(11 * S, &tone);
        clock.pause(11 * S + S / 10);
        t.push(12 * S, &tone); // paused: ignored
        clock.resume(20 * S);
        t.push(20 * S, &tone);
        assert!(t.level() > 0.4);
        t.silent();
        assert_eq!(t.level(), 0.0);
        let r = t.finish().unwrap().unwrap();
        assert_eq!(r.path, "a.wav");
        let b = std::fs::read(dir.path().join("a.wav")).unwrap();
        let data = u32::from_le_bytes(b[40..44].try_into().unwrap()) as usize;
        assert_eq!(data, b.len() - 44);
        let pcm: Vec<i16> = b[44..]
            .chunks(4)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        // 1.0 s + 0.1 s before the pause + 0.1 s after it.
        assert!((pcm.len() as i64 - 57_600).abs() < 100, "{}", pcm.len());
        assert!(pcm[1000] > 16_000 && pcm[24_000] == 0 && pcm[48_100] > 16_000 && pcm[57_000] > 16_000);
    }

    #[test]
    fn a_silent_track_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        let t = AudioTrack::create(&p, Arc::default()).unwrap();
        assert!(t.finish().unwrap().is_none());
        assert!(!p.exists());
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

    struct Blind {
        dir: PathBuf,
        fails: bool,
    }
    impl Backend for Blind {
        fn now_ns(&self) -> i64 {
            20 * S
        }
        fn stop(&mut self, _: Us) -> Result<BackendFiles> {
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
    fn session(dir: &Path, fails: bool) -> Session {
        let cfg = RecordConfig {
            source: crate::Source::Display(0),
            fps: 30,
            camera: None,
            mic: None,
            system_audio: false,
            dir: dir.into(),
            prefix: "take-1".into(),
            view: None,
        };
        let shared = Session::shared(&cfg, Rect::new(0.0, 0.0, 200.0, 100.0), 1.0).unwrap();
        shared.clock.anchor(0);
        let backend = Blind {
            dir: dir.into(),
            fails,
        };
        Session::new(cfg, shared, Box::new(backend))
    }
    fn on_disk(dir: &Path) -> Option<Telemetry> {
        serde_json::from_slice(&std::fs::read(telemetry_path(dir, "take-1")).ok()?).ok()
    }

    #[test]
    fn what_a_crash_leaves_behind_has_the_pointer_and_the_drawing() {
        let t = tempfile::tempdir().unwrap();
        let mut s = session(t.path(), false);
        s.saver = Some(Saver::start(&s.cfg, &s.shared, Duration::from_millis(5)));
        let until = |what: &str, ok: &dyn Fn(Telemetry) -> bool| {
            let from = Instant::now();
            while !on_disk(t.path()).is_some_and(ok) {
                assert!(
                    from.elapsed() < Duration::from_secs(20),
                    "never on the disk: {what}"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let tel = &s.shared.telemetry;
        tel.push(S, InputEvent::Move(Vec2::new(100.0, 50.0)));
        *s.shared.health.camera_at.lock() = Some(1_500_000);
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
        assert_eq!(camera_offset(t.path(), "take-1"), Some(1_500_000));
        let take = s.finish().unwrap();
        assert_eq!(take.telemetry.as_deref(), Some("take-1-telemetry.json"));
        assert_eq!(on_disk(t.path()).unwrap().boards[0].end, 20_000_000);
        assert_eq!(camera_offset(t.path(), "take-1"), None, "now it is in the take");
        assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 2);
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
        let (taken, _) = feed(&tx, 500);
        assert!((5..=21).contains(&taken), "{taken} in half a second");
        drop(viewer);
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
        p.push_at(0.5, t);
        assert_eq!(p.at(t), 0.5);
        p.push_at(0.1, ms(10));
        assert!(
            (p.at(ms(10)) - 0.44).abs() < 1e-4,
            "a peak is not forgotten at once"
        );
        assert!((0.1..0.4).contains(&p.at(ms(60))) && p.at(ms(1000)) < 1e-3);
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
