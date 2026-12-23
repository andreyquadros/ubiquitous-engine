//! MP4 files through the Media Foundation sink writer: export, screen recording and camera.
//!
//! Order of attempts: textures into the graphics card's encoder, memory into it, Microsoft's software H.264. The
//! order, writing each picture one late and the watchdog of `finish` follow openscreen's `mf_encoder.cpp` (MIT).

use super::d3d::*;
use super::pixels::{bgra_to_nv12, PxRect};
use super::sys::*;
use crate::VideoCodec;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, GUID, PCWSTR};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Variant::VARIANT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// NV12 textures from `Pool`, encoded by the card.
    GpuTextures,
    /// NV12 in memory; still the card's encoder where there is one.
    Memory,
    Software,
}

#[derive(Debug, Clone)]
pub struct WriterConfig {
    pub path: PathBuf,
    /// Both even.
    pub width: u32,
    pub height: u32,
    /// Nominal: every picture keeps its own time.
    pub fps: u32,
    pub bitrate: u32,
    pub codec: VideoCodec,
    /// One stereo 48 kHz AAC track.
    pub audio: bool,
    /// Readable up to the last fragment whatever happens. `mp4::index_fragments` finishes it.
    pub fragmented: bool,
    /// Live: `write` never waits for the encoder. Otherwise it waits when too much is queued.
    pub live: bool,
}

/// Set when a hardware encoder hung or failed in the middle of a file: from then on only the software one is used.
static HARDWARE_BROKEN: AtomicBool = AtomicBool::new(false);

/// Closes the file whatever happens to the writer: one that fails half-way may keep it open, and then the next
/// attempt dies with a sharing violation.
struct OutFile(IMFByteStream);
impl Drop for OutFile {
    fn drop(&mut self) {
        // SAFETY: closing twice is an ignored error.
        let _ = unsafe { self.0.Close() };
    }
}
/// The sink writer does not own the sink it is given.
struct Sink(IMFMediaSink);
impl Drop for Sink {
    fn drop(&mut self) {
        // SAFETY: the writer that used it is gone (field order of `Mp4Writer`).
        let _ = unsafe { self.0.Shutdown() };
    }
}

pub struct Mp4Writer {
    cfg: WriterConfig,
    mode: Mode,
    hardware: Option<bool>,
    // The order of the fields is the order in which things are released.
    pending: Option<(IMFSample, i64)>,
    codec_api: Option<ICodecAPI>,
    pool: Option<IMFVideoSampleAllocatorEx>,
    writer: IMFSinkWriter,
    _sink: Option<Sink>,
    _file: OutFile,
    _manager: Option<IMFDXGIDeviceManager>,
    _runtime: Runtime,
    video: u32,
    audio: Option<u32>,
    last: i64,
    last_key: i64,
    audio_frames: i64,
    /// Pictures encoded when the queue was last seen standing still.
    stuck_at: Option<u64>,
}
// SAFETY: Media Foundation objects are free-threaded; `&mut self` keeps the calls one at a time.
unsafe impl Send for Mp4Writer {}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

fn video_type(cfg: &WriterConfig, subtype: &GUID) -> Result<IMFMediaType> {
    // SAFETY: setters that copy their arguments.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(cfg.width, cfg.height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(cfg.fps.max(1), 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        // On both types: the encoder writes them in the stream and the file writer in the header.
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        Ok(t)
    }
}
fn encoded_type(cfg: &WriterConfig) -> Result<IMFMediaType> {
    let (subtype, profile) = match cfg.codec {
        // Without a profile the encoders choose Constrained Baseline.
        VideoCodec::H264 => (MFVideoFormat_H264, eAVEncH264VProfile_High.0),
        VideoCodec::Hevc => (MFVideoFormat_HEVC, eAVEncH265VProfile_Main_420_8.0),
    };
    let t = video_type(cfg, &subtype)?;
    // SAFETY: setters that copy their arguments.
    unsafe {
        t.SetUINT32(&MF_MT_AVG_BITRATE, cfg.bitrate)?;
        t.SetUINT32(&MF_MT_MPEG2_PROFILE, profile as u32)?;
    }
    Ok(t)
}
fn audio_type(aac: bool) -> Result<IMFMediaType> {
    // SAFETY: setters that copy their arguments.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        if aac {
            t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            // The encoder takes exactly 12000, 16000, 20000 or 24000 bytes a second.
            t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
            t.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            t.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
        } else {
            t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 48_000 * 4)?;
        }
        Ok(t)
    }
}

/// Makes Microsoft's software encoder findable even when a broken driver hides it. Only for this process, and only
/// while a writer is being opened.
struct SoftwareH264;
impl SoftwareH264 {
    fn register() -> Result<Self> {
        let info = |sub| MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: sub,
        };
        // SAFETY: the arrays and the name outlive the call, which copies them.
        unsafe {
            MFTRegisterLocalByCLSID(
                &CLSID_MSH264EncoderMFT,
                &MFT_CATEGORY_VIDEO_ENCODER,
                w!("Microsoft H264 software encoder"),
                MFT_ENUM_FLAG_SYNCMFT.0 as u32,
                Some(&[info(MFVideoFormat_NV12)]),
                Some(&[info(MFVideoFormat_H264)]),
            )
        }
        .ctx("MFTRegisterLocalByCLSID")?;
        Ok(Self)
    }
}
impl Drop for SoftwareH264 {
    fn drop(&mut self) {
        // SAFETY: undoes `register`.
        let _ = unsafe { MFTUnregisterLocalByCLSID(CLSID_MSH264EncoderMFT) };
    }
}

/// Names of the encoders of this computer; with `hardware`, only those of the graphics cards.
pub fn encoders(codec: VideoCodec, hardware: bool) -> Vec<String> {
    let Ok(_rt) = Runtime::new() else { return vec![] };
    let out = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: match codec {
            VideoCodec::H264 => MFVideoFormat_H264,
            VideoCodec::Hevc => MFVideoFormat_HEVC,
        },
    };
    let mut flags = MFT_ENUM_FLAG_HARDWARE.0 | MFT_ENUM_FLAG_SORTANDFILTER.0;
    if !hardware {
        flags |= MFT_ENUM_FLAG_SYNCMFT.0 | MFT_ENUM_FLAG_ASYNCMFT.0;
    }
    let (mut list, mut n) = (std::ptr::null_mut(), 0);
    // SAFETY: on success `list` is an array of `n` objects that becomes ours, and `take_activates` takes it over.
    let found = unsafe {
        let r = MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG(flags),
            None,
            Some(&out),
            &mut list,
            &mut n,
        );
        if r.is_err() {
            return vec![];
        }
        take_activates(list, n)
    };
    found
        .iter()
        .map(|a| attr_string(a, &MFT_FRIENDLY_NAME_Attribute).unwrap_or_else(|| "?".into()))
        .collect()
}

impl Mp4Writer {
    /// Opens with the best way that works on this computer. The ones that use the graphics card are tried on a small
    /// file first, once per size: drivers that accept everything and then write black or nothing do exist, and this
    /// is the only moment when that costs nothing.
    pub fn create(cfg: &WriterConfig, d3d: Option<&D3d>) -> Result<Self> {
        if !cfg.width.is_multiple_of(2) || !cfg.height.is_multiple_of(2) || cfg.width < 2 || cfg.height < 2 {
            return Err(err(format!(
                "tamanho de vídeo {}x{} (precisa ser par)",
                cfg.width, cfg.height
            )));
        }
        let _rt = Runtime::new()?;
        let d3d = d3d.filter(|d| d.video);
        let mut last = Error {
            hr: MF_E_TOPO_CODEC_NOT_FOUND,
            what: match cfg.codec {
                VideoCodec::H264 => "nenhum codificador H.264",
                VideoCodec::Hevc => "este computador não tem codificador HEVC",
            }
            .into(),
        };
        for fragmented in [true, false] {
            if fragmented && !cfg.fragmented {
                continue;
            }
            for mode in modes(cfg.codec, d3d.is_some()) {
                let cfg = WriterConfig {
                    fragmented,
                    ..cfg.clone()
                };
                let r = trial(&cfg, mode, d3d).and_then(|()| Self::open(&cfg, mode, d3d));
                match r {
                    Ok(w) => {
                        let hardware = w.hardware;
                        tracing::info!(?mode, ?hardware, fragmented, path = %cfg.path.display(), "encoder");
                        return Ok(w);
                    }
                    Err(e) => {
                        tracing::warn!(?mode, fragmented, "encoder refused: {e}");
                        last = e;
                    }
                }
            }
        }
        Err(last)
    }

    /// Opens with exactly this mode.
    pub fn open(cfg: &WriterConfig, mode: Mode, d3d: Option<&D3d>) -> Result<Self> {
        let runtime = Runtime::new()?;
        let _soft = if mode == Mode::Software {
            SoftwareH264::register().map_err(|e| tracing::debug!("{e}")).ok()
        } else {
            None
        };
        let attrs = attributes(6)?;
        let encoded = encoded_type(cfg)?;
        let path = wide_path(&cfg.path);
        // SAFETY: attribute setters copy their arguments, `path` ends in zero and outlives the call, and every object
        // is owned by a smart pointer whose release order is that of the fields of `Mp4Writer`.
        unsafe {
            attrs.SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                (mode != Mode::Software) as u32,
            )?;
            // The writer's own throttle blocks one track until the other catches up: with one thread feeding both it
            // would never return. `wait_for_room` limits the queue instead.
            attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let mut manager = None;
            if mode == Mode::GpuTextures {
                let d = d3d.ok_or_else(|| err("sem adaptador de vídeo"))?;
                let mut token = 0;
                MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
                let m = out(manager.clone(), "MFCreateDXGIDeviceManager")?;
                m.ResetDevice(&d.device, token).ctx("ResetDevice")?;
                attrs.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &m)?;
            }
            // Readable too: the container reads back what it wrote.
            let file = OutFile(
                MFCreateFile(
                    MF_ACCESSMODE_READWRITE,
                    MF_OPENMODE_DELETE_IF_EXIST,
                    MF_FILEFLAGS_NONE,
                    PCWSTR(path.as_ptr()),
                )
                .ctx("MFCreateFile")?,
            );
            let aac = if cfg.audio { Some(audio_type(true)?) } else { None };
            let (mut sink, mut audio) = (None, None);
            let (writer, video) = if cfg.fragmented {
                let s = Sink(
                    MFCreateFMPEG4MediaSink(&file.0, &encoded, aac.as_ref())
                        .ctx("MFCreateFMPEG4MediaSink")?,
                );
                if let Ok(a) = s.0.cast::<IMFAttributes>() {
                    let _ = a.SetUINT64(&MF_MPEG4SINK_MIN_FRAGMENT_DURATION, HNS as u64);
                }
                let w =
                    MFCreateSinkWriterFromMediaSink(&s.0, &attrs).ctx("MFCreateSinkWriterFromMediaSink")?;
                // The streams exist already, in an order that nobody promises.
                let mut video = None;
                for i in 0..s.0.GetStreamSinkCount()? {
                    let kind =
                        s.0.GetStreamSinkByIndex(i)?
                            .GetMediaTypeHandler()?
                            .GetMajorType()?;
                    if kind == MFMediaType_Video {
                        video = Some(i);
                    } else {
                        audio = Some(i);
                    }
                }
                sink = Some(s);
                (w, out(video, "MFCreateFMPEG4MediaSink")?)
            } else {
                let w = MFCreateSinkWriterFromURL(PCWSTR::null(), &file.0, &attrs)
                    .ctx("MFCreateSinkWriterFromURL")?;
                let video = w.AddStream(&encoded).ctx("AddStream(vídeo)")?;
                if let Some(t) = &aac {
                    audio = Some(w.AddStream(t).ctx("AddStream(AAC)")?);
                }
                (w, video)
            };
            let mut me = Self {
                cfg: cfg.clone(),
                mode,
                hardware: None,
                pending: None,
                codec_api: None,
                pool: None,
                writer,
                _sink: sink,
                _file: file,
                _manager: manager,
                _runtime: runtime,
                video,
                audio,
                last: -1,
                last_key: 0,
                audio_frames: 0,
                stuck_at: None,
            };
            me.configure()?;
            Ok(me)
        }
    }

    fn configure(&mut self) -> Result<()> {
        let cfg = &self.cfg;
        let input = video_type(cfg, &MFVideoFormat_NV12)?;
        // Read by the encoder only before its types are set; through `ICodecAPI` it would be too late.
        let enc = attributes(2)?;
        // SAFETY: attribute setters copy their arguments. The out pointers of `GetServiceForStream` and
        // `MFCreateVideoSampleAllocatorEx` receive one owned reference of the requested interface, taken over by
        // `from_raw` only after success and a null check.
        unsafe {
            if self.mode != Mode::GpuTextures {
                input.SetUINT32(&MF_MT_DEFAULT_STRIDE, cfg.width)?;
            }
            enc.SetUINT32(&CODECAPI_AVEncMPVDefaultBPictureCount, 0)?;
            // Explicit, because some encoders write one key frame for the whole file and every seek would then decode
            // from the start.
            let seconds = if cfg.live { 1 } else { 2 };
            enc.SetUINT32(&CODECAPI_AVEncMPVGOPSize, cfg.fps.max(1) * seconds)?;
            self.writer
                .SetInputMediaType(self.video, &input, &enc)
                .ctx("SetInputMediaType(NV12)")?;
            if let Some(a) = self.audio {
                self.writer
                    .SetInputMediaType(a, &audio_type(false)?, None)
                    .ctx("SetInputMediaType(PCM)")?;
            }

            let mut p = std::ptr::null_mut();
            let service =
                self.writer
                    .GetServiceForStream(self.video, &GUID::zeroed(), &ICodecAPI::IID, &mut p);
            if service.is_ok() && !p.is_null() {
                let api = ICodecAPI::from_raw(p);
                if self.mode != Mode::Software {
                    // Constant rate is the default of the hardware: 17 Mbit/s for a still desktop. Best effort.
                    let vbr = VARIANT::from(eAVEncCommonRateControlMode_UnconstrainedVBR.0 as u32);
                    let _ = api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &vbr);
                    let _ = api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(cfg.bitrate));
                }
                self.codec_api = Some(api);
            }

            if self.mode == Mode::GpuTextures {
                let m = out(self._manager.as_ref(), "IMFDXGIDeviceManager")?;
                let mut p = std::ptr::null_mut();
                MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut p)?;
                if p.is_null() {
                    return Err(err("MFCreateVideoSampleAllocatorEx: resposta vazia"));
                }
                let pool = IMFVideoSampleAllocatorEx::from_raw(p);
                pool.SetDirectXManager(m).ctx("SetDirectXManager")?;
                let a = attributes(2)?;
                a.SetUINT32(&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32)?;
                let bind = D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0;
                a.SetUINT32(&MF_SA_D3D11_BINDFLAGS, bind as u32)?;
                pool.InitializeSampleAllocatorEx(4, 16, &a, &input)
                    .ctx("InitializeSampleAllocatorEx")?;
                self.pool = Some(pool);
            }
            self.writer.BeginWriting().ctx("BeginWriting")?;
        }
        self.hardware = self.detect_hardware();
        Ok(())
    }

    /// The attribute that asks for hardware is only a wish: look at what was really built.
    fn detect_hardware(&self) -> Option<bool> {
        let ex: IMFSinkWriterEx = self.writer.cast().ok()?;
        for i in 0..16 {
            let (mut kind, mut t) = (GUID::zeroed(), None);
            // SAFETY: both out parameters outlive the call; `t` receives an owned reference.
            unsafe {
                ex.GetTransformForStream(self.video, i, Some(&mut kind), &mut t)
                    .ok()?;
                if kind == MFT_CATEGORY_VIDEO_ENCODER {
                    let a = t?.GetAttributes().ok()?;
                    return Some(a.GetStringLength(&MFT_ENUM_HARDWARE_URL_Attribute).is_ok());
                }
            }
        }
        None
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn config(&self) -> &WriterConfig {
        &self.cfg
    }
    pub fn name(&self) -> String {
        let how = match (self.mode, self.hardware) {
            (Mode::Software, _) | (_, Some(false)) => "software",
            _ => "hardware",
        };
        format!("Media Foundation ({how})")
    }
    /// Textures to draw the pictures in, only in `Mode::GpuTextures`. It may be used on another thread.
    pub fn pool(&self) -> Option<Pool> {
        self.pool.clone().map(Pool)
    }

    /// `t` in 100 ns units. The PREVIOUS picture goes to the file now that its duration is known: the fragmented
    /// writer ends each fragment with the duration of the last sample, and a nominal one would make the video drift
    /// against the sound. The first picture is always at zero, because players disagree about a late start.
    pub fn write(&mut self, s: IMFSample, t: i64) -> Result<()> {
        let t = if self.last < 0 { 0 } else { t.max(self.last + 1) };
        self.last = t;
        let previous = self.pending.replace((s, t));
        self.flush(previous, t).inspect_err(|e| self.hardware_failed(e))?;
        if !self.cfg.live {
            self.wait_for_room()?;
        }
        Ok(())
    }
    /// Packed NV12.
    pub fn write_nv12(&mut self, nv12: &[u8], t: i64) -> Result<()> {
        if nv12.len() != self.frame_len() {
            return Err(err("quadro de tamanho errado"));
        }
        let s = memory_sample(nv12.len(), |b| b.copy_from_slice(nv12))?;
        self.write(s, t)
    }
    pub fn frame_len(&self) -> usize {
        self.cfg.width as usize * self.cfg.height as usize * 3 / 2
    }

    fn flush(&mut self, p: Option<(IMFSample, i64)>, until: i64) -> Result<()> {
        let Some((s, t)) = p else { return Ok(()) };
        // SAFETY: setters and a call that takes its own reference to the sample.
        unsafe {
            // A still screen has two pictures a second, and one key frame every `fps` pictures would leave half a
            // minute without a place to seek to or to end a fragment.
            if self.cfg.live && t - self.last_key >= 2 * HNS {
                self.last_key = t;
                if let Some(api) = &self.codec_api {
                    let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
                }
            }
            s.SetSampleTime(t)?;
            s.SetSampleDuration((until - t).max(1))?;
            self.writer.WriteSample(self.video, &s).ctx("WriteSample(vídeo)")
        }
    }
    fn hardware_failed(&self, e: &Error) {
        if self.mode != Mode::Software && self.hardware != Some(false) {
            tracing::error!("hardware encoder failed, software from now on: {e}");
            HARDWARE_BROKEN.store(true, Relaxed);
        }
    }

    /// Interleaved stereo at 48 kHz, contiguous.
    pub fn write_audio(&mut self, pcm: &[f32]) -> Result<()> {
        let stream = self.audio.ok_or_else(|| err("este vídeo foi criado sem áudio"))?;
        let at = |frames: i64| frames * HNS / 48_000;
        // Pieces of a tenth of a second: the encoder works in blocks and the muxer interleaves what it gets.
        for part in pcm.chunks(9600) {
            let part = &part[..part.len() & !1];
            if part.is_empty() {
                continue;
            }
            let s = memory_sample(part.len() * 2, |b| {
                for (o, v) in b.chunks_exact_mut(2).zip(part) {
                    o.copy_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
                }
            })?;
            let (a, b) = (self.audio_frames, self.audio_frames + part.len() as i64 / 2);
            // SAFETY: as in `flush`.
            unsafe {
                s.SetSampleTime(at(a))?;
                s.SetSampleDuration(at(b) - at(a))?;
                self.writer.WriteSample(stream, &s).ctx("WriteSample(áudio)")?;
            }
            self.audio_frames = b;
        }
        Ok(())
    }

    /// Pictures accepted and not encoded yet, and pictures encoded.
    fn progress(&self) -> Option<(u64, u64)> {
        progress(&self.writer, self.video)
    }
    pub fn backlog(&self) -> u64 {
        self.progress().map_or(0, |p| p.0)
    }

    /// Keeps the queue below a quarter of a gigabyte without ever deadlocking: when nothing moves the writer may be
    /// waiting for the other track, so more is accepted, up to a limit.
    fn wait_for_room(&mut self) -> Result<()> {
        let room = ((256 << 20) / self.frame_len() as u64).clamp(4, 32);
        let limit = (room * 4).max(self.cfg.fps as u64 * 3 / 2);
        let (mut seen, mut since) = (None, Instant::now());
        loop {
            let Some((queued, done)) = self.progress() else {
                return Ok(());
            };
            if queued <= room || (queued <= limit && self.stuck_at == Some(done)) {
                return Ok(());
            }
            if seen != Some(done) {
                (seen, since) = (Some(done), Instant::now());
            }
            if queued <= limit && since.elapsed() > Duration::from_millis(150) {
                self.stuck_at = Some(done);
                return Ok(());
            }
            if since.elapsed() > Duration::from_secs(20) {
                let e = err("o codificador de vídeo parou de responder");
                self.hardware_failed(&e);
                return Err(e);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Completes the file. The last picture lasts until `end` (100 ns units), or a nominal frame when `end` is not
    /// after it. A broken driver may never return from `Finalize`, so that runs on a thread of its own: after
    /// `patience` without progress this returns an error and leaves that thread behind.
    pub fn finish(mut self, end: i64, patience: Duration) -> Result<()> {
        let last = self.pending.take();
        let frame = HNS / self.cfg.fps.max(1) as i64;
        let until = last
            .as_ref()
            .map_or(0, |(_, t)| if end > *t { end } else { t + frame });
        let wrote = self.flush(last, until).inspect_err(|e| self.hardware_failed(e));
        let (video, software) = (self.video, self.mode == Mode::Software);
        let watched = self.writer.clone();
        let (path, export) = (self.cfg.path.clone(), !self.cfg.live);
        let suspect = self.mode != Mode::Software && self.hardware != Some(false);

        let (done_tx, done) = mpsc::channel();
        let (go, go_rx) = mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("takeo-finalize".into())
            .spawn(move || {
                let _com = ThreadCtx::plain();
                let me = self;
                // SAFETY: no pointers; no other call is made on the writer but the statistics.
                let r = unsafe { me.writer.Finalize() }.ctx("Finalize");
                let _ = done_tx.send(r);
                // The other reference must go first, so that this one really closes the writer.
                let _ = go_rx.recv();
                drop(me);
                let _ = done_tx.send(Ok(()));
            })
            .map_err(|e| err(e.to_string()))?;

        let (mut seen, mut since) = (None, Instant::now());
        let result = loop {
            match done.recv_timeout(Duration::from_millis(50)) {
                Ok(r) => break r,
                Err(mpsc::RecvTimeoutError::Disconnected) => break Err(err("Finalize interrompido")),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let now = progress(&watched, video);
                    // Only an encoder that still owes pictures can be stuck: writing the index of a large file may take
                    // long, and shows no progress. Without statistics there is no way to tell.
                    if now != seen || now.is_none_or(|n| n.0 == 0) {
                        (seen, since) = (now, Instant::now());
                    }
                    if !software && since.elapsed() > patience {
                        if suspect {
                            HARDWARE_BROKEN.store(true, Relaxed);
                        }
                        return Err(err(
                            "o codificador da placa de vídeo parou de responder; na próxima vez será usado o \
                             codificador por software",
                        ));
                    }
                }
            }
        };
        drop(watched);
        drop(go);
        // Wait until the file is really closed: whoever called will read, move or delete it.
        let _ = done.recv_timeout(Duration::from_secs(10));
        wrote.and(result)?;
        if export {
            match super::mp4::finish_export(&path) {
                Ok(true) => {}
                // Complete all the same.
                Ok(false) => tracing::warn!("the index stays at the end of {}", path.display()),
                Err(e) => return Err(err(format!("não foi possível concluir o arquivo: {e}"))),
            }
        }
        Ok(())
    }
}

fn progress(w: &IMFSinkWriter, stream: u32) -> Option<(u64, u64)> {
    let mut s = MF_SINK_WRITER_STATISTICS {
        cb: size_of::<MF_SINK_WRITER_STATISTICS>() as u32,
        ..Default::default()
    };
    // SAFETY: `s` declares its own size and outlives the call.
    unsafe { w.GetStatistics(stream, &mut s) }.ok()?;
    Some((
        s.qwNumSamplesReceived.saturating_sub(s.qwNumSamplesEncoded),
        s.qwNumSamplesEncoded,
    ))
}

/// NV12 textures that go straight into the encoder and come back when it is done with them.
pub struct Pool(IMFVideoSampleAllocatorEx);
// SAFETY: the allocator is a free-threaded Media Foundation object.
unsafe impl Send for Pool {}
impl Pool {
    /// The sample, its texture and the slice to draw in. `None` when the encoder still has all of them.
    pub fn acquire(&self) -> Result<Option<(IMFSample, ID3D11Texture2D, u32)>> {
        // SAFETY: getters that return owned objects.
        unsafe {
            let s = match self.0.AllocateSample() {
                Ok(s) => s,
                Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => return Ok(None),
                Err(e) => return Err(e).ctx("AllocateSample"),
            };
            let b = s.GetBufferByIndex(0)?;
            // Otherwise the length is zero, and some encoders refuse the sample.
            b.SetCurrentLength(b.GetMaxLength()?)?;
            let (tex, sub) = texture_of(&b)?.ok_or_else(|| err("amostra sem textura"))?;
            Ok(Some((s, tex, sub)))
        }
    }
}
/// The texture behind a buffer, or `None` when it is ordinary memory.
pub fn texture_of(b: &IMFMediaBuffer) -> Result<Option<(ID3D11Texture2D, u32)>> {
    let Ok(d) = b.cast::<IMFDXGIBuffer>() else {
        return Ok(None);
    };
    let mut p = std::ptr::null_mut();
    // SAFETY: on success `p` is one owned reference of the interface asked for.
    unsafe {
        d.GetResource(&ID3D11Texture2D::IID, &mut p)
            .ctx("IMFDXGIBuffer::GetResource")?;
        if p.is_null() {
            return Ok(None);
        }
        Ok(Some((ID3D11Texture2D::from_raw(p), d.GetSubresourceIndex()?)))
    }
}

// --------------------------------------------------------------------------------------- choosing a way

/// `TAKEO_ENCODER=memory|software` skips the first ways, to work around a driver that fools `trial`.
fn modes(codec: VideoCodec, gpu: bool) -> Vec<Mode> {
    let limit = std::env::var("TAKEO_ENCODER").unwrap_or_default();
    let hardware = limit != "software" && !HARDWARE_BROKEN.load(Relaxed);
    let mut v = vec![];
    // HEVC has no software encoder that comes with Windows, but one may have been installed.
    if hardware && !encoders(codec, codec == VideoCodec::H264).is_empty() {
        if gpu && limit != "memory" {
            v.push(Mode::GpuTextures);
        }
        v.push(Mode::Memory);
    }
    if codec == VideoCodec::H264 {
        v.push(Mode::Software);
    }
    v
}

type Tried = (Mode, VideoCodec, u32, u32, bool, i64);
/// Encodes a few pictures of one colour and looks at the result. Remembered for the life of the process.
fn trial(cfg: &WriterConfig, mode: Mode, d3d: Option<&D3d>) -> Result<()> {
    static TRIED: Mutex<Vec<(Tried, Result<()>)>> = Mutex::new(vec![]);
    static NEXT: AtomicU32 = AtomicU32::new(0);
    if mode == Mode::Software {
        return Ok(());
    }
    let adapter = d3d.map_or(0, |d| d.adapter().1);
    let key = (mode, cfg.codec, cfg.width, cfg.height, cfg.live, adapter);
    let lock = || TRIED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((_, r)) = lock().iter().find(|t| t.0 == key) {
        return r.clone();
    }
    let n = NEXT.fetch_add(1, Relaxed);
    let path = std::env::temp_dir().join(format!("takeo-teste-{}-{n}.mp4", std::process::id()));
    let small = WriterConfig {
        path: path.clone(),
        audio: false,
        fragmented: false,
        ..cfg.clone()
    };
    let started = Instant::now();
    let r = encode_trial(&small, mode, d3d).and_then(|colour| check_trial(&small, colour));
    let _ = std::fs::remove_file(&path);
    tracing::info!(
        ?key,
        ms = started.elapsed().as_millis() as u64,
        ok = r.is_ok(),
        "encoder trial"
    );
    let r = r.ctx("teste do codificador");
    lock().push((key, r.clone()));
    r
}
fn encode_trial(cfg: &WriterConfig, mode: Mode, d3d: Option<&D3d>) -> Result<[u8; 3]> {
    let (w, h) = (cfg.width, cfg.height);
    let whole = PxRect::new(0, 0, w, h);
    let mut nv12 = vec![];
    // An orange that BT.601, full range and swapped colour planes would all change visibly.
    let bgra = [40u8, 80, 200, 255].repeat(4);
    if !bgra_to_nv12(&bgra, 8, (2, 2), (w, h), whole, &mut nv12) {
        return Err(err("tamanho inválido"));
    }
    let uv = w as usize * h as usize;
    let colour = [nv12[0], nv12[uv], nv12[uv + 1]];
    let mut enc = Mp4Writer::open(cfg, mode, d3d)?;
    let frame = HNS / cfg.fps.max(1) as i64;
    let count = 12;
    if mode == Mode::GpuTextures {
        let d = d3d.ok_or_else(|| err("sem adaptador de vídeo"))?;
        let pool = enc.pool().ok_or_else(|| err("sem texturas"))?;
        let src = d.texture(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, TexUse::Render)?;
        // SAFETY: the view belongs to `src`, on the same device, and the colour array outlives the call.
        unsafe {
            let mut view = None;
            d.device.CreateRenderTargetView(&src, None, Some(&mut view))?;
            let view = out(view, "CreateRenderTargetView")?;
            d.ctx
                .ClearRenderTargetView(&view, &[200.0 / 255.0, 80.0 / 255.0, 40.0 / 255.0, 1.0]);
        }
        let mut conv = Converter::new(d, Input::Bgra, (w, h), (w, h))?;
        let until = Instant::now() + Duration::from_secs(4);
        for i in 0..count {
            let (s, tex, sub) = loop {
                if let Some(s) = pool.acquire()? {
                    break s;
                }
                if Instant::now() > until {
                    return Err(err("o codificador não devolve as texturas"));
                }
                std::thread::sleep(Duration::from_millis(2));
            };
            conv.convert((&src, 0), whole, (&tex, sub), whole)?;
            enc.write(s, i * frame)?;
        }
    } else {
        for i in 0..count {
            enc.write_nv12(&nv12, i * frame)?;
        }
    }
    enc.finish(count * frame, Duration::from_secs(4))?;
    Ok(colour)
}
fn check_trial(cfg: &WriterConfig, colour: [u8; 3]) -> Result<()> {
    let first = super::decoder::Decoder::open_memory(&cfg.path)
        .and_then(|mut d| d.next_picture()?.ok_or_else(|| err("nenhum quadro no arquivo")));
    let f = match first {
        Ok(f) => f,
        // The system's software decoder stops at 4096x2304, and HEVC may have none: that says nothing bad about
        // the encoder.
        Err(e) if cfg.codec == VideoCodec::Hevc || cfg.width as u64 * cfg.height as u64 > 4096 * 2304 => {
            tracing::debug!("trial not verified: {e}");
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    let y = f.y.get(f.y.len() / 2).copied();
    // `len / 4 * 2` is even: the U of a pair.
    let at = f.uv.len() / 4 * 2;
    let got = [y, f.uv.get(at).copied(), f.uv.get(at + 1).copied()];
    let ok = (f.width, f.height) == (cfg.width, cfg.height)
        && got
            .iter()
            .zip(colour)
            .all(|(g, want)| g.is_some_and(|g| g.abs_diff(want) <= 12));
    if ok {
        Ok(())
    } else {
        Err(err(format!("cor {got:?} em vez de {colour:?}")))
    }
}
