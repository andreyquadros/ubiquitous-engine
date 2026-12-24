//! Privacy permissions (TCC).

use crate::{Permission, PermissionState};
use block2::RcBlock;
use objc2::rc::autoreleasepool;
use objc2::runtime::Bool;
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureDevice, AVMediaType, AVMediaTypeAudio, AVMediaTypeVideo,
};
use objc2_core_graphics::{
    CGPreflightListenEventAccess, CGPreflightScreenCaptureAccess, CGRequestListenEventAccess,
    CGRequestScreenCaptureAccess,
};
use objc2_foundation::{ns_string, NSBundle, NSString, NSUserDefaults};
use takeo_media::apple::k;

/// `None` for the permissions that do not belong to a capture device.
fn media(p: Permission) -> Option<&'static AVMediaType> {
    // SAFETY: constants of AVFoundation.
    unsafe {
        match p {
            Permission::Camera => Some(k(AVMediaTypeVideo)),
            Permission::Microphone => Some(k(AVMediaTypeAudio)),
            Permission::Screen | Permission::Input => None,
        }
    }
}
/// The system does not tell "never asked" from "refused" for these two, so the first request is remembered.
fn asked_key(p: Permission) -> &'static str {
    match p {
        Permission::Screen => "takeo.asked.screen",
        _ => "takeo.asked.input",
    }
}

pub fn state(p: Permission) -> PermissionState {
    autoreleasepool(|_| {
        if let Some(m) = media(p) {
            // SAFETY: `m` is one of the two media types the method accepts; anything else raises.
            return match unsafe { AVCaptureDevice::authorizationStatusForMediaType(m) } {
                AVAuthorizationStatus::Authorized => PermissionState::Granted,
                AVAuthorizationStatus::NotDetermined => PermissionState::Unknown,
                _ => PermissionState::Denied,
            };
        }
        let granted = match p {
            Permission::Screen => screen_granted(),
            _ => CGPreflightListenEventAccess(),
        };
        if granted {
            PermissionState::Granted
        } else if NSUserDefaults::standardUserDefaults().boolForKey(&NSString::from_str(asked_key(p))) {
            PermissionState::Denied
        } else {
            PermissionState::Unknown
        }
    })
}
/// The official answer is cached until the app restarts. Seeing the title of another app's window proves that
/// the permission has been given meanwhile.
fn screen_granted() -> bool {
    CGPreflightScreenCaptureAccess() || super::sources::sees_foreign_titles()
}

pub fn request(p: Permission) {
    autoreleasepool(|_| match media(p) {
        Some(m) => {
            if state(p) != PermissionState::Unknown {
                return open_settings(p);
            }
            let key = match p {
                Permission::Camera => "NSCameraUsageDescription",
                _ => "NSMicrophoneUsageDescription",
            };
            let bundle = NSBundle::mainBundle();
            // The system kills an app that asks without explaining why. A bare executable is judged by the
            // terminal that runs it, so only a real bundle is checked.
            if bundle.bundleIdentifier().is_some()
                && bundle
                    .objectForInfoDictionaryKey(&NSString::from_str(key))
                    .is_none()
            {
                tracing::error!("{key} is missing from Info.plist");
                return open_settings(p);
            }
            let done =
                RcBlock::new(move |ok: Bool| tracing::info!(?p, ok = ok.as_bool(), "permission answered"));
            // SAFETY: a valid media type, and a block that only logs, from any thread.
            unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(m, &done) }
        }
        None => {
            let (defaults, key) = (
                NSUserDefaults::standardUserDefaults(),
                NSString::from_str(asked_key(p)),
            );
            let again = defaults.boolForKey(&key);
            defaults.setBool_forKey(true, &key);
            if again {
                forget_older_answer(p, &defaults);
            }
            // Also lists the app in the settings page. Shows a dialog only the first time.
            let granted = match p {
                Permission::Screen => CGRequestScreenCaptureAccess(),
                _ => CGRequestListenEventAccess(),
            };
            if again && !granted {
                open_settings(p);
            }
        }
    })
}

/// A yes to a version that was signed in another way is worth nothing, but the settings go on showing it as given.
/// Without it the system asks again. Once for each version: the next answer is to this one.
fn forget_older_answer(p: Permission, defaults: &NSUserDefaults) {
    let bundle = NSBundle::mainBundle();
    let version = bundle
        .objectForInfoDictionaryKey(ns_string!("CFBundleVersion"))
        .and_then(|v| v.downcast::<NSString>().ok());
    let (Some(app), Some(version)) = (bundle.bundleIdentifier(), version) else {
        return;
    };
    let key = NSString::from_str(&format!("{}.version", asked_key(p)));
    if defaults.stringForKey(&key).is_some_and(|v| v == version) {
        return;
    }
    // SAFETY: a string is something that the preferences can keep.
    unsafe { defaults.setObject_forKey(Some(&version), &key) };
    let service = match p {
        Permission::Screen => "ScreenCapture",
        _ => "ListenEvent",
    };
    let done = std::process::Command::new("/usr/bin/tccutil")
        .args(["reset", service, &app.to_string()])
        .output();
    tracing::info!(?p, ?done, "older answer forgotten");
}
fn open_settings(p: Permission) {
    let page = match p {
        Permission::Screen => "Privacy_ScreenCapture",
        Permission::Input => "Privacy_ListenEvent",
        Permission::Camera => "Privacy_Camera",
        Permission::Microphone => "Privacy_Microphone",
    };
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{page}");
    // On a thread of its own: `open` may take a second, and somebody must collect its exit status.
    std::thread::spawn(move || {
        if let Err(e) = std::process::Command::new("/usr/bin/open").arg(&url).status() {
            tracing::warn!("opening the settings: {e}");
        }
    });
}
