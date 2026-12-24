//! A computer that does not exist, for the tests: two displays, some windows, a camera, somebody speaking to a
//! microphone, a recording that writes small files and remembers what it was told.

use crate::platform::{Meter, Picture, Platform};
use crate::recorder::sound::Sound;
use crate::selftest::person;
use crate::settings::Settings;
use crate::update::Build;
use parking_lot::Mutex;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;
use takeo_ai::{AiConfig, AiError, Provider};
use takeo_capture::{
    CameraView, CaptureError, DeviceInfo, DisplayInfo, Extra, InkEvent, Level, Permission, PermissionState,
    RecordConfig, RecordStatus, Recording, Source, WindowInfo,
};
use takeo_core::geom::Rect;
use takeo_core::model::{Clip, MediaRef, Project, Take};
use takeo_engine::{Opened, ProjectDir};
use takeo_speech::{ModelInfo, SpeechError};
use takeo_update::{Failed, Offer, Version};

#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// The camera was opened to be seen, and released.
    CameraOn(String),
    CameraOff,
    Started(String, Option<String>, Option<String>, bool),
    Paused,
    Resumed,
    Marked,
    Ink(InkEvent),
    Added(Extra),
    Stopped,
}
pub struct Fake {
    pub said: Arc<Mutex<Vec<Said>>>,
    pub asks: bool,
    pub denied: Mutex<Vec<Permission>>,
    pub status: Arc<Mutex<RecordStatus>>,
    pub displays: Mutex<Vec<DisplayInfo>>,
    pub cameras: Mutex<Vec<DeviceInfo>>,
    pub mics: Mutex<Vec<DeviceInfo>>,
    /// How loud people and the computer are.
    pub voice: f32,
    pub system: f32,
    pub deaf: AtomicBool,
    /// While this is true, the lists of devices and the sound of the computer do not come.
    pub slow: AtomicBool,
    /// Everything that was played, when there are speakers.
    pub played: Mutex<Vec<Sound>>,
    pub speakers: bool,
    /// What somebody says, and what is played, last while these are true.
    pub mic_waits: Arc<AtomicBool>,
    pub play_waits: AtomicBool,
    /// Makes `start` or `stop` fail.
    pub start_fails: AtomicBool,
    pub camera_fails: AtomicBool,
    pub camera_tries: AtomicU32,
    pub blind: bool,
    pub stop_fails: Arc<AtomicBool>,
    pub keys: Mutex<Vec<(Provider, String)>>,
    pub keychain_fails: bool,
    pub test: Mutex<Result<String, AiError>>,
    /// Address and key of each test of the service.
    pub sent: Mutex<Vec<(String, String)>>,
    pub installed: Mutex<Vec<String>>,
    pub saved: Mutex<Vec<Settings>>,
    /// What every project that opens had wrong.
    pub notes: Mutex<Vec<String>>,
    pub models: Vec<ModelInfo>,
    pub download_waits: Arc<AtomicBool>,
    pub remove_fails: AtomicBool,
    pub versions: Versions,
}
/// The version of the program, the one on the internet and what was done with them. By default, it was built at home.
#[derive(Default)]
pub struct Versions {
    pub build: Option<Build>,
    pub offer: Mutex<Option<Offer>>,
    pub looked: AtomicU32,
    /// Make the next one fail.
    pub look_fails: Mutex<Option<takeo_update::Error>>,
    pub get_fails: Mutex<Option<takeo_update::Error>>,
    pub failed: Mutex<Option<Failed>>,
    /// With "open it again".
    pub installed: Mutex<Vec<(Version, bool)>>,
    pub settled: AtomicBool,
    pub permissions_forgotten: AtomicBool,
}
impl Default for Fake {
    fn default() -> Self {
        let model = |id, label, mb: u64, recommended| ModelInfo {
            id,
            label,
            url: "",
            bytes: mb * 1_000_000,
            sha256: "",
            recommended,
        };
        Self {
            blind: false,
            said: Default::default(),
            asks: false,
            denied: Default::default(),
            status: Arc::new(Mutex::new(RecordStatus {
                elapsed: 83_400_000,
                mic_level: 0.4,
                ..Default::default()
            })),
            displays: Mutex::new(vec![
                display(1, "Tela integrada", Rect::new(0.0, 0.0, 1440.0, 900.0), 1.0),
                display(2, "DELL U2723QE", Rect::new(1440.0, 0.0, 1920.0, 1080.0), 1.0),
            ]),
            cameras: Mutex::new(vec![device("cam", "Câmera FaceTime HD", true)]),
            mics: Mutex::new(vec![
                device("yeti", "Yeti Stereo Microphone", true),
                device("mac", "Microfone do MacBook", false),
            ]),
            voice: 0.35,
            system: 0.5,
            deaf: Default::default(),
            slow: Default::default(),
            played: Default::default(),
            speakers: true,
            mic_waits: Default::default(),
            play_waits: Default::default(),
            start_fails: AtomicBool::new(false),
            camera_fails: AtomicBool::new(false),
            camera_tries: Default::default(),
            stop_fails: Default::default(),
            keys: Default::default(),
            keychain_fails: false,
            test: Mutex::new(Ok("claude-sonnet-5".into())),
            sent: Default::default(),
            installed: Default::default(),
            saved: Default::default(),
            notes: Default::default(),
            models: vec![
                model("small", "Rápido", 190, false),
                model("turbo", "Equilibrado", 574, true),
                model("large", "Mais preciso, mais lento", 1080, false),
            ],
            download_waits: Default::default(),
            remove_fails: Default::default(),
            versions: Default::default(),
        }
    }
}
pub fn display(id: u64, name: &str, bounds: Rect, scale: f32) -> DisplayInfo {
    DisplayInfo {
        id,
        name: name.into(),
        width: bounds.w as u32,
        height: bounds.h as u32,
        bounds,
        scale,
        primary: id == 1,
    }
}
pub fn device(id: &str, name: &str, default: bool) -> DeviceInfo {
    DeviceInfo {
        id: id.into(),
        name: name.into(),
        default,
    }
}
/// Something that looks like a screen from afar.
fn drawing(w: u32, h: u32, seed: u32) -> Picture {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    let tint = [[70u8, 110, 210], [200, 120, 90], [60, 160, 130], [150, 100, 200]][(seed % 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let line =
                y > h / 6 && (y / 9) % 2 == 0 && x > w / 12 && x < w / 2 + (y * 37 + seed * 91) % (w / 3);
            let c = if y < h / 9 {
                tint
            } else if line {
                [120, 126, 150]
            } else {
                [236, 238, 246]
            };
            px.extend([c[0], c[1], c[2], 255]);
        }
    }
    (w, h, px)
}

struct SystemLevel(f32);
impl Level for SystemLevel {
    fn level(&self) -> f32 {
        self.0
    }
}
struct Mic {
    voice: f32,
    waits: Arc<AtomicBool>,
    keeps: AtomicBool,
}
impl Meter for Mic {
    fn level(&self) -> f32 {
        self.voice
    }
    fn keep(&self) {
        self.keeps.store(true, Relaxed);
    }
    fn take(&self, lasts: Duration) -> Option<Sound> {
        if self.waits.load(Relaxed) && !lasts.is_zero() {
            return None;
        }
        self.keeps.swap(false, Relaxed).then(|| Sound {
            rate: 8_000,
            samples: [self.voice, -self.voice].repeat(16_000),
        })
    }
}
struct Rec {
    dir: std::path::PathBuf,
    prefix: String,
    said: Arc<Mutex<Vec<Said>>>,
    status: Arc<Mutex<RecordStatus>>,
    fails: Arc<AtomicBool>,
}
impl Recording for Rec {
    fn pause(&mut self) -> Result<(), CaptureError> {
        self.status.lock().paused = true;
        self.said.lock().push(Said::Paused);
        Ok(())
    }
    fn resume(&mut self) -> Result<(), CaptureError> {
        self.status.lock().paused = false;
        self.said.lock().push(Said::Resumed);
        Ok(())
    }
    fn mark(&mut self) {
        self.said.lock().push(Said::Marked);
    }
    fn draw(&mut self, e: InkEvent) {
        self.said.lock().push(Said::Ink(e));
    }
    fn add(&mut self, what: Extra) -> Result<(), CaptureError> {
        let has = &mut self.status.lock().parts;
        match what {
            Extra::Camera(_) => has.camera = true,
            Extra::Mic(_) => has.mic = true,
            Extra::System => has.system = true,
        }
        self.said.lock().push(Said::Added(what));
        Ok(())
    }
    fn status(&self) -> RecordStatus {
        self.status.lock().clone()
    }
    fn stop(self: Box<Self>) -> Result<Take, CaptureError> {
        self.said.lock().push(Said::Stopped);
        let file = format!("{}-screen.mp4", self.prefix);
        std::fs::write(self.dir.join(&file), vec![0; 4096])?;
        if self.fails.load(Relaxed) {
            return Err(CaptureError::Backend("disco cheio".into()));
        }
        Ok(Take {
            id: "t1".into(),
            screen: MediaRef::new(file),
            duration: self.status.lock().elapsed,
            width: 1920,
            height: 1080,
            ..Default::default()
        })
    }
}

impl Fake {
    /// Without this permission the system only says which displays there are.
    fn sees(&self) -> Result<(), CaptureError> {
        let p = Permission::Screen;
        match self.permission(p) {
            PermissionState::Granted => Ok(()),
            _ => Err(CaptureError::Permission(p)),
        }
    }
    fn takes_its_time(&self) {
        while self.slow.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
impl Platform for Fake {
    fn displays(&self) -> Result<Vec<DisplayInfo>, CaptureError> {
        if self.blind {
            return Err(CaptureError::Backend("sem telas".into()));
        }
        Ok(self.displays.lock().clone())
    }
    fn windows(&self) -> Result<Vec<WindowInfo>, CaptureError> {
        self.sees()?;
        let all = [
            ("Aula 3: funções", "Keynote"),
            ("Planilha de custos do segundo semestre com projeções", "Numbers"),
            ("main.rs", "Visual Studio Code"),
            ("Documentação", "Safari"),
            ("Terminal", "Terminal"),
        ];
        Ok(all
            .iter()
            .enumerate()
            .map(|(i, (title, app))| WindowInfo {
                id: i as u64 + 10,
                title: (*title).into(),
                app: (*app).into(),
                bounds: Rect::new(80.0 + 40.0 * i as f32, 90.0, 900.0, 600.0),
            })
            .collect())
    }
    fn cameras(&self) -> Result<Vec<DeviceInfo>, CaptureError> {
        self.takes_its_time();
        Ok(self.cameras.lock().clone())
    }
    fn microphones(&self) -> Result<Vec<DeviceInfo>, CaptureError> {
        Ok(self.mics.lock().clone())
    }
    fn thumbnail(&self, s: &Source, _: u32) -> Result<Picture, CaptureError> {
        self.sees()?;
        Ok(match s {
            Source::Window(id) => drawing(360, 240, *id as u32),
            Source::Display(id) | Source::Region { display: id, .. } => drawing(384, 240, *id as u32),
        })
    }
    fn preview_camera(&self, id: &str, view: CameraView) -> Result<Box<dyn Send>, CaptureError> {
        self.camera_tries.fetch_add(1, Relaxed);
        if self.camera_fails.load(Relaxed) {
            return Err(CaptureError::Device("câmera: em uso por outro programa".into()));
        }
        let (w, h, px) = person(0);
        view.show(w, h, px);
        self.said.lock().push(Said::CameraOn(id.into()));
        struct Open(Arc<Mutex<Vec<Said>>>);
        impl Drop for Open {
            fn drop(&mut self) {
                self.0.lock().push(Said::CameraOff);
            }
        }
        Ok(Box::new(Open(self.said.clone())))
    }
    fn listen_system(&self) -> Result<Box<dyn Level>, CaptureError> {
        self.sees()?;
        self.takes_its_time();
        if self.deaf.load(Relaxed) {
            return Err(CaptureError::Backend("O som do computador não respondeu.".into()));
        }
        Ok(Box::new(SystemLevel(self.system)))
    }
    fn start(&self, c: RecordConfig) -> Result<Box<dyn Recording>, CaptureError> {
        self.sees()?;
        if self.start_fails.load(Relaxed) {
            return Err(CaptureError::Device("Yeti".into()));
        }
        if let (Some(v), Some(_)) = (&c.view, &c.camera) {
            let (w, h, px) = person(7);
            v.show(w, h, px);
        }
        self.status.lock().paused = false;
        let source = format!("{:?}", c.source);
        self.said
            .lock()
            .push(Said::Started(source, c.camera, c.mic, c.system_audio));
        Ok(Box::new(Rec {
            dir: c.dir,
            prefix: c.prefix,
            said: self.said.clone(),
            status: self.status.clone(),
            fails: self.stop_fails.clone(),
        }))
    }
    fn asks_permission(&self) -> bool {
        self.asks
    }
    fn permission(&self, p: Permission) -> PermissionState {
        if self.denied.lock().contains(&p) {
            PermissionState::Denied
        } else {
            PermissionState::Granted
        }
    }
    fn request_permission(&self, p: Permission) {
        self.denied.lock().retain(|d| *d != p);
    }
    fn listen(&self, _: &DeviceInfo) -> Option<Box<dyn Meter>> {
        Some(Box::new(Mic {
            voice: self.voice,
            waits: self.mic_waits.clone(),
            keeps: AtomicBool::new(false),
        }))
    }
    fn play(&self, s: &Sound, stop: &dyn Fn() -> bool) -> anyhow::Result<()> {
        anyhow::ensure!(self.speakers, "sem saída de som");
        self.played.lock().push(s.clone());
        while !stop() && self.play_waits.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
    fn create_project(&self, parent: &Path, name: &str) -> anyhow::Result<ProjectDir> {
        let dir = parent.join(format!("{name}.takeo"));
        std::fs::create_dir_all(&dir)?;
        Ok(ProjectDir { dir })
    }
    fn open_project(&self, path: &Path) -> anyhow::Result<Opened> {
        Ok(Opened {
            project: serde_json::from_slice(&std::fs::read(path.join("project.json"))?)?,
            dir: ProjectDir { dir: path.into() },
            notes: self.notes.lock().clone(),
        })
    }
    fn import_video(&self, dir: &ProjectDir, file: &Path) -> anyhow::Result<Take> {
        let to = "import-screen.mp4";
        std::fs::copy(file, dir.dir.join(to))?;
        Ok(Take {
            id: "i1".into(),
            screen: MediaRef::new(to),
            duration: 5_000_000,
            ..Default::default()
        })
    }
    fn add_take(
        &self,
        dir: &ProjectDir,
        p: Option<Project>,
        t: Take,
        _: &Settings,
    ) -> anyhow::Result<Project> {
        let mut p = p.unwrap_or_else(|| Project {
            name: dir.dir.file_stem().unwrap_or_default().to_string_lossy().into(),
            ..Default::default()
        });
        p.clips.push(Clip::take(&t.id, 0, t.duration));
        p.takes.push(t);
        std::fs::write(dir.dir.join("project.json"), serde_json::to_vec(&p)?)?;
        Ok(p)
    }
    fn cover(&self, dir: &ProjectDir, _: &Project, _: u32) -> anyhow::Result<Picture> {
        Ok(drawing(480, 270, dir.dir.to_string_lossy().len() as u32))
    }
    fn reveal(&self, _: &Path) -> std::io::Result<()> {
        Err(std::io::Error::other("sem gerenciador de arquivos"))
    }
    fn models(&self) -> &[ModelInfo] {
        &self.models
    }
    fn model_installed(&self, id: &str) -> bool {
        self.installed.lock().iter().any(|m| m == id)
    }
    fn download_model(
        &self,
        id: &str,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> Result<(), SpeechError> {
        let total = self.models.iter().find(|m| m.id == id).map_or(1, |m| m.bytes);
        progress(total * 42 / 100, total);
        while self.download_waits.load(Relaxed) {
            if cancel.load(Relaxed) {
                return Err(SpeechError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.installed.lock().push(id.into());
        Ok(())
    }
    fn remove_model(&self, id: &str) -> std::io::Result<()> {
        if self.remove_fails.load(Relaxed) {
            return Err(std::io::Error::other("arquivo em uso"));
        }
        self.installed.lock().retain(|m| m != id);
        Ok(())
    }
    fn test_ai(&self, c: AiConfig) -> Result<String, AiError> {
        self.sent.lock().push((c.base_url, c.key));
        std::mem::replace(&mut *self.test.lock(), Err(AiError::BadKey))
    }
    fn ai_models(&self, _: AiConfig) -> Result<Vec<String>, AiError> {
        Ok(vec!["claude-opus-5".into(), "claude-sonnet-5".into()])
    }
    fn load_key(&self, p: Provider) -> Result<Option<String>, String> {
        Ok(self.keys.lock().iter().find(|k| k.0 == p).map(|k| k.1.clone()))
    }
    fn save_key(&self, p: Provider, key: &str) -> Result<(), String> {
        if self.keychain_fails {
            return Err("sem cofre".into());
        }
        self.keys.lock().push((p, key.into()));
        Ok(())
    }
    fn save_settings(&self, s: &Settings) -> anyhow::Result<()> {
        self.saved.lock().push(s.clone());
        Ok(())
    }
    fn build(&self) -> Option<Build> {
        self.versions.build
    }
    fn look_for_update(&self) -> takeo_update::Result<Option<Offer>> {
        self.versions.looked.fetch_add(1, Relaxed);
        match self.versions.look_fails.lock().take() {
            Some(e) => Err(e),
            None => Ok(self.versions.offer.lock().clone()),
        }
    }
    fn get_update(
        &self,
        offer: &Offer,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> takeo_update::Result<()> {
        if let Some(e) = self.versions.get_fails.lock().take() {
            return Err(e);
        }
        progress(offer.file.bytes * 42 / 100, offer.file.bytes);
        while self.download_waits.load(Relaxed) {
            if cancel.load(Relaxed) {
                return Err(takeo_fetch::Error::Cancelled.into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
    fn install_update(&self, v: Version, relaunch: bool) -> takeo_update::Result<()> {
        self.versions.installed.lock().push((v, relaunch));
        Ok(())
    }
    fn failed_update(&self) -> Option<Failed> {
        let mut kept = self.versions.failed.lock();
        let now = kept.clone();
        if let Some(f) = kept.as_mut() {
            f.new = false;
        }
        now
    }
    fn update_settled(&self) {
        self.versions.settled.store(true, Relaxed);
    }
    fn forget_permissions(&self) {
        self.versions.permissions_forgotten.store(true, Relaxed);
    }
}

/// The language is one for the whole process: tests that look at words take turns.
pub fn speak(l: crate::i18n::Lang) -> parking_lot::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let g = TURN.lock();
    crate::i18n::set(l);
    g
}
/// Keeps the picture when `TAKEO_LOOK` names a folder, for people to look at. Fails if it is of one colour.
pub fn look<S>(h: &mut egui_kittest::Harness<S>, name: &str) {
    let img = h.render().expect("render");
    let first = *img.get_pixel(0, 0);
    assert!(img.pixels().any(|p| *p != first), "{name} is empty");
    if let Some(d) = std::env::var_os("TAKEO_LOOK") {
        std::fs::create_dir_all(&d).expect("folder");
        img.save(Path::new(&d).join(format!("{name}.png"))).expect("save");
    }
}
/// Runs frames until `f` is true: threads answer in their own time.
pub fn until<S>(h: &mut egui_kittest::Harness<S>, what: &str, mut f: impl FnMut(&mut S) -> bool) {
    for _ in 0..600 {
        h.run_steps(1);
        if f(h.state_mut()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never happened: {what}");
}
