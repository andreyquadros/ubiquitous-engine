//! The soundtrack of a project, for any stretch of its timeline.
//!
//! Every sample is a function of its position alone: whatever has memory (noise model, compressor, stretch,
//! limiter) runs over fixed pages with a warm-up. So the player can seek and ask for 20 ms at a time, the export
//! can go through in one-second blocks, several threads can share the work, and all of them hear the same.

use crate::audio::{self, us_to_frames, AudioSource, MemSource, RATE};
use crate::dsp::{Limiter, Meter, VoiceFx};
use crate::stretch::{varispeed, Stretch};
use crate::*;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::f32::consts::FRAC_PI_2;
use std::sync::atomic::AtomicUsize;
use takeo_core::autoedit::LevelTrack;
use takeo_core::model::{MediaRef, Project, Take};
use takeo_core::telemetry::Telemetry;
use takeo_core::time::{merge_ranges, TimeRange, MS};
use takeo_core::timeline::TimelineMap;

// ------------------------------------------------------------------------------------------------ pool

/// Open files and the expensive things computed from them, kept between edits. Share one per project.
#[derive(Default)]
pub struct AudioPool {
    cache_dir: Option<PathBuf>,
    tracks: Mutex<HashMap<PathBuf, Arc<Track>>>,
}
impl AudioPool {
    /// `cache_dir` keeps the decoded copies of compressed files (music, imported videos) between sessions;
    /// without it they are temporary.
    pub fn new(cache_dir: Option<PathBuf>) -> Self {
        Self {
            cache_dir,
            tracks: Mutex::default(),
        }
    }
    /// A file, or a `builtin:` bed.
    fn track(&self, path: &Path, cancel: &AtomicBool) -> Result<Arc<Track>> {
        if let Some(t) = self.tracks.lock().get(path) {
            return Ok(t.clone());
        }
        // Outside the lock: decoding a long file takes seconds and the player goes on with the others.
        let builtin = path.to_str().filter(|p| p.starts_with("builtin:"));
        let src: Box<dyn AudioSource> = match builtin {
            Some(name) => Box::new(MemSource(
                beds::bed(name).ok_or_else(|| MediaError::NotFound(path.into()))?,
            )),
            None => {
                let cache = self.cache_dir.as_ref().map(|d| {
                    d.join(format!(
                        "audio-{:016x}.wav",
                        fnv(path.to_string_lossy().as_bytes())
                    ))
                });
                audio::open(path, cache.as_deref(), cancel)?
            }
        };
        let t = Arc::new(Track {
            frames: src.frames(),
            src: Mutex::new(src),
            levels: Mutex::default(),
            voices: Mutex::default(),
        });
        Ok(self.tracks.lock().entry(path.into()).or_insert(t).clone())
    }
    /// Forgets the files, for example after one was replaced on the disk.
    pub fn clear(&self) {
        self.tracks.lock().clear();
    }
}
/// Stable between runs and versions, unlike the hasher of the standard library.
fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

struct Track {
    frames: u64,
    src: Mutex<Box<dyn AudioSource>>,
    levels: Mutex<Option<Arc<Levels>>>,
    voices: Mutex<HashMap<(bool, bool), Arc<Voice>>>,
}
struct Levels {
    track: LevelTrack,
    noise: f32,
    speech: f32,
}
impl Track {
    fn read(&self, at: i64, out: &mut [f32]) -> Result<()> {
        self.src.lock().read(at, out)
    }
    fn levels(&self, cancel: &AtomicBool) -> Result<Arc<Levels>> {
        let mut l = self.levels.lock();
        if let Some(l) = &*l {
            return Ok(l.clone());
        }
        let mut src = Shared(self);
        let track = audio::levels_track(&mut src, false, &mut |_| {}, cancel)?;
        // Digital silence says nothing about the room.
        let mut live: Vec<f32> = track
            .db
            .iter()
            .copied()
            .filter(|d| *d > audio::FLOOR_DB + 1.0)
            .collect();
        live.sort_by(f32::total_cmp);
        let at = |p: f32| {
            live.get((live.len().saturating_sub(1) as f32 * p) as usize)
                .copied()
                .unwrap_or(audio::FLOOR_DB)
        };
        let new = Arc::new(Levels {
            noise: at(0.10),
            speech: at(0.95),
            track,
        });
        *l = Some(new.clone());
        Ok(new)
    }
    /// The track with the voice effects; made once per combination.
    fn voice(self: &Arc<Self>, denoise: bool, enhance: bool, cancel: &AtomicBool) -> Result<Arc<Voice>> {
        if let Some(v) = self.voices.lock().get(&(denoise, enhance)) {
            return Ok(v.clone());
        }
        let l = self.levels(cancel)?;
        let mut noise = None;
        if denoise {
            // The quietest second that is not digital silence is the room by itself.
            const W: usize = 100;
            let db = &l.track.db;
            let w = W.min(db.len());
            let quiet = db
                .windows(w.max(1))
                .step_by(10)
                .enumerate()
                .filter(|(_, w)| w.iter().all(|d| *d > audio::FLOOR_DB + 1.0))
                .map(|(i, w)| (w.iter().sum::<f32>(), i * 10))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, hop)) = quiet {
                let mut x = vec![0f32; w * RATE as usize / 100 * 2];
                self.read((hop * RATE as usize / 100) as i64, &mut x)?;
                noise = Some(x.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5).collect::<Vec<_>>());
            }
        }
        // Nothing louder than a whisper of noise: there is no voice to bring up.
        let level = (enhance && l.speech > -70.0).then_some(l.speech);
        let v = Arc::new(Voice {
            track: self.clone(),
            fx: VoiceFx::new(noise.as_deref(), level),
            pages: Mutex::default(),
        });
        Ok(self.voices.lock().entry((denoise, enhance)).or_insert(v).clone())
    }
}
struct Shared<'a>(&'a Track);
impl AudioSource for Shared<'_> {
    fn frames(&self) -> u64 {
        self.0.frames
    }
    fn read(&mut self, at: i64, out: &mut [f32]) -> Result<()> {
        self.0.read(at, out)
    }
}

/// A microphone track with its effects, computed one second at a time.
struct Voice {
    track: Arc<Track>,
    fx: VoiceFx,
    pages: Mutex<VecDeque<(i64, Arc<Vec<f32>>)>>,
}
impl Voice {
    const PAGE: usize = RATE as usize;
    /// Overlap between pages. They are nearly equal there; the fade hides what is left.
    const JOIN: usize = 960;
    const KEEP: usize = 24;

    fn page(&self, k: i64) -> Result<Arc<Vec<f32>>> {
        if let Some(p) = self.pages.lock().iter().find(|p| p.0 == k) {
            return Ok(p.1.clone());
        }
        // Not under the lock, so that threads working on different pages do not wait for each other.
        let mut x = vec![0f32; (VoiceFx::BEFORE + Self::PAGE + Self::JOIN + VoiceFx::AFTER) * 2];
        self.track
            .read(k * Self::PAGE as i64 - VoiceFx::BEFORE as i64, &mut x)?;
        let mut out = vec![0f32; (Self::PAGE + Self::JOIN) * 2];
        if x.iter().any(|v| *v != 0.0) {
            self.fx.run(&x, &mut out);
        }
        let out = Arc::new(out);
        let mut pages = self.pages.lock();
        if pages.len() >= Self::KEEP {
            pages.pop_front();
        }
        pages.push_back((k, out.clone()));
        Ok(out)
    }
    fn read(&self, at: i64, out: &mut [f32]) -> Result<()> {
        if self.fx.is_noop() {
            return self.track.read(at, out);
        }
        let mut at = at;
        let mut out = out;
        while !out.is_empty() {
            let k = at.div_euclid(Self::PAGE as i64);
            let i = at.rem_euclid(Self::PAGE as i64) as usize;
            let n = (Self::PAGE - i).min(out.len() / 2);
            let (a, b) = out.split_at_mut(n * 2);
            a.copy_from_slice(&self.page(k)?[i * 2..(i + n) * 2]);
            if i < Self::JOIN {
                let prev = self.page(k - 1)?;
                let tail = &prev[(Self::PAGE + i) * 2..];
                for (j, (o, p)) in a.chunks_exact_mut(2).zip(tail.chunks_exact(2)).enumerate() {
                    let g = (i + j) as f32 / Self::JOIN as f32;
                    o[0] = o[0] * g + p[0] * (1.0 - g);
                    o[1] = o[1] * g + p[1] * (1.0 - g);
                }
            }
            (at, out) = (at + n as i64, b);
        }
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------------ plan

enum Part {
    Plain(Arc<Track>),
    Voice(Arc<Voice>),
}
/// Everything that is heard of one take, in take time.
struct TakeSound {
    parts: Vec<(Part, i64, f32)>,
}
impl TakeSound {
    fn read(&self, at: i64, out: &mut [f32]) -> Result<()> {
        out.fill(0.0);
        let mut buf = vec![0f32; out.len()];
        for (part, offset, gain) in &self.parts {
            match part {
                Part::Plain(t) => t.read(at - offset, &mut buf)?,
                Part::Voice(v) => v.read(at - offset, &mut buf)?,
            }
            out.iter_mut().zip(&buf).for_each(|(o, v)| *o += v * gain);
        }
        Ok(())
    }
}
struct Seg {
    from: i64,
    to: i64,
    src: i64,
    /// Where the source ends, to know whether the next segment simply goes on.
    src_end: Us,
    src_start: Us,
    speed: f64,
    gain: f32,
    /// `None`: a card, a muted stretch or a take whose files are missing.
    sound: Option<Arc<TakeSound>>,
    take: Option<String>,
}
struct Bed {
    track: Arc<Track>,
    from: i64,
    to: i64,
    offset: i64,
    gain: f32,
    /// Length of one turn when looped, and of the fade that hides the seam.
    turn: Option<(i64, i64)>,
    fade_in: i64,
    fade_out: i64,
    duck: f32,
}
struct Plan {
    frames: i64,
    segs: Vec<Seg>,
    beds: Vec<Bed>,
    /// Timeline frames where someone speaks, merged.
    speech: Vec<(i64, i64)>,
    /// (frame, gain, button down)
    clicks: Vec<(i64, f32, bool)>,
    keep_pitch: bool,
    target: Option<f32>,
    print: u64,
}

/// Result of [`Mixer::prepare`]. Valid for as long as [`Mixer::fingerprint`] stays the same, so it can be stored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Loudness {
    /// Gain applied before the limiter.
    pub gain: f32,
    /// Integrated loudness before it (LUFS); `None` when the project is silent.
    pub lufs: Option<f32>,
}
impl Default for Loudness {
    fn default() -> Self {
        Self {
            gain: 1.0,
            lufs: None,
        }
    }
}

/// Half of the cross-fade at a cut.
const HALF_FADE: i64 = 192;
const CHUNK: usize = 4800;
/// Music goes down this long before the first word and comes back this long after the last.
const DUCK_LEAD: i64 = 14_400;
const DUCK_TAIL: i64 = 33_600;
/// Pauses shorter than this keep the music down: pumping up and down draws more attention than the music.
const DUCK_HOLD: Us = 1200 * MS;

pub struct Mixer {
    plan: Arc<Plan>,
    warnings: Vec<String>,
    loudness: Loudness,
    limiter: Limiter,
    stretches: VecDeque<(usize, Stretch)>,
    dry: VecDeque<(i64, Arc<Vec<f32>>)>,
    done: VecDeque<(i64, Arc<Vec<f32>>)>,
}

impl Mixer {
    /// Opens what the project uses. The first time it may take a while (music to decode, the noise of the room to
    /// learn), so call it from a worker thread; afterwards the pool makes it instantaneous. A missing file does
    /// not fail: it becomes silence and a warning, and the video can still be finished.
    pub fn new(
        pool: &AudioPool,
        project: &Project,
        map: &TimelineMap,
        resolve: &dyn Fn(&str) -> PathBuf,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let mut warnings = vec![];
        let mut print = String::new();
        let mut open = |path: &str| -> Result<Option<Arc<Track>>> {
            let full = if path.starts_with("builtin:") {
                PathBuf::from(path)
            } else {
                resolve(path)
            };
            match pool.track(&full, cancel) {
                Ok(t) => Ok(Some(t)),
                Err(MediaError::Cancelled) => Err(MediaError::Cancelled),
                Err(e) => {
                    let w = format!("{path}: {e}");
                    tracing::warn!(path, error = %e, "sound left out of the mix");
                    if !warnings.contains(&w) {
                        warnings.push(w);
                    }
                    Ok(None)
                }
            }
        };
        let a = &project.audio;
        let mut sounds: HashMap<&str, (Option<Arc<TakeSound>>, Vec<TimeRange>)> = HashMap::new();
        for take in &project.takes {
            if map.segments.iter().any(|s| s.take.as_deref() == Some(&take.id)) {
                let s = take_sound(take, project, &mut open, cancel)?;
                sounds.insert(&take.id, s);
            }
        }
        let audible = |speed: f64| speed <= a.mute_above_speed || (speed - 1.0).abs() < 1e-9;
        let mut segs = vec![];
        for s in &map.segments {
            let gain = project.clips.get(s.clip).map_or(1.0, |c| level(c.volume));
            let sound = s
                .take
                .as_deref()
                .and_then(|t| sounds.get(t)?.0.clone())
                .filter(|_| audible(s.speed) && gain > 0.0);
            segs.push(Seg {
                from: us_to_frames(s.out.start),
                to: us_to_frames(s.out.end),
                src: us_to_frames(s.src.start),
                src_start: s.src.start,
                src_end: s.src.end,
                speed: s.speed,
                gain,
                sound,
                take: s.take.clone(),
            });
        }
        let frames = us_to_frames(map.duration);

        let mut speech = vec![];
        for s in map.segments.iter().filter(|s| audible(s.speed)) {
            let ranges = s.take.as_deref().and_then(|t| sounds.get(t)).map(|s| &s.1);
            for r in ranges.into_iter().flatten().filter_map(|r| r.intersect(&s.src)) {
                speech.push(TimeRange::new(s.to_timeline(r.start), s.to_timeline(r.end)));
            }
        }
        let speech = merge_ranges(speech, DUCK_HOLD)
            .into_iter()
            .map(|r| (us_to_frames(r.start), us_to_frames(r.end)))
            .collect();

        let mut beds = vec![];
        for m in &project.music {
            let ranges = map.resolve(&m.span);
            if ranges.is_empty() || level(m.volume) == 0.0 {
                continue;
            }
            let Some(track) = open(&m.path)? else { continue };
            let len = track.frames as i64;
            if len == 0 {
                continue;
            }
            // Generated beds already close on themselves.
            let seam = if m.path.starts_with("builtin:") {
                0
            } else {
                2400.min(len / 4)
            };
            let turn = m.looped.then_some((len - seam, seam));
            let offset = us_to_frames(m.offset.max(0));
            for r in ranges {
                let (from, mut to) = (us_to_frames(r.start), us_to_frames(r.end));
                let offset = if m.looped { offset % len } else { offset };
                if !m.looped {
                    // The fade-out belongs to the end of the music, not to the silence after it.
                    to = to.min(from + len - offset);
                }
                if to <= from {
                    continue;
                }
                let (mut i, mut o) = (us_to_frames(m.fade_in.max(0)), us_to_frames(m.fade_out.max(0)));
                if i + o > to - from {
                    let k = (to - from) as f64 / (i + o) as f64;
                    (i, o) = ((i as f64 * k) as i64, (o as f64 * k) as i64);
                }
                beds.push(Bed {
                    track: track.clone(),
                    from,
                    to,
                    offset,
                    gain: level(m.volume),
                    turn,
                    fade_in: i,
                    fade_out: o,
                    duck: if m.duck_db.is_finite() {
                        m.duck_db.clamp(0.0, 60.0)
                    } else {
                        0.0
                    },
                });
            }
        }

        let mut clicks = vec![];
        let volume = level(project.cursor.click_sound).min(1.0);
        if volume > 0.0 {
            for take in &project.takes {
                let Some(t) = &take.telemetry else { continue };
                let t: Telemetry = match std::fs::read(resolve(t))
                    .map_err(MediaError::from)
                    .and_then(|b| serde_json::from_slice(&b).map_err(|e| MediaError::Backend(e.to_string())))
                {
                    Ok(t) => t,
                    Err(e) => {
                        tracing::warn!(error = %e, "telemetry unreadable, no click sounds");
                        continue;
                    }
                };
                for s in map
                    .segments
                    .iter()
                    .filter(|s| s.take.as_deref() == Some(&take.id))
                {
                    if !audible(s.speed) {
                        continue;
                    }
                    for c in &t.clicks {
                        for (at, down) in [(c.t, true), (c.up.max(c.t + 60 * MS), false)] {
                            if s.src.contains(at) {
                                let gain = volume * if down { 1.0 } else { 0.45 };
                                clicks.push((us_to_frames(s.to_timeline(at)), gain, down));
                            }
                        }
                    }
                }
            }
            clicks.sort_by_key(|c| c.0);
        }

        // Whatever changes the sound must change this text.
        use std::fmt::Write;
        for t in &project.takes {
            for m in [
                Some(&t.screen),
                t.camera.as_ref(),
                t.mic.as_ref(),
                t.system.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                let size = std::fs::metadata(resolve(&m.path)).map(|m| m.len()).unwrap_or(0);
                let _ = write!(print, "{} {m:?} {size};", t.id);
            }
        }
        for s in &segs {
            let _ = write!(
                print,
                "{} {} {} {} {} {:?};",
                s.from,
                s.to,
                s.src,
                s.speed,
                s.gain,
                s.take.as_ref().filter(|_| s.sound.is_some())
            );
        }
        let _ = write!(print, "{a:?} {:?} {clicks:?} {speech:?} {frames}", project.music);
        Ok(Self {
            plan: Arc::new(Plan {
                frames,
                segs,
                beds,
                speech,
                clicks,
                keep_pitch: a.preserve_pitch,
                target: a.loudness.filter(|t| t.is_finite()).map(|t| t.clamp(-40.0, -5.0)),
                print: fnv(print.as_bytes()),
            }),
            warnings,
            loudness: Loudness::default(),
            limiter: Limiter::new(-1.0),
            stretches: VecDeque::new(),
            dry: VecDeque::new(),
            done: VecDeque::new(),
        })
    }
    /// Files that could not be used, ready to show.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
    /// Length of the timeline in stereo frames at 48 kHz.
    pub fn frames(&self) -> u64 {
        self.plan.frames.max(0) as u64
    }
    /// Identifies everything that affects the sound, across runs: the key to keep a [`Loudness`] under.
    pub fn fingerprint(&self) -> u64 {
        self.plan.print
    }
    pub fn loudness(&self) -> Loudness {
        self.loudness
    }
    /// Uses a value measured before. Until this or `prepare` is called the mix plays without normalisation.
    pub fn set_loudness(&mut self, l: Loudness) {
        if l != self.loudness && l.gain.is_finite() {
            self.loudness = l;
            self.done.clear();
        }
    }
    /// Listens to the whole project and sets the gain that brings it to the wanted loudness. Uses several
    /// threads; `progress` goes from 0 to 1.
    pub fn prepare(&mut self, progress: &mut dyn FnMut(f32), cancel: &AtomicBool) -> Result<Loudness> {
        check(cancel)?;
        let Some(target) = self.plan.target else {
            self.set_loudness(Loudness::default());
            progress(1.0);
            return Ok(self.loudness);
        };
        // Fixed pieces, so that the result does not depend on how many cores there are.
        const PIECE: i64 = 300;
        let chunks = (self.plan.frames + CHUNK as i64 - 1) / CHUNK as i64;
        let pieces = ((chunks + PIECE - 1) / PIECE).max(0) as usize;
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .saturating_sub(1)
            .clamp(1, 6)
            .min(pieces.max(1));
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let (tx, rx) = crossbeam_channel::unbounded::<Result<(usize, Meter)>>();
        let mut meters: Vec<(usize, Meter)> = vec![];
        let mut failed = None;
        std::thread::scope(|scope| {
            for _ in 0..threads {
                let tx = tx.clone();
                let (next, stop) = (&next, &stop);
                let mut m = self.twin();
                scope.spawn(move || loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= pieces || stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let r = m.measure(i as i64 * PIECE, PIECE.min(chunks - i as i64 * PIECE), &|| {
                        stop.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed)
                    });
                    if tx.send(r.map(|m| (i, m))).is_err() {
                        break;
                    }
                });
            }
            drop(tx);
            for r in rx {
                match r {
                    Ok(m) => {
                        meters.push(m);
                        progress(meters.len() as f32 / pieces as f32);
                    }
                    Err(e) => {
                        // The first reason counts; the others are threads being told to stop.
                        failed.get_or_insert(e);
                        stop.store(true, Ordering::Relaxed);
                    }
                }
            }
        });
        if let Some(e) = failed {
            return Err(e);
        }
        meters.sort_by_key(|m| m.0);
        let meters: Vec<Meter> = meters.into_iter().map(|m| m.1).collect();
        let lufs = Meter::joint(&meters);
        // Beyond this the noise of the room comes up more than the voice.
        let gain = lufs.map_or(1.0, |l| dsp::db_to_gain((target - l).clamp(-40.0, 20.0)));
        self.set_loudness(Loudness { gain, lufs });
        progress(1.0);
        Ok(self.loudness)
    }
    fn measure(&mut self, first: i64, count: i64, stop: &dyn Fn() -> bool) -> Result<Meter> {
        let mut m = Meter::new()?;
        for k in first..first + count {
            if stop() {
                return Err(MediaError::Cancelled);
            }
            let c = self.dry_chunk(k)?;
            let n = (self.plan.frames - k * CHUNK as i64).clamp(0, CHUNK as i64) as usize;
            m.push(&c[..n * 2])?;
        }
        Ok(m)
    }
    /// Another mixer of the same project for another thread, sharing the files.
    pub fn twin(&self) -> Mixer {
        Mixer {
            plan: self.plan.clone(),
            warnings: self.warnings.clone(),
            loudness: self.loudness,
            limiter: Limiter::new(-1.0),
            stretches: VecDeque::new(),
            dry: VecDeque::new(),
            done: VecDeque::new(),
        }
    }
    /// The finished stereo mix from timeline frame `at`. Silence outside the timeline. Most calls only copy; about
    /// one in fifty computes a second of voice, so keep some 200 ms ready ahead of a sound card.
    pub fn render(&mut self, at: i64, out: &mut [f32]) -> Result<()> {
        let n = CHUNK as i64;
        let mut at = at;
        let mut out = &mut out[..];
        while out.len() >= 2 {
            let (k, i) = (at.div_euclid(n), at.rem_euclid(n) as usize);
            let len = (CHUNK - i).min(out.len() / 2);
            let (a, b) = out.split_at_mut(len * 2);
            if at + len as i64 <= 0 || at >= self.plan.frames {
                a.fill(0.0);
            } else {
                a.copy_from_slice(&self.chunk(k)?[i * 2..(i + len) * 2]);
            }
            (at, out) = (at + len as i64, b);
        }
        Ok(())
    }
    fn chunk(&mut self, k: i64) -> Result<Arc<Vec<f32>>> {
        if let Some(c) = self.done.iter().find(|c| c.0 == k) {
            return Ok(c.1.clone());
        }
        const M: usize = Limiter::MARGIN;
        let mut x = Vec::with_capacity((CHUNK + 2 * M) * 2);
        x.extend_from_slice(&self.dry_chunk(k - 1)?[(CHUNK - M) * 2..]);
        x.extend_from_slice(&self.dry_chunk(k)?);
        x.extend_from_slice(&self.dry_chunk(k + 1)?[..M * 2]);
        let mut o = vec![0f32; CHUNK * 2];
        self.limiter.run(&x, self.loudness.gain, &mut o);
        let o = Arc::new(o);
        if self.done.len() >= 4 {
            self.done.pop_front();
        }
        self.done.push_back((k, o.clone()));
        Ok(o)
    }
    /// The mix before gain and limiter.
    fn dry_chunk(&mut self, k: i64) -> Result<Arc<Vec<f32>>> {
        if let Some(c) = self.dry.iter().find(|c| c.0 == k) {
            return Ok(c.1.clone());
        }
        let plan = self.plan.clone();
        let at = k * CHUNK as i64;
        let mut o = vec![0f32; CHUNK * 2];
        if at + (CHUNK as i64) > 0 && at < plan.frames {
            self.clips(&plan, at, &mut o)?;
            for b in &plan.beds {
                b.add(&plan.speech, at, &mut o)?;
            }
            clicks(&plan, at, &mut o);
            for (i, f) in o.chunks_exact_mut(2).enumerate() {
                let t = at + i as i64;
                // Starts and ends without a click, and is exactly as long as the picture.
                let g = edge(t, 240).min(edge(plan.frames - 1 - t, 480));
                f[0] *= g;
                f[1] *= g;
            }
        }
        let o = Arc::new(o);
        if self.dry.len() >= 6 {
            self.dry.pop_front();
        }
        self.dry.push_back((k, o.clone()));
        Ok(o)
    }
    fn clips(&mut self, plan: &Plan, at: i64, out: &mut [f32]) -> Result<()> {
        let end = at + out.len() as i64 / 2;
        let first = plan.segs.partition_point(|s| s.to + HALF_FADE <= at);
        for (i, s) in plan.segs.iter().enumerate().skip(first) {
            if s.from - HALF_FADE >= end {
                break;
            }
            let Some(sound) = &s.sound else { continue };
            // Never wider than the pieces it joins.
            let half = |a: &Seg, b: &Seg| HALF_FADE.min((a.to - a.from) / 2).min((b.to - b.from) / 2);
            let before = i.checked_sub(1).and_then(|j| plan.segs.get(j));
            let after = plan.segs.get(i + 1);
            let h0 = before.map_or(0, |b| half(b, s));
            let h1 = after.map_or(0, |a| half(s, a));
            let (a, b) = ((s.from - h0).max(at), (s.to + h1).min(end));
            if b <= a {
                continue;
            }
            let mut buf = vec![0f32; (b - a) as usize * 2];
            let mut src = |t: i64, o: &mut [f32]| sound.read(t, o);
            if (s.speed - 1.0).abs() < 1e-9 {
                src(s.src + a - s.from, &mut buf)?;
            } else if plan.keep_pitch {
                if !self.stretches.iter().any(|x| x.0 == i) {
                    if self.stretches.len() >= 3 {
                        self.stretches.pop_front();
                    }
                    self.stretches.push_back((i, Stretch::new(s.src, s.speed)));
                }
                if let Some((_, x)) = self.stretches.iter_mut().find(|x| x.0 == i) {
                    x.read(&mut src, a - s.from, &mut buf)?;
                }
            } else {
                varispeed(&mut src, s.src, s.speed, a - s.from, &mut buf)?;
            }
            let joined = |a: Option<&Seg>, b: Option<&Seg>| matches!((a, b), (Some(a), Some(b)) if a.take == b.take && a.src_end == b.src_start);
            let (whole0, whole1) = (joined(before, Some(s)), joined(Some(s), after));
            let o = &mut out[(a - at) as usize * 2..];
            for (j, (o, x)) in o.chunks_exact_mut(2).zip(buf.chunks_exact(2)).enumerate() {
                let t = a + j as i64;
                let mut g = s.gain;
                if t < s.from + h0 {
                    g *= fade((t - s.from + h0) as f32 + 0.5, h0, whole0);
                }
                if t >= s.to - h1 {
                    g *= fade((s.to + h1 - t) as f32 - 0.5, h1, whole1);
                }
                o[0] += x[0] * g;
                o[1] += x[1] * g;
            }
        }
        Ok(())
    }
}

/// Position `x` in a fade of `2 * half` frames. Sounds that have nothing in common add up in power; the same
/// sound going on (a clip that was only split) adds up in amplitude.
fn fade(x: f32, half: i64, same: bool) -> f32 {
    let k = (x / (2 * half).max(1) as f32).clamp(0.0, 1.0);
    if same {
        k
    } else {
        (k * FRAC_PI_2).sin()
    }
}
fn edge(distance: i64, len: i64) -> f32 {
    ((distance + 1) as f32 / len as f32).clamp(0.0, 1.0)
}
/// A volume from the document, which may hold anything.
fn level(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 8.0)
    } else {
        0.0
    }
}
/// How far down the music is at `t`, 0..1.
fn duck_at(speech: &[(i64, i64)], t: i64) -> f32 {
    let i = speech.partition_point(|s| s.1 + DUCK_TAIL <= t);
    speech[i..]
        .iter()
        .take_while(|s| s.0 - DUCK_LEAD < t)
        .map(|s| {
            let k = if t < s.0 {
                (t - s.0 + DUCK_LEAD) as f32 / DUCK_LEAD as f32
            } else if t < s.1 {
                1.0
            } else {
                1.0 - (t - s.1) as f32 / DUCK_TAIL as f32
            };
            k * k * (3.0 - 2.0 * k)
        })
        .fold(0.0, f32::max)
}

impl Bed {
    fn add(&self, speech: &[(i64, i64)], at: i64, out: &mut [f32]) -> Result<()> {
        let (a, b) = (self.from.max(at), self.to.min(at + out.len() as i64 / 2));
        if b <= a {
            return Ok(());
        }
        let mut buf = vec![0f32; (b - a) as usize * 2];
        self.read(self.offset + a - self.from, &mut buf)?;
        // The duck moves slowly: a value every millisecond, on a grid that does not depend on the block.
        const STEP: i64 = 48;
        let mut grid = i64::MIN;
        let (mut g0, mut g1) = (1f32, 1f32);
        let duck = |t: i64| dsp::db_to_gain(-self.duck * duck_at(speech, t));
        for (i, (o, x)) in out[(a - at) as usize * 2..]
            .chunks_exact_mut(2)
            .zip(buf.chunks_exact(2))
            .enumerate()
        {
            let t = a + i as i64;
            let cell = t.div_euclid(STEP);
            if cell != grid {
                grid = cell;
                (g0, g1) = (duck(cell * STEP), duck((cell + 1) * STEP));
            }
            let mut g = self.gain * (g0 + (g1 - g0) * t.rem_euclid(STEP) as f32 / STEP as f32);
            if self.fade_in > 0 {
                g *= (edge(t - self.from, self.fade_in) * FRAC_PI_2).sin();
            }
            if self.fade_out > 0 {
                g *= (edge(self.to - 1 - t, self.fade_out) * FRAC_PI_2).sin();
            }
            // Even with no fade asked for, never a dry cut.
            g *= edge(t - self.from, 240).min(edge(self.to - 1 - t, 240));
            o[0] += x[0] * g;
            o[1] += x[1] * g;
        }
        Ok(())
    }
    fn read(&self, at: i64, out: &mut [f32]) -> Result<()> {
        let Some((turn, seam)) = self.turn.filter(|t| t.0 > 0) else {
            return self.track.read(at, out);
        };
        let (mut p, mut out) = (at, out);
        while !out.is_empty() {
            let u = p.rem_euclid(turn);
            let n = (turn - u).min(out.len() as i64 / 2);
            let (a, b) = out.split_at_mut(n as usize * 2);
            self.track.read(u, a)?;
            // From the second turn on, the end of the previous one fades under the start.
            if p >= turn && u < seam {
                let m = (seam - u).min(n);
                let mut tail = vec![0f32; m as usize * 2];
                self.track.read(turn + u, &mut tail)?;
                for (i, (o, t)) in a.chunks_exact_mut(2).zip(tail.chunks_exact(2)).enumerate() {
                    let k = ((u + i as i64) as f32 + 0.5) / seam as f32 * FRAC_PI_2;
                    let (s, c) = k.sin_cos();
                    o[0] = o[0] * s + t[0] * c;
                    o[1] = o[1] * s + t[1] * c;
                }
            }
            (p, out) = (p + n, b);
        }
        Ok(())
    }
}

fn clicks(plan: &Plan, at: i64, out: &mut [f32]) {
    if plan.clicks.is_empty() {
        return;
    }
    let sounds = [synth::click_sound(true), synth::click_sound(false)];
    let longest = sounds.iter().map(|s| s.len()).max().unwrap_or(0) as i64;
    let end = at + out.len() as i64 / 2;
    let first = plan.clicks.partition_point(|c| c.0 + longest <= at);
    for (t, gain, down) in plan.clicks[first..].iter().take_while(|c| c.0 < end) {
        let s = &sounds[if *down { 0 } else { 1 }];
        for (i, v) in s.iter().enumerate() {
            let p = t + i as i64 - at;
            if (0..end - at).contains(&p) {
                out[p as usize * 2] += v * gain;
                out[p as usize * 2 + 1] += v * gain;
            }
        }
    }
}

type Open<'a> = dyn FnMut(&str) -> Result<Option<Arc<Track>>> + 'a;
/// The sound of a take and where someone speaks in it.
fn take_sound(
    take: &Take,
    project: &Project,
    open: &mut Open,
    cancel: &AtomicBool,
) -> Result<(Option<Arc<TakeSound>>, Vec<TimeRange>)> {
    let a = &project.audio;
    let (mic_gain, system_gain) = (level(a.mic_volume), level(a.system_volume));
    let mut parts = vec![];
    let mut voice: Option<(Arc<Track>, i64)> = None;
    if let Some(m) = take.mic.as_ref().filter(|_| mic_gain > 0.0) {
        if let Some(t) = open(&m.path)? {
            let offset = us_to_frames(m.offset);
            let part = if a.denoise || a.enhance_voice {
                Part::Voice(t.voice(a.denoise, a.enhance_voice, cancel)?)
            } else {
                Part::Plain(t.clone())
            };
            voice = Some((t, offset));
            parts.push((part, offset, mic_gain));
        }
    }
    if let Some(m) = take.system.as_ref().filter(|_| system_gain > 0.0) {
        if let Some(t) = open(&m.path)? {
            parts.push((Part::Plain(t), us_to_frames(m.offset), system_gain));
        }
    }
    let films: [Option<&MediaRef>; 2] = [Some(&take.screen), take.camera.as_ref()];
    for m in films.into_iter().flatten().filter(|m| m.has_audio) {
        // The sound of an imported video is its voice, unless there is a microphone for that.
        let gain = if take.mic.is_none() { mic_gain } else { system_gain };
        if gain > 0.0 {
            if let Some(t) = open(&m.path)? {
                let offset = us_to_frames(m.offset);
                if take.mic.is_none() {
                    voice.get_or_insert((t.clone(), offset));
                }
                parts.push((Part::Plain(t), offset, gain));
            }
        }
    }
    // Finding the speech costs a pass over the file; only music asks for it.
    let ducks = project.music.iter().any(|m| m.duck_db > 0.0 && m.volume > 0.0);
    let speech = match (&voice, &take.transcript) {
        _ if !ducks => vec![],
        (Some(_), Some(t)) if !t.words.is_empty() => {
            t.words.iter().map(|w| TimeRange::new(w.start, w.end)).collect()
        }
        (Some((t, offset)), _) => speech_ranges(&*t.levels(cancel)?, audio::frames_to_us(*offset)),
        _ => vec![],
    };
    let sound = (!parts.is_empty()).then(|| Arc::new(TakeSound { parts }));
    Ok((sound, merge_ranges(speech, 0)))
}
/// Speech by level alone. Relative to the room: an absolute threshold fails with every other microphone.
fn speech_ranges(l: &Levels, offset: Us) -> Vec<TimeRange> {
    let hop = l.track.hop;
    let n = l.track.db.len() as Us;
    if l.speech - l.noise < 12.0 {
        // No difference between sound and pauses: either all of it is speech, or none.
        return if l.speech > -40.0 {
            vec![TimeRange::new(offset, offset + n * hop)]
        } else {
            vec![]
        };
    }
    let open = l.noise + (0.35 * (l.speech - l.noise)).max(4.0);
    let mut out = vec![];
    let mut from = None;
    for (i, d) in l.track.db.iter().chain([&f32::MIN]).enumerate() {
        let t = offset + i as Us * hop;
        match (*d > open, from) {
            (true, None) => from = Some(t),
            (false, Some(f)) => {
                out.push(TimeRange::new(f, t));
                from = None;
            }
            _ => {}
        }
    }
    let mut out = merge_ranges(out, 200 * MS);
    // A knock on the desk is not a sentence.
    out.retain(|r| r.len() >= 120 * MS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav::WavWriter;
    use std::f32::consts::TAU;
    use takeo_core::model::{Card, Clip, Cut, CutReason, MusicTrack, Origin, Span, SpeedSpan};
    use takeo_core::telemetry::{Button, Click};
    use takeo_core::time::SEC;

    static GO: AtomicBool = AtomicBool::new(false);
    struct Lab {
        dir: tempfile::TempDir,
        p: Project,
    }
    impl Lab {
        /// A take of `secs` with a microphone, and nothing done to the sound.
        fn new(secs: i64, mic: impl Fn(f32) -> f32) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let mut take = Take {
                id: "a".into(),
                duration: secs * SEC,
                ..Default::default()
            };
            take.mic = Some(MediaRef::new("mic.wav"));
            let mut p = Project::from_take("t", take);
            p.audio.denoise = false;
            p.audio.enhance_voice = false;
            p.audio.loudness = None;
            let l = Self { dir, p };
            l.file("mic.wav", secs as f32, mic);
            l
        }
        fn file(&self, name: &str, secs: f32, f: impl Fn(f32) -> f32) {
            let mut w = WavWriter::create(&self.dir.path().join(name), None).unwrap();
            let x: Vec<f32> = (0..(secs * RATE as f32) as usize)
                .flat_map(|i| [f(i as f32 / RATE as f32); 2])
                .collect();
            w.write(&x).unwrap();
            w.finish().unwrap();
        }
        fn mixer(&self) -> Mixer {
            let map = TimelineMap::new(&self.p);
            let root = self.dir.path().to_path_buf();
            Mixer::new(&AudioPool::default(), &self.p, &map, &|s| root.join(s), &GO).unwrap()
        }
        fn mix(&self) -> Vec<f32> {
            let mut m = self.mixer();
            let mut o = vec![0.0; m.frames() as usize * 2];
            m.render(0, &mut o).unwrap();
            o
        }
    }
    fn tone(hz: f32, amp: f32) -> impl Fn(f32) -> f32 {
        move |t| (t * hz * TAU).sin() * amp
    }
    /// Bursts that a voice detector by level takes for sentences: spoken from 0 to 2 s of every 6.
    fn talk(t: f32) -> f32 {
        let on = t % 6.0 < 2.0;
        (t * 180.0 * TAU).sin()
            * if on {
                0.3 * (0.6 + 0.4 * (t * 20.0).sin())
            } else {
                0.0005
            }
    }
    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }
    /// Seconds of a stereo mix.
    fn part(x: &[f32], a: f32, b: f32) -> &[f32] {
        &x[(a * 48_000.0) as usize * 2..(b * 48_000.0) as usize * 2]
    }
    /// Largest step between neighbouring samples: what a click looks like.
    fn jump(x: &[f32]) -> f32 {
        x.chunks(2)
            .zip(x.chunks(2).skip(1))
            .fold(0f32, |m, (a, b)| m.max((a[0] - b[0]).abs()))
    }

    #[test]
    fn an_untouched_take_comes_out_as_it_went_in() {
        let l = Lab::new(3, tone(300.0, 0.4));
        let o = l.mix();
        assert_eq!(o.len(), 3 * 96_000);
        for (i, f) in o.chunks(2).enumerate().skip(1000).take(140_000) {
            let w = tone(300.0, 0.4)(i as f32 / RATE as f32);
            assert!((f[0] - w).abs() < 2e-3, "{i}");
        }
    }
    #[test]
    fn offsets_and_volumes() {
        let mut l = Lab::new(4, tone(300.0, 0.2));
        l.file("sys.wav", 4.0, tone(300.0, 0.2));
        let t = &mut l.p.takes[0];
        t.mic.as_mut().unwrap().offset = SEC;
        t.system = Some(MediaRef {
            path: "sys.wav".into(),
            offset: 2 * SEC,
            has_audio: false,
        });
        l.p.audio.mic_volume = 0.5;
        l.p.audio.system_volume = 2.0;
        l.p.clips[0].volume = 0.5;
        let o = l.mix();
        let k = 0.2 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(rms(part(&o, 0.1, 0.99)) < 1e-6);
        assert!((rms(part(&o, 1.1, 1.9)) - k * 0.25).abs() < 1e-3);
        assert!((rms(part(&o, 2.1, 3.9)) - k * 1.25).abs() < 1e-3);
    }
    #[test]
    fn cuts_do_not_click_and_do_not_leave_holes() {
        let mut l = Lab::new(10, tone(310.0, 0.5));
        // Cut where the wave jumps the most: from a crest to a trough.
        l.p.clips[0].cuts = vec![Cut::new(2_000_806, 4_002_419, CutReason::Silence)];
        let o = l.mix();
        let plain = jump(part(&o, 0.5, 1.5));
        let at = 2.0008;
        assert!(jump(part(&o, at - 0.05, at + 0.05)) < plain * 1.6);
        assert!(rms(part(&o, at - 0.004, at + 0.004)) > 0.15);
        // Splitting a clip without removing anything changes nothing at all.
        let mut s = Lab::new(4, tone(310.0, 0.5));
        let whole = s.mix();
        s.p.clips = vec![Clip::take("a", 0, 1_234_567), Clip::take("a", 1_234_567, 4 * SEC)];
        for (a, b) in whole.iter().zip(&s.mix()) {
            assert!((a - b).abs() < 0.03, "{a} {b}");
        }
    }
    #[test]
    fn speed_keeps_the_pitch_or_mutes() {
        let mut l = Lab::new(12, tone(220.0, 0.3));
        let fast = |speed| {
            vec![SpeedSpan {
                range: TimeRange::new(2 * SEC, 10 * SEC),
                speed,
                origin: Origin::Manual,
            }]
        };
        let hz = |x: &[f32]| {
            x.chunks(2)
                .zip(x.chunks(2).skip(1))
                .filter(|(a, b)| a[0] < 0.0 && b[0] >= 0.0)
                .count() as f32
                * 96_000.0
                / x.len() as f32
        };
        l.p.clips[0].speeds = fast(2.0);
        let o = l.mix();
        assert_eq!(o.len(), 8 * 96_000);
        assert!((hz(part(&o, 2.5, 5.5)) - 220.0).abs() < 2.0);
        l.p.audio.preserve_pitch = false;
        let o = l.mix();
        assert!((hz(part(&o, 2.5, 5.5)) - 440.0).abs() < 2.0);
        l.p.clips[0].speeds = fast(4.0);
        let o = l.mix();
        assert_eq!(rms(part(&o, 2.1, 3.9)), 0.0);
        assert!(rms(part(&o, 4.1, 5.9)) > 0.2);
    }
    #[test]
    fn music_loops_fades_and_goes_down_under_the_voice() {
        let mut l = Lab::new(12, talk);
        l.file("music.wav", 1.7, |t| (t * 2000.0 * TAU).sin() * 0.5);
        l.p.audio.mic_volume = 1e-6;
        l.p.music = vec![MusicTrack {
            path: "music.wav".into(),
            span: Span::timeline(0, i64::MAX),
            volume: 0.5,
            fade_in: SEC / 2,
            fade_out: 2 * SEC,
            offset: SEC,
            duck_db: 12.0,
            ..Default::default()
        }];
        let o = l.mix();
        assert_eq!(o.len(), 12 * 96_000);
        let full = 0.25 * std::f32::consts::FRAC_1_SQRT_2;
        let open = rms(part(&o, 3.5, 5.5));
        assert!((open - full).abs() < 0.02, "{open}");
        let ducked = rms(part(&o, 6.2, 7.8));
        assert!(
            (dsp::gain_to_db(ducked / open) + 12.0).abs() < 0.5,
            "{}",
            ducked / open
        );
        // Already down when the voice comes in, and without steps on the way.
        assert!(rms(part(&o, 5.98, 6.0)) < open * 0.35);
        // The turns of this loop happen to be in phase, so they add up to 3 dB more for an instant.
        assert!(jump(part(&o, 2.0, 6.0)) < 0.25 * 0.262 * 1.45);
        assert!(rms(part(&o, 11.9, 12.0)) < open * 0.12);
        // Not looped: it ends, faded, and stays silent.
        l.p.music[0].looped = false;
        l.p.music[0].fade_out = 0;
        let o = l.mix();
        assert!(rms(part(&o, 0.75, 3.0)) < 1e-6);
        assert!(rms(part(&o, 0.3, 0.65)) > 0.02);
    }
    #[test]
    fn a_transcript_says_where_the_voice_is() {
        let mut l = Lab::new(12, tone(180.0, 0.0));
        l.file("music.wav", 12.0, tone(2000.0, 0.5));
        l.p.takes[0].transcript = Some(takeo_core::model::Transcript {
            lang: "pt".into(),
            words: vec![takeo_core::model::Word::new("oi", 5 * SEC, 7 * SEC)],
        });
        l.p.music = vec![MusicTrack {
            path: "music.wav".into(),
            span: Span::timeline(0, 12 * SEC),
            ..Default::default()
        }];
        // The words move along with the cut before them.
        l.p.clips[0].cuts = vec![Cut::new(SEC, 4 * SEC, CutReason::Manual)];
        let o = l.mix();
        assert!(rms(part(&o, 2.2, 3.8)) < rms(part(&o, 5.0, 7.0)) * 0.3);
    }
    #[test]
    fn a_voice_that_began_late_lowers_the_music_only_where_it_speaks() {
        // It speaks in the first two seconds of every six of its own, and was turned on after four.
        let mut l = Lab::new(14, talk);
        l.file("music.wav", 14.0, tone(2000.0, 0.5));
        l.p.takes[0].mic.as_mut().unwrap().offset = 4 * SEC;
        l.p.audio.mic_volume = 1e-6;
        l.p.music = vec![MusicTrack {
            path: "music.wav".into(),
            span: Span::timeline(0, 14 * SEC),
            fade_in: 0,
            fade_out: 0,
            ..Default::default()
        }];
        let o = l.mix();
        let open = rms(part(&o, 0.5, 3.0));
        assert!(rms(part(&o, 4.2, 5.8)) < open * 0.5);
        assert!((rms(part(&o, 7.5, 9.0)) - open).abs() < open * 0.05);
        assert!(rms(part(&o, 10.2, 11.8)) < open * 0.5);
    }
    #[test]
    fn blocks_of_any_size_and_order_give_the_same_samples() {
        let mut l = Lab::new(14, talk);
        l.p.audio.denoise = true;
        l.p.audio.enhance_voice = true;
        l.p.audio.loudness = Some(-14.0);
        l.p.clips = vec![
            Clip::card(Card::default(), SEC),
            Clip {
                cuts: vec![Cut::new(3 * SEC, 4 * SEC, CutReason::Silence)],
                speeds: vec![SpeedSpan {
                    range: TimeRange::new(6 * SEC, 9 * SEC),
                    speed: 1.5,
                    origin: Origin::Auto,
                }],
                ..Clip::take("a", 0, 14 * SEC)
            },
        ];
        l.p.music = vec![MusicTrack {
            path: "builtin:focus".into(),
            span: Span::timeline(0, i64::MAX),
            ..Default::default()
        }];
        let mut m = l.mixer();
        assert!(m.warnings().is_empty());
        let l0 = m.prepare(&mut |_| {}, &GO).unwrap();
        assert!(l0.lufs.is_some());
        let mut whole = vec![0.0; m.frames() as usize * 2];
        m.render(0, &mut whole).unwrap();
        let mut again = l.mixer();
        assert_eq!(again.fingerprint(), m.fingerprint());
        again.set_loudness(l0);
        let mut x = 12345u64;
        for _ in 0..60 {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let at = (x >> 20) as usize % (m.frames() as usize - 9000);
            let n = 1 + (x >> 50) as usize % 8000;
            let mut o = vec![0.0; n * 2];
            again.render(at as i64, &mut o).unwrap();
            assert_eq!(o, whole[at * 2..(at + n) * 2], "at {at}");
        }
        let mut o = vec![1.0; 64];
        again.render(m.frames() as i64 + 5, &mut o).unwrap();
        again.render(-400, &mut o).unwrap();
        assert!(o.iter().all(|v| *v == 0.0));
    }
    #[test]
    fn the_result_has_the_loudness_asked_for_and_no_clipping() {
        let mut l = Lab::new(20, |t| talk(t) * 0.1);
        l.p.audio.enhance_voice = true;
        l.p.audio.loudness = Some(-14.0);
        let mut m = l.mixer();
        let mut seen = vec![];
        m.prepare(&mut |p| seen.push(p), &GO).unwrap();
        assert_eq!(seen.last(), Some(&1.0));
        let mut o = vec![0.0; m.frames() as usize * 2];
        m.render(0, &mut o).unwrap();
        let mut e = Meter::new().unwrap();
        e.push(&o).unwrap();
        assert!((e.lufs().unwrap() + 14.0).abs() < 1.0, "{:?}", e.lufs());
        assert!(e.true_peak() <= -0.9, "{}", e.true_peak());
        let stop = AtomicBool::new(true);
        assert!(matches!(
            m.prepare(&mut |_| {}, &stop),
            Err(MediaError::Cancelled)
        ));
    }
    #[test]
    fn clicks_are_heard_where_they_happened() {
        let mut l = Lab::new(6, |_| 0.0);
        let t = Telemetry {
            clicks: vec![Click {
                t: 4 * SEC,
                x: 0.5,
                y: 0.5,
                button: Button::Left,
                up: 4 * SEC + 90 * MS,
            }],
            ..Default::default()
        };
        std::fs::write(l.dir.path().join("t.json"), serde_json::to_vec(&t).unwrap()).unwrap();
        l.p.takes[0].telemetry = Some("t.json".into());
        l.p.clips[0].cuts = vec![Cut::new(SEC, 3 * SEC, CutReason::Manual)];
        assert_eq!(rms(&l.mix()), 0.0);
        l.p.cursor.click_sound = 1.0;
        let o = l.mix();
        assert_eq!(rms(part(&o, 0.0, 1.999)), 0.0);
        assert!(rms(part(&o, 2.0, 2.03)) > 0.01);
        assert!(rms(part(&o, 2.09, 2.11)) > 0.002);
        assert_eq!(rms(part(&o, 2.3, 4.0)), 0.0);
    }
    #[test]
    fn missing_files_and_absurd_numbers_do_not_stop_the_video() {
        let mut l = Lab::new(3, tone(300.0, 0.4));
        l.p.takes[0].system = Some(MediaRef::new("sumiu.wav"));
        l.p.music = vec![
            MusicTrack {
                path: "nada.mp3".into(),
                span: Span::timeline(0, SEC),
                ..Default::default()
            },
            MusicTrack {
                path: "builtin:inexistente".into(),
                span: Span::timeline(0, SEC),
                ..Default::default()
            },
            MusicTrack {
                path: "mic.wav".into(),
                span: Span::timeline(i64::MIN / 4, i64::MAX),
                volume: f32::NAN,
                duck_db: f32::NEG_INFINITY,
                ..Default::default()
            },
            MusicTrack {
                path: "mic.wav".into(),
                span: Span::timeline(SEC, i64::MAX),
                offset: 1 << 50,
                fade_in: 1 << 50,
                fade_out: 1 << 50,
                duck_db: f32::NAN,
                ..Default::default()
            },
        ];
        l.p.clips[0].volume = f32::INFINITY;
        l.p.audio.loudness = Some(f32::NAN);
        let m = l.mixer();
        assert_eq!(m.warnings().len(), 3, "{:?}", m.warnings());
        assert!(l.mix().iter().all(|v| v.is_finite()));
        let mut empty = Lab::new(1, |_| 0.0);
        empty.p.clips.clear();
        empty.p.audio.loudness = Some(-14.0);
        let mut m = empty.mixer();
        assert_eq!(m.frames(), 0);
        assert_eq!(m.prepare(&mut |_| {}, &GO).unwrap().lufs, None);
    }
}
