//! The shell seen from outside: every screen in both languages, and the paths a person takes between them.

use crate::app::{App, Go, Next, Notice, Question, Screen, Work};
use crate::fake::{look, speak, until, Fake};
use crate::i18n::Lang;
use crate::onboarding::Page;
use crate::platform::Platform;
use crate::prefs::Tab;
use crate::recorder::hotkeys::Action;
use crate::recorder::Phase;
use crate::settings::{Settings, SpeechMode};
use crate::widgets::Tone;
use eframe::App as _;
use egui::{accesskit::Role, vec2, Key, Modifiers, Vec2};
use egui_kittest::{kittest::Queryable, Harness};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::Permission;
use takeo_core::model::{Clip, MusicTrack, Project, Span};
use takeo_core::time::SEC;
use takeo_core::timeline::TimelineMap;
use takeo_engine::ProjectDir;

const SIZES: [(&str, Vec2, f32); 3] = [
    ("", vec2(1360.0, 840.0), 1.0),
    ("-min", vec2(960.0, 600.0), 1.0),
    ("-2x", vec2(1360.0, 840.0), 2.0),
];
const LANGS: [(&str, Lang); 2] = [("pt", Lang::PtBr), ("en", Lang::En)];

pub(crate) fn settings(lang: Lang) -> Settings {
    Settings {
        lang: Some(lang),
        onboarded: true,
        projects: "/projetos".into(),
        ..Default::default()
    }
}
pub(crate) fn app(fake: Arc<Fake>, s: Settings, size: Vec2, ppp: f32) -> Harness<'static, App> {
    let platform: Arc<dyn Platform> = fake;
    Harness::builder()
        .with_size(size)
        .with_pixels_per_point(ppp)
        .wgpu()
        .build_eframe(move |cc| App::with(cc, platform, s).expect("app"))
}
pub(crate) fn project(parent: &Path, name: &str, seconds: i64) -> PathBuf {
    // Not every name can be a folder on Windows.
    let dir = parent.join(format!("{}.takeo", name.replace(':', "")));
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
pub(crate) fn appears(h: &mut Harness<App>, text: &str) {
    for _ in 0..600 {
        h.run_steps(1);
        if h.query_all_by_label_contains(text).next().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("never said: {text}");
}
/// Also from the Dock or the taskbar.
pub(crate) fn comes_to_front(h: &Harness<App>) {
    let said = &h.output().viewport_output[&egui::ViewportId::ROOT].commands;
    use egui::ViewportCommand::{Focus, Minimized};
    let restored = said.iter().position(|c| *c == Minimized(false));
    let focused = said.iter().position(|c| *c == Focus);
    assert!(restored.is_some() && restored < focused, "{said:?}");
}
/// For each language and size, with a name for the pictures.
pub(crate) fn everywhere(mut f: impl FnMut(Lang, Vec2, f32, &str)) {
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
        // What goes with the captions is said there.
        h.state_mut().onboarding.go(Page::Voice);
        h.run_steps(3);
        let (none, lost) = match lang {
            Lang::PtBr => ("Não quero legendas", "sem destaques animados"),
            _ => ("I don't want captions", "no animated highlights"),
        };
        assert!(h.query_by_label_contains(lost).is_none());
        h.get_by_role_and_label(Role::Switch, none).click();
        h.run_steps(6);
        assert!(h.query_by_label_contains(lost).is_some());
        look(&mut h, &format!("first-Voice-without-{name}"));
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
        h.state_mut().closing = Some(Question {
            what: what.into(),
            unsaved: false,
            then: Next::Close,
        });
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
fn the_reminders_are_turned_off_in_the_settings_too() {
    let _turn = speak(Lang::PtBr);
    let mut h = app(Arc::default(), settings(Lang::PtBr), vec2(1360.0, 840.0), 1.0);
    h.state_mut().screen = Screen::Settings;
    h.state_mut().prefs.tab = Tab::Recording;
    h.run_steps(3);
    assert!(h.state().shell.settings.record.remind);
    h.get_by_role_and_label(Role::Switch, "Avisar quando algo ficar de fora")
        .click();
    h.run_steps(2);
    assert!(!h.state().shell.settings.record.remind);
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
fn a_damaged_voice_model_can_be_removed_and_downloaded_again() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(Fake::default());
    fake.installed.lock().push("turbo".into());
    fake.remove_fails.store(true, Relaxed);
    let mut h = app(fake.clone(), settings(Lang::PtBr), vec2(1360.0, 840.0), 1.0);
    h.state_mut().screen = Screen::Settings;
    h.state_mut().prefs.tab = Tab::Voice;
    h.run_steps(3);
    assert_eq!(h.query_all_by_label("Baixar").count(), 2);
    h.get_by_label("Remover modelo: Equilibrado").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("arquivo em uso").is_some());
    fake.remove_fails.store(false, Relaxed);
    h.get_by_label("Remover modelo: Equilibrado").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("arquivo em uso").is_none());
    assert!(fake.installed.lock().is_empty());
    assert_eq!(h.query_all_by_label("Baixar").count(), 3);
}

#[test]
fn the_voice_is_only_said_to_stay_when_it_stays() {
    let _turn = speak(Lang::PtBr);
    let mut s = settings(Lang::PtBr);
    s.ai.enabled = true;
    s.ai.provider = takeo_ai::Provider::OpenAi;
    let mut h = app(Arc::default(), s, vec2(1360.0, 840.0), 1.0);
    h.state_mut().screen = Screen::Settings;
    h.state_mut().prefs.tab = Tab::Ai;
    h.run_steps(3);
    let stays = "a câmera e o som não são enviados";
    assert!(h.query_by_label_contains(stays).is_some());
    h.state_mut().shell.settings.speech.mode = SpeechMode::Cloud;
    h.run_steps(2);
    assert!(h.query_by_label_contains(stays).is_none());
    assert!(h.query_by_label_contains("O som da sua voz também").is_some());
    // This service does not transcribe, so nothing is heard there.
    h.state_mut().shell.settings.ai.provider = takeo_ai::Provider::Anthropic;
    h.run_steps(2);
    assert!(h.query_by_label_contains(stays).is_some());
}

#[test]
fn the_key_of_one_server_is_not_sent_to_another() {
    let _turn = speak(Lang::PtBr);
    let fake = Arc::new(Fake::default());
    let (ours, theirs) = ("https://openrouter.ai/api/v1", "https://colega.example/v1");
    let mut s = settings(Lang::PtBr);
    s.ai.enabled = true;
    s.ai.provider = takeo_ai::Provider::Compatible;
    s.ai.base_url = ours.into();
    let mut h = app(fake.clone(), s, vec2(1360.0, 840.0), 1.0);
    h.state_mut().screen = Screen::Settings;
    h.state_mut().prefs.tab = Tab::Ai;
    h.run_steps(3);
    h.get_by_role(Role::PasswordInput).click();
    h.run_steps(2);
    h.get_by_role(Role::PasswordInput).type_text("sk-or-1");
    h.run_steps(2);
    h.get_by_label("Salvar e testar").click();
    appears(&mut h, "Funcionando com");

    h.state_mut().shell.settings.ai.base_url = theirs.into();
    h.run_steps(2);
    assert_eq!(h.state().shell.ai().unwrap().key, "");
    assert!(h
        .query_by_label_contains("A chave guardada é de https://openrouter.ai")
        .is_some());
    h.get_by_label("Testar").click();
    until(&mut h, "tested", |_| fake.sent.lock().len() == 2);
    let sent = fake.sent.lock().clone();
    assert_eq!(sent[0], (ours.to_owned(), "sk-or-1".to_owned()));
    assert_eq!(sent[1], (theirs.to_owned(), String::new()));

    // Back to the first address it is still there.
    h.state_mut().shell.settings.ai.base_url = "https://openrouter.ai/api/v1/".into();
    assert_eq!(h.state().shell.ai().unwrap().key, "sk-or-1");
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
fn the_settings_say_when_the_camera_takes_the_screen() {
    use crate::prefs::{t, K};
    for (_, lang) in LANGS {
        let _turn = speak(lang);
        let mut h = app(Arc::default(), settings(lang), vec2(1360.0, 1500.0), 1.0);
        h.state_mut().screen = Screen::Settings;
        h.state_mut().prefs.tab = Tab::Auto;
        h.run_steps(3);
        let auto = |h: &Harness<App>| h.state().shell.settings.auto.clone();
        assert!(auto(&h).talk_full);
        h.get_by_label(&format!("{}: 15 s", t(K::MouseStill))).click();
        h.run_steps(3);
        assert_eq!(auto(&h).talk_after, 15 * SEC);
        h.get_by_role_and_label(Role::Switch, t(K::Talk)).click();
        h.run_steps(3);
        assert!(!auto(&h).talk_full);
        assert!(h.query_by_label(t(K::MouseStill)).is_none());
        // It is one of the ways of moving the camera.
        h.get_by_role_and_label(Role::Switch, t(K::Layouts)).click();
        h.run_steps(3);
        assert!(h.query_by_role_and_label(Role::Switch, t(K::Talk)).is_none());
    }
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
fn starting_it_again_brings_the_window_back_even_minimised() {
    let _turn = speak(Lang::PtBr);
    let mut h = app(Arc::default(), settings(Lang::PtBr), vec2(960.0, 600.0), 1.0);
    h.run_steps(2);
    h.state().inbox().send(vec![]).unwrap();
    h.step();
    comes_to_front(&h);
}

#[test]
fn a_window_in_full_screen_is_out_of_it_before_it_hides_to_record() {
    use egui::{ViewportCommand, ViewportId};
    let _turn = speak(Lang::PtBr);
    let full = |h: &mut Harness<App>, on| {
        let all = &mut h.input_mut().viewports;
        all.entry(ViewportId::ROOT).or_default().fullscreen = Some(on);
    };
    let said = |h: &Harness<App>| h.output().viewport_output[&ViewportId::ROOT].commands.clone();
    let asked_from = |another: bool| {
        let mut h = app(Arc::default(), settings(Lang::PtBr), vec2(960.0, 600.0), 1.0);
        full(&mut h, true);
        let all = &mut h.input_mut().viewports;
        all.entry(ViewportId::ROOT).or_default().occluded = Some(another);
        h.run_steps(2);
        let (ctx, asked) = (h.ctx.clone(), Instant::now());
        h.state_mut().go(&ctx, Go::Record(None));
        h.step();
        (h, asked)
    };
    // The shortcut, in a program that is on another desktop: the system would leave it to come here.
    let (h, _) = asked_from(true);
    assert_eq!(said(&h), [ViewportCommand::Visible(false)]);
    let (mut h, asked) = asked_from(false);
    let ctx = h.ctx.clone();
    assert_eq!(said(&h), [ViewportCommand::Fullscreen(false)]);
    // The window says so as soon as it is asked, and the Mac has only begun.
    full(&mut h, false);
    h.state_mut().go(&ctx, Go::Record(None));
    let hides = |mut h: Harness<App>, from: Instant| {
        while said(&h) != [ViewportCommand::Visible(false)] {
            assert!(from.elapsed().as_secs() < 30, "{:?}", said(&h));
            std::thread::sleep(Duration::from_millis(5));
            h.step();
        }
        assert!(from.elapsed().as_millis() > 1000, "{:?}", from.elapsed());
        assert!(h.state().recorder.is_some());
    };
    hides(h, asked);
    // The person has just left it with a key.
    let mut h = app(Arc::default(), settings(Lang::PtBr), vec2(960.0, 600.0), 1.0);
    full(&mut h, true);
    let left = Instant::now();
    h.run_steps(2);
    full(&mut h, false);
    let ctx = h.ctx.clone();
    h.state_mut().go(&ctx, Go::Record(None));
    h.step();
    hides(h, left);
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
fn a_project_that_had_to_be_repaired_says_so_until_it_is_read() {
    let _turn = speak(Lang::PtBr);
    let t = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake::default());
    *fake.notes.lock() = [
        "O projeto foi recuperado da cópia de segurança.",
        "b",
        "c",
        "d",
        "e",
    ]
    .map(String::from)
    .to_vec();
    let s = Settings {
        projects: t.path().into(),
        ..settings(Lang::PtBr)
    };
    let mut h = app(fake, s, vec2(1100.0, 700.0), 1.0);
    h.run_steps(2);
    let dir = project(t.path(), "Aula", 3);
    h.state().inbox().send(vec![dir.clone()]).unwrap();
    until(&mut h, "editor", |a| a.editor.is_some());
    // Long after a passing message would be gone.
    h.state_mut().notice.as_mut().unwrap().at -= std::time::Duration::from_secs(600);
    h.run_steps(3);
    assert!(h
        .query_by_label_contains("recuperado da cópia de segurança")
        .is_some());
    assert!(h.query_by_label_contains("e mais 2").is_some());
    look(&mut h, "repaired");
    assert_eq!(h.state().notice.as_ref().unwrap().folder, Some(dir));
    h.get_by_label("Dispensar").click();
    h.run_steps(2);
    assert!(h.state().notice.is_none());
}

/// It comes at the end of a recording, when the automatic edit begins, which may take minutes.
#[test]
fn what_went_wrong_in_a_recording_is_still_there_after_its_edit() {
    let long = std::time::Duration::from_secs(600);
    let mut said = Notice {
        tone: Tone::Warn,
        text: "O microfone ficou mudo na maior parte da gravação.".into(),
        folder: None,
        at: Instant::now() - long,
    };
    assert_eq!(said.left(false), Some(std::time::Duration::ZERO));
    assert!(said.left(true).unwrap().as_secs() > 5);
    assert!(said.left(false).unwrap().as_secs() > 5, "only now it is read");
    // What went well does not wait, and what is serious waits for the person.
    (said.tone, said.at) = (Tone::Good, Instant::now() - long);
    assert_eq!(said.left(true), Some(std::time::Duration::ZERO));
    said.tone = Tone::Bad;
    assert_eq!(said.left(false), None);
}

/// Three remarks about one recording, or the whole reason of the system.
#[test]
fn a_long_message_is_inside_the_window_with_its_buttons() {
    let long = [
        "O microfone ficou mudo na maior parte da gravação.",
        "O computador tocou som na maior parte da gravação, e ele ficou de fora.",
        "A câmera ficou sem imagem na maior parte da gravação.",
    ]
    .join(" ");
    let _turn = speak(Lang::PtBr);
    for (_, size, ppp) in SIZES {
        let mut h = app(Arc::default(), settings(Lang::PtBr), size, ppp);
        h.run_steps(2);
        h.state_mut().notice = Some(Notice {
            tone: Tone::Bad,
            text: long.clone(),
            folder: Some("/tmp".into()),
            at: Instant::now(),
        });
        h.run_steps(8);
        look(&mut h, &format!("say-long-{}x{ppp}", size.x));
        for what in [long.as_str(), "Mostrar na pasta", "Dispensar"] {
            let r = h.get_by_label(what).rect();
            assert!(h.ctx.content_rect().contains_rect(r), "{what} is at {r:?}");
        }
    }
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

/// The Mac was turned off, or "Quit" came after a click on the controls: no window is left to say how it ended.
#[test]
fn a_recording_that_ends_with_the_program_is_on_the_next_first_screen() {
    let _turn = speak(Lang::PtBr);
    let t = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake::default());
    let mut s = Settings {
        projects: t.path().into(),
        ..settings(Lang::PtBr)
    };
    s.record.countdown = 0;
    // Another one was lost before, and it is still only that.
    let lost = t.path().join("Perdida.takeo");
    std::fs::create_dir(&lost).unwrap();
    std::fs::write(lost.join("take-1-recording"), "").unwrap();
    let mut h = app(fake.clone(), s, vec2(960.0, 600.0), 1.0);
    let ctx = h.ctx.clone();
    h.state_mut().go(&ctx, Go::Record(None));
    let sh = h.state().recorder.as_ref().unwrap().shared.clone();
    until(&mut h, "listed", |_| sh.state().listed);
    sh.record();
    until(&mut h, "recording", |_| sh.state().phase == Phase::Recording);
    h.state_mut().on_exit();
    drop(h);
    let s = fake.saved.lock().last().expect("the settings").clone();
    let mut h = app(fake, s, vec2(960.0, 600.0), 1.0);
    appears(&mut h, "Abrir Gravação");
    let recent = &h.state().shell.settings.recent;
    assert!(recent.len() == 1 && recent[0].join("project.json").is_file());
    until(&mut h, "the other", |a| a.library.interrupted == [lost.clone()]);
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
fn the_camera_chosen_for_every_recording_dresses_only_new_ones() {
    use takeo_core::model::{CameraShape, CameraStyle};
    use takeo_media::synth::{demo_take_with, DemoOptions};
    let t = tempfile::tempdir().unwrap();
    let dir = ProjectDir::create(t.path(), "Aula").unwrap();
    let small = DemoOptions {
        width: 320,
        height: 180,
        fps: 2,
    };
    let take = demo_take_with(&dir.dir, small, &mut |_| {}, &Default::default()).unwrap();
    let mut s = settings(Lang::PtBr);
    s.camera = Some(CameraStyle {
        shape: CameraShape::Wide,
        border: 0.01,
        ..Default::default()
    });
    let add = |project| {
        crate::platform::Native
            .add_take(&dir, project, take.clone(), &s)
            .unwrap()
    };
    let mut p = add(None);
    assert_eq!(Some(&p.camera), s.camera.as_ref());
    p.camera.shape = CameraShape::Circle;
    let more = add(Some(p.clone()));
    assert_eq!((more.takes.len(), &more.camera), (2, &p.camera));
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
    until(&mut h, "listed", |_| sh.state().listed);
    sh.record();
    until(&mut h, "recording", |_| sh.state().phase.live());
    // A transcription that ends now, for example.
    let rename = |a: &mut App, name: &str| {
        let mut p = a.editor.as_ref().unwrap().project().clone();
        p.name = name.into();
        p.music = vec![MusicTrack {
            path: takeo_core::autoedit::MUSIC_BED.into(),
            span: Span::timeline(0, 3 * SEC),
            ..Default::default()
        }];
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
    let whole = |p: &Project| {
        let has = (p.name.as_str(), p.takes.len(), p.clips.len());
        assert_eq!(has, ("Only in memory", 1, 2));
        // It was of the whole video, which has one more recording now.
        let (music, video) = (p.music[0].span.end, TimelineMap::new(p).duration);
        assert!(video > 60 * SEC && music >= video, "{music} of {video}");
    };
    // The automatic edit has already begun, and may have ended.
    whole(h.state().editor.as_ref().unwrap().project());
    whole(&on_disk());
    until(&mut h, "edited", |a| a.editor.as_ref().unwrap().busy().is_none());
    whole(h.state().editor.as_ref().unwrap().project());
}
