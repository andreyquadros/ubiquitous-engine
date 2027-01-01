//! Monitors and windows in physical pixels, their thumbnails, our own windows, and the privacy settings.

use super::rules::{region_px, stable_id, Front};
use crate::*;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::path::Path;
use std::sync::Mutex;
use takeo_media::os::pixels::{fit, PxRect};
use takeo_media::os::sys::{from_wide, wide};
use windows::core::{w, BOOL, PCWSTR, PWSTR};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn failed(what: &str) -> CaptureError {
    CaptureError::Backend(what.into())
}

/// Real pixels on this thread while it lives. Without it Windows hands out coordinates divided by the scale of some
/// monitor, whatever the program declared for its windows.
pub struct Physical {
    before: DPI_AWARENESS_CONTEXT,
    _thread: PhantomData<*const ()>,
}
impl Physical {
    pub fn enter() -> Self {
        Self {
            // SAFETY: changes only the current thread, where `drop` also runs because the type is not `Send`.
            before: unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) },
            _thread: PhantomData,
        }
    }
}
impl Drop for Physical {
    fn drop(&mut self) {
        // Null when `enter` was refused.
        if !self.before.is_invalid() {
            // SAFETY: gives back the value that `enter` received.
            unsafe { SetThreadDpiAwarenessContext(self.before) };
        }
    }
}

fn px(r: RECT) -> PxRect {
    let len = |a: i32, b: i32| b.saturating_sub(a).max(0) as u32;
    PxRect::new(r.left, r.top, len(r.left, r.right), len(r.top, r.bottom))
}
pub fn rect(r: PxRect) -> Rect {
    Rect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32)
}

// -------------------------------------------------------------------------------------------- monitors

#[derive(Debug, Clone)]
pub struct Monitor {
    /// `HMONITOR`, only good until the monitors change.
    pub handle: isize,
    /// `\\.\DISPLAY1`
    pub device: String,
    pub bounds: PxRect,
    pub scale: f32,
    pub primary: bool,
}
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(h: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the vector below, borrowed by nobody else during the enumeration.
        unsafe { (*(out.0 as *mut Vec<HMONITOR>)).push(h) };
        true.into()
    }
    let mut handles: Vec<HMONITOR> = vec![];
    // SAFETY: `each` runs before this returns and only with this vector.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut handles as isize)) };
    let mut v: Vec<Monitor> = handles
        .into_iter()
        .filter_map(|h| {
            let mut i = MONITORINFOEXW::default();
            i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            // SAFETY: the declared size says that this is the extended struct, which begins with the plain one.
            if !unsafe { GetMonitorInfoW(h, &raw mut i as *mut MONITORINFO) }.as_bool() {
                return None;
            }
            let (mut dx, mut dy) = (96, 96);
            // SAFETY: two out integers. On failure they keep 96.
            let _ = unsafe { GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
            Some(Monitor {
                handle: h.0 as isize,
                device: from_wide(&i.szDevice),
                bounds: px(i.monitorInfo.rcMonitor),
                scale: dx as f32 / 96.0,
                primary: i.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            })
        })
        .collect();
    v.sort_by_key(|m| (!m.primary, m.bounds.x, m.bounds.y));
    v
}
pub fn monitor(id: u64) -> Result<Monitor> {
    monitors()
        .into_iter()
        .find(|m| stable_id(&m.device) == id)
        .ok_or(CaptureError::SourceGone)
}

/// Device and product name ("DELL U2720Q") of each monitor.
fn product_names() -> Vec<(String, String)> {
    let (mut np, mut nm) = (0, 0);
    // SAFETY: the arrays have the sizes that are declared, and every header says the real size of its struct.
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).is_err() {
            return vec![];
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        let got = QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            None,
        );
        if got.is_err() {
            return vec![];
        }
        paths.truncate(np as usize);
        paths
            .iter()
            .filter_map(|p| {
                let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                s.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
                s.header.size = size_of_val(&s) as u32;
                s.header.adapterId = p.sourceInfo.adapterId;
                s.header.id = p.sourceInfo.id;
                let mut t = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
                t.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
                t.header.size = size_of_val(&t) as u32;
                t.header.adapterId = p.targetInfo.adapterId;
                t.header.id = p.targetInfo.id;
                // The pointers cover the whole structs, not only the headers.
                let ok = DisplayConfigGetDeviceInfo(&raw mut s as *mut _) == 0
                    && DisplayConfigGetDeviceInfo(&raw mut t as *mut _) == 0;
                let name = from_wide(&t.monitorFriendlyDeviceName);
                // The panels of laptops have no name.
                (ok && !name.is_empty()).then(|| (from_wide(&s.viewGdiDeviceName), name))
            })
            .collect()
    }
}

pub fn displays() -> Result<Vec<DisplayInfo>> {
    let _px = Physical::enter();
    let names = product_names();
    let all = monitors();
    if all.is_empty() {
        return Err(failed("nenhum monitor encontrado"));
    }
    Ok(all
        .into_iter()
        .enumerate()
        .map(|(i, m)| DisplayInfo {
            id: stable_id(&m.device),
            name: names
                .iter()
                .find(|n| n.0 == m.device)
                .map_or_else(|| format!("Monitor {}", i + 1), |n| n.1.clone()),
            width: m.bounds.w,
            height: m.bounds.h,
            bounds: rect(m.bounds),
            scale: m.scale,
            primary: m.primary,
        })
        .collect())
}

// --------------------------------------------------------------------------------------------- windows

pub fn hwnd(id: u64) -> HWND {
    HWND(id as usize as *mut _)
}
pub fn exists(h: HWND) -> bool {
    // SAFETY: takes any value.
    unsafe { IsWindow(Some(h)) }.as_bool()
}
pub fn minimised(h: HWND) -> bool {
    // SAFETY: takes any value.
    unsafe { IsIconic(h) }.as_bool()
}
/// What is seen of a window. `GetWindowRect` adds an invisible border of some pixels on three sides.
pub fn window_bounds(h: HWND) -> Option<PxRect> {
    let mut r = RECT::default();
    // SAFETY: `r` has the declared size.
    let seen = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &raw mut r as *mut _,
            size_of::<RECT>() as u32,
        )
    };
    if seen.is_err() {
        // SAFETY: `r` outlives the call.
        unsafe { GetWindowRect(h, &mut r) }.ok()?;
    }
    let r = px(r);
    (r.w > 0 && r.h > 0).then_some(r)
}
fn process_of(h: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: `pid` outlives the call.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}
fn class_of(h: HWND) -> String {
    let mut c = [0u16; 256];
    // SAFETY: a query that takes any window handle, and a buffer with its real size.
    unsafe { GetClassNameW(h, &mut c) };
    from_wide(&c)
}
/// Front to back.
fn top_level() -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        // SAFETY: as in `monitors`.
        unsafe { (*(out.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    // SAFETY: as in `monitors`.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut v as isize)) };
    v
}

pub fn windows() -> Result<Vec<WindowInfo>> {
    let _px = Physical::enter();
    // SAFETY: no arguments.
    let me = unsafe { GetCurrentProcessId() };
    Ok(top_level()
        .into_iter()
        .filter(|h| process_of(*h) != me)
        .filter_map(describe)
        .collect())
}
/// Whether a window of another program fills the monitor right now.
pub fn presenting(display: u64) -> bool {
    let Ok(monitor) = monitor(display) else {
        return false;
    };
    // SAFETY: no arguments.
    let me = unsafe { GetCurrentProcessId() };
    let windows: Vec<_> = top_level()
        .into_iter()
        // Our drawing overlay covers the monitor too.
        .filter(|h| process_of(*h) != me)
        .filter_map(|h| {
            // SAFETY: queries that take any window handle, and buffers with their real sizes.
            let (style, ex, class) = unsafe {
                if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
                    return None;
                }
                let mut cloaked = 0u32;
                let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &raw mut cloaked as *mut _, 4);
                if cloaked != 0 {
                    return None;
                }
                (
                    WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32),
                    WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32),
                    class_of(h),
                )
            };
            // The desktop covers the monitor by nature, and so do the sheets of drawing and performance tools,
            // which let clicks through.
            let sheet = ex.contains(WS_EX_TRANSPARENT) || ex.contains(WS_EX_NOACTIVATE);
            if sheet || ["Progman", "WorkerW"].contains(&class.as_str()) {
                return None;
            }
            Some(Front {
                rect: rect(window_bounds(h)?),
                topmost: ex.contains(WS_EX_TOPMOST),
                // SAFETY: takes any value.
                maximised: style.contains(WS_CAPTION) && unsafe { IsZoomed(h) }.as_bool(),
            })
        })
        .collect();
    super::rules::presenting(rect(monitor.bounds), &windows)
}
/// `None` for what nobody would call a window.
fn describe(h: HWND) -> Option<WindowInfo> {
    // SAFETY: queries that take any window handle, and buffers with their real sizes.
    let (title, class) = unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || GetAncestor(h, GA_ROOT) != h {
            return None;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        if ex.contains(WS_EX_TOOLWINDOW) && !ex.contains(WS_EX_APPWINDOW) {
            return None;
        }
        // Suspended Store applications and other virtual desktops are "visible", but not drawn.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &raw mut cloaked as *mut _, 4);
        if cloaked != 0 {
            return None;
        }
        let mut t = [0u16; 512];
        GetWindowTextW(h, &mut t);
        (from_wide(&t), class_of(h))
    };
    let desktop = [
        "Progman",
        "WorkerW",
        "Shell_TrayWnd",
        "Windows.UI.Core.CoreWindow",
    ];
    if title.trim().is_empty() || desktop.contains(&class.as_str()) {
        return None;
    }
    let bounds = window_bounds(h).filter(|r| r.w >= 64 && r.h >= 64)?;
    // Store applications all live in windows of the same host.
    let app = if class == "ApplicationFrameWindow" {
        title.clone()
    } else {
        program_name(process_of(h)).unwrap_or_else(|| title.clone())
    };
    Some(WindowInfo {
        id: h.0 as usize as u64,
        title,
        app,
        bounds: rect(bounds),
    })
}

/// "Google Chrome" for `chrome.exe`.
fn program_name(pid: u32) -> Option<String> {
    static NAMES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    // SAFETY: the handle is closed on every path, and `n` tells the size of the buffer and then what was written.
    let path = unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok()?;
        String::from_utf16_lossy(b.get(..n as usize)?)
    };
    let mut names = NAMES.lock().unwrap_or_else(|p| p.into_inner());
    let names = names.get_or_insert_default();
    if let Some(n) = names.get(&path) {
        return Some(n.clone());
    }
    let stem = Path::new(&path).file_stem()?.to_string_lossy().into_owned();
    let name = file_description(&path).unwrap_or(stem);
    names.insert(path, name.clone());
    Some(name)
}
fn file_description(path: &str) -> Option<String> {
    let path = wide(path);
    let path = PCWSTR(path.as_ptr());
    // SAFETY: `data` has the size that Windows asked for. The pointers of `VerQueryValueW` point inside it, and are
    // read within the length that came with them.
    unsafe {
        let size = GetFileVersionInfoSizeW(path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(path, None, size, data.as_mut_ptr() as *mut _).ok()?;
        let (mut p, mut n) = (std::ptr::null_mut(), 0);
        let table = w!(r"\VarFileInfo\Translation");
        if !VerQueryValueW(data.as_ptr() as *const _, table, &mut p, &mut n).as_bool() || p.is_null() || n < 4
        {
            return None;
        }
        let [lang, page] = (p as *const [u16; 2]).read_unaligned();
        let key = wide(format!(r"\StringFileInfo\{lang:04x}{page:04x}\FileDescription"));
        if !VerQueryValueW(data.as_ptr() as *const _, PCWSTR(key.as_ptr()), &mut p, &mut n).as_bool()
            || p.is_null()
        {
            return None;
        }
        let text: Vec<u16> = (0..n as usize)
            .map(|i| (p as *const u16).add(i).read_unaligned())
            .collect();
        Some(from_wide(&text).trim().to_string()).filter(|s| !s.is_empty())
    }
}

/// The class of a window of the event loop that Windows takes for visible and does not draw, because nobody ever told
/// how opaque it is: `exclude` would put a white square in the corner of the screen.
const EVENTS: &str = "Winit Thread Event Target";

/// # Safety
/// `h` is a window of this process.
unsafe fn exclude(h: HWND) -> windows::core::Result<()> {
    // Windows 10 refuses ("not enough memory") the windows that let the clicks through, until it is told how opaque
    // they are.
    if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0 != 0 {
        SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA)?;
    }
    if crate::others_see() {
        return Ok(());
    }
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)
}

/// Keeps every window of this program out of all captures while it lives; new ones are found by `refresh`.
#[derive(Default)]
pub struct Unseen {
    hidden: Vec<isize>,
    /// Said once: `refresh` runs ten times a second.
    refused: Vec<isize>,
}
impl Unseen {
    /// False when Windows cannot do it (before the 2004 version). The alternative there is a black box, which is
    /// worse than showing up.
    pub fn refresh(&mut self) -> bool {
        // SAFETY: no arguments.
        let me = unsafe { GetCurrentProcessId() };
        let mut all = true;
        for h in top_level().into_iter().filter(|h| process_of(*h) == me) {
            // SAFETY: queries and a setter on a window of this process.
            unsafe {
                let mut now = 0;
                if !IsWindowVisible(h).as_bool()
                    || GetWindowDisplayAffinity(h, &mut now).is_err()
                    || now != WDA_NONE.0
                    || class_of(h) == EVENTS
                {
                    continue;
                }
                match exclude(h) {
                    Ok(()) => self.hidden.push(h.0 as isize),
                    Err(e) => {
                        if !self.refused.contains(&(h.0 as isize)) {
                            self.refused.push(h.0 as isize);
                            tracing::warn!("window not excluded from the recording: {e:?}");
                        }
                        all = false;
                    }
                }
            }
        }
        all
    }
}
impl Drop for Unseen {
    fn drop(&mut self) {
        // SAFETY: no arguments.
        let me = unsafe { GetCurrentProcessId() };
        for h in self.hidden.drain(..).map(|h| HWND(h as *mut _)) {
            // Handles are reused: this one may be somebody else's by now.
            if process_of(h) == me {
                // SAFETY: a setter on a window of this process.
                let _ = unsafe { SetWindowDisplayAffinity(h, WDA_NONE) };
            }
        }
    }
}

// ------------------------------------------------------------------------------------------ thumbnails

/// A picture in memory that GDI draws on.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}
impl Canvas {
    fn new(w: i32, h: i32) -> Option<Self> {
        if w < 1 || h < 1 {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // Negative: the first row is the top one.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: `info` and `bits` outlive the call. What was created is released on failure here, else in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let mut bits = std::ptr::null_mut();
            match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) if !bits.is_null() => Some(Self {
                    dc,
                    bitmap,
                    before: SelectObject(dc, bitmap.into()),
                    bits: bits as *mut u8,
                    w,
                    h,
                }),
                other => {
                    if let Ok(b) = other {
                        let _ = DeleteObject(b.into());
                    }
                    let _ = DeleteDC(dc);
                    None
                }
            }
        }
    }
    /// Draws a part of another surface, scaled to the whole canvas.
    fn draw(&self, from: HDC, r: PxRect) -> bool {
        // SAFETY: both contexts are alive; GDI clips what is outside of them.
        unsafe {
            SetStretchBltMode(self.dc, HALFTONE);
            let _ = SetBrushOrgEx(self.dc, 0, 0, None);
            StretchBlt(
                self.dc,
                0,
                0,
                self.w,
                self.h,
                Some(from),
                r.x,
                r.y,
                r.w as i32,
                r.h as i32,
                SRCCOPY,
            )
            .as_bool()
        }
    }
    fn rgba(&self) -> Vec<u8> {
        // SAFETY: 32-bit rows need no padding, so the section has exactly this size; GDI is flushed before it is read.
        let bgra = unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, self.w as usize * self.h as usize * 4)
        };
        bgra.chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0], 255])
            .collect()
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: a bitmap can only be deleted when no context holds it.
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: came from `GetDC(None)`.
        unsafe { ReleaseDC(None, self.0) };
    }
}

/// Through GDI and not through the screen capture: that one blinks a yellow border around every item of the picker.
pub fn thumbnail(source: &Source, max_side: u32) -> Result<(u32, u32, Vec<u8>)> {
    let _px = Physical::enter();
    let small = |r: PxRect| {
        let (w, h) = fit(r.w.max(2), r.h.max(2), Some(max_side));
        Canvas::new(w as i32, h as i32).ok_or_else(|| failed("sem memória para a miniatura"))
    };
    let (display, region) = match source {
        Source::Window(id) => {
            let h = hwnd(*id);
            let (whole, seen) = window_rects(h)?;
            let full = Canvas::new(whole.w as i32, whole.h as i32)
                .ok_or_else(|| failed("sem memória para a miniatura"))?;
            // SAFETY: the context is alive. The window draws itself in it, which waits for its program: that is why
            // hung ones were refused.
            // 2 is PW_RENDERFULLCONTENT: without it browsers come out black.
            if !unsafe { PrintWindow(h, full.dc, PRINT_WINDOW_FLAGS(2)) }.as_bool() {
                return Err(failed("a janela não pôde ser desenhada"));
            }
            let c = small(seen)?;
            let inside = PxRect::new(seen.x - whole.x, seen.y - whole.y, seen.w, seen.h);
            if !c.draw(full.dc, inside) {
                return Err(failed("a janela não pôde ser desenhada"));
            }
            return Ok((c.w as u32, c.h as u32, c.rgba()));
        }
        Source::Display(id) => (*id, Rect::UNIT),
        Source::Region { display, rect } => (*display, *rect),
    };
    let b = monitor(display)?.bounds;
    let (x, y, w, h) = region_px(region, (b.w, b.h)).ok_or_else(|| failed("área de gravação vazia"))?;
    let r = PxRect::new(b.x + x, b.y + y, w, h);
    // SAFETY: the context of the whole desktop, released by `ScreenDc`.
    let screen = ScreenDc(unsafe { GetDC(None) });
    let c = small(r)?;
    if screen.0.is_invalid() || !c.draw(screen.0, r) {
        return Err(failed("a tela não pôde ser lida"));
    }
    Ok((c.w as u32, c.h as u32, c.rgba()))
}
/// The whole window, with its invisible borders, and the part that is seen.
fn window_rects(h: HWND) -> Result<(PxRect, PxRect)> {
    if !exists(h) {
        return Err(CaptureError::SourceGone);
    }
    // SAFETY: a query that takes any window.
    if minimised(h) || unsafe { IsHungAppWindow(h) }.as_bool() {
        return Err(failed("a janela está minimizada ou não responde"));
    }
    let mut r = RECT::default();
    // SAFETY: `r` outlives the call.
    unsafe { GetWindowRect(h, &mut r) }.map_err(|_| CaptureError::SourceGone)?;
    let whole = px(r);
    let seen = window_bounds(h).ok_or(CaptureError::SourceGone)?;
    Ok((whole, seen))
}

// ----------------------------------------------------------------------------------------- permissions

fn capability(p: Permission) -> Option<&'static str> {
    match p {
        Permission::Camera => Some("webcam"),
        Permission::Microphone => Some("microphone"),
        // Desktop programs need no permission to record the screen or to see clicks.
        Permission::Screen | Permission::Input => None,
    }
}
pub fn permission(p: Permission) -> PermissionState {
    let Some(name) = capability(p) else {
        return PermissionState::Granted;
    };
    let store = r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
    // The switch of the computer, the one of the person, and the one for programs from outside the Store.
    let keys = [
        (HKEY_LOCAL_MACHINE, format!(r"{store}\{name}")),
        (HKEY_CURRENT_USER, format!(r"{store}\{name}")),
        (HKEY_CURRENT_USER, format!(r"{store}\{name}\NonPackaged")),
    ];
    let denied = keys.iter().any(|(root, key)| {
        let key = wide(key);
        let mut v = [0u16; 32];
        let mut n = size_of_val(&v) as u32;
        // SAFETY: the strings end in zero and `n` is the size of the buffer in bytes.
        let r = unsafe {
            RegGetValueW(
                *root,
                PCWSTR(key.as_ptr()),
                w!("Value"),
                RRF_RT_REG_SZ,
                None,
                Some(v.as_mut_ptr() as *mut _),
                Some(&mut n),
            )
        };
        r.is_ok() && from_wide(&v) == "Deny"
    });
    if denied {
        PermissionState::Denied
    } else {
        PermissionState::Granted
    }
}
/// Windows never asks desktop programs: the only way is the settings page.
pub fn request_permission(p: Permission) {
    let page = match p {
        Permission::Camera => w!("ms-settings:privacy-webcam"),
        Permission::Microphone => w!("ms-settings:privacy-microphone"),
        Permission::Screen | Permission::Input => return,
    };
    // SAFETY: constant strings.
    let r = unsafe { ShellExecuteW(None, w!("open"), page, None, None, SW_SHOWNORMAL) };
    // Up to 32 it is an error code, a leftover of 16-bit Windows.
    if r.0 as usize <= 32 {
        tracing::warn!(code = r.0 as usize, "the settings page did not open");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        DefWindowProcW(h, msg, w, l)
    }
    /// The same that winit does.
    fn window(class: &str) -> HWND {
        let name = wide(class);
        // SAFETY: the name lives longer than the calls, and `proc` as long as the program.
        unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(proc),
                lpszClassName: PCWSTR(name.as_ptr()),
                ..Default::default()
            });
            let ex = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW;
            let (name, text) = (PCWSTR(name.as_ptr()), PCWSTR::null());
            let h = CreateWindowExW(ex, name, text, WS_OVERLAPPED, 0, 0, 0, 0, None, None, None, None);
            let h = h.expect("window");
            SetWindowLongPtrW(h, GWL_STYLE, (WS_VISIBLE | WS_POPUP).0 as isize);
            h
        }
    }

    #[test]
    fn hiding_our_windows_from_the_recording_shows_none_to_the_person() {
        let (events, sheet) = (window(EVENTS), window("Takeo test sheet"));
        Unseen::default().refresh();
        // SAFETY: a query on the windows above, which this thread destroys.
        let [events_drawn, sheet_drawn] = unsafe {
            [events, sheet].map(|h| {
                let told = GetLayeredWindowAttributes(h, None, None, None).is_ok();
                DestroyWindow(h).expect("destroyed");
                told
            })
        };
        assert!(sheet_drawn && !events_drawn, "{sheet_drawn} {events_drawn}");
    }
}
