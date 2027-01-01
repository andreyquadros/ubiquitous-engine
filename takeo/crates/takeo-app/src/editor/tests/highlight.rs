//! The animated highlights: from what is clicked, written and dragged to the project.

use super::*;
use crate::prefs;
use egui::accesskit::Role;
use takeo_core::geom::{Color, Vec2 as Point};
use takeo_core::scene::Panel;

/// A video with one highlight, chosen, tall enough for the whole panel.
fn with_one(lang: Lang) -> Rig {
    let mut p = demo();
    p.overlays.clear();
    let mut r = rig_with(lang, (1440.0, 1500.0), 1.0, p, Fake::default(), false);
    r.at(12 * SEC);
    add::Thing::Highlight.add(r.d());
    r.settle();
    r
}
impl Rig {
    fn highlight(&self) -> &Highlight {
        match &self.p().overlays.last().unwrap().kind {
            OverlayKind::Highlight(h) => h,
            k => panic!("{k:?}"),
        }
    }
    /// Its panel, where it is seen on the screen.
    fn board(&mut self) -> egui::Rect {
        let (q, places) = (self.picture(), self.places());
        assert_eq!(places.panels.len(), 1);
        let (r, k) = (places.panels[0].rect, q.width() / places.canvas.w);
        egui::Rect::from_min_size(q.min + vec2(r.x, r.y) * k, vec2(r.w, r.h) * k)
    }
}

#[test]
fn a_highlight_goes_and_grows_where_the_hand_takes_it() {
    let mut r = with_one(Lang::PtBr);
    let (before, q) = (r.p().clone(), r.picture());
    assert_eq!((r.highlight().at, r.highlight().size), (None, 1.0));
    r.h.get_by_label(t(K::HlPlaceFound));
    r.shot("highlight-new");

    // It had found a place by itself, and from there it goes where it is taken.
    let there = r.board();
    let to = at(q, 0.31, 0.64);
    r.drag(there.center(), to);
    let mid = r.highlight().at.unwrap();
    assert!(
        (mid.x - 0.31).abs() < 0.01 && (mid.y - 0.64).abs() < 0.01,
        "{mid:?}"
    );
    let now = r.board();
    assert!(now.center().distance(to) < 3.0, "{now:?} {to:?}");
    assert!((now.size() - there.size()).length() < 2.0, "as large as it was");
    assert!(r.h.query_by_label(t(K::HlPlaceFound)).is_none());
    r.shot("highlight-moved");

    // By a corner it grows around its middle, with everything in it.
    let moved = r.p().clone();
    let corner = now.right_bottom() + vec2(3.0, 3.0);
    r.drag(corner, now.center() + (corner - now.center()) * 1.4);
    let h = r.highlight().clone();
    assert!((h.size - 1.4).abs() < 0.04, "{}", h.size);
    let large = r.board();
    assert!(
        (large.width() / now.width() - 1.4).abs() < 0.12,
        "{large:?} {now:?}"
    );
    assert!(large.center().distance(now.center()) < 2.0);
    r.undone(&moved);
    // And no smaller than can be read.
    let now = r.board();
    r.drag(now.left_top() - vec2(3.0, 3.0), now.center());
    assert_eq!(r.highlight().size, geometry::SIZES.0);
    r.undone(&moved);

    // Without the mouse too.
    r.key(Modifiers::ALT, Key::ArrowLeft);
    let by = (mid.x - r.highlight().at.unwrap().x) * q.width();
    assert!((by - 4.0).abs() < 0.1, "{by}");
    r.undone(&moved);

    // Until it is told to find one again.
    r.click(t(K::HlPlaceFind));
    assert_eq!(r.highlight().at, None);
    assert!((r.board().center() - there.center()).length() < 1.0);
    r.undone(&moved);
    r.undone(&before);
}

/// One that was made smaller to have a place has the same size under the hand.
#[test]
fn a_panel_made_smaller_by_itself_is_taken_as_it_is_seen() {
    let mut p = demo();
    p.overlays.clear();
    p.canvas.aspect = Aspect::Square;
    (p.camera.size, p.captions.enabled) = (0.4, true);
    let mut r = rig_with(Lang::PtBr, (1440.0, 1500.0), 1.0, p, Fake::default(), false);
    r.at(12 * SEC);
    add::Thing::Highlight.add(r.d());
    r.settle();
    r.write(
        t(K::ElText),
        "Uma frase longa para *não esquecer* nunca mais na vida",
    );
    let found = r.places().panels[0].size;
    assert!(found < 1.0 && r.highlight().size == 1.0, "{found}");
    let before = r.p().clone();
    let there = r.board();
    r.drag(there.center(), there.center() + vec2(-20.0, 30.0));
    let now = r.board();
    assert!((now.size() - there.size()).length() < 2.0, "{now:?} {there:?}");
    assert!((r.highlight().size - found).abs() < 1e-3);
    r.undone(&before);
}

/// Over the whole picture there is nothing to take somewhere else, and a click is a click on the picture.
#[test]
fn one_over_the_whole_picture_is_no_handle() {
    let mut r = with_one(Lang::En);
    let before = r.p().clone();
    r.click(t(K::HlFull));
    assert!(r.highlight().full);
    assert!(r.places().panels.is_empty());
    assert!(
        r.h.query_by_label(t(K::Size)).is_none(),
        "its size and its place are those of the picture"
    );
    let (full, q) = (r.p().clone(), r.picture());
    r.shot("highlight-full");
    r.drag(q.center(), q.center() + vec2(60.0, 30.0));
    assert_eq!(*r.p(), full);
    r.undone(&before);
}

#[test]
fn each_look_is_written_in_its_own_way() {
    for (lang, tag) in [(Lang::PtBr, "pt"), (Lang::En, "en")] {
        let mut r = with_one(lang);
        r.shot(&format!("highlight-phrase-{tag}"));
        r.write(t(K::ElText), "Salve *antes* de fechar");
        assert_eq!(r.highlight().text, "Salve *antes* de fechar");

        // What was written is still there in another look.
        r.click(t(K::NumberLabel));
        assert_eq!(
            (r.highlight().look, r.highlight().text.as_str()),
            (HighlightLook::Number, "Salve *antes* de fechar")
        );
        r.write(t(K::NumberLabel), "38% mais rápido");
        assert_eq!(r.highlight().text, "38% mais rápido");
        r.shot(&format!("highlight-number-{tag}"));

        r.click(t(K::HlList));
        r.write(t(K::HlItems), "Abra o painel\nEscolha a região\nExporte");
        assert_eq!(r.highlight().text.lines().count(), 3);
        r.shot(&format!("highlight-list-{tag}"));
        // A number is one line.
        r.click(t(K::NumberLabel));
        r.h.get_by_role_and_label(Role::TextInput, t(K::NumberLabel));
        assert_eq!(r.highlight().text.lines().count(), 3, "looking changes nothing");

        // Each side of a comparison is a field, and emptying one to write it again does not touch the other.
        r.click(t(K::HlCompare));
        assert_eq!(r.highlight().look, HighlightLook::Compare);
        r.write(t(K::HlAfter), "2 minutos");
        r.write(t(K::HlBefore), "30 minutos");
        assert_eq!(r.highlight().text, "30 minutos\n2 minutos");
        r.shot(&format!("highlight-compare-{tag}"));
        r.write(t(K::HlBefore), "");
        assert_eq!(r.highlight().text, "\n2 minutos");
        r.h.event(egui::Event::Text("4 horas".into()));
        r.settle();
        assert_eq!(r.highlight().text, "4 horas\n2 minutos");

        r.write(t(K::CardKicker), "Resultado");
        r.write(t(K::HlDetail), "com o mesmo time");
        let h = r.highlight();
        assert_eq!(
            (h.kicker.as_str(), h.detail.as_str()),
            ("Resultado", "com o mesmo time")
        );
    }
}

/// Going back takes what was written in one field, not in all of them.
#[test]
fn each_field_is_a_step_to_undo() {
    let mut r = with_one(Lang::PtBr);
    r.click(t(K::HlCompare));
    r.write(t(K::HlBefore), "30 minutos");
    let one = r.p().clone();
    r.write(t(K::HlAfter), "2 minutos");
    let two = r.p().clone();
    r.write(t(K::HlDetail), "com o mesmo time");
    r.d().doc.undo();
    assert_eq!(*r.p(), two);
    r.d().doc.undo();
    // To write over all that was there is to take it out and to write.
    r.settle();
    assert_eq!(*r.p(), one);
}

/// What was made with words that are cut, or corrected, is not shown with them.
#[test]
fn a_highlight_goes_with_the_words_it_was_made_of() {
    let mut p = demo();
    let take = p.takes[0].clone();
    let words = &take.transcript.as_ref().unwrap().words;
    let first = words.iter().position(|w| w.start > 9 * SEC).unwrap();
    let said: Vec<&str> = words[first..first + 3]
        .iter()
        .map(|w| w.text.trim_matches(['.', ',']))
        .collect();
    let from = words[first].start;
    p.overlays = vec![Overlay {
        id: "made".into(),
        span: Span::take_point(&take.id, from, 4 * SEC),
        origin: Origin::Auto,
        kind: OverlayKind::Highlight(Highlight {
            text: said.join(" "),
            beats: words[first..first + 3].iter().map(|w| w.start - from).collect(),
            ..Default::default()
        }),
        ..Default::default()
    }];
    let mut r = rig_with(Lang::PtBr, (1440.0, 900.0), 1.0, p, Fake::default(), false);
    let seen = |r: &mut Rig| {
        (16..32).any(|i| {
            r.at(i * SEC / 2);
            !r.places().panels.is_empty()
        })
    };
    let on = |r: &Rig, text: &str| r.h.query_by_label_contains(&format!(": {text}, ")).is_some();
    let was = said.join(" ");
    assert!(on(&r, &was) && seen(&mut r));
    let before = r.p().clone();
    r.d().doc.op(EditOp::CutWords {
        take: take.id.clone(),
        words: vec![first + 1],
    });
    r.settle();
    assert!(!on(&r, &was) && !seen(&mut r));
    assert_eq!(r.p().overlays, before.overlays);
    r.undone(&before);
    assert!(on(&r, &was) && seen(&mut r));

    r.d().doc.op(EditOp::SetWord {
        take: take.id.clone(),
        index: first + 1,
        text: "outro".into(),
    });
    r.settle();
    assert_eq!(r.highlight().text, format!("{} outro {}", said[0], said[2]));
    r.undone(&before);
}

#[test]
fn an_icon_is_chosen_among_all_of_them() {
    let mut r = with_one(Lang::PtBr);
    let before = r.p().clone();
    assert_eq!(r.highlight().icon, "star");
    r.click("Ícone: Estrela");
    r.shot("highlight-icons");
    r.click("Foguete");
    assert_eq!(r.highlight().icon, "rocket");
    assert!(r.h.query_by_label("Lâmpada").is_none(), "it closes by itself");
    r.undone(&before);
    r.click("Ícone: Estrela");
    r.click(t(K::HlNoIcon));
    assert_eq!(r.highlight().icon, "");
    r.click("Ícone: Sem ícone");
    r.key(Modifiers::NONE, Key::Escape);
    assert!(r.h.query_by_label("Lâmpada").is_none() && r.highlight().icon.is_empty());
}

#[test]
fn a_highlight_can_be_still_and_of_another_colour() {
    let mut r = with_one(Lang::PtBr);
    let before = r.p().clone();
    let moves = |r: &Rig| {
        let o = r.p().overlays.last().unwrap();
        (o.enter.kind, o.exit.kind)
    };
    assert_ne!(moves(&r).0, AnimationKind::None);
    r.click(t(K::HlMoves));
    assert_eq!(moves(&r), (AnimationKind::None, AnimationKind::None));
    r.undone(&before);
    assert!(
        r.h.query_by_label(t(K::Appears)).is_none(),
        "its entrance is its own"
    );

    let mut one = r.p().overlays[0].clone();
    let OverlayKind::Highlight(h) = &mut one.kind else {
        panic!()
    };
    h.color = Some(Color::hex(0x35C46A));
    r.d().doc.edit(
        &[EditOp::PutOverlay {
            overlay: Box::new(one),
        }],
        None,
    );
    r.settle();
    r.shot("highlight-green");
    assert_eq!(r.highlight().color, Some(Color::hex(0x35C46A)));
}

/// On the timeline each one says what it says on the video.
#[test]
fn a_highlight_is_named_by_what_is_written_in_it() {
    let name = |look, text: &str, kicker: &str| {
        timeline::overlay_label(&OverlayKind::Highlight(Highlight {
            look,
            text: text.into(),
            kicker: kicker.into(),
            ..Default::default()
        }))
    };
    let _one = speak(Lang::PtBr);
    assert_eq!(
        name(HighlightLook::Phrase, "Salve *antes* de\nfechar", ""),
        "Salve antes de · fechar"
    );
    assert_eq!(
        name(HighlightLook::Compare, "30 minutos\n2 minutos", "Tempo"),
        "30 minutos · 2 minutos"
    );
    assert_eq!(name(HighlightLook::List, "\n Um \n\nDois\n", ""), "Um · Dois");
    assert_eq!(name(HighlightLook::Phrase, " \n", "Resumo"), "Resumo");
    assert_eq!(name(HighlightLook::Phrase, "**", ""), "Destaque");
}

/// The person decides whether the automatic edit makes them, for this video or for all of them.
#[test]
fn the_highlights_of_the_automatic_edit_can_be_switched_off() {
    for (lang, tag) in [(Lang::PtBr, "pt"), (Lang::En, "en")] {
        let mut r = rig_with(lang, (1440.0, 900.0), 1.0, demo(), Fake::default(), false);
        r.d().ask = Some(Ask::AutoEdit);
        r.settle();
        let name = prefs::t(prefs::K::Highlights);
        assert!(r.h.state().shell.settings.auto.highlights, "they come on");
        r.click(name);
        assert!(!r.h.state().shell.settings.auto.highlights);
        r.click(name);
        r.shot(&format!("highlight-switch-{tag}"));
        r.click(t(K::AutoBegin));
        r.h.get_by_label(&tf(K::DidHighlights, &[("n", &5)]));
        r.shot(&format!("highlight-summary-{tag}"));
    }
}

#[test]
fn a_panel_is_where_the_hand_left_it_before_the_picture_knows() {
    let r = R::new(100.0, 50.0, 300.0, 100.0);
    let places = geometry::Places {
        canvas: R::new(0.0, 0.0, 1000.0, 500.0),
        screen: None,
        camera: None,
        panels: vec![Panel {
            id: "one".into(),
            rect: r,
            size: 0.86,
        }],
    };
    let of = |id: &str, at: Option<Point>, full: bool| {
        places.shape(&Overlay {
            id: id.into(),
            kind: OverlayKind::Highlight(Highlight {
                at,
                full,
                size: 1.2,
                ..Default::default()
            }),
            ..Default::default()
        })
    };
    let near = |s: geometry::Shape, x: f32, y: f32, as_large: f32| {
        let geometry::Shape::Panel { rect, size } = s else {
            panic!("{s:?}")
        };
        assert!(
            (rect.center().x - x).abs() < 1e-5 && (rect.center().y - y).abs() < 1e-5,
            "{rect:?}"
        );
        assert!(
            (rect.w - 0.3).abs() < 1e-5 && (rect.h - 0.2).abs() < 1e-5 && size == as_large,
            "{rect:?}"
        );
    };
    // The size that was found for it is the one it has, until there is one chosen with its place.
    near(of("one", None, false), 0.25, 0.2, 0.86);
    near(of("one", Some(Point::new(0.6, 0.9)), false), 0.6, 0.9, 1.2);
    // Not in this picture: before it appears, or over all of it.
    assert_eq!(of("other", None, false), geometry::Shape::Fixed);
}
