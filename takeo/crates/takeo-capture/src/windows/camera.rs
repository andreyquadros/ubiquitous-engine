//! The camera, through a Media Foundation source reader, to its own file. Virtual cameras that only speak DirectShow
//! are invisible here.

use super::rules::{choose_cam_format, CamFormat};
use crate::common::{Health, SessionClock};
use crate::*;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::*};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;
use takeo_media::os::decoder::{format_of, memory_picture, Native};
use takeo_media::os::pixels::{even, suggested_bitrate, to_bt709};
use takeo_media::os::sys::{
    self, attr_string, attributes, err, out, qpc_hns, take_activates, Ctx, Runtime, ThreadCtx, HNS,
};
use takeo_media::os::writer::{Mp4Writer, WriterConfig};
use takeo_media::VideoCodec;
use windows::core::w;
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Media::MediaFoundation::*;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const SIZE: (u32, u32) = (1920, 1080);

fn sources() -> sys::Result<Vec<IMFActivate>> {
    let a = attributes(1)?;
    let (mut list, mut n) = (std::ptr::null_mut(), 0);
    // SAFETY: on success `list` is an array of `n` objects that becomes ours, and `take_activates` takes it over.
    unsafe {
        a.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        MFEnumDeviceSources(&a, &mut list, &mut n).ctx("MFEnumDeviceSources")?;
        Ok(take_activates(list, n))
    }
}
/// The symbolic link: the same while the camera stays in the same port.
fn id_of(a: &IMFActivate) -> String {
    attr_string(a, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK).unwrap_or_default()
}
pub fn cameras() -> sys::Result<Vec<DeviceInfo>> {
    let _rt = Runtime::new()?;
    Ok(sources()?
        .iter()
        .enumerate()
        .map(|(i, a)| DeviceInfo {
            id: id_of(a),
            name: attr_string(a, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                .unwrap_or_else(|| format!("Câmera {}", i + 1)),
            default: i == 0,
        })
        .collect())
}

struct Camera {
    reader: Option<IMFSourceReader>,
    source: IMFMediaSource,
    size: (u32, u32),
    fps: f32,
}
impl Drop for Camera {
    fn drop(&mut self) {
        self.reader = None;
        // Without it the light of the camera stays on.
        // SAFETY: the last use of the source.
        let _ = unsafe { self.source.Shutdown() };
    }
}
impl Camera {
    fn open(id: &str) -> sys::Result<Self> {
        let list = sources()?;
        let a = match id {
            "" | "default" => list.first(),
            id => list.iter().find(|a| id_of(a).eq_ignore_ascii_case(id)),
        }
        .ok_or_else(|| err("câmera não encontrada"))?;
        // SAFETY: setters that copy their arguments, and getters that return owned objects or plain values.
        unsafe {
            let source: IMFMediaSource = a
                .ActivateObject()
                .ctx("a câmera não abriu; talvez outro programa a esteja usando")?;
            // From here on `drop` turns it off again.
            let mut me = Self {
                reader: None,
                source,
                size: (0, 0),
                fps: 30.0,
            };
            let at = attributes(3)?;
            at.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            at.SetUINT32(&MF_LOW_LATENCY, 1)?;
            let r = MFCreateSourceReaderFromMediaSource(&me.source, &at)
                .ctx("MFCreateSourceReaderFromMediaSource")?;
            let _ = r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
            r.SetStreamSelection(VIDEO, true)?;

            // The native mode goes first. Asking only for an output size leaves the camera in 640x480 behind a
            // scaler, and that counts as success.
            let mut modes = vec![];
            for i in 0..1000 {
                let Ok(t) = r.GetNativeMediaType(VIDEO, i) else {
                    break;
                };
                let size = t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
                let rate = t.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
                let kind = t.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
                let raw = [
                    MFVideoFormat_NV12,
                    MFVideoFormat_YUY2,
                    MFVideoFormat_UYVY,
                    MFVideoFormat_I420,
                    MFVideoFormat_RGB24,
                    MFVideoFormat_RGB32,
                ];
                if size != 0 {
                    modes.push(CamFormat {
                        index: i,
                        w: (size >> 32) as u32,
                        h: size as u32,
                        fps: (rate >> 32) as f32 / (rate as u32).max(1) as f32,
                        compressed: !raw.contains(&kind),
                    });
                }
            }
            if let Some(m) = choose_cam_format(&modes, SIZE, 30.0) {
                let t = r.GetNativeMediaType(VIDEO, m.index)?;
                match r.SetCurrentMediaType(VIDEO, None, &t) {
                    Ok(()) => me.fps = m.fps,
                    Err(e) => tracing::warn!("camera mode {m:?} refused: {e:?}"),
                }
            }
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            r.SetCurrentMediaType(VIDEO, None, &t)
                .ctx("a câmera não tem um formato conhecido")?;
            let native = Native::default();
            me.size = format_of(&r.GetCurrentMediaType(VIDEO)?, &native)?.size();
            me.reader = Some(r);
            Ok(me)
        }
    }

    /// Calls `f` with every picture (packed, BT.709) and its time (100 ns units) until `stop`.
    fn run(&self, stop: &AtomicBool, mut f: impl FnMut(Picture)) -> sys::Result<()> {
        let r = out(self.reader.as_ref(), "IMFSourceReader")?;
        let native = Native::default();
        // SAFETY: a getter that returns an owned object.
        let mut format = format_of(&unsafe { r.GetCurrentMediaType(VIDEO) }?, &native)?;
        let mut empty = 0;
        while !stop.load(Acquire) {
            let (mut flags, mut t, mut s) = (0u32, 0i64, None);
            // SAFETY: the out parameters outlive the call; `s` receives an owned reference.
            unsafe {
                r.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut t), Some(&mut s))
                    .ctx("ReadSample(câmera)")?;
            }
            let now = qpc_hns();
            let has = |f: MF_SOURCE_READER_FLAG| flags & f.0 as u32 != 0;
            if has(MF_SOURCE_READERF_ERROR) || has(MF_SOURCE_READERF_ENDOFSTREAM) {
                return Err(err("a câmera parou"));
            }
            if has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
                // SAFETY: as above.
                format = format_of(&unsafe { r.GetCurrentMediaType(VIDEO) }?, &native)?;
            }
            let Some(s) = s else {
                empty += 1;
                if empty > 10_000 {
                    return Err(err("a câmera não envia imagens"));
                }
                continue;
            };
            empty = 0;
            // The stamps of real cameras use the clock of the computer; virtual ones often count from zero.
            let time = if (now - t).abs() < HNS { t } else { now };
            let (w, h, mut y, mut uv) = memory_picture(&s, &format)?;
            to_bt709(&mut y, &mut uv, w, format.color);
            y.extend_from_slice(&uv);
            f(Picture {
                size: (w, h),
                nv12: y,
                time,
            });
        }
        Ok(())
    }
}
struct Picture {
    size: (u32, u32),
    nv12: Vec<u8>,
    time: i64,
}

/// Records from the moment the clock is anchored.
pub struct Capture {
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
    writer: Option<JoinHandle<Option<Mp4Writer>>>,
    path: PathBuf,
    /// Take time of the first picture (100 ns units), or -1.
    first: Arc<AtomicI64>,
}
impl Capture {
    /// Waits for the first picture: cameras take a second or two to wake up, and the recording would begin without
    /// the face.
    pub fn start(id: &str, path: PathBuf, clock: Arc<SessionClock>, health: Arc<Health>) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let first = Arc::new(AtomicI64::new(-1));
        // Uncompressed pictures are large: a few, and then they are lost instead of filling the memory.
        let (tx, rx) = mpsc::sync_channel::<(Vec<u8>, i64)>(8);
        let (ready_tx, ready) = mpsc::channel::<sys::Result<((u32, u32), f32)>>();
        let reader = {
            let (id, stop, clock, health) = (id.to_string(), stop.clone(), clock, health.clone());
            std::thread::Builder::new()
                .name("takeo-camera".into())
                .spawn(move || {
                    let _com = ThreadCtx::enter(w!("Capture"));
                    let _rt = Runtime::new();
                    let cam = match Camera::open(&id) {
                        Ok(c) => c,
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    };
                    let size = (even(cam.size.0), even(cam.size.1));
                    let mut ready = Some(ready_tx);
                    let r = cam.run(&stop, |p| {
                        if let Some(tx) = ready.take() {
                            let _ = tx.send(Ok((size, cam.fps)));
                        }
                        if p.size != size {
                            return;
                        }
                        if let Some(t) = clock.map(p.time * 100) {
                            let _ = tx.try_send((p.nv12, t / 100));
                        }
                    });
                    if let Err(e) = r {
                        tracing::warn!("camera: {e}");
                        match ready.take() {
                            Some(tx) => {
                                let _ = tx.send(Err(e));
                            }
                            None => health.warn("a câmera parou durante a gravação"),
                        }
                    }
                })?
        };
        let mut me = Self {
            stop,
            reader: Some(reader),
            writer: None,
            path,
            first,
        };
        let ((width, height), fps) = match ready.recv_timeout(Duration::from_secs(8)) {
            Ok(Ok(r)) => r,
            Ok(Err(e)) if e.hr == E_ACCESSDENIED => {
                return Err(CaptureError::Permission(Permission::Camera));
            }
            Ok(Err(e)) => return Err(CaptureError::Device(e.to_string())),
            Err(_) => return Err(CaptureError::Device("a câmera não envia imagens".into())),
        };
        let fps = fps.round().clamp(5.0, 60.0) as u32;
        let cfg = WriterConfig {
            path: me.path.clone(),
            width,
            height,
            fps,
            bitrate: suggested_bitrate(width, height, fps),
            codec: VideoCodec::H264,
            audio: false,
            fragmented: true,
            live: true,
        };
        let mut enc = Mp4Writer::create(&cfg, None).map_err(|e| CaptureError::Backend(e.to_string()))?;
        let (first, stop) = (me.first.clone(), me.stop.clone());
        let writer = std::thread::Builder::new()
            .name("takeo-camera-file".into())
            .spawn(move || {
                let _com = ThreadCtx::enter(w!("Capture"));
                loop {
                    let (nv12, t) = match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(m) => m,
                        // A driver that hangs never lets go of the other end.
                        Err(mpsc::RecvTimeoutError::Timeout) if !stop.load(Acquire) => continue,
                        Err(_) => break,
                    };
                    // The other files matter more than a camera that cannot be encoded in time.
                    if enc.backlog() > 30 {
                        continue;
                    }
                    let t0 = match first.load(Relaxed) {
                        -1 => {
                            first.store(t, Relaxed);
                            *health.camera_at.lock() = Some(t / 10);
                            t
                        }
                        t0 => t0,
                    };
                    if let Err(e) = enc.write_nv12(&nv12, t - t0) {
                        tracing::error!("camera file: {e}");
                        health.warn("a gravação da câmera foi interrompida");
                        break;
                    }
                }
                Some(enc)
            })?;
        me.writer = Some(writer);
        Ok(me)
    }

    /// Closes the file. The last picture lasts until `end` (take time, 100 ns units). `None` when nothing came.
    pub fn finish(mut self, end: i64, health: &Health) -> Option<(PathBuf, Us)> {
        self.stop.store(true, Release);
        let enc = self
            .writer
            .take()
            .and_then(|t| super::join_for(t, Duration::from_secs(5), "camera writer"))
            .flatten()?;
        let first = self.first.load(Relaxed);
        if first < 0 {
            drop(enc);
            let _ = std::fs::remove_file(&self.path);
            return None;
        }
        if let Err(e) = super::close_file(enc, end - first) {
            tracing::error!("camera file: {e}");
            health.warn("o vídeo da câmera pode estar incompleto");
            if takeo_media::os::probe(&self.path).is_err() {
                return None;
            }
        }
        Some((self.path.clone(), first / 10))
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Release);
        if let Some(t) = self.reader.take() {
            super::join_for(t, Duration::from_secs(3), "camera");
        }
        if let Some(t) = self.writer.take() {
            super::join_for(t, Duration::from_secs(3), "camera writer");
        }
    }
}
