//! The whole editor in a window that is not shown, over a stand-in for the engine: real descriptions of the frames,
//! simple pictures.

use super::desk::*;
use super::engine::{Engine, Export, Playback, Result};
use super::*;
use crate::app::Shell;
use crate::i18n::{self, Lang};
use crate::settings::Settings;
use egui::{pos2, Pos2};
use egui_kittest::{kittest::Queryable, Harness};
use parking_lot::{Mutex, MutexGuard};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use takeo_ai::{AssistantReply, ChatMessage};
use takeo_core::autoedit::AutoEditReport;
use takeo_core::geom::Rect as R;
use takeo_core::motion::MotionScene;
use takeo_core::scene::{Frame as Shot, SceneContext};
use takeo_core::telemetry::Telemetry;
use takeo_core::time::MS;
use takeo_engine::{AutoOutcome, ExportProgress, Stage};

/// The language is global, and so is the graphics card.
static ONE: Mutex<()> = Mutex::new(());

// ------------------------------------------------------------------------------------------ stand-in

#[derive(Default)]
struct Fake {
    saved: Mutex<Vec<Project>>,
    /// Held while a test looks at something in progress.
    hold: Arc<AtomicBool>,
    fail_save: AtomicBool,
    no_preview: bool,
    reply: Mutex<AssistantReply>,
}
struct FakePlayback {
    gpu: takeo_render::Gpu,
    p: Arc<Project>,
    ctx: SceneContext,
    size: (u32, u32),
    at: Us,
    since: Option<Instant>,
    texture: Option<wgpu::Texture>,
}
impl FakePlayback {
    fn now(&self) -> Us {
        let run = self.since.map_or(0, |s| s.elapsed().as_micros() as Us);
        (self.at + run).min(self.ctx.duration())
    }
}
impl Playback for FakePlayback {
    fn set_project(&mut self, p: Arc<Project>) {
        self.ctx = SceneContext::new(p.clone(), &takeo_core::demo::telemetry());
        self.p = p;
    }
    fn play(&mut self) {
        self.since = Some(Instant::now());
    }
    fn pause(&mut self) {
        self.at = self.now();
        self.since = None;
    }
    fn playing(&self) -> bool {
        self.since.is_some() && self.now() < self.ctx.duration()
    }
    fn seek(&mut self, t: Us) {
        self.at = t;
        self.since = self.since.map(|_| Instant::now());
    }
    fn position(&self) -> Us {
        self.now()
    }
    fn set_size(&mut self, w: u32, h: u32) {
        self.size = (w, h);
    }
    fn needs_repaint(&self) -> bool {
        false
    }
    fn draw(&mut self) -> Result<(Shot, &wgpu::Texture)> {
        let t = self.now();
        let (w, h) = self.size;
        let frame = self.ctx.frame(t, w, h, true);
        let take = self
            .ctx
            .map
            .at(t)
            .and_then(|s| s.take.clone())
            .and_then(|t| self.p.take(&t).cloned());
        let places = geometry::Places::of(&frame, take.as_ref());
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        self.gpu.queue.write_texture(
            texture.as_image_copy(),
            &picture(&places, w, h),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: None,
            },
            size,
        );
        Ok((frame, self.texture.insert(texture)))
    }
}
/// A made-up program on a gradient, and a person in the camera.
fn picture(p: &geometry::Places, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let q = takeo_core::geom::Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let k = (q.x / w as f32 + q.y / h as f32) / 2.0;
            let mut c = [60.0 + 90.0 * k, 60.0 + 30.0 * k, 190.0 - 40.0 * k];
            if let Some(s) = p.screen.filter(|s| s.contains(q)) {
                let u = geometry_unit(s, q);
                c = if u.1 < 0.07 {
                    [226.0, 229.0, 240.0]
                } else if u.0 < 0.18 {
                    let row = ((u.1 - 0.1) / 0.06) as i32;
                    let inside = ((u.1 - 0.1) / 0.06).fract() > 0.45 && (0.02..0.14).contains(&u.0);
                    if inside && row == 2 {
                        [90.0, 104.0, 232.0]
                    } else if inside && (0..9).contains(&row) {
                        [196.0, 201.0, 220.0]
                    } else {
                        [240.0, 242.0, 249.0]
                    }
                } else {
                    let col = ((u.0 - 0.24) / 0.08) as i32;
                    let bar = ((u.0 - 0.24) / 0.08).fract() < 0.6 && (0..8).contains(&col);
                    let top = 0.8 - [0.2, 0.32, 0.27, 0.42, 0.38, 0.5, 0.47, 0.58][col.clamp(0, 7) as usize];
                    if bar && u.0 > 0.24 && (top..0.8).contains(&u.1) {
                        [90.0, 104.0, 232.0]
                    } else {
                        [255.0, 255.0, 255.0]
                    }
                };
            }
            if let Some(s) = p.camera.filter(|s| s.contains(q)) {
                let u = geometry_unit(s, q);
                let (dx, dy) = (u.0 - 0.5, u.1 - 0.5);
                if dx * dx + dy * dy < 0.25 || s.w > w as f32 * 0.6 {
                    let head = dx * dx + (dy + 0.08) * (dy + 0.08) < 0.035;
                    let body = dx * dx * 1.2 + (dy - 0.42) * (dy - 0.42) < 0.09;
                    c = if head {
                        [214.0, 160.0, 130.0]
                    } else if body {
                        [52.0, 72.0, 96.0]
                    } else {
                        [222.0, 208.0, 190.0]
                    };
                }
            }
            out.extend([c[0] as u8, c[1] as u8, c[2] as u8, 255]);
        }
    }
    out
}
fn geometry_unit(r: R, p: takeo_core::geom::Vec2) -> (f32, f32) {
    ((p.x - r.x) / r.w, (p.y - r.y) / r.h)
}

struct FakeExport {
    began: Instant,
    out: PathBuf,
    hold: Arc<AtomicBool>,
}
impl Export for FakeExport {
    fn progress(&self) -> ExportProgress {
        ExportProgress {
            frames: 1240,
            total: 2700,
            speed: 143.0,
            encoder: "VideoToolbox".into(),
            done: (!self.hold.load(Relaxed) && self.began.elapsed() > Duration::from_millis(30))
                .then(|| Ok(self.out.clone())),
        }
    }
    fn cancel(&self) {
        self.hold.store(false, Relaxed);
    }
}
impl Engine for Fake {
    fn playback(&self, gpu: takeo_render::Gpu, _: &ProjectDir, p: Arc<Project>) -> Result<Box<dyn Playback>> {
        if self.no_preview {
            anyhow::bail!("Falta o arquivo da gravação: gravacao/tela.mp4");
        }
        Ok(Box::new(FakePlayback {
            gpu,
            ctx: SceneContext::new(p.clone(), &takeo_core::demo::telemetry()),
            p,
            size: (64, 36),
            at: 0,
            since: None,
            texture: None,
        }))
    }
    fn waveform(&self, _: &ProjectDir, _: &str, per_second: u32) -> Result<Vec<f32>> {
        // Phrases of a couple of seconds with syllables inside.
        Ok((0..60 * per_second)
            .map(|i| {
                let t = i as f32 / per_second as f32;
                let phrase = (t * 1.9).sin().max(0.0).sqrt();
                let syllable = 0.45 + 0.55 * (t * 23.0).sin().abs();
                (phrase * syllable * 0.85).max(0.02)
            })
            .collect())
    }
    fn save(&self, _: &ProjectDir, p: &Project) -> Result<()> {
        if self.fail_save.load(Relaxed) {
            anyhow::bail!("Sem espaço no disco");
        }
        self.saved.lock().push(p.clone());
        Ok(())
    }
    fn import(&self, _: &ProjectDir, f: &Path) -> Result<String> {
        Ok(format!("media/{}", f.file_name().unwrap().to_string_lossy()))
    }
    fn import_video(&self, _: &ProjectDir, _: &Path) -> Result<Take> {
        Ok(Take {
            id: "new".into(),
            duration: 5 * SEC,
            width: 1280,
            height: 720,
            ..Default::default()
        })
    }
    fn telemetry(&self, _: &ProjectDir, path: &str) -> Result<Telemetry> {
        let t = takeo_core::demo::telemetry();
        let p = takeo_core::demo::project();
        let take = p.takes.iter().find(|t| t.telemetry.as_deref() == Some(path));
        take.and_then(|k| t.get(&k.id))
            .map(|t| (**t).clone())
            .ok_or_else(|| anyhow::anyhow!("no telemetry"))
    }
    fn auto_edit(
        &self,
        _: &ProjectDir,
        p: &Project,
        _: &AutoRequest,
        progress: &mut dyn FnMut(Stage, f32),
        cancel: &AtomicBool,
    ) -> Result<AutoOutcome> {
        progress(Stage::Analyzing, 1.0);
        progress(Stage::Editing, 0.62);
        while self.hold.load(Relaxed) && !cancel.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(3));
        }
        let mut project = p.clone();
        project.name = "Editado".into();
        Ok(AutoOutcome {
            project,
            report: AutoEditReport {
                original: 194 * SEC,
                edited: 127 * SEC,
                silences_cut: 31,
                fillers_cut: 12,
                retakes_cut: 1,
                sped_up: 3,
                zooms: 9,
                warnings: vec![],
            },
            warnings: vec![
                "Não foi possível falar com a OpenAI, então títulos e capítulos ficaram de fora.".into(),
            ],
        })
    }
    fn export(&self, _: &ProjectDir, _: Arc<Project>, _: &ExportSettings, out: &Path) -> Result<Box<dyn Export>> {
        Ok(Box::new(FakeExport {
            began: Instant::now(),
            out: out.into(),
            hold: self.hold.clone(),
        }))
    }
    fn chat(&self, _: AiConfig, _: &Project, _: &[ChatMessage], _: Us, _: &AtomicBool) -> Result<AssistantReply> {
        Ok(self.reply.lock().clone())
    }
    fn metadata(&self, _: AiConfig, _: &Project, _: &AtomicBool) -> Result<Metadata> {
        Ok(Metadata {
            title: "Painel de vendas em dois minutos".into(),
            ..Default::default()
        })
    }
    fn translate(&self, _: AiConfig, cues: &[TextCue], _: &str, _: &AtomicBool) -> Result<Vec<TextCue>> {
        Ok(cues.to_vec())
    }
    fn motion(&self, _: AiConfig, _: &str, _: f32, _: &AtomicBool) -> Result<MotionScene> {
        Ok(MotionScene::default())
    }
}

// --------------------------------------------------------------------------------------------- bench

struct Bench {
    e: Editor,
    shell: Shell,
    went: Option<Go>,
}
impl eframe::App for Bench {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.e.logic(ctx, &mut self.shell);
    }
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if let Some(g) = self.e.ui(ui, frame, &mut self.shell) {
            self.went = Some(g);
        }
    }
}
struct Rig {
    h: Harness<'static, Bench>,
    fake: Arc<Fake>,
    _one: MutexGuard<'static, ()>,
}
fn rig_with(lang: Lang, size: (f32, f32), ppp: f32, p: Project, fake: Fake, ai: bool) -> Rig {
    let one = ONE.lock();
    i18n::set(lang);
    let fake = Arc::new(fake);
    let engine = fake.clone();
    let h = Harness::builder()
        .with_size(vec2(size.0, size.1))
        .with_pixels_per_point(ppp)
        .with_max_steps(40)
        .wgpu()
        .build_eframe(move |cc| {
            crate::theme::install(&cc.egui_ctx);
            let gpu = cc.wgpu_render_state.clone().expect("wgpu");
            let mut shell = Shell {
                settings: Settings::default(),
                gpu,
                keys: Default::default(),
            };
            if ai {
                shell.settings.ai.enabled = true;
                shell.keys.insert(shell.settings.ai.provider, "k".into());
            }
            let dir = ProjectDir { dir: "/none".into() };
            let mut e = Editor::open_with(&cc.egui_ctx, &shell.gpu, engine, dir, p, None);
            fn none(rx: Option<PathBuf>) -> Receiver<Option<PathBuf>> {
                let (tx, r) = std::sync::mpsc::channel();
                tx.send(rx).unwrap();
                r
            }
            e.dialogs = Dialogs {
                open: |_, _, _, ext| none(Some(format!("/x/file.{}", ext[0]).into())),
                save: |_, _, _, name, ext| none(Some(format!("/x/{name}.{ext}").into())),
                reveal: |_| Ok(()),
                remember: |_| Ok(()),
            };
            Bench { e, shell, went: None }
        });
    let mut r = Rig { h, fake, _one: one };
    r.settle();
    r
}
fn rig() -> Rig {
    rig_with(
        Lang::PtBr,
        (1440.0, 900.0),
        1.0,
        takeo_core::demo::project(),
        Fake::default(),
        false,
    )
}
impl Rig {
    fn d(&mut self) -> &mut Desk {
        &mut self.h.state_mut().e.desk
    }
    fn p(&self) -> &Project {
        self.h.state().e.desk.p()
    }
    /// Until the preview shows what was asked, and nothing moves on the screen.
    fn settle(&mut self) {
        let end = Instant::now() + Duration::from_secs(8);
        let mut calm = 0;
        while calm < 4 && Instant::now() < end {
            self.h.run_steps(2);
            std::thread::sleep(Duration::from_millis(12));
            let now = self.h.state_mut().e.preview.poll();
            let still = match now.status {
                preview::Status::Loading => false,
                preview::Status::Failed(_) => true,
                preview::Status::Ready => {
                    now.frame.is_some_and(|f| {
                        let e = &self.h.state().e;
                        now.playing || (f.t - e.desk.playhead).abs() < 2 && now.position == e.desk.playhead
                    })
                }
            };
            calm = if still { calm + 1 } else { 0 };
        }
        assert!(calm >= 4, "the preview did not settle");
    }
    fn at(&mut self, t: Us) {
        self.d().go(t);
        self.settle();
    }
    fn key(&mut self, m: Modifiers, k: Key) {
        self.h.key_press_modifiers(m, k);
        self.settle();
    }
    fn click(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.settle();
    }
    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.h.drag_at(from);
        self.h.run_steps(2);
        for k in [0.3, 0.7, 1.0] {
            self.h.hover_at(from + (to - from) * k);
            self.h.run_steps(2);
        }
        self.h.drop_at(to);
        self.settle();
    }
    /// Saved where `TAKEO_SHOTS` says, to be looked at.
    fn shot(&mut self, name: &str) {
        let image = self.h.render().expect("render");
        if let Ok(dir) = std::env::var("TAKEO_SHOTS") {
            image.save(Path::new(&dir).join(format!("{name}.png"))).unwrap();
        }
    }
    fn item(&self, starts: &str) -> egui::Rect {
        let all: Vec<_> = self
            .h
            .get_all_by_role(egui::accesskit::Role::ListItem)
            .filter(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(starts)))
            .map(|n| n.rect())
            .collect();
        assert!(!all.is_empty(), "no item {starts:?}");
        all[0]
    }
}

// -------------------------------------------------------------------------------------------- shots

#[test]
fn every_screen_can_be_drawn() {
    for (lang, tag) in [(Lang::PtBr, "pt"), (Lang::En, "en")] {
        let mut r = rig_with(
            lang,
            (1440.0, 900.0),
            1.0,
            takeo_core::demo::project(),
            Fake::default(),
            false,
        );
        r.at(12 * SEC);
        r.shot(&format!("main-{tag}"));
        for tab in [
            Tab::Zoom,
            Tab::Camera,
            Tab::Pointer,
            Tab::Captions,
            Tab::Elements,
            Tab::Sound,
            Tab::Brand,
            Tab::Publish,
        ] {
            r.d().tab = tab;
            r.settle();
            r.shot(&format!("tab-{tab:?}-{tag}"));
        }
    }
}
