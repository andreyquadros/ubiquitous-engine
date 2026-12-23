//! The preview: a thread that plays and draws on the interface's own graphics device, and hands over finished
//! pictures through three textures, so that neither side ever waits for the other.
//!
//! Every submission goes through the same queue, so a picture submitted by the thread before `latest` moves is
//! complete when the interface samples it: no fence and no copy to memory.

use super::engine::{Engine, Playback};
use crate::said::said;
use egui::TextureId;
use egui_wgpu::RenderState;
use parking_lot::{Condvar, Mutex};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_core::model::Project;
use takeo_core::scene::Frame;
use takeo_core::time::Us;
use takeo_engine::ProjectDir;
use takeo_render::Gpu;

const SLOTS: usize = 3;
/// The preview is never larger than this: beyond it only the fans notice.
const MAX: u32 = 2560;

struct Slot {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: [u32; 2],
    /// Changes when the texture does, so the interface registers it again.
    gen: u64,
}
#[derive(Default)]
struct Wanted {
    project: Option<Arc<Project>>,
    seek: Option<Us>,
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
    slots: [Option<Slot>; SLOTS],
    latest: usize,
    shown: usize,
    ready: bool,
    frame: Option<Arc<Frame>>,
    position: Us,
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
    ids: [Option<(TextureId, u64)>; SLOTS],
    size: [u32; 2],
    /// Where the person asked to go, until the thread gets there.
    target: Option<(Us, Instant)>,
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
        });
        let gpu = Gpu {
            device: rs.device.clone(),
            queue: rs.queue.clone(),
        };
        let s = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("preview".into())
            .spawn(move || run(&s, &ctx, engine, gpu, dir, p));
        if let Err(e) = spawned {
            shared.out.lock().error = Some(said(&e));
        }
        Self {
            shared,
            rs: rs.clone(),
            ids: [None; SLOTS],
            size: [0, 0],
            target: None,
            intent: None,
        }
    }

    fn want(&self, f: impl FnOnce(&mut Wanted)) {
        f(&mut self.shared.want.lock());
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
        self.target = Some((t, Instant::now()));
        self.want(|w| w.seek = Some(t))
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
    /// Reads what the thread published. Call once per pass.
    pub fn poll(&mut self) -> Now {
        #[cfg(test)]
        let drawn = self.shared.out.lock().drawn;
        let (status, position, playing, frame) = {
            let o = self.shared.out.lock();
            let status = match (&o.error, o.ready) {
                (Some(e), _) => Status::Failed(e.clone()),
                (None, true) => Status::Ready,
                (None, false) => Status::Loading,
            };
            (status, o.position, o.playing, o.frame.clone())
        };
        // Until the thread answers, what was asked for is the truth: the needle must not jump back.
        const PATIENCE: Duration = Duration::from_millis(700);
        if let Some((t, at)) = self.target {
            let arrived = if playing { position >= t } else { position == t };
            if arrived || at.elapsed() > PATIENCE {
                self.target = None;
            }
        }
        if let Some((on, at)) = self.intent {
            if on == playing || at.elapsed() > PATIENCE {
                self.intent = None;
            }
        }
        Now {
            status,
            position: self.target.map_or(position, |t| t.0),
            playing: self.intent.map_or(playing, |i| i.0),
            frame,
            #[cfg(test)]
            drawn,
        }
    }
    pub fn warnings(&self) -> Vec<String> {
        self.shared.out.lock().warnings.clone()
    }
    /// The newest finished picture; `None` before the first.
    pub fn texture(&mut self) -> Option<TextureId> {
        let mut o = self.shared.out.lock();
        if !o.ready {
            return None;
        }
        o.shown = o.latest;
        let i = o.shown;
        let slot = o.slots[i].as_ref()?;
        let (view, gen) = (slot.view.clone(), slot.gen);
        drop(o);
        let filter = wgpu::FilterMode::Linear;
        let mut r = self.rs.renderer.write();
        let id = match self.ids[i] {
            Some((id, g)) if g == gen => id,
            Some((id, _)) => {
                r.update_egui_texture_from_wgpu_texture(&self.rs.device, &view, filter, id);
                id
            }
            None => r.register_native_texture(&self.rs.device, &view, filter),
        };
        self.ids[i] = Some((id, gen));
        Some(id)
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.want(|w| w.quit = true);
        let mut r = self.rs.renderer.write();
        for (id, _) in self.ids.iter().flatten() {
            r.free_texture(id);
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
}

fn run(s: &Shared, ctx: &egui::Context, engine: Arc<dyn Engine>, gpu: Gpu, dir: ProjectDir, p: Arc<Project>) {
    let repaint = || ctx.request_repaint_of(egui::ViewportId::ROOT);
    let mut play = match engine.playback(gpu.clone(), &dir, p) {
        Ok(p) => p,
        Err(e) => {
            tracing::error!("preview: {e:#}");
            s.out.lock().error = Some(said(&e));
            repaint();
            return;
        }
    };
    let mut gen = 0;
    let mut size = [0, 0];
    let mut changed = Instant::now();
    loop {
        let playing = play.playing();
        let want = {
            let mut w = s.want.lock();
            if !w.any() && !playing {
                // A frame that arrives late shows up quickly; an idle editor costs next to nothing.
                let nap = if changed.elapsed() < Duration::from_secs(3) {
                    Duration::from_millis(12)
                } else {
                    Duration::from_millis(500)
                };
                s.wake.wait_for(&mut w, nap);
            }
            std::mem::take(&mut *w)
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
        if let Some(t) = want.seek {
            play.seek(t);
        }
        match want.playing {
            Some(true) => play.play(),
            Some(false) => play.pause(),
            None => {}
        }
        let playing = play.playing();
        if size == [0, 0] || !(asked || playing || play.needs_repaint()) {
            let mut o = s.out.lock();
            if o.playing != playing {
                o.playing = playing;
                o.position = play.position();
                drop(o);
                repaint();
            }
            continue;
        }
        let started = Instant::now();
        let position = play.position();
        match draw(&mut *play, &gpu, s, &mut gen) {
            Ok(frame) => {
                let mut o = s.out.lock();
                o.frame = Some(Arc::new(frame));
                o.position = position;
                o.playing = playing;
                o.ready = true;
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
                o.playing = playing;
            }
        }
        repaint();
        if playing {
            // Up to 60 pictures a second; more would only heat the machine.
            std::thread::sleep(Duration::from_micros(16_000).saturating_sub(started.elapsed()));
        }
    }
}

fn draw(play: &mut dyn Playback, gpu: &Gpu, s: &Shared, gen: &mut u64) -> anyhow::Result<Frame> {
    let (frame, texture) = play.draw()?;
    let size = [texture.width(), texture.height()];
    let (i, old) = {
        let mut o = s.out.lock();
        let i = (0..SLOTS).find(|i| *i != o.latest && *i != o.shown).unwrap_or(0);
        (i, o.slots[i].take())
    };
    let slot = match old {
        Some(o) if o.size == size => o,
        _ => {
            *gen += 1;
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("preview"),
                size: texture.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            Slot {
                view: texture.create_view(&Default::default()),
                texture,
                size,
                gen: *gen,
            }
        }
    };
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_texture(
        texture.as_image_copy(),
        slot.texture.as_image_copy(),
        texture.size(),
    );
    gpu.queue.submit([enc.finish()]);
    let mut o = s.out.lock();
    o.slots[i] = Some(slot);
    o.latest = i;
    Ok(frame)
}
