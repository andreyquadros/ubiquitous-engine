//! What the scene reckons of the letters of an animated highlight, without the fonts, against what they take.

use std::collections::HashMap;
use std::sync::Arc;
use takeo_core::geom::{Color, Rect};
use takeo_core::model::HighlightLook::{Compare, List, Number, Phrase};
use takeo_core::model::*;
use takeo_core::scene::{Draw, Frame, SceneContext, TextBlock, TextSpan};
use takeo_core::time::{Us, MS, SEC};
use takeo_render::measure;

const LONG: Us = 6 * SEC;
/// Wide letters, thin ones, digits of every width, and what people write around them.
const ALL: &[(HighlightLook, &str)] = &[
    (Number, "R$ 12.480,90"),
    (Number, "100%"),
    (Number, "1h30"),
    (Number, "−38%"),
    (Number, "+1.111.111"),
    (Number, "£98,765.43"),
    (Number, "[3x] WMWMWM"),
    (Phrase, "Salve *antes* de fechar o programa"),
    (Phrase, "WWWWWWWWWWWWWWWWWW MMMMMMMM *mmmmmmmmmmmmmmmm*"),
    (Phrase, "É só isso"),
    (List, "Abra o painel\nEscolha a região\nExporte o relatório"),
    (
        List,
        "WMWMWMWMWMWMWMWMWMWMWMWM\nil\n4 horas e 30 minutos por dia, todos os dias\nfim",
    ),
    (Compare, "30 dias\n2 dias"),
    (Compare, "4 horas e 40 minutos\n30 minutos"),
    (Compare, "Digitar tudo à mão, um por um\nFalar com o computador"),
    (Compare, "−8,9%\n+88.888.888"),
];

/// Alone, or with an icon and a small line above and below, which may be wider than it is.
fn scene(
    look: HighlightLook,
    text: &str,
    font: FontFamily,
    (full, size): (bool, f32),
    alone: bool,
) -> SceneContext {
    let around = |s: &str| if alone { String::new() } else { s.into() };
    let take = Take {
        id: "t".into(),
        duration: LONG,
        ..Default::default()
    };
    let mut p = Project::from_take("t", take);
    p.captions.enabled = false;
    p.brand.font = font;
    p.overlays = vec![Overlay {
        span: Span::take_point("t", 0, LONG),
        kind: OverlayKind::Highlight(Highlight {
            look,
            text: text.into(),
            kicker: around("A gente economizou"),
            detail: around("por mês, com tudo o que já estava pronto"),
            icon: around("trending-up"),
            full,
            size,
            ..Default::default()
        }),
        ..Default::default()
    }];
    SceneContext::new(Arc::new(p), &HashMap::new())
}
fn texts(f: &Frame) -> Vec<TextBlock> {
    fn of(layers: &[Draw], v: &mut Vec<TextBlock>) {
        for d in layers {
            match d {
                Draw::Text(t) if t.opacity > 0.0 => v.push(t.clone()),
                Draw::Group(g) => of(&g.layers, v),
                _ => {}
            }
        }
    }
    let mut v = vec![];
    of(&f.layers, &mut v);
    v
}
fn said(t: &TextBlock) -> String {
    t.spans.iter().map(|s| s.text.as_str()).collect()
}

/// A line that turns out wider than was reckoned goes over to the next one, on top of what is below it.
#[test]
fn no_line_of_a_highlight_wraps_or_leaves_its_panel() {
    let mut met = 0;
    for (look, text) in ALL {
        for (w, h) in [(1920, 1080), (1080, 1920), (1080, 1080), (1080, 1350)] {
            for n in 0..16 {
                let how = [(false, 1.0), (false, 0.5), (false, 2.5), (true, 1.0)][n % 4];
                let font = [FontFamily::Sora, FontFamily::Inter][n / 8];
                let ctx = scene(*look, text, font, how, n / 4 % 2 == 0);
                for i in 0..14 {
                    let at = i * 400 * MS + 150 * MS;
                    let f = ctx.frame(at, w, h, true);
                    for t in texts(&f) {
                        let (m, words) = (measure(&t), said(&t));
                        let what = format!("{words:?} of {text:?} in {w}x{h}, {how:?}: {m:?} {:?}", t.rect);
                        let lines = 1 + words.matches('\n').count();
                        assert!(
                            m.h <= lines as f32 * t.size * t.line_height + 1.0,
                            "{lines} lines: {what}"
                        );
                        assert!(m.w <= t.rect.w + 1.0, "{what}");
                        // There is room around them too: 3.7% of the shorter side, and half of it has to be left. While it
                        // comes and goes the panel moves, and here is where it stays.
                        let there = f.panels.first().filter(|_| (SEC..5 * SEC).contains(&at));
                        if let Some(p) = there {
                            let (r, room) = (p.rect, 0.018 * w.min(h) as f32 * p.size);
                            let (left, right) = (m.x - r.x, r.x + r.w - m.x - m.w);
                            assert!(
                                left.min(right) >= room,
                                "{left} and {right} of {room}: {what}, {r:?}"
                            );
                        }
                        met += 1;
                    }
                }
            }
        }
    }
    assert!(met > 5000, "{met}");
}

/// While it counts, nothing beside a number moves.
#[test]
fn every_digit_of_a_number_that_counts_has_the_same_width() {
    let wide = |font, text: &str, tabular| {
        let b = TextBlock {
            rect: Rect::new(0.0, 0.0, 4000.0, 200.0),
            spans: vec![TextSpan::new(text, Color::WHITE, 800)],
            font,
            size: 100.0,
            tabular,
            ..TextBlock::default()
        };
        measure(&b).w
    };
    for font in [FontFamily::Inter, FontFamily::Sora] {
        let all: Vec<f32> = (0..10)
            .map(|d| wide(font, &format!("{d}{d}{d}.{d}{d}{d}"), true))
            .collect();
        assert!(all.iter().all(|w| (w - all[0]).abs() < 0.5), "{font:?}: {all:?}");
        let (one, eight) = (wide(font, "111.111", false), wide(font, "888.888", false));
        assert!(
            eight - one > 5.0,
            "{font:?} has digits of the same width anyway: {one} {eight}"
        );
    }
    for (i, (look, text)) in ALL.iter().filter(|x| x.0 == Number).enumerate() {
        let font = [FontFamily::Sora, FontFamily::Inter][i % 2];
        let ctx = scene(*look, text, font, (false, 1.0), false);
        let mut of: HashMap<usize, Vec<f32>> = HashMap::new();
        for i in 0..90 {
            for t in texts(&ctx.frame(i * SEC / 30, 1920, 1080, true)) {
                if t.tabular {
                    // The panel grows a little while it comes in, with all that is in it.
                    let w = measure(&t).w / t.size;
                    of.entry(said(&t).chars().count()).or_default().push(w);
                }
            }
        }
        assert!(!of.is_empty(), "{text}");
        for (n, w) in of {
            let (least, most) = w
                .iter()
                .fold((f32::MAX, 0f32), |(a, b), w| (a.min(*w), b.max(*w)));
            assert!(most - least < 0.01, "{text} with {n} letters: {least} to {most}");
        }
    }
}
