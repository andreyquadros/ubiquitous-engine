//! How the person appears: from what is clicked in the panel to the project, and the jobs behind it.

use super::*;
use crate::editor::inspector::portrait;
use egui::accesskit::{Role, Toggled};
use takeo_core::geom::Color;

/// Tall enough for the whole panel, so that everything in it can be clicked.
const TALL: (f32, f32) = (1440.0, 2360.0);

fn panel(lang: Lang, size: (f32, f32)) -> Rig {
    let mut r = rig_with(lang, size, 1.0, demo(), Fake::default(), false);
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

#[test]
fn without_a_camera_there_is_nothing_to_dress() {
    let mut p = demo();
    p.takes.iter_mut().for_each(|t| t.camera = None);
    let mut r = rig_with(Lang::PtBr, (1440.0, 900.0), 1.0, p, Fake::default(), false);
    r.d().tab = Tab::Camera;
    r.settle();
    r.h.get_by_label(t(K::NoCamera));
    assert!(r.h.query_by_label(t(K::LooksTitle)).is_none());
}
