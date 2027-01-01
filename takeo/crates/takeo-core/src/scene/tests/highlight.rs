//! The animated highlights, as the renderer receives them.

use super::*;
use crate::scene::highlight::{marked, INK};
use crate::scene::overlays::lower_thirds;
use crate::scene::xform::grow;
use crate::telemetry::KeyPress;
use HighlightLook::{Compare, List, Number, Phrase};

const FROM: Us = 10 * SEC;

fn highlight(look: HighlightLook, text: &str) -> Highlight {
    Highlight {
        look,
        kicker: "o mais importante".into(),
        text: text.into(),
        detail: "já no primeiro mês".into(),
        icon: "check".into(),
        ..Highlight::default()
    }
}
fn overlay(h: Highlight, start: Us, len: Us) -> Overlay {
    Overlay {
        span: Span::take_point(RECORDED, start, len),
        kind: OverlayKind::Highlight(h),
        ..Overlay::default()
    }
}
/// The recording alone, whole, with one highlight from 10 to 16 s and no captions.
fn with(h: Highlight, f: impl FnOnce(&mut Project)) -> SceneContext {
    plain(|p| {
        p.overlays = vec![overlay(h, FROM, 6 * SEC)];
        p.captions.enabled = false;
        p.keys.enabled = false;
        f(p);
    })
}
/// One of each look, in a panel and over the whole picture, for four seconds each from the start.
fn every_look(f: impl FnOnce(&mut Project)) -> SceneContext {
    let texts = [
        (Phrase, "Salve *antes* de fechar a planilha"),
        (Number, "R$ 1.200 por mês"),
        (Number, "38%"),
        (List, "Abra o painel\nEscolha a região\nExporte o relatório"),
        (Compare, "30 minutos\n2 minutos"),
    ];
    plain(|p| {
        p.overlays = (0..10)
            .map(|i| {
                let (look, text) = texts[i % 5];
                let h = Highlight {
                    full: i >= 5,
                    ..highlight(look, text)
                };
                overlay(h, 4 * SEC * i as Us, 4 * SEC)
            })
            .collect();
        f(p);
    })
}
/// The same video with nobody touching anything, and without what was said.
fn quiet(ctx: SceneContext) -> SceneContext {
    SceneContext::new(ctx.project, &HashMap::new())
}
/// The same with a shortcut in the middle of the highlight.
fn pressed(ctx: SceneContext) -> SceneContext {
    let tel = Telemetry {
        keys: vec![KeyPress {
            t: FROM + 2 * SEC,
            keys: vec!["Ctrl".into(), "K".into()],
        }],
        ..Telemetry::default()
    };
    SceneContext::new(ctx.project, &HashMap::from([(RECORDED.into(), Arc::new(tel))]))
}
/// Whether `b` is inside `a`, give or take `by`.
fn inside(a: Rect, b: Rect, by: f32) -> bool {
    let a = grow(a, by);
    a.x <= b.x && a.y <= b.y && a.right() >= b.right() && a.bottom() >= b.bottom()
}
/// The box of the panel: the only thing of the canvas with this stroke and a shadow.
fn panel(f: &Frame) -> Option<Rect> {
    let mut r = None;
    for d in &f.layers {
        if let Draw::Shape(s) = d {
            if s.shadow.is_some() && s.stroke.is_some_and(|s| s.1.a < 0.2) {
                r = Some(s.rect);
            }
        }
    }
    r
}
fn block<'a>(f: &'a Frame, text: &str) -> Option<&'a TextBlock> {
    texts(f).into_iter().find(|t| string(t) == text)
}
/// How visible each word of the block that has `word` is.
fn seen(f: &Frame, word: &str) -> f32 {
    let of = |t: &&TextBlock| t.spans.iter().any(|s| s.text == word);
    let t = texts(f).into_iter().find(of).unwrap();
    t.spans.iter().find(|s| s.text == word).unwrap().opacity * t.opacity
}

#[test]
fn each_word_arrives_when_it_is_said() {
    let h = Highlight {
        beats: [-1, 400, 900, 2500].map(|ms| ms * MS).into(),
        ..highlight(Phrase, "Salve antes de fechar")
    };
    let ctx = with(h.clone(), |_| {});
    let at = |ctx: &SceneContext, t: f64| ctx.frame(FROM + secs(t), 1920, 1080, true);
    let words = ["Salve", "antes", "de", "fechar"];
    let on = |ctx: &SceneContext, t: f64| {
        let f = at(ctx, t);
        words.map(|w| seen(&f, w) > 0.5)
    };
    // The first one was there before, and comes with the panel.
    assert_eq!(on(&ctx, 0.14), [true, false, false, false]);
    assert_eq!(on(&ctx, 0.6), [true, true, false, false]);
    assert_eq!(on(&ctx, 1.2), [true, true, true, false]);
    assert_eq!(on(&ctx, 2.3), [true, true, true, false]);
    assert_eq!(on(&ctx, 2.8), [true; 4]);
    // What was cut from the recording is not waited for: the words come sooner.
    let cut = with(h.clone(), |p| {
        p.clips[0].cuts = vec![Cut::new(FROM + SEC, FROM + 2 * SEC, CutReason::Silence)];
    });
    assert!(!on(&cut, 1.3)[3] && on(&cut, 1.8)[3]);
    // On the timeline there is no recording to follow, and the times are from its start.
    let free = with(h.clone(), |p| {
        p.overlays[0].span = Span::timeline(FROM, FROM + 6 * SEC)
    });
    assert_eq!(on(&free, 0.6), [true, true, false, false]);
    // Times of other words are of no use: one after the other, all of them soon.
    let changed = with(
        Highlight {
            text: "Salve sempre".into(),
            beats: [3, 4, 5].map(|s| s * SEC).into(),
            ..h
        },
        |_| {},
    );
    assert!(seen(&at(&changed, 1.0), "sempre") > 0.9);
}

#[test]
fn whatever_the_times_everything_is_read_before_the_end() {
    let wild = [i64::MAX, i64::MIN, 0, 900 * SEC, 3, -5, 100 * SEC, 1];
    for look in [Phrase, List] {
        let text = if look == List {
            "a\nb\nc\nd\ne\nf\ng\nh"
        } else {
            "a b c d e f g h"
        };
        for full in [false, true] {
            let h = Highlight {
                full,
                beats: wild.into(),
                ..highlight(look, text)
            };
            let ctx = with(h, |_| {});
            let f = ctx.frame(FROM + secs(5.55), 1920, 1080, true);
            for w in ["a", "b", "c", "d", "e", "f", "g", "h"] {
                let t = texts(&f)
                    .into_iter()
                    .find(|t| t.spans.iter().any(|s| s.text == w));
                let t = t.unwrap_or_else(|| panic!("{w} {look:?}"));
                assert!(
                    t.opacity > 0.9
                        && t.spans
                            .iter()
                            .all(|s| s.opacity > 0.9 || s.text.trim().is_empty())
                );
            }
        }
    }
    // Out of order, and one right after the end: each word waits for the one before it, and none for what never comes.
    let on = |last: Us, t: f64| {
        let h = Highlight {
            beats: vec![2 * SEC, SEC, last],
            ..highlight(Phrase, "antes de fechar")
        };
        let f = with(h, |_| {}).frame(FROM + secs(t), 1920, 1080, true);
        ["antes", "de", "fechar"].map(|w| seen(&f, w) > 0.5)
    };
    assert_eq!(on(6500 * MS, 1.8), [false; 3]);
    assert_eq!(on(6500 * MS, 2.6), [true, true, false]);
    assert_eq!(on(6500 * MS, 5.55), [true; 3]);
    // Long after it, the times are of no use: it does not end with a part that nobody could read.
    assert_eq!(on(9 * SEC, 0.2), [false; 3]);
    assert_eq!(on(9 * SEC, 1.0), [true; 3]);
}

/// Whoever switched the movement off has all of it from the first instant to the last.
#[test]
fn one_that_does_not_move_is_whole_all_the_time() {
    let ctx = every_look(|p| {
        p.captions.enabled = false;
        p.keys.enabled = false;
        for o in &mut p.overlays {
            (o.enter.kind, o.exit.kind) = (AnimationKind::None, AnimationKind::None);
            if let OverlayKind::Highlight(h) = &mut o.kind {
                h.beats = (0..4).map(|i| i * SEC).collect();
            }
        }
    });
    for n in 0..10 {
        let written = |t: Us| {
            let f = ctx.frame(4 * SEC * n + t, 1920, 1080, true);
            let of = |t: &&TextBlock| {
                assert!(
                    t.opacity > 0.99 && t.spans.iter().all(|s| s.opacity > 0.99),
                    "{t:?}"
                );
                string(t)
            };
            texts(&f).iter().map(of).collect::<Vec<_>>()
        };
        let all = written(0);
        assert!(all.len() > 2, "{all:?}");
        for t in [SEC / 60, SEC, 4 * SEC - 1] {
            assert_eq!(written(t), all, "{n} at {t}");
        }
        // Nothing in it moves, and nothing of a list is done before the rest.
        let own = |t: Us| alone(&ctx.frame(4 * SEC * n + t, 1920, 1080, true)).layers;
        assert!(
            own(0).len() > 3 && own(0) == own(2 * SEC) && own(0) == own(4 * SEC - 1),
            "{n}"
        );
        if n % 5 == 3 {
            let f = ctx.frame(4 * SEC * n + SEC, 1920, 1080, true);
            for w in [
                "1",
                "2",
                "3",
                "Abra o painel",
                "Escolha a região",
                "Exporte o relatório",
            ] {
                let t = block(&f, w).unwrap_or_else(|| panic!("{w}: {all:?}"));
                assert_eq!(t.spans[0].color.a, 1.0, "{w}");
            }
        }
    }
}

/// Seen through as much as somebody asked for, whatever it is made of.
#[test]
fn the_opacity_is_of_all_of_it() {
    for full in [false, true] {
        let frame = |opacity: f32| {
            let h = Highlight {
                full,
                ..highlight(Phrase, "Salve *antes*")
            };
            let ctx = with(h, |p| p.overlays[0].opacity = opacity);
            ctx.frame(FROM + 3 * SEC, 1920, 1080, true)
        };
        let of = |f: &Frame| -> Vec<f32> {
            let one = |d: &Draw| match d {
                Draw::Text(t) => Some(t.opacity),
                Draw::Backdrop(b) => Some(b.opacity),
                Draw::Mesh(m) => Some(m.opacity),
                Draw::Shape(s) if s.shadow.is_some() => Some(s.opacity),
                _ => None,
            };
            f.layers.iter().filter_map(one).collect()
        };
        let (whole, half) = (of(&frame(1.0)), of(&frame(0.4)));
        let changed = whole.iter().zip(&half).filter(|(a, b)| a != b);
        let changed: Vec<_> = changed.map(|(a, b)| b / a).collect();
        // The small line, the words and the detail, and what is behind them.
        assert!(changed.len() >= 4, "{whole:?} {half:?}");
        assert!(changed.iter().all(|k| (k - 0.4).abs() < 0.01), "{changed:?}");
    }
}

#[test]
fn a_number_counts_to_exactly_what_was_written_without_moving_the_rest() {
    for text in [
        "R$ 1.200",
        "R$ 20 mil",
        "38%",
        "3,5x",
        "1.250.000",
        "+25%",
        "10 mil",
    ] {
        for full in [false, true] {
            let h = Highlight {
                full,
                ..highlight(Number, text)
            };
            let ctx = with(h, |_| {});
            let digits = |f: &Frame| {
                let t = texts(f).into_iter().filter(|t| t.font == ctx.project.brand.font);
                t.max_by(|a, b| a.size.total_cmp(&b.size)).cloned()
            };
            let end = digits(&ctx.frame(FROM + 3 * SEC, 1920, 1080, true)).unwrap();
            let first = text.split(' ').next().unwrap();
            assert!(string(&end).starts_with(first), "{} {text}", string(&end));
            let mut others = 0;
            for i in 0..90 {
                let Some(t) = digits(&ctx.frame(FROM + i * SEC / 60, 1920, 1080, true)) else {
                    assert!(i < 12, "{text} at {i}");
                    continue;
                };
                // What is still missing is there without being seen.
                let len = |t: &TextBlock| string(t).chars().filter(|c| c.is_ascii_digit()).count();
                assert_eq!(len(&t), len(&end), "{text} at {i}");
                // The currency is on one side of the number, and `%` on the other: neither goes with it.
                if let Some(n) = t
                    .spans
                    .iter()
                    .position(|s| s.color.a == 0.0 && !s.text.is_empty())
                {
                    let at = match text {
                        "R$ 1.200" => t.spans.len() - 1,
                        "R$ 20 mil" => 1,
                        _ => 0,
                    };
                    assert_eq!(n, at, "{text} at {i}");
                }
                // And with the same width all the way: the last jump is around its middle.
                let (a, b) = (letters(&t), letters(&end));
                if t.scale < 0.1 {
                    continue;
                }
                let wide = |r: Rect, t: &TextBlock| r.w / t.size / t.scale;
                assert!(
                    (wide(a, &t) - wide(b, &end)).abs() < 1e-3,
                    "{text} at {i}: {a:?} {b:?}"
                );
                let there = (a.center().x - b.center().x).abs() < 0.5;
                assert!(there || i < 40, "{text} at {i}: {a:?} {b:?}");
                others += usize::from(string(&t) != string(&end));
            }
            assert_eq!(others > 5, text != "3,5x", "{text}: {others}");
        }
    }
    // One that is not a number is only written.
    let ctx = with(highlight(Number, "Grátis"), |_| {});
    assert!(block(&ctx.frame(FROM + SEC, 1920, 1080, true), "Grátis").is_some());
}

#[test]
fn a_panel_keeps_clear_of_the_camera_the_captions_and_the_pointer() {
    for (aspect, w, h) in SIZES {
        for corner in [Corner::BottomRight, Corner::TopLeft, Corner::BottomLeft] {
            for look in [Phrase, List] {
                let ctx = with(highlight(look, "Salve antes\nde fechar\na planilha"), |p| {
                    p.canvas.aspect = aspect;
                    p.camera.layout = CameraLayout::Corner { corner };
                    p.captions.enabled = true;
                });
                let during = TimeRange::new(FROM, FROM + 6 * SEC);
                let cv = Size::new(w, h);
                let mut before = None;
                for i in 4..20 {
                    let t = FROM + i * 280 * MS;
                    let r = panel(&ctx.frame(t, w, h, true)).unwrap();
                    assert!(inside(cv.rect(), r, -0.01 * cv.s), "{r:?} {aspect:?}");
                    let bubble = ctx.bubble_over(during, &cv).unwrap();
                    assert!(intersect(r, bubble).is_none(), "{aspect:?} {corner:?} {look:?}");
                    for c in captions::areas(&ctx, during, &cv, 99) {
                        assert!(intersect(r, c).is_none(), "{aspect:?} {corner:?} {look:?}");
                    }
                    // It arrives and stays.
                    if let Some(b) = before.replace(r) {
                        assert!(r.center().dist(b.center()) < 1.0 || i < 6, "{b:?} {r:?}");
                    }
                }
            }
        }
    }
    // Beside the camera there is something to look at already, so the other side comes first.
    for (corner, right) in [(Corner::BottomRight, false), (Corner::TopLeft, true)] {
        let ctx = with(highlight(Phrase, "Salve antes"), |p| {
            p.camera.layout = CameraLayout::Corner { corner }
        });
        let r = panel(&quiet(ctx).frame(FROM + 2 * SEC, 1920, 1080, true)).unwrap();
        assert_eq!(r.center().x > 960.0, right, "{r:?}");
    }
    // The pointer goes to the side where the panel would be: it changes to the other.
    let rest = |x: f32| {
        let ctx = with(highlight(Phrase, "Salve antes"), |p| p.camera.enabled = false);
        let mut tele = (*crate::demo::telemetry()[RECORDED]).clone();
        tele.cursor.iter_mut().for_each(|c| (c.x, c.y) = (x, 0.4));
        let tele = HashMap::from([(RECORDED.to_string(), Arc::new(tele))]);
        let ctx = SceneContext::new(ctx.project, &tele);
        let r = panel(&ctx.frame(FROM + 2 * SEC, 1920, 1080, true)).unwrap();
        r.center().x / 1920.0
    };
    assert!(rest(0.95) < 0.5 && rest(0.05) > 0.5);
}

#[test]
fn a_panel_goes_where_the_recording_is_not_when_there_is_room() {
    let place = |aspect, (w, h), look| {
        let ctx = quiet(with(highlight(look, "30 minutos\n2 minutos"), |p| {
            p.canvas.aspect = aspect;
            p.camera.enabled = false;
        }));
        let cv = Size::new(w, h);
        let r = panel(&ctx.frame(FROM + 2 * SEC, w, h, true)).unwrap();
        let screen = ctx
            .recording_over(TimeRange::new(FROM, FROM + 6 * SEC), &cv)
            .unwrap();
        (r, screen)
    };
    // A phone has room above the recording and below it, clear of its own buttons.
    let (top, bottom) = captions::margins(&Size::new(1080, 1920));
    for look in [Phrase, Compare, List] {
        let (r, screen) = place(Aspect::Vertical, (1080, 1920), look);
        assert!(intersect(r, screen).is_none(), "{look:?} {r:?} {screen:?}");
        assert!(
            r.y > top * 1920.0 - 1.0 && r.bottom() < (1.0 - bottom) * 1920.0 + 1.0,
            "{look:?} {r:?}"
        );
    }
    // In a wide video there is none, and it stays at the usual height.
    let (r, screen) = place(Aspect::Wide, (1920, 1080), Phrase);
    assert!(intersect(r, screen).is_some() && r.y > 0.2 * 1080.0, "{r:?}");
}

/// Badges, names, and what somebody placed: they were there first.
#[test]
fn a_panel_keeps_clear_of_everything_else_on_the_picture() {
    let during = TimeRange::new(FROM, FROM + 6 * SEC);
    for (aspect, w, h) in SIZES {
        let cv = Size::new(w, h);
        let alone = |f: &dyn Fn(&mut Project)| {
            with(highlight(Phrase, "Salve antes de fechar"), |p| {
                p.canvas.aspect = aspect;
                p.camera.enabled = false;
                f(p);
            })
        };
        let place = |ctx: &SceneContext| ctx.frame(FROM + 2 * SEC, w, h, true).panels[0].rect;
        // Something of each kind in the very place where the panel would be.
        let free = place(&quiet(alone(&|_| {})));
        let at = Rect::new(
            free.x / w as f32,
            free.y / h as f32,
            free.w / w as f32,
            free.h / h as f32,
        );
        let image = OverlayKind::Image {
            rect: at,
            path: "x.png".into(),
            radius: 0.0,
        };
        let callout = OverlayKind::Callout {
            at: Vec2::ZERO,
            label_at: at.center(),
            text: "Aqui".into(),
        };
        for kind in [image, callout] {
            let ctx = quiet(alone(&|p| {
                p.overlays.push(Overlay {
                    span: Span::timeline(FROM + SEC, FROM + 4 * SEC),
                    space: Space::Canvas,
                    kind: kind.clone(),
                    ..Overlay::default()
                })
            }));
            let (r, there) = (place(&ctx), ctx.placed(during, &cv)[0]);
            assert!(intersect(r, there).is_none(), "{aspect:?} {r:?} {there:?}");
        }
        for right in [false, true] {
            let ctx = quiet(alone(&|p| {
                p.overlays.push(Overlay {
                    span: Span::timeline(FROM + SEC, FROM + 4 * SEC),
                    kind: OverlayKind::LowerThird {
                        title: "Nome de quem fala".into(),
                        subtitle: "O que essa pessoa faz".into(),
                        right,
                    },
                    ..Overlay::default()
                })
            }));
            let (r, there) = (place(&ctx), lower_thirds(&ctx, during, &cv)[0]);
            assert!(intersect(r, there).is_none(), "{aspect:?} {r:?} {there:?}");
        }
        for position in [
            CaptionPosition::Top,
            CaptionPosition::Middle,
            CaptionPosition::Bottom,
        ] {
            let ctx = pressed(alone(&|p| {
                p.keys.enabled = true;
                p.keys.position = position;
            }));
            let (r, there) = (place(&ctx), keys::areas(&ctx, during, &cv));
            assert_eq!(there.len(), 1);
            assert!(
                intersect(r, there[0]).is_none(),
                "{aspect:?} {position:?} {r:?} {there:?}"
            );
        }
    }
}

/// What the editor makes over the recording is there to be seen, wherever the zoom takes it.
#[test]
fn a_panel_keeps_clear_of_what_is_pointed_at_on_the_recording() {
    let during = TimeRange::new(FROM, FROM + 6 * SEC);
    for (aspect, w, h) in SIZES {
        let cv = Size::new(w, h);
        let pointing = |kind: Option<OverlayKind>, zoom: bool| {
            quiet(with(highlight(Phrase, "Salve antes"), |p| {
                p.canvas.aspect = aspect;
                p.camera.enabled = false;
                if zoom {
                    p.zooms.push(Zoom {
                        span: Span::timeline(FROM - SEC, FROM + 7 * SEC),
                        scale: 1.6,
                        focus: ZoomFocus::Fixed {
                            at: Vec2::new(0.7, 0.3),
                        },
                        ..Zoom::default()
                    });
                }
                p.overlays.extend(kind.map(|kind| Overlay {
                    span: Span::timeline(FROM + SEC, FROM + 5 * SEC),
                    space: Space::Screen,
                    kind,
                    ..Overlay::default()
                }));
            }))
        };
        let place = |ctx: &SceneContext| ctx.frame(FROM + 3 * SEC, w, h, true).panels[0].rect;
        for zoom in [false, true] {
            let ctx = pointing(None, zoom);
            let free = place(&ctx);
            // Where the middle of the panel would be on the recording, and somewhat around it.
            let t = FROM + 3 * SEC;
            let full = ctx.view(ctx.segment_at(t).unwrap(), t, &cv).unwrap().full;
            let c = free.center();
            let mid = Vec2::new((c.x - full.x) / full.w, (c.y - full.y) / full.h);
            if !(0.05..0.95).contains(&mid.x) || !(0.05..0.95).contains(&mid.y) {
                // It is not over the recording: nothing there to be covered.
                continue;
            }
            let near = Rect::from_center(mid, 0.06, 0.06);
            let (a, b) = (Vec2::new(near.x, near.y), Vec2::new(near.right(), near.bottom()));
            let image = |rect| OverlayKind::Image {
                rect,
                path: "x.png".into(),
                radius: 0.0,
            };
            let kinds = [
                image(near),
                OverlayKind::Callout {
                    at: Vec2::new(0.5, 0.98),
                    label_at: mid,
                    text: "Clique aqui".into(),
                },
                OverlayKind::Callout {
                    at: mid,
                    label_at: Vec2::new(0.5, 0.98),
                    text: "Clique aqui".into(),
                },
                OverlayKind::Outline {
                    rect: near,
                    color: None,
                    width: 0.006,
                    ellipse: true,
                },
                OverlayKind::Spotlight { rect: near, dim: 0.6 },
                OverlayKind::Arrow {
                    from: a,
                    to: b,
                    color: None,
                    width: 0.006,
                },
                OverlayKind::Step { at: mid, number: 1 },
            ];
            for kind in kinds {
                let name = format!("{kind:?}");
                let ctx = pointing(Some(kind), zoom);
                let (r, pins) = (place(&ctx), ctx.pinned(&ctx.pins(during), t, &cv));
                assert!(!pins.is_empty(), "{name}");
                let before = ctx.pinned(&ctx.pins(during), FROM + SEC / 2, &cv);
                assert!(before.is_empty(), "{name} was not there yet");
                for there in pins {
                    assert!(
                        intersect(r, there).is_none(),
                        "{aspect:?} {zoom} {name}: {r:?} {there:?}"
                    );
                }
                // Before it comes and after it goes, the panel is where it will be when it is there.
                for t in [FROM + 700 * MS, FROM + 5500 * MS] {
                    let same = ctx.frame(t, w, h, true).panels[0].rect;
                    assert!(same.center().dist(r.center()) < 0.01, "{name}");
                }
            }
        }
    }
}

/// Two at once are read both, whichever came first to the video.
#[test]
fn a_panel_keeps_clear_of_another_panel() {
    for (aspect, w, h) in SIZES {
        for (at, full) in [(None, false), (Some(Vec2::new(0.3, 0.3)), false), (None, true)] {
            let ctx = quiet(with(highlight(Phrase, "Salve antes de fechar"), |p| {
                p.canvas.aspect = aspect;
                p.camera.enabled = false;
                if let OverlayKind::Highlight(h) = &mut p.overlays[0].kind {
                    (h.at, h.full) = (at, full);
                }
                let h = highlight(Number, "38%");
                p.overlays.push(overlay(h, FROM + 4 * SEC, 6 * SEC));
            }));
            let panels = |t: Us| ctx.frame(FROM + t, w, h, true).panels;
            let both = panels(5 * SEC);
            assert_eq!(both.len(), 2 - usize::from(full));
            if full {
                // It is over everything: the panel has the place that it has without it.
                let own = quiet(with(highlight(Number, "38%"), |p| {
                    p.canvas.aspect = aspect;
                    p.camera.enabled = false;
                    p.overlays[0].span = Span::take_point(RECORDED, FROM + 4 * SEC, 6 * SEC);
                }));
                assert_eq!(both[0].rect, own.frame(FROM + 5 * SEC, w, h, true).panels[0].rect);
            }
            if !full {
                let (a, b) = (both[0].rect, both[1].rect);
                assert!(intersect(a, b).is_none(), "{aspect:?} {at:?} {a:?} {b:?}");
                assert_eq!(panels(2 * SEC)[0].rect, a, "the first one goes nowhere");
            }
            // And it stays where it is when it is alone.
            let last = both.last().unwrap().rect;
            assert!(
                panels(8 * SEC)[0].rect.center().dist(last.center()) < 0.01,
                "{aspect:?}"
            );
        }
    }
}

/// The camera that goes to the opposite corner is in two places, not in all that is between them.
#[test]
fn a_panel_keeps_clear_of_each_place_of_the_camera() {
    let corners = [
        (Corner::BottomRight, Corner::TopLeft),
        (Corner::TopRight, Corner::BottomLeft),
        (Corner::BottomLeft, Corner::BottomRight),
    ];
    let during = TimeRange::new(FROM, FROM + 6 * SEC);
    for (aspect, w, h) in SIZES {
        for (a, b) in corners {
            for text in ["Salve antes de fechar", "38%"] {
                let look = if text == "38%" { Number } else { Phrase };
                let ctx = quiet(with(highlight(look, text), |p| {
                    p.canvas.aspect = aspect;
                    p.camera.layout = CameraLayout::Corner { corner: a };
                    p.camera_spans = vec![CameraSpan {
                        id: "other".into(),
                        span: Span::timeline(FROM + 3 * SEC, FROM + 9 * SEC),
                        layout: CameraLayout::Corner { corner: b },
                        origin: Origin::Manual,
                    }];
                }));
                let cv = Size::new(w, h);
                let bubbles = ctx.bubbles(during, &cv);
                assert_eq!(bubbles.len(), 2, "{aspect:?} {a:?} {b:?}");
                let r = ctx.frame(FROM + 5 * SEC, w, h, true).panels[0].rect;
                for there in bubbles {
                    assert!(
                        intersect(r, there).is_none(),
                        "{aspect:?} {a:?} {b:?}: {r:?} {there:?}"
                    );
                }
            }
        }
    }
}

/// Whoever liked where it is in the window has it there in the file.
#[test]
fn a_panel_is_in_the_same_place_at_every_size_of_the_picture() {
    for (aspect, w, h) in SIZES {
        for (look, text, size) in [
            (Phrase, "Faz o *alarme*", 1.0),
            (Number, "R$ 1.200 por mês", 0.5),
            (List, "Proteína\nFibra\nGordura boa", 1.0),
            // With nothing but its text.
            (Compare, "30 dias\n2 dias", 1.0),
        ] {
            for position in [CaptionPosition::Top, CaptionPosition::Bottom] {
                let hl = match look {
                    Compare => Highlight {
                        look,
                        text: text.into(),
                        ..Highlight::default()
                    },
                    _ => Highlight {
                        size,
                        ..highlight(look, text)
                    },
                };
                let ctx = with(hl, |p| {
                    p.canvas.aspect = aspect;
                    p.captions.enabled = true;
                    p.captions.position = position;
                });
                let of = |w: u32, h: u32| {
                    let f = ctx.frame(FROM + 3 * SEC, w, h, true);
                    let p = &f.panels[0];
                    let c = p.rect.center();
                    (
                        Vec2::new(c.x / w as f32, c.y / h as f32),
                        p.size,
                        p.rect.w / w as f32,
                    )
                };
                let whole = of(w, h);
                for tall in (200..h).step_by(37).chain([2 * h]) {
                    let wide = (tall as f64 * w as f64 / h as f64).round() as u32;
                    let small = of(wide, tall);
                    assert!(
                        small.0.dist(whole.0) < 1e-4
                            && small.1 == whole.1
                            && (small.2 - whole.2).abs() < 0.02,
                        "{aspect:?} {text} {position:?} {tall}: {small:?} {whole:?}"
                    );
                }
            }
        }
    }
}

/// Whoever moves one that was made smaller to have a place has it as it was, and one made smaller by hand is written in
/// the same lines.
#[test]
fn a_panel_that_is_moved_stays_as_it_is() {
    let mut smaller = 0;
    for (aspect, w, h) in SIZES {
        for (look, text) in [
            (Phrase, "Uma frase para *não esquecer* nunca mais na vida"),
            (Number, "68%"),
            (
                List,
                "Abra o painel de filtros\nEscolha a região\nExporte o relatório\nMande para o time",
            ),
        ] {
            let see = |at: Option<Vec2>, size: f32| {
                let hl = Highlight {
                    at,
                    size,
                    ..highlight(look, text)
                };
                let ctx = with(hl, |p| {
                    p.canvas.aspect = aspect;
                    p.captions.enabled = true;
                    p.camera.size = 0.4;
                });
                let f = ctx.frame(FROM + 5 * SEC, w, h, true);
                let lines: Vec<_> = texts(&alone(&f)).into_iter().map(string).collect();
                (f.panels[0].clone(), lines)
            };
            let (found, lines) = see(None, 1.0);
            smaller += usize::from(found.size < 1.0);
            let c = found.rect.center();
            let at = Some(Vec2::new(c.x / w as f32, c.y / h as f32));
            let (moved, same) = see(at, found.size);
            let by = (moved.rect.w - found.rect.w).abs() / found.rect.w;
            assert!(
                by < 0.01 && same == lines,
                "{aspect:?} {look:?}: {found:?} {moved:?}"
            );
            let (half, same) = see(at, 0.5);
            let by = (half.rect.w / found.rect.w - 0.5 / found.size).abs();
            assert!(
                by < 0.02 && same == lines,
                "{aspect:?} {look:?}: {found:?} {half:?}"
            );
            // One size chosen by hand is that size, wherever there is a place for it.
            assert_eq!(see(None, 0.9).0.size, 0.9);
        }
    }
    assert!(smaller > 1, "{smaller}");
}

/// The size is of a panel: over the whole picture there is nothing to choose it with.
#[test]
fn over_the_whole_picture_the_letters_have_one_size() {
    let of = |size: f32| {
        let h = Highlight {
            full: true,
            size,
            ..highlight(Phrase, "Salve antes")
        };
        alone(&with(h, |_| {}).frame(FROM + 3 * SEC, 1920, 1080, true))
    };
    assert!(of(0.5) == of(1.0) && of(2.0) == of(1.0));
}

#[test]
fn the_face_that_fills_the_video_is_not_covered() {
    for (aspect, w, h) in SIZES {
        let ctx = with(highlight(Phrase, "Salve antes de fechar a planilha"), |p| {
            p.canvas.aspect = aspect;
            p.camera.layout = CameraLayout::Full;
            p.captions.enabled = true;
            let at = Rect::from_center(Vec2::new(0.5, 0.42), 0.16, 0.3);
            p.takes[0].faces = Some(vec![FaceAt { t: 0, at }]);
        });
        let cv = Size::new(w, h);
        let r = panel(&ctx.frame(FROM + 2 * SEC, w, h, true)).unwrap();
        let face = ctx.face_on(FROM + 2 * SEC, &cv).unwrap();
        let over = intersect(r, face).map_or(0.0, |i| i.w * i.h / (face.w * face.h));
        assert!(over < 0.15, "{over} {aspect:?} {r:?} {face:?}");
        // What is under the camera is not there to be kept clear.
        let during = TimeRange::new(FROM, FROM + 6 * SEC);
        assert_eq!(ctx.recording_over(during, &cv), None);
    }
    // A camera that shows people as a mirror does has the face on the other side.
    let face = |mirror: bool| {
        let ctx = with(highlight(Phrase, "Salve antes"), |p| {
            p.camera.layout = CameraLayout::Full;
            (p.camera.mirror, p.camera.center_face) = (mirror, false);
            let at = Rect::from_center(Vec2::new(0.3, 0.42), 0.16, 0.3);
            p.takes[0].faces = Some(vec![FaceAt { t: 0, at }]);
        });
        ctx.face_on(FROM + 2 * SEC, &Size::new(1920, 1080)).unwrap()
    };
    let (seen, turned) = (face(false).center().x, face(true).center().x);
    assert!(
        seen < 800.0 && (seen + turned - 1920.0).abs() < 1.0,
        "{seen} {turned}"
    );
}

#[test]
fn a_place_and_a_size_chosen_by_hand_are_obeyed() {
    let seen = |at: Option<Vec2>, size: f32, text: &str| {
        let h = Highlight {
            at,
            size,
            ..highlight(Phrase, text)
        };
        let f = with(h, |_| {}).frame(FROM + 2 * SEC, 1920, 1080, true);
        let r = panel(&f).unwrap();
        // What whoever moves it is told is what is drawn.
        assert_eq!(f.panels.len(), 1);
        let told = f.panels[0].rect;
        assert!(
            told.center().dist(r.center()) < 1.0 && (told.w - r.w).abs() < r.w * 0.01,
            "{told:?} {r:?}"
        );
        r
    };
    let at = Vec2::new(0.7, 0.62);
    let (short, long) = (
        "Salve antes de fechar",
        "Salve antes de fechar e confira se a cópia abriu",
    );
    for (size, text) in [(1.0, short), (1.5, short), (0.6, short), (1.0, long)] {
        let r = seen(Some(at), size, text);
        assert!(
            r.center().dist(Vec2::new(0.7 * 1920.0, 0.62 * 1080.0)) < 1.0,
            "{r:?}"
        );
    }
    let area = |r: Rect| r.w * r.h;
    let (small, usual, large) = (
        seen(None, 0.6, short),
        seen(None, 1.0, short),
        seen(None, 1.5, short),
    );
    assert!(
        area(small) < area(usual) * 0.5 && area(large) > area(usual) * 1.8,
        "{small:?} {usual:?} {large:?}"
    );
    // One that takes the whole picture has no panel to move.
    let h = Highlight {
        full: true,
        ..highlight(Phrase, short)
    };
    assert!(with(h, |_| {})
        .frame(FROM + 2 * SEC, 1920, 1080, true)
        .panels
        .is_empty());
}

/// Where the letters of a block really are, by the measures of the font.
fn letters(t: &TextBlock) -> Rect {
    let mut ty = super::text::Type::new(t.font, t.spans[0].weight, t.size);
    ty.tabular = t.tabular;
    let all = string(t);
    let w = all.split('\n').map(|l| ty.width(l)).fold(0.0, f32::max);
    let h = all.split('\n').count() as f32 * t.size * t.line_height;
    let x = match t.align {
        Align::Left => t.rect.x + w / 2.0,
        Align::Center => t.rect.center().x,
        Align::Right => t.rect.right() - w / 2.0,
    };
    Rect::from_center(Vec2::new(x, t.rect.center().y), w * t.scale, h * t.scale)
}
/// The highlight alone, back to front: what is drawn from its panel, or from the picture out of focus, on.
fn alone(f: &Frame) -> Frame {
    let whole = Rect::new(0.0, 0.0, f.width as f32, f.height as f32);
    let begins = |d: &Draw| match d {
        Draw::Backdrop(b) => b.rect == whole,
        Draw::Shape(s) => s.shadow.is_some() && s.stroke.is_some_and(|s| s.1.a < 0.2),
        _ => false,
    };
    let from = f.layers.iter().position(begins).unwrap_or(f.layers.len());
    Frame {
        layers: f.layers[from..].to_vec(),
        ..Frame::default()
    }
}
/// The large number of the frame, which is what counts.
fn value(f: &Frame) -> Option<TextBlock> {
    let own = alone(f);
    let numbers = texts(&own).into_iter().filter(|t| t.tabular);
    numbers.max_by(|a, b| a.rect.x.total_cmp(&b.rect.x)).cloned()
}

#[test]
fn every_look_fits_every_shape_whatever_was_written() {
    let long = "Antes de compartilhar o relatório confira se todas as colunas têm o formato certo \
        e se nenhuma linha ficou de fora do filtro que você acabou de montar";
    let rows = [long; 9].join("\n");
    let written = [
        (Phrase, long),
        (Phrase, "Inconstitucionalissimamenteinconstitucionalissimamente"),
        (
            Number,
            "R$ 1.250.000.000,00 por colaborador em cada unidade da empresa",
        ),
        (
            Number,
            "38% de todas as pessoas que responderam à pesquisa do ano passado",
        ),
        (List, rows.as_str()),
        (List, "Um só"),
        (
            Compare,
            "planilha manual cheia de erros\npainel automático atualizado",
        ),
        (Compare, "só uma linha"),
        (Compare, "8 horas\n5 min"),
    ];
    for (aspect, w, h) in SIZES {
        for (look, text) in written {
            for (full, detail) in [(false, ""), (true, ""), (false, long), (true, long)] {
                let hl = Highlight {
                    full,
                    detail: detail.into(),
                    ..highlight(look, text)
                };
                let ctx = with(hl, |p| p.canvas.aspect = aspect);
                for t in [0.4, 1.3, 4.0] {
                    let f = ctx.frame(FROM + secs(t), w, h, true);
                    let room = if full {
                        Rect::new(0.0, 0.0, w as f32, h as f32)
                    } else {
                        panel(&f).unwrap()
                    };
                    let mut n = 0;
                    for b in texts(&f) {
                        let r = letters(b);
                        assert!(
                            inside(room, r, 1.0),
                            "{r:?} out of {room:?}: {b:?} {aspect:?} at {t}"
                        );
                        n += 1;
                    }
                    assert!(n > 0 || t < 1.0);
                }
            }
        }
    }
}

#[test]
fn over_the_whole_picture_captions_are_still_read() {
    let layouts = [
        CameraLayout::Corner {
            corner: Corner::BottomRight,
        },
        CameraLayout::Split { camera_first: false },
        CameraLayout::Split { camera_first: true },
    ];
    let positions = [
        CaptionPosition::Bottom,
        CaptionPosition::Middle,
        CaptionPosition::Top,
    ];
    let long = ["Confira a planilha antes de mandar"; 8].join("\n");
    let all = SIZES.iter().flat_map(|s| layouts.map(|l| (*s, l)));
    let all = all.flat_map(|(s, l)| positions.map(|p| (s, l, p)));
    for ((aspect, w, h), layout, position) in all {
        for (look, text) in [
            (Phrase, "Salve antes\nde fechar\na planilha"),
            (Number, "38%"),
            (Number, "R$ 1.200 por mês"),
            (List, long.as_str()),
            (Compare, "R$ 800\nR$ 6.000"),
        ] {
            let ctx = with(
                Highlight {
                    full: true,
                    ..highlight(look, text)
                },
                |p| {
                    p.canvas.aspect = aspect;
                    p.captions.enabled = true;
                    p.captions.position = position;
                    p.camera.layout = layout;
                },
            );
            let cv = Size::new(w, h);
            let mut read = 0;
            for i in 2..11 {
                let f = ctx.frame(FROM + i * 500 * MS, w, h, true);
                let Draw::Backdrop(b) = f
                    .layers
                    .iter()
                    .find(|d| matches!(d, Draw::Backdrop(b) if b.rect == cv.rect()))
                    .unwrap()
                else {
                    unreachable!()
                };
                assert_eq!(b.opacity, 1.0);
                let at = f
                    .layers
                    .iter()
                    .position(|d| matches!(d, Draw::Backdrop(b) if b.rect == cv.rect()));
                let over = Frame {
                    layers: f.layers[at.unwrap()..].to_vec(),
                    ..f.clone()
                };
                let all: Vec<Rect> = texts(&over).into_iter().map(letters).collect();
                let caption = captions::areas(
                    &ctx,
                    TimeRange::new(FROM + i * 500 * MS, FROM + i * 500 * MS + 1),
                    &cv,
                    1,
                );
                let Some(c) = caption.first() else { continue };
                read += 1;
                let hit = all
                    .iter()
                    .filter(|r| !inside(*c, **r, 2.0) && intersect(**r, *c).is_some());
                assert_eq!(
                    hit.count(),
                    0,
                    "{aspect:?} {layout:?} {position:?} {look:?} {all:?} {c:?}"
                );
            }
            assert!(read > 3);
        }
    }
}

/// The badges of the keys are over it too, and there is no camera under it for them to step aside of.
#[test]
fn over_the_whole_picture_the_keys_are_still_read() {
    let during = TimeRange::new(FROM, FROM + 6 * SEC);
    for (aspect, w, h) in SIZES {
        for position in [CaptionPosition::Top, CaptionPosition::Bottom] {
            let keys = |full: bool, camera: bool| {
                // As much as fits, and large keys.
                let h = Highlight {
                    full,
                    ..highlight(
                        List,
                        &["Confira a planilha antes de mandar para alguém"; 8].join("\n"),
                    )
                };
                pressed(with(h, |p| {
                    p.canvas.aspect = aspect;
                    p.keys.enabled = true;
                    (p.keys.position, p.keys.size) = (position, 2.0);
                    p.camera.enabled = camera;
                    p.camera.size = 0.4;
                    p.camera.layout = CameraLayout::Corner {
                        corner: Corner::BottomRight,
                    };
                }))
            };
            let cv = Size::new(w, h);
            let ctx = keys(true, true);
            let badge = keys::areas(&ctx, during, &cv)[0];
            assert_eq!(badge, keys::areas(&keys(true, false), during, &cv)[0]);
            let f = ctx.frame(FROM + 3 * SEC, w, h, true);
            let under = |d: &Draw| matches!(d, Draw::Backdrop(b) if b.rect == cv.rect());
            let over = f.layers.iter().position(under).unwrap();
            let over = Frame {
                layers: f.layers[over..].to_vec(),
                ..Frame::default()
            };
            assert!(block(&over, "K").is_some());
            for t in texts(&over) {
                let r = letters(t);
                assert!(
                    inside(badge, r, 2.0) || intersect(badge, r).is_none(),
                    "{aspect:?} {position:?} {t:?} {badge:?}"
                );
            }
        }
    }
}

#[test]
fn a_list_ticks_what_is_done_and_a_comparison_goes_from_one_value_to_the_other() {
    let h = Highlight {
        beats: vec![0, 2 * SEC, 4 * SEC],
        ..highlight(List, "Abra\nEscolha\nExporte")
    };
    let ctx = with(h, |_| {});
    let white = |t: f64, w: &str| {
        let f = ctx.frame(FROM + secs(t), 1920, 1080, true);
        let a = block(&f, w).map_or(0.0, |t| t.spans[0].color.a * t.opacity);
        a
    };
    assert!(white(1.0, "Abra") > 0.95 && white(1.0, "Escolha") == 0.0);
    assert!(
        white(3.0, "Abra") < 0.7 && white(3.0, "Escolha") > 0.95,
        "done: {}",
        white(3.0, "Abra")
    );
    assert!(white(5.0, "Escolha") < 0.7 && white(5.0, "Exporte") > 0.95);
    // Said one right after the other they are only a list.
    let quick = Highlight {
        beats: vec![0, SEC / 2, SEC],
        ..highlight(List, "Abra\nEscolha\nExporte")
    };
    let ctx = with(quick, |_| {});
    let f = ctx.frame(FROM + 3 * SEC, 1920, 1080, true);
    assert!(["Abra", "Escolha", "Exporte"]
        .iter()
        .all(|w| block(&f, w).unwrap().spans[0].color.a > 0.99));

    // What was told before the list came is done as soon as the next one is told, and where nothing comes nothing is.
    let ticked = |beats: Vec<Us>, still: bool| {
        let h = Highlight {
            beats,
            ..highlight(List, "Abra\nEscolha\nExporte")
        };
        let ctx = with(h, |p| {
            if still {
                p.overlays[0].enter.kind = AnimationKind::None;
            }
        });
        let f = ctx.frame(FROM + 3 * SEC, 1920, 1080, true);
        ["1", "2", "3"].map(|n| block(&f, n).is_none())
    };
    assert_eq!(ticked(vec![-SEC, -SEC / 2, SEC / 2], false), [true, true, false]);
    assert_eq!(ticked(vec![0, 2 * SEC, 4 * SEC], true), [false; 3]);

    // More than can be read at once, and the rest is left out.
    let many: Vec<String> = (1..=12).map(|i| format!("linha {i}")).collect();
    let f = with(highlight(List, &many.join("\n")), |_| {}).frame(FROM + 5 * SEC, 1920, 1080, true);
    let there = many.iter().filter(|l| block(&f, l).is_some());
    assert_eq!(there.count(), 8);

    let ctx = with(
        Highlight {
            beats: vec![0, 2 * SEC],
            ..highlight(Compare, "30 minutos\n2 minutos")
        },
        |_| {},
    );
    let mut values = vec![];
    for i in 0..120 {
        let f = ctx.frame(FROM + 2 * SEC + i * SEC / 60, 1920, 1080, true);
        for t in texts(&f) {
            let s = string(t);
            let Some(n) = s.strip_suffix(" minutos") else {
                continue;
            };
            if s != "30 minutos" || t.spans.len() > 1 {
                values.push(n.trim().parse::<i32>().unwrap());
            }
        }
    }
    // It begins where both have as many digits: with those of 30 there would be no room for them.
    assert!(values.windows(2).all(|w| w[1] <= w[0]), "{values:?}");
    assert!(
        values[0] > 7 && values.last() == Some(&2) && values.len() > 60,
        "{values:?}"
    );
}

/// Whatever it passes through, it is written in the lines and in the room of the value it ends in.
#[test]
fn a_comparison_that_counts_takes_the_room_of_its_value() {
    let pairs = [
        "30 dias\n2 dias",
        "1.200 erros\n15 erros",
        "R$ 12.000\nR$ 900",
        "R$ 900\nR$ 12.000",
        "410\n150",
        "35/19\n30/11",
        "70\n118",
        "500\n50",
        "64%\n0%",
        "5,80\n5,62",
        "2 mil seguidores no perfil da loja\n50 mil seguidores no perfil da loja",
    ];
    for (aspect, w, h) in SIZES {
        for text in pairs {
            for full in [false, true] {
                let hl = Highlight {
                    full,
                    beats: vec![0, 2 * SEC],
                    ..highlight(Compare, text)
                };
                let ctx = with(hl, |p| p.canvas.aspect = aspect);
                let at = |i: i64| value(&ctx.frame(FROM + 2 * SEC + i * SEC / 60, w, h, true)).unwrap();
                let end = at(180);
                let is = text.split_once('\n').unwrap().1;
                let plain = |t: &TextBlock| string(t).replace(['\n', '\u{a0}'], " ");
                assert_eq!(plain(&end), is);
                let mut ways = std::collections::BTreeSet::new();
                for i in 16..180 {
                    let t = at(i);
                    // Over the whole picture all of it grows.
                    let of = |t: &TextBlock| {
                        let room = (t.rect.w / t.size * 1e3).round();
                        (string(t).matches('\n').count(), room, t.align)
                    };
                    assert_eq!(of(&t), of(&end), "{text} {aspect:?} at {i}");
                    let wide = |t: &TextBlock| letters(t).w / t.size / t.scale;
                    assert!((wide(&t) - wide(&end)).abs() < 1e-3, "{text} at {i}");
                    assert!(letters(&end).w <= end.rect.w + 0.1, "{text}: {:?}", end.rect);
                    ways.insert(plain(&t));
                }
                assert!(ways.len() > 2 || text.ends_with("5,62"), "{ways:?}");
            }
        }
    }
}

/// However short it is made, or however late the times are, what is read last is the value and not one on the way to it.
#[test]
fn a_value_is_there_to_be_read_before_it_leaves() {
    let ends = [
        (Number, "R$ 1.200", 1),
        (Number, "38%", 1),
        (Compare, "30 dias\n2 dias", 2),
    ];
    for (look, text, n) in ends {
        for full in [false, true] {
            for len in [1500, 2000, 2800, 4000, 7000] {
                for late in [0, 700, 1500, 2500, 60_000] {
                    let beats = (0..n).map(|i| (late + 400 * i) * MS).collect();
                    let h = Highlight {
                        full,
                        beats,
                        ..highlight(look, text)
                    };
                    let ctx = with(h, |p| p.overlays[0].span = Span::timeline(FROM, FROM + len * MS));
                    let is = text.split('\n').next_back().unwrap();
                    let read = (0..len * 60 / 1000).filter(|i| {
                        let f = ctx.frame(FROM + i * SEC / 60, 1920, 1080, true);
                        value(&f).is_some_and(|t| {
                            let all = t
                                .spans
                                .iter()
                                .all(|s| s.color.a > 0.99 || s.text.trim().is_empty());
                            all && t.opacity > 0.95 && string(&t).replace('\u{a0}', " ") == is
                        })
                    });
                    let read = read.count();
                    assert!(read >= 30, "{text} {full} {len} {late}: {read}");
                }
            }
        }
    }
    // With time for it, a comparison is read for more than a second.
    let h = Highlight {
        beats: vec![0, SEC],
        ..highlight(Compare, "410\n150")
    };
    let ctx = with(h, |p| p.overlays[0].span = Span::timeline(FROM, FROM + 3600 * MS));
    let at = |t: f64| value(&ctx.frame(FROM + secs(t), 1920, 1080, true)).unwrap();
    assert!(string(&at(1.4)) != "150" && string(&at(2.1)) == "150" && at(3.2).opacity > 0.95);
}

/// A currency with its value is never two lines, and each is still a word with its time.
#[test]
fn what_is_read_as_one_thing_is_on_one_line() {
    for full in [false, true] {
        for text in [
            "R$ 125.000\nR$ 1.250.000",
            "US$ 20 milhões\nUS$ 125 milhões",
            "-R$ 300\n-12 mil",
        ] {
            for size in [1.0, 2.0] {
                let h = Highlight {
                    full,
                    size,
                    ..highlight(Compare, text)
                };
                let ctx = with(h, |p| p.canvas.aspect = Aspect::Vertical);
                let f = alone(&ctx.frame(FROM + 4 * SEC, 1080, 1920, true));
                let numbers: Vec<String> = texts(&f).into_iter().filter(|t| t.tabular).map(string).collect();
                assert_eq!(numbers.len(), 2);
                for (n, said) in numbers.iter().zip(text.split('\n')) {
                    assert_eq!(n.replace('\u{a0}', " ").replace('−', "-"), said);
                    assert!(!n.contains([' ', '\n']), "{n:?}");
                    assert!(!n.starts_with("-1"), "a sign, and not a hyphen: {n:?}");
                }
            }
        }
    }
    let h = Highlight {
        beats: (0..9).map(|i| i * 300 * MS).collect(),
        ..highlight(Phrase, "A conta passou de *R$ 1.200* em 10 mil")
    };
    let ctx = with(h, |_| {});
    let at = |t: f64| ctx.frame(FROM + secs(t), 1920, 1080, true);
    let all = at(3.5);
    let words = texts(&all)
        .into_iter()
        .find(|t| t.spans.iter().any(|s| s.text == "conta"))
        .unwrap();
    let written = string(words);
    assert!(
        written.contains("R$\u{a0}1.200") && written.contains("10\u{a0}mil"),
        "{written:?}"
    );
    for w in ["R$", "1.200"] {
        let s = words.spans.iter().find(|s| s.text == w).unwrap();
        assert!(s.color != Color::WHITE && s.opacity > 0.99, "{s:?}");
    }
    // "R$" is the fifth word, and "1.200" comes after it.
    assert!(seen(&at(1.42), "R$") > 0.5 && seen(&at(1.42), "1.200") < 0.05);
}

#[test]
fn everything_in_a_list_has_letters_of_one_size() {
    let sizes = |text: &str, full: bool| -> Vec<f32> {
        let h = Highlight {
            full,
            ..highlight(List, text)
        };
        let ctx = with(h, |p| p.canvas.aspect = Aspect::Vertical);
        let f = alone(&ctx.frame(FROM + 5 * SEC, 1080, 1920, true));
        let of = |l: &str| {
            texts(&f)
                .into_iter()
                .find(|t| string(t).replace('\n', " ") == l)
                .unwrap()
                .size
        };
        text.split('\n').map(of).collect()
    };
    let (short, long) = (
        "Um servidor reserva",
        "Segundo servidor que assume sozinho se o primeiro cair de madrugada",
    );
    for full in [false, true] {
        let alone = sizes(short, full)[0];
        let with_it = sizes(&format!("{short}\n{long}\n{short}"), full);
        assert!(
            with_it.iter().all(|s| (s - with_it[0]).abs() < 0.01),
            "{with_it:?}"
        );
        assert!(with_it[0] < alone, "{with_it:?} {alone}");
    }
}

#[test]
fn both_sides_of_a_comparison_are_aligned_as_the_rest() {
    for text in [
        "Planilha\nSistema de gestão integrado de verdade",
        "Duas semanas esperando uma resposta\nMinutos",
        "R$ 1.500 por mês\nR$ 18.000 por ano",
    ] {
        for full in [false, true] {
            let h = Highlight {
                full,
                ..highlight(Compare, text)
            };
            let ctx = with(h, |p| p.canvas.aspect = Aspect::Vertical);
            let f = alone(&ctx.frame(FROM + 5 * SEC, 1080, 1920, true));
            let (rest, sides): (Vec<_>, Vec<_>) = texts(&f).into_iter().partition(|t| !t.tabular);
            assert_eq!(sides.len(), 2);
            assert!(sides.iter().all(|s| s.align == rest[0].align), "{text} {full}");
            // In a panel they begin where the small line above them does.
            let x = |t: &TextBlock| letters(t).x;
            assert!(
                full || sides.iter().all(|s| (x(s) - x(rest[0])).abs() < 0.5),
                "{text}"
            );
        }
    }
}

#[test]
fn all_that_comes_after_the_first_line_of_a_comparison_is_the_new_side() {
    // As the page of the editor shows it, which has one field for each side.
    for (text, was, is) in [
        ("Abra\nEscolha\nExporte", "Abra", "Escolha Exporte"),
        ("Abra\n\nEscolha", "Abra", "Escolha"),
        ("\nEscolha\nExporte", "", "Escolha Exporte"),
    ] {
        let f = with(highlight(Compare, text), |_| {}).frame(FROM + 4 * SEC, 1920, 1080, true);
        let on = |w: &str| w.is_empty() || block(&f, w).is_some();
        assert!(on(was) && on(is), "{text:?}");
        assert_eq!(
            texts(&alone(&f)).into_iter().filter(|t| t.tabular).count(),
            if was.is_empty() { 1 } else { 2 }
        );
    }
}

/// The dots of the rings go around the words, never over them.
#[test]
fn nothing_passes_over_what_is_read() {
    let long = "Põe a máquina para trabalhar enquanto você dorme de verdade";
    for (aspect, w, h) in SIZES {
        for text in [[long; 7].join("\n"), [long; 3].join("\n")] {
            let hl = Highlight {
                full: true,
                ..highlight(List, &text)
            };
            let ctx = with(hl, |p| {
                p.canvas.aspect = aspect;
                p.overlays[0].span = Span::timeline(FROM, FROM + 12 * SEC);
            });
            let mut seen = 0;
            for i in 0..120 {
                let f = alone(&ctx.frame(FROM + i * SEC / 10, w, h, true));
                let written = texts(&f).into_iter().filter(|t| t.opacity > 0.05);
                let written: Vec<Rect> = written.map(letters).collect();
                // They are behind it all: the discs of the list come after them.
                let behind = f.layers.iter().take_while(|d| !matches!(d, Draw::Text(_)));
                for d in behind {
                    let Draw::Shape(s) = d else { continue };
                    let dot = s.ellipse && s.stroke.is_none() && s.rect.w < 0.025 * w.min(h) as f32;
                    if dot && s.opacity > 0.02 {
                        seen += 1;
                        let hit = written.iter().find(|r| intersect(**r, s.rect).is_some());
                        assert!(hit.is_none(), "{aspect:?} at {i}: {:?} {hit:?}", s.rect);
                    }
                }
            }
            assert!(seen > 0, "{aspect:?}");
        }
    }
}

/// How visible a line of a comparison is, and whether something is struck out and goes to something else.
fn sides(ctx: &SceneContext, t: f64, lines: [&str; 2]) -> ([f32; 2], bool, bool) {
    let f = ctx.frame(FROM + secs(t), 1920, 1080, true);
    let on = |w| block(&f, w).map_or(0.0, |t| t.opacity);
    // The icon is made of lines too, thinner than these.
    let drawn = |arrow: bool| {
        f.layers
            .iter()
            .any(|d| matches!(d, Draw::Line(l) if l.arrow == arrow && l.points.len() == 2 && l.draw > 0.9))
    };
    (lines.map(on), drawn(false), drawn(true))
}

#[test]
fn a_comparison_follows_the_order_in_which_it_was_said() {
    let lines = ["4 horas", "30 minutos"];
    for full in [false, true] {
        // "Hoje eu levo 30 minutos, antes eu levava 4 horas."
        let h = Highlight {
            full,
            icon: String::new(),
            beats: vec![3 * SEC, SEC / 2],
            ..highlight(Compare, "4 horas\n30 minutos")
        };
        let ctx = with(h, |_| {});
        assert_eq!(sides(&ctx, 0.3, lines), ([0.0, 0.0], false, false));
        // Alone, and nothing says yet that it takes the place of something.
        assert_eq!(sides(&ctx, 2.4, lines), ([0.0, 1.0], false, false));
        assert_eq!(sides(&ctx, 5.0, lines), ([1.0, 1.0], true, true));
    }
    // However late the times are, both are there to be compared before it goes.
    for beats in [[6900 * MS, 3], [3, 6900 * MS], [900 * SEC, 3], [3, 900 * SEC]] {
        let h = Highlight {
            icon: String::new(),
            beats: beats.into(),
            ..highlight(Compare, "4 horas\n30 minutos")
        };
        let (on, ..) = sides(&with(h, |_| {}), 5.55, lines);
        assert!(on.iter().all(|k| *k > 0.9), "{beats:?}: {on:?}");
    }
}

#[test]
fn a_comparison_with_one_side_written_strikes_nothing_out() {
    for (text, on) in [
        ("4 horas", [1.0, 0.0]),
        ("4 horas\n", [1.0, 0.0]),
        ("\n30 minutos", [0.0, 1.0]),
    ] {
        for full in [false, true] {
            let h = Highlight {
                full,
                icon: String::new(),
                ..highlight(Compare, text)
            };
            let ctx = with(h, |_| {});
            let one = sides(&ctx, 3.0, ["4 horas", "30 minutos"]);
            assert_eq!(one, (on, false, false), "{text:?}");
            // And it looks like what it is: only the new one has the colour.
            let f = ctx.frame(FROM + 3 * SEC, 1920, 1080, true);
            let white = block(&f, text.trim()).unwrap().spans[0].color == Color::WHITE;
            assert_eq!(white, on[0] == 1.0, "{text:?}");
        }
    }
}

#[test]
fn asterisks_mark_words_and_stay_when_they_mark_nothing() {
    let of = |s: &str| {
        let (lines, marks) = marked(s);
        let words: Vec<String> = lines
            .iter()
            .flat_map(|l| l.split(' ').filter(|w| !w.is_empty()).map(String::from))
            .collect();
        assert_eq!(words.len(), marks.len(), "{s:?}: {words:?} {marks:?}");
        let on: Vec<&str> = words
            .iter()
            .zip(&marks)
            .filter(|(_, m)| **m)
            .map(|(w, _)| w.as_str())
            .collect();
        (lines.join("/"), on.join(" "))
    };
    let is = |a: &str, b: &str, c: &str| assert_eq!(of(a), (b.to_string(), c.to_string()), "{a:?}");
    is("Salve *antes* de fechar", "Salve antes de fechar", "antes");
    is("*duas palavras* e fim", "duas palavras e fim", "duas palavras");
    is("no fim *aqui*.", "no fim aqui.", "aqui.");
    is("*a* e *b*", "a e b", "a b");
    is("*um\ndois*", "*um/dois*", "");
    is("5 * 3 = 15", "5 * 3 = 15", "");
    is("*sem par", "*sem par", "");
    is("nada*", "nada*", "");
    is("** *", "** *", "");
    is("isto é **muito bom**!", "isto é muito bom!", "muito bom!");
    is("*", "*", "");
    is("  espaços   a mais ", "espaços a mais", "");
    is("*água!* já", "água! já", "água!");
    is("", "", "");
}

#[test]
fn the_colour_is_read_on_the_dark_whatever_the_brand_is() {
    for color in [
        Color::BLACK,
        Color::hex(0x1B1464),
        Color::hex(0xFF5C35),
        Color::WHITE,
        Color::hex(0x0000FF),
    ] {
        let ctx = with(highlight(Phrase, "Salve *antes*"), |p| p.brand.primary = color);
        let f = ctx.frame(FROM + 3 * SEC, 1920, 1080, true);
        let marked = texts(&f)
            .into_iter()
            .flat_map(|t| &t.spans)
            .find(|s| s.text == "antes")
            .unwrap()
            .color;
        assert!(marked.luminance() > 0.28, "{color:?} -> {marked:?}");
        // The squares and the discs have letters on them, and are not made so light.
        for full in [false, true] {
            let h = Highlight {
                full,
                ..highlight(List, "Abra\nEscolha")
            };
            let ctx = with(h, |p| p.brand.primary = color);
            let f = alone(&ctx.frame(FROM + 5 * SEC, 1920, 1080, true));
            let n = block(&f, "2").unwrap();
            let mut under = f.layers.iter().filter_map(|d| match d {
                Draw::Shape(s) if s.ellipse && s.rect.center().dist(n.rect.center()) < 1.0 => Some(s.fill),
                _ => None,
            });
            let Some(Paint::Solid(disc)) = under.next_back() else {
                panic!("{color:?}")
            };
            let contrast = |a: Color, b: Color| {
                let (a, b) = (a.luminance(), b.luminance());
                (a.max(b) + 0.05) / (a.min(b) + 0.05)
            };
            let (over, on) = (contrast(n.spans[0].color, disc), contrast(disc, INK));
            assert!(over > 3.0 && on > 3.0, "{color:?}: {over} {on} {disc:?}");
        }
        let mine = with(
            Highlight {
                color: Some(Color::hex(0x35C46A)),
                ..highlight(Phrase, "Salve *antes*")
            },
            |p| p.brand.primary = color,
        );
        let f = mine.frame(FROM + 3 * SEC, 1920, 1080, true);
        let marked = texts(&f)
            .into_iter()
            .flat_map(|t| &t.spans)
            .find(|s| s.text == "antes")
            .unwrap()
            .color;
        assert_eq!(marked, Color::hex(0x35C46A));
    }
}

#[test]
fn one_with_nothing_written_draws_nothing() {
    for full in [false, true] {
        let empty = Highlight {
            full,
            text: " \n ".into(),
            icon: "check".into(),
            ..Highlight::default()
        };
        let none = with(empty.clone(), |p| p.overlays.clear());
        for look in [Phrase, Number, List, Compare] {
            let ctx = with(
                Highlight {
                    look,
                    ..empty.clone()
                },
                |_| {},
            );
            let t = FROM + 2 * SEC;
            assert!(
                ctx.frame(t, 1920, 1080, true) == none.frame(t, 1920, 1080, true),
                "{look:?}"
            );
        }
    }
}

#[test]
fn it_comes_and_goes_without_a_flash() {
    let ctx = every_look(|p| {
        p.captions.enabled = false;
        p.keys.enabled = false;
    });
    let ink = |f: &Frame| {
        let mut sum = 0.0;
        for d in &f.layers {
            sum += match d {
                Draw::Text(t) => {
                    t.opacity * t.spans.iter().map(|s| s.opacity).sum::<f32>() / t.spans.len() as f32
                }
                Draw::Mesh(m) => m.opacity * 4.0,
                Draw::Shape(s) if s.shadow.is_some() => s.opacity * 4.0,
                _ => 0.0,
            };
        }
        sum
    };
    for n in 0..10 {
        let start = 4 * SEC * n;
        let at = |t: Us| ink(&ctx.frame(start + t, 1920, 1080, true));
        let (rest, begin, end) = (at(2 * SEC), at(0), at(4 * SEC - 1));
        // What was there before it belongs to the recording.
        let base = begin.min(end);
        assert!(rest > base + 3.0, "{n}");
        assert!(
            begin - base < 0.5 && end - base < 0.5,
            "{n}: {begin} {rest} {end}"
        );
        // Shorter than the entry and the exit, it still comes and goes.
        let mut last = at(0);
        for i in 1..240 {
            let now = at(i * SEC / 60);
            assert!((now - last).abs() < 1.6, "{n} at {i}: {last} {now}");
            last = now;
        }
    }
}

#[test]
fn the_preview_and_the_export_draw_the_same_highlight() {
    for (aspect, w, h) in SIZES {
        let ctx = every_look(|p| p.canvas.aspect = aspect);
        for i in 0..ctx.duration() / (170 * MS) {
            let t = i * 170 * MS;
            let mut small = ctx.frame(t, w / 2, h / 2, true);
            transform_all(&mut small.layers, Vec2::ZERO, 2.0, Vec2::ZERO);
            let (a, b) = (numbers(&small.layers), numbers(&ctx.frame(t, w, h, true).layers));
            assert_eq!(a.0, b.0, "different things drawn at {t}");
            for (x, y) in a.1.iter().zip(&b.1) {
                assert!(
                    (x - y).abs() < 0.03 + y.abs() * 3e-5,
                    "{x} != {y} at {t}, {aspect:?}"
                );
            }
        }
    }
}

#[test]
fn no_number_of_a_highlight_can_break_a_frame() {
    let ctx = every_look(|p| {
        for (i, o) in p.overlays.iter_mut().enumerate() {
            if let OverlayKind::Highlight(h) = &mut o.kind {
                h.beats = vec![100 * MS, 500 * MS, SEC];
                h.color = Some(Color::hex(0x35C46A));
                h.at = (i == 1).then_some(Vec2::new(0.1, 0.9));
                h.size = if i == 2 { 2.5 } else { 1.0 };
            }
        }
    });
    no_number_breaks((*ctx.project).clone(), 120);
}

#[test]
fn drawing_highlights_is_fast() {
    let slack = if cfg!(debug_assertions) { 4 } else { 1 };
    let mut ctx = every_look(|_| {});
    // As many captions as somebody who speaks fast has.
    let word = |t: Us| CueWord {
        text: "palavra".into(),
        start: t,
        end: t + 300 * MS,
    };
    ctx.set_cues(
        (0..40)
            .map(|i| Cue {
                start: i * SEC,
                end: i * SEC + SEC,
                words: (0..5).map(|k| word(i * SEC + k * 200 * MS)).collect(),
                lines: vec![0, 3],
            })
            .collect(),
    );
    let took = (0..7)
        .map(|_| {
            let t = Instant::now();
            for i in 0..300 {
                std::hint::black_box(ctx.frame(i * ctx.duration() / 300, 1920, 1080, true));
            }
            t.elapsed() / 300
        })
        .min()
        .unwrap();
    eprintln!("frame with a highlight: {took:?}");
    assert!(took.as_micros() < 150 * slack, "{took:?}");
}

/// Whoever writes another word changed what they are: the times were of the others.
#[test]
fn words_that_are_not_the_ones_that_were_said_come_at_their_own_pace() {
    let there = |beats: Us| {
        let h = Highlight {
            beats: (0..beats).map(|i| i * 1500 * MS).collect(),
            ..highlight(Phrase, "Salve antes de fechar")
        };
        let f = with(h, |_| {}).frame(FROM + 1400 * MS, 1920, 1080, true);
        ["Salve", "fechar"].map(|w| seen(&f, w) > 0.9)
    };
    assert_eq!(there(4), [true, false]);
    assert_eq!([0, 3, 5].map(there), [[true, true]; 3]);
}

/// A count that takes no time is only a flicker of other numbers: the value comes as it is.
#[test]
fn a_value_with_no_time_to_count_comes_as_it_is() {
    for (look, text, len, beats) in [
        (Number, "38%", 1500, vec![1000]),
        (Compare, "30 dias\n20 dias", 6000, vec![300, 5800]),
    ] {
        for full in [false, true] {
            let h = Highlight {
                full,
                beats: beats.iter().map(|b| b * MS).collect(),
                ..highlight(look, text)
            };
            let ctx = with(h, |p| {
                p.overlays[0].span = Span::take_point(RECORDED, FROM, len * MS)
            });
            let mut seen = std::collections::BTreeSet::new();
            for i in 0..len * 60 / 1000 {
                let f = ctx.frame(FROM + i * SEC / 60, 1920, 1080, true);
                seen.extend(value(&f).filter(|t| t.opacity > 0.0).map(|t| string(&t)));
            }
            let seen: Vec<String> = seen.into_iter().map(|s| s.replace('\u{a0}', " ")).collect();
            let mut all: Vec<&str> = text.split('\n').collect();
            all.sort_unstable();
            assert_eq!(seen, all);
        }
    }
}

/// From 30 minutes to 20 hours there is no way through "30 hours".
#[test]
fn a_value_only_counts_from_another_of_the_same_thing() {
    let most = |text: &str| {
        let h = Highlight {
            beats: vec![0, SEC],
            ..highlight(Compare, text)
        };
        let ctx = with(h, |_| {});
        let is = text.rsplit(' ').next().unwrap();
        let of = |i: Us| {
            let t = value(&ctx.frame(FROM + i * SEC / 60, 1920, 1080, true))?;
            // What is still missing is there without being seen.
            let seen = t.spans.iter().filter(|s| s.color.a > 0.0);
            let digits = seen.flat_map(|s| s.text.chars()).filter(char::is_ascii_digit);
            let n = digits.collect::<String>().parse::<u32>().unwrap();
            string(&t).ends_with(is).then_some(n)
        };
        (75..240).filter_map(of).max().unwrap()
    };
    assert_eq!(most("30 minutos\n20 horas"), 20);
    assert!(most("30 horas\n20 horas") > 25);
}

/// Whatever is on its way to a value is written in the room of its line.
#[test]
fn what_counts_stays_on_its_line() {
    for (look, text, full) in [
        (Compare, "30 dias\n2 dias", false),
        (Compare, "1.200 erros\n15 erros", false),
        (Compare, "35\n19", false),
        (Number, "R$ 11.110", true),
    ] {
        for (aspect, w, h) in SIZES {
            let hl = Highlight {
                full,
                ..highlight(look, text)
            };
            let ctx = with(hl, |p| p.canvas.aspect = aspect);
            for i in 0..180 {
                let f = alone(&ctx.frame(FROM + i * SEC / 30, w, h, true));
                for t in texts(&f).into_iter().filter(|t| !string(t).contains('\n')) {
                    // What grows does it as a whole.
                    let wide = letters(t).w / t.scale;
                    assert!(
                        wide <= t.rect.w * 1.001 + 0.5,
                        "{:?} needs {wide} of {}",
                        string(t),
                        t.rect.w
                    );
                }
            }
        }
    }
}

/// Over the whole picture it goes on growing while it is read, and the caption is not reached at the end either.
#[test]
fn what_grows_does_not_reach_the_captions() {
    let h = Highlight {
        full: true,
        ..highlight(List, "Um\nDois\nTrês\nQuatro\nCinco\nSeis\nSete\nOito")
    };
    let ctx = with(h, |p| {
        p.overlays[0].span = Span::take_point(RECORDED, FROM, 14 * SEC);
        p.captions.enabled = true;
    });
    let cv = Size::new(1920, 1080);
    let mut read = 0;
    for i in 4..52 {
        let t = FROM + i * SEC / 4;
        let Some(c) = captions::areas(&ctx, TimeRange::new(t, t + 1), &cv, 1)
            .first()
            .copied()
        else {
            continue;
        };
        let f = alone(&ctx.frame(t, 1920, 1080, true));
        for b in texts(&f)
            .into_iter()
            .filter(|b| b.font != ctx.project.captions.font || b.rect.y < c.y)
        {
            let l = letters(b);
            assert!(
                l.bottom() + 0.02 * cv.s < c.y,
                "{:?} at {i}: {l:?} {c:?}",
                string(b)
            );
        }
        read += 1;
    }
    assert!(read > 20, "{read}");
}

/// Above a recording that is wide in a square picture there is room for a panel that is not tall, and it goes there
/// even if that is somewhat closer to the edge than anything else.
#[test]
fn a_panel_takes_the_empty_space_above_the_recording() {
    let cv = Size::new(1080, 1080);
    let mut closer = 0;
    for size in [0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.3] {
        let h = Highlight {
            text: "Salve antes de fechar a planilha e o painel".into(),
            size,
            ..Highlight::default()
        };
        let ctx = quiet(with(h, |p| {
            p.canvas.aspect = Aspect::Square;
            p.camera.enabled = false;
        }));
        let on = ctx
            .recording_over(TimeRange::new(FROM, FROM + 6 * SEC), &cv)
            .unwrap();
        let r = ctx.frame(FROM + 4 * SEC, 1080, 1080, true).panels[0].rect;
        let top = captions::margins(&cv).0 * cv.h;
        if top * 0.66 + r.h + 0.02 * cv.s < on.y {
            assert!(intersect(r, on).is_none(), "{size}: {r:?} is over {on:?}");
            closer += usize::from(r.y < top - 1.0);
        }
    }
    assert!(closer > 0);
}

/// The label of a callout is wider than the point where it is, and its face where nobody has looked for one is where
/// people put it.
#[test]
fn what_is_not_measured_is_not_covered_either() {
    let place = |more: Option<Vec2>| {
        let ctx = quiet(with(highlight(Phrase, "Salve antes de fechar"), |p| {
            p.camera.enabled = false;
            p.overlays.extend(more.map(|at| Overlay {
                span: Span::timeline(FROM, FROM + 6 * SEC),
                space: Space::Screen,
                kind: OverlayKind::Callout {
                    at: Vec2::new(0.5, 0.98),
                    label_at: at,
                    text: "Clique bem aqui".into(),
                },
                ..Overlay::default()
            }));
        }));
        let f = ctx.frame(FROM + 3 * SEC, 1920, 1080, true);
        let label = block(&f, "Clique bem aqui").map(letters);
        (f.panels[0].rect, label, ctx)
    };
    let (free, _, ctx) = place(None);
    let on = ctx
        .recording_over(TimeRange::new(FROM, FROM + 6 * SEC), &Size::new(1920, 1080))
        .unwrap();
    // Its middle is out of the panel, and half of it is not.
    let edge = if free.center().x > 960.0 {
        free.x - 30.0
    } else {
        free.right() + 30.0
    };
    let at = Vec2::new((edge - on.x) / on.w, (free.center().y - on.y) / on.h);
    let (r, label, _) = place(Some(at));
    let label = label.unwrap();
    assert!(intersect(free, label).is_some(), "{free:?} {label:?}");
    assert!(intersect(r, label).is_none(), "{r:?} {label:?}");

    for (aspect, w, h) in SIZES {
        let ctx = with(highlight(Phrase, "Salve antes de fechar a planilha"), |p| {
            p.canvas.aspect = aspect;
            p.camera.layout = CameraLayout::Full;
            p.takes[0].faces = None;
        });
        let face = ctx
            .face_on(FROM + 2 * SEC, &Size::new(w, h))
            .expect("where people put it");
        assert!(
            face.contains(Vec2::new(w as f32 * 0.5, h as f32 * 0.4)),
            "{aspect:?} {face:?}"
        );
    }
}
