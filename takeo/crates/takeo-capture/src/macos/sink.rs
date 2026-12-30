//! Where every sample of a recording arrives, from the queues of ScreenCaptureKit and AVFoundation.
//!
//! These functions run inside system callbacks: they never panic (it would unwind into Objective-C and abort) nor
//! wait for anything slow.

use crate::common::{Feed, Health, SessionClock, Shared, TelemetryBuilder};
use crate::rules::{self, ToStereo};
use objc2_core_audio_types::*;
use objc2_core_foundation::{CFRetained, CGRect};
use objc2_core_media::kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment;
use objc2_core_media::{CMAudioFormatDescriptionGetStreamBasicDescription, CMSampleBuffer};
use objc2_core_video::{CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::ptr::{null_mut, NonNull};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use takeo_core::geom::Rect;
use takeo_core::time::Us;
use takeo_media::apple::{hold, host_now_ns, HeldBuffer, LiveWriter, Tags, VideoSpec, NS};
use takeo_media::VideoCodec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Track {
    Screen,
    Camera,
}
#[derive(Default)]
struct VideoOut {
    writer: Option<LiveWriter>,
    /// Newest picture, updated also during a pause: written again when nothing new comes.
    latest: Option<HeldBuffer>,
    /// Take time of the first frame of the file, always 0 for the screen.
    offset: i64,
    /// Nothing more is written: the writer has failed (kept, because closing it may still save the file) or has ended.
    broken: bool,
}
impl VideoOut {
    /// Take time of the last frame written.
    fn last(&self) -> Option<i64> {
        self.writer.as_ref()?.last().map(|t| t + self.offset)
    }
    /// The writer, to be closed. A camera that hangs may still deliver a picture after this, and it must not begin a
    /// new file over the one that is ready.
    fn end(&mut self) -> Option<LiveWriter> {
        self.latest = None;
        self.broken = true;
        self.writer.take()
    }
}
#[derive(Debug, Default)]
pub struct Closed {
    /// Take time of the first picture; `None` when there was none, and then no file either.
    pub offset: Option<Us>,
    /// What is on disk goes only up to the last second or so.
    pub error: Option<String>,
}

pub struct Sink {
    pub clock: Arc<SessionClock>,
    pub telemetry: Arc<TelemetryBuilder>,
    pub health: Arc<Health>,
    screen: Mutex<VideoOut>,
    camera: Mutex<VideoOut>,
    camera_file: PathBuf,
    /// Where the source is inside the picture: at the first frame (it fills it) and now.
    content: Mutex<Option<(CGRect, CGRect)>>,
}

impl Sink {
    pub fn new(shared: &Shared, screen: LiveWriter, camera_file: PathBuf) -> Self {
        Self {
            clock: shared.clock.clone(),
            telemetry: shared.telemetry.clone(),
            health: shared.health.clone(),
            screen: Mutex::new(VideoOut {
                writer: Some(screen),
                ..Default::default()
            }),
            camera: Mutex::default(),
            camera_file,
            content: Mutex::default(),
        }
    }

    /// The recording cannot go on. The clock stops too, so the take ends where the picture ended and not when
    /// somebody notices.
    pub fn die(&self, why: impl Into<String>) {
        self.clock.pause(host_now_ns());
        self.health.fail(why);
    }

    fn out(&self, track: Track) -> &Mutex<VideoOut> {
        match track {
            Track::Screen => &self.screen,
            Track::Camera => &self.camera,
        }
    }

    pub fn video(&self, track: Track, buf: &CVPixelBuffer, host_ns: i64) {
        let mut o = self.out(track).lock();
        o.latest = Some(hold(buf));
        if track == Track::Screen {
            self.clock.anchor(host_ns);
        } else if o.writer.is_none() && !o.broken {
            // Created at the first picture, which tells the size, usually before the take starts: opening an
            // encoder takes long enough to lose frames. A camera turned on in the middle begins with the picture
            // after this one, or its file would begin with a face that does not move.
            let late = self.clock.anchored();
            let (w, h) = (
                CVPixelBufferGetWidth(buf) as u32,
                CVPixelBufferGetHeight(buf) as u32,
            );
            let (w, h) = rules::output_size(w.into(), h.into(), (1920.0, 1920.0));
            let spec = VideoSpec {
                path: self.camera_file.clone(),
                width: w,
                height: h,
                fps: 30,
                codec: VideoCodec::H264,
                bitrate: rules::bitrate(w, h, 30, false).max(8_000_000),
                tags: Tags::Source,
            };
            match LiveWriter::create(spec) {
                Ok(w) => o.writer = Some(w),
                Err(e) => {
                    o.broken = true;
                    self.health.warn(format!("câmera: {e}"));
                }
            }
            if late {
                return;
            }
        }
        let Some(t) = self.clock.map(host_ns) else {
            return;
        };
        let written = self.write(track, &mut o, buf, t);
        if track == Track::Screen {
            let n = if written {
                &self.health.frames
            } else {
                &self.health.dropped
            };
            n.fetch_add(1, Relaxed);
        } else if written || o.last().is_some_and(|l| l >= t) {
            // A repeated one may have got ahead of it in the file, and is followed by this one.
            self.health.filmed(t / 1000);
        }
    }

    /// `t` in take time. `false` when the frame was not written.
    fn write(&self, track: Track, o: &mut VideoOut, buf: &CVPixelBuffer, t: i64) -> bool {
        if o.broken {
            return false;
        }
        let first = o.last().is_none();
        if first && track == Track::Camera {
            o.offset = t;
            *self.health.camera_at.lock() = Some(t / 1000);
        }
        let offset = o.offset;
        let Some(w) = &mut o.writer else {
            return false;
        };
        // Half of the players ignore the note that says "this track starts later": there is a picture at 0.
        let start = if first && t > offset {
            w.push(buf, 0)
        } else {
            Ok(true)
        };
        match start.and_then(|_| w.push(buf, t - offset)) {
            Ok(written) => written,
            Err(e) => {
                o.broken = true;
                match track {
                    Track::Screen => self.die(e.to_string()),
                    Track::Camera => self.health.warn(format!("câmera: {e}")),
                }
                false
            }
        }
    }
    fn repeat(&self, track: Track, o: &mut VideoOut, t: i64) {
        if let Some(b) = o.latest.take() {
            self.write(track, o, &b.0, t);
            o.latest = Some(b);
        }
    }

    /// A still screen sends no frames. Repeating the last one every second keeps the seeks of the editor short
    /// and limits what a crash can take, at the price of almost no bits.
    pub fn heartbeat(&self) {
        if self.clock.paused() || !self.clock.anchored() {
            return;
        }
        let now = self.clock.position(host_now_ns());
        for track in [Track::Screen, Track::Camera] {
            let mut o = self.out(track).lock();
            if o.last().is_some_and(|l| now - l > NS) {
                // In the past: a real frame captured just now and still on its way must not come before it.
                self.repeat(track, &mut o, now - NS / 10);
            }
        }
    }
    /// The screen may have changed during the pause and be still now, and nobody would send that.
    pub fn resumed(&self) {
        if let Some(t) = self.clock.map(host_now_ns()) {
            self.repeat(Track::Screen, &mut self.screen.lock(), t);
        }
    }
    /// Whether there is a camera that can be recorded. `None` until its first picture.
    pub fn camera(&self) -> Option<bool> {
        let o = self.camera.lock();
        o.latest.as_ref().map(|_| !o.broken)
    }
    /// Nothing stays of a camera that did not turn on, and is off by now: its last picture would be repeated until the
    /// end of the video, and the next try would find its place taken.
    pub fn forget_camera(&self) {
        let old = std::mem::take(&mut *self.camera.lock());
        if let Some(w) = old.writer {
            w.cancel();
        }
        self.health.forget_camera();
    }

    pub fn content_rect(&self, r: CGRect) {
        let mut c = self.content.lock();
        *c = Some(c.map_or((r, r), |(first, _)| (first, r)));
    }
    /// The source is at `bounds` now. ScreenCaptureKit shrinks one that grew to fit the picture.
    pub fn source_at(&self, bounds: Rect) {
        let content = self.content.lock().map_or(Rect::UNIT, |(full, now)| {
            let (w, h) = (full.size.width.max(1.0), full.size.height.max(1.0));
            Rect::new(
                ((now.origin.x - full.origin.x) / w) as f32,
                ((now.origin.y - full.origin.y) / h) as f32,
                (now.size.width / w) as f32,
                (now.size.height / h) as f32,
            )
        });
        self.telemetry.set_area(rules::window_area(bounds, content));
    }

    /// Closes a file whose track ends at `end` (take time).
    pub fn close(&self, track: Track, end: i64) -> Closed {
        let mut o = self.out(track).lock();
        let Some(last) = o.last() else {
            if let Some(w) = o.end() {
                w.cancel();
            }
            return Closed::default();
        };
        let frame = o
            .writer
            .as_ref()
            .map_or(NS / 30, |w| NS / w.spec().fps.max(1) as i64);
        if last < end - frame {
            // A real picture at the end: not every decoder believes the duration of the last sample.
            self.repeat(track, &mut o, end - frame);
        }
        let offset = o.offset;
        Closed {
            offset: Some(offset / 1000),
            error: o
                .end()
                .and_then(|w| w.finish(end - offset).err())
                .map(|e| e.to_string()),
        }
    }
    /// Removes the files of a recording that did not start.
    pub fn abandon(&self) {
        for track in [Track::Screen, Track::Camera] {
            if let Some(w) = self.out(track).lock().end() {
                w.cancel();
            }
        }
    }
}

/// Where the sound of one device arrives, on its way to a track. Not shared by two: the conversion goes on from the last
/// samples.
pub struct Ear {
    pub feed: Feed,
    pub health: Arc<Health>,
    convert: Mutex<ToStereo>,
    unknown: &'static str,
}
impl Ear {
    pub fn mic(shared: &Shared) -> Arc<Self> {
        let unknown = "o microfone usa um formato de áudio desconhecido";
        Self::new(shared.mic.feed(), shared, unknown)
    }
    pub fn system(shared: &Shared) -> Arc<Self> {
        let unknown = "o som do computador usa um formato de áudio desconhecido";
        Self::new(shared.system.feed(), shared, unknown)
    }
    fn new(feed: Feed, shared: &Shared, unknown: &'static str) -> Arc<Self> {
        Arc::new(Self {
            feed,
            health: shared.health.clone(),
            convert: Mutex::default(),
            unknown,
        })
    }
    pub fn hear(&self, sample: &CMSampleBuffer, host_ns: i64) {
        match stereo(sample, &mut self.convert.lock()) {
            Some(pcm) => self.feed.push(host_ns, &pcm),
            None => self.health.warn(self.unknown),
        }
    }
}

/// Uncompressed audio of any layout to 48 kHz stereo: ScreenCaptureKit sends one buffer per channel, devices
/// send interleaved samples.
pub fn stereo(sample: &CMSampleBuffer, convert: &mut ToStereo) -> Option<Vec<f32>> {
    // SAFETY: getters of a live sample buffer; the stream description lives as long as `format`.
    let (asbd, frames) = unsafe {
        let format = sample.format_description()?;
        let asbd = *CMAudioFormatDescriptionGetStreamBasicDescription(&format).as_ref()?;
        (asbd, usize::try_from(sample.num_samples()).ok()?)
    };
    if asbd.mFormatID != kAudioFormatLinearPCM {
        return None;
    }
    if frames == 0 {
        return Some(vec![]);
    }
    let mut size = 0usize;
    // SAFETY: with a null list the function only reports the size it needs.
    unsafe {
        sample.audio_buffer_list_with_retained_block_buffer(
            &mut size,
            null_mut(),
            0,
            None,
            None,
            0,
            null_mut(),
        );
    }
    if size < std::mem::size_of::<AudioBufferList>() {
        return None;
    }
    // A structure of variable length, aligned to 8 bytes.
    let mut store = vec![0u64; size.div_ceil(8)];
    let list = store.as_mut_ptr().cast::<AudioBufferList>();
    let mut block = null_mut();
    // SAFETY: `list` has the `size` bytes just asked for.
    let e = unsafe {
        sample.audio_buffer_list_with_retained_block_buffer(
            null_mut(),
            list,
            size,
            None,
            None,
            kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment,
            &mut block,
        )
    };
    // Owns the bytes read below, so it lives until the end of the function.
    // SAFETY: the function hands over one reference.
    let _block = NonNull::new(block).map(|p| unsafe { CFRetained::from_raw(p) })?;
    if e != 0 {
        return None;
    }
    // SAFETY: filled by the call above, which wrote `mNumberBuffers` entries inside `size` bytes.
    let buffers = unsafe {
        std::slice::from_raw_parts(
            (&raw const (*list).mBuffers).cast::<AudioBuffer>(),
            (*list).mNumberBuffers as usize,
        )
    };
    let planar = asbd.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0;
    let float = asbd.mFormatFlags & kAudioFormatFlagIsFloat != 0;
    let big_endian = asbd.mFormatFlags & kAudioFormatFlagIsBigEndian != 0;
    let (ch, bytes) = (asbd.mChannelsPerFrame as usize, asbd.mBitsPerChannel as usize / 8);
    if big_endian || !matches!((float, bytes), (true, 4) | (false, 2) | (false, 4)) || ch == 0 {
        return None;
    }
    let per_frame = if planar { bytes } else { ch * bytes };
    let need = frames.checked_mul(per_frame)?;
    let used = if planar { ch.min(2) } else { 1 };
    let ok = |b: &AudioBuffer| !b.mData.is_null() && b.mDataByteSize as usize >= need;
    if buffers.len() < used || !buffers[..used].iter().all(ok) {
        return None;
    }
    let read = |i: usize, c: usize| -> f32 {
        let (b, at) = if planar {
            (&buffers[c], i * bytes)
        } else {
            (&buffers[0], i * per_frame + c * bytes)
        };
        // SAFETY: `i < frames` and `c < ch`, and the buffer was seen to hold `need` bytes.
        unsafe {
            let p = b.mData.cast::<u8>().add(at);
            match (float, bytes) {
                (true, _) => p.cast::<f32>().read_unaligned(),
                (false, 2) => p.cast::<i16>().read_unaligned() as f32 / 32_768.0,
                _ => p.cast::<i32>().read_unaligned() as f32 / 2_147_483_648.0,
            }
        }
    };
    Some(convert.convert(asbd.mSampleRate, ch, frames, read))
}
