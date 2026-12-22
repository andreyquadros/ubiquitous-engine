//! Reading and writing video and audio files.
//!
//! Every operating system decodes and encodes with its own hardware codecs (`macos`, `windows`), so the
//! installer carries no codec and no GPL code. `ffmpeg` is a fallback that runs the command-line tool if the
//! machine has one; it is also what Linux (development and CI) uses.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use takeo_core::time::Us;

pub mod audio;
pub mod beds;
pub mod convert;
pub mod dsp;
pub mod ffmpeg;
pub mod gif;
pub mod mixer;
pub mod resample;
pub mod stretch;
pub mod synth;
mod wav;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("arquivo não encontrado: {0}")]
    NotFound(PathBuf),
    #[error("formato não suportado: {0}")]
    Unsupported(String),
    #[error("nenhum codec disponível: {0}")]
    NoBackend(String),
    #[error("cancelado")]
    Cancelled,
    #[error("{0}")]
    Backend(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
pub type Result<T, E = MediaError> = std::result::Result<T, E>;

/// 8-bit 4:2:0 with interleaved chroma, the native format of every hardware codec.
#[derive(Debug, Clone)]
pub struct Nv12Frame {
    pub width: u32,
    pub height: u32,
    /// Presentation time in the file.
    pub pts: Us,
    pub y: Vec<u8>,
    pub y_stride: u32,
    pub uv: Vec<u8>,
    pub uv_stride: u32,
    pub color: ColorSpace,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ColorSpace {
    pub matrix: Matrix,
    pub full_range: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Matrix {
    #[default]
    Bt709,
    Bt601,
    Bt2020,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaInfo {
    pub duration: Us,
    /// Zero for audio-only files. Rotation metadata is already applied.
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
}

/// One open video file. Implementations live on one thread and are asked for frames mostly in order.
pub trait VideoDecoder: Send {
    fn info(&self) -> &MediaInfo;
    /// Repositions so that the next `next_frame` returns the frame on screen at `t` (or the nearest one before).
    fn seek(&mut self, t: Us) -> Result<()>;
    /// `None` at the end of the file.
    fn next_frame(&mut self) -> Result<Option<Arc<Nv12Frame>>>;
}

/// Decoding below the file's size saves most of the work in a small preview.
#[derive(Debug, Clone, Copy, Default)]
pub struct DecodeOptions {
    /// Longest side wanted, a hint: a backend may ignore it.
    pub max_size: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    Hevc,
}
#[derive(Debug, Clone)]
pub struct EncoderConfig {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: VideoCodec,
    /// Bits per second.
    pub bitrate: u32,
    /// Adds a stereo 48 kHz AAC track.
    pub audio: bool,
}
/// Writes one MP4 (moov at the front). Video is BT.709 limited range.
pub trait Encoder: Send {
    fn push_video(&mut self, frame: &Nv12Frame) -> Result<()>;
    /// Interleaved stereo f32 at 48 kHz, contiguous from time 0. Callers interleave audio and video in
    /// chunks of at most about one second.
    fn push_audio(&mut self, samples: &[f32]) -> Result<()>;
    /// Blocks until the file is complete. Dropping without calling it removes the partial file.
    fn finish(self: Box<Self>) -> Result<()>;
    /// For the log and the export dialog: `VideoToolbox`, `Media Foundation (hardware)`, `ffmpeg libx264`...
    fn name(&self) -> String;
}

#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod os;
/// Shared with the recorder of `takeo-capture`; not part of the portable interface.
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub use os::apple;
#[cfg(target_os = "windows")]
#[path = "windows/mod.rs"]
#[doc(hidden)]
pub mod os;
#[cfg(any(target_os = "macos", test))]
#[path = "macos/planes.rs"]
mod planes;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod os {
    use crate::*;
    fn none<T>() -> Result<T> {
        Err(MediaError::NoBackend("nativo".into()))
    }
    pub fn probe(_: &Path) -> Result<MediaInfo> {
        none()
    }
    pub fn open_video(_: &Path, _: DecodeOptions) -> Result<Box<dyn VideoDecoder>> {
        none()
    }
    pub fn create_encoder(_: &EncoderConfig) -> Result<Box<dyn Encoder>> {
        none()
    }
    pub fn decode_audio(_: &Path) -> Result<Vec<f32>> {
        none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Auto,
    Native,
    Ffmpeg,
}
/// `TAKEO_MEDIA=ffmpeg|native` pins one backend, to test it or to work around a broken driver.
fn choice() -> Choice {
    match std::env::var("TAKEO_MEDIA").as_deref() {
        Ok("ffmpeg") => Choice::Ffmpeg,
        Ok("native") => Choice::Native,
        _ => Choice::Auto,
    }
}
fn dispatch<T>(
    choice: Choice,
    what: &str,
    native: impl FnOnce() -> Result<T>,
    ffmpeg: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let first = match choice {
        Choice::Ffmpeg => return ffmpeg(),
        Choice::Native => return native(),
        Choice::Auto => match native() {
            Err(e) if !matches!(e, MediaError::Cancelled | MediaError::NotFound(_)) => e,
            done => return done,
        },
    };
    if !matches!(first, MediaError::NoBackend(_)) {
        tracing::warn!(what, error = %first, "native backend failed, trying ffmpeg");
    }
    match ffmpeg() {
        // The system's own reason says more than "ffmpeg is not installed".
        Err(MediaError::NoBackend(_)) if !matches!(first, MediaError::NoBackend(_)) => Err(first),
        r => r,
    }
}
fn must_exist(path: &Path) -> Result<()> {
    if path.is_file() {
        Ok(())
    } else {
        Err(MediaError::NotFound(path.into()))
    }
}
pub(crate) fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(MediaError::Cancelled)
    } else {
        Ok(())
    }
}

/// Reads duration, size and tracks without decoding.
pub fn probe(path: &Path) -> Result<MediaInfo> {
    must_exist(path)?;
    // Our own recordings are WAV, and one that ends in a crash has a header only our reader understands.
    if let Ok(w) = wav::Wav::open(path) {
        return Ok(MediaInfo {
            duration: (w.frames() as i128 * 1_000_000 / w.rate().max(1) as i128) as Us,
            has_audio: true,
            ..Default::default()
        });
    }
    match dispatch(choice(), "probe", || os::probe(path), || ffmpeg::probe(path)) {
        Err(e) => audio::probe(path).ok_or(e),
        ok => ok,
    }
}
/// Opens with the native backend, falling back to ffmpeg.
pub fn open_video(path: &Path, opts: DecodeOptions) -> Result<Box<dyn VideoDecoder>> {
    must_exist(path)?;
    dispatch(
        choice(),
        "open_video",
        || os::open_video(path, opts),
        || ffmpeg::open_video(path, opts),
    )
}
pub fn create_encoder(cfg: &EncoderConfig) -> Result<Box<dyn Encoder>> {
    if cfg.width < 2 || cfg.height < 2 || !cfg.width.is_multiple_of(2) || !cfg.height.is_multiple_of(2) {
        return Err(MediaError::Unsupported(format!(
            "tamanho de vídeo {}x{} (precisa ser par)",
            cfg.width, cfg.height
        )));
    }
    if cfg.width > 16384 || cfg.height > 16384 || cfg.fps == 0 || cfg.fps > 480 || cfg.bitrate == 0 {
        return Err(MediaError::Unsupported(format!(
            "vídeo de {}x{} a {} quadros/s e {} bit/s",
            cfg.width, cfg.height, cfg.fps, cfg.bitrate
        )));
    }
    if let Some(dir) = cfg.path.parent().filter(|d| !d.as_os_str().is_empty()) {
        if !dir.is_dir() {
            return Err(MediaError::NotFound(dir.into()));
        }
    }
    dispatch(
        choice(),
        "create_encoder",
        || os::create_encoder(cfg),
        || ffmpeg::create_encoder(cfg),
    )
}
/// Interleaved stereo f32 at 48 kHz of the file's (first) audio track, whole. Starts at the file's time 0.
/// For anything long use `audio::open`, which does not keep it in memory.
pub fn decode_audio(path: &Path) -> Result<Vec<f32>> {
    must_exist(path)?;
    dispatch(
        choice(),
        "decode_audio",
        || os::decode_audio(path),
        || {
            let mut all = vec![];
            ffmpeg::decode_audio_to(path, &AtomicBool::new(false), &mut |s| {
                all.extend_from_slice(s);
                Ok(())
            })?;
            Ok(all)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fail<T>(e: fn(String) -> MediaError) -> impl FnOnce() -> Result<T> {
        move || Err(e("x".into()))
    }
    #[test]
    fn fallback_order_and_which_error_is_shown() {
        assert_eq!(dispatch(Choice::Auto, "", || Ok(1), || Ok(2)).unwrap(), 1);
        assert_eq!(
            dispatch(Choice::Auto, "", fail(MediaError::Backend), || Ok(2)).unwrap(),
            2
        );
        assert_eq!(dispatch(Choice::Ffmpeg, "", || Ok(1), || Ok(2)).unwrap(), 2);
        assert!(dispatch(Choice::Native, "", fail(MediaError::Backend), || Ok(2)).is_err());
        let e = dispatch::<()>(
            Choice::Auto,
            "",
            fail(MediaError::Unsupported),
            fail(MediaError::NoBackend),
        );
        assert!(matches!(e, Err(MediaError::Unsupported(_))));
        let e = dispatch(Choice::Auto, "", || Err(MediaError::Cancelled), || Ok(2));
        assert!(matches!(e, Err(MediaError::Cancelled)));
    }
    #[test]
    fn missing_files_are_said_to_be_missing() {
        let p = Path::new("/nao/existe.mp4");
        assert!(matches!(probe(p), Err(MediaError::NotFound(_))));
        assert!(matches!(
            open_video(p, Default::default()),
            Err(MediaError::NotFound(_))
        ));
        assert!(matches!(decode_audio(p), Err(MediaError::NotFound(_))));
        assert!(matches!(
            audio::open(p, None, &AtomicBool::new(false)),
            Err(MediaError::NotFound(_))
        ));
    }
    #[test]
    fn hostile_encoder_settings_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = |w, h, fps, bitrate| EncoderConfig {
            path: dir.path().join("a.mp4"),
            width: w,
            height: h,
            fps,
            codec: VideoCodec::H264,
            bitrate,
            audio: false,
        };
        for c in [
            cfg(0, 100, 30, 1000),
            cfg(101, 100, 30, 1000),
            cfg(100, 100, 0, 1000),
            cfg(1 << 20, 100, 30, 1000),
            cfg(100, 100, 30, 0),
        ] {
            assert!(matches!(create_encoder(&c), Err(MediaError::Unsupported(_))));
        }
    }
}
