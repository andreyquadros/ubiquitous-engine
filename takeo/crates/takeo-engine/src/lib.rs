//! Puts the pieces together, without an interface: project folders, the preview player, the export and the
//! one-click "record, and the video comes out finished" pipeline. The app and the CLI are thin layers over it.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use takeo_ai::{AiConfig, DirectorOptions};
use takeo_core::autoedit::{AutoEditOptions, AutoEditReport};
use takeo_core::model::{ExportSettings, Project, Take};
use takeo_core::time::Us;

pub type Result<T> = anyhow::Result<T>;

// ------------------------------------------------------------------------------------ project folder

/// `Name.takeo/`. Saving writes to a temporary file and renames, so a crash never leaves half a project.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectDir {
    pub dir: PathBuf,
}
impl ProjectDir {
    /// Creates `parent/<name>.takeo`, adding a number if it exists.
    pub fn create(_parent: &Path, _name: &str) -> Result<Self> {
        todo!()
    }
    /// Accepts the folder or its `project.json`. Repairs what it can and explains what is missing.
    pub fn open(_path: &Path) -> Result<(Self, Project)> {
        todo!()
    }
    pub fn save(&self, _p: &Project) -> Result<()> {
        todo!()
    }
    pub fn resolve(&self, path: &str) -> PathBuf {
        self.dir.join(path)
    }
    /// Copies a file into the project and returns its relative path.
    pub fn import(&self, _file: &Path) -> Result<String> {
        todo!()
    }
    /// Imports an existing video as a take.
    pub fn import_video(&self, _file: &Path) -> Result<Take> {
        todo!()
    }
}

// ------------------------------------------------------------------------------------------ pipeline

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Transcriber {
    #[default]
    Off,
    /// Model id of `takeo-speech`.
    Local(String),
    /// OpenAI or Groq, with the key in the config.
    Cloud(AiConfig),
}
#[derive(Debug, Clone, Default)]
pub struct AutoRequest {
    pub options: AutoEditOptions,
    pub transcriber: Transcriber,
    pub lang: Option<String>,
    /// `None` skips the AI director; the video still comes out edited.
    pub ai: Option<(AiConfig, DirectorOptions)>,
    pub models_dir: PathBuf,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Analyzing,
    Transcribing,
    Editing,
    Directing,
}
#[derive(Debug, Clone, PartialEq)]
pub struct AutoOutcome {
    pub project: Project,
    pub report: AutoEditReport,
    /// Steps that failed without stopping the others (no key, no connection...), ready to show.
    pub warnings: Vec<String>,
}
/// Transcribes, edits and (with a key) directs. Never fails because of the AI or the transcription: those
/// become warnings.
pub fn auto_edit(
    _dir: &ProjectDir,
    _p: &Project,
    _req: &AutoRequest,
    _progress: &mut dyn FnMut(Stage, f32),
    _cancel: &AtomicBool,
) -> Result<AutoOutcome> {
    todo!()
}

// -------------------------------------------------------------------------------------------- export

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExportProgress {
    pub frames: u64,
    pub total: u64,
    /// Frames per second of the export itself.
    pub speed: f32,
    pub encoder: String,
    /// `Some` when it ended.
    pub done: Option<std::result::Result<PathBuf, String>>,
}
/// Decoding, compositing, audio and encoding run on their own threads. Dropping the handle cancels.
pub struct ExportJob {
    _p: (),
}
impl ExportJob {
    pub fn start(_dir: &ProjectDir, _p: Arc<Project>, _s: &ExportSettings, _out: &Path) -> Result<Self> {
        todo!()
    }
    pub fn progress(&self) -> ExportProgress {
        todo!()
    }
    pub fn cancel(&self) {}
    /// Waits for the end.
    pub fn wait(self) -> Result<PathBuf> {
        todo!()
    }
}

// ------------------------------------------------------------------------------------------- preview

/// Plays a project in real time: decodes ahead on its own threads, plays the mixed sound and answers "which
/// frame now?" without ever blocking the interface.
pub struct Player {
    _p: (),
}
impl Player {
    pub fn new(_dir: ProjectDir, _p: Arc<Project>) -> Result<Self> {
        todo!()
    }
    /// After an edit. Keeps the position and whatever was already decoded.
    pub fn set_project(&mut self, _p: Arc<Project>) {}
    pub fn play(&mut self) {}
    pub fn pause(&mut self) {}
    pub fn playing(&self) -> bool {
        false
    }
    pub fn seek(&mut self, _t: Us) {}
    /// Current timeline time; the sound card is the master clock while playing.
    pub fn position(&self) -> Us {
        0
    }
    pub fn duration(&self) -> Us {
        0
    }
    /// Longest side of the preview, so decoding is no larger than what is shown.
    pub fn set_preview_size(&mut self, _w: u32, _h: u32) {}
    /// The picture for now, and where its video frames are (the newest decoded one when the exact one is late).
    pub fn frame(&mut self) -> (takeo_core::scene::Frame, &mut dyn takeo_render::FrameSource) {
        todo!()
    }
    /// True when a frame that was missing has arrived and the picture must be drawn again.
    pub fn needs_repaint(&self) -> bool {
        false
    }
}

/// Peaks 0..1 of an audio file, `per_second` values per second, for the timeline. Cached in the project folder.
pub fn waveform(_dir: &ProjectDir, _path: &str, _per_second: u32) -> Result<Vec<f32>> {
    todo!()
}
