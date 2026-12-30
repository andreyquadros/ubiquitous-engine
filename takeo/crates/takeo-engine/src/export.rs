//! The export: scene, decoding, compositing, sound and encoding, each on its own thread, joined by short queues.
//!
//! Every picture of the output has its place in one global grid (`frame_to_us(n, fps)`), whatever clip it comes
//! from, so neither a hundred cuts nor an hour of video move the picture away from the sound.

use crate::decode::{Outlook, Pool, Shot};
use crate::sound::Loudnesses;
use crate::{explain, Error, ProjectDir, Result};
use anyhow::{anyhow, Context};
use crossbeam_channel::{bounded, Receiver, Sender};
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_core::captions;
use takeo_core::model::*;
use takeo_core::scene::{Draw, Frame, SceneContext, TelemetryMap, VideoRef};
use takeo_core::time::{frame_count, frame_to_us, Us, SEC};
use takeo_media::audio::{frames_to_us, RATE};
use takeo_media::gif::{GifOptions, GifWriter};
use takeo_media::mixer::{AudioPool, Mixer};
use takeo_media::{create_encoder, DecodeOptions, Encoder, EncoderConfig, Nv12Frame, VideoCodec};
use takeo_render::{FrameSource, Gpu, Renderer, RendererOptions};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExportProgress {
    pub frames: u64,
    pub total: u64,
    /// Frames per second of the export itself.
    pub speed: f32,
    pub encoder: String,
    /// While the sound is being measured, before the first frame: 0..1.
    pub preparing: Option<f32>,
    /// What came out different from what was asked, ready to show.
    pub warnings: Vec<String>,
    /// `Some` when it ended.
    pub done: Option<std::result::Result<PathBuf, String>>,
}

/// Decoding, compositing, audio and encoding run on their own threads. Dropping the handle cancels, and gives them
/// time to delete the unfinished file.
pub struct ExportJob {
    state: Arc<State>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct State {
    progress: Mutex<ExportProgress>,
    stop: AtomicBool,
    /// The first thing that went wrong; what follows from it does not matter.
    failure: Mutex<Option<anyhow::Error>>,
}
impl State {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn fail(&self, e: anyhow::Error) {
        self.failure.lock().get_or_insert(e);
        self.stop.store(true, Ordering::Relaxed);
    }
    /// Runs one stage, which writes to the queue `out`. When it returns early the queue closes, which stops who reads
    /// from it; only after its failure is known, because the reader may fail too: it was left with nothing.
    fn stage<T>(&self, out: T, f: impl FnOnce(&T) -> Result<()>) {
        if let Err(e) = f(&out) {
            self.fail(e);
        }
    }
    fn warn(&self, w: String) {
        tracing::warn!("{w}");
        let mut p = self.progress.lock();
        if !p.warnings.contains(&w) {
            p.warnings.push(w);
        }
    }
}

impl ExportJob {
    /// Returns at once. Fails here only for what can be known beforehand (missing files, an empty project).
    pub fn start(dir: &ProjectDir, p: Arc<Project>, s: &ExportSettings, out: &Path) -> Result<Self> {
        let out = std::path::absolute(out)?;
        let plan = Plan::new(dir, p, s, out)?;
        let state = Arc::new(State {
            progress: Mutex::new(ExportProgress {
                total: plan.total,
                ..Default::default()
            }),
            ..Default::default()
        });
        let shared = state.clone();
        let thread = std::thread::Builder::new()
            .name("takeo-export".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&plan, &shared)))
                    .unwrap_or_else(|_| Err(anyhow!("erro interno na exportação")));
                shared.progress.lock().done = Some(match r {
                    Ok(()) => Ok(plan.out.clone()),
                    Err(e) => {
                        let e = explain(e, "");
                        let text = format!("{e:#}");
                        shared.failure.lock().replace(e);
                        Err(text)
                    }
                });
            })?;
        Ok(Self {
            state,
            thread: Some(thread),
        })
    }
    pub fn progress(&self) -> ExportProgress {
        self.state.progress.lock().clone()
    }
    pub fn cancel(&self) {
        self.state.stop.store(true, Ordering::Relaxed);
    }
    /// Waits for the end.
    pub fn wait(mut self) -> Result<PathBuf> {
        if let Some(t) = self.thread.take() {
            if t.join().is_err() {
                return Err(anyhow!("erro interno na exportação"));
            }
        }
        match self.state.progress.lock().done.clone() {
            Some(Ok(p)) => Ok(p),
            Some(Err(text)) => Err(self.state.failure.lock().take().unwrap_or_else(|| anyhow!(text))),
            None => Err(anyhow!("a exportação não terminou")),
        }
    }
}
impl Drop for ExportJob {
    fn drop(&mut self) {
        self.cancel();
        // The program may be closing: it would end before them, and leave a big hidden file. But a disk that stopped
        // answering does not hold the window for ever.
        let since = Instant::now();
        while self.thread.as_ref().is_some_and(|t| !t.is_finished())
            && since.elapsed() < Duration::from_secs(5)
        {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

// -------------------------------------------------------------------------------------------- decisions

struct Plan {
    dir: ProjectDir,
    project: Arc<Project>,
    settings: ExportSettings,
    out: PathBuf,
    ctx: Arc<SceneContext>,
    width: u32,
    height: u32,
    fps: u32,
    total: u64,
    /// Longest side worth decoding.
    decode: Option<u32>,
    audio: bool,
    warnings: Vec<String>,
}
/// No hardware encoder goes further.
const MAX_SIDE: u32 = 8192;
const GIF_FPS: u32 = 30;

impl Plan {
    fn new(dir: &ProjectDir, p: Arc<Project>, s: &ExportSettings, out: PathBuf) -> Result<Self> {
        let missing = dir.missing(&p, true);
        // Without the hand's movements the video is still right, only less lively.
        let (hand, missing): (Vec<String>, Vec<String>) = missing
            .into_iter()
            .partition(|m| p.takes.iter().any(|t| t.telemetry.as_ref() == Some(m)));
        if !missing.is_empty() {
            return Err(Error::MissingFiles(missing).into());
        }
        let mut warnings: Vec<String> = hand
            .into_iter()
            .map(|h| format!("Sem os movimentos do mouse: falta {h}"))
            .collect();
        if out.is_dir() {
            return Err(anyhow!("{} é uma pasta", out.display()));
        }
        for t in &p.takes {
            for m in [
                Some(&t.screen),
                t.camera.as_ref(),
                t.mic.as_ref(),
                t.system.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                let a = std::fs::canonicalize(dir.resolve(&m.path)).ok();
                if a.is_some() && a == std::fs::canonicalize(&out).ok() {
                    return Err(anyhow!(
                        "o vídeo exportado apagaria {}, que o projeto usa",
                        m.path
                    ));
                }
            }
        }
        let mut telemetry = TelemetryMap::new();
        for (id, t) in dir.telemetry(&p, &mut |w| warnings.push(w)) {
            telemetry.insert(id, Arc::new(t));
        }
        let ctx = Arc::new(SceneContext::new(p.clone(), &telemetry));
        let gif = s.format == ExportFormat::Gif;
        let fps = s.fps.clamp(1, if gif { GIF_FPS } else { 240 });
        let total = frame_count(ctx.duration(), fps);
        if total == 0 {
            return Err(anyhow!("o projeto está vazio: não há o que exportar"));
        }
        let (width, height) = size(&p, s.resolution);
        Ok(Self {
            decode: decode_side(&p, width, height),
            audio: !gif && has_sound(&p),
            dir: dir.clone(),
            settings: s.clone(),
            project: p,
            out,
            ctx,
            width,
            height,
            fps,
            total,
            warnings,
        })
    }
    fn gif(&self) -> bool {
        self.settings.format == ExportFormat::Gif
    }
    /// Pictures waiting between two threads. A 4K one weighs 12 MB, and three queues hold some each.
    fn depth(&self) -> usize {
        match self.width as u64 * self.height as u64 {
            n if n > 5_000_000 => 3,
            n if n > 2_500_000 => 4,
            _ => 8,
        }
    }
}

fn size(p: &Project, short: u32) -> (u32, u32) {
    let short = short.clamp(16, MAX_SIDE);
    let (w, h) = p.output_size(short);
    let long = w.max(h);
    if long <= MAX_SIDE {
        return (w, h);
    }
    p.output_size((short as u64 * MAX_SIDE as u64 / long as u64) as u32 & !1)
}
/// A recording in 5K inside a 720p video costs four times what it shows. Zooms need the detail, up to the biggest.
fn decode_side(p: &Project, w: u32, h: u32) -> Option<u32> {
    let zoom = p
        .zooms
        .iter()
        .map(|z| z.scale)
        .fold(1.0f32, f32::max)
        .clamp(1.0, 6.0);
    let crop = p
        .takes
        .iter()
        .map(|t| t.crop.w.min(t.crop.h))
        .fold(1.0f32, f32::min)
        .clamp(0.05, 1.0);
    let cover = if p.canvas.fit == ScreenFit::SmartCrop || p.canvas.aspect != Aspect::Wide {
        // The recording may fill the canvas by its shorter side.
        2.0
    } else {
        1.0
    };
    let side = w.max(h) as f32 * zoom / crop * cover;
    (side < MAX_SIDE as f32).then_some(side.ceil() as u32)
}
fn has_sound(p: &Project) -> bool {
    let takes = p
        .clips
        .iter()
        .filter_map(|c| c.take_id().and_then(|t| p.take(t)))
        .any(|t| {
            t.mic.is_some()
                || t.system.is_some()
                || t.screen.has_audio
                || t.camera.as_ref().is_some_and(|c| c.has_audio)
        });
    takes || !p.music.is_empty() || p.cursor.click_sound > 0.0
}

/// H.264 plays everywhere, but hardware encodes it only up to 4096 pixels: beyond that it has to be HEVC.
pub fn video_codec(format: ExportFormat, width: u32, height: u32) -> VideoCodec {
    let (long, short) = (width.max(height), width.min(height));
    if format == ExportFormat::Mp4Hevc || long > 4096 || short > 2304 {
        VideoCodec::Hevc
    } else {
        VideoCodec::H264
    }
}
/// Bits per second. At `High`, 1080p60 gets 15 Mbit/s and 4K60 53, which is what YouTube asks for. It grows less
/// than the pixels do, because bigger and closer pictures repeat more of themselves.
pub fn bitrate(width: u32, height: u32, fps: u32, quality: Quality, codec: VideoCodec) -> u32 {
    let quality = match quality {
        Quality::Draft => 0.35,
        Quality::Standard => 0.6,
        Quality::High => 1.0,
        Quality::Max => 2.0,
    };
    let codec = match codec {
        VideoCodec::H264 => 1.0,
        VideoCodec::Hevc => 0.65,
    };
    let size = (width as f64 * height as f64 / (1920.0 * 1080.0)).powf(0.9);
    let rate = (fps as f64 / 30.0).powf(0.6);
    (10e6 * size * rate * quality * codec).clamp(400e3, 200e6) as u32
}

// ------------------------------------------------------------------------------------------ the threads

/// One picture to compose, with the video frames on their way.
struct Job {
    pts: Us,
    frame: Frame,
    shots: Vec<(VideoRef, Receiver<crate::decode::Answer>)>,
}
enum Pixels {
    Nv12(Nv12Frame),
    Rgba(Vec<u8>),
    /// Those of the picture before.
    Same,
}
struct Picture {
    pts: Us,
    pixels: Pixels,
    /// Later moments that look exactly the same.
    repeats: Vec<Us>,
}

fn run(plan: &Plan, state: &State) -> Result<()> {
    for w in &plan.warnings {
        state.warn(w.clone());
    }
    let folder = plan.out.parent().context("destino inválido")?;
    std::fs::create_dir_all(folder)
        .map_err(|e| explain(e.into(), &format!("não foi possível criar {}", folder.display())))?;
    clean_after_the_dead(folder);
    // Beside the destination, so that cancelling leaves an older export as it was.
    let workshop = Workshop::new(folder).map_err(|e| {
        explain(
            e.into(),
            &format!("não foi possível gravar em {}", folder.display()),
        )
    })?;
    let part = workshop
        .dir
        .join(if plan.gif() { "video.gif" } else { "video.mp4" });

    let (job_tx, job_rx) = bounded::<Job>(plan.depth());
    let (pic_tx, pic_rx) = bounded::<Picture>(plan.depth().min(4));
    // Two seconds of sound: the encoder never waits for it, and it weighs nothing.
    let (snd_tx, snd_rx) = bounded::<Vec<f32>>(4);
    std::thread::scope(|s| {
        s.spawn(|| state.stage((), |()| scenes(plan, state, job_tx)));
        s.spawn(|| state.stage(pic_tx, |tx| compose(plan, state, job_rx, tx)));
        if plan.audio {
            s.spawn(|| state.stage(snd_tx, |tx| sound(plan, state, tx)));
        } else {
            drop(snd_tx);
        }
        s.spawn(|| state.stage((), |()| encode(plan, state, &part, pic_rx, snd_rx)));
    });
    if let Some(e) = state.failure.lock().take() {
        return Err(e);
    }
    if state.stopped() {
        return Err(Error::Cancelled.into());
    }
    let done = state.progress.lock().frames;
    if done != plan.total {
        return Err(anyhow!("saíram {done} quadros de {}", plan.total));
    }
    std::fs::rename(&part, &plan.out).map_err(|e| {
        explain(
            e.into(),
            &format!("não foi possível gravar {}", plan.out.display()),
        )
    })?;
    // The video is done and good; what lies beside it does not undo it.
    if let Err(e) = subtitles(plan, state) {
        state.warn(format!("As legendas não foram gravadas: {e:#}"));
    }
    Ok(())
}

/// A hidden folder for the unfinished files, the encoder's own included, so that they all go together. While
/// the export lives it holds the lock inside, which the system lets go of however the program ends.
struct Workshop {
    dir: PathBuf,
    lock: Option<File>,
}
const WORKSHOP: &str = "takeo";
const LOCK: &str = "lock";
impl Workshop {
    fn new(beside: &Path) -> std::io::Result<Self> {
        let dir = beside.join(format!(".{}", new_id(WORKSHOP)));
        std::fs::create_dir(&dir)?;
        // From here on dropping it removes the folder.
        let mut w = Self { dir, lock: None };
        let lock = File::create(w.dir.join(LOCK))?;
        if let Err(e) = lock.try_lock() {
            // Some network drives have no locks. There nobody can take it either, so nobody deletes the folder.
            tracing::debug!(error = %e, "export folder without a lock");
        }
        w.lock = Some(lock);
        Ok(w)
    }
}
impl Drop for Workshop {
    fn drop(&mut self) {
        // Windows does not delete an open file.
        self.lock = None;
        remove_workshop(&self.dir);
    }
}
fn remove_workshop(dir: &Path) {
    if let Err(e) = std::fs::remove_dir_all(dir) {
        tracing::warn!(error = %e, folder = %dir.display(), "partial files left behind");
    }
}
/// An export that was killed (no power, no memory) could not clean after itself, and what it left is hidden and
/// may be big.
fn clean_after_the_dead(folder: &Path) {
    let ours = |name: &str| {
        name.strip_prefix('.')
            .and_then(|n| n.strip_prefix(WORKSHOP)?.strip_prefix('-'))
            .is_some_and(|id| id.len() == 10 && id.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if !ours(&f.file_name().to_string_lossy()) || !f.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let dir = f.path();
        let lock = File::options().read(true).write(true).open(dir.join(LOCK));
        // Whoever is still exporting holds it.
        if lock.is_ok_and(|l| l.try_lock().is_ok()) {
            remove_workshop(&dir);
        }
    }
}

/// Decides what each picture shows and asks for its video frames, some pictures ahead of the compositor.
fn scenes(plan: &Plan, state: &State, tx: Sender<Job>) -> Result<()> {
    let mut pool = Pool::new(
        plan.dir.clone(),
        DecodeOptions {
            max_size: plan.decode,
        },
    );
    let mut outlook = Outlook::new(&plan.ctx, 0);
    for n in 0..plan.total {
        if state.stopped() {
            break;
        }
        let pts = frame_to_us(n, plan.fps);
        let frame = plan
            .ctx
            .frame(pts, plan.width, plan.height, plan.settings.burn_captions);
        pool.tick();
        let shots = frame
            .videos()
            .into_iter()
            .map(|r| {
                let (tx, rx) = bounded(1);
                // The other side only leaves when the export is stopping.
                pool.request(&r, Box::new(move |a| drop(tx.send(a))));
                (r, rx)
            })
            .collect();
        outlook.advance(&plan.ctx, pts, &mut pool);
        if tx.send(Job { pts, frame, shots }).is_err() {
            break;
        }
    }
    drop(tx);
    if state.stopped() {
        pool.abandon();
    }
    pool.finish();
    Ok(())
}

struct Shots(HashMap<VideoRef, Arc<Nv12Frame>>);
impl FrameSource for Shots {
    fn frame(&mut self, r: &VideoRef) -> Option<Arc<Nv12Frame>> {
        self.0.get(r).cloned()
    }
}
/// Names each video frame by its own time instead of the time it was asked for, so that two moments that show
/// the same picture are equal.
fn pin(layers: &mut [Draw], at: &HashMap<VideoRef, Us>) {
    for d in layers {
        match d {
            Draw::Video(v) => {
                if let Some(t) = at.get(&v.source) {
                    v.source.t = *t;
                }
            }
            Draw::Group(g) => pin(&mut g.layers, at),
            _ => {}
        }
    }
}

fn compose(plan: &Plan, state: &State, rx: Receiver<Job>, tx: &Sender<Picture>) -> Result<()> {
    let gpu = Gpu::headless()?;
    let info = gpu.device.adapter_info();
    if info.device_type == wgpu::DeviceType::Cpu {
        state.warn(format!(
            "Sem placa de vídeo compatível: a imagem está sendo montada pelo processador ({}), bem mais devagar.",
            info.name
        ));
    }
    let mut renderer = Renderer::new(
        gpu,
        RendererOptions {
            base: plan.dir.dir.clone(),
        },
    )?;
    let mut last: Option<Frame> = None;
    // Pictures inside the renderer, which gives them back some frames later.
    let mut inside: VecDeque<(Us, Vec<Us>)> = VecDeque::new();
    let give = |f: Nv12Frame, inside: &mut VecDeque<(Us, Vec<Us>)>| -> Result<bool> {
        let (pts, repeats) = inside.pop_front().context("quadro a mais na placa de vídeo")?;
        Ok(tx
            .send(Picture {
                pts,
                pixels: Pixels::Nv12(f),
                repeats,
            })
            .is_ok())
    };
    for mut job in rx {
        if state.stopped() {
            return Ok(());
        }
        let (mut found, mut at) = (HashMap::new(), HashMap::new());
        for (r, rx) in job.shots {
            let shot: Option<Shot> = match rx.recv() {
                Ok(Ok(s)) => s,
                Ok(Err(e)) => {
                    return Err(explain(anyhow!(e), &format!("não foi possível ler {}", r.path)));
                }
                // The decoders were told to stop.
                Err(_) => return Ok(()),
            };
            let Some(shot) = shot else {
                state.warn(format!("{} não tem nenhum quadro.", r.path));
                continue;
            };
            let pts = shot.frame.pts;
            found.insert(
                VideoRef {
                    path: r.path.clone(),
                    t: pts,
                },
                shot.frame,
            );
            at.insert(r, pts);
        }
        pin(&mut job.frame.layers, &at);
        if last.as_ref() == Some(&job.frame) {
            // Nothing moved: the encoder repeats the picture, which costs no compositing.
            match inside.back_mut() {
                Some((_, repeats)) => repeats.push(job.pts),
                None => {
                    let again = Picture {
                        pts: job.pts,
                        pixels: Pixels::Same,
                        repeats: vec![],
                    };
                    if tx.send(again).is_err() {
                        return Ok(());
                    }
                }
            }
            continue;
        }
        let mut src = Shots(found);
        if plan.gif() {
            let rgba = renderer.render_rgba(&job.frame, &mut src)?;
            let p = Picture {
                pts: job.pts,
                pixels: Pixels::Rgba(rgba),
                repeats: vec![],
            };
            if tx.send(p).is_err() {
                return Ok(());
            }
        } else {
            inside.push_back((job.pts, vec![]));
            if let Some(f) = renderer.render_nv12(&job.frame, &mut src, job.pts)? {
                if !give(f, &mut inside)? {
                    return Ok(());
                }
            }
        }
        last = Some(job.frame);
    }
    for f in renderer.flush_nv12()? {
        if !give(f, &mut inside)? {
            return Ok(());
        }
    }
    Ok(())
}

fn sound(plan: &Plan, state: &State, tx: &Sender<Vec<f32>>) -> Result<()> {
    let pool = AudioPool::new(Some(plan.dir.cache_dir()));
    let dir = &plan.dir;
    state.progress.lock().preparing = Some(0.0);
    let mut mixer = Mixer::new(
        &pool,
        &plan.project,
        &plan.ctx.map,
        &|p| dir.resolve(p),
        &state.stop,
    )?;
    for w in mixer.warnings() {
        state.warn(format!("Som deixado de fora: {w}"));
    }
    Loudnesses::of(dir).ensure(
        &mut mixer,
        &mut |k| state.progress.lock().preparing = Some(k),
        &state.stop,
    )?;
    state.progress.lock().preparing = None;
    let total = mixer.frames() as i64;
    let mut at = 0i64;
    while at < total && !state.stopped() {
        let n = (total - at).min(RATE as i64 / 2);
        let mut block = vec![0f32; n as usize * 2];
        mixer.render(at, &mut block)?;
        at += n;
        if tx.send(block).is_err() {
            break;
        }
    }
    Ok(())
}

fn encode(
    plan: &Plan,
    state: &State,
    part: &Path,
    pictures: Receiver<Picture>,
    sound: Receiver<Vec<f32>>,
) -> Result<()> {
    let mut started: Option<Instant> = None;
    let mut count = |state: &State| {
        let t = *started.get_or_insert_with(Instant::now);
        let mut p = state.progress.lock();
        p.frames += 1;
        p.speed = (p.frames - 1) as f32 / t.elapsed().as_secs_f32().max(1e-3);
    };
    if plan.gif() {
        state.progress.lock().encoder = "GIF".into();
        let mut gif = GifWriter::create(part, plan.width, plan.height, GifOptions::default())?;
        for p in pictures {
            if state.stopped() {
                return Ok(());
            }
            // The same picture for longer is, in a GIF, only a longer wait.
            if let Pixels::Rgba(px) = p.pixels {
                gif.push(&px, p.pts)?;
            }
            count(state);
        }
        if !state.stopped() {
            gif.finish(frame_to_us(plan.total, plan.fps))?;
        }
        return Ok(());
    }

    let mut enc = open_encoder(plan, state, part)?;
    state.progress.lock().encoder = enc.name();
    let mut heard = 0i64;
    let mut sound = plan.audio.then_some(sound);
    let mut last: Option<Nv12Frame> = None;
    for p in pictures {
        if let Pixels::Nv12(f) = p.pixels {
            last = Some(f);
        }
        let frame = last.as_mut().context("falta o primeiro quadro")?;
        for pts in std::iter::once(p.pts).chain(p.repeats) {
            while let Some(rx) = sound.as_ref().filter(|_| frames_to_us(heard) < pts + SEC / 2) {
                match rx.recv() {
                    Ok(b) => {
                        enc.push_audio(&b)?;
                        heard += b.len() as i64 / 2;
                    }
                    Err(_) => sound = None,
                }
            }
            if state.stopped() {
                return Ok(());
            }
            frame.pts = pts;
            enc.push_video(frame)?;
            count(state);
        }
    }
    for b in sound.into_iter().flatten() {
        enc.push_audio(&b)?;
    }
    if state.stopped() {
        return Ok(());
    }
    enc.finish()?;
    Ok(())
}

fn open_encoder(plan: &Plan, state: &State, part: &Path) -> Result<Box<dyn Encoder>> {
    let config = |codec| EncoderConfig {
        path: part.into(),
        width: plan.width,
        height: plan.height,
        fps: plan.fps,
        codec,
        bitrate: bitrate(plan.width, plan.height, plan.fps, plan.settings.quality, codec),
        audio: plan.audio,
    };
    let codec = video_codec(plan.settings.format, plan.width, plan.height);
    let first = match create_encoder(&config(codec)) {
        Ok(e) => return Ok(e),
        Err(e) => e,
    };
    let (other, name) = match codec {
        VideoCodec::H264 => (VideoCodec::Hevc, "HEVC"),
        VideoCodec::Hevc => (VideoCodec::H264, "H.264"),
    };
    match create_encoder(&config(other)) {
        Ok(e) => {
            tracing::warn!(error = %first, "encoder unavailable, using the other codec");
            state.warn(format!(
                "Este computador não grava o formato pedido em {}x{}; o vídeo saiu em {name}.",
                plan.width, plan.height
            ));
            Ok(e)
        }
        Err(_) => Err(explain(
            first.into(),
            "não foi possível abrir o codificador de vídeo",
        )),
    }
}

/// `.srt` and `.vtt` beside the video: when asked for, and always when the captions exist but are not in the
/// picture, or they would be lost. Nobody was asked about files already there, which may have been corrected by
/// hand, so those are set aside.
fn subtitles(plan: &Plan, state: &State) -> Result<()> {
    let s = &plan.settings;
    if !s.sidecar_captions && (s.burn_captions || !plan.project.captions.enabled) {
        return Ok(());
    }
    let cues = captions::cues(&plan.project, &plan.ctx.map);
    if cues.is_empty() {
        return Ok(());
    }
    for (ext, text) in [("srt", captions::to_srt(&cues)), ("vtt", captions::to_vtt(&cues))] {
        let f = plan.out.with_extension(ext);
        let failed =
            |e: std::io::Error| explain(e.into(), &format!("não foi possível gravar {}", f.display()));
        if std::fs::read(&f).is_ok_and(|old| old == text.as_bytes()) {
            continue;
        }
        if std::fs::symlink_metadata(&f).is_ok() {
            let old = free_name(&f, "anterior");
            std::fs::rename(&f, &old).map_err(failed)?;
            state.warn(format!(
                "Já havia legendas em {}: elas agora estão em {}.",
                name_of(&f),
                name_of(&old)
            ));
        }
        crate::project::replace(&f, text.as_bytes()).map_err(failed)?;
    }
    Ok(())
}
fn name_of(f: &Path) -> String {
    f.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
/// "aula.srt" -> "aula (anterior).srt", "aula (anterior 2).srt"...
fn free_name(f: &Path, tag: &str) -> PathBuf {
    let part = |s: Option<&std::ffi::OsStr>| s.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ext) = (part(f.file_stem()), part(f.extension()));
    let mut n = 1;
    loop {
        let n_ = if n == 1 { String::new() } else { format!(" {n}") };
        let free = f.with_file_name(format!("{stem} ({tag}{n_}).{ext}"));
        if std::fs::symlink_metadata(&free).is_err() {
            return free;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_went_wrong_is_told_and_not_what_followed() {
        /// Who reads from a queue may fail as soon as it closes.
        struct Queue<'a>(&'a State);
        impl Drop for Queue<'_> {
            fn drop(&mut self) {
                self.0.fail(anyhow!("nothing came"));
            }
        }
        let state = State::default();
        state.stage(Queue(&state), |_| Err(anyhow!("the file is broken")));
        let told = state.failure.lock().take().expect("failure");
        assert_eq!(told.to_string(), "the file is broken");
    }
    #[test]
    fn nothing_is_left_of_an_export_that_was_dropped() {
        let t = tempfile::tempdir().unwrap();
        let workshop = Workshop::new(t.path()).unwrap();
        let state = Arc::new(State::default());
        let shared = state.clone();
        let thread = std::thread::spawn(move || {
            while !shared.stopped() {
                std::thread::sleep(Duration::from_millis(1));
            }
            // The pictures under way.
            std::thread::sleep(Duration::from_millis(50));
            drop(workshop);
        });
        drop(ExportJob {
            state,
            thread: Some(thread),
        });
        // The program may end right here.
        assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 0);
    }
    #[test]
    fn codec_follows_the_size() {
        use ExportFormat::*;
        assert_eq!(video_codec(Mp4H264, 3840, 2160), VideoCodec::H264);
        assert_eq!(video_codec(Mp4H264, 2160, 3840), VideoCodec::H264);
        assert_eq!(video_codec(Mp4H264, 5120, 2160), VideoCodec::Hevc);
        assert_eq!(video_codec(Mp4Hevc, 1280, 720), VideoCodec::Hevc);
    }
    #[test]
    fn bitrate_grows_with_what_is_shown() {
        let b = |w, h, f, q| bitrate(w, h, f, q, VideoCodec::H264);
        assert!((14e6..16e6).contains(&(b(1920, 1080, 60, Quality::High) as f64)));
        assert!((50e6..56e6).contains(&(b(3840, 2160, 60, Quality::High) as f64)));
        assert!(b(1920, 1080, 60, Quality::Draft) < b(1920, 1080, 60, Quality::Standard));
        assert!(bitrate(1920, 1080, 60, Quality::High, VideoCodec::Hevc) < b(1920, 1080, 60, Quality::High));
        assert!(b(16, 16, 1, Quality::Draft) >= 400_000 && b(8192, 8192, 240, Quality::Max) <= 200_000_000);
    }
    #[test]
    fn no_side_is_bigger_than_an_encoder_accepts() {
        let mut p = Project::from_take(
            "t",
            Take {
                width: 7680,
                height: 2160,
                ..Default::default()
            },
        );
        p.canvas.aspect = Aspect::Source;
        let (w, h) = size(&p, 4320);
        assert!(w <= MAX_SIDE && w > 8000 && w % 2 == 0 && h % 2 == 0, "{w}x{h}");
        assert_eq!(size(&Project::default(), 2160), (3840, 2160));
    }
}
