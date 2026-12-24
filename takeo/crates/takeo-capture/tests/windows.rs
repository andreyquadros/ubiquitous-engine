//! Recordings of the real screen. A machine without a usable capture (no session, no Media Foundation) says that it
//! skipped, unless `TAKEO_REQUIRE_CAPTURE` is set.
#![cfg(target_os = "windows")]

mod common;

use common::{assert_recorded, tone, wait, Player};
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use takeo_capture::*;
use takeo_core::geom::Rect;
use takeo_core::model::Take;
use takeo_core::telemetry::Telemetry;
use takeo_media::{os, Nv12Frame};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// There is one screen, one pointer and one keyboard.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    // SAFETY: changes only this thread, which ends with its test.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    ONE.lock().unwrap_or_else(|p| p.into_inner())
}
fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// Shows a window of one colour until told to close. Orders: `move x y w h`, `minimise`, `restore`, `close`.
fn show_window(colour: u32, title: &str, orders: std::sync::mpsc::Receiver<String>) {
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_DESTROY {
            // SAFETY: ends the loop of this thread.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        // SAFETY: passes on exactly what was received.
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    // SAFETY: the strings outlive the calls, and window and loop belong to this thread.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let module: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: module,
            hbrBackground: CreateSolidBrush(COLORREF(colour)),
            lpszClassName: w!("TakeoTest"),
            ..Default::default()
        };
        assert!(RegisterClassW(&class) != 0);
        let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let h = CreateWindowExW(
            WS_EX_TOPMOST,
            w!("TakeoTest"),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100,
            100,
            400,
            300,
            None,
            None,
            Some(module),
            None,
        )
        .unwrap();
        let mut m = MSG::default();
        loop {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let order = match orders.try_recv() {
                Ok(o) => o,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    sleep(5);
                    continue;
                }
                // The test is gone.
                Err(_) => "close".into(),
            };
            let n: Vec<i32> = order.split(' ').skip(1).map(|v| v.parse().unwrap()).collect();
            match order.split(' ').next() {
                Some("move") => MoveWindow(h, n[0], n[1], n[2], n[3], true).unwrap(),
                Some("minimise") => drop(ShowWindow(h, SW_MINIMIZE)),
                Some("restore") => drop(ShowWindow(h, SW_RESTORE)),
                _ => DestroyWindow(h).unwrap(),
            }
        }
    }
}
/// Not a test: the other program whose window is recorded.
#[test]
#[ignore = "started by the other tests"]
fn helper_window() {
    let Ok(title) = std::env::var("TAKEO_TEST_WINDOW") else {
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = tx.send(l);
        }
    });
    show_window(0x0000_C000, &title, rx);
}
struct Helper(Child, u64);
impl Helper {
    /// A green window of another process.
    fn new() -> Self {
        let title = format!("Takeo teste {}", std::process::id());
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "helper_window"])
            .env("TAKEO_TEST_WINDOW", &title)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut me = Self(child, 0);
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if let Some(w) = windows().unwrap().into_iter().find(|w| w.title == title) {
                assert!(w.bounds.w > 300.0 && w.bounds.h > 200.0, "{w:?}");
                assert!(!w.app.is_empty());
                me.1 = w.id;
                sleep(300);
                return me;
            }
            sleep(50);
        }
        panic!("the window of the other process was not listed: {:?}", windows());
    }
    fn say(&mut self, order: &str) {
        writeln!(self.0.stdin.as_mut().unwrap(), "{order}").unwrap();
    }
    fn bounds(&self) -> Rect {
        windows()
            .unwrap()
            .into_iter()
            .find(|w| w.id == self.1)
            .unwrap()
            .bounds
    }
}
impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn config(source: Source, dir: &Path, sound: bool) -> RecordConfig {
    RecordConfig {
        source,
        fps: 30,
        camera: None,
        mic: None,
        system_audio: sound,
        mind_system: true,
        dir: dir.into(),
        prefix: "take-1".into(),
        view: None,
    }
}
/// `None` says that this machine cannot record.
fn try_start(cfg: RecordConfig) -> Option<Box<dyn Recording>> {
    let dir = cfg.dir.clone();
    match start(cfg) {
        Ok(r) => Some(r),
        Err(e) => {
            let left: Vec<_> = std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .map(|f| f.file_name())
                .collect();
            assert!(left.is_empty(), "a failed start left files behind: {left:?}");
            assert!(
                std::env::var_os("TAKEO_REQUIRE_CAPTURE").is_none(),
                "no capture: {e}"
            );
            eprintln!("SKIPPED: this machine has no usable screen capture: {e}");
            None
        }
    }
}
fn frames(dir: &Path, t: &Take) -> Vec<std::sync::Arc<Nv12Frame>> {
    let path = dir.join(&t.screen.path);
    let info = os::probe(&path).unwrap();
    println!("{t:?}\n{info:?}");
    assert_eq!((info.width, info.height), (t.width, t.height));
    assert!(!info.has_audio);
    assert!(
        (info.duration - t.duration).abs() < 100_000,
        "the file lasts {} and the take {}",
        info.duration,
        t.duration
    );
    let mut d = os::open_video(&path, Default::default()).unwrap();
    let mut v = vec![];
    while let Some(f) = d.next_frame().unwrap() {
        v.push(f);
    }
    assert!(v.windows(2).all(|p| p[0].pts < p[1].pts));
    assert_eq!(v[0].pts, 0);
    v
}
fn telemetry(dir: &Path, t: &Take) -> Telemetry {
    serde_json::from_slice(&std::fs::read(dir.join(t.telemetry.as_ref().unwrap())).unwrap()).unwrap()
}
/// Y, Cb and Cr at a point given in 0..1.
fn at(f: &Nv12Frame, x: f32, y: f32) -> [u8; 3] {
    let (x, y) = ((x * f.width as f32) as usize, (y * f.height as f32) as usize);
    let uv = y / 2 * f.uv_stride as usize + x / 2 * 2;
    [f.y[y * f.y_stride as usize + x], f.uv[uv], f.uv[uv + 1]]
}
fn like(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 14)
}
/// 0x00C000 in BT.709.
const GREEN: [u8; 3] = [134, 63, 52];
const MAGENTA: [u8; 3] = [78, 214, 230];
const BLACK: [u8; 3] = [16, 128, 128];

fn point(x: f32, y: f32) {
    // SAFETY: plain numbers.
    unsafe { SetCursorPos(x as i32, y as i32) }.unwrap();
    sleep(100);
}

#[test]
fn sources_are_listed() {
    let _one = alone();
    let d = displays().unwrap();
    println!("{d:#?}\n{:#?}", windows().unwrap());
    println!("{:#?}\n{:#?}", cameras(), microphones());
    for p in [
        Permission::Screen,
        Permission::Input,
        Permission::Camera,
        Permission::Microphone,
    ] {
        println!("{p:?}: {:?}", permission(p));
    }
    assert_eq!(d.iter().filter(|d| d.primary).count(), 1);
    assert!(d
        .iter()
        .all(|d| d.width > 0 && d.bounds.w == d.width as f32 && d.scale >= 1.0));
    let (w, h, px) = thumbnail(&Source::Display(d[0].id), 200).unwrap();
    assert!(w.max(h) <= 200 && px.len() == (w * h * 4) as usize);
    assert!(px.chunks(4).all(|p| p[3] == 255));
}

#[test]
fn what_does_not_exist_is_refused() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    for s in [Source::Window(0xDEAD_BEEF), Source::Display(1)] {
        assert!(
            matches!(thumbnail(&s, 100), Err(CaptureError::SourceGone)),
            "{s:?}"
        );
        assert!(matches!(
            start(config(s, dir.path(), true)),
            Err(CaptureError::SourceGone)
        ));
    }
    let display = displays().unwrap()[0].id;
    let rect = Rect::new(0.5, 0.5, 0.0, 0.1);
    assert!(start(config(Source::Region { display, rect }, dir.path(), true)).is_err());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_camera_that_does_not_exist_is_an_error_and_shows_nothing() {
    let _one = alone();
    let view = CameraView::default();
    view.show(1, 1, vec![9; 4]);
    let e = preview_camera("nada", view.clone()).err().unwrap();
    let expected = matches!(
        e,
        CaptureError::Device(_) | CaptureError::Permission(Permission::Camera)
    );
    assert!(expected, "{e}");
    assert!(view.latest().is_none(), "nobody films that face any more");
}

/// Twice, because a recording opens the camera right after its preview, and Windows gives it to one at a time.
#[test]
fn a_camera_is_seen_while_it_is_open() {
    let _one = alone();
    let Some(camera) = cameras().ok().and_then(|c| c.into_iter().next()) else {
        eprintln!("SKIPPED: no camera");
        return;
    };
    for _ in 0..2 {
        let view = CameraView::default();
        let from = Instant::now();
        let preview = preview_camera(&camera.id, view.clone()).unwrap();
        let first = view.latest().unwrap();
        println!(
            "{camera:?}: {}x{} after {:?}",
            first.width,
            first.height,
            from.elapsed()
        );
        assert!(first.width.max(first.height) <= 640);
        sleep(1000);
        assert!(view.latest().unwrap().number > first.number);
        let from = Instant::now();
        drop(preview);
        println!("closed in {:?}", from.elapsed());
        let last = view.latest().unwrap().number;
        sleep(300);
        assert_eq!(view.latest().unwrap().number, last);
    }
}

#[test]
fn the_sound_of_the_computer_has_a_level() {
    let _one = alone();
    match listen_system() {
        Ok(l) => {
            sleep(300);
            assert!((0.0..=1.0).contains(&l.level()));
        }
        Err(e) => eprintln!("SKIPPED: {e}"),
    }
}

#[test]
fn a_window_has_a_thumbnail() {
    let _one = alone();
    let h = Helper::new();
    let (w, hh, px) = thumbnail(&Source::Window(h.1), 200).unwrap();
    let i = ((hh * 3 / 4 * w + w / 2) * 4) as usize;
    assert_eq!(px[i..i + 4], [0, 0xC0, 0, 255], "{w}x{hh}");
}

/// The same window, seen on the screen.
#[test]
fn a_region_has_a_thumbnail() {
    let _one = alone();
    let h = Helper::new();
    let d = displays().unwrap().into_iter().find(|d| d.primary).unwrap();
    let b = h.bounds();
    let rect = Rect::new(
        (b.x + b.w * 0.25 - d.bounds.x) / d.bounds.w,
        (b.y + b.h * 0.5 - d.bounds.y) / d.bounds.h,
        b.w * 0.5 / d.bounds.w,
        b.h * 0.25 / d.bounds.h,
    );
    let source = Source::Region { display: d.id, rect };
    let (w, hh, px) = thumbnail(&source, 100).unwrap();
    assert!(w == 100 && (30..=45).contains(&hh), "{w}x{hh}");
    assert!(px.chunks(4).all(|p| p == [0, 0xC0, 0, 255]), "{:?}", &px[..8]);
}

/// The screen for two seconds, with a pause in the middle, another program and a window of our own.
#[test]
fn display_recording() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let display = displays().unwrap().into_iter().find(|d| d.primary).unwrap();
    let mut other = Helper::new();
    other.say("move 50 50 400 300");
    let (own, own_rx) = std::sync::mpsc::channel();
    let ours = std::thread::spawn(move || show_window(0x00FF_00FF, "nosso", own_rx));
    own.send("move 500 50 200 300".to_string()).unwrap();
    sleep(500);
    assert!(
        windows().unwrap().iter().all(|w| w.title != "nosso"),
        "our own windows are not listed"
    );

    let Some(mut r) = try_start(config(Source::Display(display.id), dir.path(), true)) else {
        return;
    };
    let from = Instant::now();
    point(display.width as f32 / 2.0, display.height as f32 / 4.0);
    // Something that moves.
    for i in 0..20 {
        other.say(&format!("move {} 50 400 300", 50 + i % 2 * 10));
        sleep(40);
    }
    r.pause().unwrap();
    let (paused, before) = (Instant::now(), r.status().elapsed);
    sleep(700);
    assert!(r.status().paused);
    assert_eq!(r.status().elapsed, before);
    r.resume().unwrap();
    let paused = paused.elapsed();
    r.mark();
    sleep(1100);
    let s = r.status();
    println!("{s:?}");
    assert_eq!(s.failure, None);
    let t = r.stop().unwrap();
    let lasted = (from.elapsed() - paused).as_micros() as i64;
    let _ = own.send("close".into());
    ours.join().unwrap();

    assert!(
        t.duration <= lasted + 100_000 && t.duration > 1_800_000,
        "{} of {lasted}",
        t.duration
    );
    let v = frames(dir.path(), &t);
    assert!(v.len() >= 8, "only {} pictures", v.len());
    let (w, h) = (display.width as f32, display.height as f32);
    let last = v.last().unwrap();
    assert!(
        like(at(last, 250.0 / w, 250.0 / h), GREEN),
        "{:?}",
        at(last, 250.0 / w, 250.0 / h)
    );
    for f in &v {
        let p = at(f, 600.0 / w, 250.0 / h);
        assert!(!like(p, MAGENTA), "our own window was recorded at {}", f.pts);
    }
    let tel = telemetry(dir.path(), &t);
    assert!(
        tel.cursor
            .iter()
            .any(|c| (c.x - 0.5).abs() < 0.01 && (c.y - 0.25).abs() < 0.01),
        "{:?}",
        tel.cursor
    );
    assert_eq!(tel.marks.len(), 1);
}

/// The brightness of the picture in a few characters, for the log.
fn map(f: &Nv12Frame) -> String {
    (0..12)
        .map(|y| {
            let row = |x: i32| at(f, (x as f32 + 0.5) / 24.0, (y as f32 + 0.5) / 12.0)[0];
            (0..24).map(|x| format!("{:02x}", row(x))).collect::<String>() + "\n"
        })
        .collect()
}
/// Part of the screen, from a corner that is not the origin.
#[test]
fn region_recording() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let display = displays().unwrap().into_iter().find(|d| d.primary).unwrap();
    let mut other = Helper::new();
    let (w, h) = (display.width as f32, display.height as f32);
    // The window fills the region.
    other.say(&format!("move 0 0 {} {}", (w * 0.7) as i32, (h * 0.8) as i32));
    sleep(500);
    let b = other.bounds();
    assert!(b.w > w * 0.6 && b.h > h * 0.7, "{b:?}");
    let rect = Rect::new(0.2, 0.3, 0.25, 0.25);
    let source = Source::Region {
        display: display.id,
        rect,
    };
    let Some(r) = try_start(config(source, dir.path(), false)) else {
        return;
    };
    point(w * 0.325, h * 0.425);
    sleep(700);
    let t = r.stop().unwrap();
    assert!((t.width as f32 - w * 0.25).abs() <= 2.0 && (t.height as f32 - h * 0.25).abs() <= 2.0);
    for f in frames(dir.path(), &t) {
        for (x, y) in [(0.01, 0.01), (0.99, 0.01), (0.5, 0.5), (0.01, 0.99), (0.99, 0.99)] {
            assert!(
                like(at(&f, x, y), GREEN),
                "{x} {y} at {}: {:?}\n{}\n{:?}",
                f.pts,
                at(&f, x, y),
                map(&f),
                windows()
            );
        }
    }
    let tel = telemetry(dir.path(), &t);
    let c = tel.cursor.last().unwrap();
    assert!((c.x - 0.5).abs() < 0.02 && (c.y - 0.5).abs() < 0.02, "{c:?}");
}

/// Moved, widened, minimised and closed while it is recorded.
#[test]
fn window_recording() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let mut other = Helper::new();
    let Some(r) = try_start(config(Source::Window(other.1), dir.path(), false)) else {
        return;
    };
    let b = other.bounds();
    point(b.x + b.w * 0.5, b.y + b.h * 0.5);
    sleep(300);
    other.say("move 200 150 800 300");
    sleep(500);
    let b = other.bounds();
    assert!(b.w > 700.0, "{b:?}");
    let widened = r.status().elapsed;
    point(b.x + b.w * 0.75, b.y + b.h * 0.5);
    sleep(400);
    let wide_end = r.status().elapsed;
    other.say("minimise");
    sleep(500);
    assert_eq!(r.status().failure, None, "minimising is not the end");
    other.say("restore");
    sleep(500);
    other.say("close");
    let until = Instant::now() + Duration::from_secs(5);
    while r.status().failure.is_none() && Instant::now() < until {
        sleep(20);
    }
    let s = r.status();
    println!("{s:?}");
    assert!(s.failure.is_some(), "the closed window was not noticed");
    // The clock stops with the window, not when somebody looks.
    sleep(500);
    assert_eq!(r.status().elapsed, s.elapsed);
    let t = r.stop().unwrap();
    assert_eq!(t.duration, s.elapsed);

    let v = frames(dir.path(), &t);
    assert!(like(at(&v[0], 0.5, 0.6), GREEN), "{:?}", at(&v[0], 0.5, 0.6));
    // Twice as wide in the same picture: bars above and below.
    let f = v.iter().rfind(|f| f.pts < wide_end).unwrap();
    assert!(f.pts > widened - 600_000);
    assert!(like(at(f, 0.5, 0.05), BLACK), "{:?}", at(f, 0.5, 0.05));
    assert!(like(at(f, 0.5, 0.55), GREEN), "{:?}", at(f, 0.5, 0.55));
    let tel = telemetry(dir.path(), &t);
    let seen = |x: f32, y: f32| {
        tel.cursor
            .iter()
            .any(|c| (c.x - x).abs() < 0.02 && (c.y - y).abs() < 0.03)
    };
    assert!(seen(0.5, 0.5) && seen(0.75, 0.5), "{:?}", tel.cursor);
}

/// `how` says whether it waits for the end.
fn play(file: &Path, how: SND_FLAGS) -> bool {
    let name = os::sys::wide(file);
    // SAFETY: the name outlives the call, which copies what it needs of it.
    unsafe { PlaySoundW(PCWSTR(name.as_ptr()), None, SND_FILENAME | SND_NODEFAULT | how) }.as_bool()
}
/// Not a test: the other program that plays a sound.
#[test]
#[ignore = "started by the other tests"]
fn helper_sound() {
    if let Some(file) = std::env::var_os("TAKEO_TEST_SOUND") {
        assert!(play(Path::new(&file), SND_SYNC));
    }
}
#[test]
fn what_plays_is_noticed_and_recorded_from_the_moment_it_is_turned_on() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let display = displays().unwrap().into_iter().find(|d| d.primary).unwrap();
    let Some(mut r) = try_start(config(Source::Display(display.id), dir.path(), false)) else {
        return;
    };
    // A camera that is not there changes nothing.
    match r.add(Extra::Camera("nada".into())) {
        Ok(()) => drop(wait(&*r, "no camera", |s| {
            s.warnings.iter().any(|w| w.starts_with("a câmera não ligou"))
        })),
        Err(e) => assert!(matches!(e, CaptureError::Permission(Permission::Camera)), "{e}"),
    }
    assert_eq!(r.status().parts, Parts::default());

    let file = dir.path().join("tone.wav");
    std::fs::write(&file, tone(60)).unwrap();
    if let Err(e) = listen_system() {
        eprintln!("SKIPPED: this machine plays nothing: {e}");
        r.add(Extra::System).unwrap();
        wait(&*r, "no sound", |s| {
            s.warnings
                .iter()
                .any(|w| w.starts_with("o som do computador não ligou"))
        });
        let t = r.stop().unwrap();
        assert!(t.system.is_none() && !dir.path().join("take-1-system.wav").exists());
        return;
    }
    // What we play ourselves is not news.
    let (ours, from) = (play(&file, SND_ASYNC), Instant::now());
    while from.elapsed() < Duration::from_secs(5) {
        assert_eq!(r.status().missing, []);
        sleep(50);
    }
    // SAFETY: no pointers. It stops what this program plays.
    let _ = unsafe { PlaySoundW(None, None, SND_FLAGS(0)) };
    assert!(ours, "this machine has a sound card that does not play");
    let other = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "helper_sound"])
        .env("TAKEO_TEST_SOUND", &file)
        .stdout(Stdio::null())
        .spawn();
    let _playing = Player(other.unwrap());
    wait(&*r, "it plays", |s| s.missing == [Missing::Playing]);
    r.add(Extra::System).unwrap();
    let on = wait(&*r, "it is recorded", |s| s.parts.system);
    sleep(2000);
    let s = r.status();
    assert!(s.missing.is_empty() && s.failure.is_none(), "{s:?}");
    let t = r.stop().unwrap();
    assert_recorded(dir.path(), &t, on);
}
