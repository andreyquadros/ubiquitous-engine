//! How the person appears: from what is clicked in the panel to the project, and the jobs behind it.

use super::*;
use crate::editor::inspector::portrait;
use crate::prefs;
use egui::accesskit::{Role, Toggled};
use takeo_core::demo::RECORDED;
use takeo_core::geom::Color;

/// Tall enough for the whole panel, so that everything in it can be clicked.
const TALL: (f32, f32) = (1440.0, 2360.0);

/// The panel over a project whose faces were already looked for: only what is clicked changes it.
fn panel(lang: Lang, size: (f32, f32)) -> Rig {
    let mut p = demo();
    p.takes.iter_mut().for_each(|t| t.faces = Some(vec![]));
    let mut r = rig_with(lang, size, 1.0, p, Fake::default(), false);
    r.d().tab = Tab::Camera;
    r.settle();
    r
}
/// Of the swatches: `Contorno: Verde`.
fn of(what: K, color: K) -> String {
    format!("{}: {}", t(what), t(color))
}
impl Rig {
    fn camera(&self) -> &CameraStyle {
        &self.p().camera
    }
    fn chosen(&self, label: &str) -> bool {
        self.h.get_by_label(label).accesskit_node().toggled() == Some(Toggled::True)
    }
    /// Takes the bar of a slider to a place from 0 to 1.
    fn slide(&mut self, label: &str, to: f32) {
        let r = self.h.get_by_role_and_label(Role::Slider, label).rect();
        self.drag(r.center(), at(r, to, 0.5));
    }
    /// The search for the face that nobody asked for keeps nobody in the project: `busy` does not tell about it.
    fn running(&self) -> bool {
        let e = &self.h.state().e;
        e.busy().is_some() || e.work.looking()
    }
    /// Until nothing runs behind the window.
    fn finished(&mut self) {
        let end = Instant::now() + self.patience;
        while self.running() {
            assert!(Instant::now() < end, "the job does not end");
            std::thread::sleep(Duration::from_millis(5));
            self.h.run_steps(2);
        }
        self.settle();
    }
    /// How far the job says it is; it runs on another thread.
    fn told(&mut self, percent: &str) {
        let end = Instant::now() + self.patience;
        while self.h.query_by_label(percent).is_none() {
            assert!(Instant::now() < end, "nobody says {percent}");
            std::thread::sleep(Duration::from_millis(5));
            self.h.run_steps(2);
        }
    }
    fn looked(&self) -> Vec<Id> {
        self.fake.looked.lock().clone()
    }
}
fn face() -> Vec<FaceAt> {
    vec![FaceAt {
        t: 0,
        at: R::new(0.4, 0.2, 0.2, 0.3),
    }]
}

#[test]
fn the_whole_panel_can_be_reached() {
    for (lang, tag) in [(Lang::PtBr, "pt"), (Lang::En, "en")] {
        let mut r = panel(lang, TALL);
        r.at(12 * SEC);
        r.click(t(K::LookNeon));
        r.shot(&format!("camera-all-{tag}"));
        drop(r);

        // In the smallest window it scrolls, to the last thing in it.
        let mut r = panel(lang, (960.0, 600.0));
        r.click(t(K::LookGradient));
        for (n, k) in [
            K::TwoColors,
            K::Intensity,
            K::EdgeDistance,
            K::Closeness,
            K::AlwaysLook,
        ]
        .into_iter()
        .enumerate()
        {
            r.h.get_by_label(t(k)).scroll_to_me();
            r.settle();
            r.shot(&format!("camera-small-{n}-{tag}"));
        }
        r.click(t(K::AlwaysLook));
        r.h.get_by_label(t(K::AlwaysLookOff));
    }
}

#[test]
fn a_ready_look_dresses_the_camera_in_one_step() {
    for lang in [Lang::PtBr, Lang::En] {
        let mut r = panel(lang, TALL);
        assert!(r.chosen(t(K::LookClean)), "a new camera is the first of them");
        let looks = portrait::ready();
        for (name, look) in looks.iter().skip(1).chain(&looks[..1]) {
            let before = r.p().clone();
            r.click(t(*name));
            assert!(portrait::alike(r.camera(), look), "{}", t(*name));
            assert_eq!(looks.iter().filter(|l| r.chosen(t(l.0))).count(), 1);
            assert!(r.chosen(t(*name)));
            let same = |c: &CameraStyle| (c.layout, c.size, c.margin, c.mirror, c.zoom, c.enabled);
            assert_eq!(same(r.camera()), same(&before.camera), "it stays where it was");
            let after = r.p().clone();
            r.undone(&before);
            r.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
            assert_eq!(*r.p(), after);
        }
        // Anything changed by hand is no longer that look.
        r.click(&of(K::Border, K::ToneGreen));
        assert!(looks.iter().all(|l| !r.chosen(t(l.0))));
    }
}

#[test]
fn a_colour_turns_the_outline_on() {
    let mut r = panel(Lang::PtBr, TALL);
    let before = r.p().clone();
    assert!(r.chosen(&of(K::Border, K::NoBorder)));
    r.click("Contorno: Verde");
    let green = Color::hex(0x22C55E);
    assert_eq!(
        (r.camera().border, r.camera().border_color),
        (CameraStyle::OUTLINE, green)
    );
    assert!(r.chosen("Contorno: Verde") && !r.chosen("Contorno: Sem contorno"));
    r.undone(&before);
    r.click("Contorno: Verde");

    // Another colour keeps the thickness that was chosen, which was one step.
    let thin = r.p().clone();
    r.slide(t(K::Thickness), 0.8);
    r.undone(&thin);
    r.slide(t(K::Thickness), 0.8);
    let thick = r.camera().border;
    assert!(thick > 2.0 * CameraStyle::OUTLINE);
    r.click("Contorno: Rosa");
    assert_eq!(
        (r.camera().border, r.camera().border_color),
        (thick, Color::hex(0xF472B6))
    );

    r.click(t(K::TwoColors));
    assert!(r
        .camera()
        .border_color_to
        .is_some_and(|c| c != r.camera().border_color));
    r.click(&of(K::ColorTo, K::ToneBlue));
    assert_eq!(r.camera().border_color_to, Some(Color::hex(0x3B82F6)));
    r.click(t(K::TwoColors));
    assert_eq!(r.camera().border_color_to, None);

    r.click(t(K::TwoColors));
    r.click("Contorno: Sem contorno");
    assert_eq!((r.camera().border, r.camera().border_color_to), (0.0, None));
    assert!(r.h.query_by_label(t(K::TwoColors)).is_none());
}

#[test]
fn any_other_colour_can_be_chosen() {
    let mut r = panel(Lang::PtBr, TALL);
    r.click("Contorno: Verde");
    let before = r.p().clone();
    r.click("Contorno: Outra cor");
    assert_eq!(*r.p(), before, "looking is not choosing");
    let bar = |r: &Rig| r.h.get_by_label("Cor").rect();
    let square = |r: &Rig| r.h.get_by_label("Força e luz").rect();
    let (from, to) = (at(square(&r), 0.2, 0.8), at(square(&r), 1.0, 0.0));
    r.drag(from, to);
    let vivid = r.camera().border_color;
    assert!(vivid.g == 1.0 && vivid.r == 0.0, "{vivid:?}");
    r.undone(&before);
    r.drag(from, to);
    // Down to black and back: the hue was not forgotten.
    r.drag(to, at(square(&r), 1.0, 1.0));
    assert_eq!(r.camera().border_color, Color::BLACK);
    r.drag(from, to);
    assert_eq!(r.camera().border_color, vivid);
    r.shot("camera-colour");
    let red = at(bar(&r), 0.0, 0.5);
    r.drag(at(bar(&r), 0.5, 0.5), red);
    assert_eq!(r.camera().border_color, Color::hex(0xFF0000));
    r.key(Modifiers::NONE, Key::Escape);
    assert!(r.h.query_by_label("Força e luz").is_none());
    assert!(r.chosen("Contorno: Outra cor") && !r.chosen("Contorno: Verde"));
}

#[test]
fn the_colour_of_a_school_can_be_written() {
    for (lang, name) in [(Lang::PtBr, "Código da cor"), (Lang::En, "Color code")] {
        let mut r = panel(lang, TALL);
        r.click(&of(K::Border, K::ToneGreen));
        let before = r.p().clone();
        r.click(&of(K::Border, K::ToneOther));
        let shown = |r: &Rig| r.h.get_by_role_and_label(Role::TextInput, name).value().unwrap();
        // Every colour the camera had while it was typed.
        let write = |r: &mut Rig, code: &str| {
            r.h.get_by_role_and_label(Role::TextInput, name).click();
            r.settle();
            r.key(Modifiers::COMMAND, Key::A);
            let mut had = vec![];
            for c in code.chars() {
                r.h.event(egui::Event::Text(c.into()));
                r.settle();
                had.push(r.camera().border_color);
            }
            had.dedup();
            had
        };
        let (green, school) = (Color::hex(0x22C55E), Color::hex(0x1A73E8));
        assert_eq!(shown(&r), "#22C55E");
        assert_eq!(write(&mut r, "#1a73e8"), [green, school]);
        assert_eq!(shown(&r), "#1a73e8", "nothing is rewritten under the cursor");
        r.shot(&format!("camera-code-{lang:?}"));
        r.key(Modifiers::NONE, Key::Enter);
        assert_eq!(shown(&r), "#1A73E8");
        r.undone(&before);
        // Two more digits let through what is behind.
        let through = school.alpha(128.0 / 255.0);
        assert_eq!(write(&mut r, "1A73E880"), [green, school, through]);
    }
}

#[test]
fn a_colour_turns_the_shadow_on() {
    let mut r = panel(Lang::PtBr, TALL);
    assert!(r.chosen("Sombra: Preto"));
    r.click("Sombra: Sem sombra");
    assert_eq!(r.camera().shadow, 0.0);
    r.click("Sombra: Roxo");
    let usual = CameraStyle::default().shadow;
    assert_eq!(
        (r.camera().shadow, r.camera().shadow_color),
        (usual, Color::hex(0x8B5CF6))
    );
    r.slide(t(K::Intensity), 1.0);
    assert_eq!(r.camera().shadow, 1.0);
}

#[test]
fn the_shape_and_its_corners() {
    let mut r = panel(Lang::PtBr, TALL);
    assert!(r.chosen("Redondo"));
    let corners = |r: &Rig| {
        r.h.query_by_role_and_label(Role::Slider, t(K::Corners))
            .map(|n| n.value())
    };
    assert_eq!(corners(&r), None, "a circle has none");
    r.click("Quadrado");
    assert_eq!(
        (r.camera().shape, r.camera().corners),
        (CameraShape::Rounded, None)
    );
    let before = r.p().clone();
    r.slide(t(K::Corners), 0.0);
    assert_eq!(r.camera().corners, Some(0.0));
    assert_eq!(corners(&r), Some(Some("Retos".into())));
    r.click("Retangular");
    assert_eq!(
        (r.camera().shape, r.camera().corners),
        (CameraShape::Wide, Some(0.0))
    );
    r.key(Modifiers::COMMAND, Key::Z);
    r.undone(&before);
}

/// A project opens over its first card, where a look that is clicked would seem to do nothing.
#[test]
fn what_is_dressed_comes_into_sight() {
    let mut r = panel(Lang::PtBr, TALL);
    let dressed = |r: &mut Rig| {
        let now = r.h.state_mut().e.preview.poll().frame.unwrap();
        let places = geometry::Places::of(&now, r.p().takes.first());
        places.camera.is_some_and(|c| c.w < places.canvas.w / 2.0)
    };
    // Over the card, and where the camera fills the video.
    for (from, look) in [(0, K::LookNeon), (4 * SEC, K::LookCoral)] {
        r.at(from);
        assert!(!dressed(&mut r));
        r.click(t(look));
        assert!(dressed(&mut r), "{from}");
        assert!(r.d().playhead > from);
    }
    let there = r.d().playhead;
    r.click(&of(K::Border, K::ToneGreen));
    assert_eq!(r.d().playhead, there, "it was already in sight");
    // How close it is shows in the whole screen too.
    r.at(4 * SEC);
    r.slide(t(K::Closeness), 0.5);
    assert_eq!(r.d().playhead, 4 * SEC);
    // Another place for the camera shows where it is chosen.
    r.at(12 * SEC);
    r.h.get_all_by_label(t(K::LayoutFull)).next().unwrap().click();
    r.settle();
    assert_eq!(
        (r.camera().layout, r.d().playhead),
        (CameraLayout::Full, 12 * SEC)
    );
    // Where it had lost its cable.
    r.d().doc.undo();
    let mut p = r.p().clone();
    let unplugged = 81 * SEC / 10;
    let map = r.d().doc.map().clone();
    let gap = map.at(unplugged).unwrap().to_source(unplugged);
    p.takes[0].camera_gaps = vec![TimeRange::new(gap, p.takes[0].duration)];
    r.d().doc.replace(p);
    r.settle();
    assert!(!dressed(&mut r));
    r.click(t(K::LookNeon));
    assert!(dressed(&mut r));
    // It leaves a little before, and that is not seen either.
    assert_eq!(r.d().playhead, 7 * SEC);
    // Nowhere to go.
    r.at(12 * SEC);
    let mut p = r.p().clone();
    p.camera.layout = CameraLayout::Hidden;
    p.camera_spans.clear();
    r.d().doc.replace(p);
    r.click(t(K::LookNeon));
    assert_eq!(r.d().playhead, 12 * SEC);
}

/// Side by side the camera has the shape of its half of the video, and in the whole of it there is no edge to dress.
#[test]
fn a_look_that_is_not_seen_whole_says_where_it_is() {
    let mut r = panel(Lang::PtBr, TALL);
    assert!(r.h.query_by_label(t(K::LookWhole)).is_none());
    for layout in [
        CameraLayout::Split { camera_first: true },
        CameraLayout::Full,
        CameraLayout::Hidden,
    ] {
        let camera = CameraStyle {
            layout,
            ..r.camera().clone()
        };
        r.d().doc.op(EditOp::SetCamera { camera });
        r.settle();
        r.h.get_by_label(t(K::LookWhole));
    }
    r.shot("camera-look-whole");
}

#[test]
fn a_click_on_the_webcam_opens_its_panel() {
    let mut r = rig();
    r.at(12 * SEC);
    r.d().tab = Tab::Look;
    let zoom = r.p().zooms[0].id.clone();
    r.d().select(Sel::Zoom(zoom));
    r.settle();
    let now = r.h.state_mut().e.preview.poll().frame.unwrap();
    let c = geometry::Places::of(&now, r.p().takes.first()).camera.unwrap();
    let q = r.picture();
    let at = q.min + vec2(c.x + c.w / 2.0, c.y + c.h / 2.0) * (q.width() / now.width as f32);
    // The mouse over it is told what a click does.
    r.h.hover_at(at);
    r.h.run_steps(40);
    r.h.get_by_label(t(K::DressCamera));
    r.shot("camera-hint");
    r.h.drag_at(at);
    r.h.run_steps(2);
    r.h.drop_at(at);
    r.settle();
    assert_eq!((r.d().tab, r.d().sel.clone()), (Tab::Camera, Sel::None));
    r.h.get_by_label(t(K::LooksTitle));
}

#[test]
fn a_look_can_be_that_of_every_recording() {
    let mut r = panel(Lang::PtBr, TALL);
    r.click(t(K::LookCard));
    let mine = r.camera().clone();
    let before = r.p().clone();
    r.click(t(K::AlwaysLook));
    let kept = |r: &Rig| r.h.state().shell.settings.camera.clone();
    assert_eq!(kept(&r), Some(mine.clone()));
    assert_eq!(*r.p(), before, "this video is not changed by it");
    assert_eq!(r.h.query_all_by_label(t(K::AlwaysLook)).count(), 0);
    // Another look does not change it, and can take its place.
    r.click(t(K::LookNeon));
    assert_eq!(kept(&r), Some(mine));
    r.click(t(K::AlwaysLook));
    assert_eq!(kept(&r).as_ref(), Some(r.camera()));
    r.click(t(K::AlwaysLookOff));
    assert_eq!(kept(&r), None);
}

// ------------------------------------------------------------------------------------------ the face

#[test]
fn the_face_is_looked_for_once_when_the_panel_opens() {
    let mut r = rig_with(Lang::PtBr, TALL, 1.0, demo(), Fake::default(), false);
    *r.fake.faces.lock() = face();
    let before = r.p().clone();
    r.settle();
    assert!(r.looked().is_empty(), "nobody opened the panel");
    r.d().tab = Tab::Camera;
    r.settle();
    r.finished();
    assert_eq!(r.looked(), [RECORDED], "an imported video has no camera");
    assert_eq!(r.p().take(RECORDED).unwrap().faces, Some(face()));
    r.h.get_by_label(t(K::FaceFound));
    r.undone(&before);
    r.finished();
    assert_eq!(r.looked().len(), 1, "undone, it is not looked for by itself");
    // Whoever wants it asks for it.
    r.click(t(K::FindFace));
    r.finished();
    assert_eq!(r.p().take(RECORDED).unwrap().faces, Some(face()));
}

#[test]
fn a_face_that_was_not_found_is_not_looked_for_again() {
    for lang in [Lang::PtBr, Lang::En] {
        let mut r = rig_with(lang, TALL, 1.0, demo(), Fake::default(), false);
        r.d().tab = Tab::Camera;
        r.settle();
        r.finished();
        assert_eq!(r.p().take(RECORDED).unwrap().faces, Some(vec![]));
        // In the message and in the panel, where it stays.
        assert_eq!(r.h.get_all_by_label(t(K::NoFace)).count(), 2);
        assert!(r.h.query_by_label(t(K::FindFace)).is_none());
        for tab in [Tab::Look, Tab::Camera] {
            r.d().tab = tab;
            r.settle();
        }
        r.click(t(K::CenterFace));
        r.click(t(K::CenterFace));
        r.finished();
        assert_eq!(r.looked().len(), 1);
    }
}

#[test]
fn what_is_done_while_the_face_is_looked_for_stays() {
    let mut r = rig_with(Lang::PtBr, TALL, 1.0, demo(), Fake::default(), false);
    *r.fake.faces.lock() = face();
    r.fake.search.store(true, Relaxed);
    r.d().tab = Tab::Camera;
    r.settle();
    // In the panel and next to the way to stop it.
    assert_eq!(r.h.get_all_by_label(t(K::FindingFace)).count(), 2);
    r.told("40%");
    r.click(t(K::LookNeon));
    r.d().doc.op(EditOp::Rename { name: "Meu".into() });
    let mine = r.p().clone();
    r.fake.search.store(false, Relaxed);
    r.finished();
    assert_eq!(r.p().take(RECORDED).unwrap().faces, Some(face()));
    assert_eq!((&r.p().name, r.camera()), (&mine.name, &mine.camera));
    r.undone(&mine);
}

/// Nobody asks for the search that begins with the panel: whoever had undone something only to compare gets it back.
#[test]
fn what_was_undone_can_be_redone_after_the_face_was_looked_for() {
    for found in [vec![], face()] {
        let mut r = rig_with(Lang::PtBr, TALL, 1.0, demo(), Fake::default(), false);
        *r.fake.faces.lock() = found.clone();
        let faces = |r: &Rig| r.p().take(RECORDED).unwrap().faces.clone();
        let name = |r: &Rig| r.p().name.clone();
        let first = name(&r);
        r.d().doc.op(EditOp::Rename { name: "Meu".into() });
        r.d().doc.op(EditOp::Rename { name: "Nosso".into() });
        r.key(Modifiers::COMMAND, Key::Z);
        r.key(Modifiers::COMMAND, Key::Z);
        r.d().tab = Tab::Camera;
        r.settle();
        r.finished();
        assert_eq!((name(&r), faces(&r)), (first.clone(), Some(found.clone())));
        for back in ["Meu", "Nosso"] {
            r.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
            assert_eq!((name(&r).as_str(), faces(&r)), (back, Some(found.clone())));
        }
        assert!(!r.d().doc.can_redo());
        // A face that nobody found changes nothing in the picture, and the key would seem to do nothing.
        r.key(Modifiers::COMMAND, Key::Z);
        r.key(Modifiers::COMMAND, Key::Z);
        assert_eq!(name(&r), first);
        assert_eq!(r.d().doc.can_undo(), !found.is_empty());
        assert_eq!(r.looked().len(), 1);
    }
}

#[test]
fn a_cancelled_search_changes_nothing_and_waits_to_be_asked() {
    let mut r = rig_with(Lang::PtBr, TALL, 1.0, demo(), Fake::default(), false);
    *r.fake.faces.lock() = face();
    r.fake.search.store(true, Relaxed);
    let before = r.p().clone();
    r.d().tab = Tab::Camera;
    r.settle();
    r.click(t(K::Cancel));
    r.finished();
    std::thread::sleep(Duration::from_millis(30));
    r.settle();
    assert_eq!((r.p(), r.looked().len()), (&before, 1));
    r.fake.search.store(false, Relaxed);
    r.click(t(K::FindFace));
    r.finished();
    assert_eq!(r.p().take(RECORDED).unwrap().faces, Some(face()));
}

/// The one that begins with the panel is not worth a question to whoever only came to look.
#[test]
fn only_a_search_that_was_asked_for_holds_the_project() {
    let open = || {
        let mut p = program(Fake::default());
        p.fake.search.store(true, Relaxed);
        p.h.state_mut().editor.as_mut().unwrap().desk.tab = Tab::Camera;
        p.h.run_steps(4);
        assert!(p.h.query_all_by_label(t(K::FindingFace)).count() > 0);
        p
    };
    let mut p = open();
    p.press(t(K::Projects));
    assert!(p.h.state().editor.is_none());
    drop(p);

    let mut p = open();
    p.press(t(K::Cancel));
    p.h.get_by_label(t(K::FindFace)).scroll_to_me();
    p.h.run_steps(4);
    p.press(t(K::FindFace));
    p.press(t(K::Projects));
    assert!(p.h.state().editor.is_some());
    p.h.get_by_label("Ainda em andamento: Procurando o seu rosto.");
}

/// It looks for the face too, for as long as it takes to read the whole film, and cuts to the person over its own cuts.
#[test]
fn the_automatic_edit_takes_the_place_of_what_was_looked_for() {
    let mut r = rig_with(Lang::PtBr, TALL, 1.0, demo(), Fake::default(), false);
    let looking = |r: &Rig| r.h.state().e.work.looking();
    let begin = |r: &mut Rig| {
        r.d().ask = Some(Ask::AutoEdit);
        r.settle();
        r.click(t(K::AutoBegin));
    };
    r.fake.search.store(true, Relaxed);
    r.fake.hold.store(true, Relaxed);
    r.d().tab = Tab::Camera;
    r.settle();
    assert!(looking(&r));
    begin(&mut r);
    assert!(!looking(&r));
    // It was given up before it told where the face is: the panel looks for it again.
    r.fake.search.store(false, Relaxed);
    r.click(t(K::Cancel));
    r.finished();
    assert_eq!(r.looked().len(), 2);

    // What was found over the cuts of before does not take the place of what it did.
    r.fake.search.store(true, Relaxed);
    r.click(t(K::TalkCut));
    r.fake.hold.store(false, Relaxed);
    begin(&mut r);
    r.click(t(K::SeeResult));
    r.d().play = Some(false);
    r.fake.search.store(false, Relaxed);
    r.finished();
    assert_eq!((r.p().name.as_str(), full(r.p())), ("Editado", 0));
}

/// The switch asks for what the panel had no reason to look for.
#[test]
fn turning_the_centre_on_looks_for_the_face() {
    let mut p = demo();
    p.camera.center_face = false;
    let mut r = rig_with(Lang::PtBr, TALL, 1.0, p, Fake::default(), false);
    r.d().tab = Tab::Camera;
    r.settle();
    r.finished();
    assert!(r.looked().is_empty());
    assert!(r.h.query_by_label(t(K::FindFace)).is_none());
    r.click(t(K::CenterFace));
    r.finished();
    assert_eq!(r.looked(), [RECORDED]);
}

/// Minutes of work for nothing, and then a message about a face that is not in the middle.
#[test]
fn turning_the_centre_off_stops_the_search_until_it_is_on_again() {
    let mut r = rig_with(Lang::PtBr, TALL, 1.0, demo(), Fake::default(), false);
    *r.fake.faces.lock() = face();
    r.fake.search.store(true, Relaxed);
    r.d().tab = Tab::Camera;
    r.settle();
    assert!(r.running());
    r.click(t(K::CenterFace));
    assert!(!r.running());
    // What was asked for goes on, and it does not need the face either.
    r.click(t(K::TalkCut));
    assert!(r.running());
    r.fake.search.store(false, Relaxed);
    r.finished();
    assert_eq!((full(r.p()), &r.p().take(RECORDED).unwrap().faces), (3, &None));
    r.click(t(K::CenterFace));
    r.finished();
    assert_eq!(r.p().take(RECORDED).unwrap().faces, Some(face()));
}

// ------------------------------------------------------------------------- the camera takes the screen

/// How many automatic moments there are with the camera in the whole screen.
fn full(p: &Project) -> usize {
    let auto = p.camera_spans.iter().filter(|s| s.origin == Origin::Auto);
    auto.filter(|s| s.layout == CameraLayout::Full).count()
}

#[test]
fn the_camera_takes_the_screen_where_the_person_just_talks() {
    let mut p = demo();
    // Made by hand and by an automatic edit of before.
    let mut old = p.camera_spans[0].clone();
    (old.id, old.origin) = ("old".into(), Origin::Auto);
    p.camera_spans.push(old);
    let manual: Vec<CameraSpan> = p.camera_spans[..3].to_vec();
    assert!(manual.iter().all(|s| s.origin == Origin::Manual));

    let mut r = rig_with(Lang::PtBr, TALL, 1.0, p, Fake::default(), false);
    *r.fake.faces.lock() = face();
    r.d().tab = Tab::Camera;
    r.settle();
    r.finished();
    r.key(Modifiers::COMMAND, Key::Z);
    let before = r.p().clone();
    r.click(t(K::TalkCut));
    r.finished();
    r.h.get_by_label("Sua câmera ocupa a tela em 3 momentos");
    assert_eq!(full(r.p()), 3);
    assert!(r.p().camera_spans.iter().all(|s| s.id != "old"));
    // The scene obeys the last one, which is always one made by hand.
    assert!(r.p().camera_spans.ends_with(&manual));
    assert_eq!(r.p().take(RECORDED).unwrap().faces, Some(face()));
    r.shot("camera-moments");
    r.undone(&before);

    // The time that was chosen is the one used, here and in the next automatic edit.
    r.click(&format!("{}: 15 s", t(K::MouseStill)));
    assert_eq!(r.h.state().shell.settings.auto.talk_after, 15 * SEC);
    r.click(t(K::TalkCut));
    r.finished();
    assert_eq!(full(r.p()), 2);
    let two = r.p().clone();
    r.click(&format!("{}: 30 s", t(K::MouseStill)));
    r.click(t(K::TalkCut));
    r.finished();
    r.h.get_by_label("Não achei nenhum trecho só de fala com o mouse parado por 30 s");
    assert_eq!(full(r.p()), 0, "none is as true as two");
    let undo = r.h.query_all_by_label(t(K::Undo)).count();
    assert_eq!(
        undo, 2,
        "the message takes back what it did, like the button above"
    );
    r.undone(&two);
}

#[test]
fn the_cut_is_offered_wherever_the_camera_is_small() {
    let mut r = panel(Lang::PtBr, TALL);
    r.h.get_by_label(t(K::TalkCut));
    for (layout, offered) in [
        (CameraLayout::Split { camera_first: true }, true),
        (CameraLayout::Full, false),
        (CameraLayout::Hidden, false),
    ] {
        let camera = CameraStyle {
            layout,
            ..r.camera().clone()
        };
        r.d().doc.op(EditOp::SetCamera { camera });
        r.settle();
        // Nor is the look that of every recording: they would all start without the person, or without the lesson.
        for k in [K::TalkCut, K::AlwaysLook] {
            assert_eq!(r.h.query_by_label(t(k)).is_some(), offered, "{layout:?}");
        }
    }
}

#[test]
fn the_number_of_moments_is_said_in_both_languages() {
    for (lang, one, none) in [
        (
            Lang::PtBr,
            "Sua câmera ocupa a tela em 1 momento",
            "Não achei nenhum trecho só de fala com o mouse parado por 30 s",
        ),
        (
            Lang::En,
            "Your camera fills the screen in 1 moment",
            "I found no stretch where you just talk with the mouse still for 30 s",
        ),
    ] {
        let mut r = panel(lang, TALL);
        r.h.state_mut().shell.settings.auto.talk_after = 20 * SEC;
        r.settle();
        r.click(t(K::TalkCut));
        r.finished();
        r.h.get_by_label(one);
        r.click(&format!("{}: 30 s", t(K::MouseStill)));
        r.click(t(K::TalkCut));
        r.finished();
        r.h.get_by_label(none);
    }
}

#[test]
fn moments_found_late_or_cancelled_respect_what_was_done() {
    let mut r = panel(Lang::PtBr, TALL);
    let before = r.p().clone();
    r.fake.search.store(true, Relaxed);
    r.click(t(K::TalkCut));
    r.h.get_by_label(t(K::FindingTalk));
    r.told("70%");
    r.click(t(K::Cancel));
    r.finished();
    assert_eq!(*r.p(), before);

    // Asked for twice, only one of them counts.
    r.click(t(K::TalkCut));
    r.click(t(K::TalkCut));
    r.click(t(K::LookCoral));
    let mine = r.p().clone();
    r.fake.search.store(false, Relaxed);
    r.finished();
    assert_eq!(full(r.p()), 3);
    assert_eq!(r.p().camera, mine.camera);
    r.undone(&mine);
}

#[test]
fn an_automatic_moment_is_moved_stretched_and_deleted_like_any_other() {
    let mut p = demo();
    p.takes.iter_mut().for_each(|t| t.faces = Some(vec![]));
    p.camera_spans = vec![CameraSpan {
        id: "talk".into(),
        span: Span::take(RECORDED, 5 * SEC, 15 * SEC),
        layout: CameraLayout::Full,
        origin: Origin::Auto,
    }];
    let mut r = rig_with(Lang::PtBr, (1440.0, 900.0), 1.0, p, Fake::default(), false);
    let before = r.p().clone();
    let place = |r: &Rig| {
        let s = r.p().camera_spans[0].span.clone();
        r.h.state().e.desk.doc.map().resolve(&s)[0]
    };
    let was = place(&r);
    let b = r.item("Câmera: Câmera cheia");
    let per_second = b.width() / (was.len() as f32 / SEC as f32);
    r.drag(b.center(), b.center() + vec2(per_second * 3.0, 0.0));
    let now = place(&r);
    assert!(
        (now.start - was.start - 3 * SEC).abs() < SEC / 2,
        "{was:?} {now:?}"
    );
    // From now on it belongs to the person: another search leaves it.
    assert_eq!(r.p().camera_spans[0].origin, Origin::Manual);
    r.undone(&before);
    let edge = r.item("Câmera: Câmera cheia").right_center() - vec2(3.0, 0.0);
    r.drag(edge, edge - vec2(per_second * 2.0, 0.0));
    assert!((was.end - place(&r).end - 2 * SEC).abs() < SEC / 2);
    r.undone(&before);
    r.d().select(Sel::Camera("talk".into()));
    r.settle();
    r.key(Modifiers::NONE, Key::Delete);
    assert!(r.p().camera_spans.is_empty());
    r.undone(&before);
}

#[test]
fn the_automatic_edit_asks_when_the_camera_takes_the_screen() {
    for (lang, tag) in [(Lang::PtBr, "pt"), (Lang::En, "en")] {
        let mut r = rig_with(lang, (960.0, 600.0), 1.0, demo(), Fake::default(), false);
        let auto = |r: &Rig| r.h.state().shell.settings.auto.clone();
        r.d().ask = Some(Ask::AutoEdit);
        r.settle();
        r.shot(&format!("auto-talk-{tag}"));
        assert!(auto(&r).talk_full && r.chosen(prefs::t(prefs::K::Talk)));
        r.click(&format!("{}: 15 s", t(K::MouseStill)));
        assert_eq!(auto(&r).talk_after, 15 * SEC);
        r.click(prefs::t(prefs::K::Talk));
        assert!(!auto(&r).talk_full);
        assert!(r.h.query_by_label(t(K::MouseStill)).is_none());
        // Without the camera there is nothing to choose about it.
        r.click(prefs::t(prefs::K::Layouts));
        assert!(r.h.query_by_label(prefs::t(prefs::K::Talk)).is_none());
        r.click(prefs::t(prefs::K::Layouts));
        r.click(prefs::t(prefs::K::Talk));
        r.click(t(K::AutoBegin));
        r.finished();
        r.h.get_by_label(&tf(K::DidCameras, &[("n", &4)]));
        r.shot(&format!("auto-talk-done-{tag}"));
    }
}

#[test]
fn without_a_camera_there_is_nothing_to_dress_nor_to_cut_to() {
    let mut p = demo();
    p.takes.iter_mut().for_each(|t| t.camera = None);
    let mut r = rig_with(Lang::PtBr, (1440.0, 900.0), 1.0, p, Fake::default(), false);
    r.d().tab = Tab::Camera;
    r.settle();
    r.h.get_by_label(t(K::NoCamera));
    assert!(r.h.query_by_label(t(K::LooksTitle)).is_none());
    assert!(r.looked().is_empty() && !r.running());
    r.d().ask = Some(Ask::AutoEdit);
    r.settle();
    assert!(r.h.query_by_label(prefs::t(prefs::K::Talk)).is_none());
}

/// One recording, whole, in which the camera takes the picture for half a minute: what the automatic edit leaves of a
/// long explanation.
fn talking() -> Project {
    let mut p = demo();
    p.takes.iter_mut().for_each(|t| t.faces = Some(vec![]));
    p.clips = vec![Clip::take(RECORDED, 0, 40 * SEC)];
    p.zooms.clear();
    p.overlays.clear();
    p.full_spans.clear();
    p.camera_spans = vec![moment("talk", 5, 35, CameraLayout::Full, Origin::Auto)];
    p
}
fn moment(id: &str, from: Us, to: Us, layout: CameraLayout, origin: Origin) -> CameraSpan {
    CameraSpan {
        id: id.into(),
        span: Span::take(RECORDED, from * SEC, to * SEC),
        layout,
        origin,
    }
}
impl Rig {
    fn places(&mut self) -> geometry::Places {
        let now = self.h.state_mut().e.preview.poll().frame.unwrap();
        geometry::Places::of(&now, self.p().takes.first())
    }
}

/// Whoever decides not to appear must not find their face over the whole picture in the finished video.
#[test]
fn no_camera_in_the_whole_video_is_no_camera_in_the_automatic_moments_either() {
    let mut p = talking();
    let corner = CameraLayout::Corner {
        corner: Corner::TopLeft,
    };
    p.camera_spans.extend([
        moment("aside", 36, 38, corner, Origin::Auto),
        moment("asked", 38, 40, CameraLayout::Full, Origin::Ai),
        moment("mine", 1, 3, CameraLayout::Full, Origin::Manual),
    ]);
    let mut r = rig_with(Lang::PtBr, TALL, 1.0, p, Fake::default(), false);
    r.d().tab = Tab::Camera;
    // Where the camera is small.
    r.at(4 * SEC);
    let before = r.p().clone();
    r.click(t(K::LayoutHidden));
    assert_eq!(r.camera().layout, CameraLayout::Hidden);
    let left: Vec<&str> = r.p().camera_spans.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(left, ["mine"], "what was asked for by hand stays");
    r.h.get_by_label("A câmera também saiu dos momentos automáticos");
    r.shot("camera-hidden");
    r.at(20 * SEC);
    assert_eq!(r.places().camera, None);
    r.undone(&before);

    // Beside the screen it hides nothing, and has nowhere to step aside to.
    r.at(4 * SEC);
    r.click(t(K::SplitRight));
    let left: Vec<&str> = r.p().camera_spans.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(left, ["talk", "asked", "mine"]);
    r.undone(&before);

    // Another corner leaves them all, and so does what is chosen for one moment.
    r.at(4 * SEC);
    r.click(t(K::CornerBL));
    assert_eq!(r.p().camera_spans, before.camera_spans);
    r.undone(&before);
    r.at(20 * SEC);
    r.click(t(K::LayoutHidden));
    assert_eq!(r.p().camera_spans.len(), before.camera_spans.len());
    r.undone(&before);
}

/// Under the camera nobody would see it, and nothing would say why.
#[test]
fn what_is_put_on_the_screen_is_seen_where_the_camera_had_taken_it() {
    type Put = fn(&mut Rig);
    let puts: [(&str, Put); 5] = [
        ("a zoom", |r| r.key(Modifiers::NONE, Key::Z)),
        ("the whole screen", |r| r.key(Modifiers::NONE, Key::F)),
        ("a whiteboard", |r| r.key(Modifiers::NONE, Key::B)),
        ("an arrow", |r| add::Thing::Arrow.add(r.d())),
        ("a light", |r| add::Thing::Spotlight.add(r.d())),
    ];
    for (what, put) in puts {
        let mut r = rig_with(
            Lang::PtBr,
            (1440.0, 900.0),
            1.0,
            talking(),
            Fake::default(),
            false,
        );
        r.at(20 * SEC);
        assert_eq!(r.places().screen, None, "the camera covers it");
        let before = r.p().clone();
        put(&mut r);
        r.settle();
        r.shot(&format!("camera-gives-way-{}", what.replace(' ', "-")));
        assert!(r.places().screen.is_some(), "{what}");
        r.h.get_by_label("A câmera deu lugar ao que você pôs na tela");
        // Until then and from then on the person is there as before, for the next automatic edit to plan again.
        let map = r.h.state().e.desk.doc.map().clone();
        let left: Vec<_> = r
            .p()
            .camera_spans
            .iter()
            .map(|s| (map.resolve(&s.span)[0], s.origin))
            .collect();
        assert_eq!(left.len(), 2, "{what}: {left:?}");
        assert!(left.iter().all(|s| s.1 == Origin::Auto));
        assert_eq!((left[0].0.start, left[1].0.end), (5 * SEC, 35 * SEC));
        assert!(
            left[0].0.end < 20 * SEC && left[1].0.start > 23 * SEC,
            "{what}: {left:?}"
        );
        // The pen that comes with the whiteboard draws on it, and not on the picture that was there before.
        let pen = r.h.state().e.stage.pen.as_ref().map(|p| p.space);
        assert_eq!(pen, (what == "a whiteboard").then_some(Space::Screen));
        r.key(Modifiers::NONE, Key::Escape);
        r.undone(&before);
    }

    // What is hidden stays hidden without the camera going anywhere, and over the whole video it is seen anyway.
    let mut r = rig_with(
        Lang::PtBr,
        (1440.0, 900.0),
        1.0,
        talking(),
        Fake::default(),
        false,
    );
    r.at(20 * SEC);
    let moments = r.p().camera_spans.clone();
    add::Thing::Redact.add(r.d());
    add::Thing::Text.add(r.d());
    assert_eq!(r.p().overlays.len(), 2);
    assert_eq!(r.p().camera_spans, moments);
}

/// A moment of the camera may last for minutes: there the whole picture is the person, and not something to drag.
#[test]
fn a_camera_that_fills_the_picture_is_no_handle() {
    let mut r = rig_with(
        Lang::PtBr,
        (1440.0, 900.0),
        1.0,
        talking(),
        Fake::default(),
        false,
    );
    r.at(20 * SEC);
    r.d().tab = Tab::Look;
    r.settle();
    let before = r.p().clone();
    let q = r.picture();
    // A click that slips, and a hand that wanted something else.
    for by in [vec2(7.0, 3.0), vec2(30.0, 10.0), vec2(200.0, 90.0)] {
        r.drag(q.center(), q.center() + by);
        assert_eq!(*r.p(), before, "{by:?}");
    }
    // With the panel open its corners would give another size to the small camera, which is not in sight.
    r.d().tab = Tab::Camera;
    r.settle();
    let corner = at(q, 1.0, 1.0) - vec2(3.0, 3.0);
    r.drag(corner, corner - vec2(90.0, 90.0));
    assert_eq!(*r.p(), before);
    // A click plays, as anywhere else in the picture.
    r.d().tab = Tab::Look;
    r.settle();
    r.h.drag_at(q.center());
    r.h.run_steps(2);
    r.h.drop_at(q.center());
    r.settle();
    assert_eq!((r.d().playing, r.d().tab), (true, Tab::Look));
}
