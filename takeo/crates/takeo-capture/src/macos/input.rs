//! Pointer, buttons, wheel and shortcuts. Position and shape are polled, which needs no permission. Buttons, wheel
//! and keys come from an event tap when Input Monitoring is granted; without it buttons are polled too.

use super::sources::draw;
use crate::common::{InputEvent, TelemetryBuilder};
use crate::rules::{self, Look, Modifiers, Pressed, SIDE};
use dispatch2::DispatchQueue;
use objc2::available;
use objc2::rc::{autoreleasepool, Retained};
use objc2_app_kit::*;
use objc2_core_foundation::{kCFRunLoopDefaultMode, CFMachPort, CFRetained, CFRunLoop};
use objc2_core_graphics::*;
use parking_lot::Mutex;
use std::cell::OnceCell;
use std::ffi::c_void;
use std::ptr::{null_mut, NonNull};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_core::geom::Vec2;
use takeo_core::telemetry::{Button, CursorShape};
use takeo_media::apple::host_now_ns;

pub struct Input {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    /// Whether shortcuts are being recorded.
    pub keys: bool,
}
impl Input {
    /// `display` is the one being recorded whole, to notice when a presentation fills it.
    pub fn start(telemetry: Arc<TelemetryBuilder>, display: Option<u32>) -> std::io::Result<Self> {
        let mut this = Self {
            stop: Arc::default(),
            threads: vec![],
            keys: false,
        };
        // Without the permission the system returns no tap, or one that never sees a key.
        if CGPreflightListenEventAccess() {
            let (tx, rx) = mpsc::channel();
            let (stop, tel) = (this.stop.clone(), telemetry.clone());
            let t = std::thread::Builder::new()
                .name("takeo-tap".into())
                .spawn(move || autoreleasepool(|_| run_tap(tel, &stop, &tx)))?;
            this.threads.push(t);
            this.keys = rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false);
        }
        if let Some(id) = display {
            let (stop, tel) = (this.stop.clone(), telemetry.clone());
            let t = std::thread::Builder::new()
                .name("takeo-front".into())
                .spawn(move || run_front(&tel, id, &stop))?;
            this.threads.push(t);
        }
        let (stop, buttons) = (this.stop.clone(), !this.keys);
        let t = std::thread::Builder::new()
            .name("takeo-pointer".into())
            .spawn(move || run_poll(&telemetry, &stop, buttons))?;
        this.threads.push(t);
        Ok(this)
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        for t in self.threads.drain(..) {
            if t.join().is_err() {
                tracing::error!("an input thread died");
            }
        }
    }
}

// ------------------------------------------------------------------------------------------- event tap

struct Tap {
    telemetry: Arc<TelemetryBuilder>,
    port: OnceCell<CFRetained<CFMachPort>>,
}

fn run_tap(telemetry: Arc<TelemetryBuilder>, stop: &AtomicBool, ready: &mpsc::Sender<bool>) {
    let mask = [
        CGEventType::LeftMouseDown,
        CGEventType::LeftMouseUp,
        CGEventType::RightMouseDown,
        CGEventType::RightMouseUp,
        CGEventType::OtherMouseDown,
        CGEventType::OtherMouseUp,
        CGEventType::ScrollWheel,
        CGEventType::KeyDown,
    ]
    .iter()
    .fold(0u64, |m, t| m | 1 << t.0);
    let tap = Box::new(Tap {
        telemetry,
        port: OnceCell::new(),
    });
    // SAFETY: the callback only runs inside the run loop of this very thread, and `tap` outlives the port, which
    // is invalidated before the end of the function. Listening only: the input of the person is never delayed.
    let port = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::TailAppendEventTap,
            CGEventTapOptions::ListenOnly,
            mask,
            Some(on_event),
            (&raw const *tap).cast_mut().cast::<c_void>(),
        )
    };
    let source = port
        .as_ref()
        .and_then(|p| CFMachPort::new_run_loop_source(None, Some(p), 0));
    let (Some(port), Some(source), Some(run_loop)) = (port, source, CFRunLoop::current()) else {
        let _ = ready.send(false);
        return;
    };
    let _ = tap.port.set(port.clone());
    // SAFETY: a constant of CoreFoundation.
    let mode = unsafe { kCFRunLoopDefaultMode };
    run_loop.add_source(Some(&source), mode);
    CGEvent::tap_enable(&port, true);
    let _ = ready.send(true);
    while !stop.load(Relaxed) {
        // In slices: a request to stop that comes before the loop runs would be lost.
        autoreleasepool(|_| CFRunLoop::run_in_mode(mode, 0.1, false));
    }
    CGEvent::tap_enable(&port, false);
    run_loop.remove_source(Some(&source), mode);
    port.invalidate();
    drop(tap);
}

unsafe extern "C-unwind" fn on_event(
    _proxy: CGEventTapProxy,
    ty: CGEventType,
    event: NonNull<CGEvent>,
    tap: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: the pointer given to `tap_create`, alive while the port is valid.
    let tap = unsafe { &*tap.cast::<Tap>() };
    // Our own reading of the clock: the unit of the event's timestamp changes between machines.
    let now = host_now_ns();
    // SAFETY: valid for the duration of the callback.
    let e = Some(unsafe { event.as_ref() });
    let at = || {
        let p = CGEvent::location(e);
        Vec2::new(p.x as f32, p.y as f32)
    };
    let int = |f| CGEvent::integer_value_field(e, f);
    let what = match ty {
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
            if let Some(p) = tap.port.get() {
                CGEvent::tap_enable(p, true);
            }
            None
        }
        CGEventType::LeftMouseDown => Some(InputEvent::Down(Button::Left, at())),
        CGEventType::LeftMouseUp => Some(InputEvent::Up(Button::Left)),
        CGEventType::RightMouseDown => Some(InputEvent::Down(Button::Right, at())),
        CGEventType::RightMouseUp => Some(InputEvent::Up(Button::Right)),
        CGEventType::OtherMouseDown => Some(InputEvent::Down(Button::Middle, at())),
        CGEventType::OtherMouseUp => Some(InputEvent::Up(Button::Middle)),
        CGEventType::ScrollWheel => {
            let dy = int(CGEventField::ScrollWheelEventPointDeltaAxis1);
            (dy != 0).then_some(InputEvent::Scroll(dy as f32))
        }
        CGEventType::KeyDown if int(CGEventField::KeyboardEventAutorepeat) == 0 => {
            let f = CGEvent::flags(e);
            let mods = Modifiers {
                ctrl: f.contains(CGEventFlags::MaskControl),
                alt: f.contains(CGEventFlags::MaskAlternate),
                shift: f.contains(CGEventFlags::MaskShift),
                cmd: f.contains(CGEventFlags::MaskCommand),
            };
            Some(
                match rules::pressed(int(CGEventField::KeyboardEventKeycode), typed(e), mods) {
                    Pressed::Keys(k) => InputEvent::Key(k),
                    Pressed::Text => InputEvent::Typing,
                },
            )
        }
        _ => None,
    };
    if let Some(w) = what {
        tap.telemetry.push(now, w);
    }
    event.as_ptr() // ignored for a tap that only listens
}
/// First character the event carries, already in the person's layout. The functions that translate key codes
/// (TIS…) abort outside the main thread.
fn typed(e: Option<&CGEvent>) -> Option<char> {
    let (mut n, mut buf) = (0, [0u16; 4]);
    // SAFETY: room for the four units announced, and a valid counter.
    unsafe { CGEvent::keyboard_get_unicode_string(e, buf.len() as _, &mut n, buf.as_mut_ptr()) };
    let n = (n as usize).min(buf.len());
    char::decode_utf16(buf[..n].iter().copied()).next()?.ok()
}

// --------------------------------------------------------------------------------------------- polling

fn run_poll(telemetry: &Arc<TelemetryBuilder>, stop: &Arc<AtomicBool>, buttons: bool) {
    const PERIOD: Duration = Duration::from_micros(1_000_000 / 120);
    const BUTTONS: [(Button, CGMouseButton); 3] = [
        (Button::Left, CGMouseButton::Left),
        (Button::Right, CGMouseButton::Right),
        (Button::Middle, CGMouseButton::Center),
    ];
    let shapes = Arc::new(Shapes::default());
    let (mut down, mut tick, mut next) = ([false; 3], 0u32, Instant::now());
    while !stop.load(Relaxed) {
        autoreleasepool(|_| {
            let now = host_now_ns();
            if let Some(e) = CGEvent::new(None) {
                let p = CGEvent::location(Some(&e));
                let at = Vec2::new(p.x as f32, p.y as f32);
                telemetry.push(now, InputEvent::Move(at));
                for (i, (b, cg)) in BUTTONS.into_iter().enumerate().filter(|_| buttons) {
                    let is = CGEventSource::button_state(CGEventSourceStateID::CombinedSessionState, cg);
                    if is != down[i] {
                        down[i] = is;
                        let e = if is {
                            InputEvent::Down(b, at)
                        } else {
                            InputEvent::Up(b)
                        };
                        telemetry.push(now, e);
                    }
                }
            }
            if tick.is_multiple_of(8) {
                shapes.poll(telemetry, stop);
            }
        });
        tick = tick.wrapping_add(1);
        next += PERIOD;
        match next.checked_duration_since(Instant::now()) {
            Some(d) => std::thread::sleep(d),
            None => next = Instant::now(),
        }
    }
}

/// Apart from the pointer, whose rhythm it would disturb: the list of windows takes a few milliseconds.
fn run_front(telemetry: &TelemetryBuilder, display: u32, stop: &AtomicBool) {
    let mut tick = 0u32;
    while !stop.load(Relaxed) {
        if tick.is_multiple_of(8) {
            let now = host_now_ns();
            telemetry.push(now, InputEvent::Fullscreen(super::sources::presenting(display)));
        }
        tick = tick.wrapping_add(1);
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// AppKit is touched only on the main queue, which the run loop of the interface drains.
#[derive(Default)]
struct Shapes {
    busy: AtomicBool,
    known: Mutex<Vec<(Look, CursorShape)>>,
}
impl Shapes {
    fn poll(self: &Arc<Self>, telemetry: &Arc<TelemetryBuilder>, stop: &Arc<AtomicBool>) {
        if self.busy.swap(true, Relaxed) {
            return; // the interface is behind: skip instead of queueing up
        }
        let (this, telemetry, stop) = (self.clone(), telemetry.clone(), stop.clone());
        DispatchQueue::main().exec_async(move || {
            if !stop.load(Relaxed) {
                autoreleasepool(|_| {
                    let now = host_now_ns();
                    if let Some(s) = this.current() {
                        telemetry.push(now, InputEvent::Shape(s));
                    }
                });
            }
            this.busy.store(false, Relaxed);
        });
    }
    fn current(&self) -> Option<CursorShape> {
        // The only way to see the cursor of another program. Apple announces that it will return nil one day;
        // the cursor is then drawn as an arrow.
        #[allow(deprecated)]
        let look = look(&*NSCursor::currentSystemCursor()?)?;
        let mut known = self.known.lock();
        if known.is_empty() {
            *known = stock();
        }
        Some(rules::recognise(&look, &known))
    }
}
#[allow(deprecated)]
fn stock() -> Vec<(Look, CursorShape)> {
    use CursorShape as S;
    let mut all: Vec<(Retained<NSCursor>, S)> = vec![
        (NSCursor::arrowCursor(), S::Arrow),
        (NSCursor::IBeamCursor(), S::Text),
        (NSCursor::pointingHandCursor(), S::Hand),
        (NSCursor::openHandCursor(), S::Grab),
        (NSCursor::closedHandCursor(), S::Grab),
        (NSCursor::crosshairCursor(), S::Crosshair),
        (NSCursor::resizeLeftRightCursor(), S::ResizeH),
        (NSCursor::resizeUpDownCursor(), S::ResizeV),
        (NSCursor::operationNotAllowedCursor(), S::NotAllowed),
    ];
    if available!(macos = 15.0) {
        type P = NSCursorFrameResizePosition;
        all.push((NSCursor::columnResizeCursor(), S::ResizeH));
        all.push((NSCursor::rowResizeCursor(), S::ResizeV));
        for (p, s) in [
            (P::Left, S::ResizeH),
            (P::Right, S::ResizeH),
            (P::Top, S::ResizeV),
            (P::Bottom, S::ResizeV),
            (P::TopLeft, S::ResizeDiag),
            (P::TopRight, S::ResizeDiag),
        ] {
            let c =
                NSCursor::frameResizeCursorFromPosition_inDirections(p, NSCursorFrameResizeDirections::All);
            all.push((c, s));
        }
    }
    all.iter().filter_map(|(c, s)| Some((look(c)?, *s))).collect()
}
fn look(c: &NSCursor) -> Option<Look> {
    let img = c.image();
    let (size, hot) = (img.size(), c.hotSpot());
    if size.width <= 0.0 || size.height <= 0.0 {
        return None;
    }
    // SAFETY: a null rectangle means the whole image; no context and no hints.
    let cg = unsafe { img.CGImageForProposedRect_context_hints(null_mut(), None, None) }?;
    Some(Look {
        pixels: draw(&cg, SIDE, SIDE)?,
        hot: ((hot.x / size.width) as f32, (hot.y / size.height) as f32),
    })
}
