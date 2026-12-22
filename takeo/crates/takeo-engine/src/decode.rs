//! Video files decoded on their own threads, ahead of whoever draws.
//!
//! A [`Pool`] receives pictures to find in the order they are needed and hands each to a worker that is already
//! near it in the file. Several workers may read the same file: while one plays the end of a stretch, another is
//! already waiting at the beginning of the next, so a cut costs nothing.

use crate::ProjectDir;
use crossbeam_channel::{unbounded, Sender};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_core::scene::{SceneContext, VideoRef};
use takeo_core::time::{Us, MS, SEC};
use takeo_media::{open_video, DecodeOptions, MediaError, Nv12Frame, VideoDecoder};

/// A frame may appear this much before its time: containers round their timestamps, and showing the previous one
/// because of a microsecond would double it.
pub const EARLY: Us = MS;
/// Decoding on is cheaper than seeking up to here: a seek goes back to the keyframe before.
pub const READ_ON: Us = SEC;

/// A picture of a file and until when it stays on screen.
#[derive(Debug, Clone)]
pub struct Shot {
    pub frame: Arc<Nv12Frame>,
    /// Its time in the file, or the beginning of time for the first frame: a track that starts late shows it early.
    pub from: Us,
    pub until: Us,
}
impl Shot {
    pub fn covers(&self, t: Us) -> bool {
        self.from <= t + EARLY && t + EARLY < self.until
    }
}

/// One open file that answers "what is on screen at `t`?".
pub struct Reader {
    dec: Box<dyn VideoDecoder>,
    cur: Option<Shot>,
    next: Option<Arc<Nv12Frame>>,
    /// The next frame to come out is the first of the file.
    start: bool,
}
impl Reader {
    pub fn open(path: &std::path::Path, opts: DecodeOptions) -> Result<Self, MediaError> {
        Ok(Self::new(open_video(path, opts)?))
    }
    fn new(dec: Box<dyn VideoDecoder>) -> Self {
        Self {
            dec,
            cur: None,
            next: None,
            start: true,
        }
    }
    /// Before the first frame it is the first one, after the end the last. `None` only for a file without frames.
    pub fn at(&mut self, t: Us) -> Result<Option<Shot>, MediaError> {
        let t = t.max(0);
        let seek = match &self.cur {
            Some(c) if c.covers(t) => return Ok(Some(c.clone())),
            Some(c) => t + EARLY < c.from || t - c.until > READ_ON,
            None => t > READ_ON,
        };
        if seek {
            // A decoder that finds nothing at the very end of the file finds it a little before.
            let ends = self.dec.info().duration;
            for from in [t + EARLY, ends.min(t) - SEC / 2, ends.min(t) - 5 * SEC, 0] {
                self.dec.seek(from.max(0))?;
                self.cur = None;
                self.start = from <= 0;
                self.next = self.dec.next_frame()?;
                if self.next.is_some() || from <= 0 {
                    break;
                }
            }
        }
        loop {
            let f = match self.next.take() {
                Some(f) => Some(f),
                None => self.dec.next_frame()?,
            };
            match (f, &mut self.cur) {
                (None, Some(c)) => {
                    c.until = Us::MAX;
                    break;
                }
                (None, None) => return Ok(None),
                (Some(f), Some(c)) if f.pts > t + EARLY => {
                    c.until = f.pts;
                    self.next = Some(f);
                    break;
                }
                (Some(f), _) => {
                    let late = f.pts > t + EARLY;
                    let start = std::mem::take(&mut self.start);
                    self.cur = Some(Shot {
                        from: if start { 0 } else { f.pts },
                        // Exact once the next one is known.
                        until: f.pts + 1,
                        frame: f,
                    });
                    if late {
                        break;
                    }
                }
            }
        }
        Ok(self.cur.clone())
    }
}

pub type Answer = Result<Option<Shot>, String>;
/// Called on the worker's thread. Dropped without being called when the request is no longer wanted.
pub type Reply = Box<dyn FnOnce(Answer) + Send>;

struct Request {
    t: Us,
    generation: u64,
    reply: Option<Reply>,
}
struct Worker {
    path: String,
    tx: Sender<Request>,
    /// Where it will be once it has done everything it was asked.
    at: Us,
    used: u64,
    thread: Option<JoinHandle<()>>,
}

pub struct Pool {
    dir: ProjectDir,
    opts: DecodeOptions,
    workers: Vec<Worker>,
    /// Requests of an earlier generation are skipped.
    live: Arc<AtomicU64>,
    clock: u64,
}
/// The stretch being played, the frozen end of the one before during a transition, and the next one.
const PER_FILE: usize = 3;
/// Each worker holds a handful of frames and a hardware session, of which there are few.
const WORKERS: usize = 6;

impl Pool {
    pub fn new(dir: ProjectDir, opts: DecodeOptions) -> Self {
        Self {
            dir,
            opts,
            workers: vec![],
            live: Arc::default(),
            clock: 2,
        }
    }
    /// One tick per picture of the video: whoever worked for the last two is busy.
    pub fn tick(&mut self) {
        self.clock += 1;
    }
    /// Forgets what is queued, because the person went somewhere else.
    pub fn abandon(&mut self) {
        self.live.fetch_add(1, Ordering::Relaxed);
        for w in &mut self.workers {
            w.used = 0;
            // The queue was dropped, so its end says nothing about where the worker is.
            w.at = Us::MIN;
        }
    }
    /// For another size of picture.
    pub fn set_options(&mut self, opts: DecodeOptions) {
        if opts.max_size != self.opts.max_size {
            self.opts = opts;
            self.abandon();
            self.workers.clear();
        }
    }
    fn near(&self, r: &VideoRef) -> Option<usize> {
        self.workers
            .iter()
            .enumerate()
            .filter(|(_, w)| w.path == r.path && w.at != Us::MIN)
            .filter(|(_, w)| w.at <= r.t + EARLY && r.t.saturating_sub(w.at) <= READ_ON)
            .max_by_key(|(_, w)| w.at)
            .map(|(i, _)| i)
    }
    fn assign(&mut self, r: &VideoRef) -> usize {
        if let Some(i) = self.near(r) {
            return i;
        }
        let idle = |w: &Worker| w.used + 1 < self.clock;
        let same: Vec<usize> = (0..self.workers.len())
            .filter(|i| self.workers[*i].path == r.path)
            .collect();
        let oldest = same.iter().copied().min_by_key(|i| self.workers[*i].used);
        if let Some(i) = oldest.filter(|i| idle(&self.workers[*i]) || same.len() >= PER_FILE) {
            return i;
        }
        if self.workers.len() >= WORKERS {
            let old = (0..self.workers.len()).min_by_key(|i| self.workers[*i].used);
            if let Some(i) = old {
                self.workers.swap_remove(i);
            }
        }
        self.workers.push(self.spawn(&r.path));
        self.workers.len() - 1
    }
    fn send(&mut self, r: &VideoRef, reply: Option<Reply>) {
        let i = self.assign(r);
        let generation = self.live.load(Ordering::Relaxed);
        let w = &mut self.workers[i];
        w.at = r.t;
        w.used = self.clock;
        // The thread only ends when this sender is dropped.
        let _ = w.tx.send(Request {
            t: r.t,
            generation,
            reply,
        });
    }
    pub fn request(&mut self, r: &VideoRef, reply: Reply) {
        self.send(r, Some(reply));
    }
    /// Puts a worker at `r`, unless one is going to pass by.
    pub fn prepare(&mut self, r: &VideoRef) {
        if self.near(r).is_none() {
            self.send(r, None);
        }
    }

    fn spawn(&self, path: &str) -> Worker {
        let (tx, rx) = unbounded::<Request>();
        let (file, opts, live) = (self.dir.resolve(path), self.opts, self.live.clone());
        let name = path.to_string();
        let thread = std::thread::Builder::new()
            .name("takeo-decode".into())
            .spawn(move || {
                let mut source = Source::new(file, opts);
                for q in rx {
                    if q.generation < live.load(Ordering::Relaxed) {
                        continue;
                    }
                    let a = source.at(q.t);
                    if let Err(e) = &a {
                        tracing::debug!(path = %name, error = %e, "no picture");
                    }
                    if let Some(reply) = q.reply {
                        reply(a);
                    }
                }
            });
        let thread = thread
            .inspect_err(|e| tracing::error!(error = %e, "no thread for the decoder"))
            .ok();
        Worker {
            path: path.into(),
            tx,
            at: 0,
            used: self.clock,
            thread,
        }
    }
    /// Closes the files and waits for the threads. Dropping the pool does not wait.
    pub fn finish(self) {
        self.live.fetch_add(1, Ordering::Relaxed);
        for w in self.workers {
            drop(w.tx);
            if let Some(t) = w.thread {
                if t.join().is_err() {
                    tracing::error!(path = %w.path, "decoder thread panicked");
                }
            }
        }
    }
}

/// A file that opens when it is first needed and is tried again, now and then, after a failure.
struct Source {
    file: PathBuf,
    opts: DecodeOptions,
    state: Result<Option<Reader>, (String, Instant)>,
}
impl Source {
    const RETRY: Duration = Duration::from_secs(2);
    fn new(file: PathBuf, opts: DecodeOptions) -> Self {
        Self {
            file,
            opts,
            state: Ok(None),
        }
    }
    fn at(&mut self, t: Us) -> Answer {
        if let Err((e, when)) = &self.state {
            if when.elapsed() < Self::RETRY {
                return Err(e.clone());
            }
            self.state = Ok(None);
        }
        let r = match &mut self.state {
            Ok(Some(r)) => r.at(t),
            _ => Reader::open(&self.file, self.opts).and_then(|mut r| {
                let a = r.at(t);
                self.state = Ok(Some(r));
                a
            }),
        };
        r.map_err(|e| {
            let e = e.to_string();
            self.state = Err((e.clone(), Instant::now()));
            e
        })
    }
}

/// Walks along the timeline and opens each stretch shortly before it starts.
pub struct Outlook {
    next: usize,
}
impl Outlook {
    /// Long enough to open a 4K file and decode up to the middle of it.
    pub const AHEAD: Us = 1500 * MS;
    /// `t` is where the picture being prepared is.
    pub fn new(ctx: &SceneContext, t: Us) -> Self {
        Self {
            next: ctx.map.segments.partition_point(|s| s.out.start <= t),
        }
    }
    /// `t` advances from call to call.
    pub fn advance(&mut self, ctx: &SceneContext, t: Us, pool: &mut Pool) {
        while let Some(s) = ctx.map.segments.get(self.next) {
            if s.out.start - t > Self::AHEAD {
                return;
            }
            let goes_on = self
                .next
                .checked_sub(1)
                .and_then(|i| ctx.map.segments.get(i))
                .is_some_and(|b| {
                    let skip = s.src.start - b.src.end;
                    b.take == s.take && (0..=READ_ON).contains(&skip)
                });
            if !goes_on {
                // At a cut of a few frames the size does not matter: only which files, and where.
                for r in ctx.frame(s.out.start, 64, 64, false).videos() {
                    pool.prepare(&r);
                }
            }
            self.next += 1;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use takeo_media::MediaInfo;

    /// Frames at the given times, 2x2, with the luma telling which. Counts seeks.
    pub struct Fake {
        pub times: Vec<Us>,
        pub at: usize,
        pub seeks: Arc<AtomicU64>,
        pub info: MediaInfo,
    }
    impl Fake {
        pub fn new(times: Vec<Us>) -> (Self, Arc<AtomicU64>) {
            let seeks = Arc::new(AtomicU64::new(0));
            let info = MediaInfo {
                duration: times.last().copied().unwrap_or(0) + 40 * MS,
                ..Default::default()
            };
            (
                Self {
                    times,
                    at: 0,
                    seeks: seeks.clone(),
                    info,
                },
                seeks,
            )
        }
    }
    impl VideoDecoder for Fake {
        fn info(&self) -> &MediaInfo {
            &self.info
        }
        fn seek(&mut self, t: Us) -> takeo_media::Result<()> {
            self.seeks.fetch_add(1, Ordering::Relaxed);
            self.at = self.times.partition_point(|p| *p <= t).saturating_sub(1);
            // As some decoders do: past the end there is nothing.
            if t >= self.info.duration {
                self.at = self.times.len();
            }
            Ok(())
        }
        fn next_frame(&mut self) -> takeo_media::Result<Option<Arc<Nv12Frame>>> {
            let f = self.times.get(self.at).map(|pts| {
                Arc::new(Nv12Frame {
                    width: 2,
                    height: 2,
                    pts: *pts,
                    y: vec![self.at as u8; 4],
                    y_stride: 2,
                    uv: vec![128; 2],
                    uv_stride: 2,
                    color: Default::default(),
                })
            });
            self.at += 1;
            Ok(f)
        }
    }
    fn reader(times: Vec<Us>) -> (Reader, Arc<AtomicU64>) {
        let (f, seeks) = Fake::new(times);
        (Reader::new(Box::new(f)), seeks)
    }
    fn pts(r: &mut Reader, t: Us) -> Us {
        r.at(t).unwrap().unwrap().frame.pts
    }

    #[test]
    fn shows_the_frame_on_screen_at_each_moment() {
        // A recording has holes: nothing moved between 100 ms and 5 s.
        let (mut r, seeks) = reader(vec![0, 33_333, 66_667, 100_000, 5 * SEC, 5 * SEC + 33_333]);
        assert_eq!(pts(&mut r, 0), 0);
        assert_eq!(pts(&mut r, 20_000), 0);
        // One microsecond short is the same frame, not the previous.
        assert_eq!(pts(&mut r, 33_332), 33_333);
        assert_eq!(pts(&mut r, 90_000), 66_667);
        assert_eq!(pts(&mut r, 120_000), 100_000);
        assert_eq!(pts(&mut r, 4 * SEC), 100_000);
        assert_eq!(pts(&mut r, 5 * SEC), 5 * SEC);
        assert_eq!(seeks.load(Ordering::Relaxed), 0);
        // After the end stays the last, even if the decoder has nothing there; before the start, the first.
        assert_eq!(pts(&mut r, 60 * SEC), 5 * SEC + 33_333);
        assert_eq!(pts(&mut r, 40_000), 33_333);
        assert_eq!(pts(&mut r, -SEC), 0);
        assert_eq!(pts(&mut r, 60 * SEC), 5 * SEC + 33_333);
    }

    #[test]
    fn a_file_that_starts_late_shows_its_first_frame() {
        let (mut r, seeks) = reader(vec![500_000, 600_000]);
        for t in [0, 100_000, 50_000] {
            let s = r.at(t).unwrap().unwrap();
            assert!(s.frame.pts == 500_000 && s.covers(t));
        }
        assert_eq!(seeks.load(Ordering::Relaxed), 0);
        assert_eq!(pts(&mut r, 520_000), 500_000);
        assert_eq!(pts(&mut r, 610_000), 600_000);
    }

    #[test]
    fn seeks_only_at_real_jumps() {
        let (mut r, seeks) = reader((0..600).map(|i| i * 16_667).collect());
        for i in 0..100 {
            r.at(i * 33_333).unwrap();
        }
        r.at(100 * 33_333 + 900 * MS).unwrap();
        assert_eq!(seeks.load(Ordering::Relaxed), 0);
        r.at(8 * SEC).unwrap();
        r.at(7 * SEC).unwrap();
        assert_eq!(seeks.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_file_without_frames_is_not_an_endless_loop() {
        let (mut r, _) = reader(vec![]);
        assert!(r.at(0).unwrap().is_none());
        assert!(r.at(5 * SEC).unwrap().is_none());
    }
}
