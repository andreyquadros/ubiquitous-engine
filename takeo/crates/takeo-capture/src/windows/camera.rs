//! The camera, through a Media Foundation source reader, to its own file. Virtual cameras that only speak DirectShow
//! are invisible here.

use super::rules::{choose_cam_format, CamFormat};
use crate::common::{join_for, small_yuv, until, Health, Plane, SessionClock, Small, Viewer};
use crate::*;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::*};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_media::os::decoder::{format_of, memory_picture, Native};
use takeo_media::os::pixels::{suggested_bitrate, to_bt709};
use takeo_media::os::sys::{
    self, attr_string, attributes, err, out, qpc_hns, take_activates, Ctx, Runtime, ThreadCtx, HNS,
};
use takeo_media::os::writer::{Mp4Writer, WriterConfig};
use takeo_media::VideoCodec;
use windows::core::w;
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL};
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

pub struct Camera {
    reader: Option<IMFSourceReader>,
    source: IMFMediaSource,
    fps: f32,
}
/// Opens a camera, as often as it takes.
pub type Open = Box<dyn Fn() -> sys::Result<Camera> + Send>;
pub fn by_id(id: &str) -> Open {
    let id = id.to_string();
    Box::new(move || Camera::open(&id))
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
        // SAFETY: a getter that returns an owned object.
        let source =
            unsafe { a.ActivateObject() }.ctx("a câmera não abriu; talvez outro programa a esteja usando")?;
        Self::of(source)
    }
    fn of(source: IMFMediaSource) -> sys::Result<Self> {
        // From here on `drop` turns it off again.
        let mut me = Self {
            reader: None,
            source,
            fps: 30.0,
        };
        // SAFETY: setters that copy their arguments, and getters that return owned objects or plain values.
        unsafe {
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
                    // Only here does Windows say that another program has it: opening it works all the same.
                    .ctx("a câmera não abriu; talvez outro programa a esteja usando")?;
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
                nv12: Arc::new(y),
                time,
            });
        }
        Ok(())
    }
}
#[derive(Clone)]
struct Picture {
    size: (u32, u32),
    /// Packed, with even sizes and in BT.709.
    nv12: Arc<Vec<u8>>,
    time: i64,
}
fn small(p: Picture) -> Option<Small> {
    let (w, h) = (p.size.0 as usize, p.size.1 as usize);
    let (y, uv) = p.nv12.split_at_checked(w * h)?;
    let y = Plane {
        bytes: y,
        stride: w,
        size: (w, h),
        step: 1,
        at: [0],
    };
    let uv = Plane {
        bytes: uv,
        stride: w,
        size: (w / 2, h / 2),
        step: 2,
        at: [0, 1],
    };
    small_yuv(y, uv, Default::default())
}

struct Source(IMFMediaSource);
// SAFETY: the objects of Media Foundation may be used from any thread.
unsafe impl Send for Source {}
impl Source {
    fn off(self) {
        let _rt = Runtime::new();
        // SAFETY: no arguments; whoever is reading gets an error.
        let _ = unsafe { self.0.Shutdown() };
    }
}

/// A camera that is on, and the thread that reads it.
pub struct Reader {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    source: Arc<Mutex<Option<Source>>>,
}
impl Reader {
    /// Waits for the first picture, because cameras take a second or two to wake up, and says its size and how many
    /// come in a second. `f` gets every picture. When the camera stops, `again` tells whether to wait for it to come
    /// back.
    fn start(
        open: Open,
        mut f: impl FnMut(Picture) + Send + 'static,
        again: impl Fn(sys::Error) -> bool + Send + 'static,
    ) -> Result<(Self, (u32, u32), f32)> {
        let mut me = Self {
            stop: Arc::default(),
            thread: None,
            source: Arc::default(),
        };
        let (tx, first) = mpsc::channel::<sys::Result<_>>();
        let (stop, source) = (me.stop.clone(), me.source.clone());
        let thread = std::thread::Builder::new()
            .name("takeo-camera".into())
            .spawn(move || {
                let _com = ThreadCtx::enter(w!("Capture"));
                let _rt = Runtime::new();
                let (mut waiting, from) = (Some(tx), Instant::now());
                while !stop.load(Acquire) {
                    let r = open().and_then(|cam| {
                        *source.lock() = Some(Source(cam.source.clone()));
                        cam.run(&stop, |p| {
                            if let Some(tx) = waiting.take() {
                                let _ = tx.send(Ok((p.size, cam.fps)));
                            }
                            f(p);
                        })
                    });
                    *source.lock() = None;
                    let Err(e) = r else { return };
                    // Whoever had it, perhaps we ourselves a moment ago, may still be letting go of it. Waiting does
                    // not help when it is forbidden, or not there: that is an error of our own.
                    let busy = !matches!(e.hr, E_ACCESSDENIED | E_FAIL);
                    let retry = match &waiting {
                        None => again(e),
                        Some(_) if busy && from.elapsed() < Duration::from_secs(2) => true,
                        Some(tx) => {
                            let _ = tx.send(Err(e));
                            false
                        }
                    };
                    if !retry {
                        return;
                    }
                    std::thread::park_timeout(Duration::from_millis(500));
                }
            })?;
        me.thread = Some(thread);
        match first.recv_timeout(Duration::from_secs(8)) {
            Ok(Ok((size, fps))) => Ok((me, size, fps)),
            Ok(Err(e)) if e.hr == E_ACCESSDENIED => Err(CaptureError::Permission(Permission::Camera)),
            Ok(Err(e)) => Err(CaptureError::Device(e.to_string())),
            Err(_) => Err(CaptureError::Device("a câmera não envia imagens".into())),
        }
    }
}
impl Drop for Reader {
    /// After this the camera is off and free for whoever opens it next, or its driver has hung.
    fn drop(&mut self) {
        self.stop.store(true, Release);
        let Some(t) = self.thread.take() else { return };
        t.thread().unpark();
        // It ends with the next picture. When none comes, the only way out of the read is to turn the camera off under
        // it, on another thread because that may hang as well.
        if !until(1, || t.is_finished()) {
            if let Some(s) = self.source.lock().take() {
                let _ = std::thread::Builder::new().spawn(move || s.off());
            }
        }
        join_for(t, Duration::from_secs(3), "camera");
    }
}

/// Opens a camera only to be seen. One that is unplugged comes back by itself.
pub fn preview(open: Open, view: CameraView) -> Result<(Reader, Viewer)> {
    let (viewer, pictures) = Viewer::start(view, small)?;
    let show = move |p| {
        let _ = pictures.try_send(p);
    };
    let back = |e| {
        tracing::debug!("camera: {e}");
        true
    };
    let (reader, ..) = Reader::start(open, show, back)?;
    viewer.first(2)?;
    Ok((reader, viewer))
}

/// Records from the moment the clock is anchored. A camera that goes away comes back to the same file by itself.
pub struct Capture {
    reader: Reader,
    _viewer: Option<Viewer>,
    writer: Option<JoinHandle<Option<Mp4Writer>>>,
    path: PathBuf,
    /// Take time of the first picture (100 ns units), or -1.
    first: Arc<AtomicI64>,
}
impl Capture {
    /// Waits for the first picture, or the recording would begin without the face. `view` gets all of them, also
    /// before the start and during a pause. Only what it returns begins the file: by then it may not be wanted.
    pub fn start(
        open: Open,
        path: PathBuf,
        clock: Arc<SessionClock>,
        health: Arc<Health>,
        view: CameraView,
    ) -> Result<impl FnOnce() -> Result<Self>> {
        // Uncompressed pictures are large: a few, and then they are lost instead of filling the memory.
        let (tx, rx) = mpsc::sync_channel::<(Arc<Vec<u8>>, i64)>(8);
        // To be seen is a comfort: without it the recording goes on.
        let (viewer, pictures) = Viewer::start(view, small).ok().unzip();
        let mut size = None;
        let take = move |p: Picture| {
            if let Some(v) = &pictures {
                let _ = v.try_send(p.clone());
            }
            // The file has the size of the first one.
            if *size.get_or_insert(p.size) != p.size {
                return;
            }
            if let Some(t) = clock.map(p.time * 100) {
                let _ = tx.try_send((p.nv12, t / 100));
            }
        };
        let lost = {
            let health = health.clone();
            move |e| {
                tracing::warn!("camera: {e}");
                health.warn("a câmera parou durante a gravação");
                true
            }
        };
        let (reader, (width, height), fps) = Reader::start(open, take, lost)?;
        Ok(move || {
            let mut me = Self {
                reader,
                _viewer: viewer,
                writer: None,
                path,
                first: Arc::new(AtomicI64::new(-1)),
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
            let mut enc = Mp4Writer::create(&cfg, None).map_err(|e| {
                // It is there before the encoder answers.
                let _ = std::fs::remove_file(&cfg.path);
                CaptureError::Backend(e.to_string())
            })?;
            let (first, stop) = (me.first.clone(), me.reader.stop.clone());
            let writer = std::thread::Builder::new()
                .name("takeo-camera-file".into())
                .spawn(move || {
                    let _com = ThreadCtx::enter(w!("Capture"));
                    // What waited for the encoder of a camera turned on in the middle is old: the file would begin
                    // with a face that does not move.
                    while rx.try_recv().is_ok() {}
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
                        health.filmed(t / 10);
                    }
                    Some(enc)
                })?;
            me.writer = Some(writer);
            Ok(me)
        })
    }

    /// Closes the file. The last picture lasts until `end` (take time, 100 ns units). `None` when nothing came.
    pub fn finish(mut self, end: i64, health: &Health) -> Option<(PathBuf, Us)> {
        self.reader.stop.store(true, Release);
        let enc = self
            .writer
            .take()
            .and_then(|t| join_for(t, Duration::from_secs(5), "camera writer"))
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
    /// Nobody holds the file after this. The camera turns itself off.
    fn drop(&mut self) {
        self.reader.stop.store(true, Release);
        if let Some(t) = self.writer.take() {
            join_for(t, Duration::from_secs(3), "camera writer");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::AtomicU32;
    use windows::core::{Interface, PCWSTR};

    /// A red film is the camera of these tests. It is over in a moment, and then that camera is gone.
    fn film(path: &Path) -> Open {
        let cfg = WriterConfig {
            path: path.into(),
            width: 640,
            height: 360,
            fps: 30,
            bitrate: 2_000_000,
            codec: VideoCodec::H264,
            audio: false,
            fragmented: false,
            live: false,
        };
        let mut w = Mp4Writer::create(&cfg, None).unwrap();
        let picture = [vec![63; 640 * 360], [102, 240].repeat(320 * 180)].concat();
        for i in 0..30 {
            w.write_nv12(&picture, i * HNS / 30).unwrap();
        }
        w.finish(HNS, Duration::from_secs(10)).unwrap();
        let path = sys::wide_path(path);
        Box::new(move || {
            let (mut kind, mut object) = (Default::default(), None);
            let (path, what) = (PCWSTR(path.as_ptr()), MF_RESOLUTION_MEDIASOURCE.0 as u32);
            // SAFETY: the string and the out parameters outlive the call.
            unsafe {
                MFCreateSourceResolver()?.CreateObjectFromURL(path, what, None, &mut kind, &mut object)
            }?;
            Camera::of(out(object, "IMFMediaSource")?.cast()?)
        })
    }
    fn is_red(p: &CameraPicture) -> bool {
        let red = |p: &[u8]| p[0] > 220 && p[1] < 20 && p[2] < 20 && p[3] == 255;
        (p.width, p.height) == (640, 360) && p.rgba.chunks(4).all(red)
    }

    #[test]
    fn a_camera_that_went_away_is_seen_again_and_let_go_at_the_end() {
        let _rt = Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("film.mp4");
        let (open, opened, view) = (film(&path), Arc::new(AtomicU32::new(0)), CameraView::default());
        let count = opened.clone();
        let open = Box::new(move || {
            count.fetch_add(1, Relaxed);
            open()
        });
        let camera = preview(open, view.clone()).unwrap();
        let first = view.latest().unwrap();
        assert!(is_red(&first), "{:?}", &first.rgba[..4]);
        let again = || view.latest().is_some_and(|p| p.number > first.number);
        assert!(until(10, || opened.load(Relaxed) > 2 && again()));
        let from = Instant::now();
        drop(camera);
        assert!(from.elapsed() < Duration::from_secs(1), "{:?}", from.elapsed());
        // Windows deletes no file that somebody reads.
        assert!(until(5, || std::fs::remove_file(&path).is_ok()));
        let last = view.latest().unwrap().number;
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(view.latest().unwrap().number, last);
    }

    /// Turned on in the middle of a recording, and gone each time the film ends.
    #[test]
    fn a_camera_is_recorded_and_seen_at_the_same_time_and_goes_on_when_it_comes_back() {
        let _rt = Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (clock, health) = (Arc::new(SessionClock::default()), Arc::<Health>::default());
        let view = CameraView::default();
        let file = dir.path().join("camera.mp4");
        // From the beginning: the film is over in a moment, and its last picture goes soon after.
        let looking = view.clone();
        let seen = std::thread::spawn(move || until(10, || looking.latest().is_some_and(|p| is_red(&p))));
        clock.anchor(qpc_hns() * 100);
        let record = Capture::start(
            film(&dir.path().join("film.mp4")),
            file.clone(),
            clock.clone(),
            health.clone(),
            view.clone(),
        )
        .unwrap();
        assert!(!file.exists(), "nobody has said that it is still wanted");
        let camera = record().unwrap();
        assert!(until(10, || health.camera_at.lock().is_some()));
        assert!(seen.join().unwrap(), "nobody saw it");
        std::thread::sleep(Duration::from_secs(1));
        let last = || view.latest().map_or(0, |p| p.number);
        let before = last();
        assert!(until(10, || last() > before), "it did not come back");
        let end = clock.position(qpc_hns() * 100) / 100;
        let (path, first) = camera.finish(end, &health).unwrap();
        assert_eq!((path, Some(first)), (file.clone(), *health.camera_at.lock()));
        let info = takeo_media::os::probe(&file).unwrap();
        assert_eq!((info.width, info.height), (640, 360));
        assert!((info.duration - (end / 10 - first)).abs() < 100_000, "{info:?}");
    }

    /// As Windows does it: the camera opens, and only its first picture is refused.
    #[test]
    fn a_camera_in_use_says_so() {
        let _rt = Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let open = film(&dir.path().join("film.mp4"));
        let refused = Box::new(move || {
            let camera = open()?;
            // SAFETY: plain values.
            unsafe { out(camera.reader.as_ref(), "reader")?.SetStreamSelection(VIDEO, false) }?;
            Ok(camera)
        });
        let e = preview(refused, CameraView::default()).err().unwrap();
        assert!(e.to_string().contains("outro programa"), "{e}");
    }

    #[test]
    fn a_busy_camera_is_tried_for_a_moment_and_a_missing_one_is_not() {
        let refused = |hr, what: &str| {
            let (what, tries, view) = (
                what.to_string(),
                Arc::new(AtomicU32::new(0)),
                CameraView::default(),
            );
            let count = tries.clone();
            let open = Box::new(move || {
                count.fetch_add(1, Relaxed);
                Err(sys::Error {
                    hr,
                    what: what.clone(),
                })
            });
            let e = preview(open, view).err().unwrap();
            (e, tries.load(Relaxed))
        };
        let (e, tries) = refused(MF_E_HW_MFT_FAILED_START_STREAMING, "ocupada");
        assert!(tries > 2 && e.to_string().contains("ocupada"), "{e}");
        let (e, tries) = refused(E_FAIL, "câmera não encontrada");
        assert!(tries == 1 && matches!(&e, CaptureError::Device(w) if w == "câmera não encontrada"));
        let (e, tries) = refused(E_ACCESSDENIED, "");
        assert!(tries == 1 && matches!(e, CaptureError::Permission(Permission::Camera)));
    }
}
