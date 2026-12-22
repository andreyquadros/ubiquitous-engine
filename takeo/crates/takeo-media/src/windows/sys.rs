//! Errors, COM and Media Foundation lifetime, the clock.

use std::sync::OnceLock;
use windows::core::{HRESULT, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Threading::*;

/// 100 ns units, the time of Media Foundation, WASAPI and Windows.Graphics.Capture.
pub const HNS: i64 = 10_000_000;

/// Own type on purpose: `windows::core::Error` keeps its text in COM error info, which belongs to one thread.
#[derive(Debug, Clone)]
pub struct Error {
    pub hr: HRESULT,
    pub what: String,
}
pub type Result<T, E = Error> = std::result::Result<T, E>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.hr == E_FAIL {
            return f.write_str(&self.what);
        }
        write!(f, "{} ({:#010X} {})", self.what, self.hr.0, self.hr.message())
    }
}
impl std::error::Error for Error {}
impl From<windows::core::Error> for Error {
    #[track_caller]
    fn from(e: windows::core::Error) -> Self {
        let at = std::panic::Location::caller();
        let file = at.file().rsplit(['/', '\\']).next().unwrap_or_default();
        Self {
            hr: e.code(),
            what: format!("{file}:{}", at.line()),
        }
    }
}
pub fn err(what: impl Into<String>) -> Error {
    Error {
        hr: E_FAIL,
        what: what.into(),
    }
}

/// Names the call that failed.
pub trait Ctx<T> {
    fn ctx(self, what: &str) -> Result<T>;
}
impl<T> Ctx<T> for windows::core::Result<T> {
    fn ctx(self, what: &str) -> Result<T> {
        self.map_err(|e| Error {
            hr: e.code(),
            what: what.into(),
        })
    }
}
impl<T> Ctx<T> for Result<T> {
    fn ctx(self, what: &str) -> Result<T> {
        self.map_err(|e| Error {
            hr: e.hr,
            what: format!("{what}: {}", e.what),
        })
    }
}
/// For the COM functions that return an object through an out parameter: success without one is an error too.
pub fn out<T>(v: Option<T>, what: &str) -> Result<T> {
    v.ok_or_else(|| err(format!("{what}: resposta vazia")))
}

pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.as_ref().encode_wide().chain([0]).collect()
}
/// A path for Media Foundation, which takes names for addresses: it knows neither the `\\?\` form that
/// `Path::canonicalize` gives nor forward slashes.
pub fn wide_path(p: &std::path::Path) -> Vec<u16> {
    let mut v = wide(p);
    for c in &mut v {
        if *c == b'/' as u16 {
            *c = b'\\' as u16;
        }
    }
    let starts = |v: &[u16], s: &str| v.len() > s.len() && s.bytes().zip(v).all(|(a, b)| a as u16 == *b);
    if starts(&v, r"\\?\UNC\") {
        // `\\?\UNC\server` is `\\server`.
        v.drain(2..8);
    } else if starts(&v, r"\\?\") && v.get(5) == Some(&(b':' as u16)) {
        v.drain(..4);
    }
    v
}
pub fn from_wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

/// Keeps COM and Media Foundation alive while an object of theirs exists.
///
/// Decoders and encoders are created on whatever thread the caller has and may move to another one, so
/// `CoInitializeEx` on the creating thread would be wrong twice: it cannot be undone from the other thread, and on
/// an interface thread (STA) it fails. `CoIncrementMTAUsage` belongs to no thread: while the cookie lives, every
/// thread that never initialised COM is in the multithreaded apartment, where these objects live.
pub struct Runtime {
    cookie: CO_MTA_USAGE_COOKIE,
}
// SAFETY: the cookie is an opaque token that any thread may give back.
unsafe impl Send for Runtime {}
unsafe impl Sync for Runtime {}
impl Runtime {
    pub fn new() -> Result<Self> {
        // SAFETY: plain calls without pointers of ours; both are undone in `drop`, in reverse order.
        unsafe {
            let cookie = CoIncrementMTAUsage().ctx("CoIncrementMTAUsage")?;
            // Windows N/KN without the Media Feature Pack fails here.
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL).ctx("MFStartup") {
                let _ = CoDecrementMTAUsage(cookie);
                return Err(e);
            }
            Ok(Self { cookie })
        }
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: balances exactly the two calls of `new`.
        unsafe {
            let _ = MFShutdown();
            let _ = CoDecrementMTAUsage(self.cookie);
        }
    }
}

/// COM (multithreaded) and scheduling class of a worker thread of ours, undone when it ends. Never for a thread
/// that belongs to the interface: that one is single-threaded and must stay so.
pub struct ThreadCtx {
    com: bool,
    task: HANDLE,
}
impl ThreadCtx {
    /// `task`: a multimedia class such as `w!("Capture")`, or null for an ordinary thread.
    pub fn enter(task: PCWSTR) -> Self {
        // SAFETY: both calls act on the current thread; `drop` runs on the same one because the type is not `Send`.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let mut index = 0;
            let task = if task.is_null() {
                HANDLE::default()
            } else {
                AvSetMmThreadCharacteristicsW(task, &mut index).unwrap_or_default()
            };
            Self { com, task }
        }
    }
    pub fn plain() -> Self {
        Self::enter(PCWSTR::null())
    }
}
impl Drop for ThreadCtx {
    fn drop(&mut self) {
        // SAFETY: undoes only what `enter` did successfully, on the same thread.
        unsafe {
            if !self.task.is_invalid() {
                let _ = AvRevertMmThreadCharacteristics(self.task);
            }
            if self.com {
                CoUninitialize();
            }
        }
    }
}

/// `QueryPerformanceCounter` in 100 ns units: the clock behind the stamps of the screen, of the audio and of the
/// camera.
pub fn qpc_hns() -> i64 {
    let mut t = 0;
    // SAFETY: writes one i64. It cannot fail on any Windows we support.
    let _ = unsafe { QueryPerformanceCounter(&mut t) };
    qpc_to_hns(t)
}
pub fn qpc_to_hns(ticks: i64) -> i64 {
    static FREQ: OnceLock<i64> = OnceLock::new();
    let f = *FREQ.get_or_init(|| {
        let mut f = 0;
        // SAFETY: as above.
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1)
    });
    // In two parts: `ticks * 10^7` overflows after a day of uptime.
    ticks / f * HNS + ticks % f * HNS / f
}

/// A new, empty attribute store.
pub fn attributes(n: u32) -> Result<IMFAttributes> {
    let mut a = None;
    // SAFETY: `a` receives an owned reference.
    unsafe { MFCreateAttributes(&mut a, n)? };
    out(a, "MFCreateAttributes")
}
pub fn attr_string(a: &IMFAttributes, key: &windows::core::GUID) -> Option<String> {
    // SAFETY: on success `p` is a string allocated for us, freed once after it is copied.
    unsafe {
        let (mut p, mut n) = (windows::core::PWSTR::null(), 0);
        a.GetAllocatedString(key, &mut p, &mut n).ok()?;
        if p.is_null() {
            return None;
        }
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}
/// Takes over the array that `MFTEnumEx` and `MFEnumDeviceSources` allocate.
///
/// # Safety
/// `list` must be null or come from one of those two calls together with `n`, and must not be used again.
pub unsafe fn take_activates(list: *mut Option<IMFActivate>, n: u32) -> Vec<IMFActivate> {
    if list.is_null() {
        return vec![];
    }
    let v = (0..n as usize)
        .filter_map(|i| std::ptr::read(list.add(i)))
        .collect();
    CoTaskMemFree(Some(list as _));
    v
}

/// Copies what a media buffer holds.
pub fn buffer_bytes<R>(b: &IMFMediaBuffer, f: impl FnOnce(&[u8]) -> R) -> Result<R> {
    /// Unlocks even if `f` panics.
    struct Locked<'a>(&'a IMFMediaBuffer);
    impl Drop for Locked<'_> {
        fn drop(&mut self) {
            // SAFETY: made only after a successful `Lock`.
            let _ = unsafe { self.0.Unlock() };
        }
    }
    // SAFETY: between `Lock` and `Unlock` the pointer is valid for `len` bytes, and the slice does not outlive it.
    unsafe {
        let (mut p, mut len) = (std::ptr::null_mut(), 0);
        b.Lock(&mut p, None, Some(&mut len)).ctx("IMFMediaBuffer::Lock")?;
        let _locked = Locked(b);
        if p.is_null() {
            return Err(err("buffer de mídia vazio"));
        }
        Ok(f(std::slice::from_raw_parts(p, len as usize)))
    }
}
/// A sample in memory of `len` bytes, written by `fill`.
pub fn memory_sample(len: usize, fill: impl FnOnce(&mut [u8])) -> Result<IMFSample> {
    let size = u32::try_from(len).map_err(|_| err("amostra grande demais"))?;
    // SAFETY: the buffer has at least `len` bytes. It is zeroed before the slice exists, so no uninitialised byte is
    // ever visible, and the slice ends before `Unlock`.
    unsafe {
        let b = MFCreateMemoryBuffer(size).ctx("MFCreateMemoryBuffer")?;
        let mut p = std::ptr::null_mut();
        b.Lock(&mut p, None, None).ctx("IMFMediaBuffer::Lock")?;
        if p.is_null() {
            let _ = b.Unlock();
            return Err(err("buffer de mídia vazio"));
        }
        std::ptr::write_bytes(p, 0, len);
        fill(std::slice::from_raw_parts_mut(p, len));
        b.Unlock()?;
        b.SetCurrentLength(size)?;
        let s = MFCreateSample()?;
        s.AddBuffer(&b)?;
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_that_media_foundation_understands() {
        let f = |p: &str| from_wide(&wide_path(std::path::Path::new(p)));
        assert_eq!(f(r"\\?\C:\Vídeos\a b.mp4"), r"C:\Vídeos\a b.mp4");
        assert_eq!(f(r"\\?\UNC\casa\pasta\a.mp4"), r"\\casa\pasta\a.mp4");
        assert_eq!(f("C:/Users/x/a.mp4"), r"C:\Users\x\a.mp4");
        assert_eq!(f(r"\\casa\pasta\a.mp4"), r"\\casa\pasta\a.mp4");
        assert_eq!(f(r"\\?\Volume{1}\a.mp4"), r"\\?\Volume{1}\a.mp4");
        assert_eq!(f(""), "");
        assert_eq!(f(r"\\?\"), r"\\?\");
    }
}
