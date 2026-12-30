//! The preview: a thread that plays and prepares each picture, and the interface, which takes it, has it drawn and shows
//! it.
//!
//! The graphics device is the one of the interface, and only its thread submits to it: `Gpu::submit` says why. Everything
//! goes through the same queue, so a picture is complete when the interface samples it: no fence and no copy to memory.

use super::engine::Engine;
use crate::said::said;
use egui::TextureId;
use egui_wgpu::RenderState;
use parking_lot::{Condvar, Mutex};
#[cfg(test)]
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_core::model::Project;
use takeo_core::scene::Frame;
use takeo_core::time::Us;
use takeo_engine::ProjectDir;
use takeo_render::Gpu;

/// The preview is never larger than this: beyond it only the fans notice.
const MAX: u32 = 2560;

#[derive(Default)]
struct Wanted {
    project: Option<Arc<Project>>,
    /// Where to, and which one it is.
    seek: Option<(Us, u64)>,
    playing: Option<bool>,
    size: Option<[u32; 2]>,
    redraw: bool,
    quit: bool,
}
impl Wanted {
    fn any(&self) -> bool {
        self.project.is_some()
            || self.seek.is_some()
            || self.playing.is_some()
            || self.size.is_some()
            || self.redraw
            || self.quit
    }
}
#[derive(Default)]
struct Out {
    /// Until the interface takes it there is no other: preparing that one would change what this one is drawn from.
    picture: Option<(wgpu::CommandBuffer, wgpu::Texture)>,
    frame: Option<Arc<Frame>>,
    position: Us,
    /// The last of the seeks that `position` knows of.
    sought: u64,
    playing: bool,
    error: Option<String>,
    warnings: Vec<String>,
    #[cfg(test)]
    drawn: u64,
}
struct Shared {
    want: Mutex<Wanted>,
    wake: Condvar,
    out: Mutex<Out>,
    /// How many things were asked for, and how many of them the last picture already has.
    #[cfg(test)]
    asked: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    answered: std::sync::atomic::AtomicU64,
}

/// What the preview says of itself at this moment.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Loading,
    Ready,
    Failed(String),
}

pub struct Preview {
    shared: Arc<Shared>,
    rs: RenderState,
    gpu: Gpu,
    /// On the screen, and what egui calls it.
    shown: Option<(wgpu::Texture, TextureId)>,
    size: [u32; 2],
    /// Where the person asked to go last, and how many times they did: it counts until the thread gets there.
    target: Us,
    seeks: u64,
    /// Same for play and pause.
    intent: Option<(bool, Instant)>,
}

impl Preview {
    pub fn new(
        rs: &RenderState,
        ctx: egui::Context,
        engine: Arc<dyn Engine>,
        dir: ProjectDir,
        p: Arc<Project>,
    ) -> Self {
        let shared = Arc::new(Shared {
            want: Mutex::new(Wanted::default()),
            wake: Condvar::new(),
            out: Mutex::new(Out::default()),
            #[cfg(test)]
            asked: Default::default(),
            #[cfg(test)]
            answered: Default::default(),
        });
        let gpu = Gpu {
            device: rs.device.clone(),
            queue: rs.queue.clone(),
        };
        let (s, its) = (shared.clone(), gpu.clone());
        let spawned = std::thread::Builder::new()
            .name("preview".into())
            .spawn(move || run(&s, &ctx, engine, its, dir, p));
        if let Err(e) = spawned {
            shared.out.lock().error = Some(said(&e));
        }
        Self {
            shared,
            rs: rs.clone(),
            gpu,
            shown: None,
            size: [0, 0],
            target: 0,
            seeks: 0,
            intent: None,
        }
    }

    fn want(&self, f: impl FnOnce(&mut Wanted)) {
        {
            let mut w = self.shared.want.lock();
            f(&mut w);
            #[cfg(test)]
            self.shared.asked.fetch_add(1, Relaxed);
        }
        self.shared.wake.notify_one();
    }
    pub fn set_project(&self, p: Arc<Project>) {
        self.want(|w| w.project = Some(p))
    }
    pub fn set_playing(&mut self, on: bool) {
        self.intent = Some((on, Instant::now()));
        self.want(|w| w.playing = Some(on))
    }
    pub fn seek(&mut self, t: Us) {
        self.target = t;
        self.seeks += 1;
        self.want(|w| w.seek = Some((t, self.seeks)))
    }
    /// Size of the pane in physical pixels.
    pub fn resize(&mut self, px: [u32; 2]) {
        let k = (MAX as f32 / px[0].max(px[1]).max(1) as f32).min(1.0);
        let px = px.map(|v| ((v as f32 * k).round() as u32).max(2));
        if px != self.size {
            self.size = px;
            self.want(|w| w.size = Some(px));
        }
    }
    /// Reads what the thread published, and takes its picture. Call once per pass.
    pub fn poll(&mut self) -> Now {
        self.take();
        #[cfg(test)]
        let drawn = self.shared.out.lock().drawn;
        #[cfg(test)]
        let late = {
            let _want = self.shared.want.lock();
            self.shared.asked.load(Relaxed) != self.shared.answered.load(Relaxed)
        };
        let (status, position, playing, frame) = {
            let o = self.shared.out.lock();
            let status = match (&o.error, &self.shown) {
                (Some(e), _) => Status::Failed(e.clone()),
                (None, Some(_)) => Status::Ready,
                (None, None) => Status::Loading,
            };
            // Until the thread answers, what was asked for is the truth: the needle must not jump back.
            let position = if o.sought == self.seeks {
                o.position
            } else {
                self.target
            };
            (status, position, o.playing, o.frame.clone())
        };
        const PATIENCE: Duration = Duration::from_millis(700);
        if let Some((on, at)) = self.intent {
            if on == playing || at.elapsed() > PATIENCE {
                self.intent = None;
            }
        }
        Now {
            status,
            position,
            playing: self.intent.map_or(playing, |i| i.0),
            frame,
            #[cfg(test)]
            drawn,
            #[cfg(test)]
            late,
        }
    }
    pub fn warnings(&self) -> Vec<String> {
        self.shared.out.lock().warnings.clone()
    }
    fn take(&mut self) {
        let texture = {
            // The thread falls asleep with this lock: it cannot miss that its picture was taken.
            let _want = self.shared.want.lock();
            let mut o = self.shared.out.lock();
            let Some((commands, texture)) = o.picture.take() else {
                return;
            };
            if let Err(e) = self.gpu.submit(commands) {
                o.error = Some(said(&e));
            }
            texture
        };
        self.shared.wake.notify_one();
        let id = match &self.shown {
            Some((t, id)) if *t == texture => *id,
            old => {
                let (view, filter) = (texture.create_view(&Default::default()), wgpu::FilterMode::Linear);
                let mut r = self.rs.renderer.write();
                match old {
                    Some((_, id)) => {
                        r.update_egui_texture_from_wgpu_texture(&self.rs.device, &view, filter, *id);
                        *id
                    }
                    None => r.register_native_texture(&self.rs.device, &view, filter),
                }
            }
        };
        self.shown = Some((texture, id));
    }
    /// The picture that was taken last; `None` before the first.
    pub fn texture(&self) -> Option<TextureId> {
        self.shown.as_ref().map(|s| s.1)
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.want(|w| w.quit = true);
        if let Some((_, id)) = &self.shown {
            self.rs.renderer.write().free_texture(id);
        }
    }
}
#[derive(Debug, Clone)]
pub struct Now {
    pub status: Status,
    pub position: Us,
    pub playing: bool,
    /// Description of the newest picture, to know what is where on it.
    pub frame: Option<Arc<Frame>>,
    #[cfg(test)]
    pub drawn: u64,
    /// Something was asked for that is not in the picture yet.
    #[cfg(test)]
    pub late: bool,
}

fn run(s: &Shared, ctx: &egui::Context, engine: Arc<dyn Engine>, gpu: Gpu, dir: ProjectDir, p: Arc<Project>) {
    let repaint = || ctx.request_repaint_of(egui::ViewportId::ROOT);
    let mut play = match engine.playback(gpu, &dir, p) {
        Ok(p) => p,
        Err(e) => {
            tracing::error!("preview: {e:#}");
            s.out.lock().error = Some(said(&e));
            repaint();
            return;
        }
    };
    let mut size = [0, 0];
    let mut changed = Instant::now();
    // Something changed since the last picture.
    let mut due = false;
    let mut sought = 0;
    loop {
        let playing = play.playing();
        #[cfg(test)]
        let asked_so_far;
        let (want, waits) = {
            let mut w = s.want.lock();
            // Nobody took the last picture, as when the window is hidden. What is asked still counts: without the pause
            // the sound would go into a recording.
            let waits = || s.out.lock().picture.is_some();
            if !w.any() && (waits() || !playing && !due) {
                // A frame that arrives late shows up quickly; an idle editor costs next to nothing.
                let nap = if changed.elapsed() < Duration::from_secs(3) {
                    Duration::from_millis(12)
                } else {
                    Duration::from_millis(500)
                };
                s.wake.wait_for(&mut w, nap);
            }
            #[cfg(test)]
            {
                asked_so_far = s.asked.load(Relaxed);
            }
            (std::mem::take(&mut *w), waits())
        };
        if want.quit {
            return;
        }
        let asked = want.any();
        if asked {
            changed = Instant::now();
        }
        if let Some(p) = want.project {
            play.set_project(p);
        }
        if let Some(z) = want.size {
            size = z;
            play.set_size(z[0], z[1]);
        }
        if let Some((t, n)) = want.seek {
            play.seek(t);
            sought = n;
        }
        match want.playing {
            Some(true) => play.play(),
            Some(false) => play.pause(),
            None => {}
        }
        let playing = play.playing();
        due |= size != [0, 0] && (asked || playing || play.needs_repaint());
        if waits || !due {
            #[cfg(test)]
            if !due {
                s.answered.store(asked_so_far, Relaxed);
            }
            let mut o = s.out.lock();
            if o.playing != playing {
                o.playing = playing;
                o.position = play.position();
                o.sought = sought;
                drop(o);
                repaint();
            }
            continue;
        }
        due = false;
        let started = Instant::now();
        let position = play.position();
        match play.draw() {
            Ok((frame, commands, texture)) => {
                let picture = (commands, texture.clone());
                let mut o = s.out.lock();
                o.picture = Some(picture);
                o.frame = Some(Arc::new(frame));
                o.position = position;
                o.sought = sought;
                o.playing = playing;
                o.error = None;
                o.warnings = play.warnings();
                #[cfg(test)]
                {
                    o.drawn += 1;
                }
            }
            Err(e) => {
                tracing::error!("preview: {e:#}");
                let mut o = s.out.lock();
                o.error = Some(said(&e));
                o.position = position;
                o.sought = sought;
                o.playing = playing;
            }
        }
        #[cfg(test)]
        s.answered.store(asked_so_far, Relaxed);
        repaint();
        if playing {
            // Up to 60 pictures a second; more would only heat the machine.
            std::thread::sleep(Duration::from_micros(16_000).saturating_sub(started.elapsed()));
        }
    }
}
