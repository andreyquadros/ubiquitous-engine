//! Camera and microphone through `AVCaptureSession`, one session each: a camera that fails or is unplugged does
//! not disturb the voice.

use super::sink::{Ear, Sink, Track};
use crate::*;
use crossbeam_channel::Sender;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass, Message};
use objc2_av_foundation::*;
use objc2_avf_audio::*;
use objc2_core_audio_types::kAudioFormatLinearPCM;
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMAudioFormatDescriptionGetStreamBasicDescription, CMClock, CMSampleBuffer,
    CMVideoFormatDescriptionGetDimensions,
};
use objc2_core_video::CVPixelBuffer;
use objc2_foundation::NSString;
use std::sync::Arc;
use takeo_media::apple::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Camera,
    Microphone,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Camera => "câmera",
            Kind::Microphone => "microfone",
        }
    }
    pub fn gone_message(self) -> &'static str {
        match self {
            Kind::Camera => "a câmera foi desconectada",
            Kind::Microphone => "o microfone foi desconectado",
        }
    }
}
fn media(kind: Kind) -> &'static AVMediaType {
    // SAFETY: constants of AVFoundation.
    k(unsafe {
        match kind {
            Kind::Camera => AVMediaTypeVideo,
            Kind::Microphone => AVMediaTypeAudio,
        }
    })
}

/// Names are visible without any permission. The default device comes first.
pub fn devices(kind: Kind) -> Result<Vec<DeviceInfo>> {
    // SAFETY: valid media types (any other raises) and getters of thread-safe objects.
    #[allow(deprecated)]
    // The discovery session needs, for USB cameras, a constant that macOS 13 does not have.
    autoreleasepool(|_| unsafe {
        let default =
            AVCaptureDevice::defaultDeviceWithMediaType(media(kind)).map(|d| d.uniqueID().to_string());
        let mut all: Vec<_> = AVCaptureDevice::devicesWithMediaType(media(kind))
            .iter()
            .filter(|d| !d.isSuspended()) // the camera of a closed lid
            .map(|d| {
                let id = d.uniqueID().to_string();
                DeviceInfo {
                    default: Some(&id) == default.as_ref(),
                    id,
                    name: d.localizedName().to_string(),
                }
            })
            .collect();
        all.sort_by_key(|d| !d.default);
        Ok(all)
    })
}

fn dims(f: &AVCaptureDeviceFormat) -> (u32, u32) {
    // SAFETY: a getter of a live description of a video format.
    let d = unsafe { CMVideoFormatDescriptionGetDimensions(&f.formatDescription()) };
    (d.width.max(0) as u32, d.height.max(0) as u32)
}

/// Where a device delivers.
#[derive(Clone, Default)]
pub struct To {
    /// The recording, of a camera.
    pub sink: Option<Arc<Sink>>,
    /// The recording, of a microphone.
    pub ear: Option<Arc<Ear>>,
    /// Whoever looks at the camera.
    pub view: Option<Sender<HeldBuffer>>,
}
impl To {
    /// The device was unplugged.
    pub fn lost(&self, kind: Kind) {
        let camera = self.sink.as_ref().map(|s| &s.health);
        if let Some(h) = camera.or(self.ear.as_ref().map(|e| &e.health)) {
            h.warn(kind.gone_message());
        }
    }
    pub fn picture(&self, buf: &CVPixelBuffer, at: i64) {
        // Before the recording has its say: people also look at themselves before the start and during a pause.
        if let Some(v) = &self.view {
            let _ = v.try_send(hold(buf));
        }
        if let Some(s) = &self.sink {
            s.video(Track::Camera, buf, at);
        }
    }
}

struct Ivars {
    kind: Kind,
    to: To,
    /// Its clock may be the one of the audio device, not the host's.
    session: Retained<AVCaptureSession>,
}
define_class!(
    // SAFETY: NSObject has no subclassing requirements and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "TakeoDeviceOutput"]
    #[ivars = Ivars]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    // Both protocols share this selector: one implementation defines it, the other stays empty.
    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Output {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        unsafe fn did_output(&self, _o: &AVCaptureOutput, sample: &CMSampleBuffer, _c: &AVCaptureConnection) {
            autoreleasepool(|_| {
                let v = self.ivars();
                // SAFETY: getters of live objects. The clock exists since macOS 12.3.
                let (time, image, clock) = unsafe {
                    (
                        sample.presentation_time_stamp(),
                        sample.image_buffer(),
                        v.session.synchronizationClock().map(CFRetained::<CMClock>::from),
                    )
                };
                let Some(at) = to_host_ns(time, clock.as_deref()) else {
                    return;
                };
                match (v.kind, image, &v.to.ear) {
                    (Kind::Camera, Some(i), _) => v.to.picture(&i, at),
                    (Kind::Microphone, _, Some(e)) => e.hear(sample, at),
                    _ => {}
                }
            })
        }
    }
    unsafe impl AVCaptureAudioDataOutputSampleBufferDelegate for Output {}
);

pub struct Device {
    device: Retained<AVCaptureDevice>,
    session: Retained<AVCaptureSession>,
    /// The outputs keep neither of these two alive by contract.
    _output: Retained<Output>,
    queue: DispatchRetained<DispatchQueue>,
}
// SAFETY: AVCaptureSession and AVCaptureDevice may be used from any thread (Apple recommends a background one
// for start and stop), and the output only holds `Send + Sync` state besides the session.
unsafe impl Send for Device {}

impl Device {
    /// Blocks for 0.3 to 2 s with a camera. The permission has been granted: without it the session would run and
    /// deliver black frames or silence.
    pub fn start(kind: Kind, id: &str, to: To) -> Result<Self> {
        autoreleasepool(|_| Self::start_inner(kind, id, to))
    }
    fn start_inner(kind: Kind, id: &str, to: To) -> Result<Self> {
        let fail = |e: String| CaptureError::Device(format!("{}: {e}", kind.name()));
        // SAFETY: inputs and outputs are added only after `canAdd…` agrees; the dictionaries carry values of the
        // documented types; the delegate outlives the session (see `Device`), and its queue is serial.
        unsafe {
            let device = AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id))
                .ok_or_else(|| fail("o dispositivo não está conectado".into()))?;
            if !device.hasMediaType(media(kind)) {
                return Err(fail("não é um dispositivo desse tipo".into()));
            }
            let input = AVCaptureDeviceInput::initWithDevice_error(AVCaptureDeviceInput::alloc(), &device)
                .map_err(|e| fail(err_str(&e)))?;
            let session = AVCaptureSession::new();
            let output = Output::alloc().set_ivars(Ivars {
                kind,
                to,
                session: session.clone(),
            });
            let output: Retained<Output> = msg_send![super(output), init];
            let queue = DispatchQueue::new("app.takeo.device", None);

            session.beginConfiguration();
            let mut ok = session.canAddInput(&input);
            if ok {
                session.addInput(&input);
                ok = match kind {
                    Kind::Camera => add_camera(&session, &output, &queue),
                    Kind::Microphone => add_microphone(&session, &device, &output, &queue),
                };
            }
            session.commitConfiguration();
            if !ok {
                return Err(fail("o sistema recusou o dispositivo".into()));
            }
            // The session applies its own preset when it starts, unless the device is locked meanwhile.
            let locked = kind == Kind::Camera && device.lockForConfiguration().is_ok();
            if locked {
                best_format(&device);
            }
            session.startRunning();
            if locked {
                device.unlockForConfiguration();
            }
            let this = Self {
                device,
                session,
                _output: output,
                queue,
            };
            if !this.session.isRunning() {
                return Err(fail(
                    "não começou a funcionar; talvez outro programa esteja usando".into(),
                ));
            }
            Ok(this)
        }
    }

    pub fn alive(&self) -> bool {
        // SAFETY: thread-safe properties.
        unsafe { self.device.isConnected() && self.session.isRunning() }
    }
    /// After this no sample arrives any more.
    fn stop(&self) {
        autoreleasepool(|_| {
            // SAFETY: may be called from any thread; blocks until the session has stopped.
            unsafe {
                if self.session.isRunning() {
                    self.session.stopRunning();
                }
            }
            self.queue.exec_sync(|| {});
        })
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        self.stop();
    }
}

/// # Safety
/// Between `beginConfiguration` and `commitConfiguration` of `session`.
unsafe fn add_camera(session: &AVCaptureSession, delegate: &Output, queue: &DispatchQueue) -> bool {
    // SAFETY: only a pixel format the output announces is asked for, any other raises.
    unsafe {
        let o = AVCaptureVideoDataOutput::new();
        if !session.canAddOutput(&o) {
            return false;
        }
        session.addOutput(&o);
        o.setAlwaysDiscardsLateVideoFrames(true);
        let native = o.availableVideoCVPixelFormatTypes();
        if native.iter().any(|f| f.unsignedIntValue() == NV12) {
            let key = cfs(objc2_core_video::kCVPixelBufferPixelFormatTypeKey);
            o.setVideoSettings(Some(&dict(&[(key, num(NV12))])));
        }
        o.setSampleBufferDelegate_queue(Some(ProtocolObject::from_ref(delegate)), Some(queue));
        true
    }
}
/// # Safety
/// As `add_camera`.
unsafe fn add_microphone(
    session: &AVCaptureSession,
    device: &AVCaptureDevice,
    delegate: &Output,
    queue: &DispatchQueue,
) -> bool {
    // SAFETY: the keys and values of a complete description of interleaved linear PCM; the stream description
    // lives as long as `format`.
    unsafe {
        let o = AVCaptureAudioDataOutput::new();
        if !session.canAddOutput(&o) {
            return false;
        }
        session.addOutput(&o);
        let format = device.activeFormat().formatDescription();
        let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(&format).as_ref();
        // Asked for stereo, some versions leave the voice of a mono microphone on the left side only.
        let channels = asbd.map_or(1, |a| a.mChannelsPerFrame).clamp(1, 2);
        o.setAudioSettings(Some(&dict(&[
            (k(AVFormatIDKey), num(kAudioFormatLinearPCM)),
            (k(AVSampleRateKey), num(48_000u32)),
            (k(AVNumberOfChannelsKey), num(channels)),
            (k(AVLinearPCMBitDepthKey), num(32u32)),
            (k(AVLinearPCMIsFloatKey), boolean(true)),
            (k(AVLinearPCMIsBigEndianKey), boolean(false)),
            (k(AVLinearPCMIsNonInterleaved), boolean(false)),
        ])));
        o.setSampleBufferDelegate_queue(Some(ProtocolObject::from_ref(delegate)), Some(queue));
        true
    }
}

/// The largest format up to 1080p that reaches 24 fps, at about 30.
///
/// # Safety
/// `device` is locked for configuration.
unsafe fn best_format(device: &AVCaptureDevice) {
    const FPS: f64 = 30.0;
    // SAFETY: the format is one of the device's own, and the duration belongs to a range of that format:
    // anything else raises, and so does setting a duration while the automatic frame rate is on.
    unsafe {
        let mut best: Option<(
            u32,
            f64,
            Retained<AVCaptureDeviceFormat>,
            Retained<AVFrameRateRange>,
        )> = None;
        for f in device.formats().iter() {
            let (w, h) = dims(&f);
            if w > 1920 || h > 1080 {
                continue;
            }
            for r in f.videoSupportedFrameRateRanges().iter() {
                let max = r.maxFrameRate();
                if max < 23.5 {
                    continue;
                }
                let better = best.as_ref().is_none_or(|(area, m, ..)| {
                    w * h > *area || (w * h == *area && (max - FPS).abs() < (m - FPS).abs())
                });
                if better {
                    best = Some((w * h, max, f.retain(), r));
                }
            }
        }
        let Some((_, max, f, r)) = best else {
            return;
        };
        device.setActiveFormat(&f);
        let auto = device.respondsToSelector(sel!(isAutoVideoFrameRateEnabled))
            && device.isAutoVideoFrameRateEnabled();
        if !auto {
            // Inside a wide range any duration is allowed; a camera of fixed rates only takes its own.
            let inside = r.minFrameRate() < FPS - 0.5 && max > FPS + 0.5;
            device.setActiveVideoMinFrameDuration(if inside {
                cm(1, FPS as i32)
            } else {
                r.minFrameDuration()
            });
        }
    }
}
