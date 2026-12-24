//! What a person sees of the versions, from the first look on the internet to the first start of the new one.

use super::*;
use crate::app::{App, Go, Screen};
use crate::fake::{look, speak, until, Fake, Versions};
use crate::tests::{app, appears, everywhere, project};
use eframe::App as _;
use egui::{accesskit::Role, ViewportCommand, ViewportId};
use egui_kittest::{kittest::Queryable, Harness};
use parking_lot::Mutex;
use takeo_update::{Failed, File, Notes};

const OLD: &str = "0.1.42";
const NEW: &str = "0.1.45";

fn v(s: &str) -> Version {
    s.parse().unwrap()
}
fn offer() -> Offer {
    Offer {
        version: v(NEW),
        notes: Notes {
            pt: "- O fundo das gravações pode ser uma paisagem.\n- A câmera ocupa a tela inteira quando você só fala, e volta para o canto quando algo muda na tela.".into(),
            en: "- The background of the recordings can be a landscape.\n- The camera takes the whole screen while you only talk, and goes back to its corner when something changes on the screen.".into(),
        },
        file: File {
            bytes: 48_300_000,
            sha256: String::new(),
            signature: String::new(),
        },
    }
}
/// An installed program, with a newer one on the internet.
fn installed() -> Fake {
    Fake {
        versions: Versions {
            build: Some(Build {
                version: v(OLD),
                date: "2026-12-24",
                commit: "47446ca",
            }),
            offer: Mutex::new(Some(offer())),
            ..Default::default()
        },
        ..Default::default()
    }
}
/// The newer one was tried, and this one is back.
fn gone_back(e: &Error) -> Failed {
    Failed {
        version: v(NEW),
        why: e.to_string(),
        needs_the_person: e.needs_the_person(),
        new: true,
    }
}
/// Somebody who already used this version.
fn settings(lang: Lang) -> Settings {
    Settings {
        last_version: Some(v(OLD)),
        ..crate::tests::settings(lang)
    }
}
fn open(fake: &Arc<Fake>, s: Settings) -> Harness<'static, App> {
    let mut h = app(fake.clone(), s, vec2(1360.0, 840.0), 1.0);
    h.run_steps(3);
    h
}
/// The time to look comes.
fn now(h: &mut Harness<App>) {
    h.state_mut().update.next = Instant::now();
}
fn closes(h: &Harness<App>) -> bool {
    let said = &h.output().viewport_output[&ViewportId::ROOT].commands;
    said.contains(&ViewportCommand::Close)
}
fn is_ready(a: &mut App) -> bool {
    matches!(a.update.state, State::Ready(_))
}

#[test]
fn the_version_is_on_the_first_screen_and_leads_to_the_rest() {
    let _turn = speak(Lang::PtBr);
    let mut h = open(&Arc::new(installed()), settings(Lang::PtBr));
    h.get_by_label("Versão 0.1.42").click();
    h.run_steps(3);
    assert_eq!(h.state().screen, Screen::Settings);
    assert!(h.query_by_label("24/12/2026, 47446ca").is_some());
    assert!(h.query_by_label("O que mudou").is_some());
}

#[test]
fn a_program_built_at_home_says_so_and_never_looks() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(Fake::default());
    let mut h = open(&fake, crate::tests::settings(Lang::PtBr));
    now(&mut h);
    h.run_steps(5);
    h.get_by_label("Em desenvolvimento").click();
    h.run_steps(3);
    assert!(h.query_by_label("Procurar atualizações").is_none());
    assert_eq!(fake.versions.looked.load(Relaxed), 0);
    assert!(!fake.versions.settled.load(Relaxed));
    assert_eq!(h.state().shell.settings.last_version, None);
}

#[test]
fn a_new_version_comes_by_itself_and_takes_over_on_leaving() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(installed());
    let mut h = open(&fake, settings(Lang::PtBr));
    until(&mut h, "it works", |_| fake.versions.settled.load(Relaxed));
    assert_eq!(fake.versions.looked.load(Relaxed), 0, "not while starting");
    now(&mut h);
    until(&mut h, "ready", is_ready);
    h.run_steps(2);
    assert!(h.query_by_label("A versão 0.1.45 está pronta").is_some());
    h.get_by_label("Depois").click();
    h.run_steps(2);
    assert!(h.query_by_label("A versão 0.1.45 está pronta").is_none());
    assert!(h.state().update.waits());
    // Ready is ready: nobody goes on asking.
    now(&mut h);
    h.run_steps(5);
    assert_eq!(fake.versions.looked.load(Relaxed), 1);
    assert!(fake.versions.installed.lock().is_empty());
    h.state_mut().on_exit();
    assert_eq!(*fake.versions.installed.lock(), [(v(NEW), false)]);
}

#[test]
fn restarting_to_update_closes_and_opens_again() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(installed());
    let mut h = open(&fake, settings(Lang::PtBr));
    now(&mut h);
    until(&mut h, "ready", is_ready);
    h.run_steps(2);
    h.get_by_label("Reiniciar para atualizar").click();
    h.step();
    assert!(closes(&h));
    h.state_mut().on_exit();
    assert_eq!(*fake.versions.installed.lock(), [(v(NEW), true)], "once");
}

#[test]
fn a_recording_is_left_alone() {
    let _turn = speak(Lang::PtBr);
    let t = tempfile::tempdir().unwrap();
    let fake = Arc::new(installed());
    let s = Settings {
        projects: t.path().into(),
        ..settings(Lang::PtBr)
    };
    let mut h = open(&fake, s);
    let ctx = h.ctx.clone();
    h.state_mut().go(&ctx, Go::Record(None));
    now(&mut h);
    h.run_steps(10);
    assert_eq!(fake.versions.looked.load(Relaxed), 0);
    // What had begun before it waits too.
    fake.download_waits.store(true, Relaxed);
    let close = |h: &Harness<App>| h.state().recorder.as_ref().unwrap().shared.close();
    close(&h);
    until(&mut h, "getting", |a| {
        matches!(a.update.state, State::Getting(..))
    });
    h.state_mut().go(&ctx, Go::Record(None));
    until(&mut h, "stopped", |a| matches!(a.update.state, State::Quiet));
    h.run_steps(10);
    assert_eq!(fake.versions.looked.load(Relaxed), 1);
    fake.download_waits.store(false, Relaxed);
    close(&h);
    until(&mut h, "ready", is_ready);
}

#[test]
fn without_automatic_updates_the_person_decides_everything() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(installed());
    let mut h = open(&fake, settings(Lang::PtBr));
    let ctx = h.ctx.clone();
    h.state_mut().go(&ctx, Go::Settings(Tab::About));
    h.run_steps(3);
    let automatic = "Atualizar automaticamente";
    h.get_by_role_and_label(Role::Switch, automatic).click();
    h.run_steps(2);
    assert!(!h.state().shell.settings.auto_update);
    now(&mut h);
    h.run_steps(5);
    assert_eq!(fake.versions.looked.load(Relaxed), 0);
    h.get_by_label("Procurar atualizações").click();
    appears(&mut h, "A versão 0.1.45 está disponível");
    assert!(h.query_by_label_contains("49 MB").is_some());
    h.get_by_label("Baixar").click();
    until(&mut h, "ready", is_ready);
    // Closing and opening again is not enough here, so nothing may sound as if it were.
    h.run_steps(2);
    let help = "Ela entra quando você clicar em Reiniciar para atualizar.";
    assert!(h.query_by_label_contains(help).is_some());
    h.state_mut().on_exit();
    assert!(fake.versions.installed.lock().is_empty());
    h.run_steps(2);
    h.get_by_label("Reiniciar para atualizar").click();
    h.run_steps(1);
    assert_eq!(*fake.versions.installed.lock(), [(v(NEW), true)]);
}

#[test]
fn turning_it_off_stops_the_download() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(installed());
    fake.download_waits.store(true, Relaxed);
    let mut h = open(&fake, settings(Lang::PtBr));
    let ctx = h.ctx.clone();
    h.state_mut().go(&ctx, Go::Settings(Tab::About));
    now(&mut h);
    appears(&mut h, "Baixando a 0.1.45…");
    appears(&mut h, "42%");
    let automatic = "Atualizar automaticamente";
    h.get_by_role_and_label(Role::Switch, automatic).click();
    until(&mut h, "stopped", |a| matches!(a.update.state, State::Quiet));
    // On again, it goes on.
    fake.download_waits.store(false, Relaxed);
    h.get_by_role_and_label(Role::Switch, automatic).click();
    until(&mut h, "ready", is_ready);
}

#[test]
fn a_failure_is_explained_and_can_be_tried_again() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(installed());
    let offline = "a conexão falhou; confira a internet";
    *fake.versions.look_fails.lock() = Some(takeo_fetch::Error::Failed(offline.into()).into());
    let mut h = open(&fake, settings(Lang::PtBr));
    now(&mut h);
    until(&mut h, "failed", |a| matches!(a.update.state, State::Failed(_)));
    h.run_steps(2);
    assert!(h.query_by_label_contains("atualizar").is_none(), "nobody asked");
    h.get_by_label("Versão 0.1.42").click();
    appears(&mut h, &format!("Motivo: {offline}."));
    h.get_by_label("Tentar de novo").click();
    until(&mut h, "ready", is_ready);
}

#[test]
fn a_version_that_did_not_work_waits_for_the_next_one() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(installed());
    *fake.versions.failed.lock() = Some(gone_back(&Error::Silent));
    let mut h = open(&fake, settings(Lang::PtBr));
    assert!(h
        .query_by_label("A versão 0.1.45 não abriu neste computador")
        .is_some());
    h.get_by_label("Entendi").click();
    h.run_steps(2);
    assert!(h.query_by_label_contains("não abriu").is_none());
    now(&mut h);
    until(&mut h, "looked", |a| matches!(a.update.state, State::Failed(_)));
    // Only when it is asked for.
    h.get_by_label("Versão 0.1.42").click();
    h.run_steps(3);
    h.get_by_label("Tentar de novo").click();
    until(&mut h, "ready", is_ready);
}

/// There is nothing wrong with the version, and waiting for the next one would not help.
#[test]
fn a_change_that_was_refused_offers_the_installer() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(installed());
    let e = Error::Locked("/Applications/Takeo.app".into());
    *fake.versions.failed.lock() = Some(gone_back(&e));
    let why = e.to_string();
    // At once in the first start after it, and when the version is found again in the ones that follow.
    for first in [true, false] {
        let mut h = open(&fake, settings(Lang::PtBr));
        assert_eq!(h.query_by_label(&why).is_some(), first);
        now(&mut h);
        appears(&mut h, &why);
        assert!(h.query_by_label("Baixar o instalador").is_some());
        assert!(h.query_by_label_contains("não abriu").is_none());
    }
}

#[test]
fn a_program_that_cannot_change_says_what_to_do() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(installed());
    *fake.versions.get_fails.lock() = Some(Error::DiskImage);
    let mut h = open(&fake, settings(Lang::PtBr));
    now(&mut h);
    appears(&mut h, "Arraste-o para a pasta Aplicativos");
    h.get_by_label("Baixar o instalador").click();
    h.step();
    let opened = h.output().platform_output.commands.iter().any(|c| match c {
        egui::OutputCommand::OpenUrl(o) => o.url == format!("{ADDRESS}/{INSTALLER}"),
        _ => false,
    });
    assert!(opened);
    h.state_mut().on_exit();
    assert!(fake.versions.installed.lock().is_empty());
}

#[test]
fn a_change_of_version_is_said_once() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(installed());
    let s = Settings {
        last_version: Some(v("0.1.9")),
        ..settings(Lang::PtBr)
    };
    let mut h = open(&fake, s);
    let updated = "O Takeo foi atualizado para a 0.1.42";
    assert!(h.query_by_label(updated).is_some());
    assert!(!fake.versions.permissions_forgotten.load(Relaxed));
    until(&mut h, "written", |_| !fake.saved.lock().is_empty());
    h.get_by_label("O que mudou").click();
    h.run_steps(3);
    assert_eq!(h.state().prefs.tab, Tab::About);
    h.get_by_label("Voltar").click();
    h.run_steps(3);
    assert!(h.query_by_label(updated).is_none());
    // The next start.
    let s = fake.saved.lock().last().unwrap().clone();
    let h = open(&fake, s);
    assert!(h.query_by_label(updated).is_none());
}

/// Who has a version from before the updates installs this one by hand, for the last time.
#[test]
fn the_permissions_of_the_first_versions_are_asked_again() {
    let _turn = speak(Lang::PtBr);
    for (used, asked) in [(true, true), (false, false)] {
        let fake = Arc::new(installed());
        let s = Settings {
            last_version: None,
            onboarded: used,
            ..settings(Lang::PtBr)
        };
        let h = open(&fake, s);
        assert_eq!(fake.versions.permissions_forgotten.load(Relaxed), asked);
        assert_eq!(h.query_by_label_contains("foi atualizado").is_some(), asked);
    }
}

#[test]
fn the_list_of_changes_has_both_languages() {
    let _turn = speak(Lang::PtBr);
    let file = include_str!("../../../../CHANGELOG.md");
    let pt = changes(file);
    crate::i18n::set(Lang::En);
    let en = changes(file);
    assert_eq!(pt.len(), en.len());
    assert!(
        !pt.is_empty() && pt.iter().chain(&en).all(|l| l.starts_with("- ")),
        "{pt:?} {en:?}"
    );
    // Git may have changed the ends of the lines, and the older parts are not of this version.
    let two = "# T\r\n\r\n## B\r\n\r\n- dois\r\n\r\n### English\r\n\r\n- two\r\n\r\n## A\r\n\r\n- um\r\n";
    assert_eq!(changes(two), ["- two"]);
}

#[test]
fn how_it_looks() {
    let t = tempfile::tempdir().unwrap();
    let recent: Vec<_> = ["Aula 3", "Tour do site", "Demonstração do produto"]
        .iter()
        .map(|n| project(t.path(), n, 83))
        .collect();
    everywhere(|lang, size, ppp, name| {
        let mut s = settings(lang);
        s.recent = recent.clone();
        s.projects = t.path().into();
        let states = [
            ("quiet", State::Quiet),
            ("looking", State::Looking),
            ("newest", State::Newest),
            ("found", State::Found(offer())),
            ("getting", State::Getting(offer(), 0.42)),
            ("ready", State::Ready(offer())),
            ("stuck", State::Stuck(said(Error::Locked("/Applications".into())))),
            ("failed", State::Failed(said("a conexão foi interrompida"))),
        ];
        let mut h = app(Arc::new(installed()), s.clone(), size, ppp);
        for (what, state) in states {
            h.state_mut().update.state = state;
            if matches!(what, "ready" | "stuck") {
                h.state_mut().screen = Screen::Home;
                h.run_steps(4);
                look(&mut h, &format!("update-home-{what}-{name}"));
            }
            h.state_mut().screen = Screen::Settings;
            h.state_mut().prefs.tab = Tab::About;
            h.run_steps(4);
            look(&mut h, &format!("update-about-{what}-{name}"));
        }
        h.state_mut().screen = Screen::Home;
        h.state_mut().update.later = true;
        h.state_mut().update.state = State::Ready(offer());
        h.run_steps(4);
        look(&mut h, &format!("update-home-later-{name}"));
        let fake = installed();
        *fake.versions.failed.lock() = Some(gone_back(&Error::Silent));
        let mut h = app(Arc::new(fake), s.clone(), size, ppp);
        h.run_steps(4);
        look(&mut h, &format!("update-home-back-{name}"));

        // The first time, with nothing recorded yet.
        s.recent.clear();
        s.projects = "/projetos".into();
        s.last_version = Some(v("0.1.9"));
        let mut h = app(Arc::new(installed()), s.clone(), size, ppp);
        h.run_steps(4);
        look(&mut h, &format!("update-home-updated-{name}"));
        let mut h = app(Arc::default(), s, size, ppp);
        h.run_steps(4);
        look(&mut h, &format!("update-home-built-{name}"));
    });
}
