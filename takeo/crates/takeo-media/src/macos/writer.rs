//! The `AVAssetWriter` under both the exports and the live recordings.

use super::apple::*;
use crate::*;
use block2::RcBlock;
use objc2::rc::{autoreleasepool, Retained};
use objc2::AnyThread;
use objc2_av_foundation::*;
use objc2_avf_audio::{AVEncoderBitRateKey, AVFormatIDKey, AVNumberOfChannelsKey, AVSampleRateKey};
use objc2_core_audio_types::*;
use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_media::*;
use objc2_core_video::*;
use objc2_foundation::NSURL;
use std::ptr::{null, null_mut, NonNull};
use std::sync::mpsc;
use std::time::Duration;

pub const RATE: i64 = 48_000;
/// Track clock of the video. AVFoundation's default of 600 would displace the frames of 50, 59.94 and 120 fps.
const TICKS: i32 = 60_000;

/// What to do with the colour tags of the pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tags {
    /// The values are BT.709 already, whatever the buffer says. The screen arrives tagged with the sRGB curve,
    /// and the encoder would otherwise convert between two curves and shift every colour.
    Bt709,
    /// Keep what the device declares (cameras: BT.709 or BT.601) and write it in the file.
    Source,
}
#[derive(Debug, Clone)]
pub struct VideoSpec {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: VideoCodec,
    pub bitrate: u32,
    pub tags: Tags,
}
impl VideoSpec {
    /// The H.264 hardware encoder stops at 4096x2304; 5K and 6K displays need HEVC.
    pub fn effective_codec(&self) -> VideoCodec {
        let (long, short) = (self.width.max(self.height), self.width.min(self.height));
        if long > 4096 || short > 2304 {
            VideoCodec::Hevc
        } else {
            self.codec
        }
    }
}

pub fn backend(e: impl std::fmt::Display) -> MediaError {
    MediaError::Backend(e.to_string())
}
/// Position in the clock of the video track.
pub fn ticks(ns: i64) -> i64 {
    ((ns as i128 * TICKS as i128 + NS as i128 / 2) / NS as i128) as i64
}

/// One MP4 being written. Every method checks what AVFoundation would raise an exception for.
pub struct Core {
    writer: Retained<AVAssetWriter>,
    video: Retained<AVAssetWriterInput>,
    audio: Option<Retained<AVAssetWriterInput>>,
    pcm: CFRetained<CMFormatDescription>,
    pool: CFRetained<CVPixelBufferPool>,
    pub spec: VideoSpec,
    pub last_video: Option<i64>,
}
// SAFETY: AVAssetWriter, its inputs and the CoreMedia objects are not bound to a thread, and `&mut self`
// serialises their use.
unsafe impl Send for Core {}

impl Core {
    /// `live`: for a recording. The file stays readable if the process dies, frames are never waited for.
    pub fn create(spec: VideoSpec, live: bool, audio: bool) -> Result<Self> {
        let (w, h) = (spec.width, spec.height);
        // 16384 is the limit of the codecs themselves; past it AVFoundation says yes and fails at the first frame.
        let side = |v: u32| (2..=16_384).contains(&v) && v.is_multiple_of(2);
        if !side(w) || !side(h) || !(1..=1000).contains(&spec.fps) {
            return Err(MediaError::Unsupported(format!(
                "vídeo de {w}x{h} a {} fps",
                spec.fps
            )));
        }
        autoreleasepool(|_| Self::create_inner(spec, live, audio))
    }

    fn create_inner(spec: VideoSpec, live: bool, audio: bool) -> Result<Self> {
        let codec = spec.effective_codec();
        let url = NSURL::from_file_path(&spec.path)
            .ok_or_else(|| MediaError::Unsupported(format!("caminho {}", spec.path.display())))?;
        let folder = spec.path.parent().filter(|p| !p.as_os_str().is_empty());
        if folder.is_some_and(|p| !p.is_dir()) {
            return Err(std::io::Error::from(std::io::ErrorKind::NotFound).into());
        }
        // The writer refuses to replace a file.
        match std::fs::remove_file(&spec.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        let pool =
            new_pool(spec.width, spec.height).map_err(|e| backend(format!("CVPixelBufferPool: {e}")))?;
        // SAFETY: the constants belong to AVFoundation; dictionaries carry the value types its headers ask for;
        // settings are validated with `canApplyOutputSettings` before the initialiser that would raise, inputs
        // with `canAddInput`; every property is set before `startWriting`.
        unsafe {
            let writer =
                AVAssetWriter::initWithURL_fileType_error(AVAssetWriter::alloc(), &url, k(AVFileTypeMPEG4))
                    .map_err(|e| backend(err_str(&e)))?;
            if live {
                writer.setMovieFragmentInterval(cm(1, 1));
            } else {
                writer.setShouldOptimizeForNetworkUse(true); // moov first
            }

            let mut compression = vec![
                (k(AVVideoAverageBitRateKey), num(spec.bitrate.max(100_000))),
                (k(AVVideoExpectedSourceFrameRateKey), num(spec.fps)),
                // Short groups keep the seeks of the editor cheap.
                (
                    k(AVVideoMaxKeyFrameIntervalDurationKey),
                    num(if live { 1 } else { 2 }),
                ),
                // Reordered frames compress better, but together with movie fragments they make the writer fail
                // with -11800/-16341 (measured by openscreen, MIT).
                (k(AVVideoAllowFrameReorderingKey), boolean(!live)),
            ];
            if codec == VideoCodec::H264 {
                compression.push((
                    k(AVVideoProfileLevelKey),
                    obj(k(AVVideoProfileLevelH264HighAutoLevel)),
                ));
            }
            let mut settings = vec![
                (
                    k(AVVideoCodecKey),
                    obj(k(match codec {
                        VideoCodec::H264 => AVVideoCodecTypeH264,
                        VideoCodec::Hevc => AVVideoCodecTypeHEVC,
                    })),
                ),
                (k(AVVideoWidthKey), num(spec.width)),
                (k(AVVideoHeightKey), num(spec.height)),
                (k(AVVideoCompressionPropertiesKey), dict(&compression).into()),
            ];
            if spec.tags == Tags::Bt709 {
                let color = dict(&[
                    (
                        k(AVVideoColorPrimariesKey),
                        obj(k(AVVideoColorPrimaries_ITU_R_709_2)),
                    ),
                    (
                        k(AVVideoTransferFunctionKey),
                        obj(k(AVVideoTransferFunction_ITU_R_709_2)),
                    ),
                    (k(AVVideoYCbCrMatrixKey), obj(k(AVVideoYCbCrMatrix_ITU_R_709_2))),
                ]);
                settings.push((k(AVVideoColorPropertiesKey), color.into()));
            }
            let input = |media: &AVMediaType, settings: &Dict| -> Result<Retained<AVAssetWriterInput>> {
                if !writer.canApplyOutputSettings_forMediaType(Some(settings), media) {
                    return Err(MediaError::Unsupported(format!(
                        "{codec:?} {}x{} neste Mac",
                        spec.width, spec.height
                    )));
                }
                let i = AVAssetWriterInput::initWithMediaType_outputSettings(
                    AVAssetWriterInput::alloc(),
                    media,
                    Some(settings),
                );
                i.setExpectsMediaDataInRealTime(live);
                Ok(i)
            };
            let add = |i: &AVAssetWriterInput| -> Result<()> {
                if !writer.canAddInput(i) {
                    return Err(backend("o gravador recusou a trilha"));
                }
                writer.addInput(i);
                Ok(())
            };
            let video = input(k(AVMediaTypeVideo), &dict(&settings))?;
            video.setMediaTimeScale(TICKS);
            add(&video)?;
            let audio = if audio {
                let a = input(
                    k(AVMediaTypeAudio),
                    &dict(&[
                        (k(AVFormatIDKey), num(kAudioFormatMPEG4AAC)),
                        (k(AVSampleRateKey), num(RATE as u32)),
                        (k(AVNumberOfChannelsKey), num(2u32)),
                        (k(AVEncoderBitRateKey), num(192_000u32)),
                    ]),
                )?;
                add(&a)?;
                Some(a)
            } else {
                None
            };
            let pcm = pcm_format()?;
            if !writer.startWriting() {
                return Err(writer_error(&writer));
            }
            writer.startSessionAtSourceTime(cm(0, 1));
            Ok(Self {
                writer,
                video,
                audio,
                pcm,
                pool,
                spec,
                last_video: None,
            })
        }
    }

    pub fn check(&self) -> Result<()> {
        // SAFETY: a thread-safe property.
        if unsafe { self.writer.status() } == AVAssetWriterStatus::Writing {
            Ok(())
        } else {
            Err(writer_error(&self.writer))
        }
    }
    pub fn video_ready(&self) -> bool {
        // SAFETY: the input belongs to a started writer.
        unsafe { self.video.isReadyForMoreMediaData() }
    }
    pub fn audio_ready(&self) -> bool {
        // SAFETY: the input belongs to a started writer.
        self.audio
            .as_ref()
            .is_some_and(|a| unsafe { a.isReadyForMoreMediaData() })
    }
    pub fn buffer(&self) -> Result<CFRetained<CVPixelBuffer>> {
        new_buffer(&self.pool).map_err(|e| backend(format!("CVPixelBufferPool: {e}")))
    }
    /// Whether a frame at `ns` comes after the last one in the clock of the file. One that does not is accepted
    /// by the writer and kills it at the next append (-16364).
    pub fn advances(&self, ns: i64) -> bool {
        ns >= 0 && self.last_video.is_none_or(|l| ticks(ns) > ticks(l))
    }

    /// Appends one frame. The caller has seen `video_ready()` and `advances(ns)`.
    pub fn append_video(&mut self, buf: &CVPixelBuffer, ns: i64) -> Result<()> {
        self.check()?;
        if !self.advances(ns) || !self.video_ready() {
            return Err(backend("quadro fora de hora"));
        }
        if self.spec.tags == Tags::Bt709 {
            tag_bt709(buf);
        }
        let sample = video_sample(buf, ns, self.spec.fps)?;
        // SAFETY: status, session, readiness and media type were checked: nothing left to raise.
        if !unsafe { self.video.appendSampleBuffer(&sample) } {
            return Err(writer_error(&self.writer));
        }
        self.last_video = Some(ns);
        Ok(())
    }
    /// Interleaved stereo at 48 kHz; `at` in frames since the start. The caller has seen `audio_ready()`.
    pub fn append_audio(&mut self, pcm: &[f32], at: i64) -> Result<()> {
        self.check()?;
        let Some(a) = &self.audio else {
            return Err(backend("arquivo sem trilha de áudio"));
        };
        if pcm.is_empty() {
            return Ok(());
        }
        let sample = pcm_sample(&self.pcm, pcm, at)?;
        // SAFETY: as above.
        if !unsafe { a.isReadyForMoreMediaData() && a.appendSampleBuffer(&sample) } {
            return Err(writer_error(&self.writer));
        }
        Ok(())
    }
    /// No more samples in a track. The other one stops waiting for it.
    pub fn end_track(&self, video: bool) -> Result<()> {
        self.check()?;
        let input = if video {
            Some(&self.video)
        } else {
            self.audio.as_ref()
        };
        if let Some(i) = input {
            // SAFETY: the writer is writing.
            unsafe { i.markAsFinished() };
        }
        Ok(())
    }

    /// Closes the file at `end`. Both tracks have been ended.
    pub fn finish(&self, end: i64) -> Result<()> {
        self.check()?;
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move || {
            let _ = tx.send(());
        });
        // SAFETY: the session was started in `create` and is ended once, because `finish` is the last call of
        // both owners; the block only sends on a channel, from any thread.
        unsafe {
            self.writer.endSessionAtSourceTime(ns_cm(end));
            self.writer.finishWritingWithCompletionHandler(&done);
        }
        // Moving the index to the front rewrites the file: long exports take a while on a slow disk.
        rx.recv_timeout(Duration::from_secs(900))
            .map_err(|_| backend("o arquivo não terminou de ser gravado"))?;
        // SAFETY: a thread-safe property.
        if unsafe { self.writer.status() } == AVAssetWriterStatus::Completed {
            Ok(())
        } else {
            Err(writer_error(&self.writer))
        }
    }
    /// Gives up and removes the file.
    pub fn cancel(&self) {
        // SAFETY: a no-op unless the writer is writing; `&mut` owners guarantee that nothing appends meanwhile.
        unsafe {
            if self.writer.status() == AVAssetWriterStatus::Writing {
                self.writer.cancelWriting();
            }
        }
        let _ = std::fs::remove_file(&self.spec.path);
    }
}

fn writer_error(w: &AVAssetWriter) -> MediaError {
    // SAFETY: thread-safe properties.
    let (status, error) = unsafe { (w.status(), w.error()) };
    backend(match error {
        Some(e) => format!("não foi possível gravar o vídeo: {}", err_str(&e)),
        None => format!("não foi possível gravar o vídeo (estado {})", status.0),
    })
}

fn tag_bt709(b: &CVPixelBuffer) {
    // SAFETY: constants of CoreVideo; attachments are guarded by a lock inside CVBuffer and the values are the
    // strings the keys expect.
    unsafe {
        let set = |key: &CFString, value: &CFString| {
            b.set_attachment(key, value, CVAttachmentMode::ShouldPropagate);
        };
        set(
            kCVImageBufferYCbCrMatrixKey,
            kCVImageBufferYCbCrMatrix_ITU_R_709_2,
        );
        set(
            kCVImageBufferColorPrimariesKey,
            kCVImageBufferColorPrimaries_ITU_R_709_2,
        );
        set(
            kCVImageBufferTransferFunctionKey,
            kCVImageBufferTransferFunction_ITU_R_709_2,
        );
        // These would win over the three above.
        b.remove_attachment(kCVImageBufferCGColorSpaceKey);
        b.remove_attachment(kCVImageBufferICCProfileKey);
    }
}

fn video_sample(buf: &CVPixelBuffer, ns: i64, fps: u32) -> Result<CFRetained<CMSampleBuffer>> {
    let mut timing = CMSampleTimingInfo {
        // Only the last frame uses it: the others last until the next one.
        duration: cm(1, fps.max(1) as i32),
        presentationTimeStamp: ns_cm(ns),
        decodeTimeStamp: CMTime {
            value: 0,
            timescale: 0,
            flags: CMTimeFlags::empty(),
            epoch: 0,
        },
    };
    // SAFETY: out parameters are valid for the writes, "Create" functions hand over one reference, and the
    // description is made from this very buffer, as CMSampleBuffer demands.
    unsafe {
        let mut fmt = null();
        let r = CMVideoFormatDescriptionCreateForImageBuffer(None, buf, NonNull::from(&mut fmt));
        let fmt = NonNull::new(fmt.cast_mut())
            .map(|p| CFRetained::from_raw(p))
            .ok_or_else(|| backend(format!("CMVideoFormatDescription: {r}")))?;
        let mut out = null_mut();
        let r = CMSampleBuffer::create_ready_with_image_buffer(
            None,
            buf,
            &fmt,
            NonNull::from(&mut timing),
            NonNull::from(&mut out),
        );
        NonNull::new(out)
            .map(|p| CFRetained::from_raw(p))
            .ok_or_else(|| backend(format!("CMSampleBuffer: {r}")))
    }
}

fn pcm_format() -> Result<CFRetained<CMFormatDescription>> {
    let mut asbd = AudioStreamBasicDescription {
        mSampleRate: RATE as f64,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
        mBytesPerPacket: 8,
        mFramesPerPacket: 1,
        mBytesPerFrame: 8,
        mChannelsPerFrame: 2,
        mBitsPerChannel: 32,
        mReserved: 0,
    };
    let mut out = null();
    // SAFETY: no layout and no magic cookie (sizes 0, null pointers); the out parameter is valid.
    let r = unsafe {
        CMAudioFormatDescriptionCreate(
            None,
            NonNull::from(&mut asbd),
            0,
            null(),
            0,
            null(),
            None,
            NonNull::from(&mut out),
        )
    };
    // SAFETY: a "Create" function hands over one reference.
    NonNull::new(out.cast_mut())
        .map(|p| unsafe { CFRetained::from_raw(p) })
        .ok_or_else(|| backend(format!("CMAudioFormatDescription: {r}")))
}

fn pcm_sample(fmt: &CMFormatDescription, pcm: &[f32], at: i64) -> Result<CFRetained<CMSampleBuffer>> {
    let bytes = std::mem::size_of_val(pcm);
    // SAFETY: with a null memory block and `AssureMemoryNow` CoreMedia allocates `bytes` bytes itself, and the
    // copy stays inside both; "Create" functions hand over one reference.
    unsafe {
        let mut block = null_mut();
        let r = CMBlockBuffer::create_with_memory_block(
            None,
            null_mut(),
            bytes,
            None,
            null(),
            0,
            bytes,
            kCMBlockBufferAssureMemoryNowFlag,
            NonNull::from(&mut block),
        );
        let block = NonNull::new(block)
            .map(|p| CFRetained::from_raw(p))
            .ok_or_else(|| backend(format!("CMBlockBuffer: {r}")))?;
        let r = CMBlockBuffer::replace_data_bytes(NonNull::from(pcm).cast(), &block, 0, bytes);
        if r != 0 {
            return Err(backend(format!("CMBlockBufferReplaceDataBytes: {r}")));
        }
        let mut out = null_mut();
        let r = CMAudioSampleBufferCreateReadyWithPacketDescriptions(
            None,
            &block,
            fmt,
            (pcm.len() / 2) as isize,
            cm(at, RATE as i32),
            null(),
            NonNull::from(&mut out),
        );
        NonNull::new(out)
            .map(|p| CFRetained::from_raw(p))
            .ok_or_else(|| backend(format!("CMSampleBuffer: {r}")))
    }
}

/// Video straight from a capture device to disk. Never blocks the callback that delivers the frames: when the
/// encoder is behind, the frame is dropped.
pub struct LiveWriter {
    core: Core,
}
impl LiveWriter {
    pub fn create(spec: VideoSpec) -> Result<Self> {
        Ok(Self {
            core: Core::create(spec, true, false)?,
        })
    }
    pub fn spec(&self) -> &VideoSpec {
        &self.core.spec
    }
    /// Time of the last frame written.
    pub fn last(&self) -> Option<i64> {
        self.core.last_video
    }
    /// `false` when the frame was dropped: the encoder is busy or the time did not advance.
    pub fn push(&mut self, buf: &CVPixelBuffer, ns: i64) -> Result<bool> {
        autoreleasepool(|_| {
            self.core.check()?;
            if !self.core.advances(ns) || !self.core.video_ready() {
                return Ok(false);
            }
            self.core.append_video(buf, ns).map(|()| true)
        })
    }
    /// Closes the file; the last frame lasts until `end`. On an error the file stays on disk with everything up
    /// to its last fragment.
    pub fn finish(self, end: i64) -> Result<()> {
        autoreleasepool(|_| {
            let Some(last) = self.core.last_video else {
                self.core.cancel();
                return Err(backend("nenhuma imagem foi gravada"));
            };
            self.core.end_track(true)?;
            self.core.finish(end.max(last + 1))
        })
    }
    /// Removes the file.
    pub fn cancel(self) {
        autoreleasepool(|_| self.core.cancel());
    }
}
