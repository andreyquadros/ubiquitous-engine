//! `AVAssetReader` to NV12 with exact seeking, and any sound to 48 kHz stereo.

use super::apple::*;
use super::pixels;
use super::writer::backend;
use crate::planes::{fit_even, place, quarter_turns, rotate};
use crate::*;
use objc2::rc::{autoreleasepool, Retained};
use objc2::AnyThread;
use objc2_av_foundation::*;
use objc2_avf_audio::*;
use objc2_core_audio_types::kAudioFormatLinearPCM;
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    kCMTimePositiveInfinity, CMAudioFormatDescriptionGetStreamBasicDescription, CMFormatDescription,
    CMSampleBuffer, CMTimeRange, CMVideoFormatDescriptionGetDimensions,
};
use objc2_core_video::CVPixelBuffer;
use objc2_foundation::NSURL;
use std::collections::VecDeque;
use std::ptr::NonNull;
use std::sync::Arc;

const RATE: i64 = 48_000;

struct Asset {
    asset: Retained<AVURLAsset>,
    video: Option<Retained<AVAssetTrack>>,
    audio: Option<Retained<AVAssetTrack>>,
    duration_ns: i64,
}
impl Asset {
    // The synchronous accessors are deprecated in favour of asynchronous ones, which only matter for remote files.
    #[allow(deprecated)]
    fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(MediaError::NotFound(path.into()));
        }
        let unsupported = || {
            let name = path.file_name().unwrap_or(path.as_os_str());
            MediaError::Unsupported(name.to_string_lossy().into_owned())
        };
        let url = NSURL::from_file_path(path).ok_or_else(unsupported)?;
        // SAFETY: the option takes a boolean number; the accessors block until the local file has been parsed
        // and return empty arrays for what is not media.
        unsafe {
            // Without it the durations and the sample cursors of some files are estimates.
            let opts = dict(&[(AVURLAssetPreferPreciseDurationAndTimingKey, boolean(true))]);
            let asset = AVURLAsset::initWithURL_options(AVURLAsset::alloc(), &url, Some(&opts));
            let video = asset.tracksWithMediaType(k(AVMediaTypeVideo)).firstObject();
            let audio = asset.tracksWithMediaType(k(AVMediaTypeAudio)).firstObject();
            if video.is_none() && audio.is_none() {
                return Err(unsupported());
            }
            let duration_ns = cm_ns(asset.duration()).unwrap_or(0).max(0);
            Ok(Self {
                asset,
                video,
                audio,
                duration_ns,
            })
        }
    }
}

fn first_format(track: &AVAssetTrack) -> Option<CFRetained<CMFormatDescription>> {
    // SAFETY: the array holds CMFormatDescriptions, a Core Foundation type the array retains; it is retained
    // again before the array goes away.
    unsafe {
        let d = track.formatDescriptions().firstObject()?;
        let p = NonNull::new(Retained::as_ptr(&d).cast_mut())?.cast::<CMFormatDescription>();
        Some(CFRetained::retain(p))
    }
}

/// Upright size, and what must be asked of the decoder to get there.
struct Geometry {
    /// Size to request, before turning. `None`: the decoder's own size is right.
    request: Option<(u32, u32)>,
    /// Upright size of the whole picture.
    width: u32,
    height: u32,
    turns: u8,
}
fn geometry(track: &AVAssetTrack, max: Option<u32>) -> Result<Geometry> {
    // SAFETY: plain property reads of a loaded track.
    let (size, t, fmt) = unsafe {
        (
            track.naturalSize(),
            track.preferredTransform(),
            first_format(track),
        )
    };
    let side = |v: f64| {
        let v = v.abs().round();
        (1.0..=32_768.0).contains(&v).then_some(v as u32)
    };
    let (Some(w), Some(h)) = (side(size.width), side(size.height)) else {
        return Err(MediaError::Unsupported("vídeo sem dimensões".into()));
    };
    // SAFETY: the description comes from a video track.
    let coded = fmt.map(|f| unsafe { CMVideoFormatDescriptionGetDimensions(&f) });
    let coded = coded.map_or((w, h), |d| (d.width.max(0) as u32, d.height.max(0) as u32));
    let want = fit_even(w, h, max);
    let turns = quarter_turns(t.a, t.b);
    let (width, height) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    Ok(Geometry {
        // Also corrects pixels that are not square: the natural size already counts them.
        request: (want != coded).then_some(want),
        width,
        height,
        turns,
    })
}

fn info(a: &Asset) -> Result<MediaInfo> {
    let mut i = MediaInfo {
        duration: (a.duration_ns + 500) / 1000,
        has_audio: a.audio.is_some(),
        ..Default::default()
    };
    if let Some(v) = &a.video {
        let g = geometry(v, None)?;
        (i.width, i.height) = (g.width, g.height);
        // SAFETY: a property read of a loaded track.
        i.fps = unsafe { v.nominalFrameRate() } as f64;
    }
    Ok(i)
}

pub fn probe(path: &Path) -> Result<MediaInfo> {
    autoreleasepool(|_| info(&Asset::open(path)?))
}

struct Reader {
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
}
impl Reader {
    fn open(asset: &AVURLAsset, track: &AVAssetTrack, settings: &Dict, start_ns: i64) -> Result<Self> {
        let failed = |r: &AVAssetReader| {
            // SAFETY: a thread-safe property.
            let e = unsafe { r.error() };
            backend(e.map_or_else(|| "a leitura do vídeo não começou".into(), |e| err_str(&e)))
        };
        // SAFETY: `track` belongs to `asset`; the settings ask for uncompressed samples of the track's own media
        // type; everything is configured before `startReading`.
        unsafe {
            let reader = AVAssetReader::initWithAsset_error(AVAssetReader::alloc(), asset)
                .map_err(|e| backend(err_str(&e)))?;
            let output = AVAssetReaderTrackOutput::initWithTrack_outputSettings(
                AVAssetReaderTrackOutput::alloc(),
                track,
                Some(settings),
            );
            output.setAlwaysCopiesSampleData(false); // the buffers are only read
            if !reader.canAddOutput(&output) {
                return Err(MediaError::Unsupported("trilha".into()));
            }
            reader.addOutput(&output);
            reader.setTimeRange(CMTimeRange {
                start: ns_cm(start_ns),
                duration: kCMTimePositiveInfinity,
            });
            if !reader.startReading() {
                return Err(failed(&reader));
            }
            Ok(Self { reader, output })
        }
    }
    /// `None` at the end.
    fn next(&self) -> Result<Option<Retained<CMSampleBuffer>>> {
        // SAFETY: the output belongs to a reader that has started.
        unsafe {
            if let Some(s) = self.output.copyNextSampleBuffer() {
                return Ok(Some(s));
            }
            if self.reader.status() == AVAssetReaderStatus::Failed {
                let e = self.reader.error();
                return Err(backend(
                    e.map_or_else(|| "a leitura do vídeo falhou".into(), |e| err_str(&e)),
                ));
            }
            Ok(None)
        }
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: no read is in progress, `&mut self` proves it.
        unsafe { self.reader.cancelReading() }
    }
}

/// A decoded picture that has not been copied yet. The pool of the decoder is finite: three are held at most.
struct Raw {
    pts_ns: i64,
    buf: CFRetained<CVPixelBuffer>,
}

pub struct Decoder {
    asset: Asset,
    track: Retained<AVAssetTrack>,
    settings: Retained<Dict>,
    info: MediaInfo,
    turns: u8,
    reader: Option<Reader>,
    /// The frame returned last, still the right answer for a seek inside its duration.
    last: Option<Raw>,
    /// Decoded and not returned yet, right after `last`.
    ahead: VecDeque<Raw>,
    eof: bool,
}
// SAFETY: one owner at a time (`&mut self`); neither AVAssetReader nor AVAssetTrack is bound to a thread.
unsafe impl Send for Decoder {}

impl Decoder {
    pub fn open(path: &Path, opts: DecodeOptions) -> Result<Self> {
        autoreleasepool(|_| {
            let asset = Asset::open(path)?;
            let Some(track) = asset.video.clone() else {
                return Err(MediaError::Unsupported("arquivo sem vídeo".into()));
            };
            // SAFETY: a property read of a loaded track.
            if !unsafe { track.isDecodable() } {
                return Err(MediaError::Unsupported(
                    "codec de vídeo sem decodificador neste Mac".into(),
                ));
            }
            let info = info(&asset)?;
            let g = geometry(&track, opts.max_size)?;
            let mut d = Self {
                asset,
                track,
                settings: pixel_buffer_attrs(g.request),
                info,
                turns: g.turns,
                reader: None,
                last: None,
                ahead: VecDeque::new(),
                eof: false,
            };
            // Decoding the first frame now makes an unreadable file fail here, where the caller can still
            // choose another backend.
            if !d.start_at(0)? {
                return Err(MediaError::Unsupported("vídeo sem nenhum quadro".into()));
            }
            Ok(d)
        })
    }

    /// Opens a reader at `ns` and decodes one frame. `false` when there is none from there on.
    fn start_at(&mut self, ns: i64) -> Result<bool> {
        self.last = None;
        self.ahead.clear();
        self.reader = None; // first of all, to give the hardware session back
        self.eof = false;
        self.reader = Some(Reader::open(&self.asset.asset, &self.track, &self.settings, ns)?);
        match self.pull()? {
            Some(f) => {
                self.ahead.push_back(f);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    fn pull(&mut self) -> Result<Option<Raw>> {
        let Some(r) = self.reader.as_ref().filter(|_| !self.eof) else {
            return Ok(None);
        };
        autoreleasepool(|_| {
            while let Some(s) = r.next()? {
                // SAFETY: getters of a live sample buffer.
                let (img, pts) = unsafe { (s.image_buffer(), cm_ns(s.presentation_time_stamp())) };
                // Buffers that only carry markers have no picture.
                if let (Some(buf), Some(pts_ns)) = (img, pts) {
                    return Ok(Some(Raw { pts_ns, buf }));
                }
            }
            self.eof = true;
            Ok(None)
        })
    }

    /// Drops frames until the first one in `ahead` is the one on screen at `t`.
    fn advance(&mut self, t: i64) -> Result<()> {
        loop {
            if self.ahead.len() < 2 {
                match self.pull()? {
                    Some(f) => self.ahead.push_back(f),
                    None => return Ok(()),
                }
            }
            if self.ahead.get(1).is_none_or(|n| n.pts_ns > t) {
                return Ok(());
            }
            self.ahead.pop_front();
        }
    }

    /// Start of the frame on screen at `t`, read from the index of the file. A screen recording holds a still
    /// picture for as long as nothing moves, so it may be far behind `t`.
    fn frame_start(&self, t: i64) -> Option<i64> {
        // SAFETY: the cursor is used here only, on one thread.
        unsafe {
            if !self.track.canProvideSampleCursors() {
                return None;
            }
            let c = self.track.makeSampleCursorWithPresentationTimeStamp(ns_cm(t))?;
            cm_ns(c.presentationTimeStamp())
        }
    }

    fn seek_ns(&mut self, t: i64) -> Result<()> {
        let mut known: VecDeque<Raw> = self.last.take().into_iter().chain(self.ahead.drain(..)).collect();
        // Decoding up to a second ahead costs less than opening a new reader.
        let near = known.front().is_some_and(|f| f.pts_ns <= t)
            && (self.eof || known.back().is_some_and(|b| t < b.pts_ns + NS));
        if near {
            std::mem::swap(&mut self.ahead, &mut known);
            return self.advance(t);
        }
        drop(known);
        let t = t.min(self.asset.duration_ns);
        // The index speaks the time of the media and the reader that of the file. They differ by the delay of
        // reordered frames, hence the margin; and by an edit of any size, hence the attempts further back. The
        // reader starts decoding at a key frame anyway, and the frames in excess are never copied.
        let from = self.frame_start(t).unwrap_or(t).min(t) - NS / 10;
        for back in [0, NS, 10 * NS, 60 * NS, i64::MAX] {
            let start = from.saturating_sub(back).max(0);
            let found = self.start_at(start)?;
            if start == 0 || (found && self.ahead.front().is_some_and(|f| f.pts_ns <= t)) {
                return self.advance(t);
            }
        }
        Ok(())
    }
}

impl VideoDecoder for Decoder {
    fn info(&self) -> &MediaInfo {
        &self.info
    }
    fn seek(&mut self, t: Us) -> Result<()> {
        // The end of the microsecond: 16666.7 us are stored as 16667, and asking for that must find the frame.
        let ns = t.max(0).saturating_mul(1000).saturating_add(500);
        autoreleasepool(|_| self.seek_ns(ns))
    }
    fn next_frame(&mut self) -> Result<Option<Arc<Nv12Frame>>> {
        let raw = match self.ahead.pop_front() {
            Some(r) => Some(r),
            None => self.pull()?,
        };
        let Some(raw) = raw else {
            return Ok(None);
        };
        let pts = (raw.pts_ns + 500).div_euclid(1000);
        let source_height = if self.turns % 2 == 1 {
            self.info.width
        } else {
            self.info.height
        };
        let f = rotate(pixels::to_frame(&raw.buf, pts, source_height)?, self.turns);
        self.last = Some(raw);
        Ok(Some(Arc::new(f)))
    }
}

pub fn decode_audio(path: &Path) -> Result<Vec<f32>> {
    autoreleasepool(|_| {
        let a = Asset::open(path)?;
        let Some(track) = &a.audio else {
            return Err(MediaError::Unsupported("arquivo sem áudio".into()));
        };
        let total = (a.duration_ns as i128 * RATE as i128 / NS as i128) as i64;
        if total > 12 * 3600 * RATE {
            return Err(MediaError::Unsupported("áudio com mais de 12 horas".into()));
        }
        // SAFETY: the description comes from an audio track; the pointer lives as long as the description.
        let source_channels = first_format(track).and_then(|f| unsafe {
            CMAudioFormatDescriptionGetStreamBasicDescription(&f)
                .as_ref()
                .map(|d| d.mChannelsPerFrame)
        });
        // One channel is asked as one and doubled here: whether the system's converter fills the right side of
        // a mono source is not documented.
        let ch = if source_channels == Some(1) { 1usize } else { 2 };
        // SAFETY: constants of AVFoundation.
        let settings = unsafe {
            dict(&[
                (k(AVFormatIDKey), num(kAudioFormatLinearPCM)),
                (k(AVSampleRateKey), num(RATE as u32)),
                (k(AVNumberOfChannelsKey), num(ch as u32)),
                (k(AVLinearPCMBitDepthKey), num(32u32)),
                (k(AVLinearPCMIsFloatKey), boolean(true)),
                (k(AVLinearPCMIsBigEndianKey), boolean(false)),
                (k(AVLinearPCMIsNonInterleaved), boolean(false)),
            ])
        };
        let r = Reader::open(&a.asset, track, &settings, 0)?;
        // A second of tolerance: some containers round their duration down.
        let limit = (total + RATE) as usize * 2;
        let mut out: Vec<f32> = Vec::with_capacity((total as usize + 4096) * 2);
        let mut tmp: Vec<f32> = vec![];
        while out.len() < limit {
            let more = autoreleasepool(|_| -> Result<bool> {
                let Some(s) = r.next()? else {
                    return Ok(false);
                };
                // SAFETY: getters of a live sample buffer; the copy is bounded by the length it reports, which
                // is also the length of `tmp`.
                unsafe {
                    let (Some(b), Some(pts)) = (s.data_buffer(), cm_ns(s.presentation_time_stamp())) else {
                        return Ok(true);
                    };
                    tmp.resize(b.data_length() / 4, 0.0);
                    if tmp.is_empty() {
                        return Ok(true);
                    }
                    let to = NonNull::from(&mut tmp[..]).cast();
                    let e = b.copy_data_bytes(0, tmp.len() * 4, to);
                    if e != 0 {
                        return Err(backend(format!("CMBlockBufferCopyDataBytes: {e}")));
                    }
                    let at = (pts as i128 * RATE as i128 / NS as i128) as i64;
                    let (silence, skip) = place((out.len() / 2) as i64, at, tmp.len() / ch);
                    let to = out.len().saturating_add(silence.saturating_mul(2)).min(limit);
                    out.resize(to, 0.0);
                    if ch == 1 {
                        out.extend(tmp[skip..].iter().flat_map(|v| [*v, *v]));
                    } else {
                        out.extend_from_slice(&tmp[skip * 2..]);
                    }
                }
                Ok(true)
            })?;
            if !more {
                break;
            }
        }
        out.truncate(limit);
        Ok(out)
    })
}
