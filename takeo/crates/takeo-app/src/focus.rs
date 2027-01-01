//! Gives the keyboard back to the program the person was using. Drawing over the screen needs the keyboard for a
//! moment; without this, the arrows of a slide show would stop working when the drawing ends.

#[cfg(target_os = "macos")]
mod os {
    use objc2::rc::Retained;
    use objc2_app_kit::{NSApplicationActivationOptions, NSEvent, NSRunningApplication, NSWorkspace};

    pub struct Front(Retained<NSRunningApplication>);
    pub fn current() -> Option<Front> {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        (app.processIdentifier() != std::process::id() as i32).then_some(Front(app))
    }
    pub fn restore(f: &Front) {
        f.0.activateWithOptions(NSApplicationActivationOptions::empty());
    }
    pub fn pressing() -> bool {
        NSEvent::pressedMouseButtons() != 0
    }
}
#[cfg(windows)]
mod os {
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };

    pub struct Front(HWND);
    pub fn current() -> Option<Front> {
        // SAFETY: no arguments; may return null, which is checked.
        let w = unsafe { GetForegroundWindow() };
        if w.is_null() {
            return None;
        }
        let mut pid = 0;
        // SAFETY: `pid` outlives the call; a window that has just closed only makes it return zero.
        unsafe { GetWindowThreadProcessId(w, &mut pid) };
        (pid != std::process::id()).then_some(Front(w))
    }
    pub fn restore(f: &Front) {
        // SAFETY: a stale handle makes the call fail, nothing else.
        unsafe { SetForegroundWindow(f.0) };
    }
    pub fn pressing() -> bool {
        // The other one is the first for who swapped them.
        // SAFETY: no memory is passed.
        let down = |b: u16| unsafe { GetAsyncKeyState(b.into()) } < 0;
        down(VK_LBUTTON) || down(VK_RBUTTON)
    }
    pub fn hand() -> Option<egui::Vec2> {
        let mut at = POINT { x: 0, y: 0 };
        // SAFETY: `at` outlives the call.
        let there = pressing() && unsafe { GetCursorPos(&mut at) } != 0;
        there.then(|| egui::vec2(at.x as f32, at.y as f32))
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
mod os {
    pub struct Front;
    pub fn current() -> Option<Front> {
        None
    }
    pub fn restore(_: &Front) {}
    pub fn pressing() -> bool {
        false
    }
}

/// Where the mouse is on the desktop, in pixels, while a button of it is down.
#[cfg(windows)]
pub use os::hand;
/// A button of the mouse is down, wherever the hand is: the system does not say when it lets go of a window.
pub use os::pressing;
pub use os::{current, restore, Front};
