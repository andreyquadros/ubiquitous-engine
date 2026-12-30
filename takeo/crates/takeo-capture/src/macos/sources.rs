//! Displays, windows and their thumbnails.

use super::{be, granted, rect, wait};
use crate::rules;
use crate::*;
use block2::RcBlock;
use objc2::rc::{autoreleasepool, Retained};
use objc2::{available, AnyThread, MainThreadMarker};
use objc2_app_kit::NSScreen;
use objc2_core_foundation::{CFDictionary, CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use objc2_foundation::{NSArray, NSError, NSNumber, NSString};
use objc2_screen_capture_kit::*;
use std::ptr::NonNull;
use std::sync::mpsc;
use std::time::Duration;
use takeo_media::apple::{cfs, Dict, SendBox};

pub fn cg(x: f64, y: f64, w: f64, h: f64) -> CGRect {
    CGRect {
        origin: CGPoint { x, y },
        size: CGSize { width: w, height: h },
    }
}
pub fn id32(id: u64) -> Result<u32> {
    u32::try_from(id).map_err(|_| CaptureError::SourceGone)
}

// --------------------------------------------------------------------------------------------- displays

fn display_ids() -> Vec<u32> {
    let (mut ids, mut n) = ([0u32; 32], 0u32);
    // SAFETY: room for 32 ids, as declared, and a valid counter.
    let e = unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) };
    if e != CGError::Success {
        tracing::warn!("CGGetActiveDisplayList: {}", e.0);
        return vec![];
    }
    ids[..(n as usize).min(ids.len())].to_vec()
}
/// Pixels and points of the current mode.
fn mode(id: u32) -> Option<(usize, usize, usize)> {
    let m = CGDisplayCopyDisplayMode(id)?;
    Some((
        CGDisplayMode::pixel_width(Some(&m)),
        CGDisplayMode::pixel_height(Some(&m)),
        CGDisplayMode::width(Some(&m)),
    ))
}
pub fn display_scale(id: u32) -> f64 {
    match mode(id) {
        Some((px, _, pt)) if px > 0 && pt > 0 => px as f64 / pt as f64,
        _ => 1.0,
    }
}
/// Bounds in global points, or `None` if the display is gone.
pub fn display_bounds(id: u32) -> Option<CGRect> {
    let r = CGDisplayBounds(id);
    (display_ids().contains(&id) && r.size.width > 0.0 && r.size.height > 0.0).then_some(r)
}

pub fn displays() -> Result<Vec<DisplayInfo>> {
    autoreleasepool(|_| {
        let names = display_names();
        let main = CGMainDisplayID();
        Ok(display_ids()
            .into_iter()
            .enumerate()
            .filter_map(|(i, id)| {
                let bounds = display_bounds(id)?;
                let scale = display_scale(id);
                let points = |v: f64| (v * scale).round() as u32;
                let name = names.iter().find(|n| n.0 == id).map(|n| n.1.clone());
                Some(DisplayInfo {
                    id: id.into(),
                    name: name.unwrap_or_else(|| {
                        if CGDisplayIsBuiltin(id) {
                            "Tela integrada".into()
                        } else {
                            format!("Monitor {}", i + 1)
                        }
                    }),
                    // From the bounds and not from the mode: a rotated display swaps only the former.
                    width: points(bounds.size.width),
                    height: points(bounds.size.height),
                    bounds: rect(bounds),
                    scale: scale as f32,
                    primary: id == main,
                })
            })
            .collect())
    })
}

/// AppKit knows the names, on the main thread only. A program whose main thread is busy (or has no run loop,
/// like the command line) gets none and falls back to generic ones.
fn display_names() -> Vec<(u32, String)> {
    if let Some(m) = MainThreadMarker::new() {
        return names_on_main(m);
    }
    let (tx, rx) = mpsc::channel();
    dispatch2::DispatchQueue::main().exec_async(move || {
        if let Some(m) = MainThreadMarker::new() {
            let _ = tx.send(autoreleasepool(|_| names_on_main(m)));
        }
    });
    rx.recv_timeout(Duration::from_millis(250)).unwrap_or_default()
}
fn names_on_main(m: MainThreadMarker) -> Vec<(u32, String)> {
    NSScreen::screens(m)
        .iter()
        .filter_map(|s| {
            let id = s
                .deviceDescription()
                .objectForKey(&NSString::from_str("NSScreenNumber"))?;
            let id = id.downcast_ref::<NSNumber>()?.unsignedIntValue();
            Some((id, s.localizedName().to_string()))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------- windows

/// What the window server says of its windows, front to back. No permission is needed, except for the titles.
fn window_list(options: CGWindowListOption, id: u32) -> Vec<Retained<Dict>> {
    let Some(a) = CGWindowListCopyWindowInfo(options, id) else {
        return vec![];
    };
    // SAFETY: an array of dictionaries with string keys; CFArray and CFDictionary are toll-free bridged, and the
    // elements are retained before `a` is released.
    let a: &NSArray<Dict> = unsafe { &*(CFRetained::as_ptr(&a).as_ptr() as *const NSArray<Dict>) };
    a.iter().collect()
}
struct Entry<'a>(&'a Dict);
impl Entry<'_> {
    fn number(&self, key: &'static objc2_core_foundation::CFString) -> Option<f64> {
        let v = self.0.objectForKey(cfs(key))?;
        Some(v.downcast_ref::<NSNumber>()?.doubleValue())
    }
    fn text(&self, key: &'static objc2_core_foundation::CFString) -> String {
        let v = self.0.objectForKey(cfs(key));
        v.and_then(|v| v.downcast_ref::<NSString>().map(|s| s.to_string()))
            .unwrap_or_default()
    }
    fn bounds(&self) -> Option<CGRect> {
        // SAFETY: a constant of CoreGraphics.
        let v = self.0.objectForKey(cfs(unsafe { kCGWindowBounds }))?;
        dict_rect(&v)
    }
}
/// `CGRectCreateDictionaryRepresentation`, back.
pub fn dict_rect(v: &objc2::runtime::AnyObject) -> Option<CGRect> {
    let d = v.downcast_ref::<objc2_foundation::NSDictionary>()?;
    let mut r = CGRect::default();
    // SAFETY: NSDictionary and CFDictionary are toll-free bridged, and `r` is valid for the write.
    let ok = unsafe {
        let d = &*(d as *const objc2_foundation::NSDictionary as *const CFDictionary);
        CGRectMakeWithDictionaryRepresentation(Some(d), &mut r)
    };
    (ok && r.size.width > 0.0 && r.size.height > 0.0).then_some(r)
}

/// Ordinary windows of other programs.
fn foreign_windows() -> Vec<(Retained<Dict>, CGRect)> {
    let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let me = std::process::id() as f64;
    window_list(options, 0)
        .into_iter()
        .filter_map(|d| {
            let e = Entry(&d);
            // SAFETY: constants of CoreGraphics.
            let (layer, pid, alpha) = unsafe {
                (
                    e.number(kCGWindowLayer)?,
                    e.number(kCGWindowOwnerPID)?,
                    e.number(kCGWindowAlpha).unwrap_or(1.0),
                )
            };
            let b = e.bounds()?;
            // Layer 0 leaves out the menu bar, the Dock and floating panels.
            let ordinary = layer == 0.0 && pid != me && alpha > 0.0;
            (ordinary && b.size.width >= 80.0 && b.size.height >= 60.0).then_some((d, b))
        })
        .collect()
}
/// Whether a window of another program fills the display right now.
pub fn presenting(display: u32) -> bool {
    autoreleasepool(|_| {
        let Some(area) = display_bounds(display) else {
            return false;
        };
        let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
        let me = std::process::id();
        let windows: Vec<_> = window_list(options, 0)
            .into_iter()
            .filter_map(|d| {
                let e = Entry(&d);
                // SAFETY: constants of CoreGraphics.
                let (layer, pid, alpha) = unsafe {
                    (
                        e.number(kCGWindowLayer)?,
                        e.number(kCGWindowOwnerPID)?,
                        e.number(kCGWindowAlpha).unwrap_or(1.0),
                    )
                };
                Some(rules::Front {
                    pid: pid as u32,
                    layer: layer as i32,
                    alpha: alpha as f32,
                    rect: rect(e.bounds()?),
                })
            })
            // Our drawing overlay covers the display too.
            .filter(|w| w.pid != me)
            .collect();
        rules::presenting(rect(area), &windows)
    })
}
pub fn sees_foreign_titles() -> bool {
    autoreleasepool(|_| {
        foreign_windows().iter().any(|(d, _)| {
            // SAFETY: a constant of CoreGraphics.
            !Entry(d).text(unsafe { kCGWindowName }).is_empty()
        })
    })
}

pub fn windows() -> Result<Vec<WindowInfo>> {
    if !granted(Permission::Screen) {
        return Err(CaptureError::Permission(Permission::Screen));
    }
    autoreleasepool(|_| {
        Ok(foreign_windows()
            .into_iter()
            .filter_map(|(d, b)| {
                let e = Entry(&d);
                // SAFETY: constants of CoreGraphics.
                let (id, title, app) = unsafe {
                    (
                        e.number(kCGWindowNumber)?,
                        e.text(kCGWindowName),
                        e.text(kCGWindowOwnerName),
                    )
                };
                (!title.trim().is_empty()).then(|| WindowInfo {
                    id: id as u64,
                    title,
                    app,
                    bounds: rect(b),
                })
            })
            .collect())
    })
}

/// Where a window is now, also while hidden or minimised. `None` once it is closed.
pub fn window_bounds(id: u32) -> Option<Rect> {
    autoreleasepool(|_| {
        let list = window_list(CGWindowListOption::OptionIncludingWindow, id);
        Some(rect(Entry(list.first()?).bounds()?))
    })
}

// -------------------------------------------------------------------------------- ScreenCaptureKit list

/// `-3801`: the person has not allowed the recording of the screen.
pub fn sck_error(e: &NSError) -> CaptureError {
    if e.code() == SCStreamErrorCode::UserDeclined.0 {
        CaptureError::Permission(Permission::Screen)
    } else {
        be(takeo_media::apple::err_str(e))
    }
}

pub fn shareable_content() -> Result<Retained<SCShareableContent>> {
    // Connects the process to the window server. Without it window filters abort inside SkyLight in a program
    // that has no NSApplication.
    CGMainDisplayID();
    let (tx, rx) = mpsc::channel();
    let done = RcBlock::new(move |c: *mut SCShareableContent, e: *mut NSError| {
        // SAFETY: both are null or valid for the duration of the call; the content is an immutable snapshot, so
        // it may move to the thread that waits.
        let r = unsafe {
            match (Retained::retain(c), e.as_ref()) {
                (Some(c), _) => Ok(SendBox(c)),
                (None, Some(e)) => Err(sck_error(e)),
                (None, None) => Err(be("o sistema não listou as telas")),
            }
        };
        let _ = tx.send(r);
    });
    // Hidden windows too: ours must be found (to be left out) even before they show up.
    // SAFETY: the block may run on any thread; it only sends on a channel.
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, false, &done,
        );
    }
    Ok(wait(&rx, 15, "lista de telas")??.0)
}
pub fn find_display(c: &SCShareableContent, id: u32) -> Result<Retained<SCDisplay>> {
    // SAFETY: getters of an immutable snapshot.
    unsafe { c.displays().iter().find(|d| d.displayID() == id) }.ok_or(CaptureError::SourceGone)
}
pub fn find_window(c: &SCShareableContent, id: u32) -> Result<Retained<SCWindow>> {
    // SAFETY: as above.
    unsafe { c.windows().iter().find(|w| w.windowID() == id) }.ok_or(CaptureError::SourceGone)
}

/// A display as it is recorded, without our own windows. By application and not by window, so that they stay out even
/// when they open later. The notification banners stay out too: they show other people's messages.
pub fn without_us(content: &SCShareableContent, display: &SCDisplay) -> Retained<SCContentFilter> {
    let me = std::process::id() as i32;
    // SAFETY: getters of an immutable snapshot, and a filter built from its objects.
    unsafe {
        let hidden: Vec<_> = content
            .applications()
            .iter()
            .filter(|a| {
                a.processID() == me || a.bundleIdentifier().to_string() == "com.apple.notificationcenterui"
            })
            .collect();
        SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
            SCContentFilter::alloc(),
            display,
            &NSArray::from_retained_slice(&hidden),
            &NSArray::new(),
        )
    }
}

// ------------------------------------------------------------------------------------------- thumbnails

type Rgba = (u32, u32, Vec<u8>);

/// Draws an image into `w`x`h` premultiplied sRGB pixels, without padding.
pub fn draw(img: &CGImage, w: usize, h: usize) -> Option<Vec<u8>> {
    let mut data = vec![0u8; w.checked_mul(h)?.checked_mul(4)?];
    // SAFETY: a constant of CoreGraphics.
    let cs = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    // SAFETY: `data` holds `h` rows of `w * 4` bytes and outlives the context, dropped below.
    let ctx = unsafe {
        CGBitmapContextCreate(
            data.as_mut_ptr().cast(),
            w,
            h,
            8,
            w * 4,
            Some(&cs),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }?;
    CGContext::draw_image(Some(&ctx), cg(0.0, 0.0, w as f64, h as f64), Some(img));
    drop(ctx);
    Some(data)
}
fn to_rgba(img: &CGImage, max_side: u32) -> Option<Rgba> {
    let (w, h) = (CGImage::width(Some(img)), CGImage::height(Some(img)));
    if w == 0 || h == 0 {
        return None;
    }
    let k = (max_side as f64 / w.max(h) as f64).min(1.0);
    let side = |v: usize| ((v as f64 * k).round() as usize).max(1);
    let (w, h) = (side(w), side(h));
    let mut data = draw(img, w, h)?;
    // The rounded corners of a window: pictures travel with straight alpha everywhere else.
    for p in data.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some((w as u32, h as u32, data))
}

pub fn thumbnail(source: &Source, max_side: u32) -> Result<Rgba> {
    if !granted(Permission::Screen) {
        return Err(CaptureError::Permission(Permission::Screen));
    }
    autoreleasepool(|_| {
        // The window id, or the display and the part of it in points relative to the display.
        let (window, display, part) = match source {
            Source::Window(id) => (Some(id32(*id)?), 0, None),
            Source::Display(id) => (None, id32(*id)?, None),
            Source::Region { display, rect } => {
                let id = id32(*display)?;
                let b = display_bounds(id).ok_or(CaptureError::SourceGone)?;
                let c = rules::crop((b.size.width, b.size.height), *rect, display_scale(id))
                    .ok_or_else(|| be("área de gravação vazia"))?;
                (None, id, Some(cg(c.0, c.1, c.2, c.3)))
            }
        };
        if available!(macos = 14.0) {
            screenshot(window, display, part, max_side)
        } else {
            old_screenshot(window, display, part, max_side)
        }
    })
}

fn screenshot(window: Option<u32>, display: u32, part: Option<CGRect>, max_side: u32) -> Result<Rgba> {
    let content = shareable_content()?;
    // SAFETY: filters and configurations are plain objects built from the live snapshot.
    let (filter, size) = unsafe {
        match window {
            Some(id) => {
                let w = find_window(&content, id)?;
                let f = SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &w);
                (f, w.frame().size)
            }
            None => {
                let d = find_display(&content, display)?;
                (without_us(&content, &d), d.frame().size)
            }
        }
    };
    let size = part.map_or(size, |p| p.size);
    let k = (max_side as f64 / size.width.max(size.height).max(1.0)).min(2.0);
    let side = |v: f64| ((v * k).round() as usize).max(2);
    let (tx, rx) = mpsc::channel();
    let done = RcBlock::new(move |img: *mut CGImage, e: *mut NSError| {
        // SAFETY: both are null or valid for the duration of the call.
        let r = unsafe {
            match (img.as_ref(), e.as_ref()) {
                (Some(i), _) => to_rgba(i, max_side).ok_or_else(|| be("imagem vazia")),
                (None, Some(e)) => Err(sck_error(e)),
                (None, None) => Err(be("o sistema não devolveu a imagem")),
            }
        };
        let _ = tx.send(r);
    });
    // SAFETY: SCScreenshotManager exists since macOS 14, checked by the caller; the block may run on any thread.
    unsafe {
        let cfg = SCStreamConfiguration::new();
        if let Some(p) = part {
            cfg.setSourceRect(p);
        }
        cfg.setWidth(side(size.width));
        cfg.setHeight(side(size.height));
        cfg.setScalesToFit(true);
        cfg.setShowsCursor(false);
        cfg.setIgnoreShadowsSingleWindow(true);
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &cfg,
            Some(&done),
        );
    }
    wait(&rx, 10, "miniatura")?
}

/// macOS 13. Looked up at run time, because newer SDKs no longer have the function.
fn old_screenshot(window: Option<u32>, display: u32, part: Option<CGRect>, max_side: u32) -> Result<Rgba> {
    type Create = unsafe extern "C-unwind" fn(CGRect, u32, u32, u32) -> *mut CGImage;
    let f = symbol(c"CGWindowListCreateImage").ok_or_else(|| be("captura indisponível neste macOS"))?;
    // SAFETY: the documented signature, all of its options being 32-bit integers.
    let f = unsafe { std::mem::transmute::<NonNull<std::ffi::c_void>, Create>(f) };
    let img = match window {
        // SAFETY: plain values. 8 is "including window", 1 "ignore the frame of the shadow"; a null rectangle
        // stands for the bounds of the window.
        Some(id) => unsafe { f(CGRectNull, 8, id, 1) },
        None => {
            let b = display_bounds(display).ok_or(CaptureError::SourceGone)?;
            let r = part.map_or(b, |p| {
                cg(
                    b.origin.x + p.origin.x,
                    b.origin.y + p.origin.y,
                    p.size.width,
                    p.size.height,
                )
            });
            // SAFETY: plain values; 1 is "on screen only".
            unsafe { f(r, 1, 0, 0) }
        }
    };
    let img = NonNull::new(img).ok_or(CaptureError::SourceGone)?;
    // SAFETY: a "Create" function hands over one reference.
    let img = unsafe { CFRetained::from_raw(img) };
    to_rgba(&img, max_side).ok_or_else(|| be("imagem vazia"))
}

/// Everything that is not in every macOS since 13 must come through here: a direct reference makes the system
/// refuse to launch the app where it is missing. (Classes and methods are looked up lazily and are safe.)
fn symbol(name: &std::ffi::CStr) -> Option<NonNull<std::ffi::c_void>> {
    extern "C" {
        fn dlsym(handle: *mut std::ffi::c_void, symbol: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    }
    const RTLD_DEFAULT: *mut std::ffi::c_void = -2isize as *mut std::ffi::c_void;
    // SAFETY: the default handle of macOS and a C string.
    NonNull::new(unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) })
}
