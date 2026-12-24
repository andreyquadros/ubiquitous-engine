//! What the editor needs from the engine, behind a trait: the screens can be tested with a small stand-in, and the
//! program always runs on `Native`. Everything here blocks; the editor only calls it from worker threads.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use takeo_ai::{AiConfig, AssistantReply, ChatMessage};
use takeo_core::autoedit::AutoEditOptions;
use takeo_core::model::{ExportSettings, FaceAt, Metadata, Project, Take, TextCue};
use takeo_core::motion::MotionScene;
use takeo_core::scene::Frame;
use takeo_core::telemetry::Telemetry;
use takeo_core::time::Us;
use takeo_engine::{
    AutoOutcome, AutoRequest, CameraMoments, ExportJob, ExportProgress, Player, ProjectDir, Stage,
};
use takeo_render::{Gpu, Renderer, RendererOptions};

pub type Result<T> = anyhow::Result<T>;

/// Plays and draws. Lives on the preview thread, where it is also created.
pub trait Playback {
    fn set_project(&mut self, p: Arc<Project>);
    fn play(&mut self);
    fn pause(&mut self);
    fn playing(&self) -> bool;
    fn seek(&mut self, t: Us);
    fn position(&self) -> Us;
    fn set_size(&mut self, w: u32, h: u32);
    /// A picture that was missing has arrived.
    fn needs_repaint(&self) -> bool;
    /// What cannot be shown or heard, ready to read (a file that is gone).
    fn warnings(&self) -> Vec<String> {
        vec![]
    }
    /// The description of the picture for now, and what `Renderer::render` says of it.
    fn draw(&mut self) -> Result<(Frame, wgpu::CommandBuffer, &wgpu::Texture)>;
}
pub trait Export: Send {
    fn progress(&self) -> ExportProgress;
    fn cancel(&self);
}

pub trait Engine: Send + Sync + 'static {
    fn playback(&self, gpu: Gpu, dir: &ProjectDir, p: Arc<Project>) -> Result<Box<dyn Playback>>;
    fn waveform(&self, dir: &ProjectDir, path: &str, per_second: u32) -> Result<Vec<f32>>;
    fn save(&self, dir: &ProjectDir, p: &Project) -> Result<()>;
    fn import(&self, dir: &ProjectDir, file: &Path) -> Result<String>;
    /// A copy of a picture that stays when its project is deleted.
    fn keep(&self, file: &Path) -> Result<PathBuf>;
    fn import_video(&self, dir: &ProjectDir, file: &Path) -> Result<Take>;
    /// What was recorded next to the picture: pointer, clicks, keys.
    fn telemetry(&self, dir: &ProjectDir, path: &str) -> Result<Telemetry>;
    fn auto_edit(
        &self,
        dir: &ProjectDir,
        p: &Project,
        req: &AutoRequest,
        progress: &mut dyn FnMut(Stage, f32),
        cancel: &AtomicBool,
    ) -> Result<AutoOutcome>;
    /// Where the person's face is along a take; empty when nobody is seen.
    fn find_faces(
        &self,
        dir: &ProjectDir,
        take: &Take,
        progress: &mut dyn FnMut(f32),
        cancel: &AtomicBool,
    ) -> Result<Vec<FaceAt>>;
    /// What the automatic edit does with the camera, over the project as it is.
    fn camera_moments(
        &self,
        dir: &ProjectDir,
        p: &Project,
        options: &AutoEditOptions,
        progress: &mut dyn FnMut(f32),
        cancel: &AtomicBool,
    ) -> Result<CameraMoments>;
    fn export(
        &self,
        dir: &ProjectDir,
        p: Arc<Project>,
        s: &ExportSettings,
        out: &Path,
    ) -> Result<Box<dyn Export>>;
    fn chat(
        &self,
        cfg: AiConfig,
        p: &Project,
        history: &[ChatMessage],
        playhead: Us,
        cancel: &AtomicBool,
    ) -> Result<AssistantReply>;
    fn metadata(&self, cfg: AiConfig, p: &Project, cancel: &AtomicBool) -> Result<Metadata>;
    fn translate(
        &self,
        cfg: AiConfig,
        cues: &[TextCue],
        to: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<TextCue>>;
    fn motion(&self, cfg: AiConfig, prompt: &str, aspect: f32, cancel: &AtomicBool) -> Result<MotionScene>;
}

/// The real thing.
pub struct Native;

struct NativePlayback {
    player: Player,
    renderer: Renderer,
}
impl Playback for NativePlayback {
    fn set_project(&mut self, p: Arc<Project>) {
        self.player.set_project(p)
    }
    fn play(&mut self) {
        self.player.play()
    }
    fn pause(&mut self) {
        self.player.pause()
    }
    fn playing(&self) -> bool {
        self.player.playing()
    }
    fn seek(&mut self, t: Us) {
        self.player.seek(t)
    }
    fn position(&self) -> Us {
        self.player.position()
    }
    fn set_size(&mut self, w: u32, h: u32) {
        self.player.set_preview_size(w, h)
    }
    fn needs_repaint(&self) -> bool {
        self.player.needs_repaint() || self.renderer.needs_repaint()
    }
    fn warnings(&self) -> Vec<String> {
        self.player.warnings()
    }
    fn draw(&mut self) -> Result<(Frame, wgpu::CommandBuffer, &wgpu::Texture)> {
        let (frame, src) = self.player.frame();
        let (commands, texture) = self.renderer.render(&frame, src)?;
        Ok((frame, commands, texture))
    }
}
impl Export for ExportJob {
    fn progress(&self) -> ExportProgress {
        ExportJob::progress(self)
    }
    fn cancel(&self) {
        ExportJob::cancel(self)
    }
}

impl Engine for Native {
    fn playback(&self, gpu: Gpu, dir: &ProjectDir, p: Arc<Project>) -> Result<Box<dyn Playback>> {
        let base: PathBuf = dir.dir.clone();
        Ok(Box::new(NativePlayback {
            renderer: Renderer::new(gpu, RendererOptions { base })?,
            player: Player::new(dir.clone(), p)?,
        }))
    }
    fn waveform(&self, dir: &ProjectDir, path: &str, per_second: u32) -> Result<Vec<f32>> {
        takeo_engine::waveform(dir, path, per_second)
    }
    fn save(&self, dir: &ProjectDir, p: &Project) -> Result<()> {
        dir.save(p)
    }
    fn import(&self, dir: &ProjectDir, file: &Path) -> Result<String> {
        dir.import(file)
    }
    fn keep(&self, file: &Path) -> Result<PathBuf> {
        crate::settings::Settings::keep_picture(file)
    }
    fn import_video(&self, dir: &ProjectDir, file: &Path) -> Result<Take> {
        dir.import_video(file)
    }
    fn telemetry(&self, dir: &ProjectDir, path: &str) -> Result<Telemetry> {
        Ok(serde_json::from_slice(&std::fs::read(dir.resolve(path))?)?)
    }
    fn auto_edit(
        &self,
        dir: &ProjectDir,
        p: &Project,
        req: &AutoRequest,
        progress: &mut dyn FnMut(Stage, f32),
        cancel: &AtomicBool,
    ) -> Result<AutoOutcome> {
        takeo_engine::auto_edit(dir, p, req, progress, cancel)
    }
    fn find_faces(
        &self,
        dir: &ProjectDir,
        take: &Take,
        progress: &mut dyn FnMut(f32),
        cancel: &AtomicBool,
    ) -> Result<Vec<FaceAt>> {
        takeo_engine::find_faces(dir, take, progress, cancel)
    }
    fn camera_moments(
        &self,
        dir: &ProjectDir,
        p: &Project,
        options: &AutoEditOptions,
        progress: &mut dyn FnMut(f32),
        cancel: &AtomicBool,
    ) -> Result<CameraMoments> {
        takeo_engine::camera_moments(dir, p, options, progress, cancel)
    }
    fn export(
        &self,
        dir: &ProjectDir,
        p: Arc<Project>,
        s: &ExportSettings,
        out: &Path,
    ) -> Result<Box<dyn Export>> {
        Ok(Box::new(ExportJob::start(dir, p, s, out)?))
    }
    fn chat(
        &self,
        cfg: AiConfig,
        p: &Project,
        history: &[ChatMessage],
        playhead: Us,
        cancel: &AtomicBool,
    ) -> Result<AssistantReply> {
        Ok(takeo_ai::Ai::new(cfg).chat(p, history, playhead, cancel)?)
    }
    fn metadata(&self, cfg: AiConfig, p: &Project, cancel: &AtomicBool) -> Result<Metadata> {
        Ok(takeo_ai::Ai::new(cfg).metadata(p, cancel)?)
    }
    fn translate(
        &self,
        cfg: AiConfig,
        cues: &[TextCue],
        to: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<TextCue>> {
        Ok(takeo_ai::Ai::new(cfg).translate(cues, to, cancel)?)
    }
    fn motion(&self, cfg: AiConfig, prompt: &str, aspect: f32, cancel: &AtomicBool) -> Result<MotionScene> {
        Ok(takeo_ai::Ai::new(cfg).motion(prompt, aspect, cancel)?)
    }
}
