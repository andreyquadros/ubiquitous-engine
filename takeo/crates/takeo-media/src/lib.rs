//! Reading and writing video and audio files.
//!
//! Every operating system decodes and encodes with its own hardware codecs (`macos`, `windows`), so the
//! installer carries no codec and no GPL code. `ffmpeg` is a fallback that runs the command-line tool if the
//! machine has one; it is also what Linux (development and CI) uses.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use takeo_core::time::Us;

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
mod os;
#[cfg(any(target_os = "macos", test))]
#[path = "macos/planes.rs"]
mod planes;

/// Reads duration, size and tracks without decoding.
pub fn probe(_path: &Path) -> Result<MediaInfo> {
    todo!()
}
/// Opens with the native backend, falling back to ffmpeg.
pub fn open_video(_path: &Path, _opts: DecodeOptions) -> Result<Box<dyn VideoDecoder>> {
    todo!()
}
pub fn create_encoder(_cfg: &EncoderConfig) -> Result<Box<dyn Encoder>> {
    todo!()
}
