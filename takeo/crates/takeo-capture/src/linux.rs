//! Development backend: X11 screen through the `ffmpeg` command. Linux is not a supported platform; this exists so
//! that the whole path from recording to export can be run and tested without a Mac or a Windows machine.

use crate::common::{
    small_rgb, AudioTrack, Backend, BackendFiles, Devices, InputEvent, Peak, Plane, Session, Shared, Slot,
    Viewer, RATE,
};
use crate::*;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_core::geom::Vec2;
use takeo_core::telemetry::Button;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat, KeyButMask};

fn be(e: impl std::fmt::Display) -> CaptureError {
    CaptureError::Backend(e.to_string())
}
fn now_ns() -> i64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_nanos() as i64 + 1
}
fn screen_size() -> Result<(u32, u32)> {
    let (c, n) = x11rb::connect(None).map_err(be)?;
    let s = &c.setup().roots[n];
    Ok((s.width_in_pixels.into(), s.height_in_pixels.into()))
}

pub fn displays() -> Result<Vec<DisplayInfo>> {
    let (width, height) = screen_size()?;
    Ok(vec![DisplayInfo {
        id: 0,
        name: "X11".into(),
        width,
        height,
        bounds: Rect::new(0.0, 0.0, width as f32, height as f32),
        scale: 1.0,
        primary: true,
    }])
}
pub fn windows() -> Result<Vec<WindowInfo>> {
    let (c, n) = x11rb::connect(None).map_err(be)?;
    let root = c.setup().roots[n].root;
    let mut out = vec![];
    for w in c
        .query_tree(root)
        .map_err(be)?
        .reply()
        .map_err(be)?
        .children
        .into_iter()
        .rev()
    {
        let title = c
            .get_property(
                false,
                w,
                x11rb::protocol::xproto::AtomEnum::WM_NAME,
                x11rb::protocol::xproto::AtomEnum::ANY,
                0,
                256,
            )
            .map_err(be)?
            .reply()
            .map(|p| String::from_utf8_lossy(&p.value).into_owned())
            .unwrap_or_default();
        let Ok(g) = c.get_geometry(w).map_err(be)?.reply() else {
            continue;
        };
        if title.is_empty() || g.width < 40 || g.height < 40 {
            continue;
        }
        out.push(WindowInfo {
            id: w.into(),
            app: title.clone(),
            title,
            bounds: Rect::new(g.x.into(), g.y.into(), g.width.into(), g.height.into()),
        });
    }
    Ok(out)
}
/// Stand-ins for the devices of a real computer, one for each thing that can go wrong with them.
fn stand_ins(all: &[(&str, &str)]) -> Result<Vec<DeviceInfo>> {
    let device = |(i, (id, name)): (usize, &(&str, &str))| DeviceInfo {
        id: id.to_string(),
        name: name.to_string(),
        default: i == 0,
    };
    Ok(all.iter().enumerate().map(device).collect())
}
pub fn cameras() -> Result<Vec<DeviceInfo>> {
    stand_ins(&[("test", "Test card"), ("covered", "Covered camera")])
}
pub fn microphones() -> Result<Vec<DeviceInfo>> {
    stand_ins(&[
        ("voice", "Test voice"),
        ("far", "Microphone in another room"),
        ("muted", "Muted microphone"),
    ])
}
/// How loud a stand-in is after these seconds.
fn loud(id: &str, t: f32) -> f32 {
    match id {
        // Syllables, and a pause between the sentences.
        "voice" if t % 5.0 < 4.0 => 0.02 + 0.4 * (t * 8.0).sin().abs(),
        "voice" => 0.002,
        "far" => 0.003,
        // A video that somebody opens now and then.
        "system" if t % 30.0 > 5.0 && t % 30.0 < 20.0 => 0.3,
        _ => 0.0,
    }
}
/// Plays until it is dropped. `hear` gets a hundredth of a second at a time, with the time of its first sample.
struct Tone {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Tone {
    fn start(id: &str, hear: impl Fn(i64, &[f32]) + Send + 'static) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (quit, id, from) = (stop.clone(), id.to_string(), now_ns());
        let play = move || {
            const PIECE: i64 = RATE as i64 / 100;
            for piece in 0.. {
                let at = piece * 10_000_000;
                if quit.load(Relaxed) {
                    return;
                }
                let ahead = from + at - now_ns();
                std::thread::sleep(Duration::from_nanos(ahead.max(0) as u64));
                let pcm: Vec<f32> = (piece * PIECE..(piece + 1) * PIECE)
                    .map(|i| i as f32 / RATE as f32)
                    .flat_map(|t| [loud(&id, t) * (t * 220.0 * std::f32::consts::TAU).sin(); 2])
                    .collect();
                hear(from + at, &pcm);
            }
        };
        Ok(Self {
            stop,
            thread: Some(std::thread::Builder::new().spawn(play)?),
        })
    }
}
impl Drop for Tone {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
struct TestCard(Child);
impl Drop for TestCard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
pub fn preview_camera(id: &str, view: CameraView) -> Result<Box<dyn Send>> {
    let picture = match id {
        "covered" => "color=c=0x0a0a0a:s=1280x720:r=30,noise=alls=9:allf=t",
        _ => "testsrc2=s=1280x720:r=30",
    };
    let small = |rgba: Vec<u8>| {
        small_rgb(Plane {
            bytes: &rgba,
            stride: 1280 * 4,
            size: (1280, 720),
            step: 4,
            at: [0, 1, 2, 3],
        })
    };
    let (viewer, pictures) = Viewer::start(view, small)?;
    let child = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-re", "-f", "lavfi"])
        .args(["-i", picture])
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn();
    let mut card = TestCard(child.map_err(|e| be(format!("ffmpeg: {e}")))?);
    let mut out = card.0.stdout.take();
    // Ends with the program that feeds it.
    std::thread::spawn(move || {
        let mut rgba = vec![0; 1280 * 720 * 4];
        while out.as_mut().is_some_and(|o| o.read_exact(&mut rgba).is_ok()) {
            let _ = pictures.try_send(rgba.clone());
        }
    });
    viewer.first(5)?;
    Ok(Box::new((card, viewer)))
}
pub fn listen_system() -> Result<Box<dyn Level>> {
    let peak = Peak::default();
    let heard = peak.clone();
    let tone = Tone::start("system", move |_, pcm| {
        heard.push(pcm.iter().fold(0f32, |m, v| m.max(v.abs())))
    })?;
    Ok(Box::new((peak, tone)))
}
pub fn permission(_: Permission) -> PermissionState {
    PermissionState::Granted
}
pub fn request_permission(_: Permission) {}

/// Recorded rectangle in pixels, even sizes (4:2:0).
fn area(source: &Source) -> Result<Rect> {
    let (w, h) = screen_size()?;
    let full = Rect::new(0.0, 0.0, w as f32, h as f32);
    let r = match source {
        Source::Display(_) => full,
        Source::Region { rect, .. } => full.sub(*rect),
        Source::Window(id) => {
            windows()?
                .into_iter()
                .find(|w| w.id == *id)
                .ok_or(CaptureError::SourceGone)?
                .bounds
        }
    };
    let (x, y) = (r.x.max(0.0).floor(), r.y.max(0.0).floor());
    let even = |v: f32| (v / 2.0).floor() * 2.0;
    let r = Rect::new(x, y, even(r.w.min(full.w - x)), even(r.h.min(full.h - y)));
    if r.w < 2.0 || r.h < 2.0 {
        return Err(CaptureError::Backend("área de gravação vazia".into()));
    }
    Ok(r)
}

/// The camera is only shown; the sounds have their files.
struct StandIns {
    shared: Shared,
    view: CameraView,
    camera: Slot<Box<dyn Send>>,
    mic: Slot<Tone>,
    system: Slot<Tone>,
}
impl Devices for StandIns {
    fn turn_on(&self, what: Extra) -> Result<()> {
        let play = |id: &str, track: &Arc<AudioTrack>, slot: &Slot<Tone>| {
            let feed = track.feed();
            let gives = feed.clone();
            let tone = Tone::start(id, move |at, pcm| gives.push(at, pcm))?;
            feed.works(id)?;
            slot.put(|| Ok(tone))
        };
        match what {
            Extra::Camera(id) => {
                let camera = preview_camera(&id, self.view.clone())?;
                self.camera.put(|| Ok(camera))?;
                self.shared.health.warn("no Linux a câmera não é gravada");
                self.shared.health.camera.store(true, Relaxed);
                Ok(())
            }
            Extra::Mic(id) => play(&id, &self.shared.mic, &self.mic),
            Extra::System => play("system", &self.shared.system, &self.system),
        }
    }
    fn listen(&self) -> Result<Box<dyn Level>> {
        listen_system()
    }
}

struct X11 {
    child: Child,
    devices: Arc<StandIns>,
    stop: Arc<AtomicBool>,
    poll: Option<JoinHandle<()>>,
    file: PathBuf,
    size: (u32, u32),
    /// `ffmpeg` cannot be paused: the stretches to drop, in time since the first frame.
    t0: i64,
    holes: Vec<(i64, Option<i64>)>,
}

pub fn start(cfg: RecordConfig) -> Result<Session> {
    let r = area(&cfg.source)?;
    let shared = Session::shared(&cfg, r, 1.0);
    let devices = Arc::new(StandIns {
        shared: shared.clone(),
        view: cfg.view.clone().unwrap_or_default(),
        camera: Slot::default(),
        mic: Slot::default(),
        system: Slot::default(),
    });
    let file = cfg.dir.join(format!("{}-screen.mp4", cfg.prefix));
    let display = std::env::var("DISPLAY").map_err(|_| be("DISPLAY não definido"))?;
    let asked = [
        cfg.camera.clone().map(Extra::Camera),
        cfg.mic.clone().map(Extra::Mic),
        cfg.system_audio.then_some(Extra::System),
    ];
    for what in asked.into_iter().flatten() {
        devices.turn_on(what)?;
    }
    let fps = cfg.fps.clamp(1, 60);
    let mut child = Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "x11grab",
            "-draw_mouse",
            "0",
            "-framerate",
        ])
        .arg(fps.to_string())
        .args([
            "-video_size",
            &format!("{}x{}", r.w, r.h),
            "-i",
            &format!("{display}+{},{}", r.x, r.y),
        ])
        .args(["-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"])
        .args([
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
        ])
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "16",
            "-g",
            &fps.to_string(),
        ])
        .arg(&file)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| be(format!("ffmpeg: {e}")))?;
    // The first bytes on disk mean that frames are flowing.
    let from = Instant::now();
    while std::fs::metadata(&file).map_or(0, |m| m.len()) == 0 {
        if let Some(s) = child.try_wait()? {
            return Err(be(format!("ffmpeg terminou: {s}")));
        }
        if from.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(be("nenhuma imagem em 10 s"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let t0 = now_ns();
    shared.clock.anchor(t0);
    let stop = Arc::new(AtomicBool::new(false));
    let poll = std::thread::spawn({
        let (stop, tel) = (stop.clone(), shared.telemetry.clone());
        move || {
            if let Err(e) = poll_pointer(&stop, &tel) {
                tracing::warn!("pointer: {e}");
            }
        }
    });
    let backend = X11 {
        child,
        devices: devices.clone(),
        stop,
        poll: Some(poll),
        file,
        size: (r.w as u32, r.h as u32),
        t0,
        holes: vec![],
    };
    Ok(Session::new(cfg, shared, Box::new(backend), devices))
}

fn poll_pointer(stop: &AtomicBool, tel: &crate::common::TelemetryBuilder) -> Result<()> {
    let (c, n) = x11rb::connect(None).map_err(be)?;
    let root = c.setup().roots[n].root;
    const B: [(KeyButMask, Button); 3] = [
        (KeyButMask::BUTTON1, Button::Left),
        (KeyButMask::BUTTON2, Button::Middle),
        (KeyButMask::BUTTON3, Button::Right),
    ];
    let mut down = [false; 3];
    while !stop.load(Relaxed) {
        let p = c.query_pointer(root).map_err(be)?.reply().map_err(be)?;
        let (t, at) = (now_ns(), Vec2::new(p.root_x.into(), p.root_y.into()));
        tel.push(t, InputEvent::Move(at));
        for (i, (mask, b)) in B.into_iter().enumerate() {
            let is = p.mask.contains(mask);
            if is != down[i] {
                tel.push(
                    t,
                    if is {
                        InputEvent::Down(b, at)
                    } else {
                        InputEvent::Up(b)
                    },
                );
                down[i] = is;
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}

impl Backend for X11 {
    fn now_ns(&self) -> i64 {
        now_ns()
    }
    fn paused(&mut self, paused: bool) {
        let t = now_ns() - self.t0;
        match (paused, self.holes.last_mut()) {
            (true, l) if l.as_ref().is_none_or(|h| h.1.is_some()) => self.holes.push((t, None)),
            (false, Some((_, b @ None))) => *b = Some(t),
            _ => {}
        }
    }
    fn stop(&mut self, _end: Us) -> Result<BackendFiles> {
        self.stop.store(true, Relaxed);
        self.devices.camera.end();
        self.devices.mic.end();
        self.devices.system.end();
        if let Some(t) = self.poll.take() {
            let _ = t.join();
        }
        if let Some(mut i) = self.child.stdin.take() {
            let _ = std::io::Write::write_all(&mut i, b"q");
        }
        let status = self.child.wait()?;
        if !status.success() {
            return Err(be(format!("ffmpeg: {status}")));
        }
        if !self.holes.is_empty() {
            let cond: Vec<String> = self
                .holes
                .iter()
                .map(|(a, b)| {
                    let s = |v: i64| v as f64 / 1e9;
                    format!("between(t,{:.4},{:.4})", s(*a), b.map_or(1e9, s))
                })
                .collect();
            let tmp = self.file.with_extension("cut.mp4");
            let ok = Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-i"])
                .arg(&self.file)
                .args([
                    "-vf",
                    &format!("select='not({})',setpts=N/FRAME_RATE/TB", cond.join("+")),
                ])
                .args(["-c:v", "libx264", "-preset", "ultrafast", "-crf", "16"])
                .arg(&tmp)
                .status()?;
            if !ok.success() {
                return Err(be("ffmpeg não conseguiu retirar as pausas"));
            }
            std::fs::rename(&tmp, &self.file)?;
        }
        Ok(BackendFiles {
            screen: self.file.clone(),
            width: self.size.0,
            height: self.size.1,
            camera: None,
        })
    }
}
impl Drop for X11 {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub fn thumbnail(source: &Source, max_side: u32) -> Result<(u32, u32, Vec<u8>)> {
    let r = area(source)?;
    let (c, n) = x11rb::connect(None).map_err(be)?;
    let img = c
        .get_image(
            ImageFormat::Z_PIXMAP,
            c.setup().roots[n].root,
            r.x as i16,
            r.y as i16,
            r.w as u16,
            r.h as u16,
            !0,
        )
        .map_err(be)?
        .reply()
        .map_err(be)?;
    let (w, h) = (r.w as usize, r.h as usize);
    if img.data.len() < w * h * 4 {
        return Err(be("formato de tela não suportado"));
    }
    let k = (w.max(h) as f32 / max_side as f32).max(1.0);
    let (tw, th) = (((w as f32 / k) as usize).max(1), ((h as f32 / k) as usize).max(1));
    let mut out = Vec::with_capacity(tw * th * 4);
    for y in 0..th {
        for x in 0..tw {
            let i = ((y as f32 * k) as usize * w + (x as f32 * k) as usize) * 4;
            out.extend_from_slice(&[img.data[i + 2], img.data[i + 1], img.data[i], 255]);
        }
    }
    Ok((tw as u32, th as u32, out))
}
