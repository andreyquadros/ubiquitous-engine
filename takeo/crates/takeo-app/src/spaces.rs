//! On macOS a program in full screen has a desktop of its own, where the windows of other programs do not go. The bar
//! and the pen are needed exactly there, over the slides.

#[cfg(target_os = "macos")]
mod os {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSWindowCollectionBehavior};

    /// While the recorder is open. The system lets in only the windows of programs without an icon in the Dock.
    pub struct Everywhere(());
    impl Everywhere {
        pub fn enter() -> Self {
            policy(NSApplicationActivationPolicy::Accessory);
            Self(())
        }
    }
    impl Drop for Everywhere {
        fn drop(&mut self) {
            policy(NSApplicationActivationPolicy::Regular);
        }
    }
    fn policy(p: NSApplicationActivationPolicy) {
        let done = MainThreadMarker::new()
            .is_some_and(|main| NSApplication::sharedApplication(main).setActivationPolicy(p));
        if !done {
            tracing::warn!("activation policy refused");
        }
    }
    /// The windows with this title, which are new each time they are shown, go to every desktop.
    pub fn join(title: &str) {
        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        let all =
            NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary;
        for w in NSApplication::sharedApplication(main).windows().iter() {
            if w.collectionBehavior() != all && w.title().to_string() == title {
                w.setCollectionBehavior(all);
            }
        }
    }
}
#[cfg(not(target_os = "macos"))]
mod os {
    pub struct Everywhere;
    impl Everywhere {
        pub fn enter() -> Self {
            Self
        }
    }
    pub fn join(_: &str) {}
}

pub use os::{join, Everywhere};
