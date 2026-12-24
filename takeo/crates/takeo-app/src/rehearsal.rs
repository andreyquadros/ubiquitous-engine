//! `--rehearsal <folder>`: the recorder on a real screen, with nobody at the computer. It goes through a short
//! recording and the system takes a picture of the display at each moment, for somebody to look at: the controls and
//! the image of the camera have to be in them. Without a folder nothing is photographed and the windows are what they
//! are for everybody: then the recording must have nothing of them.
//!
//! For the machines that build the installers. They have no camera, so it draws its own pictures.

use crate::app::{App, Go};
use crate::platform::{Picture, Platform};
use crate::recorder::hotkeys::Action;
use crate::recorder::{Phase, Recorder};
use crate::selftest::{self, Harmless};
use crate::settings::RecordPrefs;
use anyhow::{bail, ensure, Context};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use takeo_capture::{Permission, PermissionState, Source};
use takeo_core::geom::Rect;
use takeo_core::time::SEC;
use takeo_media::{convert::nv12_to_rgba, open_video, DecodeOptions};

struct Step {
    name: &'static str,
    ready: fn(&App, &egui::Context) -> bool,
    /// To be drawn, and for something to be recorded.
    still: Duration,
    then: fn(&Recorder),
}
const SOON: Duration = Duration::from_millis(1200);
const STEPS: [Step; 9] = [
    Step {
        name: "1-card",
        // Nothing is recorded before the cameras and the microphones of the computer are known.
        ready: |a, ctx| {
            a.recorder
                .as_ref()
                .is_some_and(|r| r.on_screen(ctx) && r.shared.state().listed)
        },
        still: Duration::from_secs(4),
        then: |r| r.action(Action::Record),
    },
    Step {
        name: "2-countdown",
        ready: |a, _| matches!(phase(a), Some(Phase::Countdown { .. })),
        still: SOON,
        then: |_| {},
    },
    Step {
        name: "3-recording",
        ready: |a, _| phase(a) == Some(Phase::Recording),
        still: Duration::from_secs(3),
        then: |_| {},
    },
    Step {
        name: "4-notice",
        ready: |a, ctx| a.recorder.as_ref().is_some_and(|r| r.asking_at(ctx).is_some()),
        still: SOON,
        then: |r| r.action(Action::Pause),
    },
    Step {
        name: "5-paused",
        ready: |a, _| {
            a.recorder
                .as_ref()
                .is_some_and(|r| r.shared.state().status.paused)
        },
        still: SOON,
        then: |r| {
            r.action(Action::Pause);
            r.action(Action::Restart);
        },
    },
    Step {
        name: "6-start-over",
        ready: |a, _| {
            a.recorder
                .as_ref()
                .is_some_and(|r| r.shared.state().asking.is_some())
        },
        still: SOON,
        then: |r| {
            r.shared.state().asking = None;
            r.action(Action::Pen);
        },
    },
    Step {
        name: "7-pen",
        ready: |a, _| a.recorder.as_ref().is_some_and(|r| r.shared.state().pen.drawing),
        still: SOON,
        then: |r| {
            r.action(Action::Pen);
            r.action(Action::Board);
        },
    },
    Step {
        name: "8-whiteboard",
        ready: |a, _| {
            a.recorder
                .as_ref()
                .is_some_and(|r| r.shared.state().pen.board.is_some())
        },
        still: SOON,
        then: |r| {
            r.action(Action::Board);
            r.action(Action::Record);
        },
    },
    Step {
        name: "9-editor",
        ready: |a, _| a.recorder.is_none() && a.editor.is_some(),
        still: SOON,
        then: |_| {},
    },
];
/// Saving is the longest, on a machine without a video encoder.
const PATIENCE: Duration = Duration::from_secs(60);

fn phase(a: &App) -> Option<Phase> {
    a.recorder.as_ref().map(Recorder::phase)
}

pub struct Run {
    app: App,
    step: usize,
    /// Since when the current step is waited for, and since when it is there.
    asked: Instant,
    there: Option<Instant>,
    /// How many times each window had been drawn at that moment.
    drawn: [(&'static str, u64); 5],
    photo: Option<std::thread::JoinHandle<anyhow::Result<Picture>>>,
    /// Where the pictures go.
    folder: Option<PathBuf>,
    /// The display without any of our windows.
    before: Picture,
    /// Where the controls and the image are, 0..1 of the display.
    ours: Vec<(&'static str, Rect)>,
    done: selftest::Done,
    over: bool,
}
impl Run {
    pub fn new(app: App, folder: Option<PathBuf>, done: selftest::Done) -> anyhow::Result<Self> {
        let all = takeo_capture::displays()?;
        let main = all.iter().find(|d| d.primary).context("no display")?;
        let before = takeo_capture::thumbnail(&Source::Display(main.id), 1024)?;
        if let Some(f) = &folder {
            std::fs::create_dir_all(f)?;
            takeo_capture::let_others_see();
        }
        Ok(Self {
            app,
            step: 0,
            asked: Instant::now(),
            there: None,
            drawn: Default::default(),
            photo: None,
            folder,
            before,
            ours: vec![],
            done,
            over: false,
        })
    }
    /// True after the last step.
    fn go_on(&mut self, ctx: &egui::Context) -> anyhow::Result<bool> {
        let Some(step) = STEPS.get(self.step) else {
            return Ok(true);
        };
        let Some(there) = self.there else {
            if (step.ready)(&self.app, ctx) {
                self.there = Some(Instant::now());
                self.drawn = self
                    .app
                    .recorder
                    .as_ref()
                    .map(|r| r.drawn(ctx))
                    .unwrap_or_default();
            } else if self.asked.elapsed() > PATIENCE {
                bail!("{} did not come: {:?}", step.name, phase(&self.app));
            }
            return Ok(false);
        };
        if there.elapsed() < step.still {
            return Ok(false);
        }
        if let (Some(f), None) = (&self.folder, &self.photo) {
            let to = f.join(step.name);
            self.photo = Some(std::thread::spawn(move || photograph(&to)));
        }
        if self.photo.as_ref().is_some_and(|p| !p.is_finished()) {
            return Ok(false);
        }
        let photo = self
            .photo
            .take()
            .map(|p| p.join().expect("a photograph"))
            .transpose()?;
        if let ("2-countdown" | "7-pen", Some(p)) = (step.name, &photo) {
            // On Linux it takes a compositor, which a bare display has not.
            let (before, now) = (light(&self.before), light(p));
            println!("rehearsal: {}, light {now:.0} of {before:.0}", step.name);
            let seen = cfg!(target_os = "linux") || now > before * 0.5;
            ensure!(seen, "{}: the screen is not seen behind it", step.name);
        }
        if let Some(r) = &self.app.recorder {
            let mut now = r.drawn(ctx);
            for (n, before) in now.iter_mut().zip(self.drawn) {
                n.1 -= before.1.min(n.1);
            }
            println!(
                "rehearsal: {}, drawn in {:.1?}: {now:?}",
                step.name,
                there.elapsed()
            );
            let alive = step.name != "3-recording" || now[0].1 >= 3;
            ensure!(alive, "the clock stands still");
        }
        if matches!(step.name, "3-recording" | "4-notice") {
            let notice = (step.name == "4-notice").then_some(ctx);
            self.look(photo.as_ref(), notice)?;
        }
        if let Some(r) = &self.app.recorder {
            (step.then)(r);
        }
        self.step += 1;
        (self.asked, self.there) = (Instant::now(), None);
        Ok(false)
    }
    /// Where our windows are, and that they are really on the screen. The notice too, when it is time for it.
    fn look(&mut self, photo: Option<&Picture>, notice: Option<&egui::Context>) -> anyhow::Result<()> {
        let r = self.app.recorder.as_ref().context("no recorder")?;
        let notice = notice.map(|ctx| r.asking_at(ctx).context("no notice"));
        let s = r.shared.state();
        println!("rehearsal: {:?}, {:?}", s.parts, s.status);
        let d = s.on_display;
        let part = |r: Rect| Rect::new((r.x - d.x) / d.w, (r.y - d.y) / d.h, r.w / d.w, r.h / d.h);
        self.ours = vec![("the controls", part(s.bar.at)), ("the image", part(s.face.at))];
        if let Some(at) = notice {
            self.ours.push(("the notice", part(at?)));
        }
        for (name, at) in &self.ours {
            ensure!(
                at.x >= 0.0 && at.y >= 0.0 && at.x + at.w <= 1.001 && at.y + at.h <= 1.001,
                "{name}: outside of the display, {at:?}"
            );
            if let Some(p) = photo {
                let d = difference(&self.before, p, *at);
                println!("rehearsal: {name} at {at:?}, different by {d:.1}");
                ensure!(d > 8.0, "{name}: not on the screen");
            }
        }
        Ok(())
    }
    /// Nothing of ours may be in what was recorded: not the controls, nor what covers the screen with the pen.
    fn check(&self, projects: &Path) -> anyhow::Result<()> {
        let all = std::fs::read_dir(projects)?.flatten();
        let mut takes = all.map(|d| d.path().join("take-1-screen.mp4"));
        let take = takes.find(|t| t.exists()).context("no recording")?;
        let mut v = open_video(&take, DecodeOptions { max_size: Some(1024) })?;
        for t in (1..v.info().duration / SEC).map(|s| s * SEC) {
            v.seek(t)?;
            let f = v.next_frame()?.context("no picture")?;
            let video = (f.width, f.height, nv12_to_rgba(&f)?);
            for (name, at) in &self.ours {
                let d = difference(&self.before, &video, *at);
                println!(
                    "rehearsal: {name} in the video at {} s, different by {d:.1}",
                    t / SEC
                );
                ensure!(d < 6.0, "{name}: in the recording");
            }
        }
        Ok(())
    }
}
impl eframe::App for Run {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.app.logic(ctx, frame);
        if self.over {
            return;
        }
        if self.step == 0 && self.app.recorder.is_none() {
            self.app.go(ctx, Go::Record(None));
        }
        ctx.request_repaint_after_for(Duration::from_millis(50), egui::ViewportId::ROOT);
        let end = self.go_on(ctx).and_then(|last| {
            if last {
                // The windows are only hidden from others when nobody takes pictures of them.
                if self.folder.is_none() {
                    self.check(&self.app.shell.settings.projects)?;
                }
                self.done.reached();
            }
            Ok(last)
        });
        match end {
            Ok(false) => {}
            Ok(true) => {
                self.over = true;
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
            }
            // In the middle of a recording the window would not close.
            Err(e) => {
                eprintln!("rehearsal: {e:#}");
                std::process::exit(2);
            }
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
    }
    fn clear_color(&self, v: &egui::Visuals) -> [f32; 4] {
        self.app.clear_color(v)
    }
}

/// Of everything on the main display, by a tool of the system. A small copy stays in the folder.
fn photograph(to: &Path) -> anyhow::Result<Picture> {
    let png = to.with_extension("png");
    let mut c = if cfg!(windows) {
        let mut c = Command::new("powershell");
        let script = "Add-Type -AssemblyName System.Windows.Forms, System.Drawing
            $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
            $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
            [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
            $i.Save($env:TO)";
        c.args(["-NoProfile", "-Command", script]).env("TO", &png);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("screencapture");
        c.args(["-x", "-m"]).arg(&png);
        c
    } else {
        let mut c = Command::new("import");
        c.args(["-window", "root"]).arg(&png);
        c
    };
    let out = c.output().with_context(|| format!("{c:?}"))?;
    ensure!(
        out.status.success(),
        "{c:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let all = image::open(&png)?;
    let small = all.thumbnail(1440, 1440).to_rgb8();
    small.save(to.with_extension("jpg"))?;
    std::fs::remove_file(&png)?;
    let all = all.to_rgba8();
    Ok((all.width(), all.height(), all.into_raw()))
}
/// How bright a picture is, 0..255 on average.
fn light(p: &Picture) -> f32 {
    let black = (p.0, p.1, vec![0; p.2.len()]);
    difference(p, &black, Rect::UNIT)
}
/// How much a part of the display changed from one picture to the other, 0..255 on average.
fn difference(a: &Picture, b: &Picture, part: Rect) -> f32 {
    let at = |(w, h, px): &Picture, x: f32, y: f32| {
        let nth = |v: f32, n: u32| ((v * n as f32) as usize).min(n as usize - 1);
        let i = (nth(y, *h) * *w as usize + nth(x, *w)) * 4;
        px[i] as f32 * 0.3 + px[i + 1] as f32 * 0.59 + px[i + 2] as f32 * 0.11
    };
    const N: usize = 48;
    let k = |i: usize| (i as f32 + 0.5) / N as f32;
    let all = (0..N * N).map(|i| {
        let (x, y) = (part.x + part.w * k(i % N), part.y + part.h * k(i / N));
        (at(a, x, y) - at(b, x, y)).abs()
    });
    all.sum::<f32>() / (N * N) as f32
}

/// The exit code of the process.
pub fn run(options: eframe::NativeOptions, folder: Option<PathBuf>) -> i32 {
    let film = Harmless { film: true };
    let record = RecordPrefs {
        camera_on: true,
        mic_on: film.permission(Permission::Microphone) == PermissionState::Granted,
        // What is said comes later, when the camera is covered.
        no_mic_is_fine: true,
        countdown: 3,
        ..Default::default()
    };
    selftest::open("rehearsal", options, film, record, |app, done| {
        Run::new(app, folder, done)
    })
}
