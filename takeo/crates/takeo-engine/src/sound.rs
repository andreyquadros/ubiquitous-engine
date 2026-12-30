//! The sound card, which is also the clock of the player: the picture follows what is being heard, never the other
//! way round, because the ear notices a gap that the eye forgives.
//!
//! Without a device (or when it is unplugged in the middle) the system's clock takes over and everything goes on
//! in silence.

use crate::{project, ProjectDir, Result};
use anyhow::{anyhow, Context};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{bounded, unbounded, Receiver, RecvTimeoutError, Sender, TrySendError};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_core::time::{Us, SEC};
use takeo_media::audio::{frames_to_us, us_to_frames, RATE};
use takeo_media::mixer::{Loudness, Mixer};
use takeo_media::resample::Resampler;

// ---------------------------------------------------------------------------------------- loudness cache

/// Measuring a project means listening to all of it, so the result is kept: exporting what was already played in
/// the editor starts at once.
pub struct Loudnesses {
    file: PathBuf,
}
impl Loudnesses {
    const KEEP: usize = 64;
    pub fn of(dir: &ProjectDir) -> Self {
        Self {
            file: dir.cache_dir().join("loudness.json"),
        }
    }
    fn load(&self) -> BTreeMap<String, (u64, Loudness)> {
        std::fs::read(&self.file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn get(&self, fingerprint: u64) -> Option<Loudness> {
        Some(self.load().get(&format!("{fingerprint:016x}"))?.1)
    }
    fn put(&self, fingerprint: u64, l: Loudness) {
        let mut all = self.load();
        let n = all.values().map(|v| v.0).max().map_or(0, |n| n + 1);
        all.insert(format!("{fingerprint:016x}"), (n, l));
        all.retain(|_, v| v.0 + Self::KEEP as u64 > n);
        let written = std::fs::create_dir_all(self.file.parent().unwrap_or(&self.file))
            .and_then(|_| project::replace(&self.file, &serde_json::to_vec(&all).unwrap_or_default()));
        if let Err(e) = written {
            tracing::warn!(error = %e, "loudness not cached");
        }
    }
    /// Sets the loudness of `m`, measuring it only if it was never measured.
    pub fn ensure(&self, m: &mut Mixer, progress: &mut dyn FnMut(f32), cancel: &AtomicBool) -> Result<()> {
        let print = m.fingerprint();
        if let Some(l) = self.get(print) {
            m.set_loudness(l);
            return Ok(());
        }
        let l = m.prepare(progress, cancel)?;
        self.put(print, l);
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------------ clock

struct Clock {
    playing: bool,
    /// Where it started, or where it is while paused.
    from: Us,
    beat: Beat,
    /// Highest time told since `from`: estimates of the latency wobble, and the picture must not go back.
    high: Us,
}
#[derive(Clone, Copy)]
enum Beat {
    /// Playing was asked for and nothing is heard yet.
    Waiting,
    /// No device.
    Wall(Instant),
    /// The newest block handed to the device: its timeline time, when it is heard, how long it lasts.
    Device { start: Us, heard: Instant, len: Us },
}
impl Clock {
    fn now(&mut self) -> Us {
        if !self.playing {
            return self.from;
        }
        let t = match self.beat {
            Beat::Waiting => self.from,
            Beat::Wall(since) => self.from + since.elapsed().as_micros() as Us,
            Beat::Device { start, heard, len } => {
                let now = Instant::now();
                let d = now.saturating_duration_since(heard).as_micros() as Us
                    - heard.saturating_duration_since(now).as_micros() as Us;
                // Not past what the device has: if it stops, so does the picture.
                start + d.min(len)
            }
        };
        self.high = self.high.max(t).max(self.from);
        self.high
    }
}
struct Shared {
    clock: Mutex<Clock>,
    /// Changes with every play, pause and jump. Written with `clock` locked.
    generation: AtomicU64,
    playing: AtomicBool,
    calls: AtomicU64,
}

/// A stretch of sound at the device's rate, and where on the timeline it is.
struct Chunk {
    generation: u64,
    at: Us,
    data: Vec<f32>,
}

/// What the device calls when it needs samples. Runs on its real-time thread: it only copies.
pub struct Feed {
    rx: Receiver<Chunk>,
    shared: Arc<Shared>,
    rate: u32,
    cur: Option<(Chunk, usize)>,
    last: [f32; 2],
}
impl Feed {
    /// Interleaved stereo. `latency` is how long the first sample takes to be heard.
    pub fn fill(&mut self, out: &mut [f32], latency: Duration) {
        self.shared.calls.fetch_add(1, Ordering::Relaxed);
        let generation = self.shared.generation.load(Ordering::Acquire);
        let mut done = 0;
        let mut first: Option<(Us, usize)> = None;
        while done < out.len() && self.shared.playing.load(Ordering::Relaxed) {
            if self
                .cur
                .as_ref()
                .is_none_or(|(c, i)| c.generation != generation || *i >= c.data.len())
            {
                match self.rx.try_recv() {
                    Ok(c) => self.cur = Some((c, 0)),
                    Err(_) => {
                        self.cur = None;
                        break;
                    }
                }
                continue;
            }
            let Some((c, i)) = &mut self.cur else { break };
            let n = (c.data.len() - *i).min(out.len() - done);
            out[done..done + n].copy_from_slice(&c.data[*i..*i + n]);
            first.get_or_insert((c.at + (*i / 2) as Us * SEC / self.rate as Us, done));
            *i += n;
            done += n;
        }
        if let [.., l, r] = out[..done] {
            self.last = [l, r];
        }
        // A sudden zero is heard as a click.
        for f in out[done..].chunks_exact_mut(2) {
            self.last = self.last.map(|v| v * 0.98);
            f.copy_from_slice(&self.last);
        }
        let Some((start, lead)) = first else { return };
        // Never waits on this thread; the next call is a few milliseconds away.
        if let Some(mut c) = self.shared.clock.try_lock() {
            if self.shared.generation.load(Ordering::Acquire) == generation {
                let us = |n: usize| (n / 2) as Us * SEC / self.rate as Us;
                c.beat = Beat::Device {
                    start,
                    heard: Instant::now()
                        + latency.min(Duration::from_secs(1))
                        + Duration::from_micros(us(lead) as u64),
                    len: us(done - lead),
                };
            }
        }
    }
}

// ----------------------------------------------------------------------------------------------- device

pub trait Stream {
    fn play(&self) -> Result<()>;
    fn pause(&self);
}
/// Opens the device. Gets a function that makes the feed for a sample rate, and a flag to raise when it fails.
pub type Opener = Box<dyn FnMut(&dyn Fn(u32) -> Feed, Arc<AtomicBool>) -> Result<Box<dyn Stream>> + Send>;

struct Card(cpal::Stream);
impl Stream for Card {
    fn play(&self) -> Result<()> {
        Ok(self.0.play()?)
    }
    fn pause(&self) {
        // Some systems cannot; silence goes out instead.
        if let Err(e) = self.0.pause() {
            tracing::debug!(error = %e, "the output stream does not pause");
        }
    }
}
pub fn default_device() -> Opener {
    Box::new(|feed, broken| {
        let device = cpal::default_host()
            .default_output_device()
            .context("nenhuma saída de som")?;
        let config = device.default_output_config()?;
        let format = config.sample_format();
        let config: cpal::StreamConfig = config.into();
        if config.channels == 0 || config.sample_rate == 0 {
            return Err(anyhow!("saída de som sem canais"));
        }
        let feed = feed(config.sample_rate);
        use cpal::SampleFormat as F;
        let s = match format {
            F::F32 => card::<f32>(&device, config, feed, broken),
            F::F64 => card::<f64>(&device, config, feed, broken),
            F::I16 => card::<i16>(&device, config, feed, broken),
            F::U16 => card::<u16>(&device, config, feed, broken),
            F::I24 => card::<cpal::I24>(&device, config, feed, broken),
            F::I32 => card::<i32>(&device, config, feed, broken),
            F::U32 => card::<u32>(&device, config, feed, broken),
            F::I8 => card::<i8>(&device, config, feed, broken),
            F::U8 => card::<u8>(&device, config, feed, broken),
            f => Err(anyhow!("formato de som não suportado: {f}")),
        }?;
        Ok(Box::new(Card(s)))
    })
}
fn card<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut feed: Feed,
    broken: Arc<AtomicBool>,
) -> Result<cpal::Stream> {
    let channels = config.channels as usize;
    let mut stereo: Vec<f32> = Vec::with_capacity(1 << 15);
    Ok(device.build_output_stream(
        config,
        move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
            let t = info.timestamp();
            stereo.resize(out.len() / channels * 2, 0.0);
            feed.fill(&mut stereo, t.playback.saturating_duration_since(t.callback));
            for (o, s) in out.chunks_mut(channels).zip(stereo.chunks_exact(2)) {
                match o {
                    [one] => *one = T::from_sample((s[0] + s[1]) * 0.5),
                    [l, r, rest @ ..] => {
                        *l = T::from_sample(s[0]);
                        *r = T::from_sample(s[1]);
                        rest.fill(T::from_sample(0.0));
                    }
                    [] => {}
                }
            }
        },
        move |e| {
            use cpal::ErrorKind::*;
            match e.kind() {
                DeviceChanged | RealtimeDenied | Xrun => tracing::debug!(error = %e, "sound output"),
                _ => {
                    tracing::warn!(error = %e, "sound output stopped");
                    broken.store(true, Ordering::Relaxed);
                }
            }
        },
        None,
    )?)
}

// ---------------------------------------------------------------------------------------------- speaker

enum Cmd {
    /// Play or pause: the clock says which, and from where.
    Clock,
    Mixer(Box<Mixer>),
    Loudness(u64, Loudness),
}

/// Plays a [`Mixer`] and tells the time. Every method returns at once.
pub struct Speaker {
    shared: Arc<Shared>,
    tx: Option<Sender<Cmd>>,
    thread: Option<JoinHandle<()>>,
}
/// One piece of sound, and how many wait ready: 240 ms, because now and then the mixer computes a whole second.
const PIECE: usize = RATE as usize / 50;
const READY: usize = 12;
/// A device that asks for nothing during this time is dead.
const STALLED: Duration = Duration::from_secs(2);

impl Speaker {
    pub fn new(open: Opener) -> Result<Self> {
        let shared = Arc::new(Shared {
            clock: Mutex::new(Clock {
                playing: false,
                from: 0,
                beat: Beat::Waiting,
                high: 0,
            }),
            generation: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            calls: AtomicU64::new(0),
        });
        let (tx, rx) = unbounded();
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("takeo-sound".into())
            .spawn(move || Feeder::new(s, open).run(&rx))?;
        Ok(Self {
            shared,
            tx: Some(tx),
            thread: Some(thread),
        })
    }
    fn tell(&self, c: Cmd) {
        if let Some(tx) = &self.tx {
            // The thread only ends when this sender is dropped.
            let _ = tx.send(c);
        }
    }
    fn set(&self, playing: bool, at: Option<Us>) -> Us {
        let from = {
            let mut c = self.shared.clock.lock();
            let from = at.unwrap_or_else(|| c.now());
            *c = Clock {
                playing,
                from,
                beat: Beat::Waiting,
                high: from,
            };
            self.shared.playing.store(playing, Ordering::Relaxed);
            self.shared.generation.fetch_add(1, Ordering::Release);
            from
        };
        self.tell(Cmd::Clock);
        from
    }
    pub fn play(&self, from: Us) {
        self.set(true, Some(from));
    }
    /// Stops where it is.
    pub fn pause(&self) -> Us {
        self.set(false, None)
    }
    /// Goes on playing if it was.
    pub fn seek(&self, t: Us) {
        let playing = self.shared.playing.load(Ordering::Relaxed);
        self.set(playing, Some(t));
    }
    pub fn position(&self) -> Us {
        self.shared.clock.lock().now()
    }
    /// Heard from the next piece on.
    pub fn set_mixer(&self, m: Mixer) {
        self.tell(Cmd::Mixer(Box::new(m)));
    }
    pub fn set_loudness(&self, fingerprint: u64, l: Loudness) {
        self.tell(Cmd::Loudness(fingerprint, l));
    }
}
impl Drop for Speaker {
    fn drop(&mut self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        drop(self.tx.take());
        if let Some(t) = self.thread.take() {
            // It closes the device by itself; waiting for a driver here would freeze the window that is closing.
            drop(t);
        }
    }
}

struct Open {
    stream: Box<dyn Stream>,
    broken: Arc<AtomicBool>,
    rate: u32,
}
struct Feeder {
    shared: Arc<Shared>,
    open: Opener,
    device: Option<Open>,
    tx: Sender<Chunk>,
    rx: Receiver<Chunk>,
    mixer: Option<Mixer>,
    /// Next piece to make, in frames of the timeline.
    at: i64,
    generation: u64,
    playing: bool,
    resampler: Option<Resampler>,
    fade: bool,
    pending: Option<Chunk>,
    calls: (u64, Instant),
}
impl Feeder {
    fn new(shared: Arc<Shared>, open: Opener) -> Self {
        let (tx, rx) = bounded(READY);
        Self {
            shared,
            open,
            device: None,
            tx,
            rx,
            mixer: None,
            at: 0,
            generation: 0,
            playing: false,
            resampler: None,
            fade: false,
            pending: None,
            calls: (0, Instant::now()),
        }
    }
    fn run(mut self, cmds: &Receiver<Cmd>) {
        loop {
            let wait = if self.playing {
                Duration::from_millis(5)
            } else {
                Duration::from_secs(3600)
            };
            match cmds.recv_timeout(wait) {
                Ok(c) => {
                    self.obey(c);
                    // Everything that is waiting, before spending time on sound that may be useless already.
                    while let Ok(c) = cmds.try_recv() {
                        self.obey(c);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.playing {
                self.watch();
                self.feed();
            }
        }
    }
    fn obey(&mut self, c: Cmd) {
        match c {
            Cmd::Clock => {
                self.playing = self.shared.playing.load(Ordering::Relaxed);
                if self.playing {
                    self.start();
                } else if let Some(d) = &self.device {
                    d.stream.pause();
                }
            }
            Cmd::Mixer(mut m) => {
                // Until the new one is measured, the old gain is the best guess.
                if let Some(old) = self.mixer.as_ref().filter(|_| m.loudness().lufs.is_none()) {
                    m.set_loudness(old.loudness());
                }
                self.mixer = Some(*m);
            }
            Cmd::Loudness(print, l) => {
                if let Some(m) = self.mixer.as_mut().filter(|m| m.fingerprint() == print) {
                    m.set_loudness(l);
                }
            }
        }
    }
    /// Starts over from where the clock is.
    fn start(&mut self) {
        while self.rx.try_recv().is_ok() {}
        self.pending = None;
        self.fade = true;
        {
            let c = self.shared.clock.lock();
            self.generation = self.shared.generation.load(Ordering::Acquire);
            self.at = us_to_frames(c.from);
        }
        if self.device.is_none() {
            let broken = Arc::new(AtomicBool::new(false));
            let (rx, shared) = (self.rx.clone(), self.shared.clone());
            let rate = AtomicU64::new(RATE as u64);
            let make = |r: u32| {
                rate.store(r as u64, Ordering::Relaxed);
                Feed {
                    rx: rx.clone(),
                    shared: shared.clone(),
                    rate: r.max(1),
                    cur: None,
                    last: [0.0; 2],
                }
            };
            match (self.open)(&make, broken.clone()) {
                Ok(stream) => {
                    self.device = Some(Open {
                        stream,
                        broken,
                        rate: rate.load(Ordering::Relaxed).max(1) as u32,
                    })
                }
                Err(e) => tracing::info!(error = %e, "playing without sound"),
            }
        }
        let ready = self.device.as_ref().is_some_and(|d| {
            d.stream
                .play()
                .inspect_err(|e| tracing::warn!(error = %e, "the output does not start"))
                .is_ok()
        });
        if !ready {
            self.device = None;
            return self.go_silent();
        }
        self.resampler = self
            .device
            .as_ref()
            .filter(|d| d.rate != RATE)
            .map(|d| Resampler::new(RATE, d.rate, 2));
        self.calls = (self.shared.calls.load(Ordering::Relaxed), Instant::now());
    }
    /// The system's clock goes on from where the sound was.
    fn go_silent(&mut self) {
        let mut c = self.shared.clock.lock();
        if c.playing && self.shared.generation.load(Ordering::Acquire) == self.generation {
            c.from = c.now();
            c.beat = Beat::Wall(Instant::now());
        }
    }
    fn watch(&mut self) {
        let Some(d) = &self.device else { return };
        let calls = self.shared.calls.load(Ordering::Relaxed);
        if calls != self.calls.0 {
            self.calls = (calls, Instant::now());
        }
        if !d.broken.load(Ordering::Relaxed) && self.calls.1.elapsed() < STALLED {
            return;
        }
        tracing::warn!("the sound output was lost");
        self.device = None;
        // Another device may have become the default one: headphones unplugged, back to the loudspeakers.
        let current = {
            let mut c = self.shared.clock.lock();
            let same = c.playing && self.shared.generation.load(Ordering::Acquire) == self.generation;
            if same {
                c.from = c.now();
                c.beat = Beat::Waiting;
                self.shared.generation.fetch_add(1, Ordering::Release);
            }
            same
        };
        // Otherwise a command is on its way and will start over.
        if current {
            self.start();
        }
    }
    fn feed(&mut self) {
        while let Some(d) = &self.device {
            let c = match self.pending.take() {
                Some(c) => c,
                None => {
                    let rate = d.rate;
                    self.make(rate)
                }
            };
            match self.tx.try_send(c) {
                Ok(()) => {}
                Err(TrySendError::Full(c) | TrySendError::Disconnected(c)) => {
                    self.pending = Some(c);
                    return;
                }
            }
            if self.shared.generation.load(Ordering::Acquire) != self.generation {
                return;
            }
        }
    }
    fn make(&mut self, rate: u32) -> Chunk {
        let mut x = vec![0f32; PIECE * 2];
        if let Some(m) = &mut self.mixer {
            if let Err(e) = m.render(self.at, &mut x) {
                tracing::warn!(error = %e, "a piece of sound is missing");
                x.fill(0.0);
            }
        }
        if std::mem::take(&mut self.fade) {
            const N: usize = 240;
            for (i, f) in x.chunks_exact_mut(2).take(N).enumerate() {
                let g = i as f32 / N as f32;
                f[0] *= g;
                f[1] *= g;
            }
        }
        let at = frames_to_us(self.at);
        self.at += PIECE as i64;
        if let Some(r) = &mut self.resampler {
            let mut y = Vec::with_capacity(PIECE * 2 * rate as usize / RATE as usize + 16);
            r.push(&x, &mut y);
            x = y;
        }
        Chunk {
            generation: self.generation,
            at,
            data: x,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A sound card in a thread that runs `speed` times as fast as it says and breaks after `life`.
    pub fn fake(rate: u32, speed: f64, life: Duration, heard: Arc<Mutex<Vec<f32>>>) -> Opener {
        struct Fake(Arc<AtomicBool>, Arc<AtomicBool>);
        impl Stream for Fake {
            fn play(&self) -> Result<()> {
                self.0.store(true, Ordering::Relaxed);
                Ok(())
            }
            fn pause(&self) {
                self.0.store(false, Ordering::Relaxed);
            }
        }
        impl Drop for Fake {
            fn drop(&mut self) {
                self.1.store(true, Ordering::Relaxed);
            }
        }
        let mut opened = false;
        Box::new(move |make, broken| {
            if std::mem::replace(&mut opened, true) {
                return Err(anyhow!("não há outro"));
            }
            let mut feed = make(rate);
            let (on, gone) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
            let (a, b, heard) = (on.clone(), gone.clone(), heard.clone());
            std::thread::spawn(move || {
                let block = rate as usize / 100;
                let born = Instant::now();
                let mut next = Instant::now();
                while !b.load(Ordering::Relaxed) {
                    if born.elapsed() > life {
                        broken.store(true, Ordering::Relaxed);
                        return;
                    }
                    if a.load(Ordering::Relaxed) {
                        let mut out = vec![0f32; block * 2];
                        feed.fill(&mut out, Duration::from_millis(20));
                        heard.lock().extend(out);
                    }
                    next += Duration::from_secs_f64(0.01 / speed);
                    std::thread::sleep(next.saturating_duration_since(Instant::now()));
                }
            });
            Ok(Box::new(Fake(on, gone)))
        })
    }
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }
    const FOREVER: Duration = Duration::from_secs(3600);

    #[test]
    fn the_device_sets_the_pace() {
        // A quarter slower than real time: only a clock that listens to the device notices.
        let s = Speaker::new(fake(48_000, 0.75, FOREVER, Arc::default())).unwrap();
        s.play(5 * SEC);
        std::thread::sleep(ms(300));
        let (a, t) = (s.position(), Instant::now());
        let mut last = a;
        while t.elapsed() < ms(1200) {
            let p = s.position();
            assert!(p >= last, "went back from {last} to {p}");
            last = p;
            std::thread::sleep(ms(3));
        }
        let pace = (s.position() - a) as f64 / t.elapsed().as_micros() as f64;
        assert!((0.68..0.82).contains(&pace), "{pace}");
        let p = s.pause();
        std::thread::sleep(ms(50));
        assert_eq!(s.position(), p);
    }

    #[test]
    fn without_a_device_time_still_passes() {
        let s = Speaker::new(Box::new(|_, _| Err(anyhow!("nada")))).unwrap();
        s.play(SEC);
        std::thread::sleep(ms(500));
        let p = s.position() - SEC;
        assert!((350_000..700_000).contains(&p), "{p}");
        s.seek(10 * SEC);
        std::thread::sleep(ms(200));
        assert!((10 * SEC..11 * SEC).contains(&s.position()));
        s.pause();
        s.seek(3 * SEC);
        assert_eq!(s.position(), 3 * SEC);
    }

    #[test]
    fn unplugging_the_device_does_not_stop_the_video() {
        let s = Speaker::new(fake(44_100, 1.0, ms(400), Arc::default())).unwrap();
        s.play(0);
        std::thread::sleep(ms(1200));
        let p = s.position();
        assert!((800_000..1_400_000).contains(&p), "{p}");
    }

    #[test]
    fn a_jump_drops_the_sound_that_was_waiting() {
        let heard = Arc::new(Mutex::new(vec![]));
        let s = Speaker::new(fake(48_000, 1.0, FOREVER, heard.clone())).unwrap();
        s.play(0);
        std::thread::sleep(ms(200));
        let before = Instant::now();
        s.seek(60 * SEC);
        std::thread::sleep(ms(200));
        let p = s.position() - 60 * SEC;
        // If the 240 ms that were ready were still played, the clock would not have moved yet. On a busy machine
        // the sleep is longer than asked, and the clock is right to go on.
        let most = before.elapsed().as_micros() as i64 + 60_000;
        assert!((80_000..most).contains(&p), "{p} of {most}");
    }
}
