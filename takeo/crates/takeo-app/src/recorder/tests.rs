//! The recorder without a system around it: each window drawn alone, and whole recordings on a computer that does
//! not exist.

mod reminders;

use super::*;
use crate::fake::{device, display, look, loud, speak, until, Fake, Said};
use crate::i18n::Lang;
use egui::{vec2, Key, Modifiers, Pos2, Role, Vec2};
use egui_kittest::kittest::{By, NodeT, Queryable};
use egui_kittest::Harness;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use takeo_capture::InkEvent;
use takeo_core::ink::InkTool;

struct Desk {
    fake: Arc<Fake>,
    rec: Option<Recorder>,
    settings: Settings,
    end: Option<Outcome>,
    folder: tempfile::TempDir,
}
type Paint = fn(&mut egui::Ui, &Arc<Shared>);

/// A window of the recorder over something that looks like a desktop.
fn desk(fake: Fake, lang: Lang, size: Vec2, ppp: f32, paint: Paint) -> Harness<'static, Desk> {
    let folder = tempfile::tempdir().unwrap();
    let mut settings = Settings {
        projects: folder.path().into(),
        lang: Some(lang),
        ..Default::default()
    };
    settings.record.countdown = 0;
    settings.record.camera_on = true;
    let desk = Desk {
        fake: Arc::new(fake),
        rec: None,
        settings,
        end: None,
        folder,
    };
    let mut h = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(ppp)
        .with_context_setup(crate::theme::install)
        .wgpu()
        .build_ui_state(
            move |ui, d: &mut Desk| {
                let full = ui.ctx().content_rect();
                let ctx = ui.ctx().clone();
                let rec = d
                    .rec
                    .get_or_insert_with(|| Recorder::open(&ctx, d.fake.clone(), &d.settings, None));
                if d.end.is_none() {
                    d.end = rec.logic(&ctx, &mut d.settings);
                }
                let sh = rec.shared.clone();
                ui.painter()
                    .rect_filled(full, 0, egui::Color32::from_rgb(74, 88, 112));
                ui.scope_builder(egui::UiBuilder::new().max_rect(full), |ui| paint(ui, &sh));
            },
            desk,
        );
    until(&mut h, "listed", |d| {
        d.rec.as_ref().unwrap().shared.state().listed
    });
    h
}
fn shared(h: &Harness<Desk>) -> Arc<Shared> {
    h.state().rec.as_ref().unwrap().shared.clone()
}
fn start(h: &mut Harness<Desk>) -> Arc<Shared> {
    let sh = shared(h);
    sh.record();
    until(h, "recording", |d| {
        d.rec.as_ref().unwrap().phase() == Phase::Recording
    });
    sh
}
fn said(h: &Harness<Desk>) -> Vec<Said> {
    h.state().fake.said.lock().clone()
}
/// How many recordings began.
fn started(f: &Fake) -> usize {
    let all = f.said.lock();
    all.iter().filter(|s| matches!(s, Said::Started(..))).count()
}
const LANGS: [(&str, Lang); 2] = [("pt", Lang::PtBr), ("en", Lang::En)];
const NONE: Paint = |_, _| {};
/// What people have in front of them: the card, and then the controls.
const FRONT: Paint = |ui, sh| {
    let (setup, face, side) = {
        let s = sh.state();
        (
            s.phase == Phase::Setup,
            camera::shown(&s),
            s.prefs.face_size.points(),
        )
    };
    if setup {
        setup::contents(ui, sh);
        return;
    }
    let at = ui.max_rect().min;
    let mut piece = |at, size, contents: fn(&mut egui::Ui, &Shared) -> egui::Response| {
        let r = egui::Rect::from_min_size(at, size);
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| contents(ui, sh));
    };
    piece(at, bar::SIZE, bar::contents);
    if face {
        piece(at + vec2(0.0, 160.0), Vec2::splat(side), camera::contents);
    }
    let told = {
        let s = sh.state();
        notice::Notice::now(&s).filter(|_| notice::wanted(&s))
    };
    if let Some(n) = told {
        let r = egui::Rect::from_min_size(at + vec2(320.0, 160.0), n.size(ui.ctx()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| notice::contents(ui, sh));
    }
};
/// Something on the screen has these words.
fn sees(h: &Harness<Desk>, what: &str) -> bool {
    h.query_all_by_label_contains(what).next().is_some()
}
fn click(h: &mut Harness<Desk>, what: &str) {
    h.get_by_label(what).click();
    h.run_steps(2);
}
/// Nothing is cut by the edge of the window, nor lies where it would not be seen.
fn whole(h: &Harness<Desk>, name: &str, hidden: &[egui::Rect]) {
    let all = h.ctx.content_rect();
    for role in [
        Role::Button,
        Role::RadioButton,
        Role::Switch,
        Role::ComboBox,
        Role::Label,
    ] {
        for n in h.query_all_by_role(role) {
            let (r, n) = (n.rect(), n.accesskit_node());
            let seen = all.contains_rect(r) && !hidden.iter().any(|h| h.intersects(r));
            assert!(seen, "{name}: {:?} {:?} is at {r:?}", n.label(), n.value());
        }
    }
}
/// Where Tab stops, by what is read aloud there, until it comes round.
fn stops(h: &mut Harness<Desk>) -> Vec<String> {
    let (mut ids, mut names) = (vec![], vec![]);
    for _ in 0..60 {
        h.key_press(Key::Tab);
        h.run_steps(2);
        let Some(id) = h.ctx.memory(|m| m.focused()) else {
            continue;
        };
        if ids.contains(&id) {
            break;
        }
        ids.push(id);
        let here = h.query(By::new().predicate(|n| n.is_focused()));
        names.push(here.and_then(|n| n.accesskit_node().label()).unwrap_or_default());
    }
    names
}
/// What is in the folder of the projects.
fn projects(h: &Harness<Desk>) -> Vec<PathBuf> {
    let all = std::fs::read_dir(h.state().folder.path()).unwrap();
    all.flatten().map(|e| e.path()).collect()
}

/// Everything that the card says, in both languages, on a generous display and on the smallest one that has to hold it
/// (1366 x 768 at 150 %).
#[test]
fn the_card_in_every_state() {
    let small = vec2(setup::SIZE.x, 440.0);
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        for (size, ppp, n) in [
            (setup::SIZE, 1.0, "1x"),
            (setup::SIZE, 2.0, "2x"),
            (small, 1.5, "small"),
        ] {
            let mut h = desk(Fake::default(), lang, size, ppp, FRONT);
            let sh = shared(&h);
            until(&mut h, "alive", |_| {
                let s = sh.state();
                s.look == Look::Live && s.picture.is_some()
            });
            let shoot = |h: &mut Harness<Desk>, name: &str| {
                h.run_steps(3);
                let name = format!("card-{name}-{l}-{n}");
                look(h, &name);
                if n != "small" {
                    // Above the line of the button nothing is ever seen, and the last section ends with its margin.
                    let end = setup::SIZE.y - setup::FOOT;
                    let strip = |x, height| {
                        egui::Rect::from_min_max(egui::pos2(x, end - height), egui::pos2(setup::SIZE.x, end))
                    };
                    whole(h, &name, &[strip(0.0, 13.0), strip(480.0, 24.0)]);
                }
            };
            shoot(&mut h, "ready");
            sh.state().adding_to = Some("Aula 3: funções de segundo grau".into());
            sh.state().trial = Some(Trial::Silence);
            sh.state().chime = Some(Chime::Silence);
            shoot(&mut h, "silence");
            let until = Instant::now() + Duration::from_millis(2500);
            sh.state().trial = Some(Trial::Speak { until });
            sh.state().chime = Some(Chime::Playing);
            sh.state().look = Look::Failed;
            shoot(&mut h, "trying");
            sh.state().trial = Some(Trial::Done);
            sh.state().chime = Some(Chime::Heard);
            sh.state().look = Look::Live;
            sh.notice(Tone::Bad, t(K::Gone).into());
            shoot(&mut h, "notice");
            {
                let mut s = sh.state();
                (s.trial, s.chime, s.notice) = (None, None, None);
                s.deaf = true;
                (s.prefs.mode, s.prefs.mic_on) = (Mode::Window, false);
            }
            shoot(&mut h, "window");
            sh.state().deaf = false;
            sh.state().prefs.mode = Mode::Area;
            sh.state().prefs.camera_on = false;
            sh.state().prefs.system_audio = false;
            shoot(&mut h, "area");
            sh.state().prefs = h.state().settings.record.clone();
            sh.state().prefs.camera_on = true;
            sh.state().prefs.system_audio = true;
            sh.state().prefs.mode = Mode::Display;
            *h.state().fake.denied.lock() = vec![Permission::Screen];
            sh.check_permissions();
            sh.look_again();
            shoot(&mut h, "no-screen");
            *h.state().fake.denied.lock() =
                vec![Permission::Screen, Permission::Camera, Permission::Microphone];
            sh.check_permissions();
            sh.state().prefs.mic_on = true;
            shoot(&mut h, "nothing-allowed");
        }
    }
}

/// Its sign is amber, and the words must not say the contrary.
#[test]
fn what_is_broken_is_not_said_to_go_into_the_video() {
    for (_, lang) in LANGS {
        let _turn = speak(lang);
        let fake = Fake {
            camera_fails: true.into(),
            ..Default::default()
        };
        let mut h = desk(fake, lang, setup::SIZE, 1.0, FRONT);
        let sh = shared(&h);
        until(&mut h, "refused", |_| sh.state().look == Look::Failed);
        h.run_steps(2);
        let [camera, both] = match lang {
            Lang::PtBr => [
                "Vai para o vídeo: microfone, som do computador. Com problema: câmera.",
                "Vai para o vídeo: microfone. Com problema: câmera, som do computador.",
            ],
            Lang::En => [
                "Goes into the video: microphone, computer sound. Problem with: camera.",
                "Goes into the video: microphone. Problem with: camera, computer sound.",
            ],
        };
        assert!(sees(&h, camera));
        sh.state().deaf = true;
        h.run_steps(2);
        assert!(sees(&h, both));
    }
}

/// The keys of a Mac have longer names, and whoever changed the shortcut may have chosen more of them.
#[test]
fn the_keys_beside_the_button_cover_nothing() {
    for (_, lang) in LANGS {
        let _turn = speak(lang);
        let mut h = desk(Fake::default(), lang, setup::SIZE, 1.0, FRONT);
        let sh = shared(&h);
        // Elsewhere, what is almost as wide as the Ctrl Option R of a Mac.
        let usual = ["ctrl+alt+Home", "ctrl+alt+KeyR"][usize::from(cfg!(target_os = "macos"))];
        for (keys, fits) in [(usual, true), ("ctrl+alt+shift+super+PageDown", false)] {
            sh.state().shortcuts.set(Action::Record, keys.into());
            h.run_steps(2);
            let options = h.get_by_label(setup::t(setup::K::Options)).rect();
            let keys = sh.state().shortcuts.text(Action::Record);
            let keys = h.query_by_label(&keys).map(|k| k.rect());
            assert!(
                keys.is_none_or(|k| !k.intersects(options)),
                "{lang:?}: {keys:?} over {options:?}"
            );
            assert_eq!(keys.is_some(), fits, "{lang:?}");
        }
    }
}

#[test]
fn the_controls_in_every_state() {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        for ppp in [1.0, 2.0] {
            let mut h = desk(Fake::default(), lang, bar::SIZE, ppp, |ui, sh| {
                bar::contents(ui, sh);
            });
            let sh = shared(&h);
            let shoot = |h: &mut Harness<Desk>, name: &str| {
                h.run_steps(3);
                let name = format!("controls-{name}-{l}-{ppp}");
                look(h, &name);
                whole(h, &name, &[]);
            };
            sh.set_phase(Phase::Countdown {
                until: Instant::now() + Duration::from_millis(2600),
            });
            shoot(&mut h, "countdown");
            sh.set_phase(Phase::Setup);
            start(&mut h);
            shoot(&mut h, "live");
            sh.toggle_board();
            sh.show_face(false);
            shoot(&mut h, "board");
            sh.toggle_board();
            sh.ask(Ask::Discard);
            shoot(&mut h, "discard");
            sh.ask(Ask::Restart);
            shoot(&mut h, "restart");
            sh.state().asking = None;
            {
                let mut s = h.state().fake.status.lock();
                (s.parts, s.elapsed) = (Parts::default(), 3_725_000_000);
            }
            std::thread::sleep(Duration::from_millis(120));
            shoot(&mut h, "alone");
            sh.pause();
            until(&mut h, "paused", |d| d.fake.status.lock().paused);
            h.state().fake.status.lock().warnings = vec!["A câmera foi desconectada.".into()];
            std::thread::sleep(Duration::from_millis(120));
            shoot(&mut h, "paused");
        }
    }
}

#[test]
fn the_pages_of_the_card() {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        for (page, name, thumbs) in [
            (Page::Displays, "displays", 2),
            (Page::Windows, "windows", 5),
            (Page::Options, "options", 0),
        ] {
            for ppp in [1.0, 2.0] {
                let mut h = desk(Fake::default(), lang, setup::SIZE, ppp, FRONT);
                let sh = shared(&h);
                sh.open(Some(page));
                until(&mut h, "pictures", |_| sh.state().thumbs.len() == thumbs);
                h.run_steps(2);
                look(&mut h, &format!("page-{name}-{l}-{ppp}"));
            }
        }
    }
}

#[test]
fn the_image_of_the_person_in_every_size() {
    let _turn = speak(Lang::PtBr);
    for ppp in [1.0, 2.0] {
        let largest = Vec2::splat(FaceSize::Large.points());
        let mut h = desk(Fake::default(), Lang::PtBr, largest, ppp, |ui, sh| {
            let side = sh.state().prefs.face_size.points();
            let r = egui::Rect::from_min_size(ui.max_rect().min, Vec2::splat(side));
            ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| camera::contents(ui, sh));
        });
        let sh = start(&mut h);
        for (size, name) in [
            (FaceSize::Small, "small"),
            (FaceSize::Medium, "medium"),
            (FaceSize::Large, "large"),
        ] {
            sh.state().prefs.face_size = size;
            h.remove_cursor();
            h.run_steps(4);
            look(&mut h, &format!("face-{name}-{ppp}"));
            h.hover_at(egui::pos2(size.points() / 2.0, size.points() / 2.0));
            h.run_steps(4);
            look(&mut h, &format!("face-{name}-near-{ppp}"));
        }
    }
}

const SCREEN: Vec2 = vec2(1440.0, 900.0);
/// Draws with the pointer, like a hand.
fn drag(h: &mut Harness<Desk>, points: &[Pos2]) {
    h.hover_at(points[0]);
    h.run_steps(1);
    h.drag_at(points[0]);
    h.run_steps(1);
    for p in &points[1..] {
        h.hover_at(*p);
        h.run_steps(1);
    }
    h.drop_at(*points.last().unwrap());
    h.run_steps(1);
}
fn wave(at: Pos2, w: f32) -> Vec<Pos2> {
    (0..60)
        .map(|i| {
            let k = i as f32 / 59.0;
            at + vec2(w * k, (k * 14.0).sin() * 30.0)
        })
        .collect()
}

#[test]
fn drawing_on_the_screen() {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        for ppp in [1.0, 2.0] {
            let mut h = desk(Fake::default(), lang, SCREEN, ppp, |ui, sh| {
                overlay::contents(ui, sh)
            });
            let sh = shared(&h);
            {
                let mut s = sh.state();
                s.on_display = Rect::new(0.0, 0.0, 1440.0, 900.0);
                s.area = s.on_display;
            }
            sh.set_phase(Phase::Countdown {
                until: Instant::now() + Duration::from_millis(2600),
            });
            h.run_steps(2);
            look(&mut h, &format!("over-countdown-{l}-{ppp}"));
            sh.set_phase(Phase::Setup);
            start(&mut h);
            sh.toggle_pen();
            h.run_steps(2);
            let at = |x, y| egui::pos2(x, y);
            drag(&mut h, &wave(at(120.0, 200.0), 420.0));
            for (tool, from, to) in [
                (InkTool::Highlighter, at(120.0, 330.0), at(560.0, 330.0)),
                (InkTool::Arrow, at(700.0, 420.0), at(880.0, 220.0)),
                (InkTool::Rect, at(930.0, 120.0), at(1250.0, 330.0)),
                (InkTool::Ellipse, at(930.0, 420.0), at(1250.0, 560.0)),
                (InkTool::Line, at(120.0, 480.0), at(560.0, 480.0)),
            ] {
                sh.pen(|p, _| {
                    p.tool = tool;
                    p.color = ink::COLORS[if tool == InkTool::Highlighter { 1 } else { 0 }];
                });
                h.run_steps(1);
                drag(&mut h, &[from, from + (to - from) * 0.5, to]);
            }
            assert_eq!(sh.state().pen.strokes().len(), 6);
            h.run_steps(2);
            look(&mut h, &format!("over-draw-{l}-{ppp}"));
            sh.pen(|p, s| p.set_board(Some(BoardStyle::Grid), s));
            h.run_steps(1);
            drag(&mut h, &wave(at(300.0, 300.0), 700.0));
            h.run_steps(2);
            look(&mut h, &format!("over-board-{l}-{ppp}"));
        }
    }
}

#[test]
fn choosing_an_area() {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        let paint: Paint =
            |ui, sh| overlay::chooser(ui, sh, &display(1, "", Rect::new(0.0, 0.0, 1440.0, 900.0), 1.0));
        let mut h = desk(Fake::default(), lang, SCREEN, 1.0, paint);
        let sh = shared(&h);
        sh.choose(Mode::Area);
        h.run_steps(2);
        look(&mut h, &format!("area-empty-{l}"));
        drag(
            &mut h,
            &[
                egui::pos2(300.0, 200.0),
                egui::pos2(500.0, 300.0),
                egui::pos2(1020.0, 650.0),
            ],
        );
        h.run_steps(2);
        look(&mut h, &format!("area-{l}"));
        let (id, r) = sh.state().prefs.region.unwrap();
        assert_eq!(id, 1);
        assert!((r.x - 300.0 / 1440.0).abs() < 0.002, "{r:?}");
        assert!(
            (r.w - 720.0 / 1440.0).abs() < 0.002 && (r.h - 0.5).abs() < 0.002,
            "{r:?}"
        );
        // The corner corrects it without starting again.
        drag(
            &mut h,
            &[
                egui::pos2(1020.0, 650.0),
                egui::pos2(1000.0, 640.0),
                egui::pos2(960.0, 600.0),
            ],
        );
        let r = sh.state().prefs.region.unwrap().1;
        assert!((r.right() - 960.0 / 1440.0).abs() < 0.01, "{r:?}");
        h.get_by_label(if lang == Lang::PtBr {
            "Usar esta área"
        } else {
            "Use this area"
        })
        .click();
        h.run_steps(2);
        assert_eq!(sh.state().phase, Phase::Setup);
        assert!(source(&sh.state()).is_ok_and(|s| matches!(s, Source::Region { display: 1, .. })));
    }
}

/// The parts that move a window, or that are drawn upon, are for the pointer.
#[test]
fn the_keyboard_goes_from_control_to_control() {
    let _turn = speak(Lang::PtBr);
    let named = |h: &mut Harness<Desk>, what: &str| {
        let all = stops(h);
        assert!(
            !all.is_empty() && all.iter().all(|n| !n.is_empty()),
            "{what}: {all:?}"
        );
        all
    };
    {
        let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
        let sh = shared(&h);
        until(&mut h, "alive", |_| sh.state().look == Look::Live);
        // As it is read, and the button that begins at the end.
        assert_eq!(
            named(&mut h, "card"),
            [
                "Fechar o gravador",
                "Tela",
                "Janela",
                "Área",
                "Trocar de tela",
                "Gravar com a câmera",
                "Câmera: Câmera FaceTime HD",
                "Gravar o microfone",
                "Microfone: Yeti Stereo Microphone",
                "Testar",
                "Gravar o som do computador",
                "Tocar um som",
                "Contagem: Sem",
                "Contagem: 3 s",
                "Contagem: 5 s",
                "Opções e atalhos",
                "Gravar",
            ]
        );
        for page in [Page::Displays, Page::Windows, Page::Options] {
            sh.open(Some(page));
            h.run_steps(3);
            named(&mut h, &format!("{page:?}"));
        }
        sh.open(None);
        start(&mut h);
        named(&mut h, "controls and image");
        sh.ask(Ask::Restart);
        named(&mut h, "question");
    }
    {
        let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, |ui, sh| {
            overlay::contents(ui, sh)
        });
        start(&mut h).toggle_pen();
        named(&mut h, "pen");
    }
    let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, |ui, sh| {
        overlay::chooser(ui, sh, &display(1, "", Rect::new(0.0, 0.0, 1440.0, 900.0), 1.0))
    });
    shared(&h).state().prefs.region = Some((1, Rect::new(0.2, 0.2, 0.4, 0.4)));
    assert_eq!(named(&mut h, "area"), ["Usar esta área", "Cancelar"]);
}

#[test]
fn an_area_too_small_is_not_an_area() {
    let _turn = speak(Lang::PtBr);
    let paint: Paint =
        |ui, sh| overlay::chooser(ui, sh, &display(1, "", Rect::new(0.0, 0.0, 1440.0, 900.0), 1.0));
    let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, paint);
    let sh = shared(&h);
    sh.choose(Mode::Area);
    drag(
        &mut h,
        &[
            egui::pos2(300.0, 200.0),
            egui::pos2(312.0, 210.0),
            egui::pos2(320.0, 215.0),
        ],
    );
    h.run_steps(2);
    assert_eq!(sh.state().prefs.region, None);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(sh.state().phase, Phase::Setup);
    // Without an area, recording says what is missing instead of starting.
    sh.record();
    assert!(sh.state().current_notice().is_some_and(|n| n.1.contains("área")));
    assert_eq!(started(&h.state().fake), 0);
}

/// By a slow hand, or on a computer so busy that it takes a second to draw the controls again.
#[test]
fn a_button_held_for_two_seconds_was_pressed() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, bar::SIZE, 1.0, |ui, sh| {
        bar::contents(ui, sh);
    });
    start(&mut h);
    h.run_steps(2);
    let at = h.get_by_label("Pausar").rect().center();
    h.hover_at(at);
    h.drag_at(at);
    h.run_steps(8);
    h.drop_at(at);
    until(&mut h, "paused", |d| d.fake.said.lock().contains(&Said::Paused));
}
#[test]
fn from_the_first_click_to_the_project() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    until(&mut h, "camera", |_| sh.state().look == Look::Live);
    click(&mut h, "Gravar o som do computador");
    h.get_by_label("Gravar").click();
    until(&mut h, "recording", |d| {
        d.rec.as_ref().unwrap().phase() == Phase::Recording
    });
    h.run_steps(2);
    // Windows gives a camera to one at a time: it is released before the recording asks for it.
    assert_eq!(
        said(&h),
        [
            Said::CameraOn("cam".into()),
            Said::CameraOff,
            Said::Started(
                "Display(1)".into(),
                Some("cam".into()),
                Some("yeti".into()),
                false
            )
        ]
    );
    let dirs: Vec<_> = std::fs::read_dir(h.state().folder.path())
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(
        worker::pending(&dirs[0].path()),
        ["take-1"],
        "a crash now is recovered"
    );
    h.get_by_label("Pausar").click();
    until(&mut h, "paused", |d| d.fake.said.lock().contains(&Said::Paused));
    h.run_steps(2);
    h.get_by_label("Continuar").click();
    until(&mut h, "resumed", |d| d.fake.said.lock().contains(&Said::Resumed));
    h.run_steps(2);
    h.get_by_label("Zoom aqui").click();
    until(&mut h, "marked", |d| d.fake.said.lock().contains(&Said::Marked));
    h.get_by_label("Parar").click();
    until(&mut h, "finished", |d| d.end.is_some());
    // What is on the screen is closed in the recording before it ends.
    let all = said(&h);
    assert_eq!(&all[all.len() - 2..], [Said::Ink(InkEvent::Clear), Said::Stopped]);
    let Some(Outcome::Finished { dir, project, note }) = h.state_mut().end.take() else {
        panic!("not finished")
    };
    assert_eq!((project.takes.len(), note), (1, None));
    assert!(dir.dir.starts_with(h.state().folder.path()));
    assert!(worker::pending(&dir.dir).is_empty());
    assert!(
        !h.state().settings.record.system_audio,
        "remembered for the next time"
    );
}

#[test]
fn what_the_hand_draws_reaches_the_recording_in_global_units() {
    let _turn = speak(Lang::PtBr);
    // Beside another display, and larger than this window: one point here is 1.5 units there.
    let fake = Fake::default();
    fake.displays.lock()[0].bounds = Rect::new(1440.0, 0.0, 2160.0, 1350.0);
    let mut h = desk(fake, Lang::PtBr, SCREEN, 1.0, |ui, sh| overlay::contents(ui, sh));
    let sh = start(&mut h);
    sh.toggle_pen();
    h.run_steps(2);
    h.key_press(Key::Num5);
    h.run_steps(1);
    drag(
        &mut h,
        &[
            egui::pos2(100.0, 100.0),
            egui::pos2(300.0, 200.0),
            egui::pos2(500.0, 300.0),
        ],
    );
    until(&mut h, "end", |d| {
        d.fake.said.lock().contains(&Said::Ink(InkEvent::End))
    });
    let ink: Vec<InkEvent> = said(&h)
        .into_iter()
        .filter_map(|s| match s {
            Said::Ink(e) => Some(e),
            _ => None,
        })
        .collect();
    let InkEvent::Begin { tool, at, .. } = &ink[0] else {
        panic!("{ink:?}")
    };
    assert_eq!((*tool, at.x, at.y), (InkTool::Rect, 1440.0 + 150.0, 150.0));
    let last = ink.iter().rev().find_map(|e| match e {
        InkEvent::Extend(p) => Some(*p),
        _ => None,
    });
    let last = last.unwrap();
    assert!(
        (last.x - 2190.0).abs() < 1.0 && (last.y - 450.0).abs() < 1.0,
        "{last:?}"
    );
    // Undo, then leave: the marks go and the clicks belong to the other programs again.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    until(&mut h, "undo", |d| {
        d.fake.said.lock().contains(&Said::Ink(InkEvent::Undo))
    });
    assert!(sh.state().pen.strokes().is_empty());
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!sh.state().pen.drawing);
}

#[test]
fn the_tools_do_not_draw_under_themselves() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, |ui, sh| {
        overlay::contents(ui, sh)
    });
    let sh = start(&mut h);
    sh.toggle_pen();
    h.run_steps(3);
    h.get_by_label("Marca-texto").click();
    h.run_steps(2);
    h.get_by_label("Quadro branco").click();
    h.run_steps(2);
    let s = sh.state();
    assert_eq!(s.pen.tool, InkTool::Highlighter);
    assert_eq!(s.pen.board, Some(BoardStyle::White));
    assert!(
        s.pen.strokes().is_empty(),
        "clicks on the palette are not strokes"
    );
    drop(s);
    // The image of the person is here too: it is moved, not drawn on.
    let place = |sh: &Shared| {
        let s = sh.state();
        (s.face.at, s.bar.at)
    };
    let (face, bar) = place(&sh);
    let at = egui::pos2(face.center().x, face.center().y);
    drag(&mut h, &[at, at - vec2(40.0, 30.0), at - vec2(300.0, 200.0)]);
    let (moved, same) = place(&sh);
    assert!((face.x - moved.x - 300.0).abs() < 1.0 && (face.y - moved.y - 200.0).abs() < 1.0);
    assert_eq!(same, bar);
    assert!(sh.state().pen.strokes().is_empty());
    // The controls are inside the drawing, and stop the recording from there.
    h.get_by_label("Parar").click();
    until(&mut h, "finished", |d| d.end.is_some());
}

#[test]
fn a_device_that_fails_goes_back_to_the_choices_and_leaves_nothing_behind() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    h.state().fake.start_fails.store(true, Relaxed);
    let sh = shared(&h);
    sh.record();
    until(&mut h, "refused", |_| {
        let s = sh.state();
        s.phase == Phase::Setup && s.notice.is_some()
    });
    let why = sh.state().current_notice().map(|n| n.1.to_owned());
    let whole = "A gravação não começou. Microfone: o dispositivo não está conectado.";
    assert_eq!(why.as_deref(), Some(whole));
    assert_eq!(std::fs::read_dir(h.state().folder.path()).unwrap().count(), 0);
}

/// Windows ends with a code and with words of its own, and the Mac begins with the name of the device.
#[test]
fn why_a_recording_did_not_start_is_said_in_one_language() {
    let all = [
        (
            "a câmera não abriu; talvez outro programa a esteja usando (0xC00D3704 In use.)",
            "A gravação não começou. A câmera não abriu; talvez outro programa a esteja usando (0xC00D3704 In use.).",
            "The recording did not start. The camera did not open; perhaps another program is using it (0xC00D3704 In use.).",
        ),
        (
            "câmera: o dispositivo não está conectado",
            "A gravação não começou. Câmera: o dispositivo não está conectado.",
            "The recording did not start. Camera: the device is not connected.",
        ),
    ];
    for (_, lang) in LANGS {
        let _turn = speak(lang);
        for (why, pt, en) in all {
            let said = explain(&CaptureError::Device(why.into()));
            assert_eq!(said, if lang == Lang::En { en } else { pt });
        }
    }
}

#[test]
fn a_recording_that_ends_badly_is_kept() {
    let _turn = speak(Lang::PtBr);
    // The program that records cannot close its files.
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    start(&mut h);
    // What the capture leaves beside them: a camera without its cable.
    let starts = projects(&h)[0].join("take-1-starts.json");
    std::fs::write(&starts, r#"{"camera_gaps":[{"start":5,"end":9}]}"#).unwrap();
    h.state().fake.stop_fails.store(true, Relaxed);
    shared(&h).stop();
    until(&mut h, "rescued", |d| d.end.is_some());
    let Some(Outcome::Finished { project, .. }) = h.state_mut().end.take() else {
        panic!("lost")
    };
    let gone = &project.takes[0].camera_gaps;
    assert_eq!((gone.len(), gone[0].start, gone[0].end), (1, 5, 9));
    assert!(!starts.exists(), "it is in the project");
    drop(h);

    // The recording stops by itself: the disk is full, the window was closed.
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    start(&mut h);
    h.state().fake.status.lock().failure = Some("O disco encheu.".into());
    until(&mut h, "stopped", |d| d.end.is_some());
    let Some(Outcome::Finished { note, .. }) = h.state_mut().end.take() else {
        panic!("lost")
    };
    assert_eq!(note.as_deref(), Some("O disco encheu."));
    drop(h);

    // And has no room for the project either: what recovers it later finds everything.
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    start(&mut h);
    let dir = projects(&h)[0].clone();
    let starts = dir.join("take-1-starts.json");
    std::fs::write(&starts, "{}").unwrap();
    std::fs::create_dir(dir.join("project.json")).unwrap();
    shared(&h).stop();
    until(&mut h, "not saved", |d| d.end.is_some());
    assert!(matches!(h.state().end, Some(Outcome::Failed { .. })));
    assert!(starts.exists());
    assert_eq!(worker::pending(&dir), ["take-1"]);
}

#[test]
fn closing_the_program_keeps_what_is_being_recorded() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    start(&mut h);
    h.state_mut().rec = None;
    assert!(h.state().fake.said.lock().contains(&Said::Stopped));
    let dir = std::fs::read_dir(h.state().folder.path())
        .unwrap()
        .flatten()
        .next()
        .unwrap();
    assert!(dir.path().join("project.json").is_file());
}

/// Alt and F4 with the controls in front.
#[test]
fn closing_the_controls_changes_nothing_then_or_later() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    let sh = start(&mut h);
    sh.close();
    h.run_steps(3);
    sh.restart();
    starts(&mut h, 2);
    sh.discard();
    until(&mut h, "back", |_| sh.state().phase == Phase::Setup);
    h.run_steps(3);
    assert!(h.state().end.is_none());
    sh.close();
    until(&mut h, "closed", |d| matches!(d.end, Some(Outcome::Closed)));
}

#[test]
fn discarding_asks_and_then_removes_everything() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    start(&mut h);
    h.run_steps(2);
    click(&mut h, "Descartar");
    assert!(sees(&h, "Descartar esta gravação?") && sees(&h, "será apagado"));
    click(&mut h, "Continuar gravando");
    assert_eq!(shared(&h).state().phase, Phase::Recording);
    click(&mut h, "Descartar");
    h.get_by_label("Descartar").click();
    until(&mut h, "back", |d| {
        d.rec.as_ref().unwrap().phase() == Phase::Setup
    });
    assert!(projects(&h).is_empty());
}

#[test]
fn shortcuts_do_what_the_buttons_do() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    let act = |h: &Harness<Desk>, a| h.state().rec.as_ref().unwrap().action(a);
    // Nothing to draw on yet.
    act(&h, Action::Pen);
    act(&h, Action::Restart);
    assert!(!shared(&h).state().pen.drawing);
    assert_eq!(shared(&h).state().asking, None);
    act(&h, Action::Record);
    until(&mut h, "recording", |d| {
        d.rec.as_ref().unwrap().phase() == Phase::Recording
    });
    let sh = shared(&h);
    act(&h, Action::Pen);
    assert!(sh.state().pen.drawing && h.state().rec.as_ref().unwrap().wants_escape());
    act(&h, Action::Leave);
    assert!(!sh.state().pen.drawing && !h.state().rec.as_ref().unwrap().wants_escape());
    act(&h, Action::Board);
    assert_eq!(sh.state().pen.board, Some(BoardStyle::White));
    act(&h, Action::Board);
    assert_eq!(sh.state().pen.board, None);
    act(&h, Action::Mark);
    // A key that is held down repeats: it asks, and never answers.
    for _ in 0..3 {
        act(&h, Action::Restart);
    }
    assert_eq!(sh.state().asking, Some(Ask::Restart));
    assert_eq!(sh.state().phase, Phase::Recording);
    // Escape is for the question, not for the presentation behind it, and leaves one thing at a time.
    let wants = |h: &Harness<Desk>| h.state().rec.as_ref().unwrap().wants_escape();
    assert!(wants(&h));
    act(&h, Action::Pen);
    act(&h, Action::Leave);
    assert_eq!(sh.state().asking, None);
    assert!(sh.state().pen.drawing && wants(&h));
    act(&h, Action::Leave);
    assert!(!sh.state().pen.drawing && !wants(&h));
    act(&h, Action::Record);
    until(&mut h, "finished", |d| d.end.is_some());
    assert!(said(&h).contains(&Said::Marked));
}

/// On the card the words of the settings, and in those of a shortcut the ones of the button that does the same.
#[test]
fn an_option_has_the_same_words_everywhere() {
    use crate::prefs::{self, K};
    for (_, lang) in LANGS {
        let _turn = speak(lang);
        let mut h = desk(Fake::default(), lang, setup::SIZE, 1.0, FRONT);
        shared(&h).open(Some(Page::Options));
        h.run_steps(2);
        let sixty = prefs::tf(K::FpsN, &[("n", &60)]);
        h.get_by_label(&format!("{}: {sixty}", prefs::t(K::Fps)));
        for (a, button) in [
            (Action::Record, setup::t(setup::K::Record)),
            (Action::Pause, bar::t(bar::K::Pause)),
            (Action::Restart, bar::t(bar::K::Restart)),
            (Action::Mark, bar::t(bar::K::Zoom)),
            (Action::Pen, bar::t(bar::K::Pen)),
            (Action::Board, bar::t(bar::K::Board)),
            (Action::Clear, overlay::clear_name()),
        ] {
            let name = prefs::action_name(a);
            assert!(sees(&h, name), "{name}");
            assert!(
                name.to_lowercase().contains(&button.to_lowercase()),
                "{name}: {button}"
            );
        }
    }
}

#[test]
fn a_window_that_closed_is_not_recorded() {
    let _turn = speak(Lang::PtBr);
    let h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    let sh = shared(&h);
    sh.state().prefs.mode = Mode::Window;
    sh.record();
    assert!(sh
        .state()
        .current_notice()
        .is_some_and(|n| n.1.contains("janela")));
    let w = sh.state().windows[1].clone();
    sh.state().window = Some(w.clone());
    assert_eq!(source(&sh.state()).ok(), Some(Source::Window(w.id)));
    let s = sh.state();
    let (area, on) = place(&s, &Source::Window(w.id)).unwrap();
    assert_eq!((area, on.id), (w.bounds, 1));
    assert!(place(&s, &Source::Window(999)).is_none());
}

#[test]
fn without_displays_the_card_still_appears_and_says_so() {
    let _turn = speak(Lang::PtBr);
    let blind = Fake {
        blind: true,
        ..Default::default()
    };
    let mut h = desk(blind, Lang::PtBr, SCREEN, 1.0, |ui, sh| {
        setup::place_without_displays(ui.ctx(), &mut sh.state());
        setup::contents(ui, sh);
    });
    h.run_steps(2);
    let sh = shared(&h);
    let r = sh.state().card.at;
    assert!(r.w >= setup::SIZE.x && r.x >= 0.0 && r.y > 0.0, "{r:?}");
    assert!(sh.state().current_notice().is_some_and(|n| n.0 == Tone::Bad));
    assert!(sees(&h, "Sem telas."));
    sh.record();
    assert_eq!(sh.state().phase, Phase::Setup);
}

#[test]
fn recording_more_joins_the_project_as_it_is_now() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, NONE);
    let path = adding(&mut h);
    let sh = start(&mut h);
    save(&path, "Meanwhile");
    sh.stop();
    until(&mut h, "finished", |d| d.end.is_some());
    let Some(Outcome::Finished { project, .. }) = h.state_mut().end.take() else {
        panic!("not finished")
    };
    assert_eq!((project.name.as_str(), project.takes.len()), ("Meanwhile", 1));
}

#[test]
fn a_blocked_microphone_is_never_left_out_in_silence() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake {
        // Windows never asks, but the person may have turned it off there.
        asks: false,
        denied: parking_lot::Mutex::new(vec![Permission::Microphone, Permission::Camera]),
        ..Default::default()
    };
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    h.run_steps(2);
    click(&mut h, "Gravar");
    assert!(sees(&h, "Libere o microfone para gravar a sua voz."));
    assert_eq!(sh.state().phase, Phase::Setup);
    click(&mut h, "Liberar o microfone");
    until(&mut h, "allowed", |_| sh.state().missing == [Permission::Camera]);
    h.run_steps(2);
    click(&mut h, "Gravar");
    assert!(sees(&h, "Libere o uso da câmera para gravar com ela."));
    assert_eq!(sh.state().phase, Phase::Setup);
    // Choosing to go without it is another thing.
    sh.state().prefs.camera_on = false;
    start(&mut h);
    let Said::Started(_, camera, mic, _) = said(&h)[0].clone() else {
        panic!("not started")
    };
    assert_eq!((camera, mic.as_deref()), (None, Some("yeti")));
}

#[test]
fn the_keys_of_the_drawing_are_not_shortcuts_of_the_lesson() {
    let _turn = speak(Lang::PtBr);
    for by_the_system in [false, true] {
        let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, |ui, sh| {
            overlay::contents(ui, sh)
        });
        let sh = start(&mut h);
        sh.toggle_pen();
        h.run_steps(2);
        // Nothing was drawn: neither key has anything to undo or erase.
        if by_the_system {
            h.state().rec.as_ref().unwrap().action(Action::Leave);
        } else {
            h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
            h.run_steps(1);
        }
        let project = std::fs::read_dir(h.state().folder.path()).unwrap().next();
        let file = project.unwrap().unwrap().path().join("take-1-telemetry.json");
        // The recording is at 83.4 s.
        let keys = r#"{"keys":[{"t":60000000,"keys":["Ctrl","S"]},{"t":83390000,"keys":["Ctrl","Z"]}]}"#;
        std::fs::write(&file, keys).unwrap();
        h.state().fake.stop_fails.store(true, Relaxed);
        sh.stop();
        until(&mut h, "finished", |d| d.end.is_some());
        let left: takeo_core::telemetry::Telemetry =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let left: Vec<_> = left.keys.iter().map(|k| k.t).collect();
        assert_eq!(left, [60_000_000], "{by_the_system}");
    }
}

#[test]
fn every_notice_is_protected_before_anything_of_it_is_seen() {
    let _turn = speak(Lang::PtBr);
    let h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, NONE);
    let sh = shared(&h);
    let mut screen = Desktop::new();
    // The system makes a new window for each one.
    for n in 1..=2 {
        sh.notice(Tone::Warn, format!("Aviso {n}"));
        assert_eq!(screen.declare(|ctx| notice::show(ctx, &sh)), ["notice"]);
        let draw = screen.out.viewport_output[&notice_id()]
            .viewport_ui_cb
            .clone()
            .unwrap();
        let protected = egui::ViewportCommand::ContentProtected(true);
        let (drawn, asked) = screen.pass(notice_id(), &draw);
        assert!(!drawn && asked.contains(&protected), "{n}");
        assert!(screen.pass(notice_id(), &draw).0, "{n}");
        sh.state().notice = None;
        assert!(screen.declare(|ctx| notice::show(ctx, &sh)).is_empty());
    }
}

#[test]
fn the_drawing_follows_a_display_that_changes() {
    let _turn = speak(Lang::PtBr);
    for region in [false, true] {
        let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, NONE);
        let sh = shared(&h);
        {
            let mut s = sh.state();
            s.prefs.display = Some(2);
            if region {
                s.prefs.mode = Mode::Area;
                s.prefs.region = Some((2, Rect::new(0.5, 0.0, 0.5, 0.5)));
            }
        }
        start(&mut h);
        // A projector is plugged in: the second display becomes the first, elsewhere and smaller.
        let now = Rect::new(-1280.0, 0.0, 1280.0, 720.0);
        *h.state().fake.displays.lock() = vec![
            display(1, "Tela integrada", Rect::new(0.0, 0.0, 1440.0, 900.0), 1.0),
            display(2, "DELL U2723QE", now, 1.0),
        ];
        until(&mut h, "followed", |_| sh.state().on_display == now);
        let want = if !region {
            now
        } else if cfg!(target_os = "macos") {
            Rect::new(-320.0, 0.0, 960.0, 540.0)
        } else {
            Rect::new(-640.0, 0.0, 640.0, 360.0)
        };
        assert_eq!(sh.state().area, want);
    }
}

#[test]
fn the_card_never_comes_back_to_a_display_that_is_gone() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, NONE);
    let sh = shared(&h);
    // On the second display, while the first is recorded.
    let away = setup::home(h.state().fake.displays.lock()[1].bounds, 1.0);
    sh.state().card.go(away);
    start(&mut h);
    h.state().fake.displays.lock().truncate(1);
    until(&mut h, "unplugged", |_| sh.state().displays.len() == 1);
    sh.discard();
    until(&mut h, "back", |_| sh.state().phase == Phase::Setup);
    let s = sh.state();
    assert_eq!(s.card.at, setup::home(s.displays[0].bounds, 1.0));
}

/// Leaves in the take what only belongs to it: a board, a pause and a warning.
fn use_it(h: &mut Harness<Desk>) {
    let sh = shared(h);
    sh.toggle_board();
    sh.pause();
    until(h, "paused", |d| d.fake.status.lock().paused);
    h.state().fake.status.lock().warnings = vec!["A câmera foi desconectada.".into()];
    until(h, "warned", |_| !sh.state().status.warnings.is_empty());
    // The next one is another recording.
    h.state().fake.status.lock().warnings.clear();
    h.run_steps(2);
}
fn starts(h: &mut Harness<Desk>, n: usize) {
    until(h, "started again", |d| started(&d.fake) == n);
    until(h, "recording again", |d| {
        d.rec.as_ref().unwrap().phase() == Phase::Recording
    });
}
fn names(dir: &std::path::Path) -> Vec<String> {
    let all = std::fs::read_dir(dir).unwrap().flatten();
    let mut all: Vec<_> = all.map(|e| e.file_name().into_string().unwrap()).collect();
    all.sort();
    all
}

#[test]
fn starting_over_asks_and_then_records_the_same_from_zero() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = start(&mut h);
    // As many times as it takes to get it right.
    for n in 2..=4 {
        let old = projects(&h);
        assert_eq!(old.len(), 1);
        std::fs::write(old[0].join("take-1-screen.mp4"), vec![0; 5000]).unwrap();
        use_it(&mut h);
        click(&mut h, "Reiniciar");
        assert!(sees(&h, "Recomeçar do zero?"));
        assert!(sees(&h, "O que foi gravado até agora será apagado."));
        // It is paused, and stays so.
        click(&mut h, "Voltar");
        assert_eq!(sh.state().phase, Phase::Recording);
        assert_eq!(sh.state().asking, None);
        click(&mut h, "Reiniciar");
        h.get_by_label("Recomeçar").click();
        starts(&mut h, n);
        // Of the other one nothing is left, on the disk or on the screen.
        let now = projects(&h);
        assert_eq!(now.len(), 1);
        assert_eq!(names(&now[0]), ["take-1-recording"]);
        let s = sh.state();
        assert!(!s.status.paused && s.status.warnings.is_empty());
        assert!(!s.pen.drawing && !s.pen.visible());
        assert!(s.asking.is_none() && s.current_notice().is_none());
    }
    let all = said(&h);
    let first = all.iter().find(|s| matches!(s, Said::Started(..)));
    assert_eq!(all.iter().rfind(|s| matches!(s, Said::Started(..))), first);
    assert!(!all.contains(&Said::Stopped), "nothing was kept of them");
    sh.stop();
    until(&mut h, "finished", |d| d.end.is_some());
    let Some(Outcome::Finished { project, .. }) = h.state_mut().end.take() else {
        panic!("not finished")
    };
    assert_eq!(project.takes.len(), 1);
}

#[test]
fn starting_over_counts_down_again_and_may_be_given_up() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = start(&mut h);
    sh.state().prefs.countdown = 3;
    sh.restart();
    let counting = |s: &State| matches!(s.phase, Phase::Countdown { .. });
    until(&mut h, "counting", |_| counting(&sh.state()));
    assert!(projects(&h).is_empty());
    // It is already doing it.
    sh.restart();
    h.run_steps(2);
    assert!(sees(&h, "Começa em 3"));
    click(&mut h, "Cancelar");
    until(&mut h, "back", |_| sh.state().phase == Phase::Setup);
    assert_eq!((started(&h.state().fake), projects(&h).len()), (1, 0));
}

/// Closes the recorder and opens another one.
fn reopen(h: &mut Harness<Desk>, project: Option<(ProjectDir, String)>) -> Arc<Shared> {
    let d = h.state_mut();
    let ctx = d.rec.take().unwrap().shared.ctx.clone();
    d.rec = Some(Recorder::open(&ctx, d.fake.clone(), &d.settings, project));
    shared(h)
}
/// A project that already has a recording, open in the recorder.
fn adding(h: &mut Harness<Desk>) -> PathBuf {
    let path = h.state().folder.path().join("Aula.takeo");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("take-1-screen.mp4"), vec![0; 5000]).unwrap();
    save(&path, "Aula");
    let sh = reopen(h, Some((ProjectDir { dir: path.clone() }, "Aula".into())));
    until(h, "listed", |_| sh.state().listed);
    path
}
fn save(project: &std::path::Path, name: &str) {
    let p = Project {
        name: name.into(),
        ..Default::default()
    };
    std::fs::write(project.join("project.json"), serde_json::to_vec(&p).unwrap()).unwrap();
}

#[test]
fn starting_over_in_a_project_touches_only_the_new_recording() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let path = adding(&mut h);
    h.run_steps(2);
    assert!(sees(&h, "Gravar mais em Aula"));
    let sh = start(&mut h);
    let before = std::fs::read(path.join("project.json")).unwrap();
    for n in 2..=3 {
        std::fs::write(path.join("take-2-mic.wav"), vec![0; 5000]).unwrap();
        sh.restart();
        starts(&mut h, n);
        let left = ["project.json", "take-1-screen.mp4", "take-2-recording"];
        assert_eq!(names(&path), left);
        assert_eq!(std::fs::read(path.join("project.json")).unwrap(), before);
    }
    sh.stop();
    until(&mut h, "finished", |d| d.end.is_some());
    let Some(Outcome::Finished { project, .. }) = h.state_mut().end.take() else {
        panic!("not finished")
    };
    assert_eq!(project.takes[0].screen.path, "take-2-screen.mp4");
}

#[test]
fn when_it_cannot_start_over_the_card_comes_back_and_says_why() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = start(&mut h);
    h.state().fake.start_fails.store(true, Relaxed);
    sh.restart();
    until(&mut h, "refused", |_| {
        let s = sh.state();
        s.phase == Phase::Setup && s.notice.is_some()
    });
    h.run_steps(2);
    assert!(sees(&h, "A gravação não começou."));
    assert!(projects(&h).is_empty());
    // And everything on it is alive again.
    until(&mut h, "camera", |_| sh.state().look == Look::Live);
    until(&mut h, "microphone", |_| sh.meter.lock().is_some());
}

#[test]
fn starting_over_goes_on_with_what_is_still_connected() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = start(&mut h);
    let fake = h.state().fake.clone();
    let last = |f: &Fake| {
        f.said
            .lock()
            .iter()
            .rfind(|s| matches!(s, Said::Started(..)))
            .cloned()
    };
    fake.mics.lock().retain(|d| d.id != "yeti");
    // It may take longer to open than a line lasts.
    fake.start_waits.store(true, Relaxed);
    sh.restart();
    until(&mut h, "opening", |_| sh.state().phase == Phase::Starting);
    assert_eq!(sh.state().notice, None);
    fake.start_waits.store(false, Relaxed);
    starts(&mut h, 2);
    let (camera, mic) = (Some("cam".into()), Some("mac".into()));
    assert_eq!(
        last(&fake),
        Some(Said::Started("Display(1)".into(), camera, mic, true))
    );
    // The card would show which one it is.
    let line = "Gravando com Microfone do MacBook, no lugar do que foi desconectado.";
    until(&mut h, "which one it is", |_| sh.state().notice.is_some());
    h.run_steps(2);
    assert!(sees(&h, line));
    // Without any, a whole lesson could go by without the voice.
    fake.mics.lock().clear();
    sh.restart();
    until(&mut h, "refused", |_| {
        let s = sh.state();
        s.phase == Phase::Setup && s.notice.is_some()
    });
    assert_eq!((started(&fake), projects(&h).len()), (2, 0));
}

#[test]
fn another_device_is_not_blamed_for_what_was_wrong_with_the_old_one() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = start(&mut h);
    let mut s = sh.state();
    s.mics.retain(|d| d.id != "yeti");
    s.status.missing = vec![Missing::Muted, Missing::Dark];
    s.count_down_again();
    assert_eq!(s.status.missing, [Missing::Dark]);
}

#[test]
fn nothing_is_left_out_because_the_devices_were_still_being_listed() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    h.state().fake.slow.store(true, Relaxed);
    let sh = reopen(&mut h, None);
    until(&mut h, "the card", |_| sh.state().loaded.is_some());
    h.run_steps(2);
    // Nothing is known of them yet, which is not the same as there being none.
    look(&mut h, "card-listing-pt");
    assert!(sees(&h, "Procurando…"));
    assert!(!sees(&h, "Nenhum microfone conectado") && !sees(&h, "Nenhuma câmera conectada"));
    sh.record();
    h.run_steps(2);
    assert_eq!(sh.state().phase, Phase::Setup);
    assert!(sees(&h, "Um instante"));
    assert_eq!(started(&h.state().fake), 0);
    h.state().fake.slow.store(false, Relaxed);
    until(&mut h, "listed", |_| sh.state().listed);
    start(&mut h);
    let last = said(&h).pop();
    let (camera, mic) = (Some("cam".into()), Some("yeti".into()));
    assert_eq!(last, Some(Said::Started("Display(1)".into(), camera, mic, true)));
}

#[test]
fn what_is_plugged_in_or_removed_appears_by_itself() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    let mic = |sh: &Shared| sh.meter.lock().as_ref().map(|m| m.0.clone());
    until(&mut h, "listening", |_| mic(&sh).as_deref() == Some("yeti"));
    until(&mut h, "camera", |_| sh.state().look == Look::Live);
    *h.state().fake.mics.lock() = vec![device("lapela", "Lapela USB", true)];
    h.state().fake.cameras.lock().clear();
    until(&mut h, "followed", |_| mic(&sh).as_deref() == Some("lapela"));
    until(&mut h, "no camera", |_| sh.state().look == Look::Off);
    h.run_steps(2);
    assert!(sees(&h, "Microfone: Lapela USB") && sees(&h, "Nenhuma câmera conectada"));
    h.state()
        .fake
        .cameras
        .lock()
        .push(device("usb", "Webcam USB", true));
    until(&mut h, "another camera", |_| sh.state().look == Look::Live);
    let cam = |id: &str| Said::CameraOn(id.into());
    assert_eq!(said(&h), [cam("cam"), Said::CameraOff, cam("usb")]);
}

#[test]
fn the_camera_is_open_only_while_it_is_wanted() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    let on = Said::CameraOn("cam".into());
    until(&mut h, "camera", |_| sh.state().look == Look::Live);
    // The countdown does not blink: the camera is only given away when the recording needs it.
    sh.state().prefs.countdown = 3;
    sh.record();
    h.run_steps(5);
    sh.discard();
    until(&mut h, "back", |_| sh.state().phase == Phase::Setup);
    h.run_steps(5);
    assert_eq!(said(&h), std::slice::from_ref(&on));
    click(&mut h, "Gravar com a câmera");
    until(&mut h, "off", |_| sh.state().look == Look::Off);
    assert_eq!(said(&h), [on.clone(), Said::CameraOff]);
    click(&mut h, "Gravar com a câmera");
    until(&mut h, "on", |_| sh.state().look == Look::Live);
    let fake = h.state().fake.clone();
    drop(sh);
    h.state_mut().rec = None;
    for _ in 0..200 {
        if fake.said.lock().last() == Some(&Said::CameraOff) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the camera stayed on after the recorder closed");
}

#[test]
fn nothing_goes_on_after_the_recorder_closes() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    until(&mut h, "listening", |_| {
        sh.meter.lock().is_some() && sh.system.lock().is_some()
    });
    // Both tests are playing.
    h.state().fake.play_waits.store(true, Relaxed);
    click(&mut h, "Testar");
    until(&mut h, "one", |d| d.fake.played.lock().len() == 1);
    click(&mut h, "Tocar um som");
    until(&mut h, "both", |d| d.fake.played.lock().len() == 2);
    h.state_mut().rec = None;
    // The windows, like this test, may hold on to it for a moment. The threads do not.
    let ended = || Arc::strong_count(&sh) == 1 && sh.meter.lock().is_none() && sh.system.lock().is_none();
    for _ in 0..400 {
        if ended() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{} still hold it", Arc::strong_count(&sh) - 1);
}

#[test]
fn a_camera_that_does_not_open_says_so_and_waits_to_be_told() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake::default();
    fake.camera_fails.store(true, Relaxed);
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    until(&mut h, "refused", |_| sh.state().look == Look::Failed);
    h.run_steps(2);
    assert!(sees(&h, "Veja se outro programa está com ela"));
    let tries = |h: &Harness<Desk>| h.state().fake.camera_tries.load(Relaxed);
    assert_eq!(tries(&h), 1);
    click(&mut h, "Tentar de novo");
    until(&mut h, "tried", |d| d.fake.camera_tries.load(Relaxed) == 2);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(tries(&h), 2, "only when somebody asks");
    h.state().fake.camera_fails.store(false, Relaxed);
    click(&mut h, "Tentar de novo");
    until(&mut h, "open", |_| sh.state().look == Look::Live);
    // With the reason gone, nothing about it stays on the card.
    h.run_steps(2);
    assert!(h.query_by_label("Tentar de novo").is_none());
}

#[test]
fn a_camera_that_failed_is_tried_again_after_the_switch_or_the_cable() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake::default();
    fake.camera_fails.store(true, Relaxed);
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    let look = |l: Look| {
        let sh = sh.clone();
        move |_: &mut Desk| sh.state().look == l
    };
    until(&mut h, "refused", look(Look::Failed));
    h.run_steps(2);
    // Turning it off and on again is what everybody does first.
    click(&mut h, "Gravar com a câmera");
    until(&mut h, "off", look(Look::Off));
    h.run_steps(2);
    click(&mut h, "Gravar com a câmera");
    until(&mut h, "tried", |d| d.fake.camera_tries.load(Relaxed) == 2);
    until(&mut h, "refused again", look(Look::Failed));
    // And then the cable.
    let cable = std::mem::take(&mut *h.state().fake.cameras.lock());
    until(&mut h, "unplugged", look(Look::Off));
    h.state().fake.camera_fails.store(false, Relaxed);
    *h.state().fake.cameras.lock() = cable;
    until(&mut h, "open", look(Look::Live));
}

#[test]
fn the_microphone_is_tested_by_ear() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    until(&mut h, "listening", |_| sh.meter.lock().is_some());
    let (says, plays) = {
        let f = &h.state().fake;
        f.mic_waits.store(true, Relaxed);
        f.play_waits.store(true, Relaxed);
        (f.mic_waits.clone(), f.clone())
    };
    let playing = |sh: &Shared| matches!(sh.state().trial, Some(Trial::Listen { .. }));
    click(&mut h, "Testar");
    assert!(sees(&h, "Fale alguma coisa… 4"));
    says.store(false, Relaxed);
    until(&mut h, "playing", |_| playing(&sh));
    h.run_steps(2);
    assert!(sees(&h, "Ouvindo de volta…"));
    plays.play_waits.store(false, Relaxed);
    until(&mut h, "done", |_| sh.state().trial == Some(Trial::Done));
    h.run_steps(2);
    assert!(sees(&h, "Você se ouviu?"));
    // Exactly what was said, and only in memory.
    let heard = h.state().fake.played.lock().clone();
    assert_eq!((heard.len(), heard[0].lasts()), (1, Duration::from_secs(4)));
    assert!(heard[0].has_voice());
    assert_eq!(names(h.state().folder.path()), [""; 0]);

    // It can be stopped halfway, and so does whoever starts recording.
    for speaking in [true, false] {
        says.store(speaking, Relaxed);
        plays.play_waits.store(true, Relaxed);
        click(&mut h, "Testar");
        if !speaking {
            until(&mut h, "playing", |_| playing(&sh));
            h.run_steps(2);
        }
        click(&mut h, "Parar o teste");
        assert_eq!(sh.state().trial, None);
    }
    says.store(false, Relaxed);
    plays.play_waits.store(true, Relaxed);
    click(&mut h, "Testar");
    until(&mut h, "playing", |_| playing(&sh));
    start(&mut h);
    assert_eq!(sh.state().trial, None);
    assert!(sh.meter.lock().is_none(), "the recording opens it itself");
}

#[test]
fn a_silent_microphone_is_found_out() {
    let _turn = speak(Lang::PtBr);
    for (fake, end, words) in [
        (
            Fake {
                voice: loud(0.001),
                ..Default::default()
            },
            Trial::Silence,
            "Não ouvi nada.",
        ),
        (
            Fake {
                speakers: false,
                ..Default::default()
            },
            Trial::NoSpeaker,
            "Não consegui tocar o som.",
        ),
    ] {
        let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
        let sh = shared(&h);
        until(&mut h, "listening", |_| sh.meter.lock().is_some());
        click(&mut h, "Testar");
        until(&mut h, "tested", |_| sh.state().trial == Some(end));
        h.run_steps(2);
        assert!(sees(&h, words));
        assert!(h.state().fake.played.lock().is_empty());
        // Another microphone is another test.
        h.get_by_label("Microfone: Yeti Stereo Microphone").click();
        h.run_steps(2);
        click(&mut h, "Microfone do MacBook");
        assert_eq!(sh.state().trial, None);
        until(&mut h, "the other one", |_| {
            sh.meter.lock().as_ref().is_some_and(|m| m.0 == "mac")
        });
    }
}

#[test]
fn the_sound_of_the_computer_is_tested_with_a_chime() {
    let _turn = speak(Lang::PtBr);
    let quiet = Fake {
        system: loud(0.0),
        ..Default::default()
    };
    let dumb = Fake {
        speakers: false,
        ..Default::default()
    };
    for (fake, end, words) in [
        (Fake::default(), Chime::Heard, "Ouvi."),
        (quiet, Chime::Silence, "Não ouvi."),
        (dumb, Chime::NoSpeaker, "Não consegui tocar o som."),
    ] {
        let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
        let sh = shared(&h);
        until(&mut h, "listening", |_| sh.system.lock().is_some());
        h.state().fake.play_waits.store(true, Relaxed);
        click(&mut h, "Tocar um som");
        if end != Chime::NoSpeaker {
            assert!(sees(&h, "Tocando…"));
        }
        h.state().fake.play_waits.store(false, Relaxed);
        until(&mut h, "played", |_| sh.state().chime == Some(end));
        h.run_steps(2);
        assert!(sees(&h, words), "{end:?}");
    }
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    until(&mut h, "listening", |_| sh.system.lock().is_some());
    h.run_steps(2);
    // Turned off while it plays: it stops, and nobody is waiting for the answer.
    let threads = Arc::strong_count(&sh);
    h.state().fake.play_waits.store(true, Relaxed);
    click(&mut h, "Tocar um som");
    click(&mut h, "Gravar o som do computador");
    until(&mut h, "stopped", |_| Arc::strong_count(&sh) == threads);
    assert_eq!(sh.state().chime, None);
    // Before the computer is being heard, a chime would seem not to arrive. The reminders listen to it all the time.
    sh.state().prefs.remind = false;
    sh.load(Load::Sound);
    until(&mut h, "closed", |_| sh.system.lock().is_none());
    h.state().fake.slow.store(true, Relaxed);
    click(&mut h, "Gravar o som do computador");
    let ready = |h: &Harness<Desk>| !h.get_by_label("Tocar um som").accesskit_node().is_disabled();
    assert!(!ready(&h));
    h.state().fake.slow.store(false, Relaxed);
    until(&mut h, "heard", |_| sh.system.lock().is_some());
    h.run_steps(2);
    assert!(ready(&h));
    // The system gives no sound at all.
    let deaf = Fake::default();
    deaf.deaf.store(true, Relaxed);
    let mut h = desk(deaf, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    until(&mut h, "refused", |_| sh.state().deaf);
    h.run_steps(2);
    assert!(sees(&h, "Não consegui ouvir o som do computador."));
    h.state().fake.deaf.store(false, Relaxed);
    click(&mut h, "Tentar de novo");
    until(&mut h, "listening", |_| sh.system.lock().is_some());
    h.run_steps(2);
    assert!(sees(&h, "Nível do som do computador"));
}

#[test]
fn without_the_screen_the_rest_can_be_chosen_and_tested() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake {
        denied: parking_lot::Mutex::new(vec![Permission::Screen]),
        ..Default::default()
    };
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    until(&mut h, "camera", |_| sh.state().look == Look::Live);
    until(&mut h, "microphone", |_| sh.meter.lock().is_some());
    h.run_steps(2);
    assert!(sees(&h, "Falta liberar a gravação da tela"));
    assert!(sees(&h, "fechar e abrir o Takeo de novo"));
    assert!(sees(&h, "Minha imagem na câmera") && sees(&h, "Microfone: Yeti"));
    click(&mut h, "Testar");
    until(&mut h, "tested", |_| sh.state().trial == Some(Trial::Done));
    // Recording says what is missing instead of failing halfway.
    click(&mut h, "Gravar");
    assert!(sees(&h, "Libere a gravação da tela para continuar."));
    assert_eq!((sh.state().phase, projects(&h).len()), (Phase::Setup, 0));
    assert!(sh.state().picture.is_none());
    // The settings of the system open under a window that is always on top: it steps aside until it is allowed.
    click(&mut h, "Liberar");
    assert_eq!(sh.state().aside, Aside::Asked);
    until(&mut h, "allowed", |_| sh.state().missing.is_empty());
    assert_eq!(sh.state().aside, Aside::No);
    until(&mut h, "the screen", |_| sh.state().picture.is_some());
    until(&mut h, "the computer", |_| sh.system.lock().is_some());
    start(&mut h);
}

#[test]
fn the_image_of_the_person_is_hidden_resized_and_remembered() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = start(&mut h);
    let on = sh.state().on_display;
    let place = |sh: &Shared| {
        let s = sh.state();
        (s.face.at, s.bar.at)
    };
    let whole = |r: Rect| r.x >= on.x && r.y >= on.y && r.right() <= on.right() && r.bottom() <= on.bottom();
    // Bottom right, and the controls on the other side.
    let (face, bar) = place(&sh);
    assert!(whole(face) && whole(bar) && !place::overlaps(face, bar));
    assert!(face.center().x > on.center().x && face.center().y > on.center().y);
    h.run_steps(2);
    for size in [
        FaceSize::Large,
        FaceSize::Small,
        FaceSize::Medium,
        FaceSize::Large,
    ] {
        click(&mut h, "Mudar o tamanho");
        assert_eq!(sh.state().prefs.face_size, size);
        let r = place(&sh).0;
        assert!((r.w - size.points()).abs() < 0.01 && whole(r), "{r:?}");
    }
    // Hidden from the person; the camera goes on being recorded.
    click(&mut h, "Esconder minha imagem");
    assert!(!sees(&h, "Minha imagem na câmera"));
    assert!(!said(&h).contains(&Said::Stopped));
    click(&mut h, "Câmera: mostrar minha imagem");
    assert!(sees(&h, "Minha imagem na câmera"));
    click(&mut h, "Câmera: esconder minha imagem");
    assert!(!sees(&h, "Minha imagem na câmera"));

    // Where it was left, and how large, is where the next recording has it. It is there again: hiding is for one.
    let left = Rect::new(300.0, 200.0, 304.0, 304.0);
    {
        let mut s = sh.state();
        s.face.go(left);
        s.keep_face();
    }
    sh.discard();
    until(&mut h, "back", |_| sh.state().phase == Phase::Setup);
    assert_eq!(h.state().settings.record.face_size, FaceSize::Large);
    start(&mut h);
    let r = place(&sh).0;
    assert!(
        (r.x - left.x).abs() < 0.1 && (r.y - left.y).abs() < 0.1 && r.w == left.w,
        "{r:?}"
    );
    h.run_steps(2);
    assert!(sees(&h, "Minha imagem na câmera"));
    // Without a camera there is nothing to show.
    sh.discard();
    until(&mut h, "back", |_| sh.state().phase == Phase::Setup);
    sh.state().prefs.camera_on = false;
    start(&mut h);
    h.run_steps(2);
    assert!(!sees(&h, "Minha imagem na câmera") && sees(&h, "Ligar a câmera"));
}

#[test]
fn the_image_never_covers_the_controls_nor_leaves_the_display() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    // Both were left in the same corner, where there is nothing above the controls.
    let corner = Some(Spot {
        display: None,
        x: 0.0,
        y: 0.0,
    });
    {
        let mut s = sh.state();
        (s.prefs.bar_at, s.prefs.face_at) = (corner, corner);
    }
    start(&mut h);
    let on = sh.state().on_display;
    let apart = |what: &str| {
        let (bar, r) = {
            let s = sh.state();
            (s.bar.at, s.face.at)
        };
        let whole = r.x >= on.x && r.y >= on.y && r.right() <= on.right() && r.bottom() <= on.bottom();
        assert!(whole && !place::overlaps(r, bar), "{what}: {r:?} {bar:?}");
        (bar, r)
    };
    let (bar, _) = apart("born");
    assert_eq!((bar.x, bar.y), (on.x, on.y));
    h.run_steps(2);
    for _ in 0..3 {
        click(&mut h, "Mudar o tamanho");
        apart("another size");
    }
    // While it was hidden, the controls were moved to its place.
    click(&mut h, "Esconder minha imagem");
    {
        let mut s = sh.state();
        let to = Rect::new(s.face.at.x, s.face.at.y, bar.w, bar.h);
        s.bar.go(to);
    }
    click(&mut h, "Câmera: mostrar minha imagem");
    apart("back");
}

#[test]
fn the_controls_are_born_on_the_recorded_display_and_go_back_to_where_they_were_left() {
    let _turn = speak(Lang::PtBr);
    let fake = Fake::default();
    // The second display is a projector on a Windows desk at 150 %.
    let second = Rect::new(1440.0, 0.0, 1920.0, 1080.0);
    fake.displays.lock()[1] = display(2, "DELL U2723QE", second, 1.5);
    let mut h = desk(fake, Lang::PtBr, setup::SIZE, 1.0, NONE);
    let sh = shared(&h);
    sh.state().prefs.display = Some(2);
    start(&mut h);
    let bar = sh.state().bar.at;
    let k = place::units_of(1.5);
    assert_eq!((bar.w, bar.h), (bar::SIZE.x * k, bar::SIZE.y * k));
    let holds = |d: Rect, r: Rect| r.x >= d.x && r.right() <= d.right() && r.bottom() <= d.bottom();
    assert!(holds(second, bar) && holds(second, sh.state().face.at));
    // Left at the top on the right.
    let corner = Rect::new(second.right() - bar.w, 0.0, bar.w, bar.h);
    {
        let mut s = sh.state();
        s.bar.go(corner);
        s.keep_bar();
    }
    sh.discard();
    until(&mut h, "back", |_| sh.state().phase == Phase::Setup);
    // The same corner of the display that is recorded now.
    sh.state().prefs.display = Some(1);
    start(&mut h);
    let r = sh.state().bar.at;
    assert_eq!((r.x, r.y, r.w), (1440.0 - bar::SIZE.x, 0.0, bar::SIZE.x));
}

#[test]
fn what_was_chosen_is_there_the_next_time() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, FRONT);
    let sh = shared(&h);
    until(&mut h, "microphone", |_| sh.meter.lock().is_some());
    h.run_steps(2);
    // Nothing was ever chosen: the windows are offered at once.
    click(&mut h, "Janela");
    assert!(sees(&h, "Qual janela?"));
    click(&mut h, "Documentação, Safari");
    assert_eq!(sh.state().page, None);
    assert_eq!(source(&sh.state()).ok(), Some(Source::Window(13)));
    until(&mut h, "its picture", |_| {
        sh.state()
            .picture
            .as_ref()
            .is_some_and(|p| p.0 == Source::Window(13))
    });
    h.get_by_label("Microfone: Yeti Stereo Microphone").click();
    h.run_steps(2);
    click(&mut h, "Microfone do MacBook");
    click(&mut h, "Gravar com a câmera");
    click(&mut h, "Contagem: 5 s");
    sh.state().prefs.region = Some((1, Rect::new(0.25, 0.25, 0.5, 0.5)));
    h.run_steps(2);
    let kept = h.state().settings.clone();
    let kept: Settings = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
    assert_eq!(kept, h.state().settings);

    h.state_mut().settings = kept;
    let sh = reopen(&mut h, None);
    until(&mut h, "loaded", |_| sh.state().window.is_some());
    until(&mut h, "microphone", |_| {
        sh.meter.lock().as_ref().is_some_and(|m| m.0 == "mac")
    });
    let s = sh.state();
    assert_eq!(source(&s).ok(), Some(Source::Window(13)));
    assert_eq!((s.prefs.camera_on, s.prefs.countdown), (false, 5));
    drop(s);
    // The area of the last time is there, and so is its display.
    sh.choose(Mode::Area);
    let area = |display| Source::Region {
        display,
        rect: Rect::new(0.25, 0.25, 0.5, 0.5),
    };
    assert_eq!(source(&sh.state()).ok(), Some(area(1)));
    assert_eq!(sh.state().phase, Phase::Setup);
    // On a display that was unplugged it is asked again.
    sh.state().prefs.region = Some((7, Rect::new(0.25, 0.25, 0.5, 0.5)));
    sh.choose(Mode::Area);
    assert_eq!(sh.state().phase, Phase::Choosing);
}

#[test]
fn a_window_is_found_again_by_its_name() {
    let mut s = State::new(&Settings::default(), None);
    let w = |id, app: &str, title: &str| WindowInfo {
        id,
        app: app.into(),
        title: title.into(),
        bounds: Rect::default(),
    };
    s.windows = vec![
        w(1, "Safari", "Notas"),
        w(2, "Safari", "Aula 3"),
        w(3, "Keynote", "Aula 4"),
    ];
    let find = |s: &State| s.find_window().map(|w| w.id);
    assert_eq!(find(&s), None);
    s.prefs.window = Some(("Safari".into(), "Aula 3".into()));
    assert_eq!(find(&s), Some(2));
    // Its title changed while it is open.
    s.window = Some(w(1, "Safari", "Aula 3"));
    assert_eq!(find(&s), Some(1));
    // Reopened with another document: only when there is no doubt.
    s.window = None;
    s.prefs.window = Some(("Keynote".into(), "Aula 3".into()));
    assert_eq!(find(&s), Some(3));
    s.prefs.window = Some(("Safari".into(), "Aula 9".into()));
    assert_eq!(find(&s), None);
}

/// The windows that the recorder declares, as the system would create them.
struct Desktop {
    ctx: egui::Context,
    out: egui::FullOutput,
}
type Commands = Vec<egui::ViewportCommand>;
impl Desktop {
    fn new() -> Self {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ctx.set_embed_viewports(false);
        let out = Default::default();
        Self { ctx, out }
    }
    fn declare<T>(&mut self, show: impl FnOnce(&egui::Context) -> T) -> Vec<&'static str> {
        let show = std::cell::Cell::new(Some(show));
        self.out = self.ctx.run_ui(Default::default(), |ui| {
            if let Some(f) = show.take() {
                f(ui.ctx());
            }
        });
        self.out.textures_delta.clear();
        let name = |id| match id {
            id if id == card_id() => "card",
            id if id == bar_id() => "bar",
            id if id == face_id() => "face",
            id if id == overlay_id() => "overlay",
            id if id == notice_id() => "notice",
            _ => "area",
        };
        let all = self.out.viewport_output.keys();
        let mut all: Vec<_> = all
            .filter(|id| **id != egui::ViewportId::ROOT)
            .map(|id| name(*id))
            .collect();
        all.sort_unstable();
        all
    }
    /// One pass of a window: whether it drew something, and what it asked of the system.
    fn pass(&self, id: egui::ViewportId, draw: &Arc<egui::DeferredViewportUiCallback>) -> (bool, Commands) {
        self.feel(id, draw, None, vec![])
    }
    /// The same of a window of this size, with the hand on it.
    fn feel(
        &self,
        id: egui::ViewportId,
        draw: &Arc<egui::DeferredViewportUiCallback>,
        size: Option<Vec2>,
        events: Vec<egui::Event>,
    ) -> (bool, Commands) {
        let mut input = egui::RawInput {
            viewport_id: id,
            screen_rect: size.map(|s| egui::Rect::from_min_size(Pos2::ZERO, s)),
            events,
            ..Default::default()
        };
        input.viewports.insert(id, Default::default());
        let mut out = self.ctx.run_ui(input, |ui| draw(ui));
        out.textures_delta.clear();
        for (other, w) in &out.viewport_output {
            let known = [id, egui::ViewportId::ROOT].contains(other);
            assert!(known || w.viewport_ui_cb.is_some(), "nobody declared it");
        }
        let drawn = out.shapes.iter().any(|s| s.shape != egui::Shape::Noop);
        (drawn, out.viewport_output[&id].commands.clone())
    }
}

/// Its windows were measured to fit on small displays: larger letters would be cut there.
#[test]
fn letters_enlarged_with_the_keyboard_wait_outside_the_recorder() {
    let ctx = Desktop::new().ctx;
    // How large the letters are after this key. It counts from the next pass on.
    let press = |key: Option<Key>| {
        let event = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        for events in [key.map(event).into_iter().collect(), vec![]] {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |_| {}).textures_delta.clear();
        }
        ctx.zoom_factor()
    };
    assert_eq!(press(Some(Key::Equals)), 1.1);
    let rec = Recorder::open(&ctx, Arc::new(Fake::default()), &Settings::default(), None);
    assert_eq!([press(None), press(Some(Key::Equals))], [1.0, 1.0]);
    drop(rec);
    assert_eq!([press(None), press(Some(Key::Equals))], [1.1, 1.2]);
}

/// The system gives it to the window that is pressed, and has the mouse until the end of a drag, which it does not tell.
#[test]
fn the_keyboard_goes_back_after_what_floats_is_moved() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    let sh = start(&mut h);
    type Show = fn(&egui::Context, &Arc<Shared>) -> egui::ViewportId;
    let image = Vec2::splat(sh.state().prefs.face_size.points());
    for (show, size, at) in [
        (bar::show as Show, bar::SIZE, bar::GRIP),
        (camera::show, image, image / 2.0),
    ] {
        let mut screen = Desktop::new();
        let mut id = egui::ViewportId::ROOT;
        screen.declare(|ctx| id = show(ctx, &sh));
        let draw = screen.out.viewport_output[&id].viewport_ui_cb.clone().unwrap();
        let hand = |e: Option<egui::Event>| screen.feel(id, &draw, Some(size), e.into_iter().collect()).1;
        let to = |x: f32| egui::Event::PointerMoved(at.to_pos2() + vec2(x, 0.0));
        // Its first pass only protects it.
        for e in [None, None, Some(to(0.0))] {
            hand(e);
        }
        hand(Some(egui::Event::PointerButton {
            pos: at.to_pos2(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }));
        assert!(!sh.state().give_back);
        let asked = hand(Some(to(30.0))).contains(&egui::ViewportCommand::StartDrag);
        assert_eq!(asked, cfg!(not(windows)), "there we move it");
        assert!(std::mem::take(&mut sh.state().give_back));
    }
}

/// The choices come back, and they need it themselves.
#[test]
fn the_keyboard_stays_when_the_recording_is_thrown_away() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, bar::SIZE, 1.0, |ui, sh| {
        bar::contents(ui, sh);
    });
    let sh = start(&mut h);
    // It asks first.
    for goes_back in [true, false] {
        h.run_steps(2);
        h.get_by_label("Descartar").click();
        h.step();
        assert_eq!(sh.state().give_back, goes_back);
    }
}

/// The rehearsal presses them with the mouse of the system, on the machines that build the installers.
#[test]
fn a_hand_from_outside_finds_the_controls() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, bar::SIZE, 1.0, |ui, sh| {
        bar::contents(ui, sh);
    });
    let sh = start(&mut h);
    h.run_steps(2);
    assert!(h.get_by_label("Pausar").rect().contains(bar::PAUSE.to_pos2()));
    let on = |r: &egui::Rect| r.contains(bar::GRIP.to_pos2());
    assert!(!h.query_all_by_role(Role::Button).any(|b| on(&b.rect())));
    sh.state()
        .bar
        .go(Rect::new(100.0, 50.0, bar::SIZE.x * 1.5, bar::SIZE.y * 1.5));
    let [grip, pause] = h.state().rec.as_ref().unwrap().handles();
    assert_eq!((grip.x, grip.y), (100.0 + 15.0 * 1.5, 50.0 + 59.0 * 1.5));
    assert_eq!((pause.x, pause.y), (100.0 + 348.0 * 1.5, 50.0 + 32.0 * 1.5));
}

#[test]
fn each_moment_has_its_windows_and_none_is_recorded() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    let sh = shared(&h);
    let mut screen = Desktop::new();
    let mut now = |h: &Harness<Desk>| {
        let rec = h.state().rec.as_ref().unwrap();
        let all = screen.declare(|ctx| rec.show(ctx));
        // Each one asks to be left out before anything of it is seen.
        let protected = egui::ViewportCommand::ContentProtected(true);
        for (id, w) in &screen.out.viewport_output {
            if let Some(draw) = &w.viewport_ui_cb {
                let (drawn, asked) = Desktop::new().pass(*id, draw);
                assert!(!drawn && asked.contains(&protected), "{all:?}");
            }
        }
        all
    };
    assert_eq!(now(&h), ["card"]);
    sh.mark_area();
    assert_eq!(now(&h), ["area", "area", "card"]);
    sh.set_phase(Phase::Setup);
    sh.state().prefs.countdown = 3;
    sh.record();
    let all = ["bar", "face", "overlay"];
    assert_eq!(now(&h), all);
    sh.discard();
    until(&mut h, "back", |_| sh.state().phase == Phase::Setup);
    sh.state().prefs.countdown = 0;
    start(&mut h);
    assert_eq!(now(&h), all);
    sh.mark();
    assert_eq!(now(&h), ["bar", "face", "notice", "overlay"]);
    sh.state().notice = None;
    sh.show_face(false);
    assert_eq!(now(&h), ["bar", "overlay"]);
    sh.show_face(true);
    // Starting over does not close them: they would blink.
    sh.set_phase(Phase::Clearing);
    assert_eq!(now(&h), all);
    sh.set_phase(Phase::Saving);
    assert_eq!(now(&h), ["bar"]);
}

/// For a window that it does not know, egui makes one up as soon as somebody asks to draw it again. It would open empty,
/// with a frame, over the lesson.
#[test]
fn no_window_opens_that_nobody_declared() {
    let folder = tempfile::tempdir().unwrap();
    let mut settings = Settings {
        projects: folder.path().into(),
        ..Default::default()
    };
    settings.record.countdown = 0;
    settings.record.camera_on = true;
    let fake = Arc::new(Fake::default());
    let mut screen = Desktop::new();
    let mut rec = Recorder::open(&screen.ctx, fake.clone(), &settings, None);
    let sh = rec.shared.clone();
    // As in the program: each window has passes of its own, and only those of the main one declare them.
    let mut until = |phase: Phase, windows: &[&str]| {
        for _ in 0..600 {
            for (id, w) in screen.out.viewport_output.clone() {
                if let Some(draw) = &w.viewport_ui_cb {
                    screen.pass(id, draw);
                }
            }
            let now = screen.declare(|ctx| {
                rec.logic(ctx, &mut settings);
                rec.show(ctx);
            });
            if rec.phase() == phase && now == windows && sh.state().listed {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never {phase:?} with {windows:?}");
    };
    until(Phase::Setup, &["card"]);
    sh.record();
    until(Phase::Recording, &["bar", "face", "overlay"]);
    sh.notice(Tone::Info, "Um aviso".into());
    until(Phase::Recording, &["bar", "face", "notice", "overlay"]);
    sh.show_face(false);
    until(Phase::Recording, &["bar", "notice", "overlay"]);
    sh.discard();
    until(Phase::Setup, &["card"]);
}

#[test]
fn the_name_of_the_controls_has_the_time() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, setup::SIZE, 1.0, NONE);
    let sh = start(&mut h);
    until(&mut h, "the time", |_| sh.state().status.elapsed > 0);
    let mut screen = Desktop::new();
    screen.declare(|ctx| bar::show(ctx, &sh));
    let draw = screen.out.viewport_output[&bar_id()]
        .viewport_ui_cb
        .clone()
        .unwrap();
    let titles = |screen: &Desktop| {
        let (_, all) = screen.pass(bar_id(), &draw);
        all.into_iter().find_map(|c| match c {
            egui::ViewportCommand::Title(t) => Some(t),
            _ => None,
        })
    };
    assert_eq!(titles(&screen), None, "nothing before it is protected");
    assert_eq!(titles(&screen).as_deref(), Some("01:23 · Gravador do Takeo"));
    // Only when the second changes.
    assert_eq!(titles(&screen), None);
    sh.state().status.elapsed += 1_000_000;
    assert_eq!(titles(&screen).as_deref(), Some("01:24 · Gravador do Takeo"));
}
