//! Cmd+Q, "Quit" in the Dock and turning the Mac off end the program without passing by its window, which is what
//! asks before an export is lost. macOS asks the application delegate first. The one of winit has no answer, which is
//! a yes, and it cannot be replaced by another: it gets one more method.

use egui::{ViewportCommand, ViewportId};
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{ffi, sel, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

struct Window {
    ctx: egui::Context,
    unfinished: Arc<AtomicBool>,
}
static WINDOW: OnceLock<Window> = OnceLock::new();

type ShouldTerminate = extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> NSApplicationTerminateReply;

extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: &AnyObject) -> NSApplicationTerminateReply {
    match WINDOW.get() {
        Some(w) if w.unfinished.load(Relaxed) => {
            // From here on it is as if the window was being closed.
            crate::app::to_front(&w.ctx);
            w.ctx
                .send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
            NSApplicationTerminateReply::TerminateCancel
        }
        _ => NSApplicationTerminateReply::TerminateNow,
    }
}
/// False when the class already has an answer of its own.
fn add_to(class: &AnyClass) -> bool {
    // SAFETY: the function takes and returns what AppKit documents for this selector, which is also what the encoding
    // says. A class accepts new methods for as long as it exists.
    unsafe {
        ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(applicationShouldTerminate:),
            std::mem::transmute::<ShouldTerminate, Imp>(should_terminate),
            c"Q@:@".as_ptr(),
        )
        .as_bool()
    }
}

/// While `unfinished`, the window asks. To be called when the event loop is running: before, there is no delegate.
pub fn ask_before(ctx: &egui::Context, unfinished: Arc<AtomicBool>) {
    let _ = WINDOW.set(Window {
        ctx: ctx.clone(),
        unfinished,
    });
    let delegate = MainThreadMarker::new().and_then(|m| NSApplication::sharedApplication(m).delegate());
    let done = delegate.is_some_and(|d| {
        let d: &AnyObject = (*d).as_ref();
        add_to(d.class())
    });
    if !done {
        tracing::warn!("Cmd+Q does not ask about what is running");
    }
}

/// What Cmd+Q does.
pub fn quit() {
    if let Some(m) = MainThreadMarker::new() {
        NSApplication::sharedApplication(m).terminate(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::rc::Retained;
    use objc2::{define_class, msg_send, AnyThread, ClassType};
    use objc2_foundation::NSObject;

    define_class!(
        // SAFETY: NSObject asks nothing of its subclasses, and this one does not implement Drop.
        #[unsafe(super(NSObject))]
        #[name = "TakeoQuitDelegate"]
        struct Delegate;
    );

    #[test]
    fn the_window_is_asked_only_when_something_would_be_lost() {
        let (ctx, unfinished) = (egui::Context::default(), Arc::new(AtomicBool::new(false)));
        assert!(add_to(Delegate::class()));
        // SAFETY: `init` of NSObject takes nothing and does not fail.
        let d: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
        let ask = || {
            // SAFETY: the method that was added above, which does not look at the sender.
            let r: NSApplicationTerminateReply = unsafe { msg_send![&d, applicationShouldTerminate: &*d] };
            r
        };
        // Not on the main thread, so only what the answer looks at is set.
        ask_before(&ctx, unfinished.clone());
        assert_eq!(ask(), NSApplicationTerminateReply::TerminateNow);
        unfinished.store(true, Relaxed);
        assert_eq!(ask(), NSApplicationTerminateReply::TerminateCancel);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        let said = &out.viewport_output[&ViewportId::ROOT].commands;
        assert!(said.contains(&ViewportCommand::Close), "{said:?}");
    }
}
