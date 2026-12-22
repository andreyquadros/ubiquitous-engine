//! The shell: which screen is showing, what they share, and opening and closing projects.

use crate::editor::Editor;
use crate::recorder::Recorder;
use crate::settings::Settings;
use egui_wgpu::RenderState;
use std::path::PathBuf;
use takeo_ai::AiConfig;
use takeo_core::model::Project;
use takeo_engine::{AutoRequest, ProjectDir, Transcriber};

/// What every screen may use.
pub struct Shell {
    pub settings: Settings,
    pub gpu: RenderState,
    /// Keys read from the system's store, kept only in memory.
    pub keys: std::collections::HashMap<takeo_ai::Provider, String>,
}
impl Shell {
    /// The AI settings with their key; `None` when it is off or has no key.
    pub fn ai(&self) -> Option<AiConfig> {
        let a = &self.settings.ai;
        let key = self.keys.get(&a.provider).cloned().unwrap_or_default();
        let ready = !key.is_empty() || a.provider == takeo_ai::Provider::Compatible;
        (a.enabled && ready).then(|| AiConfig {
            provider: a.provider,
            model: a.model.clone(),
            base_url: a.base_url.clone(),
            key,
        })
    }
    /// The one-click edit as configured.
    pub fn auto_request(&self) -> AutoRequest {
        use crate::settings::SpeechMode;
        let s = &self.settings;
        let models = takeo_speech::models();
        let local = s
            .speech
            .model
            .clone()
            .or_else(|| models.iter().find(|m| m.recommended).map(|m| m.id.to_string()));
        AutoRequest {
            options: s.auto.clone(),
            transcriber: match s.speech.mode {
                SpeechMode::Off => Transcriber::Off,
                SpeechMode::Local => local.map_or(Transcriber::Off, Transcriber::Local),
                SpeechMode::Cloud => self.ai().map_or(Transcriber::Off, Transcriber::Cloud),
            },
            lang: s.speech.lang.clone(),
            ai: self.ai().map(|c| (c, Default::default())),
            models_dir: Settings::models_dir(),
        }
    }
}

/// Where a screen asks to go next.
pub enum Go {
    Home,
    /// Opens the recorder; with a project, the new take is added to its end.
    Record(Option<ProjectDir>),
    /// The settings, at the section of the assistant.
    Settings,
    /// Opens a project folder or a video file.
    Open(PathBuf),
    /// A take has just been recorded: open it and, with `auto`, edit it by itself.
    Edit {
        dir: ProjectDir,
        project: Box<Project>,
        auto: bool,
    },
}

pub struct App {
    pub shell: Shell,
    pub editor: Option<Editor>,
    pub recorder: Option<Recorder>,
}
