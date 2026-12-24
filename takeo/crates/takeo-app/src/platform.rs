//! Everything the shell and the recorder ask from outside the interface: the capture, the project folders, the
//! voice models, the AI provider, the system's key store. One trait, so that each screen can be shown and tested
//! in any state without a camera, a network or a keychain; [`Native`] is the real thing and the only one that
//! ships.

use crate::recorder::sound::{self, Sound};
use crate::settings::Settings;
use crate::update::Build;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use takeo_ai::{Ai, AiConfig, AiError, Provider};
use takeo_capture::{
    CameraView, CaptureError, DeviceInfo, DisplayInfo, Level, Permission, PermissionState, RecordConfig,
    Recording, Source, WindowInfo,
};
use takeo_core::model::{Background, Canvas, Project, Take};
use takeo_engine::{NewProject, Opened, ProjectDir};
use takeo_speech::{ModelInfo, SpeechError};
use takeo_update::{Failed, Offer, Updates, Version};

crate::messages! {
    Take: "Gravação {n}", "Recording {n}";
}

/// `(width, height, RGBA)`
pub type Picture = (u32, u32, Vec<u8>);
type Captured<T> = Result<T, CaptureError>;

/// Listens to a microphone before the recording starts. Dropping it releases the device.
pub trait Meter: Send {
    /// Peak of the last moments, 0..1.
    fn level(&self) -> f32;
    /// From now on what it hears is also kept, in memory only, until somebody takes it.
    fn keep(&self);
    /// What was kept, once it lasts this long.
    fn take(&self, lasts: Duration) -> Option<Sound>;
}

pub trait Platform: Send + Sync + 'static {
    // --- recording
    fn displays(&self) -> Captured<Vec<DisplayInfo>> {
        takeo_capture::displays()
    }
    fn windows(&self) -> Captured<Vec<WindowInfo>> {
        takeo_capture::windows()
    }
    fn cameras(&self) -> Captured<Vec<DeviceInfo>> {
        takeo_capture::cameras()
    }
    fn microphones(&self) -> Captured<Vec<DeviceInfo>> {
        takeo_capture::microphones()
    }
    fn thumbnail(&self, s: &Source, max_side: u32) -> Captured<Picture> {
        takeo_capture::thumbnail(s, max_side)
    }
    fn preview_camera(&self, id: &str, view: CameraView) -> Captured<Box<dyn Send>> {
        takeo_capture::preview_camera(id, view)
    }
    fn listen_system(&self) -> Captured<Box<dyn Level>> {
        takeo_capture::listen_system()
    }
    fn start(&self, cfg: RecordConfig) -> Captured<Box<dyn Recording>> {
        takeo_capture::start(cfg)
    }
    /// The system has to be asked before recording the screen, the camera or the voice.
    fn asks_permission(&self) -> bool {
        cfg!(target_os = "macos")
    }
    fn permission(&self, p: Permission) -> PermissionState {
        takeo_capture::permission(p)
    }
    fn request_permission(&self, p: Permission) {
        takeo_capture::request_permission(p)
    }
    fn listen(&self, mic: &DeviceInfo) -> Option<Box<dyn Meter>> {
        crate::recorder::level::listen(mic)
    }
    /// Until the end or until `stop`, which is asked many times a second.
    fn play(&self, s: &Sound, stop: &dyn Fn() -> bool) -> anyhow::Result<()> {
        Ok(sound::play(s, stop)?)
    }

    // --- projects
    fn create_project(&self, parent: &Path, name: &str) -> anyhow::Result<ProjectDir> {
        std::fs::create_dir_all(parent)?;
        ProjectDir::create(parent, name)
    }
    /// With what had to be repaired, for the person who opens it.
    fn open_project(&self, path: &Path) -> anyhow::Result<Opened> {
        ProjectDir::open_with_notes(path)
    }
    fn save_project(&self, dir: &ProjectDir, p: &Project) -> anyhow::Result<()> {
        dir.save(p)
    }
    fn import_video(&self, dir: &ProjectDir, file: &Path) -> anyhow::Result<Take> {
        dir.import_video(file)
    }
    /// Adds a recorded take at the end of the project and saves. Without a project, a new one is made with the
    /// person's preferences.
    fn add_take(
        &self,
        dir: &ProjectDir,
        project: Option<Project>,
        take: Take,
        s: &Settings,
    ) -> anyhow::Result<Project>;
    /// The project's picture for the list, longer side `max_side`.
    fn cover(&self, dir: &ProjectDir, p: &Project, max_side: u32) -> anyhow::Result<Picture>;
    /// Shows a file or folder in Finder or Explorer.
    fn reveal(&self, path: &Path) -> std::io::Result<()> {
        use std::process::Command;
        let mut c;
        if cfg!(target_os = "macos") {
            c = Command::new("open");
            c.arg("-R").arg(path);
        } else if cfg!(windows) {
            c = Command::new("explorer");
            let mut a = std::ffi::OsString::from("/select,");
            a.push(path);
            c.arg(a);
        } else {
            c = Command::new("xdg-open");
            c.arg(path.parent().unwrap_or(path));
        }
        // Explorer answers with an error code even when it works: only failing to start counts.
        c.spawn().map(|mut child| {
            std::thread::spawn(move || child.wait());
        })
    }

    // --- voice and AI
    fn models(&self) -> &[ModelInfo] {
        takeo_speech::models()
    }
    fn model_installed(&self, id: &str) -> bool {
        takeo_speech::installed(&Settings::models_dir(), id).is_some()
    }
    fn download_model(
        &self,
        id: &str,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> Result<(), SpeechError> {
        takeo_speech::download(&Settings::models_dir(), id, progress, cancel).map(|_| ())
    }
    fn remove_model(&self, id: &str) -> std::io::Result<()> {
        takeo_speech::remove(&Settings::models_dir(), id)
    }
    /// The model that answered.
    fn test_ai(&self, cfg: AiConfig) -> Result<String, AiError> {
        Ai::new(cfg).test()
    }
    fn ai_models(&self, cfg: AiConfig) -> Result<Vec<String>, AiError> {
        Ai::new(cfg).models()
    }

    // --- what is kept
    fn load_key(&self, p: Provider) -> Result<Option<String>, String> {
        crate::secrets::load(p)
    }
    /// An empty key removes it.
    fn save_key(&self, p: Provider, key: &str) -> Result<(), String> {
        crate::secrets::save(p, key)
    }
    fn save_settings(&self, s: &Settings) -> anyhow::Result<()> {
        s.save()
    }

    // --- new versions
    fn build(&self) -> Option<Build> {
        Build::this()
    }
    fn look_for_update(&self) -> takeo_update::Result<Option<Offer>> {
        match self.build() {
            Some(b) => updates()?.look(b.version),
            None => Ok(None),
        }
    }
    fn get_update(
        &self,
        offer: &Offer,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> takeo_update::Result<()> {
        updates()?.get(offer, progress, cancel)
    }
    /// The change happens when this program ends.
    fn install_update(&self, v: Version, relaunch: bool) -> takeo_update::Result<()> {
        updates()?
            .install(v, relaunch, &crate::secrets::Own)
            .map(std::mem::forget)
    }
    fn failed_update(&self) -> Option<Failed> {
        takeo_update::failed(&Settings::updates_dir())
    }
    fn update_settled(&self) {
        takeo_update::settled(&Settings::updates_dir());
    }
    /// The versions that did not update themselves had no name of their own for macOS: what was allowed to one of them
    /// is not valid for the next, and is not asked again either, because its switch is still on in the settings of the
    /// system. Without the old answers, the system asks.
    fn forget_permissions(&self) {
        if cfg!(target_os = "macos") {
            let r = std::process::Command::new("/usr/bin/tccutil")
                .args(["reset", "All", "app.ubiqx.takeo"])
                .output();
            tracing::info!("permissions of the versions before: {r:?}");
        }
    }
}

fn updates() -> std::io::Result<Updates> {
    Ok(Updates {
        address: crate::update::ADDRESS.into(),
        key: include_str!("../../../packaging/updates.pub").into(),
        dir: Settings::updates_dir(),
        program: std::env::current_exe()?,
    })
}

/// What the person wants in every new project. The pictures are copied, so that it still has them on another computer.
fn starting(dir: &ProjectDir, s: &Settings) -> NewProject {
    let copy = |file: &str| {
        dir.import(Path::new(file))
            .inspect_err(|e| tracing::warn!("{file} left out of the new project: {e:#}"))
            .ok()
    };
    let mut brand = s.brand.clone();
    brand.logo = brand.logo.and_then(|l| copy(&l));
    let background = match &s.background {
        Some(b @ Background::Image { path, .. }) if !path.starts_with(takeo_scenery::PREFIX) => {
            copy(path).map(|path| b.picture(path))
        }
        b => b.clone(),
    };
    NewProject {
        brand,
        camera: s.camera.clone(),
        export: s.export.clone(),
        canvas: background.map(|background| Canvas {
            background,
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub struct Native;
impl Platform for Native {
    fn add_take(
        &self,
        dir: &ProjectDir,
        project: Option<Project>,
        take: Take,
        s: &Settings,
    ) -> anyhow::Result<Project> {
        let take = named(take, project.as_ref());
        let new = if project.is_none() {
            starting(dir, s)
        } else {
            NewProject::default()
        };
        takeo_engine::finish_recording(dir, project, take, &new)
    }
    fn cover(&self, dir: &ProjectDir, p: &Project, max_side: u32) -> anyhow::Result<Picture> {
        // Past the opening card and the first moments, which are often an empty screen.
        let d = takeo_core::timeline::TimelineMap::new(p).duration;
        takeo_engine::thumbnail(dir, p, (d / 4).min(8_000_000), max_side)
    }
}

/// The engine would do it in Portuguese.
fn named(mut take: Take, project: Option<&Project>) -> Take {
    if take.name.trim().is_empty() {
        let n = project.map_or(0, |p| p.takes.len()) + 1;
        take.name = tf(K::Take, &[("n", &n)]);
    }
    take
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::speak;
    use crate::i18n::Lang;

    #[test]
    fn a_recording_has_its_name_in_the_language_of_the_interface() {
        for (lang, first, second) in [
            (Lang::PtBr, "Gravação 1", "Gravação 2"),
            (Lang::En, "Recording 1", "Recording 2"),
        ] {
            let _turn = speak(lang);
            let mut p = Project::default();
            let take = named(Take::default(), None);
            assert_eq!(take.name, first);
            p.takes.push(take);
            assert_eq!(named(Take::default(), Some(&p)).name, second);
            let aula = Take {
                name: "Aula".into(),
                ..Take::default()
            };
            assert_eq!(named(aula, Some(&p)).name, "Aula");
        }
    }

    #[test]
    fn a_new_project_starts_with_the_background_and_the_logo_of_the_settings() {
        let t = tempfile::tempdir().unwrap();
        let dir = ProjectDir::create(t.path(), "Aula").unwrap();
        let file = t.path().join("escola.png");
        image::RgbImage::new(4, 2).save(&file).unwrap();
        let file = file.to_string_lossy().into_owned();
        let picture = |path: &str| Background::Image {
            path: path.into(),
            blur: 0.02,
            dim: 0.3,
        };
        let start = |s: &Settings| starting(&dir, s).project(&dir);

        let mut s = Settings::default();
        assert_eq!(start(&s).canvas, Canvas::default());
        s.background = Some(picture("builtin:scenery/aurora"));
        assert_eq!(start(&s).canvas.background, picture("builtin:scenery/aurora"));
        s.background = Some(picture(&file));
        s.brand.logo = Some(file.clone());
        let p = start(&s);
        assert_eq!(
            p.canvas.background,
            picture("media/escola.png"),
            "copied into the project"
        );
        assert_eq!(p.brand.logo.as_deref(), Some("media/escola.png"));
        assert!(dir.missing(&p, true).is_empty());
        // A file that is gone is no reason to lose a recording.
        s.background = Some(picture("/x/gone.png"));
        assert_eq!(start(&s).canvas, Canvas::default());
    }
}
