//! `--self-test`: opens the program for real, goes through every screen and draws a composition on the same device
//! as the interface. For the machines that build the installers: a crash while starting, a missing library or a
//! shader that does not compile ends with an error code. It never touches what belongs to the person.

use crate::app::{App, Go, Screen};
use crate::platform::{Native, Picture, Platform};
use crate::settings::{RecordPrefs, Settings};
use crate::update::Build;
use anyhow::Context;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::{
    CameraView, CaptureError, DeviceInfo, Extra, InkEvent, Missing, Permission, PermissionState,
    RecordConfig, RecordStatus, Recording,
};
use takeo_core::model::{Project, Take};
use takeo_core::time::SEC;
use takeo_engine::ProjectDir;

/// The real one, without writing settings, asking the system for passwords or looking for new versions.
#[derive(Default)]
pub struct Harmless {
    /// None of the machines that build the installers has a camera: with this there is one, and somebody in front of it.
    pub film: bool,
}
impl Platform for Harmless {
    fn cameras(&self) -> Result<Vec<DeviceInfo>, CaptureError> {
        if !self.film {
            return Native.cameras();
        }
        Ok(vec![DeviceInfo {
            id: "film".into(),
            name: "Film".into(),
            default: true,
        }])
    }
    fn preview_camera(&self, id: &str, view: CameraView) -> Result<Box<dyn Send>, CaptureError> {
        if !self.film {
            return Native.preview_camera(id, view);
        }
        Ok(Box::new(Film::roll(view)))
    }
    fn start(&self, mut cfg: RecordConfig) -> Result<Box<dyn Recording>, CaptureError> {
        if !self.film {
            return Native.start(cfg);
        }
        let camera = cfg.camera.take().and(cfg.view.take());
        Ok(Box::new(Filmed {
            real: Native.start(cfg)?,
            film: camera.map(Film::roll),
        }))
    }
    fn permission(&self, p: Permission) -> PermissionState {
        if self.film && p == Permission::Camera {
            return PermissionState::Granted;
        }
        Native.permission(p)
    }
    fn add_take(&self, d: &ProjectDir, p: Option<Project>, t: Take, s: &Settings) -> anyhow::Result<Project> {
        Native.add_take(d, p, t, s)
    }
    fn cover(&self, d: &ProjectDir, p: &Project, max: u32) -> anyhow::Result<Picture> {
        Native.cover(d, p, max)
    }
    fn load_key(&self, _: takeo_ai::Provider) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn save_key(&self, _: takeo_ai::Provider, _: &str) -> Result<(), String> {
        Err("self-test".into())
    }
    fn save_settings(&self, _: &Settings) -> anyhow::Result<()> {
        Ok(())
    }
    fn build(&self) -> Option<Build> {
        None
    }
}

/// Thirty pictures a second, until it is dropped.
struct Film(Arc<AtomicBool>);
impl Film {
    fn roll(view: CameraView) -> Self {
        let on = Arc::new(AtomicBool::new(true));
        let still = on.clone();
        std::thread::spawn(move || {
            for n in 0.. {
                if !still.load(Relaxed) {
                    return;
                }
                let (w, h, px) = person(n);
                view.show(w, h, px);
                std::thread::sleep(Duration::from_millis(33));
            }
        });
        Self(on)
    }
}
impl Drop for Film {
    fn drop(&mut self) {
        self.0.store(false, Relaxed);
    }
}
/// The screen is recorded; the camera is only seen.
struct Filmed {
    real: Box<dyn Recording>,
    film: Option<Film>,
}
impl Recording for Filmed {
    fn pause(&mut self) -> Result<(), CaptureError> {
        self.real.pause()
    }
    fn resume(&mut self) -> Result<(), CaptureError> {
        self.real.resume()
    }
    fn mark(&mut self) {
        self.real.mark();
    }
    fn draw(&mut self, e: InkEvent) {
        self.real.draw(e);
    }
    fn add(&mut self, what: Extra) -> Result<(), CaptureError> {
        self.real.add(what)
    }
    fn status(&self) -> RecordStatus {
        let mut s = self.real.status();
        if self.film.is_some() {
            s.parts.camera = true;
            // After a while somebody covers it, for there to be something to say.
            s.missing
                .extend((s.elapsed > 5 * SEC && !s.paused).then_some(Missing::Dark));
        }
        s
    }
    fn stop(self: Box<Self>) -> Result<Take, CaptureError> {
        self.real.stop()
    }
}
/// Somebody in front of a window, as a camera sees them.
pub fn person(n: u32) -> Picture {
    let (w, h) = (320u32, 180u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    let in_oval = |x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32| {
        ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) < 1.0
    };
    let sway = (n % 20) as f32 * 0.4;
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32, y as f32);
            let c = if in_oval(fx, fy, 160.0 + sway, 78.0, 27.0, 36.0) {
                [214u8, 164, 134]
            } else if in_oval(fx, fy, 160.0 + sway, 68.0, 34.0, 42.0) {
                [58, 40, 34]
            } else if in_oval(fx, fy, 160.0, 190.0, 78.0, 70.0) {
                [64, 104, 168]
            } else if x > 220 && y < 110 {
                [226, 236, 244]
            } else {
                [150, 142, 132 + (y / 6) as u8]
            };
            px.extend([c[0], c[1], c[2], 255]);
        }
    }
    (w, h, px)
}

/// Frames of each screen: the first lays out, the next ones have pictures and animations.
const FRAMES: u32 = 6;
/// Virtual machines without a graphics card take their time, but not this much.
const LIMIT: Duration = Duration::from_secs(240);
/// The recorder waits for the list of the displays, which comes from a thread.
const RECORDER: Duration = Duration::from_secs(20);

struct Run {
    app: App,
    step: usize,
    frames: u32,
    done: Done,
    /// Folder of the project it opens in the editor.
    project: PathBuf,
    asked: Instant,
    why: Option<String>,
}
impl Run {
    /// False after the last one.
    fn enter(&mut self, ctx: &egui::Context) -> bool {
        use crate::onboarding::Page;
        let pages = [Page::Welcome, Page::Permissions, Page::Voice, Page::Done];
        let mut n = self.step;
        if let Some(p) = pages.get(n) {
            self.app.screen = Screen::Onboarding;
            self.app.onboarding.go(*p);
            return true;
        }
        n -= pages.len();
        if let Some(t) = crate::prefs::TABS.get(n) {
            self.app.screen = Screen::Settings;
            self.app.prefs.tab = *t;
            return true;
        }
        n -= crate::prefs::TABS.len();
        match n {
            0 => self.app.screen = Screen::Home,
            1 => {
                if let Err(e) = self.compose() {
                    self.why = Some(format!("composition: {e:#}"));
                    return false;
                }
            }
            2 => self.app.go(ctx, Go::Open(self.project.clone())),
            // The editor opens on a thread and has time to draw.
            3..=8 => {}
            9 => {
                if self.app.editor.is_none() {
                    self.why = Some("the editor did not open".into());
                    return false;
                }
                self.app.go(ctx, Go::Home);
            }
            10 => {
                self.asked = Instant::now();
                self.app.go(ctx, Go::Record(None));
            }
            // The main window is hidden now: without the one of the recorder there is nothing on the screen.
            11 if !self.app.recorder.as_ref().is_some_and(|r| r.on_screen(ctx)) => {
                if self.asked.elapsed() > RECORDER {
                    self.why = Some("the recorder did not appear".into());
                    return false;
                }
                self.step -= 1;
            }
            // The camera, the microphone and the pictures come from threads too.
            11..=14 => {}
            15 => {
                if let Some(r) = &self.app.recorder {
                    r.shared.close();
                }
            }
            _ => return false,
        }
        true
    }
}
impl Run {
    /// The scene with most of what a video can have, on the device of the interface.
    fn compose(&mut self) -> anyhow::Result<()> {
        struct Nothing;
        impl takeo_render::FrameSource for Nothing {
            fn frame(
                &mut self,
                _: &takeo_core::scene::VideoRef,
            ) -> Option<std::sync::Arc<takeo_media::Nv12Frame>> {
                None
            }
        }
        let (project, telemetry) = takeo_core::demo::lesson();
        let scene = takeo_core::scene::SceneContext::new(Arc::new(project.clone()), &telemetry);
        let gpu = takeo_render::Gpu {
            device: self.app.shell.gpu.device.clone(),
            queue: self.app.shell.gpu.queue.clone(),
        };
        let dir = ProjectDir::create(&self.app.shell.settings.projects, "self-test")?;
        let mut renderer = takeo_render::Renderer::new(
            gpu,
            takeo_render::RendererOptions {
                base: dir.dir.clone(),
            },
        )?;
        for s in takeo_scenery::ALL {
            s.full().with_context(|| format!("landscape {}", s.slug))?;
        }
        for i in 1..5 {
            let frame = scene.frame(scene.duration() * i / 5, 640, 360, true);
            let px = renderer.render_rgba(&frame, &mut Nothing)?;
            let first = px.first_chunk::<4>().copied().unwrap_or_default();
            anyhow::ensure!(px.chunks(4).any(|p| p != first), "frame {i} came out empty");
        }
        dir.save(&project)?;
        self.project = dir.dir;
        Ok(())
    }
}
impl eframe::App for Run {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.app.logic(ctx, frame);
        ctx.request_repaint_of(egui::ViewportId::ROOT);
        self.frames += 1;
        if self.frames < FRAMES {
            return;
        }
        self.frames = 0;
        self.step += 1;
        if !self.enter(ctx) {
            match self.why.take() {
                Some(why) => eprintln!("self-test: {why}"),
                None => self.done.reached(),
            }
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
    }
    fn clear_color(&self, v: &egui::Visuals) -> [f32; 4] {
        self.app.clear_color(v)
    }
}

/// Whether what was going to be tried came to its end.
#[derive(Clone, Default)]
pub struct Done(Arc<AtomicBool>);
impl Done {
    pub fn reached(&self) {
        self.0.store(true, Relaxed);
    }
}

/// The exit code of the process.
pub fn run(options: eframe::NativeOptions) -> i32 {
    let record = Settings::default().record;
    open("self-test", options, Harmless::default(), record, |app, done| {
        Ok(Run {
            app,
            step: 0,
            frames: 0,
            done,
            project: PathBuf::new(),
            asked: Instant::now(),
            why: None,
        })
    })
}

/// The program, with nothing of what belongs to the person, driven by what `make` returns. The exit code.
pub fn open<A: eframe::App + 'static>(
    name: &'static str,
    options: eframe::NativeOptions,
    platform: Harmless,
    record: RecordPrefs,
    make: impl FnOnce(App, Done) -> anyhow::Result<A> + 'static,
) -> i32 {
    std::thread::spawn(move || {
        std::thread::sleep(LIMIT);
        eprintln!("{name}: no answer after {LIMIT:?}");
        std::process::exit(3);
    });
    let done = Done::default();
    let end = done.clone();
    let folder = std::env::temp_dir().join(format!("takeo-{name}-{}", std::process::id()));
    let made = folder.clone();
    let r = eframe::run_native(
        "Takeo",
        options,
        Box::new(move |cc| {
            let settings = Settings {
                projects: folder,
                record,
                ..Default::default()
            };
            let app = App::new(cc, Arc::new(platform), settings)?;
            let info = app.shell.gpu.adapter.get_info();
            println!("{name}: {} ({:?})", info.name, info.backend);
            #[cfg(target_os = "macos")]
            crate::quit::ask_before(&cc.egui_ctx, app.unfinished());
            Ok(Box::new(make(app, end)?))
        }),
    );
    let _ = std::fs::remove_dir_all(made);
    match (r, done.0.load(Relaxed)) {
        (Ok(()), true) => {
            println!("{name}: ok");
            0
        }
        (Ok(()), false) => {
            eprintln!("{name}: did not reach the end");
            2
        }
        (Err(e), _) => {
            eprintln!("{name}: {e}");
            1
        }
    }
}
