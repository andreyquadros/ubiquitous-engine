//! New versions of the installed program: looked for and downloaded while the person works, put in place when they
//! say so or when they leave. `takeo-update` does it; here is when, and what is said about it.

use crate::home::{card, Act};
use crate::i18n::{lang, Lang};
use crate::platform::Platform;
use crate::prefs::Tab;
use crate::said::{said, sentence};
use crate::settings::Settings;
use crate::theme::{display, mono, semibold, Tokens};
use crate::widgets::{button, hairline, progress, row, switch, Kind};
use egui::{vec2, Context, Label, RichText, Sense, Ui};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_update::{Error, Offer, Version};

crate::messages! {
    Version: "Versão {v}", "Version {v}";
    AtHome: "Em desenvolvimento", "In development";
    AtHomeHelp: "Este Takeo foi compilado neste computador. Só os que vêm do instalador se atualizam.", "This Takeo was compiled on this computer. Only the ones from the installer update themselves.";
    Quiet: "Atualizações", "Updates";
    Look: "Procurar atualizações", "Check for updates";
    Looking: "Procurando…", "Checking…";
    Newest: "Você está na versão mais nova", "You have the newest version";
    Found: "A versão {v} está disponível", "Version {v} is available";
    FoundHelp: "São {mb} MB. Você pode continuar trabalhando enquanto baixa.", "{mb} MB. You can go on working while it downloads.";
    Get: "Baixar", "Download";
    Getting: "Baixando a {v}…", "Downloading {v}…";
    GettingHelp: "Você pode continuar trabalhando.", "You can go on working.";
    Ready: "A versão {v} está pronta", "Version {v} is ready";
    ReadyHelp: "Reinicie agora, ou ela entra sozinha quando você fechar o Takeo.", "Restart now, or it takes over by itself when you close Takeo.";
    ReadyByHand: "Ela entra quando você clicar em Reiniciar para atualizar.", "It takes over when you click Restart to update.";
    Restart: "Reiniciar para atualizar", "Restart to update";
    Later: "Depois", "Later";
    Stuck: "Há uma versão nova do Takeo", "There is a new version of Takeo";
    Installer: "Baixar o instalador", "Download the installer";
    Failed: "Não foi possível atualizar", "Could not update";
    Why: "Motivo: {why}.", "Reason: {why}.";
    Again: "Tentar de novo", "Try again";
    Auto: "Atualizar automaticamente", "Update automatically";
    AutoHelp: "Baixa a versão nova enquanto você trabalha e troca quando você fecha o Takeo. Nunca durante uma gravação.", "Downloads the new version while you work and changes to it when you close Takeo. Never during a recording.";
    News: "O que mudou", "What changed";
    NewsOf: "O que muda na {v}", "What changes in {v}";
    Updated: "O Takeo foi atualizado para a {v}", "Takeo was updated to {v}";
    CameBack: "A versão {v} não abriu neste computador", "Version {v} did not open on this computer";
    CameBackHelp: "O Takeo voltou para a {mine} e vai esperar pela próxima.", "Takeo went back to {mine} and will wait for the next one.";
    Seen: "Entendi", "Got it";
}

/// Folder of the newest version. The files that people download by hand never change their names.
pub const ADDRESS: &str =
    "https://github.com/andreyquadros/ubiquitous-engine/releases/download/takeo-continuous";
const INSTALLER: &str = if cfg!(windows) {
    "Takeo-windows-x64-setup.exe"
} else {
    "Takeo-macos-arm64.dmg"
};
/// Starting is work enough.
const FIRST: Duration = Duration::from_secs(10);
const EVERY: Duration = Duration::from_secs(4 * 3600);
/// After a failure, which is almost always the internet.
const SOON: Duration = Duration::from_secs(1800);

/// What the build scripts say about this program.
#[derive(Debug, Clone, Copy)]
pub struct Build {
    pub version: Version,
    /// Of the code, `2026-12-24`.
    pub date: &'static str,
    pub commit: &'static str,
}
impl Build {
    /// `None` when somebody compiled it at home: without a number, nothing is newer or older.
    pub fn this() -> Option<Self> {
        Some(Self {
            version: option_env!("TAKEO_VERSION")?.parse().ok()?,
            date: option_env!("TAKEO_DATE").unwrap_or_default(),
            commit: option_env!("TAKEO_COMMIT").unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub enum State {
    Quiet,
    Looking,
    Newest,
    /// Nothing is downloaded before the person says so.
    Found(Offer),
    /// 0..1
    Getting(Offer, f32),
    Ready(Offer),
    /// There is a new version, but the person has to install it, or do something first.
    Stuck(String),
    Failed(String),
}

/// Said once, after a change of version.
enum News {
    Updated,
    CameBack(Version),
}

struct Job {
    said: Receiver<State>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
    }
}

pub struct Update {
    platform: Arc<dyn Platform>,
    pub build: Option<Build>,
    pub state: State,
    news: Option<News>,
    /// The person has seen that a version is ready and went on.
    later: bool,
    job: Option<Job>,
    /// When to look again.
    pub(crate) next: Instant,
    /// Passes of the window, up to the one that proves that this version works.
    passes: u8,
}
impl Update {
    pub fn new(platform: Arc<dyn Platform>, s: &mut Settings) -> Self {
        let build = platform.build();
        let (mut news, mut state) = (None, State::Quiet);
        if let Some(b) = build {
            match s.last_version.replace(b.version) {
                Some(last) if last < b.version => news = Some(News::Updated),
                // The versions before this one did not write it down.
                None if s.onboarded => {
                    news = Some(News::Updated);
                    platform.forget_permissions();
                }
                _ => {}
            }
            match platform.failed_update().filter(|f| f.new) {
                Some(f) if f.needs_the_person => state = State::Stuck(said(f.why)),
                Some(f) => news = Some(News::CameBack(f.version)),
                None => {}
            }
        }
        Self {
            platform,
            build,
            state,
            news,
            later: false,
            job: None,
            next: Instant::now() + FIRST,
            passes: 0,
        }
    }

    /// On every pass. `calm`: nothing is being recorded or exported.
    pub fn poll(&mut self, ctx: &Context, automatic: bool, calm: bool) {
        if self.build.is_none() {
            return;
        }
        if self.passes == 0 {
            self.passes = 1;
            ctx.request_repaint();
        } else if self.passes == 1 {
            // The first one is over, so there is a window with something in it.
            self.passes = 2;
            let p = self.platform.clone();
            std::thread::spawn(move || p.update_settled());
        }
        while let Some(job) = &self.job {
            match job.said.try_recv() {
                Ok(s) => self.state = s,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.job = None;
                    self.next = Instant::now()
                        + match self.state {
                            State::Failed(_) => SOON,
                            // Stopped or left there by the person: it goes on as soon as they turn it on.
                            State::Quiet | State::Found(_) => Duration::ZERO,
                            _ => EVERY,
                        };
                }
            }
        }
        if !automatic || !calm || matches!(self.state, State::Ready(_) | State::Stuck(_)) {
            return;
        }
        match self.next.saturating_duration_since(Instant::now()) {
            Duration::ZERO => self.start(ctx, None, true, false),
            left => ctx.request_repaint_after(left),
        }
    }

    /// Looks for a version, unless it is already known, and downloads it if `get`. `insist`: also one that did not
    /// work here before.
    fn start(&mut self, ctx: &Context, known: Option<Offer>, get: bool, insist: bool) {
        let (tx, said) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (p, ctx, stop) = (self.platform.clone(), ctx.clone(), cancel.clone());
        std::thread::spawn(move || {
            let mut say = |s| {
                let _ = tx.send(s);
                ctx.request_repaint();
            };
            let last = find(&*p, known, get, insist, &mut say, &stop);
            say(last);
        });
        self.job = Some(Job { said, cancel });
    }
    /// Gives the computer and the internet back. What was already downloaded is kept for the next time.
    pub fn stop(&self) {
        if let Some(j) = &self.job {
            j.cancel.store(true, Relaxed);
        }
    }
    /// The program changes when it ends. Does nothing when there is no version ready.
    pub fn install(&mut self, relaunch: bool) -> takeo_update::Result<()> {
        let State::Ready(offer) = &self.state else {
            return Ok(());
        };
        self.platform.install_update(offer.version, relaunch)?;
        self.state = State::Quiet;
        Ok(())
    }

    /// `Versão 0.1.42`
    pub fn name(&self) -> String {
        self.build
            .map_or(t(K::AtHome).into(), |b| tf(K::Version, &[("v", &b.version)]))
    }
    /// Something is waiting for the person, who already knows it.
    pub fn waits(&self) -> bool {
        self.later && matches!(self.state, State::Ready(_) | State::Stuck(_))
    }
}

/// All the work, away from the window. Returns how it ended.
fn find(
    p: &dyn Platform,
    known: Option<Offer>,
    get: bool,
    insist: bool,
    say: &mut dyn FnMut(State),
    cancel: &AtomicBool,
) -> State {
    let offer = match known {
        Some(o) => o,
        None => {
            say(State::Looking);
            match p.look_for_update() {
                Ok(None) => return State::Newest,
                Ok(Some(o)) => o,
                Err(e) => return failed(&e, e.needs_the_person()),
            }
        }
    };
    if !get {
        return State::Found(offer);
    }
    if let Some(f) = p
        .failed_update()
        .filter(|f| f.version == offer.version && !insist)
    {
        return failed(f.why, f.needs_the_person);
    }
    say(State::Getting(offer.clone(), 0.0));
    let mut shown = 0;
    let mut progress = |now: u64, total: u64| {
        // A hundred updates are enough for a bar.
        if now < shown || now - shown > total / 100 {
            shown = now;
            say(State::Getting(offer.clone(), now as f32 / total.max(1) as f32));
        }
    };
    match p.get_update(&offer, &mut progress, cancel) {
        Ok(()) => State::Ready(offer),
        Err(Error::Fetch(takeo_fetch::Error::Cancelled)) => State::Quiet,
        Err(e) => failed(&e, e.needs_the_person()),
    }
}
fn failed(why: impl std::fmt::Display, needs_the_person: bool) -> State {
    tracing::warn!("update: {why}");
    match needs_the_person {
        true => State::Stuck(said(why)),
        false => State::Failed(said(why)),
    }
}

// ------------------------------------------------------------------------------------------- first screen

/// Above the projects, when there is something to say.
pub fn banner(ui: &mut Ui, u: &mut Update, automatic: bool) -> Option<Act> {
    let mine = u.build?.version;
    let (title, help, yes, no) = match (&u.news, &u.state) {
        (Some(News::Updated), _) => (
            tf(K::Updated, &[("v", &mine)]),
            String::new(),
            t(K::News),
            K::Seen,
        ),
        (Some(News::CameBack(v)), _) => {
            let help = tf(K::CameBackHelp, &[("mine", &mine)]);
            (tf(K::CameBack, &[("v", v)]), help, "", K::Seen)
        }
        (None, _) if u.later => return None,
        (None, State::Ready(o)) => {
            let help = t(ready_help(automatic)).into();
            (tf(K::Ready, &[("v", &o.version)]), help, t(K::Restart), K::Later)
        }
        (None, State::Stuck(why)) => (t(K::Stuck).into(), sentence(why), t(K::Installer), K::Later),
        _ => return None,
    };
    let yes = card(ui, &title, &help, yes, t(no));
    ui.add_space(20.0);
    let yes = yes?;
    if u.news.take().is_some() {
        return yes.then_some(Act::Settings(Tab::About));
    }
    if !yes {
        u.later = true;
        return None;
    }
    if matches!(u.state, State::Ready(_)) {
        return Some(Act::Restart);
    }
    installer(ui.ctx());
    None
}
fn ready_help(automatic: bool) -> K {
    match automatic {
        true => K::ReadyHelp,
        false => K::ReadyByHand,
    }
}
fn installer(ctx: &Context) {
    ctx.open_url(egui::OpenUrl::new_tab(format!("{ADDRESS}/{INSTALLER}")));
}

// ------------------------------------------------------------------------------------------------ settings

/// Which version this is, how to have the next one, and what changed. True to restart.
pub fn about(ui: &mut Ui, u: &mut Update, automatic: &mut bool) -> bool {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        crate::brand::show(ui, 46.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(RichText::new(u.name()).font(display(20.0)).color(Tokens::TEXT));
            let detail = u.build.map_or(t(K::AtHomeHelp).into(), |b| {
                format!("{}, {}", day(b.date), b.commit)
            });
            ui.add(Label::new(RichText::new(detail).size(12.5).color(Tokens::TEXT3)).wrap());
        });
    });
    ui.add_space(14.0);
    hairline(ui);
    let mut restart = false;
    if u.build.is_some() {
        restart = state(ui, u, *automatic);
        row(ui, t(K::Auto), t(K::AutoHelp), |ui| {
            if switch(ui, automatic, t(K::Auto)).changed() && !*automatic {
                u.stop();
            }
        });
    }
    let mine = changes(include_str!("../../../CHANGELOG.md"));
    if let State::Found(o) | State::Getting(o, _) | State::Ready(o) = &u.state {
        let next = match lang() {
            Lang::PtBr => &o.notes.pt,
            Lang::En => &o.notes.en,
        };
        let next: Vec<_> = next.lines().filter(|l| !l.is_empty()).collect();
        if !next.is_empty() && next != mine {
            list(ui, &tf(K::NewsOf, &[("v", &o.version)]), &next);
        }
    }
    list(ui, t(K::News), &mine);
    restart
}

/// How it is going, and what can be done now.
fn state(ui: &mut Ui, u: &mut Update, automatic: bool) -> bool {
    let of = |k, o: &Offer| tf(k, &[("v", &o.version)]);
    let (title, help, can) = match &u.state {
        State::Quiet => (t(K::Quiet).into(), String::new(), Some(K::Look)),
        State::Looking => (t(K::Looking).into(), String::new(), None),
        State::Newest => (t(K::Newest).into(), String::new(), Some(K::Look)),
        State::Found(o) => {
            let mb = o.file.bytes.div_ceil(1_000_000);
            (of(K::Found, o), tf(K::FoundHelp, &[("mb", &mb)]), Some(K::Get))
        }
        State::Getting(o, _) => (of(K::Getting, o), t(K::GettingHelp).into(), None),
        State::Ready(o) => (of(K::Ready, o), t(ready_help(automatic)).into(), Some(K::Restart)),
        State::Stuck(why) => (t(K::Stuck).into(), sentence(why), Some(K::Installer)),
        State::Failed(why) => (t(K::Failed).into(), tf(K::Why, &[("why", why)]), Some(K::Again)),
    };
    let clicked = row(ui, &title, &help, |ui| match (can, &u.state) {
        (Some(k), _) => {
            let kind = if k == K::Restart {
                Kind::Primary
            } else {
                Kind::Secondary
            };
            button(ui, kind, "", t(k)).clicked().then_some(k)
        }
        (None, State::Getting(_, part)) => {
            ui.label(
                RichText::new(format!("{:.0}%", part * 100.0))
                    .font(mono(12.0))
                    .color(Tokens::TEXT2),
            );
            progress(ui, *part, 160.0, &title);
            None
        }
        (None, _) => {
            ui.add(egui::Spinner::new().size(20.0).color(Tokens::FOCUS));
            None
        }
    });
    match clicked {
        Some(K::Look | K::Again) => u.start(ui.ctx(), None, automatic, true),
        Some(K::Get) => {
            if let State::Found(o) = &u.state {
                u.start(ui.ctx(), Some(o.clone()), true, true);
            }
        }
        Some(K::Installer) => installer(ui.ctx()),
        _ => {}
    }
    clicked == Some(K::Restart)
}

/// `2026-12-24` as people write it.
fn day(date: &str) -> String {
    match (lang(), date.parse::<chrono::NaiveDate>()) {
        (Lang::PtBr, Ok(d)) => d.format("%d/%m/%Y").to_string(),
        _ => date.into(),
    }
}
/// The newest part of the file, which is about this version, in the language of the interface.
fn changes(file: &str) -> Vec<&str> {
    let part = file.lines().skip_while(|l| !l.starts_with("## ")).skip(1);
    let part = part.take_while(|l| !l.starts_with("## "));
    let mut of = Lang::PtBr;
    let mine = part.filter(|l| {
        if *l == "### English" {
            of = Lang::En;
            return false;
        }
        !l.is_empty() && of == lang()
    });
    mine.collect()
}
fn list(ui: &mut Ui, title: &str, lines: &[&str]) {
    ui.add_space(24.0);
    ui.label(RichText::new(title).font(semibold(14.0)).color(Tokens::TEXT));
    ui.add_space(2.0);
    for l in lines {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let (r, _) = ui.allocate_exact_size(vec2(5.0, 19.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 2.0, Tokens::TEXT3);
            let text = RichText::new(l.trim_start_matches("- ")).size(13.5);
            ui.add(Label::new(text.color(Tokens::TEXT2).line_height(Some(19.0))).wrap());
        });
    }
}

#[cfg(test)]
mod tests;
