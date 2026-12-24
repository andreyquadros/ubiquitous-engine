//! `--rehearsal <folder>`: the recorder on a real screen, with nobody at the computer. It goes through a short
//! recording and the system takes a picture of the display at each moment, for somebody to look at: the controls and
//! the image of the camera have to be in them. Without a folder nothing is photographed and the windows are what they
//! are for everybody: then the recording must have nothing of them.
//!
//! In the middle of it a hand moves the controls and presses their buttons and the one of a notice, with the mouse of
//! the system, while another program is in front. The keyboard has to go back to that one each time.
//!
//! For the machines that build the installers. They have no camera, so it draws its own pictures.
//! `TAKEO_TEST_KEEP=<folder>` leaves there the picture of the video in which something of ours was found.

use crate::app::{App, Go};
use crate::platform::{Picture, Platform};
use crate::recorder::hotkeys::Action;
use crate::recorder::{Phase, Recorder, Reminder};
use crate::selftest::{self, Harmless};
use crate::settings::RecordPrefs;
use anyhow::{bail, ensure, Context};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use takeo_capture::{Missing, Permission, PermissionState, Source};
use takeo_core::geom::{Rect, Vec2};
use takeo_core::time::SEC;
use takeo_media::{convert::nv12_to_rgba, open_video, DecodeOptions};

struct Step {
    name: &'static str,
    ready: fn(&App, &egui::Context) -> bool,
    /// To be drawn, and for something to be recorded.
    still: Duration,
    /// What the hand does then.
    errands: &'static [Errand],
    then: fn(&Recorder),
}
#[derive(Debug, Clone, Copy)]
enum Errand {
    /// Moves the controls so far, by the dots.
    Drag(f32, f32),
    Walk(f32, f32),
    /// Lets go of them at once, and goes far away: they must not follow.
    Flick,
    /// "Pausar", or "Continuar".
    Pause,
    /// The button that closes the notice.
    Answer,
    /// The same, after a line that passed in that window, through which every click goes.
    AnswerAgain,
}
/// One of them, being done.
struct Hand {
    errand: Errand,
    since: Instant,
    /// The controls, the pause and what was being said, as they were.
    bar: Rect,
    paused: bool,
    said: Option<Reminder>,
    moves: Option<Child>,
    /// How many times each window had been drawn.
    drawn: [(&'static str, u64); 5],
    /// The system gave us the keyboard.
    took: bool,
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
        errands: &[],
        then: |r| r.action(Action::Record),
    },
    Step {
        name: "2-countdown",
        ready: |a, _| matches!(phase(a), Some(Phase::Countdown { .. })),
        still: SOON,
        errands: &[],
        then: |_| {},
    },
    Step {
        name: "3-recording",
        ready: |a, _| phase(a) == Some(Phase::Recording),
        still: Duration::from_secs(3),
        // Twice: the system keeps the mouse of the first time.
        errands: &[
            Errand::Drag(70.0, -90.0),
            Errand::Drag(-70.0, 90.0),
            Errand::Flick,
            Errand::Pause,
            Errand::Pause,
        ],
        then: |_| {},
    },
    Step {
        name: "4-notice",
        ready: |a, ctx| a.recorder.as_ref().is_some_and(|r| r.asking_at(ctx).is_some()),
        still: SOON,
        errands: &[Errand::Answer, Errand::AnswerAgain],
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
        errands: &[],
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
        errands: &[],
        then: |r| {
            r.shared.state().asking = None;
            r.action(Action::Pen);
        },
    },
    Step {
        name: "7-pen",
        ready: |a, _| a.recorder.as_ref().is_some_and(|r| r.shared.state().pen.drawing),
        still: SOON,
        errands: &[],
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
        errands: &[],
        then: |r| {
            r.action(Action::Board);
            r.action(Action::Record);
        },
    },
    Step {
        name: "9-editor",
        ready: |a, _| a.recorder.is_none() && a.editor.is_some(),
        still: SOON,
        errands: &[],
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
    /// Until what was photographed was looked at.
    seen: bool,
    hand: Option<Hand>,
    /// How many errands of this step are done.
    errands: usize,
    /// Where the pictures go.
    folder: Option<PathBuf>,
    /// The display without any of our windows.
    before: Picture,
    /// Where the controls and the image are, 0..1 of the display.
    ours: Vec<(&'static str, Rect)>,
    done: selftest::Done,
    over: bool,
    good: Vec<bool>,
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
            seen: false,
            hand: None,
            errands: 0,
            folder,
            before,
            ours: vec![],
            done,
            over: false,
            good: vec![],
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
        if self.seen {
            return self.go_on_by_hand(ctx, step);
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
        self.seen = true;
        Ok(false)
    }
    /// The errands of a step, one after the other, and then what leads to the next one.
    fn go_on_by_hand(&mut self, ctx: &egui::Context, step: &Step) -> anyhow::Result<bool> {
        if crate::trial::times() > 0 && step.name == "3-recording" {
            return self.trial(ctx);
        }
        if let Some(e) = step.errands.get(self.errands) {
            let r = self.app.recorder.as_ref().context("no recorder")?;
            let h = self.hand.get_or_insert_with(|| Hand::new(*e, r));
            if h.done(ctx, r)? {
                self.hand = None;
                self.errands += 1;
            }
            return Ok(false);
        }
        if let Some(r) = &self.app.recorder {
            (step.then)(r);
        }
        self.step += 1;
        (self.asked, self.there) = (Instant::now(), None);
        (self.seen, self.errands) = (false, 0);
        Ok(false)
    }
    /// Temporary.
    fn trial(&mut self, ctx: &egui::Context) -> anyhow::Result<bool> {
        use crate::trial;
        let (n, ways) = (trial::times(), trial::WAYS.len());
        let k = self.errands;
        if k == 0 && self.hand.is_none() {
            trial::listen();
        }
        // Each way so many times with a rest after the first steps, and so many without it.
        let (way, rest, i) = (k / (2 * n), (k / n).is_multiple_of(2), k % n);
        if way >= ways {
            for (w, name) in trial::WAYS.iter().enumerate() {
                for (r, what) in ["with a rest", "at once"].iter().enumerate() {
                    let all = &self.good[(w * 2 + r) * n..][..n];
                    let good = all.iter().filter(|g| **g).count();
                    println!("trial: {name} {what}: {good} of {n}");
                }
            }
            println!("rehearsal: ok");
            std::process::exit(0);
        }
        let r = self.app.recorder.as_ref().context("no recorder")?;
        let e = match (rest, i.is_multiple_of(2)) {
            (true, true) => Errand::Drag(70.0, -90.0),
            (true, false) => Errand::Drag(-70.0, 90.0),
            (false, true) => Errand::Walk(70.0, -90.0),
            (false, false) => Errand::Walk(-70.0, 90.0),
        };
        if self.hand.is_none() {
            trial::set_way(way);
            trial::begin();
        }
        let h = self.hand.get_or_insert_with(|| Hand::new(e, r));
        let ended = h
            .moves
            .as_mut()
            .is_some_and(|m| matches!(m.try_wait(), Ok(Some(_))));
        let good = h.done(ctx, r)?;
        if good || (ended && h.since.elapsed() > Duration::from_secs(7)) {
            let log = trial::end();
            println!("trial: {} {rest} {i}: {good}", trial::WAYS[way]);
            if !good || i == 0 {
                println!("::group::log");
                log.iter().for_each(|l| println!("{l}"));
                println!("::endgroup::");
            }
            self.good.push(good);
            self.hand = None;
            self.errands += 1;
        }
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
                if d >= 6.0 {
                    keep("before", &self.before)?;
                    keep("in-the-video", &video)?;
                    bail!("{name}: in the recording at {} s", t / SEC);
                }
            }
        }
        Ok(())
    }
}
/// As the red button does.
#[cfg(not(target_os = "macos"))]
fn leave(_: &App, ctx: &egui::Context) {
    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
}
/// With Cmd+Q, and something that would be lost. If macOS did not ask, the program would end in there, without
/// having said that all went well.
#[cfg(target_os = "macos")]
fn leave(app: &App, _: &egui::Context) {
    app.unfinished().store(true, std::sync::atomic::Ordering::Relaxed);
    crate::quit::quit();
    println!("rehearsal: Cmd+Q asked first");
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
                leave(&self.app, ctx);
            }
            // In the middle of a recording the window would not close.
            Err(e) => {
                eprintln!("rehearsal: {e:#}");
                self.app.recorder = None;
                let _ = std::fs::remove_dir_all(&self.app.shell.settings.projects);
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

impl Hand {
    fn new(errand: Errand, r: &Recorder) -> Self {
        if let Errand::AnswerAgain = errand {
            r.shared.mark();
            r.shared.say_again(Missing::Dark);
        }
        let s = r.shared.state();
        Self {
            errand,
            since: Instant::now(),
            bar: s.bar.at,
            paused: s.status.paused,
            said: None,
            moves: None,
            drawn: Default::default(),
            took: false,
        }
    }
    /// Begins as soon as there is something to press. True when it did what it had to, and the program in front has
    /// its keyboard again.
    fn done(&mut self, ctx: &egui::Context, r: &Recorder) -> anyhow::Result<bool> {
        let took = crate::focus::current().is_none();
        let (now, paused, said) = {
            let s = r.shared.state();
            (s.bar.at, s.status.paused, s.reminder())
        };
        let Some(moves) = &mut self.moves else {
            let [grip, pause] = r.handles();
            let (from, by) = match self.errand {
                Errand::Drag(x, y) | Errand::Walk(x, y) => (grip, Vec2::new(x, y)),
                Errand::Flick => (grip, Vec2::new(12.0, -12.0)),
                Errand::Pause => (pause, Vec2::default()),
                Errand::Answer | Errand::AnswerAgain => match r.fine_at(ctx) {
                    Some(at) => (at, Vec2::default()),
                    None if self.since.elapsed() < PATIENCE => return Ok(false),
                    None => bail!("{:?}: no notice", self.errand),
                },
            };
            let Some(mut c) = hand(from, by, &self.errand.gesture()) else {
                println!("rehearsal: {:?}: no hand on this system", self.errand);
                return Ok(true);
            };
            println!(
                "rehearsal: {:?} at {from:?}, nobody in front: {took}",
                self.errand
            );
            (self.since, self.said, self.drawn) = (Instant::now(), said, r.drawn(ctx));
            self.moves = Some(c.stdin(Stdio::null()).spawn().with_context(|| format!("{c:?}"))?);
            return Ok(false);
        };
        self.took |= took;
        let ended = moves.try_wait()?;
        let far = |x: f32, y: f32| (now.x - self.bar.x - x).abs().max((now.y - self.bar.y - y).abs());
        let did = match self.errand {
            // Not all of the way: what the hand walked until the system had the window is lost.
            Errand::Drag(x, y) | Errand::Walk(x, y) => far(x, y) < 40.0,
            Errand::Flick => far(0.0, 0.0) < 40.0,
            Errand::Pause => paused != self.paused,
            Errand::Answer | Errand::AnswerAgain => said != self.said,
        };
        let back = !took || cfg!(target_os = "linux");
        if ended.is_some() && did && back {
            let (e, t, took) = (self.errand, self.since.elapsed(), self.took);
            println!("rehearsal: {e:?}, done in {t:.1?}, the keyboard was taken: {took}");
            return Ok(true);
        }
        ensure!(
            self.since.elapsed() < PATIENCE,
            "{:?}: done {did}, from {:?} to {now:?}, the hand {ended:?}, the keyboard was taken {} and is back {back}, \
             drawn {:?} times and then {:?}",
            self.errand,
            self.bar,
            self.took,
            self.drawn,
            r.drawn(ctx)
        );
        Ok(false)
    }
}
impl Errand {
    /// What the hand does: `m` goes so many hundredths of the way, `d` and `u` press the button and let it go, and `w`
    /// waits so many seconds.
    fn gesture(self) -> String {
        let way = |to: std::ops::RangeInclusive<usize>, by| {
            to.step_by(by).map(|k| format!("m{k} w0.03 ")).collect::<String>()
        };
        let what = match self {
            // At once, and the window goes along from the moment the program answers: later on a slow machine.
            Self::Drag(..) => format!("d m12 w1 {}w0.2 u", way(16..=100, 4)),
            Self::Walk(..) => format!("d {}w0.2 u", way(2..=100, 2)),
            Self::Flick => format!("d m100 u {}w1", way(200..=2000, 100)),
            // What is pressed as soon as it comes was meant for something else.
            _ => "w0.5 d w0.2 u".into(),
        };
        format!("m0 w0.05 m0 w0.05 {what}")
    }
}
/// The mouse of the system, moved by one of its tools.
#[cfg(target_os = "macos")]
fn hand(from: Vec2, by: Vec2, gesture: &str) -> Option<Command> {
    const MOVES: &str = "
        ObjC.import('CoreGraphics');
        const all = $.NSProcessInfo.processInfo.environment.objectForKey('MOVE').js.split(' ');
        const [x, y, dx, dy] = all.splice(0, 4).map(Number);
        let k = 0, down = false;
        const post = kind => $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent($(), kind,
            $.CGPointMake(x + dx * k, y + dy * k), $.kCGMouseButtonLeft));
        for (const s of all) {
            const v = Number(s.slice(1));
            if (s[0] == 'w') { delay(v); continue; }
            if (s[0] == 'm') { k = v / 100; post(down ? $.kCGEventLeftMouseDragged : $.kCGEventMouseMoved); continue; }
            down = s[0] == 'd';
            post(down ? $.kCGEventLeftMouseDown : $.kCGEventLeftMouseUp);
        }";
    let mut c = Command::new("osascript");
    c.args(["-l", "JavaScript", "-e", MOVES]);
    c.env(
        "MOVE",
        format!("{} {} {} {} {gesture}", from.x, from.y, by.x, by.y),
    );
    Some(c)
}
#[cfg(windows)]
fn hand(from: Vec2, by: Vec2, gesture: &str) -> Option<Command> {
    const MOVES: &str = "
        Add-Type -Namespace T -Name U -MemberDefinition '
            [DllImport(\"user32.dll\")] public static extern bool SetCursorPos(int x, int y);
            [DllImport(\"user32.dll\")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);'
        function number($t) { [double]::Parse($t, [cultureinfo]::InvariantCulture) }
        $x, $y, $dx, $dy, $all = $env:MOVE.Split(' ')
        $x, $y, $dx, $dy = $x, $y, $dx, $dy | % { number $_ }
        foreach ($s in $all) {
            if ($s -eq 'd') { [T.U]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); continue }
            if ($s -eq 'u') { [T.U]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); continue }
            $v = number $s.Substring(1)
            if ($s[0] -eq 'w') { Start-Sleep -Milliseconds (1000 * $v); continue }
            [void][T.U]::SetCursorPos($x + $dx * $v / 100, $y + $dy * $v / 100)
        }";
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-Command", MOVES]);
    c.env(
        "MOVE",
        format!("{} {} {} {} {gesture}", from.x, from.y, by.x, by.y),
    );
    Some(c)
}
#[cfg(not(any(windows, target_os = "macos")))]
fn hand(from: Vec2, by: Vec2, gesture: &str) -> Option<Command> {
    const MOVES: &str = "
        command -v xdotool >/dev/null || exit 1
        x=$1 y=$2 dx=$3 dy=$4
        for s in $5; do
            v=${s#?}
            case $s in
                d) xdotool mousedown 1 ;;
                u) xdotool mouseup 1 ;;
                w*) sleep $v ;;
                m*) xdotool mousemove $((x + dx * v / 100)) $((y + dy * v / 100)) ;;
            esac
        done";
    let there = Command::new("xdotool").arg("version").output().is_ok();
    let mut c = Command::new("sh");
    c.args(["-c", MOVES, "hand"]);
    c.args([from.x, from.y, by.x, by.y].map(|v| (v.round() as i32).to_string()));
    c.arg(gesture);
    there.then_some(c)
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
/// `TAKEO_TEST_KEEP=<folder>` leaves there what is wrong, to look at it.
fn keep(name: &str, (w, h, px): &Picture) -> anyhow::Result<()> {
    if let Some(to) = std::env::var_os("TAKEO_TEST_KEEP").map(PathBuf::from) {
        std::fs::create_dir_all(&to)?;
        let all = image::RgbaImage::from_raw(*w, *h, px.clone()).context("no picture")?;
        let all = image::DynamicImage::ImageRgba8(all).to_rgb8();
        all.save(to.join(name).with_extension("jpg"))?;
    }
    Ok(())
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
