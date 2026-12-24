//! The shell: which screen is showing, what they share, and opening and closing projects.

use crate::dialogs::{self, Pick};
use crate::editor::Editor;
use crate::home::{self, Act, Home};
use crate::icons::regular as ic;
use crate::library::{interrupted, Library};
use crate::onboarding::Onboarding;
use crate::platform::Platform;
use crate::prefs::{self, Prefs};
use crate::recorder::hotkeys::{Action, Hotkeys};
use crate::recorder::worker::{self, pending};
use crate::recorder::{Outcome, Recorder};
use crate::said::said;
use crate::settings::{Settings, Shortcuts};
use crate::theme::{display, Tokens};
use crate::update::Update;
use crate::voice::Voice;
use crate::widgets::{button, Kind, Tone};
use egui::{vec2, Align2, FontId, Frame, Margin, RichText, Stroke, ViewportCommand, ViewportId};
use egui_wgpu::RenderState;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_ai::AiConfig;
use takeo_core::model::Project;
use takeo_engine::{AutoRequest, ProjectDir, Transcriber};

crate::messages! {
    Opening: "Abrindo {name}", "Opening {name}";
    Importing: "Importando {name}", "Importing {name}";
    Recovering: "Recuperando a gravação", "Recovering the recording";
    OpenFailed: "Não foi possível abrir {name}. {why}", "Could not open {name}. {why}";
    NotAVideo: "O Takeo abre vídeos em MP4, MOV, MKV e WebM, e projetos do Takeo.", "Takeo opens MP4, MOV, MKV and WebM videos, and Takeo projects.";
    SaveFailed: "Não foi possível salvar o projeto. {why}", "Could not save the project. {why}";
    SettingsFailed: "Não foi possível guardar as configurações. {why}", "Could not keep the settings. {why}";
    TakeKept: "A gravação está guardada, mas não virou projeto. {why}", "The recording is safe, but it did not become a project. {why}";
    MoreNotes: "e mais {n}", "and {n} more";
    ShowFolder: "Mostrar na pasta", "Show in folder";
    RevealFailed: "Não foi possível abrir a pasta. {why}", "Could not open the folder. {why}";
    NothingToRecover: "Não há vídeo aproveitável nesta gravação.", "There is no usable video in this recording.";
    CannotStart: "O Takeo não conseguiu usar a placa de vídeo. Atualize o driver de vídeo e tente de novo.\n\n{why}", "Takeo could not use the graphics card. Update the graphics driver and try again.\n\n{why}";
    Dismiss: "Dispensar", "Dismiss";
    CloseTitle: "Fechar mesmo assim?", "Close anyway?";
    StopTitle: "Parar o que está em andamento?", "Stop what is running?";
    StopLeave: "Parar e continuar", "Stop and go on";
    UnsavedTitle: "Sair sem salvar?", "Leave without saving?";
    UnsavedLeave: "Sair sem salvar", "Leave without saving";
    UnsavedLoses: "Se você sair agora, as últimas mudanças se perdem.", "If you leave now, the last changes are lost.";
    StopLoses: "Se você sair agora, isso para e o resultado se perde.", "If you leave now it stops, and its result is lost.";
    CloseStay: "Continuar aqui", "Stay here";
    CloseLeave: "Fechar", "Close";
    RestartFailed: "Não foi possível atualizar. {why}", "Could not update. {why}";
}

/// What every screen may use.
pub struct Shell {
    pub settings: Settings,
    pub gpu: RenderState,
    /// Keys read from the system's store, kept only in memory.
    pub keys: std::collections::HashMap<takeo_ai::Provider, String>,
}
impl Shell {
    /// The key for the service in use; empty when there is none.
    pub fn key(&self) -> String {
        let a = &self.settings.ai;
        let key = self.keys.get(&a.provider).filter(|_| a.key_fits());
        key.cloned().unwrap_or_default()
    }
    /// The AI settings with their key; `None` when it is off or has no key.
    pub fn ai(&self) -> Option<AiConfig> {
        let a = &self.settings.ai;
        let key = self.key();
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
            only: None,
        }
    }
}

/// Where a screen asks to go next.
pub enum Go {
    Home,
    /// Opens the recorder; with a project, the new take is added to its end.
    Record(Option<ProjectDir>),
    /// Opens a project folder or a video file.
    Open(PathBuf),
    /// The settings; closing them comes back to where the person was.
    Settings(prefs::Tab),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Onboarding,
    Home,
    /// Or the first screen, while there is no project open.
    Editor,
    Settings,
}
pub(crate) struct Notice {
    pub(crate) tone: Tone,
    pub(crate) text: String,
    /// A folder to show together with it.
    pub(crate) folder: Option<PathBuf>,
    pub(crate) at: Instant,
}
impl Notice {
    /// For how long it still stays. `None`: until somebody closes it. `edits`: the automatic edit is on the screen.
    pub(crate) fn left(&mut self, edits: bool) -> Option<Duration> {
        if self.tone == Tone::Bad || self.folder.is_some() {
            return None;
        }
        // What went wrong in a recording comes together with its edit, and is read when that is over.
        if self.tone == Tone::Warn && edits {
            self.at = Instant::now();
        }
        Some(NOTICE.saturating_sub(self.at.elapsed()))
    }
}
/// What a thread opened for us.
pub(crate) struct Opened {
    dir: ProjectDir,
    project: Box<Project>,
    auto: bool,
    /// What had to be repaired in it.
    notes: Vec<String>,
}
pub(crate) struct Work {
    pub(crate) text: String,
    pub(crate) rx: Receiver<Result<Opened, String>>,
}
enum Choosing {
    Open,
    Folder,
    Logo,
}

/// What a person asked for that takes the open project away.
#[derive(Clone)]
pub(crate) enum Next {
    Close,
    /// Closes, and opens again in the new version.
    Restart,
    Home,
    Open(Vec<PathBuf>),
    Record(Option<ProjectDir>),
}
/// Asked before doing it, because something would be lost.
pub(crate) struct Question {
    pub(crate) what: String,
    /// It is not about something running: the project could not be saved.
    pub(crate) unsaved: bool,
    pub(crate) then: Next,
}

pub struct App {
    pub shell: Shell,
    pub editor: Option<Editor>,
    pub recorder: Option<Recorder>,
    pub screen: Screen,
    /// Where the settings go back to.
    before: Screen,
    pub prefs: Prefs,
    pub onboarding: Onboarding,
    pub library: Library,
    voice: Voice,
    pub(crate) update: Update,
    platform: Arc<dyn Platform>,
    query: String,
    hotkeys: Option<Hotkeys>,
    registered: Option<Shortcuts>,
    taken: Vec<Action>,
    pressed: Receiver<u32>,
    /// Files asked for by the system or by another copy of the program.
    inbox: (Sender<Vec<PathBuf>>, Receiver<Vec<PathBuf>>),
    dialog: Option<(Choosing, Receiver<Vec<PathBuf>>)>,
    pub(crate) work: Option<Work>,
    pub(crate) notice: Option<Notice>,
    key: Option<(takeo_ai::Provider, Receiver<Option<String>>)>,
    /// The settings as they are in the file, and since when they are different.
    kept: Settings,
    changed: Option<Instant>,
    pub(crate) closing: Option<Question>,
    leaving: bool,
    unfinished: Arc<AtomicBool>,
    /// A recording that waits for this window to be out of the full screen, and since when.
    waiting: Option<(Instant, Option<ProjectDir>)>,
    /// The last time that it was in it.
    full: Option<Instant>,
}

/// Long enough to group a drag of a slider in one write.
const SETTLE: Duration = Duration::from_millis(500);
const NOTICE: Duration = Duration::from_secs(7);
/// Twice what a Mac takes. A window that hides before the end comes back. The others leave it at once.
const LEAVES_FULL_SCREEN: Duration = Duration::from_millis(if cfg!(any(target_os = "macos", test)) {
    1500
} else {
    0
});

impl App {
    /// With global shortcuts and everything that only makes sense in the real program.
    pub fn new(
        cc: &eframe::CreationContext,
        platform: Arc<dyn Platform>,
        settings: Settings,
    ) -> anyhow::Result<Self> {
        let mut app = Self::with(cc, platform, settings)?;
        let (tx, rx) = channel();
        app.pressed = rx;
        app.hotkeys = Some(Hotkeys::new(&cc.egui_ctx, move |id| {
            let _ = tx.send(id);
        }));
        Ok(app)
    }
    pub fn with(
        cc: &eframe::CreationContext,
        platform: Arc<dyn Platform>,
        mut settings: Settings,
    ) -> anyhow::Result<Self> {
        let ctx = &cc.egui_ctx;
        crate::theme::install(ctx);
        let gpu = cc
            .wgpu_render_state
            .clone()
            .ok_or_else(|| anyhow::anyhow!("sem placa de vídeo"))?;
        crate::i18n::set(settings.lang.unwrap_or_else(crate::i18n::from_system));
        let library = Library::new(ctx, platform.clone());
        let kept = settings.clone();
        Ok(Self {
            screen: if settings.onboarded {
                Screen::Home
            } else {
                Screen::Onboarding
            },
            before: Screen::Home,
            editor: None,
            recorder: None,
            prefs: Prefs::default(),
            onboarding: Onboarding::default(),
            library,
            voice: Voice::new(platform.clone()),
            update: Update::new(platform.clone(), &mut settings),
            platform,
            query: String::new(),
            hotkeys: None,
            registered: None,
            taken: vec![],
            pressed: channel().1,
            inbox: channel(),
            dialog: None,
            work: None,
            notice: None,
            key: None,
            kept,
            changed: None,
            closing: None,
            leaving: false,
            unfinished: Default::default(),
            waiting: None,
            full: None,
            shell: Shell {
                settings,
                gpu,
                keys: Default::default(),
            },
        })
    }
    fn refresh(&mut self) {
        let s = &self.shell.settings;
        self.library.refresh(&s.projects, &s.recent);
    }
    /// Files sent here are opened, from any thread.
    pub fn inbox(&self) -> Sender<Vec<PathBuf>> {
        self.inbox.0.clone()
    }
    /// True while the window has something to ask before it closes. For whoever ends the program without it.
    pub fn unfinished(&self) -> Arc<AtomicBool> {
        self.unfinished.clone()
    }
    pub fn say(&mut self, tone: Tone, text: String) {
        self.notice = Some(Notice {
            tone,
            text,
            folder: None,
            at: Instant::now(),
        });
    }

    pub fn go(&mut self, ctx: &egui::Context, go: Go) {
        match go {
            Go::Home => {
                if self.may_leave(Next::Home) {
                    self.editor = None;
                    self.screen = Screen::Home;
                    self.refresh();
                }
            }
            Go::Settings(tab) => {
                self.pause();
                self.before = self.screen;
                self.prefs = Prefs::default();
                self.prefs.tab = tab;
                self.screen = Screen::Settings;
            }
            Go::Record(dir) => {
                if self.recorder.is_some() || self.waiting.is_some() {
                    return;
                }
                // On a Mac that is a desktop of its own, which would stay there, black, without its window. Who is on
                // another one does not see it, and the system would bring them here to leave it.
                let (full, seen) = ctx.input_for(ViewportId::ROOT, |i| {
                    let v = i.viewport();
                    (v.fullscreen == Some(true), v.occluded != Some(true))
                });
                let since = if full && seen {
                    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Fullscreen(false));
                    Some(Instant::now())
                } else {
                    // The person may have just left it, and the window is still on its way.
                    self.full.filter(|t| !full && t.elapsed() < LEAVES_FULL_SCREEN)
                };
                if let Some(since) = since {
                    self.waiting = Some((since, dir));
                    ctx.request_repaint_of(ViewportId::ROOT);
                    return;
                }
                // The recording reads the project from the disk to add the take to it, so nothing may change it
                // until the end.
                if !self.may_leave(Next::Record(dir.clone())) {
                    // The shortcut also comes from other programs.
                    return to_front(ctx);
                }
                if let Some(e) = &mut self.editor {
                    e.stop();
                }
                self.pause();
                let project = dir.map(|d| {
                    let name = file_name(&d.dir);
                    (d, name)
                });
                self.recorder = Some(Recorder::open(
                    ctx,
                    self.platform.clone(),
                    &self.shell.settings,
                    project,
                ));
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
            }
            Go::Open(path) => self.open(ctx, vec![path]),
        }
    }
    /// Nobody sees the editor from here on: its sound would go on, and into the recording.
    fn pause(&mut self) {
        if let Some(e) = &mut self.editor {
            e.pause();
        }
    }
    /// Saves the project before it is left. False when that has to wait for an answer: it stays open.
    fn may_leave(&mut self, then: Next) -> bool {
        let busy = self.editor.as_ref().and_then(Editor::busy);
        let unsaved = busy.is_none();
        self.closing = busy
            .or_else(|| self.save_editor())
            .map(|what| Question { what, unsaved, then });
        self.closing.is_none()
    }
    /// The person accepted what would be lost.
    fn leave(&mut self, ctx: &egui::Context, q: Question) {
        if q.unsaved {
            self.editor = None;
            if self.screen == Screen::Editor {
                self.screen = Screen::Home;
            }
        } else if let Some(e) = &mut self.editor {
            e.stop();
        }
        match q.then {
            Next::Close => {
                if self.may_leave(Next::Close) {
                    self.leaving = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
            Next::Restart => self.restart(ctx),
            Next::Home => self.go(ctx, Go::Home),
            Next::Open(files) => self.open(ctx, files),
            Next::Record(dir) => self.go(ctx, Go::Record(dir)),
        }
    }
    fn restart(&mut self, ctx: &egui::Context) {
        if !self.may_leave(Next::Restart) {
            return;
        }
        match self.update.install(true) {
            Ok(()) => {
                self.leaving = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Err(e) => self.say(Tone::Bad, tf(K::RestartFailed, &[("why", &said(&e))])),
        }
    }
    /// Why it could not be saved.
    fn save_editor(&mut self) -> Option<String> {
        let e = self.editor.as_mut()?.save().err()?;
        Some(tf(K::SaveFailed, &[("why", &said(&e))]))
    }
    fn edit(&mut self, ctx: &egui::Context, dir: ProjectDir, project: Project, auto: bool) {
        let path = dir.dir.clone();
        // The old one goes first: it may be the same project, and holds the player.
        self.editor = None;
        match Editor::open(ctx, &self.shell, dir, project, auto) {
            Ok(e) => {
                self.editor = Some(e);
                self.screen = Screen::Editor;
                self.shell.settings.remember(path);
                self.shell.settings.onboarded = true;
            }
            Err(e) => {
                self.screen = Screen::Home;
                self.failed(&path, &said(&e));
                self.shell.settings.remember(path);
            }
        }
    }
    /// A recording ended. What the editor did in the meantime, saved or not, stays.
    fn recorded(&mut self, ctx: &egui::Context, dir: ProjectDir, project: Project) {
        if let Some(e) = self.editor.as_mut().filter(|e| e.dir() == dir.dir) {
            e.recorded(ctx, &self.shell, &project);
            self.screen = Screen::Editor;
            if let Some(why) = self.save_editor() {
                self.say(Tone::Bad, why);
            }
        } else if let Some(why) = self.save_editor() {
            // The open one could not be saved: it stays, and the new one waits in the list.
            self.shell.settings.remember(dir.dir);
            self.say(Tone::Bad, why);
        } else {
            self.edit(ctx, dir, project, true);
        }
    }
    fn failed(&mut self, path: &Path, why: &str) {
        let name = file_name(path);
        self.say(Tone::Bad, tf(K::OpenFailed, &[("name", &name), ("why", &why)]));
    }

    /// Work may be missing from what was opened: it is said before the person goes on, and stays until closed.
    fn repaired(&mut self, folder: PathBuf, notes: &[String]) {
        for n in notes {
            tracing::warn!(project = %folder.display(), "{n}");
        }
        let mut text = notes.iter().take(3).cloned().collect::<Vec<_>>().join("\n");
        if notes.len() > 3 {
            text = format!("{text}\n{}", tf(K::MoreNotes, &[("n", &(notes.len() - 3))]));
        }
        self.notice = Some(Notice {
            tone: Tone::Warn,
            text,
            folder: Some(folder),
            at: Instant::now(),
        });
    }

    /// Projects open; videos become a new project.
    fn open(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        if self.work.is_some() || self.recorder.is_some() || !self.may_leave(Next::Open(files.clone())) {
            return;
        }
        let is_video = |p: &PathBuf| {
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase());
            ext.is_some_and(|e| dialogs::VIDEO.contains(&e.as_str())) && !p.is_dir()
        };
        let (videos, others): (Vec<_>, Vec<_>) = files.into_iter().partition(is_video);
        let settings = self.shell.settings.clone();
        let first = videos.first().or(others.first()).cloned();
        let Some(first) = first else { return };
        let name = file_name(&first);
        if videos.is_empty() {
            let project = first.is_dir() || first.extension().is_some_and(|e| e == "json" || e == "takeo");
            if !project && first.exists() {
                return self.say(Tone::Warn, t(K::NotAVideo).into());
            }
            let text = tf(K::Opening, &[("name", &name)]);
            self.work(ctx, text, name, move |p| {
                let o = p.open_project(&first)?;
                Ok(Opened {
                    dir: o.dir,
                    project: Box::new(o.project),
                    auto: false,
                    notes: o.notes,
                })
            });
        } else {
            let text = tf(K::Importing, &[("name", &name)]);
            self.work(ctx, text, name.clone(), move |p| {
                let dir = p.create_project(&settings.projects, &name)?;
                let mut project = None;
                for v in &videos {
                    let take = p.import_video(&dir, v);
                    let next = take.and_then(|t| p.add_take(&dir, project.take(), t, &settings));
                    project = Some(next.inspect_err(|_| {
                        // Nothing of the person's is in it: only what was being created.
                        let _ = std::fs::remove_dir(&dir.dir);
                    })?);
                }
                let project = Box::new(project.ok_or_else(|| anyhow::anyhow!("nenhum vídeo"))?);
                Ok(Opened {
                    dir,
                    project,
                    auto: false,
                    notes: vec![],
                })
            });
        }
    }
    fn recover(&mut self, ctx: &egui::Context, path: PathBuf) {
        let settings = self.shell.settings.clone();
        let name = file_name(&path);
        self.work(ctx, t(K::Recovering).into(), name, move |p| {
            let dir = ProjectDir { dir: path };
            let found = worker::recover(p, &dir, &settings)?;
            let (project, notes) = found.ok_or_else(|| anyhow::anyhow!(t(K::NothingToRecover)))?;
            Ok(Opened {
                dir,
                project: Box::new(project),
                auto: true,
                notes,
            })
        });
    }
    fn work(
        &mut self,
        ctx: &egui::Context,
        text: String,
        name: String,
        f: impl FnOnce(&dyn Platform) -> anyhow::Result<Opened> + Send + 'static,
    ) {
        if self.work.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let (p, ctx) = (self.platform.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = f(&*p).map_err(|e| tf(K::OpenFailed, &[("name", &name), ("why", &said(&e))]));
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.work = Some(Work { text, rx });
    }

    fn act(&mut self, ctx: &egui::Context, frame: &eframe::Frame, act: Act) {
        match act {
            Act::Record => self.go(ctx, Go::Record(None)),
            Act::Settings(tab) => self.go(ctx, Go::Settings(tab)),
            Act::Open(p) => self.open(ctx, vec![p]),
            Act::Pick => self.pick(Choosing::Open, frame, ctx),
            Act::Forget(p) => self.shell.settings.recent.retain(|r| *r != p),
            Act::Reveal(p) => self.reveal(&p),
            Act::Recover(p) => self.recover(ctx, p),
            Act::Restart => self.restart(ctx),
        }
    }
    fn reveal(&mut self, p: &Path) {
        if let Err(e) = self.platform.reveal(p) {
            self.say(Tone::Bad, tf(K::RevealFailed, &[("why", &e)]));
        }
    }
    fn pick(&mut self, what: Choosing, frame: &eframe::Frame, ctx: &egui::Context) {
        if self.dialog.is_none() {
            let kind = match what {
                Choosing::Open => Pick::Open,
                Choosing::Folder => Pick::Folder,
                Choosing::Logo => Pick::Picture,
            };
            self.dialog = Some((what, dialogs::pick(kind, frame, ctx)));
        }
    }

    // ------------------------------------------------------------------------------------- every pass

    fn channels(&mut self, ctx: &egui::Context) {
        while let Ok(files) = self.inbox.1.try_recv() {
            // The recorder hides the window on purpose.
            if self.recorder.is_none() {
                to_front(ctx);
            }
            if !files.is_empty() {
                self.open(ctx, files);
            }
        }
        if let Some((what, rx)) = &self.dialog {
            match rx.try_recv() {
                Ok(files) => {
                    let first = files.first().cloned();
                    match (what, first) {
                        (_, None) => {}
                        (Choosing::Open, _) => {
                            self.dialog = None;
                            return self.open(ctx, files);
                        }
                        (Choosing::Folder, Some(p)) => self.shell.settings.projects = p,
                        (Choosing::Logo, Some(p)) => {
                            self.shell.settings.brand.logo = Some(p.to_string_lossy().into_owned());
                        }
                    }
                    self.dialog = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.dialog = None,
                Err(_) => {}
            }
        }
        if let Some(w) = &self.work {
            match w.rx.try_recv() {
                Ok(Ok(o)) => {
                    self.work = None;
                    let folder = o.dir.dir.clone();
                    // A recovered recording is no longer offered.
                    self.refresh();
                    self.edit(ctx, o.dir, *o.project, o.auto);
                    if self.editor.is_some() && !o.notes.is_empty() {
                        self.repaired(folder, &o.notes);
                    }
                }
                Ok(Err(why)) => {
                    self.work = None;
                    self.say(Tone::Bad, why);
                    self.refresh();
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.work = None,
                Err(_) => {}
            }
        }
        self.voice.poll();
        let s = &self.shell.settings;
        self.library.poll(&s.projects, &s.recent);
        self.load_key(ctx);
    }
    /// Only of the service in use, only when it is on: on macOS each one may show a request for the password.
    fn load_key(&mut self, ctx: &egui::Context) {
        let a = &self.shell.settings.ai;
        let known = self.shell.keys.contains_key(&a.provider);
        let asked = self.key.as_ref().is_some_and(|k| k.0 == a.provider);
        if a.enabled && !known && !asked {
            let (tx, rx) = channel();
            let (p, ctx, provider) = (self.platform.clone(), ctx.clone(), a.provider);
            std::thread::spawn(move || {
                let k = p
                    .load_key(provider)
                    .inspect_err(|e| tracing::warn!("key store: {e}"))
                    .unwrap_or_default();
                let _ = tx.send(k);
                ctx.request_repaint();
            });
            self.key = Some((provider, rx));
        }
        if let Some((p, rx)) = &self.key {
            if let Ok(Some(k)) = rx.try_recv() {
                self.shell.keys.entry(*p).or_insert(k);
            }
        }
    }
    fn shortcuts(&mut self, ctx: &egui::Context) {
        while let Ok(id) = self.pressed.try_recv() {
            let Some(a) = self.hotkeys.as_ref().and_then(|h| h.action(id)) else {
                continue;
            };
            match &self.recorder {
                Some(r) => r.action(a),
                None if a == Action::Record && self.work.is_none() => self.go(ctx, Go::Record(None)),
                None => {}
            }
        }
        let Some(h) = &mut self.hotkeys else { return };
        let all = &self.shell.settings.shortcuts;
        let editing = self.screen == Screen::Settings && self.prefs.tab == prefs::Tab::Keys;
        let mut off = all.clone();
        for a in crate::recorder::hotkeys::ACTIONS {
            off.set(a, String::new());
        }
        let wanted = if self.recorder.is_none() && editing && self.prefs.listening.is_some() {
            // Otherwise the system would take the keys before the settings could read them.
            off
        } else if self.recorder.is_some() || editing {
            all.clone()
        } else {
            // The other combinations belong to the other programs until there is something to use them for.
            off.record = all.record.clone();
            off
        };
        if self.registered.as_ref() != Some(&wanted) {
            self.taken = h.set(&wanted);
            self.registered = Some(wanted);
        }
        h.escape(self.recorder.as_ref().is_some_and(Recorder::wants_escape));
    }
    fn recording(&mut self, ctx: &egui::Context) {
        if let Some((since, dir)) = self.waiting.take() {
            let left = LEAVES_FULL_SCREEN.saturating_sub(since.elapsed());
            if left.is_zero() {
                self.go(ctx, Go::Record(dir));
            } else {
                self.waiting = Some((since, dir));
                ctx.request_repaint_after(left);
            }
        }
        let Some(r) = &mut self.recorder else { return };
        let Some(end) = r.logic(ctx, &mut self.shell.settings) else {
            return;
        };
        self.recorder = None;
        // It may have left something to recover.
        self.refresh();
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(true));
        to_front(ctx);
        ctx.request_repaint_of(ViewportId::ROOT);
        match end {
            Outcome::Closed => {}
            Outcome::Finished { dir, project, note } => {
                self.recorded(ctx, dir, *project);
                if let Some(n) = note {
                    self.say(Tone::Warn, n);
                }
            }
            Outcome::Failed { dir, why } => {
                self.notice = Some(Notice {
                    tone: Tone::Bad,
                    text: tf(K::TakeKept, &[("why", &why)]),
                    folder: dir.map(|d| d.dir),
                    at: Instant::now(),
                });
            }
        }
    }
    fn keep_settings(&mut self, ctx: &egui::Context) {
        if self.shell.settings == self.kept {
            self.changed = None;
            return;
        }
        let since = *self.changed.get_or_insert_with(Instant::now);
        if since.elapsed() < SETTLE {
            ctx.request_repaint_after(SETTLE);
            return;
        }
        self.write_settings();
    }
    fn write_settings(&mut self) {
        // Even when it fails: trying again on every pass would only repeat the message.
        self.kept = self.shell.settings.clone();
        self.changed = None;
        if let Err(e) = self.platform.save_settings(&self.kept) {
            self.say(Tone::Bad, tf(K::SettingsFailed, &[("why", &said(&e))]));
        }
    }
    /// Nothing is lost by closing: a recording is finished first, an export asks, a project is saved.
    fn close(&mut self, ctx: &egui::Context) {
        if self.leaving || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if let Some(r) = self.recorder.as_ref().filter(|r| r.phase().live()) {
            r.shared.stop();
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return;
        }
        if !self.may_leave(Next::Close) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
    }
    fn dropped(&mut self, ctx: &egui::Context) {
        let files: Vec<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().into()).collect());
        if files.is_empty() || self.work.is_some() {
            return;
        }
        let project = |p: &PathBuf| p.is_dir() || p.extension().is_some_and(|e| e == "takeo");
        match (&mut self.editor, self.screen) {
            (Some(e), Screen::Editor) if !files.iter().any(project) => e.import(files),
            _ => self.open(ctx, files),
        }
    }

    fn overlays(&mut self, ctx: &egui::Context) {
        if let Some(w) = &self.work {
            egui::Modal::new(egui::Id::unique("work"))
                .frame(dialog())
                .show(ctx, |ui| {
                    ui.set_width(320.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        ui.add(egui::Spinner::new().size(22.0).color(Tokens::FOCUS));
                        ui.add(
                            egui::Label::new(RichText::new(&w.text).size(14.0).color(Tokens::TEXT)).wrap(),
                        );
                    });
                });
        }
        if let Some(q) = self.closing.take() {
            let (mut stay, mut leave) = (false, false);
            let closes = matches!(q.then, Next::Close | Next::Restart);
            let (title, loses, yes) = if q.unsaved {
                (K::UnsavedTitle, K::UnsavedLoses, K::UnsavedLeave)
            } else if closes {
                (K::CloseTitle, K::StopLoses, K::CloseLeave)
            } else {
                (K::StopTitle, K::StopLoses, K::StopLeave)
            };
            let m = egui::Modal::new(egui::Id::unique("closing"))
                .frame(dialog())
                .show(ctx, |ui| {
                    ui.set_width(360.0);
                    ui.label(RichText::new(t(title)).font(display(18.0)).color(Tokens::TEXT));
                    ui.add_space(2.0);
                    ui.label(RichText::new(&q.what).size(13.5).color(Tokens::TEXT2));
                    ui.label(RichText::new(t(loses)).size(13.5).color(Tokens::TEXT2));
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        stay = button(ui, Kind::Secondary, "", t(K::CloseStay)).clicked();
                        leave = button(ui, Kind::Danger, "", t(yes)).clicked();
                    });
                });
            if leave {
                self.leave(ctx, q);
            } else if !stay && !m.should_close() {
                self.closing = Some(q);
            }
        }
        self.show_notice(ctx);
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) && self.work.is_none() {
            home::drop_target(ctx);
        }
    }
    fn show_notice(&mut self, ctx: &egui::Context) {
        let edits = self.editor.as_ref().is_some_and(|e| e.summing_up());
        let Some(n) = &mut self.notice else { return };
        if let Some(left) = n.left(edits) {
            if left.is_zero() {
                self.notice = None;
                return;
            }
            ctx.request_repaint_after(left);
        }
        let (mut close, mut show) = (false, None);
        egui::Area::new(egui::Id::unique("notice"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -20.0))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(Tokens::BG2)
                    .stroke(Stroke::new(1.0, Tokens::BG4))
                    .corner_radius(12)
                    .inner_margin(Margin {
                        left: 16,
                        right: 8,
                        top: 8,
                        bottom: 8,
                    })
                    .show(ui, |ui| {
                        // The height of the buttons from the start: the first widget is centred in it too.
                        ui.horizontal(|ui| {
                            ui.set_min_height(34.0);
                            ui.label(RichText::new(n.tone.icon()).size(18.0).color(n.tone.color()));
                            let wide = (ctx.content_rect().width() - 320.0).clamp(200.0, 520.0);
                            let font = FontId::proportional(13.0);
                            // Already in lines: in a row, a label is a single one.
                            let words = ctx.fonts_mut(|f| f.layout(n.text.clone(), font, Tokens::TEXT, wide));
                            let r = ui.label(words);
                            // Read aloud when it appears.
                            ctx.accesskit_node_builder(r.id, |b| b.set_live(egui::accesskit::Live::Polite));
                            if let Some(f) = &n.folder {
                                if button(ui, Kind::Ghost, "", t(K::ShowFolder)).clicked() {
                                    show = Some(f.clone());
                                }
                            }
                            close = crate::widgets::icon_button(ui, ic::X, t(K::Dismiss)).clicked();
                        });
                    });
            });
        if close {
            self.notice = None;
        }
        if let Some(f) = show {
            self.reveal(&f);
        }
    }
}

/// The systems refuse to focus a window that is minimised.
pub(crate) fn to_front(ctx: &egui::Context) {
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().fullscreen == Some(true)) {
            self.full = Some(Instant::now());
        }
        self.channels(ctx);
        self.recording(ctx);
        self.shortcuts(ctx);
        if let Some(e) = &mut self.editor {
            e.logic(ctx, &mut self.shell);
        }
        if self.recorder.is_some() {
            self.update.stop();
        }
        let running = self.editor.as_ref().is_some_and(|e| e.busy().is_some());
        let unsaved = self.editor.as_ref().is_some_and(Editor::unsaved);
        self.unfinished.store(running || unsaved, Relaxed);
        let busy = self.recorder.is_some() || running;
        self.update.poll(ctx, self.shell.settings.auto_update, !busy);
        self.keep_settings(ctx);
        self.close(ctx);
        if let Some(r) = &self.recorder {
            r.show(ctx);
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.recorder.is_some() {
            return;
        }
        self.dropped(&ctx);
        match self.screen {
            Screen::Onboarding => {
                if self
                    .onboarding
                    .ui(ui, &mut self.shell, &self.platform, &mut self.voice)
                {
                    self.shell.settings.onboarded = true;
                    self.screen = Screen::Home;
                }
            }
            Screen::Settings => {
                let mut tools = prefs::Tools {
                    platform: &self.platform,
                    voice: &mut self.voice,
                    update: &mut self.update,
                    taken: &self.taken,
                };
                match self.prefs.ui(ui, &mut self.shell, &mut tools) {
                    Some(prefs::Ask::Back) => self.screen = self.before,
                    Some(prefs::Ask::PickFolder) => self.pick(Choosing::Folder, frame, &ctx),
                    Some(prefs::Ask::PickLogo) => self.pick(Choosing::Logo, frame, &ctx),
                    Some(prefs::Ask::Restart) => self.restart(&ctx),
                    None => {}
                }
            }
            Screen::Editor if self.editor.is_some() => {
                let go = self
                    .editor
                    .as_mut()
                    .and_then(|e| e.ui(ui, frame, &mut self.shell));
                if let Some(go) = go {
                    self.go(&ctx, go);
                }
            }
            Screen::Editor | Screen::Home => {
                let act = Home {
                    library: &self.library,
                    query: &mut self.query,
                    keys: self.shell.settings.shortcuts.keys(Action::Record),
                    update: &mut self.update,
                    automatic: self.shell.settings.auto_update,
                }
                .ui(ui);
                if let Some(a) = act {
                    self.act(&ctx, frame, a);
                }
            }
        }
        self.overlays(&ctx);
    }
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        // The windows of the recorder are transparent; the main one paints all of itself.
        [0.0; 4]
    }
    fn on_exit(&mut self) {
        // The recording that is still running may join the project that is open.
        // There is no window left to say it in.
        if let Some(why) = self.save_editor() {
            tracing::error!("{why}");
        }
        if self.recorder.is_some() {
            let s = &mut self.shell.settings;
            let unfinished = interrupted(&s.projects, &s.recent);
            // Finishes and keeps it.
            self.recorder = None;
            // Nobody opens it now, and the first screen only shows what is in the list.
            let kept = |p: &PathBuf| pending(p).is_empty() && p.join("project.json").is_file();
            unfinished.into_iter().filter(kept).for_each(|p| s.remember(p));
        }
        if self.shell.settings != self.kept {
            self.write_settings();
        }
        if self.shell.settings.auto_update {
            if let Err(e) = self.update.install(false) {
                tracing::error!("update: {e}");
            }
        }
    }
}

fn file_name(p: &Path) -> String {
    p.file_stem()
        .unwrap_or(p.as_os_str())
        .to_string_lossy()
        .into_owned()
}
/// For the message when there is not even a window.
pub fn cannot_start(why: &str) -> String {
    crate::i18n::set(crate::i18n::from_system());
    tf(K::CannotStart, &[("why", &why)])
}

fn dialog() -> Frame {
    Frame::new()
        .fill(Tokens::BG1)
        .stroke(Stroke::new(1.0, Tokens::BG4))
        .corner_radius(14)
        .inner_margin(24)
}
