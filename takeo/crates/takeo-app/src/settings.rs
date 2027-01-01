//! What the person prefers, in a JSON file of the user's configuration folder. API keys are not here: `secrets`.

use crate::i18n::Lang;
use crate::recorder::{FaceSize, Mode, Spot};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use takeo_core::autoedit::AutoEditOptions;
use takeo_core::geom::Rect;
use takeo_core::model::{Background, BrandKit, CameraStyle, ExportSettings};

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
    pub shortcuts: Shortcuts,
    /// The automatic edit that runs when a recording ends.
    pub auto: AutoEditOptions,
    pub speech: SpeechPrefs,
    pub ai: AiPrefs,
    /// Applied to new projects.
    pub brand: BrandKit,
    /// `None` is the camera as Takeo draws it.
    pub camera: Option<CameraStyle>,
    pub export: ExportSettings,
    /// New versions come and take over by themselves.
    pub auto_update: bool,
    /// The version that ran last, to say when it changes.
    pub last_version: Option<takeo_update::Version>,
    /// `None` is the standard look.
    pub background: Option<Background>,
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
            shortcuts: Shortcuts::default(),
            auto: AutoEditOptions::default(),
            speech: SpeechPrefs::default(),
            ai: AiPrefs::default(),
            brand: BrandKit::default(),
            camera: None,
            // Zooms stay sharp and the platforms compress a 4K upload less, even when the screen is smaller.
            export: ExportSettings {
                resolution: 2160,
                ..Default::default()
            },
            auto_update: true,
            last_version: None,
            background: None,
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
    pub mode: Mode,
    pub display: Option<u64>,
    /// Program and title: the number of a window is another each time it opens.
    pub window: Option<(String, String)>,
    /// Display and the part of it, 0..1.
    pub region: Option<(u64, Rect)>,
    /// Where the controls and the image of the person were left. `None` until they are moved.
    pub bar_at: Option<Spot>,
    pub face_at: Option<Spot>,
    pub face_size: FaceSize,
    /// Says what is being left out of a recording, with the button that solves it.
    pub remind: bool,
    /// Who records without them on purpose said so once, and is only asked again after turning them on.
    pub no_mic_is_fine: bool,
    pub no_camera_is_fine: bool,
}
impl RecordPrefs {
    pub fn turn_mic(&mut self, on: bool) {
        self.mic_on = on;
        self.no_mic_is_fine &= !on;
    }
    pub fn turn_camera(&mut self, on: bool) {
        self.camera_on = on;
        self.no_camera_is_fine &= !on;
    }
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
            mode: Mode::Display,
            display: None,
            window: None,
            region: None,
            bar_at: None,
            face_at: None,
            face_size: FaceSize::Medium,
            remind: true,
            no_mic_is_fine: false,
            no_camera_is_fine: false,
        }
    }
}

/// Work in any program while the recorder is open, written as `global-hotkey` reads them (`ctrl+alt+KeyR`).
/// Empty turns one off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcuts {
    /// Starts and stops.
    pub record: String,
    pub pause: String,
    /// Asks, and starts the recording over.
    pub restart: String,
    /// "Zoom here".
    pub mark: String,
    pub pen: String,
    pub board: String,
    pub clear: String,
}
impl Default for Shortcuts {
    fn default() -> Self {
        // Control and Alt together: free in both systems, and none of these letters is a character of its own
        // with AltGr on a Brazilian or American keyboard.
        let k = |c: char| format!("ctrl+alt+Key{c}");
        Self {
            record: k('R'),
            pause: k('P'),
            restart: k('N'),
            mark: k('Z'),
            pen: k('D'),
            board: k('B'),
            clear: k('X'),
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
    /// The server that the key of the compatible provider was typed for.
    pub key_server: String,
}
impl AiPrefs {
    /// Another address is another company: it does not get the key of the previous one.
    pub fn key_fits(&self) -> bool {
        self.provider != takeo_ai::Provider::Compatible
            || takeo_ai::server(&self.base_url).is_some_and(|s| s == self.key_server)
    }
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
    fn data_dir() -> PathBuf {
        dirs::data_local_dir().unwrap_or_default().join("Takeo")
    }
    /// Downloaded speech models.
    pub fn models_dir() -> PathBuf {
        Self::data_dir().join("models")
    }
    /// New versions, until they are in their place.
    pub fn updates_dir() -> PathBuf {
        Self::data_dir().join("updates")
    }
    /// Copies the picture of `background` to where deleting its project does not reach it.
    pub fn keep_picture(file: &Path) -> anyhow::Result<PathBuf> {
        keep(&Self::data_dir().join("background"), file)
    }
    pub fn remember(&mut self, project: PathBuf) {
        self.recent.retain(|p| *p != project);
        self.recent.insert(0, project);
        self.recent.truncate(24);
    }
}

/// `dir` is only for this: once the new one is there, the one before is not used any more.
fn keep(dir: &Path, file: &Path) -> anyhow::Result<PathBuf> {
    // It gets its name last: for a Mac and for Windows, `Praia.jpg` and `praia.jpg` are the same file.
    let (new, to) = (dir.join("new"), dir.join(file.file_name().unwrap_or_default()));
    let copy = || {
        std::fs::create_dir_all(dir)?;
        std::fs::write(&new, std::fs::read(file)?)?;
        for old in std::fs::read_dir(dir)?.flatten().filter(|f| f.path() != new) {
            let _ = std::fs::remove_file(old.path());
        }
        std::fs::rename(&new, &to)
    };
    copy().map_err(|e: std::io::Error| {
        takeo_engine::explain(e.into(), &format!("não foi possível copiar {}", file.display()))
    })?;
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_last_picture_is_kept() {
        let t = tempfile::tempdir().unwrap();
        let (dir, project) = (t.path().join("background"), t.path().join("Aula.takeo"));
        std::fs::create_dir(&project).unwrap();
        // The last two are the same file for a Mac and for Windows.
        for name in ["escola.png", "Praia.jpg", "praia.jpg"] {
            std::fs::write(project.join(name), name).unwrap();
            let kept = keep(&dir, &project.join(name)).unwrap();
            assert_eq!(kept, dir.join(name));
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "{name}");
        }
        let why = keep(&dir, &project.join("nada.png")).unwrap_err();
        assert!(why.to_string().starts_with("não foi possível copiar"), "{why}");
        // One that cannot be written, as when the disk is full: the settings still name the other.
        std::fs::create_dir(dir.join("new")).unwrap();
        assert!(keep(&dir, &project.join("escola.png")).is_err());
        std::fs::remove_dir_all(&project).unwrap();
        assert_eq!(std::fs::read(dir.join("praia.jpg")).unwrap(), b"praia.jpg");
    }
    #[test]
    fn a_file_from_another_version_keeps_what_it_can() {
        let s: Settings =
            serde_json::from_str(r#"{"lang":"en","record":{"fps":30},"unknown":1,"shortcuts":{"pen":""}}"#)
                .unwrap();
        assert_eq!(
            (s.lang, s.record.fps, s.record.countdown),
            (Some(Lang::En), 30, 3)
        );
        // What this version learned to do is on for whoever had chosen the rest before it.
        let s: Settings =
            serde_json::from_str(r#"{"lang":"en","auto":{"zooms":false,"captions":true}}"#).unwrap();
        assert!(s.auto.highlights && !s.auto.zooms);
        let s: Settings =
            serde_json::from_str(r#"{"lang":"en","record":{"fps":30},"unknown":1,"shortcuts":{"pen":""}}"#)
                .unwrap();
        assert_eq!(s.shortcuts.pen, "");
        assert_eq!(s.shortcuts.record, "ctrl+alt+KeyR");
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }
    #[test]
    fn the_choices_of_the_recorder_survive_the_file() {
        let record = RecordPrefs {
            mode: Mode::Area,
            display: Some(u64::MAX),
            window: Some(("Keynote".into(), "Aula 3: funções".into())),
            region: Some((2, Rect::new(0.25, 0.1, 0.5, 0.7))),
            bar_at: Some(Spot {
                display: None,
                x: 0.1,
                y: 1.0,
            }),
            face_size: FaceSize::Large,
            ..Default::default()
        };
        let text = serde_json::to_string(&record).unwrap();
        assert_eq!(serde_json::from_str::<RecordPrefs>(&text).unwrap(), record);
    }
    #[test]
    fn an_answer_is_good_until_the_device_is_turned_on() {
        // Of a version without the reminders, and with something of a later one.
        let mut r: RecordPrefs = serde_json::from_str(r#"{"camera_on":false,"remind_by":"mail"}"#).unwrap();
        assert!(r.remind && !r.no_mic_is_fine && !r.no_camera_is_fine);
        (r.no_mic_is_fine, r.no_camera_is_fine) = (true, true);
        r.turn_mic(false);
        r.turn_camera(true);
        assert_eq!((r.mic_on, r.no_mic_is_fine), (false, true));
        assert_eq!((r.camera_on, r.no_camera_is_fine), (true, false));
    }
    #[test]
    fn recent_projects_do_not_repeat() {
        let mut s = Settings::default();
        for i in 0..30 {
            s.remember(format!("/p{i}").into());
        }
        s.remember("/p10".into());
        assert_eq!(s.recent.len(), 24);
        assert_eq!(s.recent[0], PathBuf::from("/p10"));
        assert_eq!(s.recent.iter().filter(|p| **p == s.recent[0]).count(), 1);
    }
}
