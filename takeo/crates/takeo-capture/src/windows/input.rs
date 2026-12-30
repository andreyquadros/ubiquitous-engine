//! What the hand does: clicks, wheel and shortcuts through low-level hooks, position and shape of the pointer by
//! sampling. One thread owns the hooks and their message loop. Input aimed at programs that run as administrator is
//! invisible to it.

use super::rules::{covered_area, pressed, Modifiers, Pressed};
use super::sources::{hwnd, minimised, presenting, rect, window_bounds, Physical};
use crate::common::{InputEvent, TelemetryBuilder};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_core::geom::Vec2;
use takeo_core::telemetry::{Button, CursorShape};
use takeo_media::os::pixels::{letterbox, PxRect};
use takeo_media::os::sys::{self, qpc_hns, Ctx};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Sink {
    telemetry: Arc<TelemetryBuilder>,
    /// The key that is down and when it last spoke, to leave out its repetitions.
    held: Option<(u32, Instant)>,
}
thread_local! {
    // The system calls low-level hooks on the thread that installed them.
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
}
/// The clock is read now: the time inside the events has steps of 16 ms.
fn send(e: InputEvent) {
    SINK.with_borrow(|s| {
        if let Some(s) = s {
            s.telemetry.push(qpc_hns() * 100, e);
        }
    });
}

// Both hooks have to be quick. Every movement of the mouse in the whole system waits for them, and Windows removes
// without a word one that takes too long.
unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this code and this kind of hook `l` points to this struct during the call.
        let m = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) };
        let at = Vec2::new(m.pt.x as f32, m.pt.y as f32);
        match w.0 as u32 {
            WM_LBUTTONDOWN => send(InputEvent::Down(Button::Left, at)),
            WM_LBUTTONUP => send(InputEvent::Up(Button::Left)),
            WM_RBUTTONDOWN => send(InputEvent::Down(Button::Right, at)),
            WM_RBUTTONUP => send(InputEvent::Up(Button::Right)),
            WM_MBUTTONDOWN => send(InputEvent::Down(Button::Middle, at)),
            WM_MBUTTONUP => send(InputEvent::Up(Button::Middle)),
            // One notch is 120; forward is positive, like the raw events of macOS.
            WM_MOUSEWHEEL => send(InputEvent::Scroll((m.mouseData >> 16) as i16 as f32 / 120.0)),
            _ => {}
        }
    }
    // SAFETY: passes on exactly what was received.
    unsafe { CallNextHookEx(None, code, w, l) }
}
unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: as in `on_mouse`.
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        key(k.vkCode, matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN));
    }
    // SAFETY: passes on exactly what was received.
    unsafe { CallNextHookEx(None, code, w, l) }
}
fn key(vk: u32, down: bool) {
    let repeated = SINK.with_borrow_mut(|s| {
        let Some(s) = s else { return true };
        let same = s.held.filter(|h| h.0 == vk);
        if !down {
            if same.is_some() {
                s.held = None;
            }
            return true;
        }
        s.held = Some((vk, Instant::now()));
        // The release may never arrive (lock screen), and a repetition never takes longer than this to start.
        same.is_some_and(|h| h.1.elapsed() < Duration::from_millis(1100))
    });
    if repeated {
        return;
    }
    // SAFETY: queries that take any key. The asynchronous state is the right one: the other belongs to the message
    // queue of this thread, which receives no keys.
    let is = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } as u16 & 0x8000 != 0;
    let m = Modifiers {
        ctrl: is(VK_CONTROL),
        alt: is(VK_MENU),
        shift: is(VK_SHIFT),
        win: is(VK_LWIN) || is(VK_RWIN),
        // Only layouts with AltGr press Ctrl along with the right Alt.
        altgr: is(VK_RMENU) && is(VK_LCONTROL),
    };
    // SAFETY: a query. The high bit marks an accent that waits for its letter.
    let printed = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) } & 0x7FFF_FFFF;
    match pressed(vk as u16, char::from_u32(printed), m) {
        Pressed::Keys(k) => send(InputEvent::Key(k)),
        Pressed::Text => send(InputEvent::Typing),
        Pressed::Nothing => {}
    }
}

struct Hook(HHOOK);
impl Hook {
    fn new(kind: WINDOWS_HOOK_ID, f: HOOKPROC) -> sys::Result<Self> {
        // SAFETY: `f` has the signature of this kind of hook and is a function of this program, which outlives it.
        unsafe {
            let module = GetModuleHandleW(None)?;
            Ok(Self(
                SetWindowsHookExW(kind, f, Some(module.into()), 0).ctx("SetWindowsHookEx")?,
            ))
        }
    }
}
impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: removed once, on the thread that installed it.
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}

/// The recorded window, and the size of the video.
pub struct Follow {
    pub window: u64,
    pub out: (u32, u32),
}

pub struct Tracker {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    front: Option<JoinHandle<()>>,
}
impl Tracker {
    /// `display` is the one being recorded whole, to notice when a presentation fills it.
    pub fn start(
        telemetry: Arc<TelemetryBuilder>,
        follow: Option<Follow>,
        display: Option<u64>,
    ) -> sys::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        // Apart from the hooks: while their thread is busy, the pointer of the whole system waits.
        let front = display.and_then(|id| {
            let (stop, telemetry) = (stop.clone(), telemetry.clone());
            std::thread::Builder::new()
                .name("takeo-front".into())
                .spawn(move || run_front(&telemetry, id, &stop))
                .inspect_err(|e| tracing::warn!("full screen will not be noticed: {e}"))
                .ok()
        });
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name("takeo-input".into())
            .spawn(move || {
                let _px = Physical::enter();
                SINK.set(Some(Sink {
                    telemetry: telemetry.clone(),
                    held: None,
                }));
                let hooks = Hook::new(WH_MOUSE_LL, Some(on_mouse))
                    .and_then(|m| Ok((m, Hook::new(WH_KEYBOARD_LL, Some(on_key))?)));
                let hooks = match hooks {
                    Ok(h) => {
                        let _ = tx.send(Ok(()));
                        Some(h)
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        None
                    }
                };
                // Without the hooks the pointer is still worth having.
                pump(&stopping, &telemetry, follow);
                drop(hooks);
                SINK.set(None);
            })
            .map_err(|e| sys::err(e.to_string()))?;
        let me = Self {
            stop,
            thread: Some(thread),
            front,
        };
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Err(e)) => tracing::warn!("clicks and keys will not be recorded: {e}"),
            Ok(Ok(())) => {}
            Err(_) => return Err(sys::err("a leitura do mouse não respondeu")),
        }
        Ok(me)
    }
}
impl Drop for Tracker {
    fn drop(&mut self) {
        self.stop.store(true, Release);
        if let Some(t) = self.thread.take() {
            super::join_for(t, Duration::from_secs(3), "input");
        }
        if let Some(t) = self.front.take() {
            super::join_for(t, Duration::from_secs(3), "front");
        }
    }
}

fn run_front(telemetry: &TelemetryBuilder, display: u64, stop: &AtomicBool) {
    let _px = Physical::enter();
    let mut tick = 0u32;
    while !stop.load(Acquire) {
        if tick.is_multiple_of(8) {
            let t = qpc_hns() * 100;
            telemetry.push(t, InputEvent::Fullscreen(presenting(display)));
        }
        tick = tick.wrapping_add(1);
        std::thread::sleep(Duration::from_millis(50));
    }
}

const TICK: Duration = Duration::from_millis(8);

fn pump(stop: &AtomicBool, telemetry: &TelemetryBuilder, follow: Option<Follow>) {
    let mut sampler = Sampler::new(follow);
    let mut next = Instant::now();
    while !stop.load(Acquire) {
        let now = Instant::now();
        if now >= next {
            next = now + TICK;
            sampler.tick(telemetry);
        }
        let wait = next.saturating_duration_since(Instant::now()).as_millis() as u32;
        let mut m = MSG::default();
        // SAFETY: `m` outlives the calls. The hooks run inside them, on this thread.
        unsafe {
            MsgWaitForMultipleObjectsEx(None, wait.max(1), QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
    }
}

struct Sampler {
    shapes: Vec<(HCURSOR, CursorShape)>,
    follow: Option<Follow>,
    area: Option<PxRect>,
}
impl Sampler {
    fn new(follow: Option<Follow>) -> Self {
        let shapes = [
            (IDC_ARROW, CursorShape::Arrow),
            (IDC_IBEAM, CursorShape::Text),
            (IDC_HAND, CursorShape::Hand),
            (IDC_CROSS, CursorShape::Crosshair),
            (IDC_SIZEALL, CursorShape::Grab),
            (IDC_SIZEWE, CursorShape::ResizeH),
            (IDC_SIZENS, CursorShape::ResizeV),
            (IDC_SIZENWSE, CursorShape::ResizeDiag),
            (IDC_SIZENESW, CursorShape::ResizeDiag),
            (IDC_NO, CursorShape::NotAllowed),
        ];
        Self {
            shapes: shapes
                .into_iter()
                // SAFETY: cursors of the system, which are shared and never freed.
                .filter_map(|(id, s)| Some((unsafe { LoadCursorW(None, id) }.ok()?, s)))
                .collect(),
            follow,
            area: None,
        }
    }
    fn tick(&mut self, telemetry: &TelemetryBuilder) {
        // Before the pointer, which is measured against it. A minimised window is far outside the screen.
        if let Some(f) = &self.follow {
            let h = hwnd(f.window);
            let now = window_bounds(h).filter(|_| !minimised(h));
            if now.is_some() && now != self.area {
                self.area = now;
                if let Some(r) = now {
                    let drawn = letterbox((r.w, r.h), f.out);
                    telemetry.set_area(covered_area(rect(r), rect(drawn), f.out));
                }
            }
        }
        let mut c = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `c` declares its size. It fails on the lock screen, where there is nothing to say.
        if unsafe { GetCursorInfo(&mut c) }.is_err() {
            return;
        }
        let t = qpc_hns() * 100;
        let at = Vec2::new(c.ptScreenPos.x as f32, c.ptScreenPos.y as f32);
        telemetry.push(t, InputEvent::Move(at));
        // The flag of a pointer hidden by touch or by a pen is another one.
        let shape = if c.flags != CURSOR_SHOWING || c.hCursor.is_invalid() {
            CursorShape::Hidden
        } else {
            self.shapes
                .iter()
                .find(|s| s.0 == c.hCursor)
                .map_or(CursorShape::Arrow, |s| s.1)
        };
        telemetry.push(t, InputEvent::Shape(shape));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::SessionClock;
    use takeo_core::geom::Rect;

    fn press(vk: VIRTUAL_KEY, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                    ..Default::default()
                },
            },
        }
    }
    fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    mouseData: data as u32,
                    ..Default::default()
                },
            },
        }
    }
    /// Harmless keys only: they go to whatever window is in front.
    #[test]
    fn hooks_and_sampling() {
        let clock = Arc::new(SessionClock::default());
        clock.anchor(qpc_hns() * 100);
        let area = Rect::new(0.0, 0.0, 1000.0, 1000.0);
        let telemetry = Arc::new(TelemetryBuilder::new(clock, area, 1.0));
        let display = super::super::sources::displays().unwrap().first().map(|d| d.id);
        let tracker = Tracker::start(telemetry.clone(), None, display).unwrap();
        let send = |i: &[INPUT]| {
            for i in i {
                // SAFETY: the array outlives the call and the size is that of its elements.
                let n = unsafe { SendInput(&[*i], size_of::<INPUT>() as i32) };
                assert_eq!(n, 1);
                std::thread::sleep(Duration::from_millis(15));
            }
        };
        for (x, y) in [(100, 200), (300, 400)] {
            // SAFETY: plain numbers.
            unsafe { SetCursorPos(x, y) }.unwrap();
            std::thread::sleep(Duration::from_millis(60));
        }
        send(&[
            mouse(MOUSEEVENTF_LEFTDOWN, 0),
            mouse(MOUSEEVENTF_LEFTUP, 0),
            mouse(MOUSEEVENTF_WHEEL, -240),
        ]);
        send(&[
            press(VK_CONTROL, false),
            press(VK_SHIFT, false),
            press(VK_F13, false),
            press(VK_F13, false),
            press(VK_F13, true),
            press(VK_SHIFT, true),
            press(VK_CONTROL, true),
            press(VIRTUAL_KEY(b'Q' as u16), false),
            press(VIRTUAL_KEY(b'Q' as u16), true),
        ]);
        std::thread::sleep(Duration::from_millis(100));
        drop(tracker);
        // After the end nothing is heard any more.
        send(&[press(VK_F14, false), press(VK_F14, true)]);

        let t = telemetry.finish();
        println!("{t:?}");
        let near = |x: f32, y: f32| {
            t.cursor
                .iter()
                .any(|c| (c.x - x).abs() < 0.002 && (c.y - y).abs() < 0.002)
        };
        assert!(near(0.1, 0.2) && near(0.3, 0.4), "{:?}", t.cursor);
        assert!(!t.shapes.is_empty());
        assert_eq!(t.clicks.len(), 1);
        let c = &t.clicks[0];
        assert!(
            (c.x - 0.3).abs() < 0.002 && (c.y - 0.4).abs() < 0.002 && c.up > c.t,
            "{c:?}"
        );
        assert_eq!(t.scrolls.iter().map(|s| s.dy).sum::<f32>(), -2.0);
        let keys: Vec<String> = t.keys.iter().map(|k| k.keys.join("+")).collect();
        assert_eq!(
            keys,
            ["Ctrl+Shift+F13"],
            "repetitions and letters must not appear"
        );
        assert_eq!(t.typing.len(), 1);
    }
}
