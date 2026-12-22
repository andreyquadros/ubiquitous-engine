//! What the person prefers, in a JSON file of the user's configuration folder. API keys are not here: `secrets`.

use crate::i18n::Lang;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use takeo_core::autoedit::AutoEditOptions;
use takeo_core::model::{BrandKit, ExportSettings};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `None` follows the system.
    pub lang: Option<Lang>,
    /// Where new projects go.
    pub projects: PathBuf,
    /// Newest first.
    pub recent: Vec<PathBuf>,
    pub onboarded: bool,
    pub record: RecordPrefs,
    /// The automatic edit that runs when a recording ends.
    pub auto: AutoEditOptions,
    pub speech: SpeechPrefs,
    pub ai: AiPrefs,
    /// Applied to new projects.
    pub brand: BrandKit,
    pub export: ExportSettings,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: None,
            projects: dirs::video_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_default()
                .join("Takeo"),
            recent: vec![],
            onboarded: false,
            record: RecordPrefs::default(),
            auto: AutoEditOptions::default(),
            speech: SpeechPrefs::default(),
            ai: AiPrefs::default(),
            brand: BrandKit::default(),
            export: ExportSettings::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordPrefs {
    pub fps: u32,
    pub camera: Option<String>,
    pub mic: Option<String>,
    pub mic_on: bool,
    pub camera_on: bool,
    pub system_audio: bool,
    /// Seconds.
    pub countdown: u32,
}
impl Default for RecordPrefs {
    fn default() -> Self {
        Self {
            fps: 60,
            camera: None,
            mic: None,
            mic_on: true,
            camera_on: false,
            system_audio: true,
            countdown: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechMode {
    Off,
    /// On this computer.
    #[default]
    Local,
    /// Sends the voice to the AI provider: only when the person chooses it.
    Cloud,
}
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeechPrefs {
    pub mode: SpeechMode,
    /// Id in `takeo_speech::models`; `None` is the recommended one.
    pub model: Option<String>,
    /// `None` detects the language.
    pub lang: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AiPrefs {
    pub enabled: bool,
    pub provider: takeo_ai::Provider,
    /// Empty uses the provider's default.
    pub model: String,
    /// Only for the compatible provider.
    pub base_url: String,
}

impl Settings {
    fn file() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("Takeo").join("settings.json"))
    }
    /// A damaged file is set aside instead of being overwritten in silence.
    pub fn load() -> Self {
        let Some(f) = Self::file() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(&f) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            tracing::warn!("settings: {e}");
            let _ = std::fs::rename(&f, f.with_extension("damaged.json"));
            Self::default()
        })
    }
    pub fn save(&self) -> anyhow::Result<()> {
        let f = Self::file().ok_or_else(|| anyhow::anyhow!("sem pasta de configuração"))?;
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = f.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        Ok(std::fs::rename(&tmp, &f)?)
    }
    /// Downloaded speech models.
    pub fn models_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_default()
            .join("Takeo")
            .join("models")
    }
    pub fn remember(&mut self, project: PathBuf) {
        self.recent.retain(|p| *p != project);
        self.recent.insert(0, project);
        self.recent.truncate(24);
    }
}
