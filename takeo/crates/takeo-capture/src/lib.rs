//! Recording: screen, camera, microphone, system audio and what the hand does.
//!
//! Each track goes to its own file, straight from the operating system to its hardware encoder. Mixing nothing
//! at this point is what makes everything editable afterwards, and keeps the recording light: no frame is ever
//! composited while the person works.

use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use takeo_core::geom::{Color, Rect, Vec2};
use takeo_core::ink::{BoardStyle, InkTool};
use takeo_core::model::Take;
use takeo_core::time::{TimeRange, Us};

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
    /// With its sound off, whether the computer is heard all the same, and nothing of it kept, to tell that it plays
    /// something (`Missing::Playing`).
    pub mind_system: bool,
    /// Existing folder that receives the files; the returned `Take` refers to them by file name.
    pub dir: PathBuf,
    /// Prefix of the files (`take-1`).
    pub prefix: String,
    /// Receives the camera's pictures while it records, so that the person sees themselves: many cameras cannot be
    /// opened a second time just for that. Also of a camera that is turned on later.
    pub view: Option<CameraView>,
}

/// One picture of the camera, to be shown and not kept.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraPicture {
    pub width: u32,
    pub height: u32,
    /// Opaque, not mirrored.
    pub rgba: Vec<u8>,
    /// Grows with every picture.
    pub number: u64,
}
/// Where a camera leaves its newest picture. A clone is another handle to the same place: the interface keeps one, and
/// the preview and then the recording receive one each, so the last picture stays while the camera changes hands.
#[derive(Clone, Default)]
pub struct CameraView(Arc<Mutex<Newest>>);
#[derive(Default)]
struct Newest {
    picture: Option<Arc<CameraPicture>>,
    /// Goes on after `clear`: whoever draws a picture tells by it whether that is a new one.
    number: u64,
}
impl CameraView {
    pub fn latest(&self) -> Option<Arc<CameraPicture>> {
        self.0.lock().picture.clone()
    }
    pub fn clear(&self) {
        self.0.lock().picture = None;
    }
    /// `rgba` has `width * height * 4` bytes; anything else is ignored.
    pub fn show(&self, width: u32, height: u32, rgba: Vec<u8>) {
        if rgba.is_empty() || rgba.len() != width as usize * height as usize * 4 {
            return;
        }
        let mut now = self.0.lock();
        now.number += 1;
        now.picture = Some(Arc::new(CameraPicture {
            width,
            height,
            rgba,
            number: now.number,
        }));
    }
}
impl std::fmt::Debug for CameraView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CameraView")
    }
}
/// The sound of the computer, heard and not kept. Dropping it stops listening.
pub trait Level: Send {
    /// Peak of the last moments, 0..1.
    fn level(&self) -> f32;
}

/// What there is besides the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Parts {
    pub camera: bool,
    pub mic: bool,
    pub system: bool,
}
/// Something that was left out, to be recorded from now on. Devices by their id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Extra {
    Camera(String),
    Mic(String),
    System,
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
    /// What is being recorded now. A device that was unplugged is still there: it is waited for.
    pub parts: Parts,
    /// What the video is losing now, and the person probably does not know. Nothing during a pause. It is found out by
    /// looking: read the status some times a second.
    pub missing: Vec<Missing>,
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
    /// Records this too, from now on. Does not wait for the device: `RecordStatus` says when it is there (`parts`), or
    /// why it is not (`warnings` gets one more, also when the same thing fails again). Without the permission it is
    /// `Err(Permission)` at once, for the interface to ask for it.
    ///
    /// Nothing happens when there is already one of the kind, or one on its way. Another microphone is the exception: it
    /// takes the place of the one that is on, in the same track, because the usual reason for `Missing::Muted` and
    /// `Missing::NoVoice` is that the wrong one was chosen. The one before goes on until the new one works, and stays if
    /// it does not.
    fn add(&mut self, what: Extra) -> Result<()>;
    fn status(&self) -> RecordStatus;
    fn stop(self: Box<Self>) -> Result<Take>;
}

mod common;
pub mod watch;
pub use watch::Missing;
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
/// Opens a camera only to be seen, and leaves its pictures in `view` until the result is dropped, which releases the
/// camera (up to a few seconds). Blocks until the first picture or a failure: call both from a worker thread. A camera
/// that is unplugged leaves the view empty, and fills it again when it is back. The last picture stays after the drop.
pub fn preview_camera(id: &str, view: CameraView) -> Result<Box<dyn Send>> {
    // A picture that is still there would be of a camera that films no more.
    os::preview_camera(id, view.clone()).inspect_err(|_| view.clear())
}
/// Listens to what the computer is playing. Blocks for a moment: call it from a worker thread.
pub fn listen_system() -> Result<Box<dyn Level>> {
    os::listen_system()
}
/// Blocks until the first frame arrives or fails (up to a few seconds): call it from a worker thread.
pub fn start(mut cfg: RecordConfig) -> Result<Box<dyn Recording>> {
    if cfg.prefix.is_empty() || cfg.prefix.contains(['/', '\\']) {
        return Err(CaptureError::Backend("nome de arquivo inválido".into()));
    }
    std::fs::create_dir_all(&cfg.dir)?;
    // Also when nobody looks at it: that is how a covered camera is noticed.
    cfg.view.get_or_insert_default();
    Ok(Box::new(os::start(cfg)?))
}
/// What the files of a take do not say, in take time.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Starts {
    /// Where each file begins, when it is not the beginning of the take.
    pub camera: Option<Us>,
    pub mic: Option<Us>,
    pub system: Option<Us>,
    /// When the camera sent nothing. The last one may go on beyond the end of the take.
    pub camera_gaps: Vec<TimeRange>,
}
/// Of a recording in `dir` that was interrupted, or did not get into its project, and has no `Take` to say it.
pub fn starts(dir: &std::path::Path, prefix: &str) -> Starts {
    common::starts(dir, prefix)
}
/// The take is in a project that was saved.
pub fn forget_starts(dir: &std::path::Path, prefix: &str) {
    common::forget_starts(dir, prefix);
}
/// The windows of this program stay out of every capture while it records. Not in a rehearsal that takes pictures of the
/// display to see whether they are there.
static SEEN: AtomicBool = AtomicBool::new(false);
pub fn let_others_see() {
    SEEN.store(true, Relaxed);
}
pub fn others_see() -> bool {
    SEEN.load(Relaxed)
}
/// Small RGBA picture of a source, for the picker: `(width, height, pixels)`.
pub fn thumbnail(source: &Source, max_side: u32) -> Result<(u32, u32, Vec<u8>)> {
    os::thumbnail(source, max_side.clamp(16, 4096))
}
