//! Projects opened in Finder or dropped on the icon in the Dock. macOS sends them as an Apple event instead of
//! arguments; winit does not pass it on, and its application delegate cannot be replaced by one that would.

use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_app_kit::NSApplicationWillFinishLaunchingNotification;
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter, NSObject, NSString,
};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

/// Names of `AppleEvents.h`.
const CORE_EVENT: u32 = u32::from_be_bytes(*b"aevt");
const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const LIST: u32 = u32::from_be_bytes(*b"list");

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "TakeoDocuments"]
    #[ivars = Sender<Vec<PathBuf>>]
    struct Documents;

    impl Documents {
        /// Earlier, AppKit would put its own handler over this one; later, the project that started the program
        /// would already have been delivered.
        #[unsafe(method(willLaunch:))]
        fn will_launch(&self, _: &NSNotification) {
            let events = NSAppleEventManager::sharedAppleEventManager();
            // SAFETY: the selector is of the method below, with the two arguments that the manager gives. The
            // manager does not keep the handler alive, and `listen` never frees it.
            unsafe {
                let () = msg_send![
                    &events,
                    setEventHandler: self,
                    andSelector: sel!(open:reply:),
                    forEventClass: CORE_EVENT,
                    andEventID: OPEN_DOCUMENTS,
                ];
            }
        }
        #[unsafe(method(open:reply:))]
        fn open(&self, event: &NSAppleEventDescriptor, _: &NSAppleEventDescriptor) {
            let _ = self.ivars().send(files(event));
        }
    }
);

fn files(event: &NSAppleEventDescriptor) -> Vec<PathBuf> {
    // SAFETY: both take one four-letter code and may answer nil. One file may come without a list around it.
    let list: Option<Retained<NSAppleEventDescriptor>> = unsafe {
        let direct: Option<Retained<NSAppleEventDescriptor>> =
            msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT];
        direct.and_then(|d| msg_send![&d, coerceToDescriptorType: LIST])
    };
    let Some(list) = list else { return vec![] };
    // Counted from one.
    (1..=list.numberOfItems())
        .filter_map(|i| list.descriptorAtIndex(i)?.fileURLValue()?.to_file_path())
        .map(composed)
        .collect()
}
/// The system gives "a" and "~" apart for "ã": the name would be drawn badly and the project listed twice. Some
/// disks tell the two forms apart, so the name only changes if it is still the same file.
fn composed(p: PathBuf) -> PathBuf {
    let whole = p.to_str().map(|s| {
        let s = NSString::from_str(s).precomposedStringWithCanonicalMapping();
        PathBuf::from(s.to_string())
    });
    whole.filter(|w| w.exists()).unwrap_or(p)
}

/// To be called before the event loop starts.
pub fn listen() -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = channel();
    let me = Documents::alloc().set_ivars(tx);
    // SAFETY: `init` of NSObject takes nothing and does not fail.
    let me: Retained<Documents> = unsafe { msg_send![super(me), init] };
    // SAFETY: the selector is of the method above, which takes the notification. The centre does not keep the
    // observer alive, so it is never freed: it works for as long as the program runs.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &me,
            sel!(willLaunch:),
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
        );
    }
    std::mem::forget(me);
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSURL;

    fn event(direct: &NSAppleEventDescriptor) -> Retained<NSAppleEventDescriptor> {
        // SAFETY: the types are those of the documentation; the target may be nil and the two numbers are the
        // automatic return id and no transaction.
        unsafe {
            let none: Option<&NSAppleEventDescriptor> = None;
            let e: Retained<NSAppleEventDescriptor> = msg_send![
                NSAppleEventDescriptor::alloc(),
                initWithEventClass: CORE_EVENT,
                eventID: OPEN_DOCUMENTS,
                targetDescriptor: none,
                returnID: -1i16,
                transactionID: 0i32,
            ];
            let () = msg_send![&e, setParamDescriptor: direct, forKeyword: DIRECT_OBJECT];
            e
        }
    }
    fn file(path: &str) -> Retained<NSAppleEventDescriptor> {
        NSAppleEventDescriptor::descriptorWithFileURL(&NSURL::fileURLWithPath(&NSString::from_str(path)))
    }

    #[test]
    fn the_event_of_finder_gives_the_paths() {
        let t = tempfile::tempdir().unwrap();
        let want = ["Aula de violão.takeo", "b.takeo"].map(|n| t.path().join(n));
        for p in &want {
            std::fs::write(p, "").unwrap();
        }
        let list = NSAppleEventDescriptor::listDescriptor();
        list.insertDescriptor_atIndex(&file(want[0].to_str().unwrap()), 1);
        list.insertDescriptor_atIndex(&file(want[1].to_str().unwrap()), 2);
        assert_eq!(files(&event(&list)), want);
        assert_eq!(files(&event(&file(want[1].to_str().unwrap()))), want[1..]);
    }
}
