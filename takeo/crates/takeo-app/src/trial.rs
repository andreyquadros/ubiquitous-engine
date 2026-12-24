//! Temporary: why a drag of a window is lost on Windows now and then.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

pub const WAYS: [&str; 3] = ["follow", "syscommand", "winit"];
static WAY: AtomicUsize = AtomicUsize::new(0);
static LOG: parking_lot::Mutex<(Option<Instant>, Vec<String>)> = parking_lot::Mutex::new((None, vec![]));

pub fn times() -> usize {
    std::env::var("TAKEO_TRIAL")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}
pub fn way() -> usize {
    WAY.load(Relaxed)
}
pub fn set_way(n: usize) {
    WAY.store(n, Relaxed);
}
pub fn note(what: String) {
    let mut l = LOG.lock();
    if let Some(at) = l.0 {
        let line = format!("{:>5} {what}", at.elapsed().as_millis());
        if l.1.len() < 400 {
            l.1.push(line);
        }
    }
}
pub fn begin() {
    *LOG.lock() = (Some(Instant::now()), vec![]);
}
pub fn end() -> Vec<String> {
    std::mem::take(&mut *LOG.lock()).1
}

#[cfg(windows)]
mod os {
    use super::note;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetCapture, GetKeyState, ReleaseCapture,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn name(m: u32) -> Option<&'static str> {
        Some(match m {
            WM_ACTIVATE => "ACTIVATE",
            WM_SETFOCUS => "SETFOCUS",
            WM_KILLFOCUS => "KILLFOCUS",
            WM_CANCELMODE => "CANCELMODE",
            WM_MOUSEACTIVATE => "MOUSEACTIVATE",
            WM_WINDOWPOSCHANGED => "WINDOWPOSCHANGED",
            WM_NCMOUSEMOVE => "NCMOUSEMOVE",
            WM_NCLBUTTONDOWN => "NCLBUTTONDOWN",
            WM_NCLBUTTONUP => "NCLBUTTONUP",
            WM_SYSCOMMAND => "SYSCOMMAND",
            WM_MOUSEMOVE => "MOUSEMOVE",
            WM_LBUTTONDOWN => "LBUTTONDOWN",
            WM_LBUTTONUP => "LBUTTONUP",
            WM_CAPTURECHANGED => "CAPTURECHANGED",
            WM_MOVING => "MOVING",
            WM_ENTERSIZEMOVE => "ENTERSIZEMOVE",
            WM_EXITSIZEMOVE => "EXITSIZEMOVE",
            WM_ENTERMENULOOP => "ENTERMENULOOP",
            WM_EXITMENULOOP => "EXITMENULOOP",
            WM_KEYDOWN => "KEYDOWN",
            WM_SYSKEYDOWN => "SYSKEYDOWN",
            _ => return None,
        })
    }
    fn keys() -> String {
        // SAFETY: no memory is passed.
        let (a, b, c) = unsafe { (GetAsyncKeyState(1), GetKeyState(1), GetCapture()) };
        format!("down {}/{} capture {:x}", a < 0, b < 0, c as usize & 0xffffff)
    }
    unsafe extern "system" fn sent(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code >= 0 {
            // SAFETY: what the system says this is.
            let m = unsafe { &*(l as *const CWPSTRUCT) };
            if let Some(n) = name(m.message) {
                note(format!(
                    "sent {n} {:x} w {:x} l {:x} {}",
                    m.hwnd as usize & 0xffffff,
                    m.wParam,
                    m.lParam,
                    keys()
                ));
            }
        }
        // SAFETY: as the documentation asks.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, w, l) }
    }
    unsafe extern "system" fn got(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code >= 0 {
            // SAFETY: what the system says this is.
            let m = unsafe { &*(l as *const MSG) };
            if let Some(n) = name(m.message) {
                let seen = if w == PM_REMOVE as usize { "got" } else { "seen" };
                note(format!(
                    "{seen} {n} {:x} w {:x} l {:x} at {},{} {}",
                    m.hwnd as usize & 0xffffff,
                    m.wParam,
                    m.lParam,
                    m.pt.x,
                    m.pt.y,
                    keys()
                ));
            }
        }
        // SAFETY: as the documentation asks.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, w, l) }
    }
    pub fn listen() {
        // SAFETY: functions of this program, for this thread only.
        unsafe {
            let me = GetCurrentThreadId();
            let a = SetWindowsHookExW(WH_CALLWNDPROC, Some(sent), std::ptr::null_mut(), me);
            let b = SetWindowsHookExW(WH_GETMESSAGE, Some(got), std::ptr::null_mut(), me);
            println!("trial: listening {} {}", !a.is_null(), !b.is_null());
        }
    }
    /// What the caption of a window does.
    pub fn move_it() {
        // SAFETY: a window of this thread, or null, which is an error and nothing else.
        unsafe {
            let w = GetCapture();
            ReleaseCapture();
            let ok = PostMessageW(w, WM_SYSCOMMAND, (SC_MOVE | HTCAPTION) as usize, 0);
            note(format!("asked {:x} {ok}", w as usize & 0xffffff));
        }
    }
}
#[cfg(windows)]
pub use os::{listen, move_it};
#[cfg(not(windows))]
pub fn listen() {}
