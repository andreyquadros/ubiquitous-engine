//! Pictures of the screen: Windows.Graphics.Capture, or Desktop Duplication for monitors when that is refused or
//! cannot leave the pointer out. The order of attempts follows openscreen (MIT).

use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_media::os::d3d::*;
use takeo_media::os::pixels::PxRect;
use takeo_media::os::sys::*;
use windows::core::{factory, IInspectable, Interface};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::Direct3D11::*;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

#[derive(Debug, Clone, Copy)]
pub enum Target {
    Monitor(isize),
    Window(isize),
}

struct Event(HANDLE);
// SAFETY: an event is made to be used from several threads.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}
impl Event {
    fn new() -> Result<Self> {
        // SAFETY: an unnamed event that resets itself.
        Ok(Self(
            unsafe { CreateEventW(None, false, false, None) }.ctx("CreateEventW")?,
        ))
    }
    fn set(&self) {
        // SAFETY: the handle lives as long as `self`.
        let _ = unsafe { SetEvent(self.0) };
    }
    fn wait(&self, ms: u32) {
        // SAFETY: as above.
        unsafe { WaitForSingleObject(self.0, ms) };
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// One is held, one is being written and one is spare; with two, pictures are lost under load.
const BUFFERS: i32 = 3;
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

/// The threads of the system only raise an event; one thread of ours takes the pictures and talks to the card.
pub struct Wgc {
    d3d: D3d,
    device: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    _item: GraphicsCaptureItem,
    size: SizeInt32,
    held: Option<Direct3D11CaptureFrame>,
    wake: Arc<Event>,
    closed: Arc<AtomicBool>,
    /// Windows 10 before 2004 draws the pointer in the picture.
    cursor_drawn: bool,
}
// SAFETY: the pool is free-threaded, the other objects are agile, and `&mut self` keeps the calls one at a time.
unsafe impl Send for Wgc {}

/// Asks once for the right to record without the yellow border (Windows 11). Older systems do not know the question.
fn may_hide_border() -> bool {
    let ask = || -> windows::core::Result<bool> {
        let op = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)?;
        let until = Instant::now() + Duration::from_millis(500);
        // 0 is "started".
        while op.Status()?.0 == 0 {
            if Instant::now() > until {
                let _ = op.Cancel();
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        use windows::Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus;
        Ok(op.GetResults()? == AppCapabilityAccessStatus::Allowed)
    };
    ask().unwrap_or(false)
}

impl Wgc {
    fn new(d3d: &D3d, target: Target) -> Result<Self> {
        // The factories of WinRT classes are remembered for the life of the process, so the apartment they live in
        // must not end with the first recording.
        static APARTMENT: std::sync::OnceLock<Option<Runtime>> = std::sync::OnceLock::new();
        APARTMENT.get_or_init(|| Runtime::new().ok());

        if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            return Err(err("a captura de tela do Windows não está disponível"));
        }
        let interop =
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().ctx("GraphicsCaptureItem")?;
        // SAFETY: a stale handle is refused with an error; the objects are owned by smart pointers.
        let (item, device) = unsafe {
            let item: GraphicsCaptureItem = match target {
                // Refused on some Windows 10 machines although `IsSupported` says yes.
                Target::Monitor(h) => interop
                    .CreateForMonitor(HMONITOR(h as _))
                    .ctx("CreateForMonitor")?,
                Target::Window(h) => interop.CreateForWindow(HWND(h as _)).ctx("CreateForWindow")?,
            };
            let dxgi: IDXGIDevice = d3d.device.cast()?;
            let device: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
            (item, device)
        };
        let size = item.Size()?;
        if size.Width < 2 || size.Height < 2 {
            return Err(err("a janela está minimizada ou vazia"));
        }
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, FORMAT, BUFFERS, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        // Each of these came with a later Windows; the setter fails where it does not exist.
        let cursor_drawn = session.SetIsCursorCaptureEnabled(false).is_err();
        if may_hide_border() {
            let _ = session.SetIsBorderRequired(false);
        }
        // Menus and lists of a window.
        let _ = session.SetIncludeSecondaryWindows(true);

        let wake = Arc::new(Event::new()?);
        let closed = Arc::new(AtomicBool::new(false));
        let w = wake.clone();
        pool.FrameArrived(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
            w.set();
            Ok(())
        }))?;
        let (w, c) = (wake.clone(), closed.clone());
        item.Closed(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
            c.store(true, Release);
            w.set();
            Ok(())
        }))?;
        session.StartCapture().ctx("StartCapture")?;
        Ok(Self {
            d3d: d3d.clone(),
            device,
            pool,
            session,
            _item: item,
            size,
            held: None,
            wake,
            closed,
            cursor_drawn,
        })
    }
    fn poll(&mut self) -> bool {
        // An empty pool answers with a null object, which arrives here as an error.
        while let Ok(f) = self.pool.TryGetNextFrame() {
            if let Some(old) = self.held.replace(f) {
                let _ = old.Close();
            }
        }
        self.held.is_some()
    }
    fn take(&mut self, crop: impl Fn((u32, u32)) -> PxRect, own: &mut Copy) -> Result<Option<i64>> {
        let Some(frame) = self.held.take() else {
            return Ok(None);
        };
        // Closed on every path, or the pool runs dry.
        struct Closing(Direct3D11CaptureFrame);
        impl Drop for Closing {
            fn drop(&mut self) {
                let _ = self.0.Close();
            }
        }
        let frame = Closing(frame);
        let time = frame.0.SystemRelativeTime()?.Duration;
        let content = frame.0.ContentSize()?;
        // SAFETY: on success the texture is an owned reference of the interface asked for.
        let tex: ID3D11Texture2D = unsafe {
            frame
                .0
                .Surface()?
                .cast::<IDirect3DDxgiInterfaceAccess>()?
                .GetInterface()?
        };
        // After a change of size the texture still has the old one: only what both have is valid.
        let d = describe(&tex);
        let size = (
            d.Width.min(content.Width.max(0) as u32),
            d.Height.min(content.Height.max(0) as u32),
        );
        if size.0 >= 2 && size.1 >= 2 {
            own.fill(&self.d3d, &tex, crop(size))?;
        }
        drop(tex);
        drop(frame);
        if content != self.size && content.Width > 1 && content.Height > 1 {
            self.size = content;
            self.pool
                .Recreate(&self.device, FORMAT, BUFFERS, content)
                .ctx("Recreate")?;
        }
        Ok(Some(time))
    }
}
impl Drop for Wgc {
    fn drop(&mut self) {
        if let Some(f) = self.held.take() {
            let _ = f.Close();
        }
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// Never draws the pointer. Monitors only, and not rotated ones, which it hands over sideways.
pub struct Duplication {
    d3d: D3d,
    output: IDXGIOutput1,
    dup: Option<IDXGIOutputDuplication>,
    size: (u32, u32),
    copy: ID3D11Texture2D,
    /// Time of the picture in `copy`, when it was not taken yet.
    fresh: Option<i64>,
    started: bool,
    retry: Instant,
}
// SAFETY: as for `Wgc`.
unsafe impl Send for Duplication {}
impl Duplication {
    /// With a device of its own: it only works on the adapter that drives the monitor, which on a laptop with two
    /// cards is not always the first.
    fn new(monitor: isize) -> Result<Self> {
        // SAFETY: getters and constructors that return owned objects.
        unsafe {
            let f: IDXGIFactory1 = CreateDXGIFactory1()?;
            for a in 0.. {
                let Ok(adapter) = f.EnumAdapters1(a) else { break };
                for o in 0.. {
                    let Ok(output) = adapter.EnumOutputs(o) else { break };
                    let desc = output.GetDesc()?;
                    if desc.Monitor.0 as isize != monitor {
                        continue;
                    }
                    if desc.Rotation.0 > DXGI_MODE_ROTATION_IDENTITY.0 {
                        return Err(err("monitor girado"));
                    }
                    let d3d = D3d::new(Some(adapter.GetDesc1()?.AdapterLuid))?;
                    let output: IDXGIOutput1 = output.cast()?;
                    let dup = output.DuplicateOutput(&d3d.device).ctx("DuplicateOutput")?;
                    let (size, copy) = Self::copy_for(&d3d, &dup)?;
                    return Ok(Self {
                        d3d,
                        output,
                        dup: Some(dup),
                        size,
                        copy,
                        fresh: None,
                        started: false,
                        retry: Instant::now(),
                    });
                }
            }
        }
        Err(err("o monitor não pertence a nenhum adaptador"))
    }
    fn copy_for(d3d: &D3d, dup: &IDXGIOutputDuplication) -> Result<((u32, u32), ID3D11Texture2D)> {
        // SAFETY: a getter that returns a plain struct.
        let m = unsafe { dup.GetDesc() }.ModeDesc;
        let t = d3d.texture(m.Width, m.Height, DXGI_FORMAT_B8G8R8A8_UNORM, TexUse::Render)?;
        Ok(((m.Width, m.Height), t))
    }
    fn wait(&mut self, ms: u32) -> Result<()> {
        let Some(dup) = &self.dup else {
            // The secure desktop (administrator prompt, lock screen) and changes of mode end it. The recording goes
            // on with the last picture until it can be rebuilt.
            std::thread::sleep(Duration::from_millis(ms.min(50) as u64));
            if self.retry.elapsed() > Duration::from_millis(500) {
                self.retry = Instant::now();
                // SAFETY: returns an owned object.
                if let Ok(d) = unsafe { self.output.DuplicateOutput(&self.d3d.device) } {
                    (self.size, self.copy) = Self::copy_for(&self.d3d, &d)?;
                    (self.dup, self.fresh) = (Some(d), None);
                    self.started = false;
                }
            }
            return Ok(());
        };
        let (mut info, mut res) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
        // SAFETY: the out parameters outlive the call.
        match unsafe { dup.AcquireNextFrame(ms, &mut info, &mut res) } {
            Ok(()) => {
                // Zero: only the pointer moved. The first one always brings the whole picture.
                let r = if info.LastPresentTime != 0 || !self.started {
                    self.started = true;
                    self.fresh = Some(match info.LastPresentTime {
                        0 => qpc_hns(),
                        t => qpc_to_hns(t),
                    });
                    let whole = PxRect::new(0, 0, self.size.0, self.size.1);
                    out(res, "AcquireNextFrame").and_then(|r| {
                        copy_region(&self.d3d, &r.cast::<ID3D11Texture2D>()?, whole, &self.copy);
                        Ok(())
                    })
                } else {
                    Ok(())
                };
                // SAFETY: gives back the picture acquired above, which nobody holds any more.
                let _ = unsafe { dup.ReleaseFrame() };
                r
            }
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => Ok(()),
            Err(e) if e.code() == DXGI_ERROR_DEVICE_REMOVED => Err(e).ctx("a placa de vídeo foi reiniciada"),
            Err(e) => {
                tracing::warn!("duplication interrupted: {e:?}");
                self.dup = None;
                Ok(())
            }
        }
    }
}

/// Our copy of the recorded part: the textures of the system must go back at once.
pub struct Copy {
    pub tex: Option<ID3D11Texture2D>,
    /// Of the texture, which only grows.
    pub size: (u32, u32),
    /// What the last picture filled, from the top left corner.
    pub valid: (u32, u32),
}
impl Copy {
    pub fn new() -> Self {
        Self {
            tex: None,
            size: (0, 0),
            valid: (0, 0),
        }
    }
    fn fill(&mut self, d: &D3d, src: &ID3D11Texture2D, r: PxRect) -> Result<()> {
        if self.tex.is_none() || r.w > self.size.0 || r.h > self.size.1 {
            let size = (r.w.max(self.size.0), r.h.max(self.size.1));
            self.tex = Some(d.texture(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, TexUse::Render)?);
            self.size = size;
        }
        copy_region(d, src, r, out(self.tex.as_ref(), "textura")?);
        self.valid = (r.w, r.h);
        Ok(())
    }
}

pub enum Frames {
    Wgc(Wgc),
    Dup(Duplication),
}
impl Frames {
    /// Returns with the first picture already waiting, or fails.
    pub fn open(target: Target) -> Result<Self> {
        let wgc = D3d::new(None).and_then(|d| Wgc::new(&d, target)).map(Self::Wgc);
        let wgc = wgc.and_then(|f| f.ready());
        let monitor = match (&wgc, target) {
            (Ok(f), Target::Monitor(m)) if f.cursor_drawn() => m,
            (Err(e), Target::Monitor(m)) => {
                tracing::warn!("Windows.Graphics.Capture refused, trying duplication: {e}");
                m
            }
            _ => return wgc,
        };
        match Duplication::new(monitor).map(Self::Dup).and_then(|f| f.ready()) {
            Ok(f) => Ok(f),
            Err(e) => {
                tracing::warn!("duplication refused: {e}");
                wgc
            }
        }
    }
    fn ready(mut self) -> Result<Self> {
        let until = Instant::now() + Duration::from_secs(3);
        while !self.poll()? {
            if self.closed() || Instant::now() > until {
                return Err(err("nenhuma imagem chegou da tela"));
            }
            self.wait(50)?;
        }
        Ok(self)
    }
    pub fn d3d(&self) -> &D3d {
        match self {
            Self::Wgc(w) => &w.d3d,
            Self::Dup(d) => &d.d3d,
        }
    }
    pub fn size(&self) -> (u32, u32) {
        match self {
            Self::Wgc(w) => (w.size.Width.max(0) as u32, w.size.Height.max(0) as u32),
            Self::Dup(d) => d.size,
        }
    }
    pub fn cursor_drawn(&self) -> bool {
        matches!(self, Self::Wgc(w) if w.cursor_drawn)
    }
    /// The window was closed or the monitor was disconnected.
    pub fn closed(&self) -> bool {
        matches!(self, Self::Wgc(w) if w.closed.load(Acquire))
    }
    /// Keeps the newest picture. True when there is one that was not taken.
    pub fn poll(&mut self) -> Result<bool> {
        match self {
            Self::Wgc(w) => Ok(w.poll()),
            Self::Dup(d) => {
                d.wait(0)?;
                Ok(d.fresh.is_some())
            }
        }
    }
    /// Sleeps until something new may have come, `ms` at most.
    pub fn wait(&mut self, ms: u32) -> Result<()> {
        match self {
            Self::Wgc(w) => {
                w.wake.wait(ms);
                Ok(())
            }
            Self::Dup(d) => d.wait(ms),
        }
    }
    /// Copies the part that `crop` chooses, given the size of the whole, and returns when it was shown.
    pub fn take(&mut self, crop: impl Fn((u32, u32)) -> PxRect, own: &mut Copy) -> Result<Option<i64>> {
        match self {
            Self::Wgc(w) => w.take(crop, own),
            Self::Dup(d) => {
                let Some(t) = d.fresh.take() else { return Ok(None) };
                own.fill(&d.d3d, &d.copy, crop(d.size))?;
                Ok(Some(t))
            }
        }
    }
}
