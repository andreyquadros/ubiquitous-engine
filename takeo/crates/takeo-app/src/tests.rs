//! The shell seen from outside: every screen in both languages, and the paths a person takes between them.

use crate::app::{App, Go, Notice, Screen, Work};
use crate::fake::{look, speak, until, Fake};
use crate::i18n::Lang;
use crate::onboarding::Page;
use crate::platform::Platform;
use crate::prefs::Tab;
use crate::recorder::hotkeys::Action;
use crate::settings::{Settings, SpeechMode};
use crate::widgets::Tone;
use egui::{accesskit::Role, vec2, Key, Modifiers, Vec2};
use egui_kittest::{kittest::Queryable, Harness};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Instant;
use takeo_capture::Permission;
use takeo_core::model::{Clip, Project};
use takeo_core::time::SEC;
use takeo_engine::ProjectDir;

const SIZES: [(&str, Vec2, f32); 3] = [
    ("", vec2(1360.0, 840.0), 1.0),
    ("-min", vec2(960.0, 600.0), 1.0),
    ("-2x", vec2(1360.0, 840.0), 2.0),
];
const LANGS: [(&str, Lang); 2] = [("pt", Lang::PtBr), ("en", Lang::En)];

fn settings(lang: Lang) -> Settings {
    Settings {
        lang: Some(lang),
        onboarded: true,
        projects: "/projetos".into(),
        ..Default::default()
    }
}
fn app(fake: Arc<Fake>, s: Settings, size: Vec2, ppp: f32) -> Harness<'static, App> {
    let platform: Arc<dyn Platform> = fake;
    Harness::builder()
        .with_size(size)
        .with_pixels_per_point(ppp)
        .wgpu()
        .build_eframe(move |cc| App::with(cc, platform, s).expect("app"))
}
fn project(parent: &Path, name: &str, seconds: i64) -> PathBuf {
    let dir = parent.join(format!("{name}.takeo"));
    std::fs::create_dir_all(&dir).unwrap();
    let p = Project {
        name: name.into(),
        clips: vec![Clip::take("t", 0, seconds * SEC)],
        ..Default::default()
    };
    std::fs::write(dir.join("project.json"), serde_json::to_vec(&p).unwrap()).unwrap();
    dir
}
/// Waits for words to be on the screen.
fn appears(h: &mut Harness<App>, text: &str) {
    for _ in 0..600 {
        h.run_steps(1);
        if h.query_all_by_label_contains(text).next().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("never said: {text}");
}
/// For each language and size, with a name for the pictures.
fn everywhere(mut f: impl FnMut(Lang, Vec2, f32, &str)) {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        for (s, size, ppp) in SIZES {
            f(lang, size, ppp, &format!("{l}{s}"));
        }
    }
}

#[test]
fn the_first_steps() {
    everywhere(|lang, size, ppp, name| {
        let fake = Arc::new(Fake {
            asks: true,
            ..Default::default()
        });
        *fake.denied.lock() = vec![Permission::Camera, Permission::Input];
        let s = Settings {
            onboarded: false,
            ..settings(lang)
        };
        let mut h = app(fake, s, size, ppp);
        for p in [Page::Welcome, Page::Permissions, Page::Voice, Page::Done] {
            h.state_mut().onboarding.go(p);
            h.run_steps(3);
            look(&mut h, &format!("first-{p:?}-{name}"));
        }
    });
}

#[test]
fn the_projects() {
    let t = tempfile::tempdir().unwrap();
    let names = [
        "Aula 3: funções e closures",
        "Demonstração do produto",
        "Tutorial de instalação",
        "Reunião com a equipe de vendas sobre o novo painel",
        "Tour do site",
        "Teste rápido",
        "Aula 4",
    ];
    let mut recent: Vec<PathBuf> = names
        .iter()
        .enumerate()
        .map(|(i, n)| project(t.path(), n, 40 + 95 * i as i64))
        .collect();
    recent.insert(3, t.path().join("Apagado.takeo"));
    std::fs::write(recent[6].join("project.json"), "{").unwrap();
    let lost = t.path().join("Gravação 22 dez 2026 14h05.takeo");
    std::fs::create_dir_all(&lost).unwrap();
    std::fs::write(lost.join("take-1-recording"), "").unwrap();
    everywhere(|lang, size, ppp, name| {
        let mut h = app(Arc::default(), settings(lang), size, ppp);
        h.run_steps(3);
        look(&mut h, &format!("home-empty-{name}"));
        let s = Settings {
            recent: recent.clone(),
            projects: t.path().into(),
            ..settings(lang)
        };
        let mut h = app(Arc::default(), s, size, ppp);
        until(&mut h, "covers", |a| {
            a.library.entries.iter().filter(|e| e.cover.is_some()).count() == 6
                && a.library.interrupted.len() == 1
        });
        h.run_steps(2);
        look(&mut h, &format!("home-{name}"));
        h.input_mut().hovered_files.push(Default::default());
        h.run_steps(3);
        look(&mut h, &format!("home-drop-{name}"));
    });
}

#[test]
fn the_settings() {
    everywhere(|lang, size, ppp, name| {
        let fake = Arc::new(Fake::default());
        fake.installed.lock().push("small".into());
        fake.download_waits.store(true, Relaxed);
        let mut s = settings(lang);
        s.ai.enabled = true;
        s.brand.name = "Canal da Ana".into();
        let mut h = app(fake.clone(), s, size, ppp);
        h.state_mut().screen = Screen::Settings;
        for tab in crate::prefs::TABS {
            h.state_mut().prefs.tab = tab;
            if tab == Tab::Keys {
                h.state_mut().prefs.listening = Some(Action::Pen);
            }
            h.run_steps(4);
            if tab == Tab::Voice {
                let download = if lang == Lang::PtBr { "Baixar" } else { "Download" };
                h.query_all_by_label(download).next().unwrap().click();
                h.run_steps(6);
                std::thread::sleep(std::time::Duration::from_millis(30));
                h.run_steps(3);
            }
            look(&mut h, &format!("prefs-{tab:?}-{name}"));
        }
        fake.download_waits.store(false, Relaxed);
    });
}

/// `run` also fails when something that can be clicked has no name for screen readers.
#[test]
fn messages_and_questions() {
    everywhere(|lang, size, ppp, name| {
        let mut h = app(Arc::default(), settings(lang), size, ppp);
        h.run_steps(2);
        let why = if lang == Lang::En {
            "The recording could not be opened: the disk is full. It was kept in its folder."
        } else {
            "Não foi possível abrir a gravação: o disco está cheio. Ela ficou guardada na pasta dela."
        };
        h.state_mut().notice = Some(Notice {
            tone: Tone::Bad,
            text: why.into(),
            folder: Some("/tmp".into()),
            at: Instant::now(),
        });
        h.run_steps(8);
        look(&mut h, &format!("say-{name}"));
        // It stays until closed.
        assert!(h.query_by_label_contains(why).is_some());
        h.state_mut().notice = None;
        let (_hold, rx) = std::sync::mpsc::channel();
        h.state_mut().work = Some(Work {
            text: if lang == Lang::En {
                "Opening lesson.mp4…"
            } else {
                "Abrindo aula.mp4…"
            }
            .into(),
            rx,
        });
        h.run_steps(8);
        look(&mut h, &format!("work-{name}"));
        h.state_mut().work = None;
        let what = if lang == Lang::En {
            "The video is still being exported."
        } else {
            "O vídeo ainda está sendo exportado."
        };
        h.state_mut().closing = Some(what.into());
        h.run_steps(8);
        look(&mut h, &format!("close-{name}"));
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(h.state().closing.is_none(), "Escape stays in the program");
    });
}

#[test]
fn every_control_has_a_name() {
    let _turn = speak(Lang::PtBr);
    let mut s = settings(Lang::PtBr);
    s.ai.enabled = true;
    let mut h = app(Arc::default(), s, vec2(1360.0, 840.0), 1.0);
    h.run();
    h.state_mut().screen = Screen::Settings;
    for tab in crate::prefs::TABS {
        h.state_mut().prefs.tab = tab;
        h.run_steps(5);
        assert!(h.query_all_by_label_contains("Voltar").count() > 0);
    }
}

#[test]
fn from_the_first_steps_to_the_first_screen() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(Fake {
        asks: true,
        ..Default::default()
    });
    fake.denied.lock().push(Permission::Screen);
    let s = Settings {
        onboarded: false,
        ..settings(Lang::PtBr)
    };
    let mut h = app(fake.clone(), s, vec2(1100.0, 700.0), 1.0);
    h.run_steps(2);
    h.get_by_label("Continuar").click();
    h.run_steps(3);
    // The button of the permission changes what the system answers, and the screen notices by itself.
    h.get_by_label("Abrir ajustes").click();
    until(&mut h, "permission", |_| fake.denied.lock().is_empty());
    std::thread::sleep(std::time::Duration::from_millis(1050));
    h.run_steps(3);
    assert!(h.query_by_label("Abrir ajustes").is_none());
    h.get_by_label("Continuar").click();
    h.run_steps(3);
    h.get_by_role_and_label(Role::Switch, "Não quero legendas")
        .click();
    h.run_steps(2);
    h.get_by_label("Continuar").click();
    h.run_steps(3);
    h.get_by_label("Começar").click();
    h.run_steps(3);
    let a = h.state();
    assert_eq!(a.screen, Screen::Home);
    assert!(a.shell.settings.onboarded);
    assert_eq!(a.shell.settings.speech.mode, SpeechMode::Off);
}

#[test]
fn a_key_is_tested_kept_and_never_written_in_the_settings() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(Fake::default());
    let mut s = settings(Lang::PtBr);
    s.ai.enabled = true;
    let mut h = app(fake.clone(), s, vec2(1360.0, 840.0), 1.0);
    h.state_mut().screen = Screen::Settings;
    h.state_mut().prefs.tab = Tab::Ai;
    h.run_steps(3);
    h.get_by_role(Role::PasswordInput).click();
    h.run_steps(2);
    h.get_by_role(Role::PasswordInput).type_text("sk-secret-1");
    h.run_steps(2);
    h.get_by_label("Salvar e testar").click();
    let provider = h.state().shell.settings.ai.provider;
    until(&mut h, "kept", |_| {
        *fake.keys.lock() == [(provider, "sk-secret-1".to_string())]
    });
    appears(&mut h, "Funcionando com");
    // The second answer of this service is a refusal.
    h.get_by_label("Testar").click();
    appears(&mut h, "recusada");
    let written = serde_json::to_string(&h.state().shell.settings).unwrap();
    assert!(!written.contains("sk-secret"));
    assert!(h.state().shell.ai().is_some());
}

#[test]
fn a_store_that_refuses_the_key_is_said() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(Fake {
        keychain_fails: true,
        ..Default::default()
    });
    let mut s = settings(Lang::PtBr);
    s.ai.enabled = true;
    let mut h = app(fake, s, vec2(1360.0, 840.0), 1.0);
    h.state_mut().screen = Screen::Settings;
    h.state_mut().prefs.tab = Tab::Ai;
    h.run_steps(3);
    h.get_by_role(Role::PasswordInput).click();
    h.run_steps(2);
    h.get_by_role(Role::PasswordInput).type_text("k");
    h.run_steps(2);
    h.get_by_label("Salvar e testar").click();
    h.run_steps(2);
    appears(&mut h, "vale até você fechar");
}

#[test]
fn a_shortcut_is_changed_by_pressing_it() {
    let _turn = speak(Lang::PtBr);
    let mut h = app(Arc::default(), settings(Lang::PtBr), vec2(1360.0, 840.0), 1.0);
    h.state_mut().screen = Screen::Settings;
    h.state_mut().prefs.tab = Tab::Keys;
    h.run_steps(3);
    h.get_by_label_contains("Mudar atalho: Caneta").click();
    h.run_steps(2);
    // Already of "Gravar e parar": refused, and says whose it is.
    let m = Modifiers {
        ctrl: true,
        alt: true,
        ..Modifiers::NONE
    };
    h.key_press_modifiers(m, Key::R);
    h.run_steps(2);
    assert!(h.query_by_label_contains("já é de “Gravar e parar”").is_some());
    assert_eq!(h.state().shell.settings.shortcuts.pen, "ctrl+alt+KeyD");
    h.key_press_modifiers(m, Key::K);
    h.run_steps(2);
    assert_eq!(h.state().shell.settings.shortcuts.pen, "ctrl+alt+KeyK");
    assert_eq!(h.state().prefs.listening, None);
    h.get_by_label("Voltar aos atalhos originais").click();
    h.run_steps(2);
    assert_eq!(h.state().shell.settings.shortcuts, Default::default());
    // Escape leaves the settings when nothing is being changed.
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().screen, Screen::Home);
}

#[test]
fn changes_are_written_once_after_they_settle() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(Fake::default());
    let mut h = app(fake.clone(), settings(Lang::PtBr), vec2(960.0, 600.0), 1.0);
    h.state_mut().screen = Screen::Settings;
    h.state_mut().prefs.tab = Tab::Auto;
    h.run_steps(3);
    for _ in 0..3 {
        h.get_by_role_and_label(Role::Switch, "Zoom automático").click();
        h.run_steps(2);
    }
    assert!(!h.state().shell.settings.auto.zooms, "in force at once");
    assert!(fake.saved.lock().is_empty());
    until(&mut h, "written", |_| !fake.saved.lock().is_empty());
    h.run_steps(5);
    let saved = fake.saved.lock();
    assert_eq!(saved.len(), 1);
    assert!(!saved[0].auto.zooms);
}

#[test]
fn a_dropped_video_becomes_a_project() {
    let _turn = speak(Lang::PtBr);
    let t = tempfile::tempdir().unwrap();
    let video = t.path().join("Minha aula.MP4");
    std::fs::write(&video, vec![1; 3000]).unwrap();
    let s = Settings {
        projects: t.path().join("Takeo"),
        ..settings(Lang::PtBr)
    };
    let mut h = app(Arc::default(), s, vec2(960.0, 600.0), 1.0);
    h.run_steps(2);
    h.state().inbox().send(vec![t.path().join("nada.txt")]).unwrap();
    std::fs::write(t.path().join("nada.txt"), "x").unwrap();
    h.run_steps(3);
    assert!(h.query_by_label_contains("O Takeo abre vídeos").is_some());
    h.state().inbox().send(vec![video]).unwrap();
    until(&mut h, "editor", |a| a.editor.is_some());
    assert_eq!(h.state().screen, Screen::Editor);
    let recent = &h.state().shell.settings.recent;
    assert_eq!(recent.len(), 1);
    assert!(recent[0].join("import-screen.mp4").is_file());
}

#[test]
fn a_project_that_does_not_open_says_why_and_stays_in_the_list() {
    let _turn = speak(Lang::PtBr);
    let t = tempfile::tempdir().unwrap();
    let bad = project(t.path(), "Ruim", 3);
    let s = Settings {
        recent: vec![bad.clone()],
        projects: t.path().into(),
        ..settings(Lang::PtBr)
    };
    let mut h = app(Arc::default(), s, vec2(960.0, 600.0), 1.0);
    until(&mut h, "listed", |a| {
        matches!(a.library.entries[0].found, crate::library::Found::Ready { .. })
    });
    std::fs::write(bad.join("project.json"), "{").unwrap();
    h.get_by_label("Abrir Ruim").click();
    h.run_steps(2);
    appears(&mut h, "Não foi possível abrir Ruim");
    assert!(h.state().editor.is_none());
    assert_eq!(h.state().shell.settings.recent, [bad]);
}

#[test]
fn an_interrupted_recording_is_recovered() {
    let _turn = speak(Lang::PtBr);
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("Gravação.takeo");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("take-1-recording");
    std::fs::write(&marker, "").unwrap();
    std::fs::write(dir.join("take-1-screen.mp4"), vec![0; 9000]).unwrap();
    let s = Settings {
        projects: t.path().into(),
        ..settings(Lang::PtBr)
    };
    let mut h = app(Arc::default(), s, vec2(960.0, 600.0), 1.0);
    until(&mut h, "found", |a| a.library.interrupted.len() == 1);
    h.run_steps(2);
    h.get_by_label("Recuperar").click();
    until(&mut h, "editor", |a| a.editor.is_some());
    assert!(!marker.exists());
    assert!(dir.join("project.json").is_file());
}

#[test]
fn interrupted_recordings_are_looked_for_again_and_wherever_the_project_is() {
    let _turn = speak(Lang::PtBr);
    let (t, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let lost = |dir: &Path| {
        std::fs::write(dir.join("take-1-recording"), "").unwrap();
        std::fs::write(dir.join("take-1-screen.mp4"), vec![0; 9000]).unwrap();
    };
    let (far, near) = (
        project(elsewhere.path(), "Longe", 3),
        project(t.path(), "Perto", 3),
    );
    lost(&far);
    let s = Settings {
        projects: t.path().into(),
        recent: vec![far.clone(), near.clone()],
        ..settings(Lang::PtBr)
    };
    let mut h = app(Arc::default(), s, vec2(960.0, 600.0), 1.0);
    until(&mut h, "found elsewhere", |a| {
        a.library.interrupted == [far.clone()]
    });
    // A recording that ends badly is offered without starting the program again.
    let ctx = h.ctx.clone();
    h.state_mut().go(&ctx, Go::Record(None));
    lost(&near);
    h.state().recorder.as_ref().unwrap().shared.close();
    until(&mut h, "found again", |a| a.library.interrupted.len() == 2);
    assert_eq!(h.state().library.interrupted[0], near);
    h.run_steps(2);
    h.get_all_by_label("Recuperar").next().unwrap().click();
    until(&mut h, "editor", |a| a.editor.is_some());
    until(&mut h, "not offered twice", |a| {
        a.library.interrupted == [far.clone()]
    });
}

#[test]
fn what_the_editor_does_while_more_is_recorded_stays() {
    let _turn = speak(Lang::PtBr);
    let t = tempfile::tempdir().unwrap();
    let path = project(t.path(), "Aula", 3);
    let mut s = Settings {
        projects: t.path().into(),
        ..settings(Lang::PtBr)
    };
    s.record.countdown = 0;
    let mut h = app(Arc::default(), s, vec2(960.0, 600.0), 1.0);
    let ctx = h.ctx.clone();
    h.state_mut().go(&ctx, Go::Open(path.clone()));
    until(&mut h, "editor", |a| a.editor.is_some());
    let dir = ProjectDir { dir: path.clone() };
    h.state_mut().go(&ctx, Go::Record(Some(dir)));
    let sh = h.state().recorder.as_ref().unwrap().shared.clone();
    until(&mut h, "loaded", |_| sh.state().loaded.is_some());
    sh.record();
    until(&mut h, "recording", |_| sh.state().phase.live());
    // A transcription that ends now, for example.
    let rename = |a: &mut App, name: &str| {
        let mut p = a.editor.as_ref().unwrap().project().clone();
        p.name = name.into();
        a.editor.as_mut().unwrap().put(p);
    };
    rename(h.state_mut(), "Saved by the editor");
    let on_disk =
        || -> Project { serde_json::from_slice(&std::fs::read(path.join("project.json")).unwrap()).unwrap() };
    until(&mut h, "saved", |_| on_disk().name == "Saved by the editor");
    sh.stop();
    // Not saved yet when the recording ends.
    rename(h.state_mut(), "Only in memory");
    until(&mut h, "finished", |a| a.recorder.is_none());
    // The automatic edit has already begun and may change the rest.
    for p in [h.state().editor.as_ref().unwrap().project(), &on_disk()] {
        let has = (p.name.as_str(), p.takes.len(), p.clips.len());
        assert_eq!(has, ("Only in memory", 1, 2));
    }
}
