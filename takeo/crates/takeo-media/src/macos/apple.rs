//! Clock, `CMTime` and dictionary helpers, shared with the macOS recorder of `takeo-capture`. Not part of the
//! portable interface of this crate.

pub use super::pixels::{matrix, Lock};
pub use super::writer::{LiveWriter, Tags, VideoSpec};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::Message;
use objc2_core_foundation::{CFDictionary, CFRetained, CFString};
use objc2_core_media::{CMClock, CMSyncConvertTime, CMTime, CMTimeFlags};
use objc2_core_video::*;
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString};
use std::ptr::NonNull;

pub const NS: i64 = 1_000_000_000;
/// `kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange`: what every hardware codec takes without converting.
pub const NV12: u32 = u32::from_be_bytes(*b"420v");

/// The host clock, in nanoseconds: the one ScreenCaptureKit stamps its samples with.
pub fn host_now_ns() -> i64 {
    // SAFETY: reads a system clock; both functions are callable from any thread.
    cm_ns(unsafe { CMClock::host_time_clock().time() }).unwrap_or(0)
}

/// `None` for invalid, indefinite and infinite times.
pub fn cm_ns(t: CMTime) -> Option<i64> {
    // `CMTime` is packed: its fields are copied, never borrowed.
    let (value, scale, flags) = (t.value, t.timescale, t.flags);
    if !flags.contains(CMTimeFlags::Valid)
        || flags.intersects(CMTimeFlags::ImpliedValueFlagsMask)
        || scale <= 0
    {
        return None;
    }
    // Rounded, because a frame at 1/60 s must come back as 16667 us and not as 16666.
    let (n, d) = (value as i128 * NS as i128, scale as i128);
    i64::try_from((n + d / 2).div_euclid(d)).ok()
}
pub fn ns_cm(ns: i64) -> CMTime {
    cm(ns, NS as i32)
}
pub fn cm(value: i64, timescale: i32) -> CMTime {
    CMTime {
        value,
        timescale,
        flags: CMTimeFlags::Valid,
        epoch: 0,
    }
}
/// Converts a time of another clock (an audio device has its own) to host nanoseconds.
pub fn to_host_ns(t: CMTime, from: Option<&CMClock>) -> Option<i64> {
    match from {
        // SAFETY: both clocks are alive for the call.
        Some(c) => cm_ns(unsafe { CMSyncConvertTime(t, c, &CMClock::host_time_clock()) }),
        None => cm_ns(t),
    }
}

pub fn err_str(e: &NSError) -> String {
    format!("{} ({} {})", e.localizedDescription(), e.domain(), e.code())
}

/// AVFoundation's string constants are declared optional. Every one used here exists since macOS 10.13.
pub fn k<T: ?Sized>(s: Option<&'static T>) -> &'static T {
    s.expect("AVFoundation constant missing")
}
pub fn cfs(s: &'static CFString) -> &'static NSString {
    // SAFETY: CFString and NSString are toll-free bridged.
    unsafe { &*(s as *const CFString as *const NSString) }
}

pub type Dict = NSDictionary<NSString, AnyObject>;
pub fn dict(pairs: &[(&NSString, Retained<AnyObject>)]) -> Retained<Dict> {
    let keys: Vec<&NSString> = pairs.iter().map(|p| p.0).collect();
    let vals: Vec<Retained<AnyObject>> = pairs.iter().map(|p| p.1.clone()).collect();
    NSDictionary::from_retained_objects(&keys, &vals)
}
fn cf_dict(d: &Dict) -> &CFDictionary {
    // SAFETY: NSDictionary and CFDictionary are toll-free bridged.
    unsafe { &*(d as *const Dict as *const CFDictionary) }
}
/// Integers become integer `NSNumber`s: some validators of AVFoundation raise when given a double.
pub fn num(v: impl Into<f64>) -> Retained<AnyObject> {
    let v: f64 = v.into();
    if v.fract() == 0.0 {
        NSNumber::new_i64(v as i64).into()
    } else {
        NSNumber::new_f64(v).into()
    }
}
pub fn boolean(v: bool) -> Retained<AnyObject> {
    NSNumber::new_bool(v).into()
}
pub fn obj(s: &NSString) -> Retained<AnyObject> {
    s.retain().into()
}

/// Carries an Objective-C or Core Foundation object to another thread.
pub struct SendBox<T>(pub T);
// SAFETY: only built around objects that Apple documents (or that are immutable) as usable from any thread, and
// always handed over through a channel or a mutex, which orders the accesses.
unsafe impl<T> Send for SendBox<T> {}

pub type HeldBuffer = SendBox<CFRetained<CVPixelBuffer>>;
/// Keeps a picture beyond the callback that delivered it. `CVPixelBuffer`s are reference counted atomically.
pub fn hold(b: &CVPixelBuffer) -> HeldBuffer {
    // SAFETY: `b` is a live reference.
    SendBox(unsafe { CFRetained::retain(NonNull::from(b)) })
}

pub fn pixel_buffer_attrs(size: Option<(u32, u32)>) -> Retained<Dict> {
    // SAFETY: reading constants of CoreVideo.
    let (format, surface, metal, width, height) = unsafe {
        (
            cfs(kCVPixelBufferPixelFormatTypeKey),
            cfs(kCVPixelBufferIOSurfacePropertiesKey),
            cfs(kCVPixelBufferMetalCompatibilityKey),
            cfs(kCVPixelBufferWidthKey),
            cfs(kCVPixelBufferHeightKey),
        )
    };
    let mut v = vec![
        (format, num(NV12)),
        // An (empty) IOSurface entry lets the buffer travel to the codec without a copy.
        (surface, dict(&[]).into()),
        (metal, boolean(true)),
    ];
    if let Some((w, h)) = size {
        v.push((width, num(w)));
        v.push((height, num(h)));
    }
    dict(&v)
}

pub fn new_pool(width: u32, height: u32) -> Result<CFRetained<CVPixelBufferPool>, i32> {
    let attrs = pixel_buffer_attrs(Some((width, height)));
    let mut out = std::ptr::null_mut();
    // SAFETY: `attrs` holds values of the documented types and `out` is valid for the write.
    let r = unsafe { CVPixelBufferPool::create(None, None, Some(cf_dict(&attrs)), NonNull::from(&mut out)) };
    // SAFETY: a "Create" function hands over one reference.
    NonNull::new(out)
        .map(|p| unsafe { CFRetained::from_raw(p) })
        .ok_or(r)
}
pub fn new_buffer(pool: &CVPixelBufferPool) -> Result<CFRetained<CVPixelBuffer>, i32> {
    let mut out = std::ptr::null_mut();
    // SAFETY: `out` is valid for the write.
    let r = unsafe { CVPixelBufferPool::create_pixel_buffer(None, pool, NonNull::from(&mut out)) };
    // SAFETY: a "Create" function hands over one reference.
    NonNull::new(out)
        .map(|p| unsafe { CFRetained::from_raw(p) })
        .ok_or(r)
}

/// Whether a file has pictures that can be played, by the system's own judgement. For a recording whose writer
/// failed: what reached the disk may still be worth keeping.
pub fn has_picture(path: &std::path::Path) -> bool {
    super::decoder::probe(path).is_ok_and(|i| i.width > 0 && i.duration > 0)
}
