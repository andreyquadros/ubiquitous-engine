//! Recording: screen, camera, microphone, system audio and what the hand does.
//!
//! Each track goes to its own file, straight from the operating system to its hardware encoder. Mixing nothing
//! at this point is what makes everything editable afterwards, and keeps the recording light: no frame is ever
//! composited while the person works.

use std::path::PathBuf;
use takeo_core::geom::{Color, Rect, Vec2};
use takeo_core::ink::{BoardStyle, InkTool};
use takeo_core::model::Take;
use takeo_core::time::Us;

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("permissão necessária: {0:?}")]
    Permission(Permission),
    #[error("a janela ou o monitor escolhido não existe mais")]
    SourceGone,
    #[error("dispositivo indisponível: {0}")]
    Device(String),
    #[error("{0}")]
    Backend(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
pub type Result<T, E = CaptureError> = std::result::Result<T, E>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    Screen,
    Camera,
    Microphone,
    /// Global clicks and shortcuts (macOS: Accessibility/Input Monitoring).
    Input,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionState {
    Granted,
    Denied,
    /// Never asked.
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayInfo {
    pub id: u64,
    pub name: String,
    /// Physical pixels.
    pub width: u32,
    pub height: u32,
    /// Position and size in the global desktop, in the units of the global cursor position.
    pub bounds: Rect,
    pub scale: f32,
    pub primary: bool,
}
#[derive(Debug, Clone, PartialEq)]
pub struct WindowInfo {
    pub id: u64,
    pub title: String,
    pub app: String,
    pub bounds: Rect,
}
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Display(u64),
    Window(u64),
    /// Part of a display, 0..1 of it.
    Region {
        display: u64,
        rect: Rect,
    },
}

#[derive(Debug, Clone)]
pub struct RecordConfig {
    pub source: Source,
    pub fps: u32,
    pub camera: Option<String>,
    pub mic: Option<String>,
    pub system_audio: bool,
    /// Existing folder that receives the files; the returned `Take` refers to them by file name.
    pub dir: PathBuf,
    /// Prefix of the files (`take-1`).
    pub prefix: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordStatus {
    /// Take time: pauses do not count.
    pub elapsed: Us,
    pub paused: bool,
    /// Peak level of the last moments, 0..1.
    pub mic_level: f32,
    pub system_level: f32,
    pub frames: u64,
    pub dropped: u64,
    /// Set when the recording can no longer go on by itself (window closed, disk full); `stop` still returns
    /// what was captured.
    pub failure: Option<String>,
    /// Things that went missing without stopping the recording (camera unplugged...).
    pub warnings: Vec<String>,
}

/// Positions are in global desktop coordinates, like `DisplayInfo::bounds`.
#[derive(Debug, Clone, PartialEq)]
pub enum InkEvent {
    /// `width` is a fraction of the recorded height.
    Begin {
        tool: InkTool,
        color: Color,
        width: f32,
        at: Vec2,
    },
    /// Shapes made of two points keep only the latest one.
    Extend(Vec2),
    End,
    /// Erases the newest stroke still visible.
    Undo,
    Clear,
    /// Opens, changes or closes the whiteboard. Closing it erases what was drawn on it.
    Board(Option<BoardStyle>),
}

/// A running recording. Dropping it stops and keeps the files.
pub trait Recording: Send {
    fn pause(&mut self) -> Result<()>;
    fn resume(&mut self) -> Result<()>;
    /// "Zoom here".
    fn mark(&mut self);
    /// Drawing over the screen. The window that shows it must be excluded from the capture.
    fn draw(&mut self, e: InkEvent);
    fn status(&self) -> RecordStatus;
    fn stop(self: Box<Self>) -> Result<Take>;
}

mod common;
#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod os;
#[cfg(target_os = "windows")]
#[path = "windows/mod.rs"]
mod os;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[path = "linux.rs"]
mod os;
#[cfg(any(target_os = "macos", test))]
#[path = "macos/rules.rs"]
mod rules;

pub fn displays() -> Result<Vec<DisplayInfo>> {
    os::displays()
}
/// Visible, titled, not ours; front to back.
pub fn windows() -> Result<Vec<WindowInfo>> {
    os::windows()
}
pub fn cameras() -> Result<Vec<DeviceInfo>> {
    os::cameras()
}
pub fn microphones() -> Result<Vec<DeviceInfo>> {
    os::microphones()
}
pub fn permission(p: Permission) -> PermissionState {
    os::permission(p)
}
/// Shows the system prompt, or opens the settings page when the system no longer asks.
pub fn request_permission(p: Permission) {
    os::request_permission(p)
}
/// Blocks until the first frame arrives or fails (up to a few seconds): call it from a worker thread.
pub fn start(cfg: RecordConfig) -> Result<Box<dyn Recording>> {
    if cfg.prefix.is_empty() || cfg.prefix.contains(['/', '\\']) {
        return Err(CaptureError::Backend("nome de arquivo inválido".into()));
    }
    std::fs::create_dir_all(&cfg.dir)?;
    Ok(Box::new(os::start(cfg)?))
}
/// Take time of the first picture of the camera, for a recording in `dir` that was interrupted.
pub fn camera_offset(dir: &std::path::Path, prefix: &str) -> Option<Us> {
    common::camera_offset(dir, prefix)
}
/// Small RGBA picture of a source, for the picker: `(width, height, pixels)`.
pub fn thumbnail(source: &Source, max_side: u32) -> Result<(u32, u32, Vec<u8>)> {
    os::thumbnail(source, max_side.clamp(16, 4096))
}
