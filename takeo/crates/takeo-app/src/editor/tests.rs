//! The whole editor in a window that is not shown, over a stand-in for the engine: real descriptions of the frames,
//! simple pictures.

use super::desk::*;
use super::engine::{Engine, Export, Playback, Result};
use super::*;
use crate::app::{App, Screen, Shell};
use crate::fake::{speak, until};
use crate::i18n::Lang;
use crate::settings::Settings;
use egui::{pos2, Pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use parking_lot::{Mutex, MutexGuard};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use takeo_ai::{AssistantReply, ChatMessage};
use takeo_core::autoedit::{AutoEditOptions, AutoEditReport};
use takeo_core::geom::Rect as R;
use takeo_core::motion::MotionScene;
use takeo_core::scene::{Frame as Shot, SceneContext};
use takeo_core::telemetry::Telemetry;
use takeo_core::time::TimeRange;
use takeo_engine::{AutoOutcome, CameraMoments, ExportProgress, Stage};

mod camera;
mod highlight;

// ------------------------------------------------------------------------------------------ stand-in

#[derive(Default)]
struct Fake {
    saved: Mutex<Vec<Project>>,
    /// Held while a test looks at something in progress.
    hold: Arc<AtomicBool>,
    /// The same, for the assistant, for a video being copied in and for an export that begins.
    think: AtomicBool,
    copy: AtomicBool,
    begin: AtomicBool,
    /// The same, for what looks for the person in the camera.
    search: AtomicBool,
    /// What it finds, and in which recordings it looked.
    faces: Mutex<Vec<FaceAt>>,
    looked: Mutex<Vec<Id>>,
    /// The recording that each automatic edit was limited to.
    only: Mutex<Vec<Option<String>>>,
    fail_save: AtomicBool,
    no_preview: bool,
    /// The preview is playing, whoever looks at it.
    sounds: Arc<AtomicBool>,
    reply: Mutex<AssistantReply>,
    /// The conversation each time something was asked.
    asked: Mutex<Vec<Vec<ChatMessage>>>,
}
const MUTED: &str = "O microfone não captou nenhum som em “Gravação 2”: ele podia estar mudo.";
fn wait(held: &AtomicBool) {
    while held.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(3));
    }
}
struct FakePlayback {
    gpu: takeo_render::Gpu,
    p: Arc<Project>,
    ctx: SceneContext,
    size: (u32, u32),
    at: Us,
    since: Option<Instant>,
    sounds: Arc<AtomicBool>,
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
        self.sounds.store(true, Relaxed);
    }
    fn pause(&mut self) {
        self.at = self.now();
        self.since = None;
        self.sounds.store(false, Relaxed);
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
    fn draw(&mut self) -> Result<(Shot, wgpu::CommandBuffer, &wgpu::Texture)> {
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
            usage: wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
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
        let commands = self.gpu.device.create_command_encoder(&Default::default());
        Ok((frame, commands.finish(), self.texture.insert(texture)))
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
            preparing: None,
            warnings: vec![],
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
            sounds: self.sounds.clone(),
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
    fn keep(&self, file: &Path) -> Result<PathBuf> {
        Ok(Path::new("/kept").join(file.file_name().unwrap()))
    }
    fn import_video(&self, _: &ProjectDir, _: &Path) -> Result<Take> {
        wait(&self.copy);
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
        let p = demo();
        let take = p.takes.iter().find(|t| t.telemetry.as_deref() == Some(path));
        take.and_then(|k| t.get(&k.id))
            .map(|t| (**t).clone())
            .ok_or_else(|| anyhow::anyhow!("no telemetry"))
    }
    fn auto_edit(
        &self,
        _: &ProjectDir,
        p: &Project,
        req: &AutoRequest,
        progress: &mut dyn FnMut(Stage, f32),
        cancel: &AtomicBool,
    ) -> Result<AutoOutcome> {
        self.only.lock().push(req.only.clone());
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
                camera: 4,
                highlights: 5,
                warnings: vec![MUTED.into()],
            },
            summary: "Dei um título a cada parte e destaquei o botão de exportar.".into(),
            warnings: vec![
                MUTED.into(),
                "Não foi possível falar com a OpenAI, então títulos e capítulos ficaram de fora.".into(),
            ],
        })
    }
    fn find_faces(
        &self,
        _: &ProjectDir,
        take: &Take,
        progress: &mut dyn FnMut(f32),
        cancel: &AtomicBool,
    ) -> Result<Vec<FaceAt>> {
        self.looked.lock().push(take.id.clone());
        progress(0.4);
        while self.search.load(Relaxed) && !cancel.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(3));
        }
        Ok(self.faces.lock().clone())
    }
    fn camera_moments(
        &self,
        _: &ProjectDir,
        p: &Project,
        options: &AutoEditOptions,
        progress: &mut dyn FnMut(f32),
        cancel: &AtomicBool,
    ) -> Result<CameraMoments> {
        progress(0.7);
        while self.search.load(Relaxed) && !cancel.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(3));
        }
        assert!(options.camera_layouts && options.talk_full, "it was asked for");
        // The longer the mouse has to be still, the fewer there are.
        let count = (30 * SEC - options.talk_after) / (7 * SEC);
        let take = &p.takes[0].id;
        let span = |from, to, layout| CameraSpan {
            id: new_id("cam"),
            span: Span::take(take, from * SEC, to * SEC),
            layout,
            origin: Origin::Auto,
        };
        // It also steps aside of a click.
        let corner = Corner::TopLeft;
        Ok(CameraMoments {
            spans: (0..count)
                .map(|n| span(4 + 9 * n, 9 + 9 * n, CameraLayout::Full))
                .chain([span(0, 3, CameraLayout::Corner { corner })])
                .collect(),
            faces: match p.camera.center_face {
                true => HashMap::from([(take.clone(), self.faces.lock().clone())]),
                false => HashMap::new(),
            },
        })
    }
    fn export(
        &self,
        _: &ProjectDir,
        _: Arc<Project>,
        _: &ExportSettings,
        out: &Path,
    ) -> Result<Box<dyn Export>> {
        wait(&self.begin);
        Ok(Box::new(FakeExport {
            began: Instant::now(),
            out: out.into(),
            hold: self.hold.clone(),
        }))
    }
    fn chat(
        &self,
        _: AiConfig,
        _: &Project,
        history: &[ChatMessage],
        _: Us,
        cancel: &AtomicBool,
    ) -> Result<AssistantReply> {
        self.asked.lock().push(history.to_vec());
        while (self.hold.load(Relaxed) || self.think.load(Relaxed)) && !cancel.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(3));
        }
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

/// The demonstration of the core with a presentation in full screen.
fn demo() -> Project {
    let mut p = takeo_core::demo::project();
    let map = takeo_core::timeline::TimelineMap::new(&p);
    let at = TimeRange::new(18 * SEC, 23 * SEC);
    p.full_spans.push(FullSpan {
        id: "slides".into(),
        span: super::desk::respan(&map, &Span::timeline(at.start, at.end), at),
        camera: true,
        origin: Origin::Manual,
    });
    p
}

struct Bench {
    e: Editor,
    shell: Shell,
    went: Option<Go>,
    /// The settings are on the screen, in place of the editor.
    settings: bool,
}
impl eframe::App for Bench {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.e.logic(ctx, &mut self.shell);
    }
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if self.settings {
            return;
        }
        if let Some(g) = self.e.ui(ui, frame, &mut self.shell) {
            self.went = Some(g);
        }
    }
}
struct Rig {
    patience: Duration,
    /// Rounds without news before the picture counts as finished: real files take a while to answer.
    calm: u32,
    h: Harness<'static, Bench>,
    fake: Arc<Fake>,
    _one: MutexGuard<'static, ()>,
}
fn rig_with(lang: Lang, size: (f32, f32), ppp: f32, p: Project, fake: Fake, ai: bool) -> Rig {
    let fake = Arc::new(fake);
    let dir = ProjectDir { dir: "/none".into() };
    rig_on(lang, size, ppp, (dir, p, None), fake.clone(), fake, ai)
}
fn rig_on(
    lang: Lang,
    size: (f32, f32),
    ppp: f32,
    (dir, p, auto): (ProjectDir, Project, Option<AutoRequest>),
    engine: Arc<dyn Engine>,
    fake: Arc<Fake>,
    ai: bool,
) -> Rig {
    // One test at a time: the language is global, and so is the graphics card.
    let one = speak(lang);
    let auto_runs = auto.is_some();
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
            let mut e = Editor::open_with(&cc.egui_ctx, &shell.gpu, engine, dir, p, auto);
            e.dialogs = answers();
            Bench {
                e,
                shell,
                went: None,
                settings: false,
            }
        });
    let mut r = Rig {
        h,
        fake,
        patience: Duration::from_secs(if auto_runs { 240 } else { 8 }),
        calm: if auto_runs { 80 } else { 4 },
        _one: one,
    };
    r.settle();
    r
}
/// Windows of the system where a file was chosen at once.
fn answers() -> Dialogs {
    fn chosen(file: String) -> Receiver<Option<PathBuf>> {
        let (tx, r) = std::sync::mpsc::channel();
        tx.send(Some(file.into())).unwrap();
        r
    }
    Dialogs {
        open: |_, _, _, ext| chosen(format!("/x/file.{}", ext[0])),
        save: |_, _, _, name, ext| chosen(format!("/x/{name}.{ext}")),
        reveal: |_| Ok(()),
    }
}
fn rig() -> Rig {
    rig_with(Lang::PtBr, (1440.0, 900.0), 1.0, demo(), Fake::default(), false)
}
impl Rig {
    /// To the settings and back.
    fn settings(&mut self) {
        for on in [true, false] {
            self.h.state_mut().settings = on;
            self.h.run_steps(3);
        }
    }
    fn d(&mut self) -> &mut Desk {
        &mut self.h.state_mut().e.desk
    }
    fn p(&self) -> &Project {
        self.h.state().e.desk.p()
    }
    /// Until the preview shows what was asked, and nothing moves on the screen.
    fn settle(&mut self) {
        let end = Instant::now() + self.patience;
        let (mut calm, mut drawn) = (0, 0);
        while calm < self.calm && Instant::now() < end {
            self.h.run_steps(2);
            std::thread::sleep(Duration::from_millis(12));
            let now = self.h.state_mut().e.preview.poll();
            let still = match now.status {
                preview::Status::Loading => false,
                preview::Status::Failed(_) => true,
                preview::Status::Ready => {
                    let there = now.position == self.h.state().e.desk.playhead;
                    let still = now.playing || !now.late && now.drawn == drawn && there;
                    drawn = now.drawn;
                    still
                }
            };
            calm = if still { calm + 1 } else { 0 };
        }
        assert!(calm >= self.calm, "the preview did not settle");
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
    fn export_now(&mut self) {
        let label = format!("{}  {}", ic::EXPORT, t(K::Export));
        let all: Vec<_> = self.h.get_all_by_label(&label).collect();
        all[all.len() - 1].click();
        drop(all);
        self.settle();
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

/// One picture of every screen. What they look like is judged by people; that they all draw, with every control
/// named for screen readers and nothing moving by itself, is judged here.
#[test]
fn every_page_can_be_drawn() {
    for (lang, tag, size, ppp) in [
        (Lang::PtBr, "pt", (1440.0, 900.0), 1.0),
        (Lang::En, "en-small", (960.0, 600.0), 1.0),
        (Lang::En, "en-2x", (1200.0, 760.0), 2.0),
    ] {
        let demo = demo();
        let mut r = rig_with(lang, size, ppp, demo, Fake::default(), false);
        r.at(12 * SEC);
        r.shot(&format!("main-{tag}"));
        for tab in TABS {
            r.d().tab = tab;
            r.settle();
            r.shot(&format!("tab-{tab:?}-{tag}"));
        }
    }
}
const TABS: [Tab; 9] = [
    Tab::Look,
    Tab::Zoom,
    Tab::Camera,
    Tab::Pointer,
    Tab::Captions,
    Tab::Elements,
    Tab::Sound,
    Tab::Brand,
    Tab::Publish,
];

#[test]
fn everything_selectable_has_a_page() {
    for (lang, tag) in [(Lang::PtBr, "pt"), (Lang::En, "en")] {
        let demo = demo();
        let mut r = rig_with(lang, (1440.0, 900.0), 1.0, demo.clone(), Fake::default(), false);
        let mut all = vec![];
        all.extend(demo.overlays.iter().map(|o| Sel::Overlay(o.id.clone())));
        all.extend(demo.zooms.iter().take(2).map(|z| Sel::Zoom(z.id.clone())));
        all.extend(demo.full_spans.iter().map(|z| Sel::Full(z.id.clone())));
        all.extend(demo.camera_spans.iter().map(|z| Sel::Camera(z.id.clone())));
        all.extend(demo.music.iter().map(|z| Sel::Music(z.id.clone())));
        all.extend(demo.chapters.iter().take(1).map(|z| Sel::Chapter(z.id.clone())));
        all.extend(demo.clips.iter().map(|z| Sel::Clip(z.id.clone())));
        let map = r.d().doc.map().clone();
        all.extend(gaps(&demo, &map).into_iter().take(1).map(|g| Sel::Cut {
            take: g.take,
            range: g.src,
        }));
        for (n, sel) in all.into_iter().enumerate() {
            let what = match &sel {
                Sel::Overlay(id) => {
                    let o = demo.overlays.iter().find(|o| o.id == *id).unwrap();
                    if let Some(at) = map.resolve(&o.span).first() {
                        r.d().go((at.start + at.end) / 2);
                    }
                    super::doc::overlay_name(&o.kind).replace(' ', "")
                }
                s => format!("{s:?}")
                    .split('(')
                    .next()
                    .unwrap()
                    .split(' ')
                    .next()
                    .unwrap()
                    .into(),
            };
            r.d().select(sel);
            r.settle();
            r.shot(&format!("sel-{n:02}-{what}-{tag}"));
        }
    }
}

/// It is what the person clicked on the lane, and the bin and the closing are beside it.
#[test]
fn the_name_of_a_camera_moment_is_whole_in_its_page() {
    for lang in [Lang::PtBr, Lang::En] {
        let mut r = rig_with(lang, (1440.0, 900.0), 1.0, demo(), Fake::default(), false);
        for s in demo().camera_spans {
            r.d().select(Sel::Camera(s.id));
            r.settle();
            let bin = r.h.get_by_label(t(K::Remove)).rect();
            let name = timeline::layout_label(&s.layout);
            let all = r.h.query_all_by_label(name).map(|n| n.rect());
            let title = all
                .into_iter()
                .find(|r| r.y_range().contains(bin.center().y))
                .expect(name);
            let font = crate::theme::semibold(15.0);
            let whole =
                r.h.ctx
                    .fonts_mut(|f| f.layout_no_wrap(name.into(), font, Default::default()));
            assert!(
                whole.size().x <= title.width() + 0.5,
                "{name}: {title:?}, {:?}",
                whole.size()
            );
        }
    }
}

#[test]
fn dialogs_and_modes_can_be_drawn() {
    for (lang, tag, size) in [
        (Lang::PtBr, "pt", (1440.0, 900.0)),
        (Lang::En, "en-small", (960.0, 600.0)),
    ] {
        let demo = demo();
        let mut r = rig_with(lang, size, 1.0, demo, Fake::default(), true);
        r.at(12 * SEC);
        r.d().ask = Some(Ask::AutoEdit);
        r.settle();
        r.shot(&format!("auto-options-{tag}"));
        r.fake.hold.store(true, Relaxed);
        r.click(t(K::AutoBegin));
        r.shot(&format!("auto-running-{tag}"));
        r.fake.hold.store(false, Relaxed);
        r.settle();
        r.shot(&format!("auto-done-{tag}"));
        r.click(t(K::SeeResult));
        r.d().play = Some(false);
        r.settle();
        r.key(Modifiers::COMMAND, Key::E);
        r.shot(&format!("export-{tag}"));
        r.fake.hold.store(true, Relaxed);
        r.export_now();
        r.shot(&format!("export-running-{tag}"));
        r.click(t(K::KeepEditing));
        r.shot(&format!("export-behind-{tag}"));
        r.fake.hold.store(false, Relaxed);
        std::thread::sleep(Duration::from_millis(50));
        r.settle();
        r.shot(&format!("export-done-{tag}"));
        r.key(Modifiers::NONE, Key::Escape);
        r.h.event(egui::Event::Text("?".into()));
        r.settle();
        r.shot(&format!("keys-{tag}"));
        r.key(Modifiers::NONE, Key::Escape);
        r.d().side = Some(Side::Assistant);
        r.h.state_mut().e.side_free = false;
        r.settle();
        r.shot(&format!("assistant-{tag}"));
        r.h.state_mut().shell.settings.ai.enabled = false;
        r.settle();
        r.shot(&format!("assistant-off-{tag}"));
        r.key(Modifiers::NONE, Key::P);
        r.shot(&format!("pen-{tag}"));
        r.key(Modifiers::NONE, Key::Escape);
        r.key(Modifiers::NONE, Key::V);
        r.shot(&format!("theater-{tag}"));
        r.key(Modifiers::NONE, Key::V);
        r.click(&format!("{}  {}", ic::PLUS, t(K::Add)));
        r.shot(&format!("add-{tag}"));
        r.key(Modifiers::NONE, Key::Escape);
        r.d().range = Some(TimeRange::new(13 * SEC, 17 * SEC));
        r.h.input_mut().hovered_files.clear();
        r.settle();
        r.shot(&format!("range-{tag}"));
        r.h.input_mut().hovered_files.push(Default::default());
        r.settle();
        r.shot(&format!("drop-{tag}"));
    }
}

#[test]
fn an_empty_project_invites_and_a_broken_one_explains() {
    for (lang, tag) in [(Lang::PtBr, "pt"), (Lang::En, "en")] {
        let mut r = rig_with(
            lang,
            (1440.0, 900.0),
            1.0,
            Project {
                name: "Aula 1".into(),
                ..Default::default()
            },
            Fake::default(),
            false,
        );
        r.shot(&format!("empty-{tag}"));
        r.click(t(K::RecordNow));
        assert!(matches!(r.h.state().went, Some(Go::Record(Some(_)))));
        drop(r);
        let fake = Fake {
            no_preview: true,
            ..Default::default()
        };
        let demo = demo();
        let mut r = rig_with(lang, (1440.0, 900.0), 1.0, demo, fake, false);
        r.h.get_by_label_contains("gravacao/tela.mp4");
        r.shot(&format!("broken-{tag}"));
    }
}

// ---------------------------------------------------------------------------------------- behaviour

impl Rig {
    /// Undoes once and expects exactly the project of before: a whole gesture is one step.
    fn undone(&mut self, before: &Project) {
        assert_ne!(self.p(), before, "nothing changed");
        self.key(Modifiers::COMMAND, Key::Z);
        assert_eq!(self.p(), before, "one step should undo all of it");
    }
    fn picture(&self) -> egui::Rect {
        self.h.get_by_label(t(K::Preview)).rect()
    }
    fn places(&mut self) -> geometry::Places {
        let now = self.h.state_mut().e.preview.poll().frame.unwrap();
        geometry::Places::of(&now, self.p().takes.first())
    }
    /// Writes over all that a field had.
    fn write(&mut self, field: &str, text: &str) {
        use egui::accesskit::Role;
        let one = self.h.query_by_role_and_label(Role::TextInput, field);
        let field = one.unwrap_or_else(|| self.h.get_by_role_and_label(Role::MultilineTextInput, field));
        field.click();
        self.settle();
        self.key(Modifiers::COMMAND, Key::A);
        match text {
            "" => self.h.key_press(Key::Backspace),
            text => self.h.event(egui::Event::Text(text.into())),
        }
        self.settle();
    }
}
fn at(r: egui::Rect, x: f32, y: f32) -> Pos2 {
    r.min + r.size() * vec2(x, y)
}

#[test]
fn the_keyboard_plays_moves_and_edits() {
    let mut r = rig();
    r.key(Modifiers::NONE, Key::Space);
    assert!(r.d().playing);
    r.key(Modifiers::NONE, Key::K);
    assert!(!r.d().playing);
    r.at(12 * SEC);
    r.key(Modifiers::NONE, Key::L);
    assert!(r.d().playing);
    r.key(Modifiers::NONE, Key::Space);
    r.at(12 * SEC);
    r.key(Modifiers::NONE, Key::J);
    assert_eq!(r.d().playhead, 7 * SEC);
    r.key(Modifiers::NONE, Key::ArrowRight);
    assert_eq!(r.d().playhead, 7 * SEC + SEC / 30);
    r.key(Modifiers::NONE, Key::End);
    let end = r.d().doc.duration();
    // The last picture, not the black after it.
    assert_eq!(r.d().playhead, end - 1);

    r.at(7 * SEC);
    let before = r.p().clone();
    r.key(Modifiers::NONE, Key::S);
    assert_eq!(r.p().clips.len(), before.clips.len() + 1);
    r.undone(&before);
    r.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    assert_eq!(r.p().clips.len(), before.clips.len() + 1);
    r.key(Modifiers::COMMAND, Key::Z);

    // A stretch marked with I and O goes away with Delete.
    r.at(8 * SEC);
    r.key(Modifiers::NONE, Key::I);
    r.at(10 * SEC);
    r.key(Modifiers::NONE, Key::O);
    assert_eq!(r.d().range, Some(TimeRange::new(8 * SEC, 10 * SEC)));
    let long = r.d().doc.duration();
    r.key(Modifiers::NONE, Key::Delete);
    assert_eq!(r.d().doc.duration(), long - 2 * SEC);
    r.undone(&before);
}

#[test]
fn single_letters_are_text_while_someone_types() {
    let mut r = rig();
    r.at(7 * SEC);
    let before = r.p().clone();
    r.h.get_by_label(t(K::ProjectName)).click();
    r.settle();
    r.key(Modifiers::NONE, Key::S);
    r.key(Modifiers::NONE, Key::Z);
    assert_eq!(*r.p(), before);
}

/// The name of the project is a field without a button, and people close the window right after typing it.
#[test]
fn a_name_that_was_typed_is_kept_without_enter() {
    let saved = |r: &Rig| r.fake.saved.lock().last().map(|p| p.name.clone());
    type Way = (&'static str, fn(&mut Rig));
    let ways: [Way; 6] = [
        ("Enter", |r| r.key(Modifiers::NONE, Key::Enter)),
        ("a click somewhere else", |r| {
            let at = r.picture().center();
            r.drag(at, at);
        }),
        ("back from the settings", Rig::settings),
        ("exported", |r| {
            r.h.key_press_modifiers(Modifiers::COMMAND, Key::E);
            r.h.step();
        }),
        ("saved by hand", |r| {
            r.h.key_press_modifiers(Modifiers::COMMAND, Key::S);
            r.h.step();
        }),
        ("left", |r| r.h.state_mut().e.save().unwrap()),
    ];
    for (name, way) in ways {
        let mut r = rig();
        let before = r.p().name.clone();
        let typing = |r: &mut Rig, text: &str| {
            r.h.get_by_label(t(K::ProjectName)).click();
            r.settle();
            r.key(Modifiers::COMMAND, Key::A);
            r.h.event(egui::Event::Text(text.into()));
            r.settle();
        };
        typing(&mut r, "Outra ");
        assert_eq!(r.p().name, before, "{name}");
        r.key(Modifiers::NONE, Key::Escape);
        assert_eq!(r.p().name, before, "{name}");
        typing(&mut r, "Aula 3 ");
        way(&mut r);
        assert_eq!(r.p().name, "Aula 3", "{name}");
        if matches!(name, "saved by hand" | "left") {
            assert_eq!(saved(&r).as_deref(), Some("Aula 3"), "{name}");
        }
    }
}

#[test]
fn a_block_is_dragged_and_trimmed_on_the_timeline_in_one_step() {
    let mut r = rig();
    r.at(2 * SEC);
    let span = |r: &Rig| {
        let z = r.p().full_spans[0].span.clone();
        r.h.state().e.desk.doc.map().resolve(&z)[0]
    };
    let before = r.p().clone();
    let was = span(&r);
    let b = r.item(t(K::LaneFull));
    let per_second = b.width() / (was.len() as f32 / SEC as f32);
    r.drag(b.center(), b.center() + vec2(per_second * 5.0, 0.0));
    let now = span(&r);
    assert_eq!(now.len(), was.len(), "moving keeps the length");
    assert!(
        (now.start - was.start - 5 * SEC).abs() < SEC / 2,
        "{was:?} {now:?}"
    );
    r.undone(&before);

    let b = r.item(t(K::LaneFull));
    let edge = b.right_center() - vec2(3.0, 0.0);
    r.drag(edge, edge - vec2(per_second * 2.0, 0.0));
    let now = span(&r);
    assert_eq!(now.start, was.start);
    assert!((was.end - now.end - 2 * SEC).abs() < SEC / 2, "{was:?} {now:?}");
    r.undone(&before);

    r.h.get_all_by_role(egui::accesskit::Role::ListItem)
        .find(|n| n.rect() == b)
        .unwrap()
        .click();
    r.settle();
    assert_eq!(r.d().sel, Sel::Full("slides".into()));
    r.key(Modifiers::NONE, Key::Delete);
    assert!(r.p().full_spans.is_empty());
    r.undone(&before);
}

#[test]
fn an_element_goes_exactly_where_the_hand_takes_it() {
    let mut r = rig();
    r.at(12 * SEC);
    let before = r.p().clone();

    r.d().add_overlay(
        OverlayKind::Step {
            number: 1,
            at: takeo_core::geom::Vec2::new(0.5, 0.5),
        },
        Space::Canvas,
        3 * SEC,
    );
    r.settle();
    let with = r.p().clone();
    let q = r.picture();
    r.drag(at(q, 0.5, 0.5), at(q, 0.3, 0.35));
    let OverlayKind::Step { at: to, .. } = r.p().overlays.last().unwrap().kind.clone() else {
        panic!()
    };
    assert!((to.x - 0.3).abs() < 0.02 && (to.y - 0.35).abs() < 0.02, "{to:?}");
    r.undone(&with);
    r.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(*r.p(), before);
}

#[test]
fn dragging_the_camera_near_a_corner_leaves_it_in_that_corner() {
    let mut r = rig();
    r.at(12 * SEC);
    let before = r.p().clone();
    let now = r.h.state_mut().e.preview.poll();
    let frame = now.frame.unwrap();
    let c = geometry::Places::of(&frame, r.p().takes.first()).camera.unwrap();
    let q = r.picture();
    let k = q.width() / frame.width as f32;
    let from = q.min + vec2(c.x + c.w / 2.0, c.y + c.h / 2.0) * k;
    r.drag(from, at(q, 0.08, 0.9));
    assert!(
        matches!(
            r.p().camera.layout,
            CameraLayout::Corner {
                corner: Corner::BottomLeft
            }
        ),
        "{:?}",
        r.p().camera.layout
    );
    // The panel that it opened looked for a face before the button came up: the gesture is one step all the same.
    r.undone(&before);
}

#[test]
fn a_camera_that_had_not_begun_cannot_be_moved() {
    let mut p = demo();
    p.takes[0].camera.as_mut().unwrap().offset = 20 * SEC;
    let scene = SceneContext::new(Arc::new(p.clone()), &takeo_core::demo::telemetry());
    let mut r = rig_with(Lang::PtBr, (1440.0, 900.0), 1.0, p, Fake::default(), false);
    r.d().tab = Tab::Camera;
    let camera = |r: &mut Rig, t: Us| {
        r.d().go(t);
        // A slow machine may still have the picture of before.
        let its_own = |r: &mut Rig| {
            r.settle();
            let f = r.h.state_mut().e.preview.poll().frame.unwrap();
            (*f == scene.frame(t, f.width, f.height, true)).then_some(f)
        };
        let frame = (0..200)
            .find_map(|_| its_own(r))
            .expect("the picture of this moment");
        let q = r.picture();
        let k = q.width() / frame.width as f32;
        let c = geometry::Places::of(&frame, r.p().takes.first()).camera?;
        Some(q.min + vec2(c.x + c.w / 2.0, c.y + c.h / 2.0) * k)
    };
    let after = camera(&mut r, 30 * SEC).unwrap();
    assert_eq!(camera(&mut r, 12 * SEC), None);
    r.shot("camera-not-yet");
    let (before, to) = (r.p().clone(), at(r.picture(), 0.08, 0.9));
    r.drag(after, to);
    assert_eq!(*r.p(), before);
    // The same gesture where there is one.
    assert_eq!(camera(&mut r, 30 * SEC), Some(after));
    r.drag(after, to);
    r.undone(&before);
}

impl Rig {
    /// Where the sound of the recording is drawn on the timeline, in seconds of the video.
    fn sound(&self) -> Option<(f32, f32)> {
        let color = Tokens::VIDEO.lerp_to_gamma(egui::Color32::WHITE, 0.45);
        let bars = self.h.output().shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Mesh(m) => Some(m),
            _ => None,
        });
        let x = bars
            .flat_map(|m| &m.vertices)
            .filter(|v| v.color == color)
            .map(|v| v.pos.x);
        let (a, b) = x.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
        let first = self.item(t(K::LaneVideo));
        let long = self.h.state().e.desk.doc.map().clip_range(0).unwrap().len();
        let time = |x: f32| (x - first.left()) / first.width() * long as f32 / SEC as f32;
        (a <= b).then(|| (time(a), time(b)))
    }
}
#[test]
fn a_microphone_turned_on_late_is_drawn_from_where_it_begins() {
    // Ten minutes; the stand-in has one minute of sound for a microphone that was turned on after five.
    let take = Take {
        id: "t".into(),
        name: "Aula".into(),
        screen: MediaRef::new("tela.mp4"),
        mic: Some(MediaRef {
            offset: 300 * SEC,
            ..MediaRef::new("voz.wav")
        }),
        duration: 600 * SEC,
        width: 1920,
        height: 1080,
        ..Default::default()
    };
    let p = Project::from_take("Aula", take);
    let mut r = rig_with(
        Lang::PtBr,
        (1440.0, 900.0),
        1.0,
        p.clone(),
        Fake::default(),
        false,
    );
    let near = |got: Option<(f32, f32)>, a: f32, b: f32| {
        let ok = got.is_some_and(|g| (g.0 - a).abs() < 1.5 && (g.1 - b).abs() < 1.5);
        assert!(ok, "{got:?} is not {a} to {b}");
    };
    r.shot("late-microphone");
    near(r.sound(), 300.0, 360.0);

    let mut show = |clips: &[(Us, Us)]| {
        let clip = |(a, b): &(Us, Us)| Clip::take("t", a * SEC, b * SEC);
        let clips = clips.iter().map(clip).collect();
        r.d().doc.replace(Project { clips, ..p.clone() });
        let end = r.d().doc.duration();
        r.h.state_mut().e.timeline.fit(end);
        r.settle();
        r.sound()
    };
    // Split before it begins and in the middle of it.
    near(show(&[(0, 200), (200, 600)]), 300.0, 360.0);
    near(show(&[(0, 330), (330, 600)]), 300.0, 360.0);
    // Trimmed before it, inside it, and to what comes before or after it.
    near(show(&[(200, 400)]), 100.0, 160.0);
    near(show(&[(320, 600)]), 0.0, 40.0);
    assert_eq!(show(&[(0, 250)]), None);
    assert_eq!(show(&[(400, 600)]), None);

    // From close enough to see the tenths of a second.
    show(&[(0, 600)]);
    let middle = r.item(t(K::LaneVideo)).width() / 2.0;
    r.h.state_mut().e.timeline.zoom(50.0, middle, 600 * SEC);
    r.settle();
    let from = r.sound().unwrap().0;
    assert!((from - 300.0).abs() < 0.1, "{from}");
}

#[test]
fn the_pen_leaves_one_drawing_that_appears_as_it_was_drawn() {
    let mut r = rig();
    r.at(12 * SEC);
    let before = r.p().clone();
    r.key(Modifiers::NONE, Key::P);
    let q = r.picture();
    r.drag(at(q, 0.3, 0.4), at(q, 0.6, 0.6));
    r.drag(at(q, 0.6, 0.4), at(q, 0.3, 0.6));
    assert_eq!(*r.p(), before, "nothing enters the video before it is finished");
    r.shot("pen-drawing");
    r.click(t(K::Done));
    let new = r.p().overlays.last().unwrap().clone();
    let OverlayKind::Ink { strokes, .. } = &new.kind else {
        panic!("{:?}", new.kind)
    };
    assert_eq!(strokes.len(), 2);
    assert!(strokes[0].points.len() >= 3);
    assert_eq!(r.d().sel, Sel::Overlay(new.id));
    r.undone(&before);

    // Escape throws it away.
    r.key(Modifiers::NONE, Key::P);
    r.drag(at(q, 0.3, 0.4), at(q, 0.6, 0.6));
    r.key(Modifiers::NONE, Key::Escape);
    assert_eq!(*r.p(), before);
}

#[test]
fn a_whiteboard_covers_the_screen_and_can_be_drawn_on() {
    let mut r = rig();
    r.at(12 * SEC);
    r.key(Modifiers::NONE, Key::B);
    let new = r.p().overlays.last().unwrap().clone();
    assert!(matches!(new.kind, OverlayKind::Board { .. }), "{:?}", new.kind);
    r.shot("board");
    // The pen is already in the hand.
    let q = r.picture();
    r.drag(at(q, 0.3, 0.4), at(q, 0.6, 0.6));
    r.key(Modifiers::NONE, Key::Enter);
    let ink = r.p().overlays.last().unwrap();
    assert!(matches!(ink.kind, OverlayKind::Ink { .. }), "{:?}", ink.kind);
}

#[test]
fn words_chosen_in_the_transcript_are_cut_from_the_video() {
    let mut r = rig();
    let before = r.p().clone();
    let long = r.d().doc.duration();
    let text = r.h.get_by_label_contains("arquivo chega").rect();
    // Two words of the line in the middle of the second paragraph.
    let y = text.top() + 34.0;
    let words = (pos2(text.left() + 30.0, y), pos2(text.left() + 150.0, y));
    // Whatever was chosen on the timeline before.
    let clip = Sel::Clip(before.clips[0].id.clone());
    let nothing = (Sel::None, None);
    let stretch = (Sel::None, Some(TimeRange::new(2 * SEC, 4 * SEC)));
    for to in [words.1, words.0] {
        let mut cut = None;
        for (sel, range) in [nothing.clone(), (clip.clone(), None), stretch.clone()] {
            (r.d().sel, r.d().range) = (sel, range);
            r.drag(words.0, to);
            r.shot("words-chosen");
            r.key(Modifiers::NONE, Key::Delete);
            let now = r.d().doc.duration();
            assert!(now < long, "the words are still in the video");
            // The words, and not what was chosen on the timeline.
            assert_eq!(*cut.get_or_insert(now), now);
            r.undone(&before);
            r.d().select(Sel::None);
            r.settle();
        }
    }
}

/// Escape gives up on the word, and leaves what was chosen on the timeline as it was.
#[test]
fn escape_gives_up_on_a_word() {
    let mut r = rig();
    let before = r.p().clone();
    let text = r.h.get_by_label_contains("arquivo chega").rect();
    let at = text.min + vec2(40.0, 34.0);
    r.h.drag_at(at);
    r.h.drop_at(at);
    r.settle();
    r.key(Modifiers::NONE, Key::Enter);
    r.h.get_by_label(t(K::CorrectWord));
    let stretch = Some(TimeRange::new(2 * SEC, 4 * SEC));
    r.d().range = stretch;
    r.h.event(egui::Event::Text("nada".into()));
    r.settle();
    r.key(Modifiers::NONE, Key::Escape);
    assert!(r.h.query_by_label(t(K::CorrectWord)).is_none());
    assert_eq!(*r.p(), before);
    assert_eq!(r.d().range, stretch);
    r.key(Modifiers::NONE, Key::Escape);
    assert_eq!(r.d().range, None);
}

/// What was typed over a word gets to the video also when its text leaves the screen, or the project is left, with the
/// field still open.
#[test]
fn what_is_typed_over_a_word_is_not_lost() {
    fn typed(p: &Project) -> bool {
        let said = p.takes.iter().filter_map(|t| t.transcript.as_ref());
        said.flat_map(|t| &t.words).any(|w| w.text.contains("certo"))
    }
    type Way = (&'static str, fn(&mut Rig));
    let ways: [Way; 9] = [
        ("closed from the bar", |r| r.click(t(K::TranscriptTab))),
        ("the assistant from the bar", |r| r.click(t(K::AssistantTab))),
        ("the assistant", |r| {
            r.click(&format!("{}: {}", t(K::SidePanel), t(K::AssistantTab)))
        }),
        ("closed", |r| r.click(t(K::ClosePanel))),
        ("the whole screen", |r| r.click(t(K::Theater))),
        ("the video", |r| {
            let at = r.picture().center();
            r.drag(at, at);
        }),
        ("back from the settings", Rig::settings),
        ("saved by hand", |r| {
            r.h.key_press_modifiers(Modifiers::COMMAND, Key::S);
            r.h.step();
            assert!(typed(r.fake.saved.lock().last().unwrap()));
        }),
        ("left", |r| {
            r.h.state_mut().e.save().unwrap();
            assert!(typed(r.fake.saved.lock().last().unwrap()));
        }),
    ];
    let mut r = rig();
    let before = r.p().clone();
    for (name, way) in ways {
        let text = r.h.get_by_label_contains("arquivo chega").rect();
        let at = text.min + vec2(40.0, 34.0);
        r.h.drag_at(at);
        r.h.drop_at(at);
        r.settle();
        r.key(Modifiers::NONE, Key::Enter);
        r.h.get_by_label(t(K::CorrectWord));
        r.h.event(egui::Event::Text("certo".into()));
        r.settle();
        assert!(!typed(r.p()), "{name}");
        way(&mut r);
        assert!(typed(r.p()), "{name}");
        r.h.state_mut().e.stage.theater = false;
        r.d().side = Some(Side::Transcript);
        r.settle();
        assert!(r.h.query_by_label(t(K::CorrectWord)).is_none(), "{name}");
        r.undone(&before);
    }
}

/// Whoever watches the video without its text finds the words that are said on coming back to it.
#[test]
fn the_text_comes_back_where_the_video_is() {
    use egui::accesskit::Role;
    let mut p = demo();
    let take = p.takes[0].id.clone();
    p.clips.retain(|c| c.take_id() == Some(&take));
    let mut r = rig_with(Lang::PtBr, (1440.0, 620.0), 1.0, p, Fake::default(), false);
    let ends = |r: &Rig| {
        let mut all = r.h.query_all_by_label_contains("até a próxima");
        all.any(|n| n.accesskit_node().role() == Role::Label)
    };
    type Way = (&'static str, fn(&mut Rig), fn(&mut Rig));
    let ways: [Way; 3] = [
        (
            "alone on the screen",
            |r| r.key(Modifiers::NONE, Key::V),
            |r| r.key(Modifiers::NONE, Key::V),
        ),
        (
            "beside the assistant",
            |r| r.d().side = Some(Side::Assistant),
            |r| r.d().side = Some(Side::Transcript),
        ),
        (
            "closed",
            |r| r.d().side = None,
            |r| r.d().side = Some(Side::Transcript),
        ),
    ];
    for (name, leave, back) in ways {
        r.at(0);
        assert!(!ends(&r), "{name}");
        leave(&mut r);
        r.settle();
        r.key(Modifiers::NONE, Key::Space);
        assert!(r.d().playing, "{name}");
        // As if it had played until there.
        let end = r.d().doc.duration();
        r.d().show(end - 4 * SEC);
        r.h.run_steps(3);
        r.key(Modifiers::NONE, Key::Space);
        assert!(!r.d().playing && r.d().playhead >= end - 4 * SEC, "{name}");
        back(&mut r);
        r.settle();
        assert!(ends(&r), "{name}");
        // With the video stopped the text waits where it was.
        leave(&mut r);
        r.settle();
        r.d().show(0);
        r.settle();
        back(&mut r);
        r.settle();
        assert!(ends(&r), "{name}");
    }
}

/// Playing takes a while to get where it is told to, above all back.
#[test]
fn the_needle_does_not_jump_to_where_it_was() {
    let mut r = rig();
    for (from, to) in [(20, 5), (5, 20)] {
        r.at(from * SEC);
        r.d().play = Some(true);
        r.h.run_steps(3);
        assert!(r.d().playhead >= from * SEC);
        r.d().go(to * SEC);
        for i in 0..40 {
            r.h.run_steps(1);
            let now = r.d().playhead;
            assert!((to * SEC..(to + 5) * SEC).contains(&now), "pass {i}: {now}");
            std::thread::sleep(Duration::from_millis(3));
        }
        r.d().play = Some(false);
        r.settle();
    }
}

/// There the panel of the transcript is closed until someone asks for it.
#[test]
fn a_caption_opens_its_words_in_a_small_window() {
    let mut p = demo();
    p.overlays.clear();
    p.zooms.clear();
    p.camera_spans.clear();
    p.full_spans.clear();
    let mut r = rig_with(Lang::PtBr, (1100.0, 800.0), 1.0, p, Fake::default(), false);
    assert_eq!(r.d().side, None);
    let caption = r.item(t(K::LaneCaptions));
    assert!(caption.bottom() < 800.0);
    r.h.drag_at(caption.center());
    r.h.drop_at(caption.center());
    r.settle();
    assert_eq!(r.d().side, Some(Side::Transcript));
    // The first word chosen does not make it wider.
    let text = |r: &Rig| {
        let mut all = r.h.query_all_by_label_contains("eu sou a Marina");
        let said = |n: &egui_kittest::Node| n.accesskit_node().role() == egui::accesskit::Role::Label;
        all.find(said).unwrap().rect()
    };
    let before = text(&r);
    r.h.drag_at(before.min + vec2(40.0, 34.0));
    r.h.drop_at(before.min + vec2(40.0, 34.0));
    r.settle();
    r.shot("small-window-word");
    r.h.get_by_label(t(K::Correct));
    assert_eq!(text(&r), before);
}

/// In a long lesson it takes a while to find by hand what is said at a moment.
#[test]
fn the_transcript_goes_where_the_needle_is_taken() {
    use egui::accesskit::Role;
    let mut p = demo();
    let take = p.takes[0].id.clone();
    p.clips.retain(|c| c.take_id() == Some(&take));
    let mut r = rig_with(Lang::PtBr, (1440.0, 620.0), 1.0, p, Fake::default(), false);
    let paragraph = |r: &Rig, text: &str| {
        let mut all = r.h.query_all_by_label_contains(text);
        let one = all.find(|n| n.accesskit_node().role() == Role::Label);
        one.map(|n| n.rect().left_top())
    };
    let (first, last) = ("eu sou a Marina", "até a próxima");
    let begins = paragraph(&r, first).unwrap();
    assert_eq!(paragraph(&r, last), None);
    let end = r.d().doc.duration();
    r.at(end);
    let ends = paragraph(&r, last).unwrap();
    assert_ne!(paragraph(&r, first), Some(begins));

    // Who reads somewhere else is left alone.
    let back = |r: &mut Rig| {
        r.h.hover_at(ends + vec2(20.0, 9.0));
        r.h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            source: egui::MouseWheelSource::Wheel,
            delta: vec2(0.0, 5000.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        });
        r.settle();
        assert_eq!(paragraph(r, first), Some(begins));
    };
    back(&mut r);
    // And the text does not move under the hand: not even when a cut brings the end of the video to the needle.
    let word = |y: f32| begins + vec2(20.0, y);
    r.drag(word(9.0), word(9.0) + vec2(60.0, 0.0));
    r.key(Modifiers::NONE, Key::Delete);
    assert!(r.d().playhead < end - 1);
    assert_eq!(paragraph(&r, first), Some(begins));
    // A line at the edge of what is in sight, and the last one of the first paragraph.
    for y in [209.0, 101.0] {
        let before = r.d().playhead;
        r.h.hover_at(word(y));
        r.h.drop_at(word(y));
        r.h.drag_at(word(y));
        r.h.drop_at(word(y));
        r.settle();
        assert_ne!(r.d().playhead, before);
        assert_eq!(paragraph(&r, first), Some(begins));
    }
    r.at(end);
    assert_eq!(paragraph(&r, last), Some(ends));

    // A picture that took a while to arrive shows itself on the video, and leaves the text to whoever reads it.
    back(&mut r);
    let (before, there) = (r.p().overlays.len(), r.d().playhead);
    r.d().ask = Some(Ask::PickImage);
    r.settle();
    assert_eq!(r.p().overlays.len(), before + 1);
    assert_ne!(r.d().playhead, there);
    assert_eq!(paragraph(&r, first), Some(begins));

    // The automatic edit ends with the needle at the beginning, and there goes the text.
    r.at(end);
    assert_ne!(paragraph(&r, first), Some(begins));
    r.d().ask = Some(Ask::AutoEdit);
    r.settle();
    r.click(t(K::AutoBegin));
    assert_eq!(r.d().playhead, 0);
    assert_eq!(paragraph(&r, first), Some(begins));
}

#[test]
fn the_automatic_edit_changes_nothing_until_it_ends() {
    let mut r = rig();
    let before = r.p().clone();
    r.fake.hold.store(true, Relaxed);
    r.click(&format!("{}  {}", ic::MAGIC_WAND, t(K::AutoEdit)));
    r.click(t(K::AutoBegin));
    assert!(r.h.state().e.busy().is_some());
    r.click(t(K::Cancel));
    r.settle();
    assert_eq!(*r.p(), before);
    assert!(r.h.state().e.busy().is_none());

    r.fake.hold.store(false, Relaxed);
    r.click(&format!("{}  {}", ic::MAGIC_WAND, t(K::AutoEdit)));
    r.click(t(K::AutoBegin));
    r.h.get_by_label(&tf(K::DidSilences, &[("n", &31)]));
    r.click(t(K::UndoAll));
    assert_eq!(*r.p(), before);
}

/// What the settings choose for every video is asked again before this one: in other words it would look like
/// something else.
#[test]
fn the_automatic_edit_uses_the_words_of_the_settings() {
    use egui::accesskit::Role;
    for lang in [Lang::PtBr, Lang::En] {
        let mut r = rig_with(lang, (1440.0, 900.0), 1.0, demo(), Fake::default(), false);
        let asked = |r: &Rig| -> Vec<String> {
            let all = r.h.query_all_by_role(Role::CheckBox);
            all.filter_map(|n| n.accesskit_node().label()).collect()
        };
        let behind = asked(&r);
        r.d().ask = Some(Ask::AutoEdit);
        r.settle();
        let asked: Vec<_> = asked(&r).into_iter().filter(|n| !behind.contains(n)).collect();
        assert!(asked.len() > 9, "{asked:?}");
        let settings = crate::tests::settings(lang);
        let mut h = crate::tests::app(Arc::default(), settings, vec2(1360.0, 1500.0), 1.0);
        h.state_mut().screen = crate::app::Screen::Settings;
        h.state_mut().prefs.tab = crate::prefs::Tab::Auto;
        h.run_steps(3);
        // How much faster the waits go has more than two answers there: `Acelerar esperas: 4×`.
        let known = [Role::Switch, Role::RadioButton].map(|role| h.query_all_by_role(role));
        let known = known
            .into_iter()
            .flatten()
            .filter_map(|n| n.accesskit_node().label());
        let known: Vec<_> = known
            .filter_map(|n| Some(n.split(": ").next()?.to_owned()))
            .collect();
        let others: Vec<_> = asked.iter().filter(|n| !known.contains(n)).collect();
        assert!(others.is_empty(), "{others:?} are none of {known:?}");
    }
}

#[test]
fn a_microphone_that_heard_nothing_is_told_after_the_edit() {
    for (lang, says) in [
        (Lang::PtBr, MUTED),
        (
            Lang::En,
            "The microphone picked up no sound in “Gravação 2”: it may have been muted.",
        ),
    ] {
        let mut r = rig_with(lang, (1440.0, 900.0), 1.0, demo(), Fake::default(), false);
        r.d().ask = Some(Ask::AutoEdit);
        r.settle();
        r.click(t(K::AutoBegin));
        // Once, although both the edit and its report bring it.
        r.h.get_by_label(says);
    }
}

#[test]
fn an_export_runs_behind_and_ends_with_the_file() {
    let mut r = rig();
    r.fake.hold.store(true, Relaxed);
    r.key(Modifiers::COMMAND, Key::E);
    r.h.get_by_label("YouTube 4K").click();
    r.settle();
    r.h.get_by_label_contains("3840×2160");
    r.export_now();
    r.click(t(K::KeepEditing));
    // Editing goes on.
    r.at(7 * SEC);
    r.key(Modifiers::NONE, Key::S);
    assert!(r.h.state().e.busy().is_some());
    r.fake.hold.store(false, Relaxed);
    std::thread::sleep(Duration::from_millis(60));
    r.settle();
    r.h.get_by_label(t(K::ExportDone));
    assert!(r.h.state().e.busy().is_none());
}

#[test]
fn the_assistant_answers_with_edits_that_can_be_undone() {
    let demo = demo();
    let fake = Fake::default();
    *fake.reply.lock() = AssistantReply {
        text: "Pronto, mudei o nome.".into(),
        ops: vec![EditOp::Rename { name: "Outro".into() }],
    };
    let mut r = rig_with(Lang::PtBr, (1440.0, 900.0), 1.0, demo, fake, true);
    let before = r.p().clone();
    r.click(t(K::AssistantTab));
    r.click(t(K::Idea1));
    std::thread::sleep(Duration::from_millis(30));
    r.settle();
    r.h.get_by_label("Pronto, mudei o nome.");
    assert_eq!(r.p().name, "Outro");
    r.shot("assistant-answer");
    r.undone(&before);
}

#[test]
fn a_cancelled_request_is_not_sent_with_the_next_one() {
    let fake = Fake::default();
    fake.hold.store(true, Relaxed);
    let mut r = rig_with(Lang::PtBr, (1440.0, 900.0), 1.0, demo(), fake, true);
    r.click(t(K::AssistantTab));
    r.click(t(K::Idea1));
    r.click(t(K::Cancel));
    r.h.get_by_label(t(K::AskCancelled));
    r.fake.hold.store(false, Relaxed);
    r.click(t(K::AssistantField));
    r.h.get_by_label(t(K::AssistantField))
        .type_text("Deixe as legendas maiores");
    r.settle();
    r.click(t(K::Send));
    std::thread::sleep(Duration::from_millis(30));
    r.settle();
    let asked = r.fake.asked.lock();
    let last: Vec<&str> = asked.last().unwrap().iter().map(|m| m.text.as_str()).collect();
    assert_eq!((asked.len(), last), (2, vec!["Deixe as legendas maiores"]));
}

#[test]
fn the_undo_of_a_message_never_undoes_something_else() {
    let mut r = rig();
    r.d().range = Some(TimeRange::new(8 * SEC, 12 * SEC));
    r.key(Modifiers::NONE, Key::Delete);
    r.h.get_by_label_contains(&tf(K::CutDone, &[("n", &super::doc::length(4 * SEC))]));
    let undo = |r: &Rig| r.h.query_all_by_label(t(K::Undo)).count();
    let with = undo(&r);
    r.d().doc.op(EditOp::Rename {
        name: "Depois".into(),
    });
    r.h.run_steps(2);
    assert_eq!(undo(&r) + 1, with, "it would take back the new name, not the cut");
}

#[test]
fn a_whiteboard_opened_while_drawing_keeps_the_drawing() {
    let mut r = rig();
    r.at(12 * SEC);
    let before = r.p().overlays.len();
    r.key(Modifiers::NONE, Key::P);
    let q = r.picture();
    r.drag(at(q, 0.3, 0.4), at(q, 0.6, 0.6));
    r.click(t(K::AddBoard));
    r.shot("board-under-drawing");
    r.key(Modifiers::NONE, Key::Enter);
    let new: Vec<_> = r.p().overlays[before..].iter().map(|o| &o.kind).collect();
    assert!(
        matches!(new[..], [OverlayKind::Board { .. }, OverlayKind::Ink { .. }]),
        "{new:?}"
    );

    // Putting the pen down keeps the drawing too: only "Cancel" throws it away.
    r.at(20 * SEC);
    r.key(Modifiers::NONE, Key::P);
    r.drag(at(q, 0.3, 0.4), at(q, 0.6, 0.6));
    r.click(t(K::DrawHere));
    assert!(r.h.state().e.stage.pen.is_none());
    assert_eq!(r.p().overlays.len(), before + 3);
}

/// The edits it proposes are in the time of the video it was asked about.
#[test]
fn an_answer_about_a_video_that_changed_meanwhile_is_not_applied() {
    let fake = Fake::default();
    *fake.reply.lock() = AssistantReply {
        text: "Pronto, cortei o trecho.".into(),
        ops: vec![EditOp::CutRange {
            start: 20 * SEC,
            end: 24 * SEC,
        }],
    };
    fake.think.store(true, Relaxed);
    let mut r = rig_with(Lang::PtBr, (1440.0, 900.0), 1.0, demo(), fake, true);
    r.click(t(K::AssistantTab));
    r.click(t(K::Idea1));
    r.d().range = Some(TimeRange::new(5 * SEC, 13 * SEC));
    r.key(Modifiers::NONE, Key::Delete);
    let mine = r.p().clone();
    r.fake.think.store(false, Relaxed);
    std::thread::sleep(Duration::from_millis(30));
    r.settle();
    assert_eq!(*r.p(), mine, "it cut another part of the video");
    r.h.get_by_label(t(K::VideoChanged));
    assert!(r.h.query_by_label_contains("cortei o trecho").is_none());
}

#[test]
fn what_arrives_during_the_automatic_edit_is_added_to_its_result() {
    let mut r = rig();
    let before = r.p().clone();
    r.fake.hold.store(true, Relaxed);
    r.fake.copy.store(true, Relaxed);
    r.h.state_mut().e.import(vec!["/x/parte2.mp4".into()]);
    r.click(&format!("{}  {}", ic::MAGIC_WAND, t(K::AutoEdit)));
    r.click(t(K::AutoBegin));
    r.fake.copy.store(false, Relaxed);
    std::thread::sleep(Duration::from_millis(30));
    r.settle();
    r.fake.hold.store(false, Relaxed);
    std::thread::sleep(Duration::from_millis(30));
    r.settle();
    r.click(t(K::SeeResult));
    r.d().play = Some(false);
    r.settle();
    assert_eq!(r.p().name, "Editado");
    assert!(r.p().take("new").is_some(), "the video that was dropped is gone");
    // Each is its own step.
    r.key(Modifiers::COMMAND, Key::Z);
    assert!(r.p().take("new").is_none());
    assert_eq!(r.p().name, "Editado");
    r.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(*r.p(), before);
}

#[test]
fn an_export_begins_without_stopping_the_window() {
    let mut r = rig();
    r.fake.begin.store(true, Relaxed);
    r.key(Modifiers::COMMAND, Key::E);
    let fake = r.fake.clone();
    let late = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        fake.begin.store(false, Relaxed);
    });
    let began = Instant::now();
    r.export_now();
    r.h.get_by_label(t(K::Preparing));
    assert!(began.elapsed() < Duration::from_millis(1400), "it waited");
    assert!(r.h.state().e.busy().is_some());
    r.click(t(K::CancelExport));
    late.join().unwrap();
    std::thread::sleep(Duration::from_millis(60));
    r.settle();
    assert!(r.h.state().e.busy().is_none(), "cancelled before it began");
    r.h.get_by_label("YouTube 4K");
}

#[test]
fn the_text_is_only_laid_out_again_when_words_or_cuts_change() {
    let mut r = rig();
    let doc = &mut r.d().doc;
    let first = doc.track_rev();
    doc.op(EditOp::Rename { name: "Outro".into() });
    assert_eq!(doc.track_rev(), first);
    let take = doc.p().takes[0].id.clone();
    let words = vec![0];
    assert!(doc.op(EditOp::CutWords { take, words }));
    let cut = doc.track_rev();
    assert!(cut > first);
    doc.undo();
    assert!(doc.track_rev() > cut);
}

#[test]
fn what_the_engine_says_is_in_the_language_of_the_interface() {
    for (lang, why) in [
        (Lang::PtBr, "intervalo fora do vídeo"),
        (Lang::En, "range outside the video"),
    ] {
        let mut r = rig_with(lang, (1440.0, 900.0), 1.0, demo(), Fake::default(), false);
        r.d().doc.op(EditOp::CutRange {
            start: 900 * SEC,
            end: 901 * SEC,
        });
        r.settle();
        r.h.get_by_label_contains(why);
    }
}

#[test]
fn what_changes_is_saved_by_itself_and_a_failure_is_shown() {
    let mut r = rig();
    r.d().doc.op(EditOp::Rename { name: "Novo".into() });
    std::thread::sleep(Duration::from_millis(1300));
    r.settle();
    r.settle();
    assert_eq!(
        r.fake.saved.lock().last().map(|p| p.name.clone()),
        Some("Novo".into())
    );

    r.fake.fail_save.store(true, Relaxed);
    r.d().doc.op(EditOp::Rename { name: "Outro".into() });
    assert!(r.h.state_mut().e.save().is_err());
    r.settle();
    r.h.get_by_label_contains(t(K::NotSaved));
}

#[test]
fn what_is_dropped_lands_where_it_belongs() {
    let mut r = rig();
    let before = r.p().clone();
    r.h.state_mut()
        .e
        .import(vec!["/x/parte2.mp4".into(), "/x/trilha.mp3".into()]);
    r.settle();
    std::thread::sleep(Duration::from_millis(30));
    r.settle();
    assert_eq!(r.p().clips.len(), before.clips.len() + 1);
    assert_eq!(r.p().music.len(), before.music.len() + 1);
    r.h.state_mut().e.import(vec!["/x/planilha.xlsx".into()]);
    r.settle();
    r.h.get_by_label_contains("planilha.xlsx");
}

/// The way from the gallery to the video, and to the videos that come after it.
#[test]
fn a_landscape_can_be_the_background_of_this_video_and_of_the_next() {
    // Tall enough for the whole page.
    let mut r = rig_with(Lang::PtBr, (1440.0, 1500.0), 1.0, demo(), Fake::default(), false);
    let back = |r: &Rig| r.p().canvas.background.clone();
    let picture = |path: &str, dim| Background::Image {
        path: path.into(),
        blur: 0.0,
        dim,
    };
    let always = |r: &Rig| r.h.state().shell.settings.background.clone();
    let standard = back(&r);
    let offer = |r: &Rig| r.h.query_by_label(t(K::BgAlways)).is_some();
    assert!(!offer(&r), "it already is the one of every recording");

    r.click("Paisagens: Água");
    assert_eq!(back(&r), standard, "looking changes nothing");
    r.click("Fiorde");
    assert_eq!(back(&r), picture("builtin:scenery/fjord", 0.0));
    r.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(back(&r), standard);
    r.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    // The gallery opens where the one in use is, also when it was not chosen there.
    let mut canvas = r.p().canvas.clone();
    canvas.background = picture("builtin:scenery/aurora", 0.3);
    canvas.fit = ScreenFit::SmartCrop;
    r.d().doc.op(EditOp::SetCanvas { canvas });
    r.settle();
    r.shot("landscapes");
    r.click("Via Láctea");
    let stars = picture("builtin:scenery/milky-way", 0.3);
    assert_eq!(back(&r), stars, "the adjustments stay");
    assert_eq!(
        r.p().canvas.fit,
        ScreenFit::Contain,
        "the recording would hide it"
    );

    assert_eq!(always(&r), None);
    r.click(t(K::BgAlways));
    assert_eq!(always(&r), Some(stars.clone()));
    assert_eq!(back(&r), stars);
    r.click("Takeo");
    assert_eq!(always(&r), Some(stars.clone()), "only this video changed");
    r.click("Aurora boreal");
    assert_eq!(back(&r), picture("builtin:scenery/aurora", 0.0));
    r.click("Takeo");
    r.click(t(K::BgAlways));
    assert_eq!(always(&r), Some(standard));
    // A picture of the person is kept away from the project, which may be deleted.
    r.click(&format!("{}  {}", ic::IMAGE, t(K::BgImage)));
    assert_eq!(back(&r), picture("media/file.png", 0.0));
    r.click(t(K::BgAlways));
    let kept = Path::new("/kept").join("file.png");
    assert_eq!(always(&r), Some(picture(&kept.to_string_lossy(), 0.0)));
    r.click(t(K::BgAlways));
    assert_eq!(always(&r), None, "it was the one in use, and is not any more");
}

// ------------------------------------------------------------------------------ the editor in the program

/// The whole program with a project open in it.
struct Program {
    h: Harness<'static, App>,
    fake: Arc<Fake>,
    home: tempfile::TempDir,
    _one: MutexGuard<'static, ()>,
}
fn program(fake: Fake) -> Program {
    let one = speak(Lang::PtBr);
    let home = tempfile::tempdir().unwrap();
    let fake = Arc::new(fake);
    let settings = Settings {
        lang: Some(Lang::PtBr),
        onboarded: true,
        projects: home.path().into(),
        ..Default::default()
    };
    let (engine, dir) = (
        fake.clone(),
        ProjectDir {
            dir: home.path().join("A.takeo"),
        },
    );
    std::fs::create_dir(&dir.dir).unwrap();
    std::fs::write(dir.dir.join("project.json"), serde_json::to_vec(&demo()).unwrap()).unwrap();
    let mut h = Harness::builder()
        .with_size(vec2(1440.0, 900.0))
        .wgpu()
        .build_eframe(move |cc| {
            let system = Arc::new(crate::fake::Fake::default());
            let mut app = App::with(cc, system, settings).unwrap();
            let mut e = Editor::open_with(&cc.egui_ctx, &app.shell.gpu, engine, dir, demo(), None);
            e.dialogs = answers();
            app.editor = Some(e);
            app.screen = Screen::Editor;
            app
        });
    h.run_steps(4);
    Program {
        h,
        fake,
        home,
        _one: one,
    }
}
impl Program {
    fn press(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.h.run_steps(4);
    }
    fn shot(&mut self, name: &str) {
        crate::fake::look(&mut self.h, name);
    }
    fn go(&mut self, to: Go) {
        let ctx = self.h.ctx.clone();
        self.h.state_mut().go(&ctx, to);
        self.h.run_steps(4);
    }
    fn dir(&self) -> ProjectDir {
        ProjectDir {
            dir: self.home.path().join("A.takeo"),
        }
    }
    fn import_slowly(&mut self) {
        self.fake.copy.store(true, Relaxed);
        self.h
            .state_mut()
            .editor
            .as_mut()
            .unwrap()
            .import(vec!["/x/parte2.mp4".into()]);
        self.h.run_steps(4);
    }
    fn close_window(&mut self) {
        let root = egui::ViewportId::ROOT;
        let input = self.h.input_mut();
        let events = &mut input.viewports.get_mut(&root).unwrap().events;
        events.push(egui::ViewportEvent::Close);
        self.h.run_steps(4);
    }
    fn takes(&self) -> usize {
        self.h.state().editor.as_ref().unwrap().desk.p().takes.len()
    }
}

#[test]
fn leaving_a_project_asks_about_what_is_running() {
    // Back to the projects during an export: it used to vanish without a word.
    let mut p = program(Fake::default());
    p.fake.hold.store(true, Relaxed);
    p.h.key_press_modifiers(Modifiers::COMMAND, Key::E);
    p.h.run_steps(3);
    let label = format!("{}  {}", ic::EXPORT, t(K::Export));
    p.h.get_all_by_label(&label).last().unwrap().click();
    until(&mut p.h, "exporting", |a| {
        a.editor.as_ref().unwrap().busy().is_some()
    });
    // The dialog changes size and finds its place again.
    p.h.run_steps(4);
    p.press(t(K::KeepEditing));
    p.press(t(K::Projects));
    assert!(p.h.state().editor.is_some(), "the export was thrown away");
    p.shot("leaving");
    p.h.get_by_label(t(K::BusyExport));
    p.press("Continuar aqui");
    assert!(p.h.state().editor.as_ref().unwrap().busy().is_some());
    p.press(t(K::Projects));
    p.press("Parar e continuar");
    assert!(p.h.state().editor.is_none());
    assert_eq!(p.h.state().screen, Screen::Home);
    drop(p);

    // Another project from the system, and closing, while a video is copied in.
    let mut p = program(Fake::default());
    p.import_slowly();
    let other = p.home.path().join("B.takeo");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("project.json"), r#"{"name":"B"}"#).unwrap();
    p.h.state().inbox().send(vec![other]).unwrap();
    p.h.run_steps(4);
    p.h.get_by_label_contains("parte2.mp4.");
    p.press("Continuar aqui");
    p.close_window();
    p.h.get_by_label("Fechar mesmo assim?");
    p.press("Continuar aqui");
    p.fake.copy.store(false, Relaxed);
    until(&mut p.h, "copied", |a| {
        a.editor.as_ref().unwrap().busy().is_none()
    });
    assert_eq!(p.takes(), demo().takes.len() + 1);
}

#[test]
fn a_recording_only_begins_when_nothing_else_changes_the_project() {
    // What a translation or an import brought meanwhile was replaced with the project as it was at the start.
    let mut p = program(Fake::default());
    p.import_slowly();
    let (ctx, more) = (p.h.ctx.clone(), Go::Record(Some(p.dir())));
    p.h.state_mut().go(&ctx, more);
    p.h.step();
    // The shortcut comes from other programs too, and this window has a question.
    crate::tests::comes_to_front(&p.h);
    p.h.run_steps(4);
    assert!(
        p.h.state().recorder.is_none(),
        "the import would be lost at its end"
    );
    p.press("Continuar aqui");
    p.fake.copy.store(false, Relaxed);
    until(&mut p.h, "copied", |a| {
        a.editor.as_ref().unwrap().busy().is_none()
    });
    let more = Go::Record(Some(p.dir()));
    p.go(more);
    assert!(p.h.state().recorder.is_some());
    assert_eq!(
        p.fake.saved.lock().last().unwrap().takes.len(),
        demo().takes.len() + 1
    );
}

#[test]
fn a_project_that_cannot_be_saved_does_not_hold_the_window() {
    let mut p = program(Fake::default());
    p.fake.fail_save.store(true, Relaxed);
    let d = &mut p.h.state_mut().editor.as_mut().unwrap().desk;
    d.doc.op(EditOp::Rename { name: "Outro".into() });
    p.close_window();
    assert!(p.h.state().closing.as_ref().is_some_and(|q| q.unsaved));
    p.shot("unsaved");
    p.press("Continuar aqui");
    assert!(p.h.state().editor.is_some());
    // The disk has room again: nothing to ask.
    p.fake.fail_save.store(false, Relaxed);
    p.press(t(K::Projects));
    assert!(p.h.state().editor.is_none());
    drop(p);

    let mut p = program(Fake::default());
    p.fake.fail_save.store(true, Relaxed);
    let d = &mut p.h.state_mut().editor.as_mut().unwrap().desk;
    d.doc.op(EditOp::Rename { name: "Outro".into() });
    p.close_window();
    p.press("Sair sem salvar");
    let root = &p.h.output().viewport_output[&egui::ViewportId::ROOT];
    assert!(p.h.state().editor.is_none());
    assert!(!root.commands.contains(&egui::ViewportCommand::CancelClose));
}

/// On a Mac, Cmd+Q and the Dock do not pass by the window.
#[test]
fn whoever_ends_the_program_knows_that_something_would_be_lost() {
    let mut p = program(Fake::default());
    let told = p.h.state().unfinished();
    assert!(!told.load(Relaxed));
    p.import_slowly();
    assert!(told.load(Relaxed), "a video is being copied");
    p.fake.copy.store(false, Relaxed);
    until(&mut p.h, "copied", |_| !told.load(Relaxed));
    p.fake.fail_save.store(true, Relaxed);
    let d = &mut p.h.state_mut().editor.as_mut().unwrap().desk;
    d.doc.op(EditOp::Rename { name: "Outro".into() });
    until(&mut p.h, "a disk that is full", |_| told.load(Relaxed));
}

#[test]
fn the_video_stops_when_another_screen_covers_the_editor() {
    let mut p = program(Fake::default());
    let to = [Go::Settings(crate::prefs::Tab::General), Go::Record(None)];
    for go in to {
        p.h.state_mut().editor.as_mut().unwrap().desk.play = Some(true);
        until(&mut p.h, "playing", |a| a.editor.as_ref().unwrap().desk.playing);
        p.go(go);
        let end = Instant::now() + Duration::from_secs(5);
        // Nobody asks the preview for its pictures any more.
        while p.fake.sounds.load(Relaxed) {
            assert!(Instant::now() < end, "it goes on playing where nobody sees it");
            std::thread::sleep(Duration::from_millis(5));
        }
        // What the player says, not only what was asked.
        std::thread::sleep(Duration::from_millis(300));
        assert!(!p.h.state_mut().editor.as_mut().unwrap().preview.poll().playing);
        p.h.state_mut().screen = Screen::Editor;
    }
}

/// A window that opens or changes its size waits for the graphics card to have nothing left to do, and wgpu ends the
/// program when there still is something: another thread went on submitting.
#[test]
fn the_windows_can_wait_for_their_device_while_the_video_plays() {
    let mut r = rig();
    r.d().play = Some(true);
    until(&mut r.h, "playing", |b| b.e.desk.playing);
    let gpu = r.h.state().shell.gpu.clone();
    let large = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 64 << 20,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    for n in 0..60 {
        r.h.run_steps(1);
        // It takes a while, as what a window paints.
        let mut painted = gpu.device.create_command_encoder(&Default::default());
        painted.clear_buffer(&large, 0, None);
        gpu.queue.submit([painted.finish()]);
        let wait = gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert!(wait.is_queue_empty(), "{n}: {wait:?}");
    }
    assert!(r.d().playing);
}

#[test]
fn the_settings_open_where_the_editor_says_something_is_missing() {
    let mut p = program(Fake::default());
    p.h.state_mut().editor.as_mut().unwrap().desk.ask = Some(Ask::OpenAiSettings);
    p.h.run_steps(4);
    assert_eq!(p.h.state().prefs.tab, crate::prefs::Tab::Ai);
}

#[test]
fn only_the_recording_that_was_added_is_edited() {
    let mut p = program(Fake::default());
    let first = Project {
        takes: vec![demo().takes[0].clone()],
        clips: vec![Clip::take(&demo().takes[0].id, 0, SEC)],
        ..Default::default()
    };
    let mut more = demo();
    more.takes.push(Take {
        id: "added".into(),
        duration: 9 * SEC,
        ..demo().takes[0].clone()
    });
    more.clips.push(Clip::take("added", 0, 9 * SEC));
    // Two recordings that were interrupted, recovered together: neither has its edit.
    let mut both = Project::default();
    for id in ["one", "two"] {
        both.takes.push(Take {
            id: id.into(),
            transcript: None,
            ..demo().takes[0].clone()
        });
        both.clips.push(Clip::take(id, 0, SEC));
    }
    for project in [first, more, both] {
        let (ctx, dir, fake) = (p.h.ctx.clone(), p.dir(), p.fake.clone());
        let app = p.h.state_mut();
        let auto = Some(AutoRequest::default());
        app.editor = Some(Editor::open_with(&ctx, &app.shell.gpu, fake, dir, project, auto));
        until(&mut p.h, "edited", |a| !a.editor.as_ref().unwrap().auto.running());
    }
    assert_eq!(*p.fake.only.lock(), [None, Some("added".into()), None]);
}

/// The same editor over the real engine and the real compositor, with files on the disk.
#[test]
#[ignore = "makes and exports a real video: needs ffmpeg and some minutes"]
fn the_real_engine_edits_shows_and_exports_the_demonstration() {
    let home = tempfile::tempdir().unwrap();
    let new = takeo_engine::NewProject::default();
    let began = Instant::now();
    let (dir, p) =
        takeo_engine::demo_project(home.path(), &new, &mut |_| {}, &AtomicBool::new(false)).unwrap();
    println!("demonstration in {:?}", began.elapsed());
    let request = AutoRequest {
        options: takeo_core::autoedit::AutoEditOptions::default(),
        ..Default::default()
    };
    let raw = p.clone();
    let mut r = rig_on(
        Lang::PtBr,
        (1440.0, 900.0),
        1.0,
        (dir.clone(), p, Some(request)),
        Arc::new(super::engine::Native),
        Arc::new(Fake::default()),
        false,
    );
    let began = Instant::now();
    while r.h.state().e.auto.running() {
        assert!(
            began.elapsed() < Duration::from_secs(300),
            "the automatic edit never ends"
        );
        r.h.run_steps(1);
        std::thread::sleep(Duration::from_millis(30));
    }
    println!("edited in {:?}", began.elapsed());
    r.settle();
    r.shot("real-auto");
    r.click(t(K::SeeResult));
    r.d().play = Some(false);
    r.settle();
    assert!(!r.p().zooms.is_empty(), "the automatic edit made no zoom");
    let all = r.d().doc.duration();
    println!("{} s of video, {:?}", all / SEC, r.p().zooms.len());
    for k in 0..8 {
        r.at(all * (2 * k + 1) / 16);
        r.shot(&format!("real-{k}"));
    }
    // Playing really moves, and draws new pictures while it does.
    r.at(4 * SEC);
    let before = r.h.state_mut().e.preview.poll();
    r.d().play = Some(true);
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(2) {
        r.h.run_steps(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    let after = r.h.state_mut().e.preview.poll();
    println!(
        "played {} ms and drew {} pictures in 2 s",
        (after.position - before.position) / 1000,
        after.drawn - before.drawn
    );
    assert!(after.position > before.position && after.drawn > before.drawn + 2);
    r.d().play = Some(false);
    r.settle();

    r.d().add_full();
    let full = r.d().playhead;
    r.at(full + SEC);
    r.shot("real-full-screen");
    r.key(Modifiers::NONE, Key::B);
    let q = r.picture();
    r.drag(at(q, 0.3, 0.4), at(q, 0.6, 0.6));
    r.drag(at(q, 0.6, 0.35), at(q, 0.35, 0.65));
    r.key(Modifiers::NONE, Key::Enter);
    r.shot("real-board");
    r.key(Modifiers::NONE, Key::V);
    r.shot("real-theater");
    r.key(Modifiers::NONE, Key::V);

    // The document on the disk opens again just as it is here.
    r.h.state_mut().e.save().unwrap();
    let (_, read) = ProjectDir::open(&dir.dir).unwrap();
    assert_eq!(read, *r.p());
    assert_ne!(read, raw);

    // The whole way of an export, small so it is quick.
    let out = home.path().join("saida.mp4");
    let mut p = r.p().clone();
    let clip = p.clips.iter().position(|c| c.take_id().is_some()).unwrap();
    p.clips = vec![p.clips[clip].clone()];
    p.clips[0].range.end = p.clips[0].range.start + 6 * SEC;
    let s = ExportSettings {
        resolution: 360,
        fps: 30,
        ..p.export.clone()
    };
    let job = super::engine::Native.export(&dir, Arc::new(p), &s, &out).unwrap();
    let end = loop {
        if let Some(d) = job.progress().done {
            break d;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(end.unwrap(), out);
    assert!(std::fs::metadata(&out).unwrap().len() > 20_000);
}
