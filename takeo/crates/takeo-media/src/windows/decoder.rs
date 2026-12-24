//! Media Foundation source reader: pictures as NV12 planes with exact seeking, and sound as f32.

use super::d3d::*;
use super::mp4;
use super::pcm::*;
use super::pixels::*;
use super::sys::*;
use crate::{ColorSpace, Matrix, MediaInfo, Nv12Frame};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use takeo_core::time::{Us, SEC};
use windows::core::{Interface, GUID, PCWSTR};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Variant::VARIANT;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
const SOURCE: u32 = MF_SOURCE_READER_MEDIASOURCE.0 as u32;

/// Decoding on until the wanted picture is cheaper than going back to a key frame.
const READ_ON: Us = SEC;

/// How pictures are produced, from the best to the most compatible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// The card decodes.
    Gpu,
    /// And also converts what does not come out as 8-bit NV12 (10-bit HEVC).
    GpuConvert,
    Cpu,
    CpuConvert,
    /// Without waiting for later pictures. Microsoft's decoder says the format with its first picture; in a video of a
    /// few pictures that happens after the end, and then the reader loses all of them.
    CpuPrompt,
}

/// Properties of the pictures; they may change in the middle of a file.
#[derive(Debug, Clone, Copy)]
pub struct Format {
    /// Size of the surface according to the type, and its visible part.
    height: u32,
    crop: PxRect,
    stride: u32,
    pub color: ColorSpace,
    /// Clockwise.
    rotation: u32,
}
impl Format {
    /// As it must be shown.
    pub fn size(&self) -> (u32, u32) {
        if self.rotation % 180 == 90 {
            (self.crop.h, self.crop.w)
        } else {
            (self.crop.w, self.crop.h)
        }
    }
}

/// A decoded picture that was not copied out of the decoder yet: most of those a seek goes through never are.
enum Pic {
    Raw(IMFSample, Us, Format),
    Done(Arc<Nv12Frame>),
}
impl Pic {
    fn pts(&self) -> Us {
        match self {
            Pic::Raw(_, t, _) => *t,
            Pic::Done(f) => f.pts,
        }
    }
}

pub struct Decoder {
    // The order of the fields is the order of release: Media Foundation goes last.
    queue: VecDeque<Pic>,
    reader: IMFSourceReader,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    /// Scales on the card; the texture has the wanted size.
    scaler: Option<(Converter, ID3D11Texture2D, (u32, u32))>,
    d3d: Option<Arc<D3d>>,
    path: PathBuf,
    info: MediaInfo,
    format: Format,
    native: Native,
    max_size: Option<u32>,
    /// Last picture handed out: asking for it again is common while paused.
    last: Option<Arc<Nv12Frame>>,
    /// Time of the last one read, wherever it went.
    read_to: Option<Us>,
    /// Subtracted from every time (see `mp4::Scan`).
    shift: Us,
    eof: bool,
    _runtime: Runtime,
}
// SAFETY: Media Foundation and Direct3D objects are free-threaded; `&mut self` keeps the calls one at a time.
unsafe impl Send for Decoder {}

/// What the file says about its video before anything is decoded.
#[derive(Debug, Clone, Copy, Default)]
pub struct Native {
    size: (u32, u32),
    rotation: u32,
    fps: f64,
    /// Some decoders do not pass these on.
    matrix: Option<u32>,
    range: Option<u32>,
    /// Declared by the container, which knows better than a decoder that guesses.
    colour: Option<ColorSpace>,
}

fn halves(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}

fn open_reader(path: &Path, attrs: Option<&IMFAttributes>) -> Result<IMFSourceReader> {
    let p = wide_path(path);
    // SAFETY: `p` ends in zero and outlives the call.
    unsafe { MFCreateSourceReaderFromURL(PCWSTR(p.as_ptr()), attrs) }.ctx("não foi possível abrir o arquivo")
}

/// Visible part of a picture of this type.
fn visible(t: &IMFMediaType) -> Result<(u32, PxRect)> {
    // SAFETY: getters; the blob is written into a struct of exactly the size that is declared.
    unsafe {
        let (w, h) = halves(t.GetUINT64(&MF_MT_FRAME_SIZE).ctx("MF_MT_FRAME_SIZE")?);
        let mut crop = PxRect::new(0, 0, w & !1, h & !1);
        for key in [&MF_MT_MINIMUM_DISPLAY_APERTURE, &MF_MT_GEOMETRIC_APERTURE] {
            let mut a = MFVideoArea::default();
            let raw = std::slice::from_raw_parts_mut(&mut a as *mut _ as *mut u8, size_of::<MFVideoArea>());
            if t.GetBlob(key, raw, None).is_ok() && a.Area.cx > 1 && a.Area.cy > 1 {
                crop = PxRect::new(
                    a.OffsetX.value as i32,
                    a.OffsetY.value as i32,
                    a.Area.cx as u32 & !1,
                    a.Area.cy as u32 & !1,
                );
                break;
            }
        }
        if crop.w < 2 || crop.h < 2 || crop.x < 0 || crop.y < 0 {
            return Err(err("tamanho de vídeo inválido"));
        }
        Ok((h, crop))
    }
}
fn number(t: &IMFMediaType, key: &GUID) -> Option<u32> {
    // SAFETY: a getter.
    unsafe { t.GetUINT32(key) }.ok()
}

/// Reads what the file declares, without decoding.
fn describe_file(r: &IMFSourceReader, path: &Path) -> Result<(MediaInfo, Native)> {
    let mut info = MediaInfo::default();
    let mut native = Native::default();
    let mut has_video = false;
    for i in 0..64 {
        // SAFETY: getters that return owned objects; past the last stream it is an error.
        let Ok(t) = (unsafe { r.GetNativeMediaType(i, 0) }) else {
            break;
        };
        // SAFETY: as above.
        let kind = unsafe { t.GetMajorType() }.unwrap_or_default();
        if kind == MFMediaType_Audio {
            info.has_audio = true;
        } else if kind == MFMediaType_Video && !has_video {
            let Ok((_, crop)) = visible(&t) else { continue };
            has_video = true;
            native.size = (crop.w, crop.h);
            native.matrix = number(&t, &MF_MT_YUV_MATRIX);
            native.range = number(&t, &MF_MT_VIDEO_NOMINAL_RANGE);
            native.rotation = number(&t, &MF_MT_VIDEO_ROTATION).unwrap_or(0) % 360;
            // SAFETY: as above.
            let (n, d) = unsafe { t.GetUINT64(&MF_MT_FRAME_RATE) }.map_or((0, 1), halves);
            native.fps = n as f64 / d.max(1) as f64;
            (info.width, info.height) = if native.rotation % 180 == 90 {
                (crop.h, crop.w)
            } else {
                (crop.w, crop.h)
            };
            info.fps = native.fps;
        }
    }
    let declared = if has_video {
        mp4::scan(path).and_then(|s| s.colour)
    } else {
        None
    };
    native.colour = declared.and_then(|(matrix, full_range)| {
        let matrix = match matrix {
            1 => Matrix::Bt709,
            5 | 6 => Matrix::Bt601,
            9 | 10 => Matrix::Bt2020,
            _ => return None,
        };
        Some(ColorSpace { matrix, full_range })
    });
    if !has_video && !info.has_audio {
        return Err(Error {
            hr: MF_E_UNSUPPORTED_BYTESTREAM_TYPE,
            what: "o arquivo não tem vídeo nem áudio".into(),
        });
    }
    // SAFETY: a getter; the conversion checks the type of the variant.
    let d = unsafe { r.GetPresentationAttribute(SOURCE, &MF_PD_DURATION) }
        .ok()
        .and_then(|v| u64::try_from(&v).ok())
        .unwrap_or(0);
    info.duration = (d / 10) as Us;
    // A recording interrupted by a crash has no duration in its header.
    if info.duration == 0 {
        info.duration = mp4::scan(path).and_then(|s| s.fragments).unwrap_or(0);
    }
    Ok((info, native))
}

pub fn probe(path: &Path) -> Result<MediaInfo> {
    let _rt = Runtime::new()?;
    let r = open_reader(path, None)?;
    describe_file(&r, path).map(|d| d.0)
}

impl Decoder {
    pub fn open(path: &Path, max_size: Option<u32>) -> Result<Self> {
        let gpu = D3d::shared()
            .inspect_err(|e| tracing::warn!("no Direct3D: {e}"))
            .ok()
            .filter(|d| d.video);
        let mut last = err("nenhum decodificador");
        for way in [
            Way::Gpu,
            Way::GpuConvert,
            Way::Cpu,
            Way::CpuConvert,
            Way::CpuPrompt,
        ] {
            let d3d = match way {
                Way::Gpu | Way::GpuConvert if gpu.is_none() => continue,
                Way::Gpu | Way::GpuConvert => gpu.clone(),
                _ => None,
            };
            match Self::open_way(path, way, d3d, max_size) {
                Ok(d) => return Ok(d),
                Err(e) => {
                    tracing::debug!(?way, "decoder refused: {e}");
                    last = e;
                }
            }
        }
        Err(last)
    }
    /// Without the graphics card, to check what it wrote.
    pub fn open_memory(path: &Path) -> Result<Self> {
        Self::open_way(path, Way::Cpu, None, None)
    }

    fn open_way(path: &Path, way: Way, d3d: Option<Arc<D3d>>, max_size: Option<u32>) -> Result<Self> {
        let runtime = Runtime::new()?;
        let reader = Self::reader(path, way, d3d.as_deref())?;
        let (info, native) = describe_file(&reader, path)?;
        // SAFETY: a getter that returns an owned object.
        let t = unsafe { reader.GetCurrentMediaType(VIDEO) }.ctx("GetCurrentMediaType")?;
        let mut me = Self {
            queue: VecDeque::new(),
            format: format_of(&t, &native)?,
            reader,
            staging: None,
            scaler: None,
            d3d,
            path: path.into(),
            info,
            native,
            max_size,
            last: None,
            read_to: None,
            shift: 0,
            eof: false,
            _runtime: runtime,
        };
        // Decoding one picture now makes broken files and refused formats fail here, where there is another way to
        // try, and tells the real size.
        let mut first = me.read()?.ok_or_else(|| err("o arquivo não tem nenhum quadro"))?;
        if let Some(s) = mp4::scan(path) {
            me.shift = s.shift(first.pts());
            if let Pic::Raw(_, t, _) = &mut first {
                *t -= me.shift;
            }
            me.read_to = Some(first.pts());
        }
        (me.info.width, me.info.height) = me.format.size();
        let first = me.convert(first)?;
        me.queue.push_back(Pic::Done(first));
        Ok(me)
    }

    fn reader(path: &Path, way: Way, d3d: Option<&D3d>) -> Result<IMFSourceReader> {
        let a = attributes(4)?;
        // SAFETY: on success the service is one owned reference of the interface asked for. The others are setters that
        // copy or take a reference to their arguments. The manager is kept alive by the
        // attribute store, which the reader holds.
        unsafe {
            a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, d3d.is_some() as u32)?;
            if let Some(d) = d3d {
                let (mut token, mut m) = (0, None);
                MFCreateDXGIDeviceManager(&mut token, &mut m)?;
                let m = out(m, "MFCreateDXGIDeviceManager")?;
                m.ResetDevice(&d.device, token).ctx("ResetDevice")?;
                a.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &m)?;
            }
            // Only when needed: the converter is slower, and has ideas of its own about colours and rotation.
            match way {
                Way::GpuConvert => a.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?,
                Way::CpuConvert => a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?,
                Way::CpuPrompt => a.SetUINT32(&MF_LOW_LATENCY, 1)?,
                _ => {}
            }
            let r = open_reader(path, Some(&a))?;
            r.SetStreamSelection(ALL, false)?;
            r.SetStreamSelection(VIDEO, true).ctx("o arquivo não tem vídeo")?;
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            // Fails for HEVC and AV1 when their extension from the Microsoft Store is missing.
            r.SetCurrentMediaType(VIDEO, None, &t)
                .ctx("não há decodificador para este vídeo")?;
            if way == Way::CpuPrompt {
                // The attribute of the reader does not reach every decoder.
                let mut p = std::ptr::null_mut();
                let got = r.GetServiceForStream(VIDEO, &GUID::zeroed(), &ICodecAPI::IID, &mut p);
                if got.is_ok() && !p.is_null() {
                    let api = ICodecAPI::from_raw(p);
                    let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
                }
            }
            Ok(r)
        }
    }

    pub fn info(&self) -> &MediaInfo {
        &self.info
    }
    pub fn on_gpu(&self) -> bool {
        self.d3d.is_some()
    }

    /// Next picture of the file, not converted yet. After an error of the card it goes on in memory.
    fn read(&mut self) -> Result<Option<Pic>> {
        match self.read_sample() {
            Err(e) if self.d3d.is_some() && self.read_to.is_some() => {
                tracing::warn!("decoding on the card failed, going on in memory: {e}");
                let done = self.read_to.unwrap_or(0);
                self.leave_gpu()?;
                self.position(done)?;
                while let Some(p) = self.read_sample()? {
                    if p.pts() > done {
                        return Ok(Some(p));
                    }
                }
                Ok(None)
            }
            r => r,
        }
    }
    fn read_sample(&mut self) -> Result<Option<Pic>> {
        // A null sample without the end of the stream is legal, but not for ever.
        for _ in 0..10_000 {
            if self.eof {
                return Ok(None);
            }
            let (mut flags, mut t, mut s) = (0u32, 0i64, None);
            // SAFETY: the out parameters outlive the call; `s` receives an owned reference.
            unsafe {
                self.reader
                    .ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut t), Some(&mut s))
                    .ctx("erro ao ler o vídeo")?;
            }
            let has = |f: MF_SOURCE_READER_FLAG| flags & f.0 as u32 != 0;
            if has(MF_SOURCE_READERF_ERROR) {
                return Err(err("o arquivo de vídeo está danificado"));
            }
            // Decoders learn the size, the row length and the padding only from the first picture.
            if has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
                // SAFETY: a getter that returns an owned object.
                let t = unsafe { self.reader.GetCurrentMediaType(VIDEO) }?;
                self.format = format_of(&t, &self.native)?;
            }
            if has(MF_SOURCE_READERF_ENDOFSTREAM) {
                self.eof = true;
            }
            if let Some(s) = s {
                let t = t / 10 - self.shift;
                self.read_to = Some(t);
                return Ok(Some(Pic::Raw(s, t, self.format)));
            }
        }
        Err(err("o decodificador não devolve imagens"))
    }

    fn leave_gpu(&mut self) -> Result<()> {
        let mut last = err("nenhum decodificador");
        for way in [Way::Cpu, Way::CpuConvert] {
            match Self::reader(&self.path, way, None) {
                Ok(r) => {
                    self.reader = r;
                    // SAFETY: a getter that returns an owned object.
                    let t = unsafe { self.reader.GetCurrentMediaType(VIDEO) }?;
                    self.format = format_of(&t, &self.native)?;
                    (self.scaler, self.staging, self.d3d) = (None, None, None);
                    self.eof = false;
                    return Ok(());
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Goes to the key frame at or before `t`.
    fn position(&mut self, t: Us) -> Result<()> {
        self.queue.clear();
        // It would no longer be the neighbour of what is read next.
        self.last = None;
        self.eof = false;
        // Past the end the reader may refuse; the last second always has a picture to stop at.
        let end = (self.info.duration - SEC).max(0);
        let t = if self.info.duration > 0 { t.min(end) } else { t };
        // The time of the reader is not shifted, so this lands at most a few pictures early.
        let v = PROPVARIANT::from(t.max(0).saturating_mul(10));
        // SAFETY: a null format means 100 ns units, and the variant (VT_I8) outlives the call.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &v) }.ctx("erro ao posicionar o vídeo")
    }

    pub fn seek(&mut self, t: Us) -> Result<()> {
        let t = t.max(0);
        let shown = self.last.clone().map(Pic::Done);
        let from = shown
            .into_iter()
            .chain(self.queue.pop_front())
            .collect::<Vec<_>>();
        // The one on screen, then what was already read.
        for p in from.into_iter().rev() {
            self.queue.push_front(p);
        }
        let near = self
            .queue
            .front()
            .is_some_and(|p| p.pts() <= t && t - p.pts() <= READ_ON);
        if near {
            return self.read_on(t);
        }
        // Long still stretches are normal in a screen recording, and some readers land after the wanted time: step
        // back until a picture is old enough.
        for back in [0, 2 * SEC, 20 * SEC, Us::MAX] {
            let at = t.saturating_sub(back).max(0);
            self.position(at)?;
            match self.read()? {
                Some(p) if p.pts() <= t || at == 0 => {
                    self.queue.push_front(p);
                    return self.read_on(t);
                }
                None if at == 0 => return Ok(()),
                _ => {}
            }
        }
        Ok(())
    }
    /// Leaves at the front of the queue the last picture that is not after `t`, or the first of all.
    fn read_on(&mut self, t: Us) -> Result<()> {
        loop {
            if self.queue.len() < 2 {
                match self.read()? {
                    Some(p) => self.queue.push_back(p),
                    None => return Ok(()),
                }
            }
            match self.queue.get(1) {
                Some(next) if next.pts() <= t => {
                    self.queue.pop_front();
                }
                _ => return Ok(()),
            }
        }
    }

    pub fn next_picture(&mut self) -> Result<Option<Arc<Nv12Frame>>> {
        let p = match self.queue.pop_front() {
            Some(p) => Some(p),
            None => self.read()?,
        };
        let Some(p) = p else { return Ok(None) };
        let f = self.convert(p)?;
        self.last = Some(f.clone());
        Ok(Some(f))
    }

    fn convert(&mut self, p: Pic) -> Result<Arc<Nv12Frame>> {
        let (s, t, format) = match p {
            Pic::Done(f) => return Ok(f),
            Pic::Raw(s, t, f) => (s, t, f),
        };
        match self.planes(&s, t, format) {
            Err(e) if self.d3d.is_some() => {
                tracing::warn!("reading back from the card failed, going on in memory: {e}");
                drop(s);
                self.leave_gpu()?;
                self.position(t)?;
                while let Some(p) = self.read_sample()? {
                    if p.pts() >= t {
                        if let Pic::Raw(s, t, f) = p {
                            return self.planes(&s, t, f).map(Arc::new);
                        }
                    }
                }
                Err(e)
            }
            r => r.map(Arc::new),
        }
    }

    fn planes(&mut self, s: &IMFSample, pts: Us, f: Format) -> Result<Nv12Frame> {
        let (mut y, mut uv) = (vec![], vec![]);
        // SAFETY: a getter that returns an owned object; a sample with pictures has at least one buffer.
        let buf = unsafe { s.GetBufferByIndex(0) }.ctx("GetBufferByIndex")?;
        let tex = match &self.d3d {
            Some(_) => super::writer::texture_of(&buf)?,
            None => None,
        };
        let (mut w, mut h) = (f.crop.w, f.crop.h);
        if let (Some(d), Some((tex, sub))) = (self.d3d.clone(), tex) {
            (w, h) = self.card_planes(&d, &tex, sub, &f, &mut y, &mut uv)?;
        } else if !memory_planes(s, &buf, &f, &mut y, &mut uv)? {
            return Err(err("quadro de vídeo incompleto"));
        }
        (w, h) = rotate_nv12(w, h, &mut y, &mut uv, f.rotation);
        Ok(Nv12Frame {
            width: w,
            height: h,
            pts,
            y,
            y_stride: w,
            uv,
            uv_stride: w,
            color: f.color,
        })
    }

    fn card_planes(
        &mut self,
        d: &D3d,
        tex: &ID3D11Texture2D,
        sub: u32,
        f: &Format,
        y: &mut Vec<u8>,
        uv: &mut Vec<u8>,
    ) -> Result<(u32, u32)> {
        let td = describe(tex);
        if td.Format != DXGI_FORMAT_NV12 {
            return Err(err("a textura do decodificador não é NV12"));
        }
        let (mut tex, mut sub, mut crop, mut size) = (tex.clone(), sub, f.crop, (td.Width, td.Height));
        // Smaller pictures are much cheaper to bring back. Full range stays out: the converter works in limited range.
        let small = fit(crop.w, crop.h, self.max_size);
        if small != (crop.w, crop.h) && !f.color.full_range {
            match self.shrink(d, &tex, sub, size, crop, small) {
                Ok(t) => {
                    (tex, sub, size) = (t, 0, small);
                    crop = PxRect::new(0, 0, small.0, small.1);
                }
                Err(e) => {
                    tracing::warn!("scaling on the card failed: {e}");
                    (self.scaler, self.max_size) = (None, None);
                }
            }
        }
        if self.staging.as_ref().is_none_or(|s| (s.1, s.2) != size) {
            let t = d.texture(size.0, size.1, DXGI_FORMAT_NV12, TexUse::Readback)?;
            self.staging = Some((t, size.0, size.1));
        }
        let staging = out(self.staging.as_ref(), "textura")?;
        let ok = d.read_back(&tex, sub, &staging.0, |b, pitch| {
            let rows = size.1 as usize;
            copy_nv12(b, Surface { pitch, rows }, crop, y, uv)
        })?;
        if !ok {
            return Err(err("quadro de vídeo incompleto"));
        }
        Ok((crop.w, crop.h))
    }
    fn shrink(
        &mut self,
        d: &D3d,
        tex: &ID3D11Texture2D,
        sub: u32,
        src: (u32, u32),
        crop: PxRect,
        small: (u32, u32),
    ) -> Result<ID3D11Texture2D> {
        if self
            .scaler
            .as_ref()
            .is_none_or(|s| s.0.src != src || s.2 != small)
        {
            let c = Converter::new(d, Input::Nv12, src, small)?;
            let t = d.texture(small.0, small.1, DXGI_FORMAT_NV12, TexUse::Render)?;
            self.scaler = Some((c, t, small));
        }
        let (c, t, _) = out(self.scaler.as_mut(), "conversor")?;
        c.convert((tex, sub), crop, (t, 0), PxRect::new(0, 0, small.0, small.1))?;
        Ok(t.clone())
    }
}

/// The picture of a sample in ordinary memory, packed and upright: size, luma, colours.
pub fn memory_picture(s: &IMFSample, f: &Format) -> Result<(u32, u32, Vec<u8>, Vec<u8>)> {
    let (mut y, mut uv) = (vec![], vec![]);
    // SAFETY: a getter that returns an owned object.
    let buf = unsafe { s.GetBufferByIndex(0) }.ctx("GetBufferByIndex")?;
    if !memory_planes(s, &buf, f, &mut y, &mut uv)? {
        return Err(err("quadro de vídeo incompleto"));
    }
    let (w, h) = rotate_nv12(f.crop.w, f.crop.h, &mut y, &mut uv, f.rotation);
    Ok((w, h, y, uv))
}

/// Copies the planes out of ordinary memory. False when the buffer is too short.
fn memory_planes(
    s: &IMFSample,
    buf: &IMFMediaBuffer,
    f: &Format,
    y: &mut Vec<u8>,
    uv: &mut Vec<u8>,
) -> Result<bool> {
    if let Ok(b) = buf.cast::<IMF2DBuffer2>() {
        struct Locked<'a>(&'a IMF2DBuffer2);
        impl Drop for Locked<'_> {
            fn drop(&mut self) {
                // SAFETY: made only after a successful `Lock2DSize`.
                let _ = unsafe { self.0.Unlock2D() };
            }
        }
        let (mut line, mut start, mut pitch, mut len) =
            (std::ptr::null_mut(), std::ptr::null_mut(), 0i32, 0u32);
        // SAFETY: the out parameters outlive the call. Until `Unlock2D` the buffer is readable for `len` bytes from
        // `start`; the slice begins at the first row, `line`, and is shortened by its distance from `start`.
        unsafe {
            b.Lock2DSize(
                MF2DBuffer_LockFlags_Read,
                &mut line,
                &mut pitch,
                &mut start,
                &mut len,
            )
            .ctx("Lock2DSize")?;
            let _locked = Locked(&b);
            let before = (line as usize).wrapping_sub(start as usize);
            if line.is_null() || start.is_null() || pitch <= 0 || before >= len as usize {
                return Err(err("quadro com linhas em ordem desconhecida"));
            }
            let bytes = std::slice::from_raw_parts(line as *const u8, len as usize - before);
            return Ok(Surface::from_len(bytes.len(), pitch as usize, f.height as usize)
                .is_some_and(|s| copy_nv12(bytes, s, f.crop, y, uv)));
        }
    }
    // SAFETY: a getter that returns an owned object.
    let b = unsafe { s.ConvertToContiguousBuffer() }.ctx("ConvertToContiguousBuffer")?;
    buffer_bytes(&b, |bytes| {
        Surface::from_len(bytes.len(), f.stride as usize, f.height as usize)
            .is_some_and(|s| copy_nv12(bytes, s, f.crop, y, uv))
    })
}

pub fn format_of(t: &IMFMediaType, native: &Native) -> Result<Format> {
    let (height, crop) = visible(t)?;
    // SAFETY: a getter.
    let (width, _) = halves(unsafe { t.GetUINT64(&MF_MT_FRAME_SIZE) }?);
    let stride = number(t, &MF_MT_DEFAULT_STRIDE).map_or(width, |s| (s as i32).unsigned_abs());
    let known = |key, other: Option<u32>| number(t, key).filter(|&v| v != 0).or(other);
    let is = |v: Option<u32>, m: MFVideoTransferMatrix| v == Some(m.0 as u32);
    let m = known(&MF_MT_YUV_MATRIX, native.matrix);
    let matrix = if is(m, MFVideoTransferMatrix_BT709) {
        Matrix::Bt709
    } else if is(m, MFVideoTransferMatrix_BT601) {
        Matrix::Bt601
    } else if is(m, MFVideoTransferMatrix_BT2020_10) || is(m, MFVideoTransferMatrix_BT2020_12) {
        Matrix::Bt2020
    } else if crop.h >= 720 || crop.w >= 1280 {
        // Untagged: the convention of every player.
        Matrix::Bt709
    } else {
        Matrix::Bt601
    };
    let range = known(&MF_MT_VIDEO_NOMINAL_RANGE, native.range);
    let full_range = range == Some(MFNominalRange_0_255.0 as u32);
    // A converter in the chain may have turned the picture already.
    let turned = native.rotation % 180 == 90
        && native.size.0 != native.size.1
        && (crop.w > crop.h) != (native.size.0 > native.size.1);
    Ok(Format {
        height,
        crop,
        stride: stride.max(1),
        color: native.colour.unwrap_or(ColorSpace { matrix, full_range }),
        rotation: if turned { 0 } else { native.rotation },
    })
}

/// The first audio track, as interleaved stereo f32 at 48 kHz; sample `n` is at `n / 48000` s of the file.
pub fn decode_audio(path: &Path) -> Result<Vec<f32>> {
    const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let _rt = Runtime::new()?;
    let r = open_reader(path, None)?;
    // SAFETY: setters without pointers.
    unsafe {
        r.SetStreamSelection(ALL, false)?;
        r.SetStreamSelection(AUDIO, true).ctx("o arquivo não tem áudio")?;
    }
    let mut layout = audio_layout(&r, AUDIO)?;
    let mut pcm = Pcm::default();
    let mut empty = 0;
    loop {
        let (mut flags, mut t, mut s) = (0u32, 0i64, None);
        // SAFETY: the out parameters outlive the call; `s` receives an owned reference.
        unsafe {
            r.ReadSample(AUDIO, 0, None, Some(&mut flags), Some(&mut t), Some(&mut s))
                .ctx("erro ao ler o áudio")?;
        }
        let has = |f: MF_SOURCE_READER_FLAG| flags & f.0 as u32 != 0;
        if has(MF_SOURCE_READERF_ERROR) {
            return Err(err("o arquivo de áudio está danificado"));
        }
        if has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
            let new = current_layout(&r, AUDIO)?;
            // HE-AAC tells its real rate only here. In the middle it would need another resampler.
            if new.rate != layout.rate && !pcm.samples.is_empty() {
                return Err(err("o áudio muda de frequência no meio do arquivo"));
            }
            layout = new;
        }
        empty += 1;
        if let Some(s) = s {
            empty = 0;
            // SAFETY: a getter that returns an owned object.
            let b = unsafe { s.ConvertToContiguousBuffer() }.ctx("ConvertToContiguousBuffer")?;
            buffer_bytes(&b, |bytes| pcm.append(t, bytes, layout))?.map_err(err)?;
        }
        if has(MF_SOURCE_READERF_ENDOFSTREAM) {
            return Ok(to_48k(pcm.samples, layout.rate));
        }
        if empty > 10_000 {
            return Err(err("o decodificador não devolve áudio"));
        }
    }
}
/// Asks for what the program uses, which the reader converts to on most systems, and otherwise takes the rate and
/// the channels of the file.
fn audio_layout(r: &IMFSourceReader, stream: u32) -> Result<Layout> {
    let mut last = err("áudio");
    for (float, whole) in [(true, true), (true, false), (false, false)] {
        // SAFETY: setters that copy their arguments.
        let set = unsafe {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            let sub = if float {
                &MFAudioFormat_Float
            } else {
                &MFAudioFormat_PCM
            };
            t.SetGUID(&MF_MT_SUBTYPE, sub)?;
            t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, if float { 32 } else { 16 })?;
            if whole {
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 8)?;
                t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 48_000 * 8)?;
            }
            r.SetCurrentMediaType(stream, None, &t)
        };
        let got = set
            .ctx("não há decodificador para este áudio")
            .and_then(|()| current_layout(r, stream));
        match got {
            Ok(l) => return Ok(l),
            Err(e) => last = e,
        }
    }
    Err(last)
}
fn current_layout(r: &IMFSourceReader, stream: u32) -> Result<Layout> {
    // SAFETY: getters that return owned objects and plain values.
    let (t, sub) = unsafe {
        let t = r.GetCurrentMediaType(stream).ctx("GetCurrentMediaType(áudio)")?;
        let sub = t.GetGUID(&MF_MT_SUBTYPE)?;
        (t, sub)
    };
    let get = |key| number(&t, key).unwrap_or(0);
    let float = sub == MFAudioFormat_Float;
    let (rate, channels) = (
        get(&MF_MT_AUDIO_SAMPLES_PER_SECOND),
        get(&MF_MT_AUDIO_NUM_CHANNELS) as usize,
    );
    let bits = get(&MF_MT_AUDIO_BITS_PER_SAMPLE);
    let known = float && bits == 32 || sub == MFAudioFormat_PCM && bits == 16;
    if !known || rate == 0 || channels == 0 {
        return Err(err("formato de áudio inesperado"));
    }
    Ok(Layout {
        rate,
        channels,
        float,
    })
}
