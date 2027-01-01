use super::*;
use crate::geom::{Color, Rect, Vec2};
use crate::motion::{Key, MotionLayer, MotionScene, MotionShape};
use crate::time::{TimeRange, MS, SEC};
use serde_json::{json, Value};

fn words(list: &[(&str, Us, Us)]) -> Option<Transcript> {
    Some(Transcript {
        lang: "pt".into(),
        words: list.iter().map(|w| Word::new(w.0, w.1 * MS, w.2 * MS)).collect(),
    })
}
/// Card of 2 s, 20 s of take `a`, 10 s of take `b`.
fn project() -> Project {
    let take = |id: &str, d| Take {
        id: id.into(),
        duration: d,
        ..Default::default()
    };
    let mut a = take("a", 20 * SEC);
    a.transcript = words(&[
        ("Olá,", 1000, 1400),
        ("é...", 1900, 2100),
        ("tudo", 2500, 2800),
        ("bem", 2830, 3100),
        ("aqui.", 6000, 6500),
    ]);
    let clip = |id: &str, c: Clip| Clip { id: id.into(), ..c };
    Project {
        takes: vec![a, take("b", 10 * SEC)],
        clips: vec![
            clip("card", Clip::card(Card::default(), 2 * SEC)),
            clip("ca", Clip::take("a", 0, 20 * SEC)),
            clip("cb", Clip::take("b", 0, 10 * SEC)),
        ],
        ..Default::default()
    }
}
fn ok(p: &mut Project, op: EditOp) {
    apply(p, &op).unwrap_or_else(|e| panic!("{op:?}: {e}"));
    assert_eq!(validate(p), Vec::<String>::new(), "{op:?}");
}
fn refused(p: &Project, op: EditOp) -> OpError {
    let mut q = p.clone();
    let e = apply(&mut q, &op).expect_err(&format!("{op:?}"));
    assert_eq!(&q, p, "a refused edit changed the project: {op:?}");
    e
}
fn not_found(p: &Project, op: EditOp) {
    assert!(matches!(refused(p, op), OpError::NotFound(_)));
}
fn invalid(p: &Project, op: EditOp) {
    assert!(matches!(refused(p, op), OpError::Invalid(_)));
}
fn map(p: &Project) -> TimelineMap {
    TimelineMap::new(p)
}
fn r(a: Us, b: Us) -> TimeRange {
    TimeRange::new(a * MS, b * MS)
}
/// What is seen of a take, in milliseconds.
fn seen(p: &Project, take: &str) -> Vec<(Us, Us)> {
    let v = map(p)
        .segments
        .iter()
        .filter(|s| s.take.as_deref() == Some(take))
        .map(|s| s.src)
        .collect();
    crate::time::merge_ranges(v, 0)
        .iter()
        .map(|r| (r.start / MS, r.end / MS))
        .collect()
}
fn clip<'a>(p: &'a Project, id: &str) -> &'a Clip {
    p.clips.iter().find(|c| c.id == id).unwrap()
}
fn text_overlay(text: &str) -> Overlay {
    Overlay {
        span: Span::timeline(0, SEC),
        kind: OverlayKind::Text {
            rect: Rect::new(0.1, 0.1, 0.5, 0.2),
            text: text.into(),
            style: TextStyle::default(),
        },
        ..Default::default()
    }
}
fn put_overlay(o: Overlay) -> EditOp {
    EditOp::PutOverlay { overlay: Box::new(o) }
}

// ------------------------------------------------------------------------------------------ main track

#[test]
fn cutting_across_a_card_and_two_takes_removes_exactly_that_stretch() {
    let mut p = project();
    // 1 s of the card, all of `a`, 3 s of `b`.
    ok(
        &mut p,
        EditOp::CutRange {
            start: SEC,
            end: 25 * SEC,
        },
    );
    assert_eq!(map(&p).duration, 8 * SEC);
    assert_eq!(clip(&p, "card").range, r(0, 1000));
    assert_eq!(seen(&p, "a"), vec![]);
    assert_eq!(seen(&p, "b"), vec![(3000, 10_000)]);

    let mut p = project();
    ok(
        &mut p,
        EditOp::CutRange {
            start: 0,
            end: 3 * SEC,
        },
    );
    assert_eq!(p.clips.len(), 2, "a card inside the range is deleted");
    assert_eq!(seen(&p, "a"), vec![(1000, 20_000)]);
}

#[test]
fn a_cut_over_sped_up_and_already_cut_content_maps_back_to_the_recording() {
    let mut p = project();
    ok(
        &mut p,
        EditOp::SpeedRange {
            start: 2 * SEC,
            end: 12 * SEC,
            speed: 2.0,
        },
    );
    p.clips[1].cuts = vec![Cut::new(10 * SEC, 12 * SEC, CutReason::Silence)];
    // Timeline 6..8 s: source 8..10 at 2x (1 s) and, after the silence, 12..13 at 1x.
    ok(
        &mut p,
        EditOp::CutRange {
            start: 6 * SEC,
            end: 8 * SEC,
        },
    );
    assert_eq!(seen(&p, "a"), vec![(0, 8000), (13_000, 20_000)]);
    let silence = |p: &Project| p.clips[1].cuts.iter().any(|c| c.reason == CutReason::Silence);
    assert!(
        silence(&p),
        "the automatic cut is still on record under the manual one"
    );
    // Neighbouring cuts by the person become one.
    ok(
        &mut p,
        EditOp::CutRange {
            start: 5 * SEC,
            end: 6 * SEC,
        },
    );
    assert_eq!(seen(&p, "a"), vec![(0, 6000), (13_000, 20_000)]);
    assert_eq!(p.clips[1].cuts.len(), 2);
}

#[test]
fn cuts_that_make_no_sense_are_refused() {
    let p = project();
    for (start, end) in [
        (5, 5),
        (9, 3),
        (40 * SEC, 50 * SEC),
        (-9, -1),
        (0, 32 * SEC),
        (i64::MIN, i64::MAX),
    ] {
        invalid(&p, EditOp::CutRange { start, end });
    }
}

#[test]
fn splitting_a_clip_changes_nothing_on_screen() {
    let mut p = project();
    p.clips[1].cuts = vec![
        Cut::new(3 * SEC, 4 * SEC, CutReason::Silence),
        Cut {
            dismissed: true,
            ..Cut::new(8 * SEC, 12 * SEC, CutReason::Filler)
        },
        Cut::new(15 * SEC, 16 * SEC, CutReason::Manual),
    ];
    p.clips[1].speeds = vec![SpeedSpan {
        range: r(6000, 14_000),
        speed: 2.0,
        origin: Origin::Auto,
    }];
    p.clips[1].transition = Some(Transition {
        kind: TransitionKind::Wipe,
        duration: SEC,
    });
    let before = map(&p);
    // 2 s card + 5 s until source 6 s + 2 s at 2x = source 10 s.
    ok(&mut p, EditOp::Split { at: 9 * SEC });
    let after = map(&p);
    assert_eq!(p.clips.len(), 4);
    assert_eq!(p.clips[1].range, r(0, 10_000));
    assert_eq!(p.clips[2].range, r(10_000, 20_000));
    assert_eq!(after.duration, before.duration);
    for t in (0..before.duration).step_by(97 * MS as usize) {
        let (a, b) = (before.at(t).unwrap(), after.at(t).unwrap());
        assert_eq!((&a.take, a.to_source(t)), (&b.take, b.to_source(t)), "at {t}");
    }
    let ranges = |c: &Clip| c.cuts.iter().map(|k| k.range).collect::<Vec<_>>();
    assert_eq!(ranges(&p.clips[1]), vec![r(3000, 4000), r(8000, 10_000)]);
    assert_eq!(ranges(&p.clips[2]), vec![r(10_000, 12_000), r(15_000, 16_000)]);
    assert_eq!(p.clips[1].speeds[0].range, r(6000, 10_000));
    assert_eq!(p.clips[2].speeds[0].range, r(10_000, 14_000));
    assert!(p.clips[1].transition.is_some() && p.clips[2].transition.is_none());
}

#[test]
fn splitting_beside_a_cut_loses_no_frame() {
    let mut p = project();
    p.clips[1].cuts = vec![Cut::new(5 * SEC, 6 * SEC, CutReason::Manual)];
    let d = map(&p).duration;
    // 10 ms before and after the join at 7 s: the leftover would be too short to be shown.
    for at in [7 * SEC - 10 * MS, 7 * SEC, 7 * SEC + 10 * MS] {
        let mut q = p.clone();
        ok(&mut q, EditOp::Split { at });
        assert_eq!(map(&q).duration, d);
        assert_eq!(seen(&q, "a"), vec![(0, 5000), (6000, 20_000)]);
    }
}

#[test]
fn splitting_where_it_cannot_be_done_is_refused() {
    let p = project();
    for at in [
        i64::MIN,
        -1,
        0,
        SEC,
        2 * SEC,
        2 * SEC + 5,
        22 * SEC,
        32 * SEC,
        i64::MAX,
    ] {
        invalid(&p, EditOp::Split { at });
    }
}

#[test]
fn moving_and_deleting_clips() {
    let order = |p: &Project| p.clips.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    let mut p = project();
    let mv = |id: &str, to| EditOp::MoveClip { id: id.into(), to };
    ok(&mut p, mv("card", 1));
    assert_eq!(order(&p), ["ca", "card", "cb"]);
    ok(&mut p, mv("ca", usize::MAX));
    assert_eq!(order(&p), ["card", "cb", "ca"]);
    ok(&mut p, mv("ca", 0));
    assert_eq!(order(&p), ["ca", "card", "cb"]);
    not_found(&p, mv("x", 0));
    ok(&mut p, EditOp::DeleteClip { id: "card".into() });
    assert_eq!(order(&p), ["ca", "cb"]);
    not_found(&p, EditOp::DeleteClip { id: "card".into() });
}

#[test]
fn trimming_stays_inside_the_recording_and_finds_the_old_cuts_again() {
    let trim = |id: &str, start, end| EditOp::TrimClip {
        id: id.into(),
        start,
        end,
    };
    let mut p = project();
    p.clips[1].cuts = vec![Cut::new(2 * SEC, 3 * SEC, CutReason::Silence)];
    ok(&mut p, trim("ca", 5 * SEC, 99 * SEC));
    assert_eq!(seen(&p, "a"), vec![(5000, 20_000)]);
    ok(&mut p, trim("ca", -5, 10 * SEC));
    assert_eq!(seen(&p, "a"), vec![(0, 2000), (3000, 10_000)]);
    // Only the length of a card means anything, whichever edge is dragged.
    ok(&mut p, trim("card", -SEC, 2 * SEC));
    assert_eq!(clip(&p, "card").range, r(0, 3000));
    ok(&mut p, trim("card", i64::MIN, i64::MAX));
    assert_eq!(clip(&p, "card").range, TimeRange::new(0, MAX_CARD));
    invalid(&p, trim("ca", 5, 5));
    invalid(&p, trim("ca", 6 * SEC, 5 * SEC));
    invalid(&p, trim("ca", 30 * SEC, 40 * SEC));
    not_found(&p, trim("x", 0, SEC));
}

#[test]
fn a_sped_up_clip_that_grows_gives_more_of_the_same() {
    let mut p = project();
    let trim = |start, end| EditOp::TrimClip {
        id: "ca".into(),
        start: start * SEC,
        end: end * SEC,
    };
    ok(&mut p, trim(5, 10));
    ok(
        &mut p,
        EditOp::SetSpeed {
            id: "ca".into(),
            speed: 5.0,
        },
    );
    assert_eq!(map(&p).duration, 13 * SEC);
    ok(&mut p, trim(0, 20));
    assert_eq!(map(&p).duration, 16 * SEC);
}

#[test]
fn speed_of_a_stretch_replaces_what_was_there() {
    let mut p = project();
    let sr = |start, end, speed| EditOp::SpeedRange {
        start: start * SEC,
        end: end * SEC,
        speed,
    };
    let speeds = |p: &Project, i: usize| {
        p.clips[i]
            .speeds
            .iter()
            .map(|s| (s.range.start / SEC, s.range.end / SEC, s.speed))
            .collect::<Vec<_>>()
    };
    // Card, the whole of `a` and 2 s of `b`; the card keeps its pace.
    ok(&mut p, sr(0, 24, 2.0));
    assert_eq!(speeds(&p, 0), vec![]);
    assert_eq!(speeds(&p, 1), vec![(0, 20, 2.0)]);
    assert_eq!(speeds(&p, 2), vec![(0, 2, 2.0)]);
    assert_eq!(map(&p).duration, (2 + 10 + 1 + 8) * SEC);
    // Timeline 4..6 is source 4..8.
    ok(&mut p, sr(4, 6, 4.0));
    assert_eq!(speeds(&p, 1), vec![(0, 4, 2.0), (4, 8, 4.0), (8, 20, 2.0)]);
    ok(&mut p, sr(4, 5, 1.0));
    assert_eq!(
        speeds(&p, 1),
        vec![(0, 4, 2.0), (8, 20, 2.0)],
        "normal speed is no speed change"
    );
    ok(&mut p, sr(4, 8, 2.0));
    assert_eq!(speeds(&p, 1), vec![(0, 20, 2.0)], "equal neighbours are joined");
    ok(&mut p, sr(4, 5, 1000.0));
    assert_eq!(speeds(&p, 1)[1].2, Clip::MAX_SPEED);
    for bad in [0.0, -2.0, f64::NAN, f64::INFINITY] {
        invalid(&p, sr(4, 5, bad));
        invalid(
            &p,
            EditOp::SetSpeed {
                id: "ca".into(),
                speed: bad,
            },
        );
    }
    invalid(&p, sr(0, 1, 2.0));
    invalid(
        &p,
        EditOp::SetSpeed {
            id: "card".into(),
            speed: 2.0,
        },
    );
}

#[test]
fn normal_speed_over_an_automatic_one_is_remembered() {
    let mut p = project();
    p.clips[1].speeds = vec![SpeedSpan {
        range: r(4000, 8000),
        speed: 4.0,
        origin: Origin::Auto,
    }];
    ok(
        &mut p,
        EditOp::SetSpeed {
            id: "ca".into(),
            speed: 1.0,
        },
    );
    assert_eq!(map(&p).duration, 32 * SEC);
    let s = p.clips[1].speeds[0];
    assert_eq!((s.speed, s.origin), (1.0, Origin::Manual));
}

// ---------------------------------------------------------------------------------- words and restoring

fn cut_words(words: &[usize]) -> EditOp {
    EditOp::CutWords {
        take: "a".into(),
        words: words.to_vec(),
    }
}

#[test]
fn removing_a_word_takes_its_breath_but_not_its_neighbours() {
    let mut p = project();
    ok(&mut p, cut_words(&[1]));
    // "Olá," ends at 1.4 and "tudo" starts at 2.5: 70 ms of air stay on each side.
    assert_eq!(seen(&p, "a"), vec![(0, 1470), (2430, 20_000)]);

    // Adjacent words are one cut whatever the order and the repetition.
    let mut p = project();
    ok(&mut p, cut_words(&[3, 2, 2]));
    assert_eq!(p.clips[1].cuts.len(), 1);
    // Before: the 400 ms pause goes; after: 2.9 s of silence, where something may be happening, stays.
    assert_eq!(seen(&p, "a"), vec![(0, 2170), (3250, 20_000)]);

    // 30 ms between "tudo" and "bem": nothing to spare, the cut starts exactly at the word.
    let mut p = project();
    ok(&mut p, cut_words(&[3]));
    assert_eq!(seen(&p, "a"), vec![(0, 2830), (3250, 20_000)]);
}

#[test]
fn removing_words_one_by_one_equals_removing_them_together() {
    let mut one = project();
    for i in [2, 0, 1] {
        ok(&mut one, cut_words(&[i]));
    }
    let mut all = project();
    ok(&mut all, cut_words(&[0, 1, 2]));
    assert_eq!(
        seen(&one, "a"),
        seen(&all, "a"),
        "no scrap flashes between the cuts"
    );
    assert_eq!(seen(&all, "a"), vec![(0, 750), (2800, 20_000)]);
}

#[test]
fn no_scrap_is_left_between_two_removed_words() {
    // 70 ms between the words: air next to a word already gone would leave 70 ms of picture and breath.
    let mut p = project();
    p.takes[0].transcript = words(&[("um", 1000, 1300), ("dois", 1410, 1700), ("três", 1770, 2100)]);
    ok(&mut p, cut_words(&[1]));
    ok(&mut p, cut_words(&[2]));
    assert_eq!(seen(&p, "a"), vec![(0, 1370), (2250, 20_000)]);
}

#[test]
fn words_reach_every_clip_that_shows_them() {
    let mut p = project();
    ok(&mut p, EditOp::Split { at: 4 * SEC });
    ok(&mut p, cut_words(&[1]));
    assert_eq!(seen(&p, "a"), vec![(0, 1470), (2430, 20_000)]);
    assert_eq!((p.clips[1].cuts.len(), p.clips[2].cuts.len()), (1, 1));
}

#[test]
fn words_that_do_not_exist_are_refused() {
    let p = project();
    invalid(&p, cut_words(&[]));
    not_found(&p, cut_words(&[1, 5]));
    not_found(&p, cut_words(&[usize::MAX]));
    let b = |words| EditOp::CutWords {
        take: "b".into(),
        words,
    };
    not_found(&p, b(vec![0]));
    let mut q = p.clone();
    q.clips.remove(1);
    invalid(&q, cut_words(&[1]));
}

#[test]
fn restoring_dismisses_automatic_cuts_and_erases_manual_ones() {
    let mut p = project();
    p.clips[1].cuts = vec![
        Cut::new(2 * SEC, 4 * SEC, CutReason::Silence),
        Cut::new(5 * SEC, 9 * SEC, CutReason::Manual),
        Cut::new(12 * SEC, 13 * SEC, CutReason::Ai),
    ];
    let restore = |a: Us, b: Us| EditOp::RestoreRange {
        take: "a".into(),
        start: a * MS,
        end: b * MS,
    };
    ok(&mut p, restore(3000, 6000));
    assert_eq!(
        seen(&p, "a"),
        vec![(0, 2000), (3000, 6000), (9000, 12_000), (13_000, 20_000)]
    );
    let cuts = |p: &Project| {
        p.clips[1]
            .cuts
            .iter()
            .map(|c| (c.range.start / MS, c.range.end / MS, c.reason, c.dismissed))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        cuts(&p),
        vec![
            (2000, 3000, CutReason::Silence, false),
            (3000, 4000, CutReason::Silence, true),
            (6000, 9000, CutReason::Manual, false),
            (12_000, 13_000, CutReason::Ai, false),
        ]
    );
    // The middle of a cut leaves both sides cut; almost all of it brings all of it back.
    ok(&mut p, restore(7000, 8000));
    assert_eq!(
        cuts(&p)[2..4],
        [
            (6000, 7000, CutReason::Manual, false),
            (8000, 9000, CutReason::Manual, false)
        ]
    );
    ok(&mut p, restore(12_010, 12_990));
    assert_eq!(cuts(&p).last(), Some(&(12_000, 13_000, CutReason::Ai, true)));
    ok(&mut p, restore(0, 20_000));
    assert_eq!(seen(&p, "a"), vec![(0, 20_000)]);

    invalid(&p, restore(5, 5));
    invalid(&p, restore(9, 5));
    invalid(&p, restore(30_000, 40_000));
}

#[test]
fn restoring_what_was_trimmed_or_deleted_puts_it_back_in_place() {
    let restore = |a: Us, b: Us| EditOp::RestoreRange {
        take: "a".into(),
        start: a * SEC,
        end: b * SEC,
    };
    let mut p = project();
    ok(&mut p, EditOp::Split { at: 7 * SEC });
    ok(&mut p, EditOp::Split { at: 12 * SEC });
    let middle = p.clips[2].id.clone();
    ok(&mut p, EditOp::DeleteClip { id: middle });
    assert_eq!(seen(&p, "a"), vec![(0, 5000), (10_000, 20_000)]);
    ok(&mut p, restore(5, 10));
    assert_eq!(p.clips[1].range, r(0, 10_000), "the clip before it grows");
    assert_eq!(map(&p).duration, 32 * SEC);

    // Not touching any clip: a clip of its own, after what came before it.
    let mut p = project();
    ok(
        &mut p,
        EditOp::TrimClip {
            id: "ca".into(),
            start: 0,
            end: 5 * SEC,
        },
    );
    ok(&mut p, restore(8, 9));
    assert_eq!(p.clips[2].range, r(8000, 9000));
    assert_eq!(p.clips[3].id, "cb");

    let mut p = project();
    ok(&mut p, EditOp::DeleteClip { id: "ca".into() });
    ok(&mut p, restore(0, 20));
    assert_eq!(p.clips.last().unwrap().range, r(0, 20_000));
}

#[test]
fn a_cut_and_its_restoration_leave_the_same_video() {
    let mut p = project();
    let before = map(&p);
    let cut = EditOp::CutRange {
        start: 4 * SEC,
        end: 9 * SEC,
    };
    ok(&mut p, cut);
    ok(
        &mut p,
        EditOp::RestoreRange {
            take: "a".into(),
            start: 2 * SEC,
            end: 7 * SEC,
        },
    );
    assert_eq!(map(&p), before);
    assert_eq!(p, project_with_id(&p));
}
fn project_with_id(p: &Project) -> Project {
    Project {
        id: p.id.clone(),
        ..project()
    }
}

// --------------------------------------------------------------------------------------- cards, elements

#[test]
fn cards_are_inserted_and_edited() {
    let mut p = project();
    let card = |title: &str| Card {
        title: title.into(),
        ..Default::default()
    };
    ok(
        &mut p,
        EditOp::InsertCard {
            index: usize::MAX,
            card: card("Fim\u{202E}\0\r\nda aula"),
            duration: 1,
        },
    );
    let last = p.clips.last().unwrap().clone();
    assert_eq!(last.range, TimeRange::new(0, MIN_CARD));
    let title = |c: &Clip| match &c.source {
        ClipSource::Card { card } => card.title.clone(),
        _ => panic!(),
    };
    assert_eq!(title(&last), "Fim\nda aula");
    let update = |id: &str, title: &str| EditOp::UpdateCard {
        id: id.into(),
        card: card(title),
    };
    ok(&mut p, update("card", "Olá "));
    assert_eq!(title(&p.clips[0]), "Olá ", "a space being typed is not eaten");
    invalid(&p, update("ca", "x"));
    not_found(&p, update("nada", "x"));
    let insert = |duration| EditOp::InsertCard {
        index: 0,
        card: card(""),
        duration,
    };
    invalid(&p, insert(0));
    invalid(&p, insert(i64::MIN));
}

#[test]
fn elements_are_added_replaced_and_removed_by_id() {
    let mut p = project();
    let zoom = |id: &str, scale| EditOp::PutZoom {
        zoom: Zoom {
            id: id.into(),
            span: Span::take("a", SEC, 3 * SEC),
            scale,
            ..Default::default()
        },
    };
    ok(&mut p, zoom("z", 99.0));
    assert_eq!(p.zooms[0].scale, 6.0);
    ok(&mut p, zoom("z", 2.0));
    ok(&mut p, zoom("", 2.0));
    assert_eq!(p.zooms.len(), 2);
    assert!(p.zooms[1].id.starts_with("zoom-"));
    // The id of something else would make `Remove` ambiguous.
    for id in ["ca", "a"] {
        invalid(&p, zoom(id, 2.0));
    }
    invalid(&p, zoom("com\nquebra", 2.0));
    ok(&mut p, EditOp::Remove { id: "z".into() });
    assert_eq!(p.zooms.len(), 1);
    not_found(&p, EditOp::Remove { id: "z".into() });
    not_found(&p, EditOp::Remove { id: "ca".into() });
}

#[test]
fn spans_must_point_to_something() {
    let p = project();
    let zoom = |span| EditOp::PutZoom {
        zoom: Zoom {
            span,
            ..Default::default()
        },
    };
    not_found(&p, zoom(Span::take("zzz", 0, SEC)));
    not_found(&p, zoom(Span::take_point("zzz", 0, SEC)));
    for bad in [
        Span::timeline(5, 5),
        Span::timeline(SEC, 0),
        Span::timeline(-9, -1),
        Span::timeline(40 * SEC, 41 * SEC),
        Span::take("a", 20 * SEC, 30 * SEC),
        Span::take("a", i64::MAX, i64::MIN),
        Span::take_point("a", 20 * SEC, SEC),
        Span {
            end: i64::MIN,
            ..Span::take_point("a", 5, 0)
        },
    ] {
        invalid(&p, zoom(bad));
    }
    let mut q = p.clone();
    ok(&mut q, zoom(Span::take("a", -SEC, 99 * SEC)));
    assert_eq!(q.zooms[0].span, Span::take("a", 0, 20 * SEC));
    // Lasts 5 s of finished video even at the last second of the recording.
    ok(&mut q, zoom(Span::take_point("a", 19 * SEC, 5 * SEC)));
    assert_eq!(q.zooms[1].span, Span::take_point("a", 19 * SEC, 5 * SEC));
}

#[test]
fn an_element_left_past_the_end_can_still_be_edited() {
    let mut p = project();
    let mut o = text_overlay("a");
    o.span = Span::timeline(30 * SEC, 31 * SEC);
    ok(&mut p, put_overlay(o.clone()));
    ok(&mut p, EditOp::DeleteClip { id: "cb".into() });
    o.opacity = 0.5;
    ok(&mut p, put_overlay(o));
    assert_eq!(p.overlays[0].opacity, 0.5);
}

#[test]
fn who_made_it_decides_what_the_next_automatic_edit_replaces() {
    let mut p = project();
    let auto = Zoom {
        id: "z".into(),
        span: Span::take("a", 0, SEC),
        origin: Origin::Auto,
        ..Default::default()
    };
    p.zooms = vec![auto.clone()];
    ok(&mut p, EditOp::PutZoom { zoom: auto.clone() });
    assert_eq!(p.zooms[0].origin, Origin::Auto, "nothing changed");
    let edited = EditOp::PutZoom {
        zoom: Zoom { scale: 3.0, ..auto },
    };
    ok(&mut p, edited.clone());
    assert_eq!(p.zooms[0].origin, Origin::Manual);

    let mut p = project();
    apply_ai(&mut p, &edited).unwrap();
    apply_ai(&mut p, &cut_words(&[1])).unwrap();
    apply_ai(
        &mut p,
        &EditOp::SetSpeed {
            id: "cb".into(),
            speed: 2.0,
        },
    )
    .unwrap();
    assert_eq!(p.zooms[0].origin, Origin::Ai);
    assert_eq!(p.clips[1].cuts[0].reason, CutReason::Ai);
    assert_eq!(p.clips[2].speeds[0].origin, Origin::Ai);
}

#[test]
fn areas_are_cropped_and_boxes_are_pushed_back() {
    let mut p = project();
    let kind = |kind| Overlay {
        id: "o".into(),
        kind,
        ..text_overlay("")
    };
    let out = Rect::new(-0.25, 0.75, 0.5, 0.5);
    let redact = |rect| {
        put_overlay(kind(OverlayKind::Redact {
            rect,
            mode: RedactMode::Blur,
        }))
    };
    ok(&mut p, redact(out));
    let rect = |p: &Project| match &p.overlays[0].kind {
        OverlayKind::Redact { rect, .. } | OverlayKind::Image { rect, .. } => *rect,
        _ => panic!(),
    };
    assert_eq!(rect(&p), Rect::new(0.0, 0.75, 0.25, 0.25));
    let image = |path: &str| {
        put_overlay(kind(OverlayKind::Image {
            rect: out,
            path: path.into(),
            radius: 0.0,
        }))
    };
    ok(&mut p, image("logo.png"));
    assert_eq!(rect(&p), Rect::new(0.0, 0.5, 0.5, 0.5));
    invalid(&p, image(" "));
    invalid(&p, image("a\0b"));
    for bad in [
        Rect::new(0.0, 0.0, 0.0, 1.0),
        Rect::new(0.0, 0.0, -1.0, 1.0),
        Rect::new(2.0, 0.0, 1.0, 1.0),
        Rect::new(f32::NAN, 0.0, 1.0, 1.0),
        Rect::new(0.0, 0.0, f32::INFINITY, 1.0),
    ] {
        invalid(&p, redact(bad));
        invalid(
            &p,
            EditOp::SetCrop {
                take: "a".into(),
                crop: bad,
            },
        );
    }
}

fn motion(scene: MotionScene) -> EditOp {
    put_overlay(Overlay {
        id: "m".into(),
        kind: OverlayKind::Motion {
            rect: Rect::UNIT,
            scene,
        },
        ..text_overlay("")
    })
}

#[test]
fn motion_scenes_are_bounded_and_their_keys_sorted() {
    let layers = |n| MotionScene {
        layers: vec![MotionLayer::default(); n],
    };
    let keys = |n| MotionScene {
        layers: vec![MotionLayer {
            opacity: vec![Key::at(0.5, 1.0); n],
            ..Default::default()
        }],
    };
    let mut p = project();
    ok(&mut p, motion(layers(MAX_LAYERS)));
    ok(&mut p, motion(keys(MAX_KEYS)));
    invalid(&p, motion(layers(MAX_LAYERS + 1)));
    invalid(&p, motion(keys(MAX_KEYS + 1)));
    invalid(
        &p,
        motion(MotionScene {
            layers: vec![MotionLayer {
                shape: MotionShape::Line {
                    points: vec![Vec2::ZERO],
                    width: 0.1,
                    arrow: false,
                },
                ..Default::default()
            }],
        }),
    );
    let mut s = keys(0);
    s.layers[0].opacity = vec![Key::at(7.0, 0.1), Key::at(0.5, 9.0), Key::at(-1.0, 0.3)];
    ok(&mut p, motion(s.clone()));
    let OverlayKind::Motion { scene, .. } = &p.overlays[0].kind else {
        panic!()
    };
    let got: Vec<_> = scene.layers[0].opacity.iter().map(|k| (k.t, k.v)).collect();
    assert_eq!(got, vec![(0.0, 0.3), (0.5, 1.0), (1.0, 0.1)]);
    s.layers[0].opacity[0].t = f32::NAN;
    invalid(&p, motion(s));
}

#[test]
fn lists_have_a_limit() {
    let mut p = project();
    p.overlays = (0..MAX_OVERLAYS)
        .map(|i| Overlay {
            id: format!("o{i}"),
            ..text_overlay("")
        })
        .collect();
    invalid(&p, put_overlay(text_overlay("mais um")));
    let same = Overlay {
        id: "o5".into(),
        ..text_overlay("troca")
    };
    ok(&mut p, put_overlay(same));
}

// ------------------------------------------------------------------------------------------------ text

/// Only so much can be read, and an icon that does not exist is no reason to lose the words.
#[test]
fn a_highlight_keeps_what_fits() {
    let mut p = project();
    let put = |p: &mut Project, h: Highlight| {
        let o = Overlay {
            id: "h".into(),
            kind: OverlayKind::Highlight(h),
            ..text_overlay("")
        };
        ok(p, put_overlay(o));
        let Some(OverlayKind::Highlight(h)) = p.overlays.iter().find(|o| o.id == "h").map(|o| &o.kind) else {
            unreachable!()
        };
        h.clone()
    };
    let lines = |n: usize| vec!["linha"; n].join("\n");
    let h = put(
        &mut p,
        Highlight {
            kicker: "a\nb".into(),
            text: lines(20),
            detail: lines(20),
            icon: "não existe".into(),
            size: 90.0,
            at: Some(Vec2::new(-3.0, 7.0)),
            beats: vec![-1, i64::MAX, i64::MIN],
            ..Highlight::default()
        },
    );
    assert_eq!((h.kicker.as_str(), h.icon.as_str()), ("a b", ""));
    assert_eq!((h.text, h.detail), (lines(8), lines(2)));
    assert_eq!((h.size, h.at), (2.5, Some(Vec2::new(0.0, 1.0))));
    assert_eq!(h.beats, [-1, MAX_TIME, -MAX_TIME]);
    let long = "palavra ".repeat(200);
    let h = put(
        &mut p,
        Highlight {
            kicker: long.clone(),
            text: long.clone(),
            detail: long,
            icon: "check".into(),
            ..Highlight::default()
        },
    );
    let n = |s: &str| s.chars().count();
    assert!(
        n(&h.kicker) <= 60 && n(&h.text) <= 300 && n(&h.detail) <= 160,
        "{h:?}"
    );
    assert_eq!(h.icon, "check");
}

#[test]
fn text_is_cleaned() {
    assert_eq!(clean_text("a\u{202E}b\u{200B}\u{7}c\u{2066}", 99, 9), "abc");
    assert_eq!(
        clean_text("um\r\ndois\u{2028}três\rquatro", 99, 3),
        "um\ndois\ntrês"
    );
    assert_eq!(clean_text("a\nb\tc", 99, 1), "a b c");
    assert_eq!(clean_text("ação", 3, 1), "açã");
    let family = "👨\u{200D}👩\u{200D}👧";
    assert_eq!(clean_text(family, 99, 1), family);
    assert_eq!(clean_text(family, 4, 1), "👨\u{200D}👩", "no joiner left hanging");
    assert_eq!(clean_line("  a  ", 9), "a");
}

#[test]
fn words_transcripts_and_translations() {
    let mut p = project();
    let set = |index, text: &str| EditOp::SetWord {
        take: "a".into(),
        index,
        text: text.into(),
    };
    ok(&mut p, set(0, " Oi,\n"));
    assert_eq!(p.takes[0].transcript.as_ref().unwrap().words[0].text, "Oi,");
    invalid(&p, set(0, " \u{202E}"));
    not_found(&p, set(5, "x"));

    // A recogniser's usual sins: no length, past the end, out of order, blank.
    let set = |t| EditOp::SetTranscript {
        take: "b".into(),
        transcript: t,
    };
    ok(
        &mut p,
        set(words(&[
            ("dois", 5000, 5000),
            ("um", 100, 300),
            (" ", 400, 500),
            ("três", 9990, 10_200),
            ("nunca", 10_001, 10_002),
        ])),
    );
    let t = p.takes[1].transcript.clone().unwrap();
    let got: Vec<_> = t
        .words
        .iter()
        .map(|w| (w.text.as_str(), w.start / MS, w.end / MS))
        .collect();
    assert_eq!(
        got,
        vec![("um", 100, 300), ("dois", 5000, 5001), ("três", 9990, 10_000)]
    );
    let mut bad = t;
    bad.words[0].confidence = f32::NAN;
    invalid(&p, set(Some(bad)));
    ok(&mut p, set(None));
    assert!(p.takes[1].transcript.is_none());

    let tr = |lang: &str, text: &str| EditOp::PutTranslation {
        take: "b".into(),
        translation: Translation {
            lang: lang.into(),
            cues: vec![TextCue {
                start: 0,
                end: 99 * SEC,
                text: text.into(),
            }],
        },
    };
    ok(&mut p, tr("en", "one"));
    ok(&mut p, tr("EN", "two"));
    ok(&mut p, tr("pt_BR", "três"));
    let t = &p.takes[1].translations;
    assert_eq!(t.len(), 2);
    assert_eq!((t[0].cues[0].text.as_str(), t[0].cues[0].end), ("two", 10 * SEC));
    assert_eq!(t[1].lang, "pt-BR");
    invalid(&p, tr("!!", "x"));
}

#[test]
fn names_and_tags() {
    let mut p = project();
    ok(
        &mut p,
        EditOp::Rename {
            name: "Aula\n1".into(),
        },
    );
    assert_eq!(p.name, "Aula 1");
    invalid(&p, EditOp::Rename { name: " \t".into() });
    ok(
        &mut p,
        EditOp::SetMeta {
            meta: Metadata {
                title: "é".repeat(5000),
                description: "a\nb".into(),
                tags: ["#Rust", "rust", "", " vídeo "].map(String::from).to_vec(),
            },
        },
    );
    assert_eq!(p.meta.title.chars().count(), 200);
    assert_eq!(p.meta.tags, ["Rust", "vídeo"]);
}

// ------------------------------------------------------------------------------------------- styles, JSON

#[test]
fn styles_are_clamped_and_not_numbers_refused() {
    let mut p = project();
    ok(
        &mut p,
        EditOp::SetCanvas {
            canvas: Canvas {
                padding: 9.0,
                radius: -1.0,
                shadow: 2.0,
                background: Background::Solid {
                    color: Color::rgba(5.0, -1.0, 0.5, 1.0),
                },
                ..Default::default()
            },
        },
    );
    assert_eq!(
        (p.canvas.padding, p.canvas.radius, p.canvas.shadow),
        (0.4, 0.0, 1.0)
    );
    assert_eq!(
        p.canvas.background,
        Background::Solid {
            color: Color::rgba(1.0, 0.0, 0.5, 1.0)
        }
    );
    ok(
        &mut p,
        EditOp::SetExport {
            export: ExportSettings {
                fps: 0,
                resolution: u32::MAX,
                ..Default::default()
            },
        },
    );
    assert_eq!((p.export.fps, p.export.resolution), (5, 2160));
    let nan = f32::NAN;
    let n = CameraStyle {
        size: nan,
        ..Default::default()
    };
    invalid(&p, EditOp::SetCamera { camera: n });
    let n = CursorStyle {
        sway: f32::INFINITY,
        ..Default::default()
    };
    invalid(&p, EditOp::SetCursor { cursor: n });
    invalid(
        &p,
        EditOp::SetKeys {
            keys: KeyStyle {
                size: nan,
                ..Default::default()
            },
        },
    );
    let n = CaptionStyle {
        size: nan,
        ..Default::default()
    };
    invalid(&p, EditOp::SetCaptions { captions: n });
    let n = AudioSettings {
        loudness: Some(nan),
        ..Default::default()
    };
    invalid(&p, EditOp::SetAudio { audio: n });
    let n = BrandKit {
        primary: Color::rgba(nan, 0.0, 0.0, 1.0),
        ..Default::default()
    };
    invalid(&p, EditOp::SetBrand { brand: n });
    let volume = |volume| EditOp::SetClipVolume {
        id: "ca".into(),
        volume,
    };
    invalid(&p, volume(nan));
    ok(&mut p, volume(-3.0));
    assert_eq!(p.clips[1].volume, 0.0);
}

#[test]
fn edits_written_by_a_model() {
    let mut p = project();
    let op = |v: Value| serde_json::from_value::<EditOp>(v).unwrap();
    ok(
        &mut p,
        op(json!({"op": "put_overlay", "overlay": {
            "span": {"anchor": {"type": "take_point", "take": "a"}, "start": 1_000_000, "end": 4_000_000},
            "kind": {"type": "callout", "at": {"x": 0.5, "y": 3}, "label_at": {"x": 0.7, "y": 0.2}, "text": "Aqui"}
        }})),
    );
    ok(&mut p, op(json!({"op": "cut_words", "take": "a", "words": [1]})));
    // 1e300 fits JSON but not an f32: it arrives as infinity.
    let huge = op(json!({"op": "put_zoom", "zoom": {"scale": 1e300,
        "span": {"start": 0, "end": 1_000_000}}}));
    invalid(&p, huge);
    let round = put_overlay(text_overlay("a"));
    assert_eq!(op(serde_json::to_value(&round).unwrap()), round);
}

// -------------------------------------------------------------------------------------- repair, describe

#[test]
fn a_damaged_project_is_repaired() {
    let mut p = project();
    p.schema = 0;
    p.takes[0].duration = 0;
    p.takes[0].fps = 0;
    p.takes[1].id = String::new();
    p.clips[2].source = ClipSource::Take { take: String::new() };
    p.clips.push(Clip::take("sumiu", 0, SEC));
    p.clips.push(Clip::take("a", 9 * SEC, SEC));
    p.clips[1].cuts = vec![
        Cut::new(5 * SEC, 6 * SEC, CutReason::Manual),
        Cut::new(SEC, 2 * SEC, CutReason::Silence),
        Cut::new(9 * SEC, 8 * SEC, CutReason::Silence),
        Cut::new(30 * SEC, i64::MAX, CutReason::Silence),
    ];
    let speed = |a, b, speed| SpeedSpan {
        range: r(a, b),
        speed,
        origin: Origin::Auto,
    };
    p.clips[1].speeds = vec![speed(0, 10_000, 2.0), speed(4000, 6000, 900.0)];
    let zoom = |id: &str, span| Zoom {
        id: id.into(),
        span,
        ..Default::default()
    };
    p.zooms = vec![
        zoom("z", Span::take("a", 0, SEC)),
        zoom("z", Span::take("", SEC, 2 * SEC)),
        zoom("y", Span::take("sumiu", 0, SEC)),
    ];
    p.canvas.padding = f32::NAN;
    p.captions.max_lines = 0;
    p.name = "\u{0}".into();
    let shown = seen(&p, "a");

    let problems = validate(&p);
    assert!(problems.len() > 10, "{problems:#?}");
    repair(&mut p);
    assert_eq!(validate(&p), Vec::<String>::new());

    assert_eq!(p.takes[0].duration, 20 * SEC, "worked out from its clip");
    assert_eq!(p.takes[0].fps, 60);
    assert_eq!(p.clips.len(), 3);
    assert_eq!(
        p.clips[2].take_id(),
        Some(p.takes[1].id.as_str()),
        "the reference follows"
    );
    assert_eq!(seen(&p, "a"), shown);
    assert_eq!(p.clips[1].cuts.len(), 2);
    let speeds: Vec<_> = p.clips[1].speeds.iter().map(|s| (s.range, s.speed)).collect();
    assert_eq!(
        speeds,
        vec![(r(0, 4000), 2.0), (r(4000, 6000), 16.0), (r(6000, 10_000), 2.0)]
    );
    assert_eq!(p.zooms.len(), 2);
    assert_ne!(p.zooms[0].id, p.zooms[1].id);
    assert_eq!(p.canvas.padding, 0.07);
    assert_eq!(p.name, "Sem título");
}

#[test]
fn a_healthy_project_is_left_alone() {
    let mut p = project();
    ok(&mut p, cut_words(&[1]));
    ok(&mut p, put_overlay(text_overlay("Olá")));
    // Turned on in the middle of the recording, or when it was already over.
    let late = |path: &str, offset: Us| {
        Some(MediaRef {
            offset,
            ..MediaRef::new(path)
        })
    };
    p.takes[0].camera = late("camera.mp4", 12 * SEC);
    p.takes[0].mic = late("mic.wav", 7 * 60 * SEC);
    p.takes[0].system = late("system.wav", 3 * 3600 * SEC);
    let old = p.clone();
    repair(&mut p);
    assert_eq!(p, old);
    let mut empty = Project::default();
    let old = empty.clone();
    repair(&mut empty);
    assert_eq!(empty, old);
}

#[test]
fn descriptions_are_short_phrases() {
    let d = |op| describe(&op);
    assert_eq!(d(EditOp::Split { at: 12_340 * MS }), "Dividir em 0:12,3");
    assert_eq!(
        d(EditOp::CutRange {
            start: 59_990 * MS,
            end: 3_725 * SEC
        }),
        "Cortar de 1:00 a 1:02:05"
    );
    assert_eq!(d(cut_words(&[1])), "Cortar 1 palavra");
    assert_eq!(d(cut_words(&[1, 2])), "Cortar 2 palavras");
    assert_eq!(
        d(EditOp::SpeedRange {
            start: 0,
            end: SEC,
            speed: 1.5
        }),
        "Velocidade 1,5× de 0:00 a 0:01"
    );
    let mut o = text_overlay("Bem\u{202E}-vindo\nà aula");
    o.span = Span::take("a", SEC, 2 * SEC);
    assert_eq!(d(put_overlay(o)), "Texto “Bem-vindo à aula” em 0:01 da gravação");
}

// --------------------------------------------------------------------------------------------- history

#[test]
fn history_undoes_redoes_and_joins_drags() {
    let rename = |n: &str| EditOp::Rename { name: n.into() };
    let mut h = History::new(project());
    let first = h.project().clone();
    assert!(!h.can_undo() && !h.undo() && !h.redo());
    h.apply(&rename("um")).unwrap();
    for i in 0..5 {
        h.apply_all(&[rename(&format!("arrasto {i}"))], Some("nome"))
            .unwrap();
    }
    h.seal();
    h.apply_all(&[rename("outro")], Some("nome")).unwrap();
    assert!(h.undo());
    assert_eq!(h.project().name, "arrasto 4");
    assert!(h.undo(), "the whole drag is one step");
    assert_eq!(h.project().name, "um");
    assert!(h.redo() && h.redo() && !h.can_redo());
    assert_eq!(h.project().name, "outro");
    assert!(h.undo() && h.undo() && h.undo() && !h.can_undo());
    assert_eq!(h.project(), &first);
    // After an undo a new edit with the old key must not swallow the step before it.
    h.apply_all(&[rename("x")], Some("nome")).unwrap();
    assert!(!h.can_redo() && h.undo());
    assert_eq!(h.project(), &first);
}

#[test]
fn what_is_found_out_leaves_what_was_undone_to_be_redone() {
    let rename = |n: &str| EditOp::Rename { name: n.into() };
    let faces = |h: &History| h.project().takes[0].faces.clone();
    let found = |p: &mut Project| p.takes[0].faces = Some(vec![]);
    for step in [true, false] {
        let mut h = History::new(project());
        let first = h.project().clone();
        h.apply(&rename("um")).unwrap();
        h.apply(&rename("dois")).unwrap();
        assert!(h.undo() && h.undo());
        h.learn(found, step);
        assert_eq!((&h.project().name, faces(&h)), (&first.name, Some(vec![])));
        assert_eq!(h.can_undo(), step, "only what can be seen is undone");
        for name in ["um", "dois"] {
            assert!(h.redo());
            assert_eq!((h.project().name.as_str(), faces(&h)), (name, Some(vec![])));
        }
        assert!(!h.can_redo());
        // What was known already is no news.
        h.learn(found, true);
        while h.undo() {}
        assert_eq!(*h.project() == first, step);
        assert_eq!(h.project().name, first.name);
    }
    // In the middle of a drag, which is still one step.
    let mut h = History::new(project());
    h.apply_all(&[rename("arr")], Some("nome")).unwrap();
    h.learn(found, false);
    h.apply_all(&[rename("arrasto")], Some("nome")).unwrap();
    assert!(h.undo() && !h.can_undo());
}

#[test]
fn a_batch_is_all_or_nothing_and_one_step() {
    let mut h = History::new(project());
    let first = h.project().clone();
    let split = EditOp::Split { at: 9 * SEC };
    let bad = EditOp::Remove { id: "nada".into() };
    assert!(h.apply_all(&[split.clone(), bad], None).is_err());
    assert_eq!(h.project(), &first);
    assert!(!h.can_undo());
    h.apply_all(&[split.clone(), EditOp::DeleteClip { id: "ca".into() }], None)
        .unwrap();
    assert!(h.undo() && !h.can_undo());
    assert_eq!(h.project(), &first);
    // An edit that changes nothing is not a step.
    let same = EditOp::Rename {
        name: first.name.clone(),
    };
    h.apply(&same).unwrap();
    assert!(!h.can_undo() && h.can_redo());
}

#[test]
fn history_keeps_a_limited_past() {
    let mut h = History::new(project());
    for i in 0..500 {
        h.apply(&EditOp::Rename {
            name: format!("n{i}"),
        })
        .unwrap();
    }
    let mut steps = 0;
    while h.undo() {
        steps += 1;
    }
    assert_eq!(steps, 200);
    assert_eq!(h.project().name, "n299");
}

// ---------------------------------------------------------------------------------------------- random

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }
    fn pick<T: Clone>(&mut self, v: &[T]) -> T {
        v[self.below(v.len())].clone()
    }
    fn time(&mut self) -> Us {
        if self.chance(12) {
            return self.pick(&[
                i64::MIN,
                i64::MAX,
                -1,
                0,
                1,
                -SEC,
                20 * SEC,
                MAX_TIME,
                i64::MAX / 2,
            ]);
        }
        let t = self.below(24 * SEC as usize) as Us;
        if self.chance(2) {
            t / (100 * MS) * (100 * MS)
        } else {
            t
        }
    }
    fn times(&mut self) -> (Us, Us) {
        let (a, b) = (self.time(), self.time());
        if self.chance(10) {
            (a, b)
        } else {
            (a.min(b), a.max(b))
        }
    }
    fn num(&mut self) -> f64 {
        if self.chance(25) {
            return self.pick(&[
                f64::NAN,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::MAX,
                -1e30,
                1e30,
                1e-320,
                -0.0,
            ]);
        }
        self.below(4000) as f64 / 1000.0 - 0.5
    }
    fn f(&mut self) -> f32 {
        self.num() as f32
    }
    fn rect(&mut self) -> Rect {
        Rect::new(self.f(), self.f(), self.f(), self.f())
    }
    fn vec2(&mut self) -> Vec2 {
        Vec2::new(self.f(), self.f())
    }
    fn text(&mut self) -> String {
        let parts = [
            "Olá",
            " ",
            "\n",
            "\r\n",
            "\u{202E}",
            "\0",
            "👨\u{200D}👩",
            "é",
            "\u{2028}",
            "\t",
            "#",
        ];
        let n = if self.chance(40) { 9000 } else { self.below(6) };
        (0..n).map(|_| self.pick(&parts)).collect()
    }
    fn take(&mut self) -> Id {
        self.pick(&["a", "a", "a", "b", "b", "nada", ""]).into()
    }
    fn id(&mut self, p: &Project) -> Id {
        if self.chance(12) {
            return self.pick(&["", "nada", "a", "ca", "x\ny", "novo"]).into();
        }
        let ids: Vec<&Id> = (p.clips.iter().map(|x| &x.id))
            .chain(p.overlays.iter().map(|x| &x.id))
            .chain(p.zooms.iter().map(|x| &x.id))
            .chain(p.music.iter().map(|x| &x.id))
            .chain(p.chapters.iter().map(|x| &x.id))
            .chain(p.camera_spans.iter().map(|x| &x.id))
            .collect();
        match ids.len() {
            0 => String::new(),
            n => ids[self.below(n)].clone(),
        }
    }
    fn clip(&mut self, p: &Project) -> Id {
        match p.clips.len() {
            0 => String::new(),
            n if !self.chance(12) => p.clips[self.below(n)].id.clone(),
            _ => self.id(p),
        }
    }
    fn new_or(&mut self, p: &Project) -> Id {
        if self.chance(3) {
            self.id(p)
        } else {
            new_id("e")
        }
    }
    fn span(&mut self) -> Span {
        let (start, end) = self.times();
        let anchor = match self.below(3) {
            0 => Anchor::Timeline,
            1 => Anchor::Take { take: self.take() },
            _ => Anchor::TakePoint { take: self.take() },
        };
        Span { anchor, start, end }
    }
    fn origin(&mut self) -> Origin {
        self.pick(&[Origin::Manual, Origin::Auto, Origin::Ai])
    }
    fn color(&mut self) -> Color {
        Color::rgba(self.f(), self.f(), self.f(), self.f())
    }
    fn background(&mut self) -> Background {
        match self.below(5) {
            0 => Background::Solid { color: self.color() },
            1 => Background::Gradient {
                from: self.color(),
                to: self.color(),
                angle: self.f(),
            },
            2 => Background::Mesh {
                colors: (0..self.below(5)).map(|_| self.color()).collect(),
                speed: self.f(),
            },
            3 => Background::Image {
                path: self.text(),
                blur: self.f(),
                dim: self.f(),
            },
            _ => Background::BlurredScreen {
                blur: self.f(),
                dim: self.f(),
            },
        }
    }
    fn card(&mut self) -> Card {
        Card {
            title: self.text(),
            subtitle: self.text(),
            kicker: self.text(),
            background: self.chance(3).then(|| self.background()),
            ..Default::default()
        }
    }
    fn layer(&mut self) -> MotionLayer {
        let n = if self.chance(60) { 300 } else { 3 };
        let shape = match self.below(5) {
            0 => MotionShape::Rect {
                size: self.vec2(),
                radius: self.f(),
                stroke: self.f(),
            },
            1 => MotionShape::Ellipse {
                size: self.vec2(),
                stroke: self.f(),
            },
            2 => MotionShape::Line {
                points: (0..self.below(5)).map(|_| self.vec2()).collect(),
                width: self.f(),
                arrow: true,
            },
            3 => MotionShape::Text {
                text: self.text(),
                size: self.f(),
                font: FontFamily::Inter,
                weight: self.next() as u16,
                align: Align::Left,
            },
            _ => MotionShape::Counter {
                from: self.num(),
                to: self.num(),
                prefix: self.text(),
                suffix: self.text(),
                decimals: self.next() as u8,
                size: self.f(),
            },
        };
        MotionLayer {
            shape,
            color: Some(self.color()),
            position: (0..n).map(|_| Key::at(self.f(), self.vec2())).collect(),
            scale: (0..2).map(|_| Key::at(self.f(), self.f())).collect(),
            ..Default::default()
        }
    }
    fn overlay(&mut self, p: &Project) -> Overlay {
        let kind = match self.below(12) {
            0 => OverlayKind::Text {
                rect: self.rect(),
                text: self.text(),
                style: TextStyle {
                    size: self.f(),
                    weight: self.next() as u16,
                    ..Default::default()
                },
            },
            1 => OverlayKind::LowerThird {
                title: self.text(),
                subtitle: self.text(),
                right: true,
            },
            2 => OverlayKind::Callout {
                at: self.vec2(),
                label_at: self.vec2(),
                text: self.text(),
            },
            3 => OverlayKind::Arrow {
                from: self.vec2(),
                to: self.vec2(),
                color: Some(self.color()),
                width: self.f(),
            },
            4 => OverlayKind::Outline {
                rect: self.rect(),
                color: None,
                width: self.f(),
                ellipse: false,
            },
            5 => OverlayKind::Spotlight {
                rect: self.rect(),
                dim: self.f(),
            },
            6 => OverlayKind::Redact {
                rect: self.rect(),
                mode: RedactMode::Solid,
            },
            7 => OverlayKind::Image {
                rect: self.rect(),
                path: self.pick(&["a.png", "", "b\0"]).into(),
                radius: self.f(),
            },
            8 => OverlayKind::Step {
                at: self.vec2(),
                number: self.next() as u32,
            },
            9 => OverlayKind::ProgressBar {
                top: false,
                color: Some(self.color()),
            },
            10 => OverlayKind::Highlight(Highlight {
                look: self.pick(&[
                    HighlightLook::Phrase,
                    HighlightLook::Number,
                    HighlightLook::List,
                    HighlightLook::Compare,
                ]),
                kicker: self.text(),
                text: self.text(),
                detail: self.text(),
                icon: self.pick(&["check", "", "../check"]).into(),
                full: self.chance(2),
                at: self.chance(2).then(|| self.vec2()),
                size: self.f(),
                color: Some(self.color()),
                beats: (0..if self.chance(60) { 400 } else { self.below(9) })
                    .map(|_| self.time())
                    .collect(),
            }),
            _ => OverlayKind::Motion {
                rect: self.rect(),
                scene: MotionScene {
                    layers: (0..if self.chance(60) { 70 } else { self.below(3) })
                        .map(|_| self.layer())
                        .collect(),
                },
            },
        };
        Overlay {
            id: self.new_or(p),
            span: self.span(),
            kind,
            opacity: self.f(),
            origin: self.origin(),
            ..Default::default()
        }
    }
    fn transcript(&mut self) -> Transcript {
        let words = (0..self.below(40))
            .map(|_| {
                let (start, _) = self.times();
                let end = if self.chance(10) {
                    self.time()
                } else {
                    start.saturating_add(300 * MS)
                };
                let confidence = if self.chance(500) { f32::NAN } else { 0.5 };
                Word {
                    confidence,
                    ..Word::new("palavra", start, end)
                }
            })
            .collect();
        Transcript {
            lang: self.text(),
            words,
        }
    }
    fn op(&mut self, p: &Project) -> EditOp {
        let (start, end) = self.times();
        // Mostly short stretches, or the first cut would swallow the video.
        let near = start.saturating_add(self.below(1500) as Us * MS);
        match self.below(38) {
            0..=2 => EditOp::Split { at: start },
            3..=4 => EditOp::CutRange { start, end: near },
            5 if self.chance(4) => EditOp::CutRange { start, end },
            5..=6 => EditOp::CutWords {
                take: self.take(),
                words: (0..self.below(5)).map(|_| self.below(30)).collect(),
            },
            7..=10 => EditOp::RestoreRange {
                take: self.take(),
                start,
                end,
            },
            11 => EditOp::DeleteClip { id: self.clip(p) },
            12 => EditOp::MoveClip {
                id: self.clip(p),
                to: if self.chance(9) { usize::MAX } else { self.below(9) },
            },
            13..=14 => EditOp::TrimClip {
                id: self.clip(p),
                start,
                end,
            },
            15 => EditOp::SetSpeed {
                id: self.clip(p),
                speed: self.num(),
            },
            16..=17 => EditOp::SpeedRange {
                start,
                end: near,
                speed: self.num(),
            },
            18 => EditOp::SetClipVolume {
                id: self.clip(p),
                volume: self.f(),
            },
            19 => EditOp::SetTransition {
                id: self.clip(p),
                transition: Some(Transition {
                    kind: TransitionKind::Wipe,
                    duration: self.time(),
                }),
            },
            20 => EditOp::InsertCard {
                index: self.below(9),
                card: self.card(),
                duration: self.time(),
            },
            21 => EditOp::UpdateCard {
                id: self.clip(p),
                card: self.card(),
            },
            22 => EditOp::PutZoom {
                zoom: Zoom {
                    id: self.new_or(p),
                    span: self.span(),
                    scale: self.f(),
                    focus: ZoomFocus::Fixed { at: self.vec2() },
                    ease_in: self.time(),
                    ease_out: self.time(),
                    tilt: self.vec2(),
                    origin: self.origin(),
                },
            },
            23..=25 => put_overlay(self.overlay(p)),
            26 => EditOp::PutCameraSpan {
                span: CameraSpan {
                    id: self.new_or(p),
                    span: self.span(),
                    layout: CameraLayout::Free { at: self.vec2() },
                    origin: self.origin(),
                },
            },
            27 => EditOp::PutMusic {
                track: MusicTrack {
                    id: self.new_or(p),
                    path: self.pick(&["builtin:calm", ""]).into(),
                    span: self.span(),
                    offset: self.time(),
                    volume: self.f(),
                    fade_in: self.time(),
                    duck_db: self.f(),
                    ..Default::default()
                },
            },
            28 => EditOp::PutChapter {
                chapter: Chapter {
                    id: self.new_or(p),
                    title: self.text(),
                    at: self.span(),
                    origin: self.origin(),
                },
            },
            29..=30 => EditOp::Remove { id: self.id(p) },
            31 => EditOp::SetWord {
                take: self.take(),
                index: self.below(40),
                text: self.text(),
            },
            32 => EditOp::SetTranscript {
                take: self.take(),
                transcript: (!self.chance(8)).then(|| self.transcript()),
            },
            33 => EditOp::PutTranslation {
                take: self.take(),
                translation: Translation {
                    lang: self.pick(&["en", "es", "pt_BR", "!"]).into(),
                    cues: (0..5)
                        .map(|_| {
                            let (start, end) = self.times();
                            let text = self.text();
                            TextCue { start, end, text }
                        })
                        .collect(),
                },
            },
            34 => EditOp::SetMeta {
                meta: Metadata {
                    title: self.text(),
                    description: self.text(),
                    tags: (0..5).map(|_| self.text()).collect(),
                },
            },
            35 => EditOp::Rename { name: self.text() },
            36 => match self.below(8) {
                0 => EditOp::SetCanvas {
                    canvas: Canvas {
                        background: self.background(),
                        padding: self.f(),
                        radius: self.f(),
                        shadow: self.f(),
                        ..Default::default()
                    },
                },
                1 => EditOp::SetCamera {
                    camera: CameraStyle {
                        size: self.f(),
                        margin: self.f(),
                        border: self.f(),
                        border_color: self.color(),
                        ..Default::default()
                    },
                },
                2 => EditOp::SetCursor {
                    cursor: CursorStyle {
                        size: self.f(),
                        smoothing: self.f(),
                        hide_after: self.time(),
                        ..Default::default()
                    },
                },
                3 => EditOp::SetKeys {
                    keys: KeyStyle {
                        size: self.f(),
                        ..Default::default()
                    },
                },
                4 => EditOp::SetCaptions {
                    captions: CaptionStyle {
                        size: self.f(),
                        max_lines: self.next() as u8,
                        lang: Some(self.text()),
                        ..Default::default()
                    },
                },
                5 => EditOp::SetAudio {
                    audio: AudioSettings {
                        mic_volume: self.f(),
                        loudness: Some(self.f()),
                        mute_above_speed: self.num(),
                        ..Default::default()
                    },
                },
                6 => EditOp::SetBrand {
                    brand: BrandKit {
                        name: self.text(),
                        primary: self.color(),
                        logo: Some(self.text()),
                        ..Default::default()
                    },
                },
                _ => EditOp::SetExport {
                    export: ExportSettings {
                        resolution: self.next() as u32,
                        fps: self.next() as u32,
                        ..Default::default()
                    },
                },
            },
            _ => EditOp::SetCrop {
                take: self.take(),
                crop: self.rect(),
            },
        }
    }
}

/// Checked without the cleaning code, so that a hole in it does not hide itself.
fn assert_sane(p: &Project) {
    let mut ids = std::collections::HashSet::new();
    let mut once = |id: &str| assert!(!id.is_empty() && ids.insert(id.to_string()), "id {id:?}");
    for t in &p.takes {
        once(&t.id);
        assert!(t.crop.x >= 0.0 && t.crop.y >= 0.0 && t.crop.right() <= 1.0001 && t.crop.bottom() <= 1.0001);
        assert!(t.crop.w > 0.04 && t.crop.h > 0.04);
        if let Some(tr) = &t.transcript {
            assert!(tr.words.is_sorted_by_key(|w| w.start));
            for w in &tr.words {
                assert!(0 <= w.start && w.start < w.end && w.end <= t.duration);
            }
        }
    }
    for c in &p.clips {
        once(&c.id);
        let d = match c.take_id() {
            Some(t) => p.take(t).expect("dangling clip").duration,
            None => MAX_CARD,
        };
        assert!(0 <= c.range.start && c.range.start < c.range.end && c.range.end <= d);
        assert!((0.0..=4.0).contains(&c.volume));
        for k in &c.cuts {
            once(&k.id);
            assert!(0 <= k.range.start && k.range.start < k.range.end && k.range.end <= d);
        }
        assert!(c.take_id().is_some() || (c.cuts.is_empty() && c.speeds.is_empty()));
        assert!(c.speeds.windows(2).all(|w| w[0].range.end <= w[1].range.start));
        for s in &c.speeds {
            assert!((0.25..=16.0).contains(&s.speed) && !s.range.is_empty());
        }
    }
    let span = |s: &Span| {
        assert!(0 <= s.start && s.start <= s.end && s.end <= 2 * MAX_TIME, "{s:?}");
        if let Anchor::Take { take } | Anchor::TakePoint { take } = &s.anchor {
            assert!(s.start < p.take(take).expect("dangling span").duration);
        }
    };
    for z in &p.zooms {
        once(&z.id);
        span(&z.span);
        assert!((1.0..=6.0).contains(&z.scale));
    }
    for o in &p.overlays {
        once(&o.id);
        span(&o.span);
        assert!(o.span.start < o.span.end && (0.0..=1.0).contains(&o.opacity));
        if let OverlayKind::Motion { scene, .. } = &o.kind {
            assert!(scene.layers.len() <= 64);
            for l in &scene.layers {
                assert!(l.position.len() <= 256 && l.position.is_sorted_by(|a, b| a.t <= b.t));
            }
        }
        if let OverlayKind::Highlight(h) = &o.kind {
            assert!(h.icon.is_empty() || h.icon == "check", "{:?}", h.icon);
            assert!((0.4..=2.5).contains(&h.size), "{}", h.size);
            assert!(h
                .at
                .is_none_or(|v| (0.0..=1.0).contains(&v.x) && (0.0..=1.0).contains(&v.y)));
            assert!(h.beats.len() <= 300 && h.beats.iter().all(|b| (-MAX_TIME..=MAX_TIME).contains(b)));
        }
    }
    for m in &p.music {
        once(&m.id);
        span(&m.span);
    }
    for c in &p.chapters {
        once(&c.id);
        span(&c.at);
    }
    for c in &p.camera_spans {
        once(&c.id);
        span(&c.span);
    }
    // `NaN` and infinities are written as null, the control and bidi characters as themselves.
    let whole = serde_json::to_value(p).unwrap();
    let mut todo = vec![&whole];
    while let Some(v) = todo.pop() {
        match v {
            Value::Array(a) => todo.extend(a),
            // A file may really be called that way.
            Value::Object(o) => todo.extend(o.iter().filter(|x| x.0 != "path" && x.0 != "logo").map(|x| x.1)),
            Value::String(s) => {
                assert!(
                    !s.contains(
                        |c: char| (c.is_control() && c != '\n') || ('\u{202A}'..='\u{202E}').contains(&c)
                    ),
                    "{s:?}"
                )
            }
            _ => {}
        }
    }
    let nulls = |v: &Value| v.to_string().matches("null").count();
    let back: Project = serde_json::from_value(whole.clone()).expect("the file can be read again");
    assert_eq!(nulls(&serde_json::to_value(&back).unwrap()), nulls(&whole));
    // The timeline is continuous whatever was done to it.
    let m = map(p);
    let mut at = 0;
    for s in &m.segments {
        assert!(s.out.start == at && s.out.end > at);
        at = s.out.end;
    }
    assert_eq!(at, m.duration);
}

#[test]
fn hostile_edits_never_break_the_project_and_undo_is_exact() {
    let (mut done, mut denied) = (0, 0);
    for seed in 1..=40u64 {
        let mut g = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut h = History::new(project());
        let mut steps = vec![h.project().clone()];
        for n in 0..300 {
            let now = h.project().clone();
            let op = g.op(&now);
            let text = describe(&op);
            assert!(
                !text.is_empty() && !text.contains('\n') && text.chars().count() < 110,
                "{text}"
            );
            let mut q = (*now).clone();
            let result = if g.chance(4) {
                apply_ai(&mut q, &op).map(|_| h.push(q.clone(), None))
            } else {
                h.apply(&op)
            };
            match result {
                Ok(()) => done += 1,
                Err(e) => {
                    denied += 1;
                    assert!(!e.to_string().contains('\n'));
                    let mut q = (*now).clone();
                    assert!(apply(&mut q, &op).is_err());
                    assert_eq!(&q, &*now, "seed {seed} step {n}: {op:?}");
                }
            }
            if **h.project() != *now {
                assert_eq!(
                    validate(h.project()),
                    Vec::<String>::new(),
                    "seed {seed} step {n}: {op:?}"
                );
                assert_sane(h.project());
                steps.push(h.project().clone());
            }
        }
        // As far back as the history goes, then forward again.
        let last = steps.len() - 1;
        let mut i = last;
        while h.undo() {
            i -= 1;
            assert_eq!(h.project(), &steps[i], "seed {seed}");
        }
        assert_eq!(i, last.saturating_sub(History::LIMIT));
        while h.redo() {
            i += 1;
            assert_eq!(h.project(), &steps[i]);
        }
        assert_eq!(i, last);
    }
    assert!(
        done > 4000 && denied > 1500,
        "the mix says little: {done} done, {denied} refused"
    );
}

/// Not only valid: each edit of the track does what its name says, whatever came before it.
#[test]
fn random_track_edits_do_what_they_say() {
    let mut checked = [0; 3];
    for seed in 1..=60u64 {
        let mut g = Rng(seed.wrapping_mul(0xD134_2543_DE82_EF95));
        let mut p = project();
        for n in 0..150 {
            let op = match g.op(&p) {
                // The other kinds do not touch the main track.
                EditOp::PutOverlay { .. } | EditOp::SetMeta { .. } | EditOp::PutZoom { .. } => continue,
                op => op,
            };
            let old = p.clone();
            if apply(&mut p, &op).is_err() {
                continue;
            }
            let (before, after) = (map(&old), map(&p));
            let at = format!("seed {seed} step {n}: {op:?}");
            match op {
                EditOp::Split { .. } => {
                    checked[0] += 1;
                    assert!((before.duration - after.duration).abs() <= 2, "{at}");
                    for t in (0..before.duration).step_by(333_333) {
                        let (a, b) = (before.at(t).unwrap(), after.at(t).unwrap());
                        assert_eq!(a.take, b.take, "{at}");
                        assert!((a.to_source(t) - b.to_source(t)).abs() <= 40, "{at} at {t}");
                    }
                }
                EditOp::CutRange { start, end } => {
                    checked[1] += 1;
                    let asked = end.min(before.duration) - start.max(0);
                    let extra = before.duration - after.duration - asked;
                    // Remains too short to be seen go too: one on each side.
                    assert!((-10..700 * MS).contains(&extra), "{at}: {extra}");
                }
                EditOp::RestoreRange { take, start, end } => {
                    checked[2] += 1;
                    let r = TimeRange::new(start.max(0), end.min(p.take(&take).unwrap().duration));
                    let shown = after.segments.iter().filter(|s| s.take.as_deref() == Some(&take));
                    for hole in crate::time::subtract_ranges(r, &shown.map(|s| s.src).collect::<Vec<_>>()) {
                        assert!(hole.len() < 70 * MS, "{at}: {hole:?} is still missing");
                    }
                }
                _ => {}
            }
        }
    }
    assert!(checked.iter().all(|n| *n > 150), "{checked:?}");
}

/// Turns leaves of a project file into something else and duplicates or removes entries.
fn damage(v: &mut Value, g: &mut Rng) {
    match v {
        Value::Array(a) => {
            if !a.is_empty() && g.chance(15) {
                let x = a[g.below(a.len())].clone();
                a.push(x);
            }
            if !a.is_empty() && g.chance(25) {
                a.remove(g.below(a.len()));
            }
            if g.chance(10) {
                a.reverse();
            }
            a.iter_mut().for_each(|x| damage(x, g));
        }
        Value::Object(o) => {
            if g.chance(30) {
                if let Some(k) = o.keys().nth(g.below(o.len())).cloned() {
                    o.remove(&k);
                }
            }
            o.values_mut().for_each(|x| damage(x, g));
        }
        Value::Number(n) if g.chance(12) => {
            *v = if n.is_f64() {
                json!(g.pick(&[-1.0, 1e300, 0.0, 7.5]))
            } else {
                json!(g.pick(&[0i64, 1, 255, -1, 3_000_000, i64::MAX, i64::MIN]))
            }
        }
        Value::String(_) if g.chance(25) => *v = json!(g.pick(&["", "a", "x\u{0}\u{202E}y", "  ", "ca"])),
        _ => {}
    }
}

#[test]
fn any_file_that_can_be_read_is_repaired() {
    let mut g = Rng(77);
    let mut base = project();
    for _ in 0..500 {
        let op = g.op(&base);
        let _ = apply(&mut base, &op);
        if base.clips.len() < 3 {
            base.clips = project().clips;
        }
    }
    let base = serde_json::to_value(&base).unwrap();
    let (mut read, mut broken) = (0, 0);
    for n in 0..6000 {
        let mut v = base.clone();
        // Few or many wounds: each pass touches a different part.
        let Value::Object(o) = &mut v else { panic!() };
        for (_, x) in o.iter_mut() {
            if g.chance(3) {
                damage(x, &mut g);
            }
        }
        let Ok(mut p) = serde_json::from_value::<Project>(v) else {
            continue;
        };
        read += 1;
        let problems = validate(&p);
        let old = p.clone();
        repair(&mut p);
        assert_eq!(problems.is_empty(), p == old, "{n}: {problems:?}");
        broken += !problems.is_empty() as usize;
        assert_eq!(validate(&p), Vec::<String>::new(), "{n}: {problems:#?}");
        assert_sane(&p);
        for _ in 0..3 {
            let op = g.op(&p);
            let _ = apply(&mut p, &op);
        }
        assert_eq!(validate(&p), Vec::<String>::new());
    }
    assert!(
        read > 500 && broken > 300,
        "the damage says little: {read} read, {broken} broken"
    );
}
#[test]
fn music_that_goes_to_the_end_still_does_when_the_video_grows() {
    let mut p = project();
    let end = |p: &Project| TimelineMap::new(p).duration;
    let track = |id: &str, a, b| MusicTrack {
        id: id.into(),
        path: "a.mp3".into(),
        span: Span::timeline(a, b),
        ..Default::default()
    };
    p.music = vec![track("all", 0, end(&p)), track("intro", 0, end(&p) / 2)];
    let (before, intro) = (end(&p), p.music[1].clone());
    let card = EditOp::InsertCard {
        index: 0,
        card: Card::default(),
        duration: 3 * SEC,
    };
    apply(&mut p, &card).unwrap();
    assert_eq!(end(&p), before + 3 * SEC);
    assert_eq!(p.music[0].span, Span::timeline(0, end(&p)));
    // Shorter and long again: still to the end.
    apply(&mut p, &EditOp::CutRange { start: 0, end: SEC }).unwrap();
    apply(&mut p, &card).unwrap();
    assert!(p.music[0].span.end >= end(&p));
    assert_eq!(
        p.music[1], intro,
        "what ends before the video stays where it was put"
    );
}
