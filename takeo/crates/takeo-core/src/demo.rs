//! A made-up project that goes through almost everything the scene can draw: the common ground of the tests of
//! the renderer and of the engine, and a quick way to look at a change. Nothing in it is random, ids included.
//!
//! The files it names do not exist; whoever draws it supplies the pictures.

use crate::geom::{Color, Rect, Vec2};
use crate::ink::{BoardSpan, BoardStyle, InkPoint, InkStroke, InkTool};
use crate::model::*;
use crate::motion::{Ease, Key, MotionLayer, MotionScene, MotionShape};
use crate::scene::TelemetryMap;
use crate::telemetry::{
    Button, Click, CursorSample, CursorShape, FullscreenChange, KeyPress, Scroll, ShapeChange, Telemetry,
};
use crate::time::{secs, TimeRange, Us, MS, SEC};
use std::collections::HashMap;
use std::sync::Arc;

/// Id of the recorded take, the one with camera and telemetry.
pub const RECORDED: &str = "demo-gravacao";
/// Id of an imported video, with neither.
pub const IMPORTED: &str = "demo-importado";

const SPEECH: &str =
    "Oi, eu sou a Marina. Hoje você vai ver como publicar um painel de vendas em dois minutos. \
Primeiro eu abro os filtros e escolho a região. Repare que o gráfico muda na hora. Agora clico em exportar, \
escolho o formato e pronto. O arquivo chega por e-mail com a senha já protegida. Se você usa atalhos, \
aperte control K e digite o nome do relatório. É isso, até a próxima!";

/// Where the pointer goes: `(second, x, y)`; it rests on each place before going to the next.
const PATH: [(f32, f32, f32); 11] = [
    (0.0, 0.5, 0.55),
    (3.0, 0.5, 0.55),
    (4.6, 0.16, 0.22),
    (8.0, 0.18, 0.34),
    (10.5, 0.62, 0.48),
    (14.0, 0.9, 0.08),
    (17.0, 0.86, 0.17),
    (23.0, 0.42, 0.66),
    (28.0, 0.55, 0.3),
    (33.0, 0.3, 0.8),
    (38.0, 0.5, 0.5),
];

fn pointer(t: f32) -> Vec2 {
    let i = PATH.partition_point(|p| p.0 <= t);
    let (Some(a), Some(b)) = (i.checked_sub(1).and_then(|i| PATH.get(i)), PATH.get(i)) else {
        return PATH.last().map_or(Vec2::ZERO, |p| Vec2::new(p.1, p.2));
    };
    // Rests, then arrives 200 ms early, along a slight curve as a wrist does.
    let travel = (b.0 - a.0 - 0.2).clamp(0.1, 0.9);
    let k = Ease::InOut.apply((t - (b.0 - 0.2 - travel)) / travel);
    let p = Vec2::new(a.1, a.2).lerp(Vec2::new(b.1, b.2), k);
    let bow = (k * std::f32::consts::PI).sin() * 0.03;
    Vec2::new(p.x + bow, p.y - bow)
}

pub fn telemetry() -> TelemetryMap {
    let click = |t: f64| {
        let p = pointer(t as f32);
        Click {
            t: secs(t),
            x: p.x,
            y: p.y,
            button: Button::Left,
            up: secs(t) + 90 * MS,
        }
    };
    let keys = |t: f64, k: &[&str]| KeyPress {
        t: secs(t),
        keys: k.iter().map(|k| k.to_string()).collect(),
    };
    let shape = |t: f64, shape| ShapeChange { t: secs(t), shape };
    let tele = Telemetry {
        cursor: (0..40 * 60)
            .map(|i| {
                let p = pointer(i as f32 / 60.0);
                CursorSample {
                    t: i * SEC / 60,
                    x: p.x,
                    y: p.y,
                }
            })
            .collect(),
        clicks: [4.7, 8.1, 8.6, 10.7, 14.1, 17.1, 23.1, 28.2, 33.1]
            .map(click)
            .into(),
        scrolls: (0..20)
            .map(|i| Scroll {
                t: secs(11.5) + i * 40 * MS,
                dy: -3.0,
            })
            .collect(),
        keys: vec![
            keys(24.0, &["Ctrl", "K"]),
            keys(28.8, &["Ctrl", "Shift", "P"]),
            keys(29.5, &["Ctrl", "Shift", "P"]),
            keys(34.0, &["⌘", "S"]),
        ],
        shapes: vec![
            shape(0.0, CursorShape::Arrow),
            shape(4.4, CursorShape::Hand),
            shape(6.0, CursorShape::Arrow),
            shape(16.8, CursorShape::Text),
            shape(20.0, CursorShape::Hidden),
            shape(22.0, CursorShape::Arrow),
        ],
        marks: vec![secs(30.0)],
        typing: (0..12).map(|i| secs(24.4) + i * 160 * MS).collect(),
        scale: 2.0,
        ..Default::default()
    };
    HashMap::from([(RECORDED.to_string(), Arc::new(tele))])
}

/// A lesson: slides in full screen from 5 to 14 s, marks made over the screen, a whiteboard from 20 to 30 s. As
/// the automatic edit leaves it, without cuts.
pub fn lesson() -> (Project, TelemetryMap) {
    let stroke = |tool, color, width: f32, from: f64, points: &[(f32, f32)]| InkStroke {
        tool,
        color: Color::hex(color),
        width,
        points: points
            .iter()
            .enumerate()
            .map(|(i, (x, y))| InkPoint {
                t: secs(from) + i as Us * 25 * MS,
                x: *x,
                y: *y,
            })
            .collect(),
        erased: None,
    };
    let curve = |n: usize, f: &dyn Fn(f32) -> (f32, f32)| -> Vec<(f32, f32)> {
        (0..n).map(|i| f(i as f32 / (n - 1) as f32)).collect()
    };
    let around = curve(40, &|k| {
        let a = k * 6.6 - 1.2;
        (0.42 + 0.12 * a.cos(), 0.4 + 0.11 * a.sin())
    });
    let wave = curve(60, &|k| {
        (0.16 + 0.6 * k, 0.62 - 0.3 * k - 0.05 * (k * 19.0).sin())
    });
    let mut takes = telemetry();
    if let Some(t) = takes.get_mut(RECORDED) {
        let t = Arc::make_mut(t);
        t.fullscreen = vec![
            FullscreenChange {
                t: secs(5.0),
                on: true,
            },
            FullscreenChange {
                t: secs(14.0),
                on: false,
            },
        ];
        t.boards = vec![BoardSpan {
            start: secs(20.0),
            end: secs(30.0),
            style: BoardStyle::Grid,
        }];
        let coral = 0xFF5A36;
        t.ink = vec![
            stroke(InkTool::Pen, coral, 0.007, 15.0, &around),
            stroke(
                InkTool::Highlighter,
                0xFFD23F,
                0.035,
                16.4,
                &curve(20, &|k| (0.3 + 0.3 * k, 0.62)),
            ),
            stroke(InkTool::Arrow, coral, 0.008, 17.0, &[(0.75, 0.2), (0.56, 0.36)]),
            // The board: axes, a curve, a mark on it.
            stroke(
                InkTool::Arrow,
                0x171B45,
                0.007,
                21.0,
                &[(0.14, 0.8), (0.14, 0.16)],
            ),
            stroke(InkTool::Arrow, 0x171B45, 0.007, 21.8, &[(0.14, 0.8), (0.84, 0.8)]),
            stroke(InkTool::Pen, 0x4650E5, 0.009, 22.6, &wave),
            stroke(InkTool::Ellipse, coral, 0.007, 25.0, &[(0.66, 0.22), (0.8, 0.44)]),
            stroke(InkTool::Rect, 0x1E9E6A, 0.006, 26.0, &[(0.2, 0.2), (0.36, 0.32)]),
        ];
    }
    let mut p = project();
    p.clips = vec![Clip::take(RECORDED, 0, 40 * SEC)];
    p.camera_spans.clear();
    p.zooms.clear();
    p.overlays = takes
        .get(RECORDED)
        .map(|t| crate::ink::overlays(&RECORDED.to_string(), 40 * SEC, t))
        .unwrap_or_default();
    for (i, o) in p.overlays.iter_mut().enumerate() {
        o.id = format!("ink-{i}");
    }
    p.full_spans = vec![FullSpan {
        id: "slides".into(),
        span: Span::take(RECORDED, secs(5.0), secs(14.0)),
        camera: true,
        origin: Origin::Auto,
    }];
    (p, takes)
}

fn transcript() -> Transcript {
    let words: Vec<&str> = SPEECH.split_whitespace().collect();
    let mut at = 700 * MS;
    let words = words
        .into_iter()
        .map(|w| {
            let len = 90 * MS + 52 * MS * w.chars().count() as Us;
            let mut word = Word::new(w, at, at + len);
            word.ends_segment = w.ends_with(['.', '!', '?']);
            at += len + if word.ends_segment { 620 * MS } else { 60 * MS };
            word
        })
        .collect();
    Transcript {
        lang: "pt".into(),
        words,
    }
}

fn overlay(n: usize, span: Span, space: Space, enter: AnimationKind, kind: OverlayKind) -> Overlay {
    let anim = |kind, duration| Animation { kind, duration };
    Overlay {
        id: format!("demo-elemento-{n}"),
        span,
        space,
        kind,
        enter: anim(enter, 450 * MS),
        exit: anim(AnimationKind::Fade, 300 * MS),
        opacity: 1.0,
        origin: Origin::Manual,
    }
}

/// Bars that grow, a counter and a line: what an AI would send for "sales went up 38 %".
fn chart() -> MotionScene {
    fn key<T>(t: f32, v: T, ease: Ease) -> Key<T> {
        Key { t, v, ease }
    }
    let mut layers = vec![MotionLayer {
        shape: MotionShape::Rect {
            size: Vec2::new(1.0, 1.0),
            radius: 0.07,
            stroke: 0.0,
        },
        color: Some(Color::hex(0x14161C).alpha(0.92)),
        opacity: vec![key(0.0, 0.0, Ease::Linear), key(0.06, 1.0, Ease::Out)],
        ..Default::default()
    }];
    for (i, h) in [0.22, 0.3, 0.27, 0.42, 0.55].into_iter().enumerate() {
        let (x, start) = (0.11 + 0.095 * i as f32, 0.08 + 0.05 * i as f32);
        let color = if i == 4 { None } else { Some(Color::hex(0x5B6072)) };
        layers.push(MotionLayer {
            shape: MotionShape::Rect {
                size: Vec2::new(0.06, h),
                radius: 0.02,
                stroke: 0.0,
            },
            color,
            position: vec![
                key(start, Vec2::new(x, 0.88), Ease::Linear),
                key(start + 0.16, Vec2::new(x, 0.88 - h / 2.0), Ease::Out),
            ],
            scale: vec![key(start, 0.0, Ease::Linear), key(start + 0.16, 1.0, Ease::Out)],
            ..Default::default()
        });
    }
    layers.push(MotionLayer {
        shape: MotionShape::Line {
            points: [-0.2, -0.1, 0.0, 0.095, 0.2]
                .into_iter()
                .zip([0.2, 0.08, 0.12, -0.04, -0.2])
                .map(|(x, y)| Vec2::new(x, y))
                .collect(),
            width: 0.018,
            arrow: true,
        },
        color: Some(Color::WHITE),
        position: vec![Key::at(0.0, Vec2::new(0.3, 0.42))],
        draw: vec![key(0.3, 0.0, Ease::Linear), key(0.55, 1.0, Ease::InOut)],
        ..Default::default()
    });
    layers.push(MotionLayer {
        shape: MotionShape::Counter {
            from: 0.0,
            to: 38.0,
            prefix: "+".into(),
            suffix: " %".into(),
            decimals: 0,
            size: 0.2,
        },
        position: vec![Key::at(0.0, Vec2::new(0.77, 0.45))],
        draw: vec![key(0.2, 0.0, Ease::Linear), key(0.6, 1.0, Ease::Out)],
        ..Default::default()
    });
    layers.push(MotionLayer {
        shape: MotionShape::Text {
            text: "vendas no mês".into(),
            size: 0.075,
            font: FontFamily::Inter,
            weight: 500,
            align: Align::Center,
        },
        color: Some(Color::hex(0xC9CCD6)),
        position: vec![Key::at(0.0, Vec2::new(0.77, 0.65))],
        opacity: vec![key(0.3, 0.0, Ease::Linear), key(0.45, 1.0, Ease::Out)],
        ..Default::default()
    });
    layers.push(MotionLayer {
        shape: MotionShape::Ellipse {
            size: Vec2::new(0.05, 0.09),
            stroke: 0.014,
        },
        position: vec![Key::at(0.0, Vec2::new(0.77, 0.2))],
        scale: vec![key(0.35, 0.0, Ease::Linear), key(0.5, 1.0, Ease::Back)],
        rotation: vec![key(0.0, 0.0, Ease::Linear), key(1.0, 90.0, Ease::Linear)],
        ..Default::default()
    });
    MotionScene { layers }
}

/// About 50 seconds. `project().output_size(1080)` is 1920x1080; change `canvas` to see the other shapes.
pub fn project() -> Project {
    let recorded = Take {
        id: RECORDED.into(),
        name: "Gravação".into(),
        screen: MediaRef::new("demo/tela.mp4"),
        camera: Some(MediaRef {
            offset: 120 * MS,
            ..MediaRef::new("demo/camera.mp4")
        }),
        mic: Some(MediaRef::new("demo/voz.wav")),
        duration: 40 * SEC,
        width: 2560,
        height: 1440,
        camera_width: 1280,
        camera_height: 720,
        telemetry: Some("demo/telemetria.json".into()),
        transcript: Some(transcript()),
        ..Take::default()
    };
    let imported = Take {
        id: IMPORTED.into(),
        name: "Importado".into(),
        screen: MediaRef {
            has_audio: true,
            ..MediaRef::new("demo/importado.mp4")
        },
        duration: 8 * SEC,
        fps: 30,
        ..Take::default()
    };
    let card = |id: &str, template, kicker: &str, title: &str, subtitle: &str, len: Us| Clip {
        id: id.into(),
        ..Clip::card(
            Card {
                template,
                title: title.into(),
                subtitle: subtitle.into(),
                kicker: kicker.into(),
                background: None,
            },
            len,
        )
    };
    let with = |kind, duration, clip: Clip| Clip {
        transition: Some(Transition { kind, duration }),
        ..clip
    };
    let cut = |n: usize, a: f64, b: f64, reason| Cut {
        id: format!("demo-corte-{n}"),
        ..Cut::new(secs(a), secs(b), reason)
    };
    use AnimationKind::{Draw, Pop, Rise, SlideLeft, SlideRight};
    use CardTemplate::{Burst, Minimal, Rise as RiseCard, Sweep, Typewriter};
    use TransitionKind::{Crossfade, DipToBlack, SlideLeft as PushLeft, SlideUp, Wipe, ZoomThrough};
    let clips = vec![
        card(
            "demo-abertura",
            RiseCard,
            "Painel de vendas",
            "Publique em dois minutos",
            "Do filtro ao arquivo, sem planilha",
            3 * SEC,
        ),
        with(
            ZoomThrough,
            600 * MS,
            Clip {
                id: "demo-parte-1".into(),
                cuts: vec![
                    cut(1, 2.2, 3.0, CutReason::Silence),
                    cut(2, 6.4, 7.3, CutReason::Silence),
                    cut(3, 12.6, 13.2, CutReason::Filler),
                ],
                speeds: vec![SpeedSpan {
                    range: TimeRange::new(secs(18.0), secs(22.0)),
                    speed: 4.0,
                    origin: Origin::Auto,
                }],
                ..Clip::take(RECORDED, 0, 24 * SEC)
            },
        ),
        with(
            SlideUp,
            500 * MS,
            card(
                "demo-capitulo",
                Sweep,
                "Capítulo 2",
                "Atalhos que economizam tempo",
                "Tudo pelo teclado",
                secs(2.6),
            ),
        ),
        with(
            Wipe,
            600 * MS,
            Clip {
                id: "demo-parte-2".into(),
                speeds: vec![SpeedSpan {
                    range: TimeRange::new(secs(30.0), secs(31.5)),
                    speed: 0.5,
                    origin: Origin::Manual,
                }],
                ..Clip::take(RECORDED, 24 * SEC, 36 * SEC)
            },
        ),
        with(
            Crossfade,
            500 * MS,
            Clip {
                id: "demo-parte-3".into(),
                ..Clip::take(IMPORTED, SEC, 5 * SEC)
            },
        ),
        with(
            PushLeft,
            500 * MS,
            card(
                "demo-terminal",
                Typewriter,
                "para quem programa",
                "painel publicar --agora",
                "ou agende para depois",
                3 * SEC,
            ),
        ),
        card(
            "demo-pronto",
            Burst,
            "Pronto",
            "Seu painel está no ar",
            "",
            secs(2.4),
        ),
        with(
            DipToBlack,
            700 * MS,
            card(
                "demo-fim",
                Minimal,
                "",
                "Obrigada por assistir",
                "painel.exemplo",
                secs(3.5),
            ),
        ),
    ];
    let take = |a: f64, b: f64| Span::take(RECORDED, secs(a), secs(b));
    let point = |a: f64, len: f64| Span::take_point(RECORDED, secs(a), secs(len));
    let zoom = |n: usize, a: f64, b: f64, scale, focus, tilt| Zoom {
        id: format!("demo-zoom-{n}"),
        span: take(a, b),
        scale,
        focus,
        tilt,
        ..Zoom::default()
    };
    let layout = |n: usize, a: f64, b: f64, layout| CameraSpan {
        id: format!("demo-camera-{n}"),
        span: take(a, b),
        layout,
        origin: Origin::Manual,
    };
    let (canvas, screen) = (Space::Canvas, Space::Screen);
    Project {
        id: "demo".into(),
        name: "Demonstração".into(),
        meta: Metadata {
            title: "Publique um painel de vendas em dois minutos".into(),
            ..Metadata::default()
        },
        brand: BrandKit {
            name: "Painel".into(),
            logo: Some("demo/logo.png".into()),
            ..BrandKit::default()
        },
        takes: vec![recorded, imported],
        clips,
        canvas: Canvas {
            frame: WindowFrame::MacDark,
            ..Canvas::default()
        },
        camera_spans: vec![
            layout(1, 0.0, 3.6, CameraLayout::Full),
            layout(2, 24.0, 27.0, CameraLayout::Split { camera_first: false }),
            layout(3, 34.0, 36.0, CameraLayout::Hidden),
        ],
        zooms: vec![
            zoom(1, 4.0, 9.4, 1.8, ZoomFocus::FollowCursor, Vec2::ZERO),
            zoom(
                2,
                10.0,
                12.4,
                1.5,
                ZoomFocus::Fixed {
                    at: Vec2::new(0.62, 0.48),
                },
                Vec2::ZERO,
            ),
            zoom(
                3,
                13.6,
                17.9,
                2.2,
                ZoomFocus::Fixed {
                    at: Vec2::new(0.88, 0.12),
                },
                Vec2::new(9.0, -4.0),
            ),
            zoom(4, 27.6, 33.6, 1.7, ZoomFocus::FollowCursor, Vec2::ZERO),
        ],
        overlays: vec![
            overlay(
                1,
                point(1.0, 3.2),
                canvas,
                Rise,
                OverlayKind::LowerThird {
                    title: "Marina Duarte".into(),
                    subtitle: "Produto, Painel".into(),
                    right: false,
                },
            ),
            overlay(
                2,
                point(5.0, 2.6),
                screen,
                Rise,
                OverlayKind::Outline {
                    rect: Rect::new(0.1, 0.17, 0.16, 0.1),
                    color: None,
                    width: 0.006,
                    ellipse: false,
                },
            ),
            overlay(
                3,
                point(8.4, 3.0),
                screen,
                Rise,
                OverlayKind::Callout {
                    at: Vec2::new(0.24, 0.34),
                    label_at: Vec2::new(0.42, 0.26),
                    text: "A região muda o gráfico inteiro".into(),
                },
            ),
            overlay(
                4,
                point(10.8, 1.6),
                screen,
                Pop,
                OverlayKind::Spotlight {
                    rect: Rect::new(0.5, 0.34, 0.26, 0.28),
                    dim: 0.55,
                },
            ),
            overlay(
                5,
                point(14.2, 1.5),
                screen,
                Draw,
                OverlayKind::Arrow {
                    from: Vec2::new(0.74, 0.3),
                    to: Vec2::new(0.86, 0.12),
                    color: Some(Color::WHITE),
                    width: 0.007,
                },
            ),
            overlay(
                6,
                point(14.4, 2.2),
                screen,
                Pop,
                OverlayKind::Step {
                    at: Vec2::new(0.82, 0.08),
                    number: 1,
                },
            ),
            overlay(
                7,
                take(15.5, 36.0),
                screen,
                Rise,
                OverlayKind::Redact {
                    rect: Rect::new(0.8, 0.15, 0.14, 0.04),
                    mode: RedactMode::Blur,
                },
            ),
            overlay(
                8,
                point(22.4, 1.4),
                canvas,
                Draw,
                OverlayKind::Text {
                    rect: Rect::new(0.2, 0.12, 0.6, 0.16),
                    text: "Sem planilha, sem espera".into(),
                    style: TextStyle::default(),
                },
            ),
            overlay(
                9,
                point(28.6, 4.4),
                canvas,
                SlideLeft,
                OverlayKind::Motion {
                    rect: Rect::new(0.57, 0.16, 0.38, 0.4),
                    scene: chart(),
                },
            ),
            overlay(
                10,
                Span::timeline(0, 60 * SEC),
                canvas,
                Rise,
                OverlayKind::ProgressBar {
                    top: false,
                    color: None,
                },
            ),
            overlay(
                11,
                take(4.0, 23.6),
                canvas,
                SlideRight,
                OverlayKind::Image {
                    rect: Rect::new(0.03, 0.035, 0.09, 0.06),
                    path: "demo/marca.png".into(),
                    radius: 0.0,
                },
            ),
            overlay(
                12,
                Span::take(IMPORTED, SEC, 5 * SEC),
                screen,
                Rise,
                OverlayKind::Redact {
                    rect: Rect::new(0.05, 0.8, 0.2, 0.08),
                    mode: RedactMode::Pixelate,
                },
            ),
        ],
        chapters: [(0.0, "Filtros"), (13.3, "Exportar"), (24.0, "Atalhos")]
            .into_iter()
            .enumerate()
            .map(|(i, (at, title))| Chapter {
                id: format!("demo-marcador-{i}"),
                title: title.into(),
                at: Span::take_point(RECORDED, secs(at), 0),
                origin: Origin::Manual,
            })
            .collect(),
        ..Project::default()
    }
}
