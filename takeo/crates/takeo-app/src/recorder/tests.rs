//! The recorder without a system around it: each window drawn alone, and whole recordings on a computer that does
//! not exist.

use super::*;
use crate::fake::{display, look, speak, until, Fake, Said};
use crate::i18n::Lang;
use egui::{vec2, Key, Modifiers, Pos2, Vec2};
use egui_kittest::{kittest::Queryable, Harness};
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
    until(&mut h, "loaded", |d| {
        let s = d.rec.as_ref().unwrap().shared.state();
        s.loaded.is_some() && !s.mics.is_empty()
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
const LANGS: [(&str, Lang); 2] = [("pt", Lang::PtBr), ("en", Lang::En)];
const NONE: Paint = |_, _| {};

#[test]
fn the_bar_in_every_state() {
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        for ppp in [1.0, 2.0] {
            let bar: Paint = |ui, sh| bar::contents(ui, sh);
            let mut h = desk(Fake::default(), lang, bar::SETUP, ppp, bar);
            h.run_steps(3);
            look(&mut h, &format!("bar-setup-{l}-{ppp}"));
            let sh = shared(&h);
            h.state().fake.denied.lock().push(Permission::Screen);
            sh.check_permissions();
            h.run_steps(2);
            look(&mut h, &format!("bar-blocked-{l}-{ppp}"));

            let mut h = desk(Fake::default(), lang, bar::LIVE, ppp, bar);
            let sh = shared(&h);
            sh.set_phase(Phase::Countdown {
                until: Instant::now() + Duration::from_millis(2600),
            });
            h.run_steps(2);
            look(&mut h, &format!("bar-countdown-{l}-{ppp}"));
            sh.set_phase(Phase::Setup);
            start(&mut h);
            h.run_steps(3);
            look(&mut h, &format!("bar-live-{l}-{ppp}"));
            sh.toggle_board();
            h.run_steps(2);
            look(&mut h, &format!("bar-board-{l}-{ppp}"));
            sh.toggle_board();
            sh.state().discarding = true;
            h.run_steps(2);
            look(&mut h, &format!("bar-discard-{l}-{ppp}"));
            sh.state().discarding = false;
            sh.pause();
            until(&mut h, "paused", |d| d.fake.status.lock().paused);
            h.state().fake.status.lock().warnings = vec!["A câmera foi desconectada.".into()];
            std::thread::sleep(Duration::from_millis(120));
            h.run_steps(3);
            look(&mut h, &format!("bar-paused-{l}-{ppp}"));
        }
    }
}

#[test]
fn the_lists() {
    let all: [(Popover, &str, Vec2, Paint); 5] = [
        (Popover::Displays, "displays", vec2(520.0, 236.0), |u, s| {
            panel::contents(u, s, Popover::Displays)
        }),
        (Popover::Windows, "windows", vec2(690.0, 460.0), |u, s| {
            panel::contents(u, s, Popover::Windows)
        }),
        (Popover::Camera, "camera", vec2(320.0, 134.0), |u, s| {
            panel::contents(u, s, Popover::Camera)
        }),
        (Popover::Mic, "mic", vec2(320.0, 256.0), |u, s| {
            panel::contents(u, s, Popover::Mic)
        }),
        (Popover::Options, "options", vec2(380.0, 356.0), |u, s| {
            panel::contents(u, s, Popover::Options)
        }),
    ];
    for (l, lang) in LANGS {
        let _turn = speak(lang);
        for (p, name, size, paint) in all {
            for ppp in [1.0, 2.0] {
                let mut h = desk(Fake::default(), lang, size, ppp, paint);
                let sh = shared(&h);
                if p == Popover::Mic {
                    h.state().fake.denied.lock().push(Permission::Microphone);
                    sh.check_permissions();
                }
                sh.state().popover = Some((p, 0.0));
                sh.load(Load::Sources);
                let thumbs = match p {
                    Popover::Displays => 2,
                    Popover::Windows => 5,
                    _ => 0,
                };
                until(&mut h, "pictures", |_| sh.state().thumbs.len() == thumbs);
                assert_eq!(panel::size(p, &sh.state()), size, "{name}");
                h.run_steps(2);
                look(&mut h, &format!("panel-{name}-{l}-{ppp}"));
            }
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
        sh.choose(Mode::Area, 0.0);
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
        let (id, r) = sh.state().region.unwrap();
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
        let r = sh.state().region.unwrap().1;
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

#[test]
fn an_area_too_small_is_not_an_area() {
    let _turn = speak(Lang::PtBr);
    let paint: Paint =
        |ui, sh| overlay::chooser(ui, sh, &display(1, "", Rect::new(0.0, 0.0, 1440.0, 900.0), 1.0));
    let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, paint);
    let sh = shared(&h);
    sh.choose(Mode::Area, 0.0);
    drag(
        &mut h,
        &[
            egui::pos2(300.0, 200.0),
            egui::pos2(312.0, 210.0),
            egui::pos2(320.0, 215.0),
        ],
    );
    h.run_steps(2);
    assert_eq!(sh.state().region, None);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(sh.state().phase, Phase::Setup);
    // Without an area, recording says what is missing instead of starting.
    sh.record();
    assert!(sh.state().current_notice().is_some_and(|n| n.1.contains("área")));
    assert!(said(&h).is_empty());
}

#[test]
fn from_the_first_click_to_the_project() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, bar::SETUP, 1.0, |ui, sh| {
        bar::contents(ui, sh)
    });
    h.run_steps(2);
    let computer = if cfg!(target_os = "macos") { "Mac" } else { "PC" };
    h.get_by_label(format!("Som do {computer}: Ligado").as_str())
        .click();
    h.run_steps(2);
    h.get_by_label("Gravar").click();
    until(&mut h, "recording", |d| {
        d.rec.as_ref().unwrap().phase() == Phase::Recording
    });
    h.run_steps(2);
    assert_eq!(
        said(&h),
        [Said::Started(
            "Display(1)".into(),
            Some("cam".into()),
            Some("yeti".into()),
            false
        )]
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
    let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, |ui, sh| {
        overlay::contents(ui, sh)
    });
    // The second display, larger than this window: one point here is 1.5 units there.
    let sh = shared(&h);
    start(&mut h);
    {
        let mut s = sh.state();
        s.on_display = Rect::new(1440.0, 0.0, 2160.0, 1350.0);
        s.area = s.on_display;
    }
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
    let sh = shared(&h);
    {
        let mut s = sh.state();
        s.on_display = Rect::new(0.0, 0.0, 1440.0, 900.0);
        s.area = s.on_display;
        s.bar = Rect::new(440.0, 760.0, 560.0, 68.0);
    }
    start(&mut h);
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
    // The bar is inside the drawing, and stops the recording from there.
    h.get_by_label("Parar").click();
    until(&mut h, "finished", |d| d.end.is_some());
}

#[test]
fn a_device_that_fails_goes_back_to_the_choices_and_leaves_nothing_behind() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, bar::SETUP, 1.0, NONE);
    h.state().fake.start_fails.store(true, Relaxed);
    let sh = shared(&h);
    sh.record();
    until(&mut h, "refused", |_| {
        let s = sh.state();
        s.phase == Phase::Setup && s.notice.is_some()
    });
    assert!(sh.state().current_notice().is_some_and(|n| n.1.contains("Yeti")));
    assert_eq!(std::fs::read_dir(h.state().folder.path()).unwrap().count(), 0);
}

#[test]
fn a_recording_that_ends_badly_is_kept() {
    let _turn = speak(Lang::PtBr);
    // The program that records cannot close its files.
    let mut h = desk(Fake::default(), Lang::PtBr, bar::SETUP, 1.0, NONE);
    start(&mut h);
    h.state().fake.stop_fails.store(true, Relaxed);
    shared(&h).stop();
    until(&mut h, "rescued", |d| d.end.is_some());
    assert!(matches!(h.state_mut().end, Some(Outcome::Finished { .. })));

    // The recording stops by itself: the disk is full, the window was closed.
    let mut h = desk(Fake::default(), Lang::PtBr, bar::SETUP, 1.0, NONE);
    start(&mut h);
    h.state().fake.status.lock().failure = Some("O disco encheu.".into());
    until(&mut h, "stopped", |d| d.end.is_some());
    let Some(Outcome::Finished { note, .. }) = h.state_mut().end.take() else {
        panic!("lost")
    };
    assert_eq!(note.as_deref(), Some("O disco encheu."));
}

#[test]
fn closing_the_program_keeps_what_is_being_recorded() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, bar::SETUP, 1.0, NONE);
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

#[test]
fn discarding_asks_and_then_removes_everything() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, bar::LIVE, 1.0, |ui, sh| {
        bar::contents(ui, sh)
    });
    start(&mut h);
    h.run_steps(2);
    h.get_by_label("Descartar").click();
    h.run_steps(2);
    h.get_by_label("Continuar gravando").click();
    h.run_steps(2);
    assert_eq!(shared(&h).state().phase, Phase::Recording);
    h.get_by_label("Descartar").click();
    h.run_steps(2);
    h.get_by_label("Descartar").click();
    until(&mut h, "back", |d| {
        d.rec.as_ref().unwrap().phase() == Phase::Setup
    });
    assert_eq!(std::fs::read_dir(h.state().folder.path()).unwrap().count(), 0);
}

#[test]
fn shortcuts_do_what_the_buttons_do() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, bar::SETUP, 1.0, NONE);
    let act = |h: &Harness<Desk>, a| h.state().rec.as_ref().unwrap().action(a);
    // Nothing to draw on yet.
    act(&h, Action::Pen);
    assert!(!shared(&h).state().pen.drawing);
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
    act(&h, Action::Record);
    until(&mut h, "finished", |d| d.end.is_some());
    assert!(said(&h).contains(&Said::Marked));
}

#[test]
fn a_window_that_closed_is_not_recorded() {
    let _turn = speak(Lang::PtBr);
    let h = desk(Fake::default(), Lang::PtBr, bar::SETUP, 1.0, NONE);
    let sh = shared(&h);
    sh.state().mode = Mode::Window;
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
fn without_displays_the_bar_still_appears_and_says_so() {
    let _turn = speak(Lang::PtBr);
    let blind = Fake {
        blind: true,
        ..Default::default()
    };
    let mut h = desk(blind, Lang::PtBr, SCREEN, 1.0, |ui, sh| {
        bar::place_without_displays(ui.ctx(), &mut sh.state())
    });
    h.run_steps(2);
    let sh = shared(&h);
    let s = sh.state();
    assert!(
        s.bar.w >= bar::SETUP.x && s.bar.x >= 0.0 && s.bar.y > 0.0,
        "{:?}",
        s.bar
    );
    assert!(s.current_notice().is_some_and(|n| n.0 == Tone::Bad));
    drop(s);
    sh.record();
    assert_eq!(sh.state().phase, Phase::Setup);
}

#[test]
fn recording_more_joins_the_project_as_it_is_now() {
    let _turn = speak(Lang::PtBr);
    let mut h = desk(Fake::default(), Lang::PtBr, SCREEN, 1.0, NONE);
    let path = h.state().folder.path().join("Aula.takeo");
    std::fs::create_dir_all(&path).unwrap();
    let save = |name: &str| {
        let p = Project {
            name: name.into(),
            ..Default::default()
        };
        std::fs::write(path.join("project.json"), serde_json::to_vec(&p).unwrap()).unwrap();
    };
    save("Before");
    let d = h.state_mut();
    let dir = ProjectDir { dir: path.clone() };
    d.rec = Some(Recorder::open(
        &d.rec.as_ref().unwrap().shared.ctx.clone(),
        d.fake.clone(),
        &d.settings,
        Some((dir, "Aula".into())),
    ));
    until(&mut h, "loaded", |d| {
        d.rec.as_ref().unwrap().shared.state().loaded.is_some()
    });
    let sh = start(&mut h);
    save("Meanwhile");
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
    let mut h = desk(fake, Lang::PtBr, vec2(320.0, 256.0), 1.0, |ui, sh| {
        panel::contents(ui, sh, Popover::Mic)
    });
    let sh = shared(&h);
    let shows = |sh: &Shared| {
        let s = sh.state();
        (s.phase, s.popover.map(|p| p.0))
    };
    sh.record();
    assert_eq!(shows(&sh), (Phase::Setup, Some(Popover::Mic)));
    h.run_steps(2);
    h.get_by_label("Liberar").click();
    until(&mut h, "allowed", |_| sh.state().missing == [Permission::Camera]);
    sh.record();
    assert_eq!(shows(&sh), (Phase::Setup, Some(Popover::Camera)));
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
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    ctx.set_embed_viewports(false);
    let id = egui::ViewportId::from_hash_of("takeo-notice");
    let declare = |sh: &Arc<Shared>| {
        let mut out = ctx.run_ui(Default::default(), |ui| panel::show_notice(ui.ctx(), sh));
        out.textures_delta.clear();
        out.viewport_output.get(&id).cloned()
    };
    // The system makes a new window for each one.
    for n in 1..=2 {
        sh.notice(Tone::Warn, format!("Aviso {n}"));
        let draw = declare(&sh).unwrap().viewport_ui_cb.unwrap();
        let pass = || {
            let mut input = egui::RawInput {
                viewport_id: id,
                ..Default::default()
            };
            input.viewports.insert(id, Default::default());
            let mut out = ctx.run_ui(input, |ui| draw(ui));
            out.textures_delta.clear();
            let drawn = out.shapes.iter().any(|s| s.shape != egui::Shape::Noop);
            let protected = egui::ViewportCommand::ContentProtected(true);
            (drawn, out.viewport_output[&id].commands.contains(&protected))
        };
        assert_eq!(pass(), (false, true), "{n}");
        assert!(pass().0, "{n}");
        sh.state().notice = None;
        assert!(declare(&sh).is_none());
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
            s.display = Some(2);
            if region {
                s.mode = Mode::Area;
                s.region = Some((2, Rect::new(0.5, 0.0, 0.5, 0.5)));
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
