//! What every operating system shares: one clock for all tracks, gapless audio files, telemetry and the
//! `Recording` handle. A backend only has to deliver samples stamped with the host clock.

// The development backend uses only part of what the real ones need.
#![cfg_attr(target_os = "linux", allow(dead_code))]

use crate::{CaptureError, RecordConfig, RecordStatus, Recording, Result};
use parking_lot::Mutex;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::thread::JoinHandle;
use takeo_core::geom::{Rect, Vec2};
use takeo_core::model::{new_id, MediaRef, Take};
use takeo_core::telemetry::{
    Button, Click, CursorSample, CursorShape, KeyPress, Scroll, ShapeChange, Telemetry,
};
use takeo_core::time::{Us, MS};

/// Host clock to take time. One instance is shared by screen, camera, audio and telemetry, so the tracks are
/// in sync by construction and a pause cuts all of them alike. Any monotonic nanosecond clock serves, as long as
/// every track of a recording uses the same one.
#[derive(Default)]
pub struct SessionClock(Mutex<ClockState>);
#[derive(Default)]
struct ClockState {
    t0: Option<i64>,
    pauses: Vec<(i64, Option<i64>)>,
}
impl SessionClock {
    /// Called with the first screen frame; later calls are ignored.
    pub fn anchor(&self, host_ns: i64) {
        self.0.lock().t0.get_or_insert(host_ns);
    }
    pub fn anchored(&self) -> bool {
        self.0.lock().t0.is_some()
    }
    pub fn pause(&self, host_ns: i64) {
        let mut s = self.0.lock();
        if s.pauses.last().is_none_or(|p| p.1.is_some()) {
            s.pauses.push((host_ns, None));
        }
    }
    pub fn resume(&self, host_ns: i64) {
        if let Some((a, b @ None)) = self.0.lock().pauses.last_mut() {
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
        let s = self.0.lock();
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
        let s = self.0.lock();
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
}
impl AudioTrack {
    pub fn create(path: &Path, clock: Arc<SessionClock>) -> std::io::Result<Self> {
        let mut wav = WavWriter::create(path)?;
        // About ten seconds of buffers: the callback of the audio device must never wait for the disk.
        let (tx, rx) = crossbeam_channel::bounded::<(i64, Vec<f32>)>(1000);
        let thread = std::thread::Builder::new()
            .name("takeo-audio".into())
            .spawn(move || {
                let mut al = Aligner { next: 0 };
                for (t, pcm) in rx {
                    let p = al.place(t, pcm.len() / 2);
                    wav.silence(p.silence)?;
                    wav.write(&pcm[p.skip * 2..])?;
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

struct WavWriter {
    f: BufWriter<File>,
    frames: u64,
    header_at: u64,
}
impl WavWriter {
    fn create(path: &Path) -> std::io::Result<Self> {
        let mut w = Self {
            f: BufWriter::with_capacity(256 << 10, File::create(path)?),
            frames: 0,
            header_at: 0,
        };
        w.header()?;
        Ok(w)
    }
    fn header(&mut self) -> std::io::Result<()> {
        // Sizes saturate: a file past 4 GB (over six hours) is still read to its end by our own reader.
        let data = u32::try_from(self.frames * 4).unwrap_or(u32::MAX - 36);
        let f = &mut self.f;
        f.seek(SeekFrom::Start(0))?;
        f.write_all(b"RIFF")?;
        f.write_all(&(data + 36).to_le_bytes())?;
        f.write_all(b"WAVEfmt ")?;
        f.write_all(&16u32.to_le_bytes())?;
        f.write_all(&1u16.to_le_bytes())?;
        f.write_all(&2u16.to_le_bytes())?;
        f.write_all(&RATE.to_le_bytes())?;
        f.write_all(&(RATE * 4).to_le_bytes())?;
        f.write_all(&4u16.to_le_bytes())?;
        f.write_all(&16u16.to_le_bytes())?;
        f.write_all(b"data")?;
        f.write_all(&data.to_le_bytes())?;
        f.seek(SeekFrom::End(0))?;
        self.header_at = self.frames;
        Ok(())
    }
    fn write(&mut self, pcm: &[f32]) -> std::io::Result<()> {
        let mut buf = Vec::with_capacity(pcm.len() * 2);
        for v in pcm {
            buf.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
        }
        self.f.write_all(&buf)?;
        self.frames += (pcm.len() / 2) as u64;
        if self.frames - self.header_at > 5 * RATE as u64 {
            self.header()?;
        }
        Ok(())
    }
    fn silence(&mut self, mut frames: usize) -> std::io::Result<()> {
        let zero = [0u8; 4096];
        self.frames += frames as u64;
        while frames > 0 {
            let n = frames.min(zero.len() / 4);
            self.f.write_all(&zero[..n * 4])?;
            frames -= n;
        }
        Ok(())
    }
    fn finish(mut self) -> std::io::Result<u64> {
        self.header()?;
        self.f.flush()?;
        Ok(self.frames)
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
}

/// Collects input and converts it to positions inside the recorded area.
pub struct TelemetryBuilder {
    clock: Arc<SessionClock>,
    state: Mutex<TelemetryState>,
}
struct TelemetryState {
    area: Rect,
    out: Telemetry,
}
impl TelemetryBuilder {
    /// `area` is the recorded rectangle in global coordinates.
    pub fn new(clock: Arc<SessionClock>, area: Rect, scale: f32) -> Self {
        Self {
            clock,
            state: Mutex::new(TelemetryState {
                area,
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
            (None, InputEvent::Up(_) | InputEvent::Shape(_)) => self.clock.position(host_ns),
            _ => return,
        } / 1000;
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
            InputEvent::Shape(shape) => {
                if o.shapes.last().is_none_or(|l| l.shape != shape) {
                    o.shapes.push(ShapeChange { t, shape });
                }
            }
        }
    }
    pub fn mark(&self, host_ns: i64) {
        let t = self.clock.position(host_ns) / 1000;
        self.state.lock().out.marks.push(t);
    }
    /// Sorted: events of different kinds come from different threads.
    pub fn finish(&self) -> Telemetry {
        let mut o = std::mem::take(&mut self.state.lock().out);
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
        let files = self.backend.stop(end)?;
        if end <= 0 || !files.screen.exists() {
            return Err(CaptureError::Backend(
                self.shared
                    .health
                    .failure()
                    .unwrap_or_else(|| "nenhuma imagem foi gravada".into()),
            ));
        }
        let telemetry = self.shared.telemetry.finish();
        let tel_path = self.cfg.dir.join(format!("{}-telemetry.json", self.cfg.prefix));
        let json = serde_json::to_vec(&telemetry).map_err(|e| CaptureError::Backend(e.to_string()))?;
        std::fs::write(&tel_path, json)?;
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
        Ok(Take {
            id: new_id("take"),
            name: self.cfg.prefix.clone(),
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
            telemetry: Some(file_name(&tel_path)),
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
    fn status(&self) -> RecordStatus {
        let h = &self.shared.health;
        RecordStatus {
            elapsed: self.shared.clock.position(self.backend.now_ns()) / 1000,
            paused: self.shared.clock.paused(),
            mic_level: self.shared.mic.as_ref().map_or(0.0, |t| t.level()),
            system_level: self.shared.system.as_ref().map_or(0.0, |t| t.level()),
            frames: h.frames.load(Relaxed),
            dropped: h.dropped.load(Relaxed),
            failure: h.failure.lock().clone(),
            warnings: h.warnings.lock().clone(),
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
    const S: i64 = 1_000_000_000;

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
}
