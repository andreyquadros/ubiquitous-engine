//! ScreenCaptureKit: the picture of a display, a region or a window, and the sound of the system.

use super::sink::{Sink, Track, Voice};
use super::sources::*;
use super::{be, rect, wait};
use crate::rules;
use crate::*;
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{available, define_class, msg_send, AnyThread, DefinedClass};
use objc2_core_foundation::CGRect;
use objc2_core_graphics::{kCGColorSpaceSRGB, kCGDisplayStreamYCbCrMatrix_ITU_R_709_2, CGMainDisplayID};
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::{NSArray, NSError, NSNumber};
use objc2_screen_capture_kit::*;
use std::sync::{mpsc, Arc};
use takeo_media::apple::{cm, cm_ns, err_str, Dict, NV12};

/// The largest picture worth keeping: a Pro Display XDR.
const MAX: (f64, f64) = (6016.0, 3384.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Main,
    /// Only the sound of the system, next to the recording of a window.
    Sound,
}
struct Ivars {
    sink: Arc<Sink>,
    role: Role,
}
define_class!(
    // SAFETY: NSObject has no subclassing requirements and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "TakeoStreamOutput"]
    #[ivars = Ivars]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        unsafe fn did_output(&self, _s: &SCStream, sample: &CMSampleBuffer, ty: SCStreamOutputType) {
            // Without a pool of its own, a callback leaves its temporaries (frames among them) in the pool of
            // the queue, and the capture freezes when its eight surfaces are taken.
            autoreleasepool(|_| {
                // SAFETY: getters of the live sample buffer the callback was given.
                let (ready, ts) =
                    unsafe { (sample.data_is_ready(), cm_ns(sample.presentation_time_stamp())) };
                let (true, Some(ts)) = (ready, ts) else {
                    return;
                };
                let sink = &self.ivars().sink;
                match ty {
                    SCStreamOutputType::Screen => {
                        // Idle, blank and suspended callbacks bring no picture.
                        let (status, content) = frame_info(sample);
                        if status != Some(SCFrameStatus::Complete) {
                            return;
                        }
                        if let Some(r) = content {
                            sink.content_rect(r);
                        }
                        // SAFETY: as above.
                        if let Some(img) = unsafe { sample.image_buffer() } {
                            sink.video(Track::Screen, &img, ts);
                        }
                    }
                    SCStreamOutputType::Audio => sink.sound(Voice::System, sample, ts),
                    _ => {}
                }
            })
        }
    }
    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        unsafe fn did_stop(&self, _s: &SCStream, e: &NSError) {
            autoreleasepool(|_| {
                let sink = &self.ivars().sink;
                if self.ivars().role == Role::Sound {
                    return sink.health.warn("o som do sistema parou de ser gravado");
                }
                sink.die(match SCStreamErrorCode(e.code()) {
                    SCStreamErrorCode::UserStopped => {
                        "a gravação foi encerrada pela barra de menus".to_string()
                    }
                    SCStreamErrorCode::SystemStoppedStream => "o sistema encerrou a gravação".to_string(),
                    _ => format!("a captura parou: {}", err_str(e)),
                });
            })
        }
    }
);
impl Output {
    fn new(sink: Arc<Sink>, role: Role) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { sink, role });
        // SAFETY: `init` of NSObject.
        unsafe { msg_send![super(this), init] }
    }
}

/// Status of a frame and where the content is inside the picture.
fn frame_info(sample: &CMSampleBuffer) -> (Option<SCFrameStatus>, Option<CGRect>) {
    // SAFETY: the attachments are an array of dictionaries with string keys, toll-free bridged, alive while `a`
    // is; the keys are constants present since macOS 12.3.
    unsafe {
        let Some(a) = sample.sample_attachments_array(false) else {
            return (None, None);
        };
        let a: &NSArray<Dict> = &*(&*a as *const _ as *const NSArray<Dict>);
        let Some(d) = a.firstObject() else {
            return (None, None);
        };
        let status = d.objectForKey(SCStreamFrameInfoStatus);
        let status = status.and_then(|v| Some(SCFrameStatus(v.downcast_ref::<NSNumber>()?.integerValue())));
        let content = d.objectForKey(SCStreamFrameInfoContentRect);
        (status, content.and_then(|v| dict_rect(&v)))
    }
}

/// What the recorded area goes after.
#[derive(Debug, Clone, Copy)]
pub enum Follow {
    Window(u32),
    /// And the part of it, in points.
    Display(u32, Option<Rect>),
}

/// What will be recorded, resolved before anything starts.
pub struct Plan {
    filter: Retained<SCContentFilter>,
    config: Retained<SCStreamConfiguration>,
    /// Present when the sound of the system does not come with the picture.
    sound: Option<(Retained<SCContentFilter>, Retained<SCStreamConfiguration>)>,
    /// The picture stream carries the sound.
    with_sound: bool,
    pub follow: Follow,
    /// Global points.
    pub area: Rect,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

impl Plan {
    pub fn new(cfg: &RecordConfig, fps: u32) -> Result<Self> {
        let content = shareable_content()?;
        // By application and not by window, so that ours stay out even when they open later. The notification
        // banners stay out too: they show other people's messages.
        let me = std::process::id() as i32;
        // SAFETY: getters of an immutable snapshot.
        let hidden: Vec<_> = unsafe { content.applications() }
            .iter()
            .filter(|a| unsafe {
                a.processID() == me || a.bundleIdentifier().to_string() == "com.apple.notificationcenterui"
            })
            .collect();
        let hidden = NSArray::from_retained_slice(&hidden);
        let display_filter = |d: &SCDisplay| {
            // SAFETY: objects of the live snapshot.
            unsafe {
                SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
                    SCContentFilter::alloc(),
                    d,
                    &hidden,
                    &NSArray::new(),
                )
            }
        };

        let (display_id, part, window) = match &cfg.source {
            Source::Display(id) => (id32(*id)?, None, None),
            Source::Region { display, rect } => (id32(*display)?, Some(*rect), None),
            Source::Window(id) => (CGMainDisplayID(), None, Some(id32(*id)?)),
        };
        // SAFETY: getters of the snapshot, and plain constructors.
        let (filter, frame, display) = unsafe {
            match window {
                Some(id) => {
                    let w = find_window(&content, id)?;
                    let f = w.frame();
                    let (cx, cy) = (f.origin.x + f.size.width / 2.0, f.origin.y + f.size.height / 2.0);
                    let holds = |d: &Retained<SCDisplay>| {
                        let r = d.frame();
                        (r.origin.x..r.origin.x + r.size.width).contains(&cx)
                            && (r.origin.y..r.origin.y + r.size.height).contains(&cy)
                    };
                    let all = content.displays();
                    let d = all.iter().find(holds).or_else(|| all.firstObject());
                    let d = d.ok_or(CaptureError::SourceGone)?;
                    let filter =
                        SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &w);
                    (filter, f, d)
                }
                None => {
                    let d = find_display(&content, display_id)?;
                    (display_filter(&d), d.frame(), d)
                }
            }
        };
        // SAFETY: a getter; the property of the filter exists since macOS 14.
        let scale = unsafe {
            if available!(macos = 14.0) {
                filter.pointPixelScale() as f64
            } else {
                display_scale(display.displayID())
            }
        };
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };

        // SAFETY: plain setters with values in their documented ranges, on a configuration nobody else holds.
        // The ones newer than macOS 13 are guarded.
        unsafe {
            let sc = SCStreamConfiguration::new();
            let mut area = frame;
            let mut follow = window.map_or(Follow::Display(display_id, None), Follow::Window);
            if let Some(p) = part {
                let c = rules::crop((frame.size.width, frame.size.height), p, scale)
                    .ok_or_else(|| be("área de gravação vazia"))?;
                sc.setSourceRect(cg(c.0, c.1, c.2, c.3));
                follow = Follow::Display(display_id, Some(rect(cg(c.0, c.1, c.2, c.3))));
                area = cg(frame.origin.x + c.0, frame.origin.y + c.1, c.2, c.3);
            }
            if area.size.width < 1.0 || area.size.height < 1.0 {
                return Err(be("área de gravação vazia"));
            }
            let (width, height) = rules::output_size(area.size.width * scale, area.size.height * scale, MAX);
            sc.setWidth(width as usize);
            sc.setHeight(height as usize);
            sc.setScalesToFit(true); // otherwise a source that shrinks is drawn in a corner
            sc.setMinimumFrameInterval(cm(1, fps as i32));
            sc.setPixelFormat(NV12);
            sc.setColorMatrix(kCGDisplayStreamYCbCrMatrix_ITU_R_709_2);
            sc.setColorSpaceName(kCGColorSpaceSRGB); // the default is the space of the panel, P3
            sc.setShowsCursor(false);
            sc.setQueueDepth(8);
            if available!(macos = 14.0) {
                sc.setIgnoreShadowsSingleWindow(true);
                sc.setCaptureResolution(SCCaptureResolutionType::Best);
            }
            let hear = |c: &SCStreamConfiguration| {
                c.setCapturesAudio(true);
                c.setExcludesCurrentProcessAudio(true);
                c.setSampleRate(48_000);
                c.setChannelCount(2);
            };
            let with_sound = cfg.system_audio && window.is_none();
            if with_sound {
                hear(&sc);
            }
            // The filter of a window only lets the sound of its own app through. The whole mix comes from a
            // second stream of the display, reduced to 2x2 pixels a second (openscreen's solution, MIT).
            let sound = (cfg.system_audio && window.is_some()).then(|| {
                let c = SCStreamConfiguration::new();
                c.setWidth(2);
                c.setHeight(2);
                c.setMinimumFrameInterval(cm(1, 1));
                hear(&c);
                (display_filter(&display), c)
            });
            Ok(Self {
                filter,
                config: sc,
                sound,
                with_sound,
                follow,
                area: rect(area),
                width,
                height,
                scale: scale as f32,
            })
        }
    }
}

struct Running {
    stream: Retained<SCStream>,
    /// The stream does not document that it keeps its output and delegate alive.
    _output: Retained<Output>,
    _queues: Vec<DispatchRetained<DispatchQueue>>,
}
pub struct Streams(Vec<Running>);
// SAFETY: SCStream may be used from any thread, and the outputs only hold `Send + Sync` state.
unsafe impl Send for Streams {}

impl Streams {
    /// Frames may arrive before this returns.
    pub fn start(plan: &Plan, sink: &Arc<Sink>) -> Result<Self> {
        let mut s = Self(vec![]);
        let screen = SCStreamOutputType::Screen;
        let audio = SCStreamOutputType::Audio;
        let kinds: &[_] = if plan.with_sound {
            &[screen, audio]
        } else {
            &[screen]
        };
        s.add(
            &plan.filter,
            &plan.config,
            Output::new(sink.clone(), Role::Main),
            kinds,
        )?;
        if let Some((filter, config)) = &plan.sound {
            let out = Output::new(sink.clone(), Role::Sound);
            if let Err(e) = s.add(filter, config, out, &[audio]) {
                sink.health.warn(format!("som do sistema: {e}"));
            }
        }
        Ok(s)
    }

    fn add(
        &mut self,
        filter: &SCContentFilter,
        config: &SCStreamConfiguration,
        output: Retained<Output>,
        kinds: &[SCStreamOutputType],
    ) -> Result<()> {
        // SAFETY: the output implements both protocols and outlives the stream (see `Running`).
        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                filter,
                config,
                Some(ProtocolObject::from_ref(&*output)),
            )
        };
        let mut queues = vec![];
        for kind in kinds {
            // Serial, so that the frames of a track arrive in order. One each: the sound does not wait for the
            // encoder of the picture.
            let q = DispatchQueue::new("app.takeo.capture", None);
            // SAFETY: as above; the queue is retained here for as long as the stream.
            unsafe {
                stream.addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*output),
                    *kind,
                    Some(&q),
                )
            }
            .map_err(|e| sck_error(&e))?;
            queues.push(q);
        }
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |e: *mut NSError| {
            // SAFETY: null or valid for the duration of the call.
            let _ = tx.send(unsafe { e.as_ref() }.map(sck_error));
        });
        // SAFETY: the block may run on any thread; it only sends on a channel.
        unsafe { stream.startCaptureWithCompletionHandler(Some(&done)) };
        let started = wait(&rx, 30, "início da captura");
        // Even when it timed out it may still start: from here on `stop` takes care of it.
        self.0.push(Running {
            stream,
            _output: output,
            _queues: queues,
        });
        match started {
            Ok(None) => Ok(()),
            Ok(Some(e)) | Err(e) => {
                self.stop_last();
                Err(e)
            }
        }
    }

    fn stop_last(&mut self) {
        let Some(r) = self.0.pop() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |_: *mut NSError| {
            let _ = tx.send(());
        });
        // An error only says that it had already stopped.
        // SAFETY: as in `add`.
        unsafe { r.stream.stopCaptureWithCompletionHandler(Some(&done)) };
        if wait(&rx, 5, "fim da captura").is_err() {
            tracing::warn!("ScreenCaptureKit did not confirm the end of the capture");
        }
        // Whatever was already queued runs before the output goes away.
        for q in &r._queues {
            q.exec_sync(|| {});
        }
    }
    pub fn stop(&mut self) {
        autoreleasepool(|_| {
            while !self.0.is_empty() {
                self.stop_last();
            }
        })
    }
}
impl Drop for Streams {
    fn drop(&mut self) {
        self.stop();
    }
}
