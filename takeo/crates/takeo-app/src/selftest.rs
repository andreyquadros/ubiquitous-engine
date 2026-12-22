//! `--self-test`: opens the program for real, goes through every screen and draws a composition on the same device
//! as the interface. For the machines that build the installers: a crash while starting, a missing library or a
//! shader that does not compile ends with an error code. It never touches what belongs to the person.

use crate::app::{App, Go, Screen};
use crate::platform::{Native, Picture, Platform};
use crate::settings::Settings;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_core::model::{Project, Take};
use takeo_engine::ProjectDir;

/// The real one, without writing settings and without asking the system for passwords.
struct Harmless;
impl Platform for Harmless {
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
}

/// Frames of each screen: the first lays out, the next ones have pictures and animations.
const FRAMES: u32 = 6;
/// Virtual machines without a graphics card take their time, but not this much.
const LIMIT: Duration = Duration::from_secs(120);

struct Run {
    app: App,
    step: usize,
    frames: u32,
    done: Arc<AtomicBool>,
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
            1 => self.app.go(ctx, Go::Record(None)),
            2 => {
                if let Some(r) = &self.app.recorder {
                    r.shared.close();
                }
            }
            _ => return false,
        }
        true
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
            self.done.store(true, Relaxed);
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

/// The exit code of the process.
pub fn run(options: eframe::NativeOptions) -> i32 {
    std::thread::spawn(|| {
        let started = Instant::now();
        while started.elapsed() < LIMIT {
            std::thread::sleep(Duration::from_millis(200));
        }
        eprintln!("self-test: no answer after {LIMIT:?}");
        std::process::exit(3);
    });
    let done = Arc::new(AtomicBool::new(false));
    let end = done.clone();
    let r = eframe::run_native(
        "Takeo",
        options,
        Box::new(move |cc| {
            let settings = Settings {
                projects: std::env::temp_dir().join("takeo-self-test"),
                ..Default::default()
            };
            let app = App::new(cc, Arc::new(Harmless), settings)?;
            let info = app.shell.gpu.adapter.get_info();
            println!("self-test: {} ({:?})", info.name, info.backend);
            Ok(Box::new(Run {
                app,
                step: 0,
                frames: 0,
                done: end,
            }))
        }),
    );
    match (r, done.load(Relaxed)) {
        (Ok(()), true) => {
            println!("self-test: ok");
            0
        }
        (Ok(()), false) => {
            eprintln!("self-test: closed before the end");
            2
        }
        (Err(e), _) => {
            eprintln!("self-test: {e}");
            1
        }
    }
}
