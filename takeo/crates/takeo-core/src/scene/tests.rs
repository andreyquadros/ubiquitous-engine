use super::xform::{covers, intersect, transform_all, Canvas as Size};
use super::*;
use crate::captions::CueWord;
use crate::demo::{self, IMPORTED, RECORDED};
use crate::geom::Color;
use crate::ink::BoardStyle;
use crate::model::*;
use crate::time::{secs, SEC};
use std::time::Instant;

mod highlight;

const SIZES: [(Aspect, u32, u32); 4] = [
    (Aspect::Wide, 1920, 1080),
    (Aspect::Vertical, 1080, 1920),
    (Aspect::Square, 1080, 1080),
    (Aspect::Portrait, 1080, 1350),
];

/// Groups of `n` words, two lines each: enough to exercise the drawing without the real segmentation.
fn cues_for(p: &Project, map: &TimelineMap, n: usize) -> Vec<Cue> {
    let mut words = vec![];
    for t in &p.takes {
        for w in t.transcript.iter().flat_map(|t| &t.words) {
            for start in map.source_to_timeline(&t.id, w.start) {
                words.push(CueWord {
                    text: w.text.clone(),
                    start,
                    end: start + (w.end - w.start).max(MS),
                });
            }
        }
    }
    words.sort_by_key(|w| w.start);
    let starts: Vec<Us> = words.chunks(n).map(|c| c[0].start).collect();
    words
        .chunks(n)
        .enumerate()
        .map(|(i, c)| {
            let end = c.last().unwrap().end + 200 * MS;
            Cue {
                start: c[0].start,
                end: starts.get(i + 1).map_or(end, |s| end.min(*s)),
                words: c.to_vec(),
                lines: if c.len() > n / 2 && n > 3 {
                    vec![0, n / 2]
                } else {
                    vec![0]
                },
            }
        })
        .collect()
}
fn context(p: Project) -> SceneContext {
    context_with(p, &demo::telemetry())
}
fn context_with(p: Project, tel: &TelemetryMap) -> SceneContext {
    let mut ctx = SceneContext::new(Arc::new(p), tel);
    let n = if ctx.project.captions.template == CaptionTemplate::Pop {
        3
    } else {
        6
    };
    let cues = cues_for(&ctx.project, &ctx.map, n);
    ctx.set_cues(cues);
    ctx
}
fn demo_with(f: impl FnOnce(&mut Project)) -> SceneContext {
    let mut p = demo::project();
    f(&mut p);
    context(p)
}
/// The recorded take alone, whole.
fn plain(f: impl FnOnce(&mut Project)) -> SceneContext {
    demo_with(|p| {
        p.clips = vec![Clip::take(RECORDED, 0, 40 * SEC)];
        p.overlays.clear();
        p.camera_spans.clear();
        p.zooms.clear();
        p.canvas.frame = WindowFrame::None;
        f(p)
    })
}

fn walk<'a>(l: &'a [Draw], f: &mut impl FnMut(&'a Draw)) {
    for d in l {
        f(d);
        if let Draw::Group(g) = d {
            walk(&g.layers, f);
        }
    }
}
fn texts(f: &Frame) -> Vec<&TextBlock> {
    let mut v = vec![];
    walk(&f.layers, &mut |d| {
        if let Draw::Text(t) = d {
            v.push(t);
        }
    });
    v
}
fn string(t: &TextBlock) -> String {
    t.spans.iter().map(|s| s.text.as_str()).collect()
}
/// A video by file name, with the scale of its group undone, sharp ones only.
fn video(f: &Frame, path: &str) -> Option<Video> {
    fn find(l: &[Draw], path: &str, c: Vec2, out: &mut Option<Video>, k: f32) {
        for d in l {
            match d {
                Draw::Video(v) if v.source.path == path && v.blur == 0.0 => {
                    let mut v = v.clone();
                    v.rect = v.rect.transformed(c, k, Vec2::ZERO);
                    *out = Some(v);
                }
                Draw::Group(g) => find(&g.layers, path, c, out, k * g.scale),
                _ => {}
            }
        }
    }
    let mut out = None;
    let c = Vec2::new(f.width as f32 / 2.0, f.height as f32 / 2.0);
    find(&f.layers, path, c, &mut out, 1.0);
    out
}
fn cursor(f: &Frame) -> Option<Cursor> {
    let mut v = None;
    walk(&f.layers, &mut |d| {
        if let Draw::Cursor(c) = d {
            v = Some(*c);
        }
    });
    v
}
/// Where a point of the recording is on the canvas.
fn at(v: &Video, q: Vec2) -> Vec2 {
    v.rect
        .at(Vec2::new((q.x - v.uv.x) / v.uv.w, (q.y - v.uv.y) / v.uv.h))
}
const SCREEN: &str = "demo/tela.mp4";
const CAMERA: &str = "demo/camera.mp4";

/// All numbers of a frame, with the text around them, to compare two frames with a tolerance.
fn numbers(f: &[Draw]) -> (String, Vec<f64>) {
    let s = format!("{f:?}");
    assert!(!s.contains("NaN") && !s.contains("inf"), "not finite: {s}");
    let (mut shape, mut nums, mut cur, mut quoted) = (String::new(), vec![], String::new(), false);
    for c in s.chars().chain([' ']) {
        if c == '"' {
            quoted = !quoted;
        }
        if !quoted && (c.is_ascii_digit() || (matches!(c, '.' | '-') || (c == 'e' && !cur.is_empty()))) {
            cur.push(c);
            continue;
        }
        if !cur.is_empty() {
            match cur.parse::<f64>() {
                Ok(n) => nums.push(n),
                Err(_) => shape.push_str(&cur),
            }
            shape.push('#');
            cur.clear();
        }
        shape.push(c);
    }
    (shape, nums)
}

#[test]
fn the_preview_and_the_export_are_the_same_picture() {
    for (aspect, w, h) in SIZES {
        for (fit, lesson) in [
            (ScreenFit::Contain, false),
            (ScreenFit::SmartCrop, false),
            (ScreenFit::Contain, true),
        ] {
            let (mut p, tel) = if lesson {
                demo::lesson()
            } else {
                (demo::project(), demo::telemetry())
            };
            p.canvas.aspect = aspect;
            p.canvas.fit = fit;
            let ctx = context_with(p, &tel);
            for i in 0..ctx.duration() / (350 * MS) {
                let t = i * 350 * MS;
                let mut small = ctx.frame(t, w / 2, h / 2, true);
                transform_all(&mut small.layers, Vec2::ZERO, 2.0, Vec2::ZERO);
                let big = ctx.frame(t, w, h, true);
                let (a, b) = (numbers(&small.layers), numbers(&big.layers));
                assert_eq!(a.0, b.0, "different things drawn at {t}");
                for (x, y) in a.1.iter().zip(&b.1) {
                    assert!(
                        (x - y).abs() < 0.02 + y.abs() * 2e-5,
                        "{x} != {y} at {t}, {aspect:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn seeking_gives_the_same_picture_as_playing() {
    let (a, b) = (demo_with(|_| {}), demo_with(|_| {}));
    let times: Vec<Us> = (0..400).map(|i| (i * 7919 % 400) * a.duration() / 400).collect();
    let mut played: Vec<(Us, Frame)> = times
        .iter()
        .map(|t| (*t, a.frame(*t, 1920, 1080, true)))
        .collect();
    played.sort_by_key(|f| f.0);
    for (t, f) in played {
        assert!(f == b.frame(t, 1920, 1080, true), "at {t}");
    }
}

/// Somebody who sits at the left of the camera's picture and changes to the right at `t`.
fn changes_place(p: &mut Project, t: Us) {
    let at = |t: Us, x: f32| FaceAt {
        t,
        at: Rect::from_center(Vec2::new(x, 0.5), 0.17, 0.3),
    };
    p.takes[0].faces = Some(vec![at(0, 0.36), at(t, 0.64)]);
}

/// Moments where the picture may change at once.
fn cuts(ctx: &SceneContext) -> Vec<Us> {
    ctx.map.segments.iter().map(|s| s.out.start).collect()
}

#[test]
fn nothing_jumps_except_at_cuts() {
    for (aspect, w, h) in SIZES {
        for (fit, lesson) in [
            (ScreenFit::Contain, false),
            (ScreenFit::SmartCrop, false),
            (ScreenFit::Contain, true),
        ] {
            let (mut p, tel) = if lesson {
                demo::lesson()
            } else {
                (demo::project(), demo::telemetry())
            };
            p.canvas.aspect = aspect;
            p.canvas.fit = fit;
            // Transitions move everything on purpose.
            p.clips.iter_mut().for_each(|c| c.transition = None);
            changes_place(&mut p, 27 * SEC);
            let ctx = context_with(p, &tel);
            let cuts = cuts(&ctx);
            let step = SEC / 240;
            let s = w.min(h) as f32;
            let mut before = ctx.frame(0, w, h, true);
            for i in 1..ctx.duration() / step {
                let t = i * step;
                let now = ctx.frame(t, w, h, true);
                let cut = cuts.iter().any(|c| *c > t - step && *c <= t);
                if !cut {
                    for path in [SCREEN, CAMERA] {
                        let (Some(a), Some(b)) = (video(&before, path), video(&now, path)) else {
                            continue;
                        };
                        // Of the content, not of the box: a crop that jumps inside a still box counts too.
                        for q in [Vec2::new(0.3, 0.4), Vec2::new(0.6, 0.7)] {
                            let d = at(&a, q).dist(at(&b, q));
                            assert!(d < s * 0.045, "{path} jumps {d} px at {t} ({aspect:?}, {fit:?})");
                        }
                        assert!((a.opacity - b.opacity).abs() < 0.1, "{path} flashes at {t}");
                    }
                    if let (Some(a), Some(b)) = (cursor(&before), cursor(&now)) {
                        let d = a.at.dist(b.at);
                        assert!(d < s * 0.07, "cursor jumps {d} px at {t} ({aspect:?}, {fit:?})");
                        assert!((a.size - b.size).abs() < s * 0.006, "size at {t}");
                        // Fades with the distance as it leaves the picture.
                        assert!(
                            (a.opacity - b.opacity).abs() < 0.12 + d / (0.04 * s),
                            "{a:?} {b:?} at {t} ({aspect:?}, {fit:?})"
                        );
                        assert!((a.rotation - b.rotation).abs() < 2.0);
                    }
                }
                before = now;
            }
        }
    }
}

// ------------------------------------------------------------------------------------------- privacy

/// Every place where `hidden` (0..1 of the recording) shows must be covered by something drawn after it in the
/// same group. Returns how many points were looked at.
fn check_hidden(layers: &[Draw], path: &str, hidden: Rect, when: &dyn Fn(Us) -> bool, note: &str) -> usize {
    let mut seen = 0;
    for (i, d) in layers.iter().enumerate() {
        match d {
            Draw::Group(g) => seen += check_hidden(&g.layers, path, hidden, when, note),
            Draw::Video(v) if v.source.path == path && when(v.source.t) => {
                for n in 0..121 {
                    let q = hidden.at(Vec2::new((n % 11) as f32 / 10.0, (n / 11) as f32 / 10.0));
                    if q.x <= v.uv.x || q.y <= v.uv.y || q.x >= v.uv.right() || q.y >= v.uv.bottom() {
                        continue;
                    }
                    let p = at(v, q);
                    seen += 1;
                    let inside = |r: &Rect, radius: f32| {
                        let (dx, dy) = (
                            (p.x - r.center().x).abs() - r.w / 2.0,
                            (p.y - r.center().y).abs() - r.h / 2.0,
                        );
                        let corner = Vec2::new((dx + radius).max(0.0), (dy + radius).max(0.0)).len();
                        dx <= 0.0 && dy <= 0.0 && corner <= radius + 1e-3
                    };
                    let covered = layers[i + 1..].iter().any(|d| match d {
                        Draw::Backdrop(b) => {
                            let strong = match b.mode {
                                BackdropMode::Blur(s) | BackdropMode::Pixelate(s) => s >= v.rect.h * 0.005,
                            };
                            strong && b.opacity == 1.0 && inside(&b.rect, b.radius)
                        }
                        Draw::Shape(s) => {
                            let opaque = matches!(s.fill, Paint::Solid(c) if c.a == 1.0) && s.opacity == 1.0;
                            opaque && !s.ellipse && s.rotation == 0.0 && inside(&s.rect, s.radius)
                        }
                        _ => false,
                    });
                    assert!(covered, "{q:?} is visible at {p:?} {note}");
                }
            }
            _ => {}
        }
    }
    seen
}

#[test]
fn hidden_content_stays_hidden_in_every_movement() {
    let hidden = Rect::new(0.8, 0.15, 0.14, 0.04);
    let modes = [RedactMode::Blur, RedactMode::Pixelate, RedactMode::Solid];
    for (n, (aspect, w, h)) in SIZES.into_iter().enumerate() {
        for fit in [ScreenFit::Contain, ScreenFit::SmartCrop] {
            for blurred in [false, true] {
                let ctx = demo_with(|p| {
                    p.canvas.aspect = aspect;
                    p.canvas.fit = fit;
                    p.takes[0].crop = if n % 2 == 0 {
                        Rect::UNIT
                    } else {
                        Rect::new(0.1, 0.05, 0.9, 0.9)
                    };
                    if blurred {
                        p.canvas.background = Background::BlurredScreen { blur: 0.0, dim: 0.0 };
                        for c in &mut p.clips {
                            if let ClipSource::Card { card } = &mut c.source {
                                card.background = Some(p.canvas.background.clone());
                            }
                        }
                    }
                    for (i, o) in p.overlays.iter_mut().enumerate() {
                        if let OverlayKind::Redact { mode, .. } = &mut o.kind {
                            *mode = modes[(i + n) % 3];
                            // Asking for a transparent or a slow one is asking for a leak.
                            o.opacity = 0.2;
                            o.enter = Animation {
                                kind: AnimationKind::Fade,
                                duration: 2 * SEC,
                            };
                            o.exit = o.enter;
                        }
                    }
                });
                let mut seen = 0;
                for i in 0..ctx.duration() * 60 / SEC {
                    let t = i * SEC / 60;
                    let f = ctx.frame(t, w, h, true);
                    let note = format!("at {t} ({aspect:?}, {fit:?}, {blurred})");
                    seen += check_hidden(
                        &f.layers,
                        SCREEN,
                        hidden,
                        &|t| (secs(15.45)..secs(36.05)).contains(&t),
                        &note,
                    );
                    let other = Rect::new(0.05, 0.8, 0.2, 0.08);
                    seen += check_hidden(&f.layers, "demo/importado.mp4", other, &|_| true, &note);
                }
                assert!(seen > 10_000, "the test looked at nothing: {seen}");
            }
        }
    }
}

#[test]
fn a_redaction_without_a_valid_area_hides_everything_and_slow_motion_does_not_outlast_it() {
    let ctx = plain(|p| {
        p.clips[0].speeds = vec![SpeedSpan {
            range: TimeRange::new(5 * SEC, 10 * SEC),
            speed: 0.25,
            origin: Origin::Manual,
        }];
        p.overlays = vec![Overlay {
            span: Span::take_point(RECORDED, 6 * SEC, 2 * SEC),
            space: Space::Screen,
            kind: OverlayKind::Redact {
                rect: Rect::new(f32::NAN, 0.0, 0.1, 0.1),
                mode: RedactMode::Solid,
            },
            ..Overlay::default()
        }];
    });
    let mut seen = 0;
    for i in 0..ctx.duration() / (50 * MS) {
        let f = ctx.frame(i * 50 * MS, 1920, 1080, true);
        let when = |t: Us| (6 * SEC..8 * SEC).contains(&t);
        seen += check_hidden(&f.layers, SCREEN, Rect::UNIT, &when, "");
    }
    assert!(seen > 1000);
}

#[test]
fn a_canvas_redaction_covers_what_is_under_it() {
    let ctx = plain(|p| {
        p.overlays = vec![Overlay {
            span: Span::timeline(SEC, 3 * SEC),
            kind: OverlayKind::Redact {
                rect: Rect::new(0.7, 0.7, 0.3, 0.3),
                mode: RedactMode::Blur,
            },
            ..Overlay::default()
        }];
    });
    let f = ctx.frame(SEC, 1920, 1080, true);
    let camera = f
        .layers
        .iter()
        .position(|d| matches!(d, Draw::Video(v) if v.source.path == CAMERA))
        .unwrap();
    let hides = f.layers[camera..].iter().any(
        |d| matches!(d, Draw::Backdrop(b) if covers(b.rect, Rect::new(1344.0, 756.0, 576.0, 324.0), 3.0)),
    );
    assert!(hides);
}

// -------------------------------------------------------------------------------- recording and camera

#[test]
fn files_are_asked_for_in_their_own_time() {
    let ctx = plain(|p| {
        p.takes[0].screen.offset = -40 * MS;
        p.clips[0].cuts = vec![Cut::new(2 * SEC, 5 * SEC, CutReason::Manual)];
        p.clips[0].speeds = vec![SpeedSpan {
            range: TimeRange::new(8 * SEC, 12 * SEC),
            speed: 2.0,
            origin: Origin::Manual,
        }];
    });
    let times = |t: Us| {
        let f = ctx.frame(t, 1280, 720, true);
        (
            video(&f, SCREEN).unwrap().source.t,
            video(&f, CAMERA).unwrap().source.t,
        )
    };
    // The camera starts 120 ms late: until then, its first frame.
    assert_eq!(times(0), (40 * MS, 0));
    assert_eq!(times(SEC), (1040 * MS, 880 * MS));
    assert_eq!(times(3 * SEC), (6040 * MS, 5880 * MS));
    // 5 s cut to 3 s, then half of the time: 6 s on the timeline is 10 s of recording.
    assert_eq!(times(6 * SEC), (10_040 * MS, 9880 * MS));
    // Past the end, the last frame.
    assert_eq!(
        ctx.frame(Us::MAX, 1280, 720, true),
        ctx.frame(ctx.duration() - 1, 1280, 720, true)
    );
    assert_eq!(ctx.frame(-5, 1280, 720, true), ctx.frame(0, 1280, 720, true));
}

const CAMERA_LAYOUTS: [CameraLayout; 3] = [
    CameraLayout::Corner {
        corner: Corner::BottomRight,
    },
    CameraLayout::Split { camera_first: false },
    CameraLayout::Full,
];

/// `plain`, with a camera that was only turned on ten seconds after the beginning.
fn late(f: impl FnOnce(&mut Project)) -> SceneContext {
    plain(|p| {
        p.takes[0].camera.as_mut().unwrap().offset = 10 * SEC;
        f(p)
    })
}
fn shows(from: Us, to: Us, layout: CameraLayout) -> CameraSpan {
    CameraSpan {
        id: "x".into(),
        span: Span::take(RECORDED, from, to),
        layout,
        origin: Origin::Manual,
    }
}
/// How much of the camera is seen, and where the recording is, along a stretch of the video.
fn camera_and_screen(ctx: &SceneContext, from: Us, to: Us) -> Vec<(f32, Rect)> {
    let frames = (from..to).step_by((SEC / 240) as usize);
    frames
        .map(|t| {
            let f = ctx.frame(t, 1920, 1080, false);
            let camera = video(&f, CAMERA).map_or(0.0, |v| v.opacity);
            // A full screen camera covers the recording, which is then not drawn.
            (camera, video(&f, SCREEN).map_or(Rect::UNIT, |v| v.rect))
        })
        .collect()
}
fn is_smooth(v: &[(f32, Rect)]) -> bool {
    let near = |a: Rect, b: Rect| (a.x - b.x).abs() + (a.y - b.y).abs() + (a.w - b.w).abs() < 60.0;
    v.windows(2)
        .all(|w| (w[0].0 - w[1].0).abs() < 0.1 && (near(w[0].1, w[1].1) || w[0].1.w.min(w[1].1.w) == 1.0))
}

#[test]
fn before_its_camera_began_a_recording_is_drawn_as_one_without() {
    const SPLIT: CameraLayout = CAMERA_LAYOUTS[1];
    type Edit = fn(&mut Project);
    let edits: [(&str, Edit); 7] = [
        ("in the corner", |_| {}),
        ("side by side", |p| p.camera.layout = SPLIT),
        ("only the camera", |p| p.camera.layout = CameraLayout::Full),
        ("a moment of the camera", |p| {
            p.camera_spans = vec![
                shows(2 * SEC, 6 * SEC, CameraLayout::Full),
                shows(7 * SEC, 9 * SEC, SPLIT),
            ]
        }),
        ("slides", |p| {
            p.full_spans = vec![FullSpan {
                id: "f".into(),
                span: Span::take(RECORDED, 3 * SEC, 8 * SEC),
                camera: true,
                origin: Origin::Manual,
            }]
        }),
        ("a zoom", |p| {
            p.zooms = vec![Zoom {
                span: Span::take(RECORDED, 3 * SEC, 8 * SEC),
                ..Zoom::default()
            }]
        }),
        ("cut and hurried", |p| {
            p.clips[0].cuts = vec![Cut::new(2 * SEC, 5 * SEC, CutReason::Manual)];
            p.clips[0].speeds = vec![SpeedSpan {
                range: TimeRange::new(6 * SEC, 9 * SEC),
                speed: 1.5,
                origin: Origin::Manual,
            }];
        }),
    ];
    for (aspect, w, h) in SIZES {
        for (name, edit) in edits {
            let of = |camera: bool| {
                late(|p| {
                    p.canvas.aspect = aspect;
                    edit(p);
                    if !camera {
                        p.takes[0].camera = None;
                    }
                })
            };
            let (with, without) = (of(true), of(false));
            let begins = with.map.source_to_timeline(RECORDED, 10 * SEC)[0];
            for t in (0..begins).step_by(150 * MS as usize) {
                // A caption that is still there when the camera comes in is already out of its way.
                let captions = with
                    .cues
                    .iter()
                    .all(|c| c.start > t || c.end <= t || c.end < begins);
                assert!(
                    with.frame(t, w, h, captions) == without.frame(t, w, h, captions),
                    "{name}, {aspect:?}, at {t}"
                );
            }
            let after = with.frame(begins + 2 * SEC, w, h, true);
            let seen = video(&after, CAMERA).unwrap();
            assert_eq!(
                (seen.opacity, seen.source.t),
                (1.0, 2 * SEC),
                "{name}, {aspect:?}"
            );
        }
    }
}

#[test]
fn a_camera_turned_on_late_comes_in_as_the_layouts_change() {
    for layout in CAMERA_LAYOUTS {
        let ctx = late(|p| p.camera.layout = layout);
        let v = camera_and_screen(&ctx, 9 * SEC, 12 * SEC);
        assert!(v[..240].iter().all(|f| f.0 == 0.0), "{layout:?}");
        assert!(is_smooth(&v), "{layout:?}: {v:?}");
        let half = v.partition_point(|f| f.0 < 0.5);
        assert!((240 + 12..240 + 120).contains(&half), "{layout:?}: {half}");
        assert_eq!(v.last().unwrap().0, 1.0);
        // In time with the recording from the start.
        let first = video(&ctx.frame(10 * SEC + 200 * MS, 1920, 1080, false), CAMERA).unwrap();
        assert_eq!(first.source.t, 200 * MS);
    }
    // The same when the moment at which it began was cut out, or falls where the clip was split.
    let cut: fn(&mut Project) = |p| p.clips[0].cuts = vec![Cut::new(8 * SEC, 13 * SEC, CutReason::Manual)];
    let split: fn(&mut Project) = |p| {
        p.clips = vec![
            Clip::take(RECORDED, 2 * SEC, 10 * SEC),
            Clip::take(RECORDED, 10 * SEC, 40 * SEC),
        ]
    };
    let apart: fn(&mut Project) = |p| {
        p.clips = vec![
            Clip::take(RECORDED, SEC, 9 * SEC),
            Clip::take(RECORDED, 13 * SEC, 40 * SEC),
        ]
    };
    for (edit, behind) in [(cut, 3 * SEC), (split, 0), (apart, 3 * SEC)] {
        let ctx = late(edit);
        let v = camera_and_screen(&ctx, 7 * SEC, 10 * SEC);
        assert!(v[..240].iter().all(|f| f.0 == 0.0) && is_smooth(&v), "{v:?}");
        assert_eq!(v.last().unwrap().0, 1.0);
        let seen = video(&ctx.frame(9 * SEC, 1920, 1080, false), CAMERA).unwrap();
        assert_eq!(seen.source.t, behind + SEC);
    }
}

#[test]
fn the_camera_leaves_before_a_cut_to_where_it_had_not_begun() {
    for layout in CAMERA_LAYOUTS {
        let ctx = late(|p| {
            p.camera.layout = layout;
            p.clips = vec![
                Clip::take(RECORDED, 20 * SEC, 26 * SEC),
                Clip::take(RECORDED, 2 * SEC, 15 * SEC),
            ];
        });
        let v = camera_and_screen(&ctx, 4 * SEC, 8 * SEC);
        assert!(v[..240].iter().all(|f| f.0 == 1.0), "{layout:?}");
        assert!(v[481..].iter().all(|f| f.0 == 0.0), "{layout:?}");
        assert!(is_smooth(&v), "{layout:?}: {v:?}");
        assert_eq!(camera_and_screen(&ctx, 16 * SEC, 16 * SEC + 1)[0].0, 1.0);
    }
}

#[test]
fn a_camera_without_its_cable_leaves_no_frozen_face() {
    for layout in CAMERA_LAYOUTS {
        let ctx = plain(|p| {
            p.camera.layout = layout;
            let gone = [(10, 20), (30, 40)].map(|(a, b)| TimeRange::new(a * SEC, b * SEC));
            p.takes[0].camera_gaps = gone.into();
        });
        let v = camera_and_screen(&ctx, 8 * SEC, 32 * SEC);
        assert!(is_smooth(&v), "{layout:?}");
        let at = |s: f32| v[((s - 8.0) * 240.0) as usize].0;
        assert_eq!([8.0, 9.0, 22.0, 29.0].map(at), [1.0; 4], "{layout:?}");
        assert_eq!([10.1, 15.0, 20.0, 30.1, 31.9].map(at), [0.0; 5], "{layout:?}");
    }
}

#[test]
fn a_camera_that_began_after_the_end_is_never_seen() {
    let of = |f: fn(&mut Take)| {
        late(|p| {
            p.camera.layout = CameraLayout::Split { camera_first: true };
            p.clips = vec![
                Clip::take(RECORDED, 0, SEC),
                Clip::take(IMPORTED, 0, SEC),
                Clip::take(RECORDED, 5 * SEC, 40 * SEC),
            ];
            f(&mut p.takes[0])
        })
    };
    let ctx = of(|t| t.camera.as_mut().unwrap().offset = 7 * 60 * SEC);
    assert_eq!(ctx.project.takes[0].camera.as_ref().unwrap().offset, 7 * 60 * SEC);
    let without = of(|t| t.camera = None);
    for t in (0..ctx.duration()).step_by(30_000) {
        assert!(
            ctx.frame(t, 1280, 720, true) == without.frame(t, 1280, 720, true),
            "at {t}"
        );
    }
}

#[test]
fn a_zoom_brings_its_subject_to_the_middle_over_the_padding() {
    let ctx = plain(|p| {
        p.zooms = vec![Zoom {
            span: Span::take(RECORDED, 5 * SEC, 10 * SEC),
            scale: 2.0,
            focus: ZoomFocus::Fixed {
                at: Vec2::new(0.4, 0.55),
            },
            tilt: Vec2::new(8.0, 0.0),
            ..Zoom::default()
        }]
    });
    let wide = video(&ctx.frame(2 * SEC, 1920, 1080, true), SCREEN).unwrap();
    assert!((wide.rect.h - 1080.0 * 0.86).abs() < 1.0, "{:?}", wide.rect);
    let f = ctx.frame(7 * SEC, 1920, 1080, true);
    let v = video(&f, SCREEN).unwrap();
    assert!(at(&v, Vec2::new(0.4, 0.55)).dist(Vec2::new(960.0, 540.0)) < 1.0);
    assert!(
        covers(v.rect, Rect::new(0.0, 0.0, 1920.0, 1080.0), 0.0),
        "over the padding: {:?}",
        v.rect
    );
    let content = v.rect.w / v.uv.w;
    assert!((content / wide.rect.w - 2.0).abs() < 1e-3);
    let Some(Draw::Group(g)) = f.layers.iter().find(|d| matches!(d, Draw::Group(_))) else {
        panic!("tilt needs a group")
    };
    assert_eq!(g.tilt, Vec2::new(8.0, 0.0));
    // While it moves there is motion blur, and none at rest.
    let blur = |t: Us| {
        let mut b = MotionBlur::default();
        walk(&ctx.frame(t, 1920, 1080, true).layers, &mut |d| {
            if let Draw::Group(g) = d {
                b = g.blur;
            }
        });
        b
    };
    assert!(blur(5 * SEC + 200 * MS).zoom > 0.005);
    assert_eq!(blur(7 * SEC), MotionBlur::default());
    assert!(blur(10 * SEC - 500 * MS).zoom < -0.004);
}

#[test]
fn a_zoom_goes_on_across_a_divided_clip() {
    let (at, follow) = (9 * SEC, ZoomFocus::FollowCursor);
    let still = ZoomFocus::Fixed {
        at: Vec2::new(0.4, 0.55),
    };
    let divided = |fit: ScreenFit, focus: ZoomFocus, next: Us| {
        plain(|p| {
            p.canvas.fit = fit;
            if fit == ScreenFit::SmartCrop {
                p.canvas.aspect = Aspect::Vertical;
            }
            p.clips = vec![Clip::take(RECORDED, 0, at), Clip::take(RECORDED, next, 40 * SEC)];
            p.zooms = vec![Zoom {
                span: Span::take(RECORDED, 5 * SEC, 15 * SEC),
                focus,
                ..Zoom::default()
            }];
        })
    };
    for fit in [ScreenFit::Contain, ScreenFit::SmartCrop] {
        for focus in [follow, still] {
            // Only divided, nothing taken out: nothing may move that was not moving.
            let ctx = divided(fit, focus, at);
            let (w, h) = ctx.project.output_size(1080);
            let seen = |t: Us| video(&ctx.frame(t, w, h, true), SCREEN).unwrap();
            let mut before = seen(at - 200 * MS);
            for t in (at - 200 * MS..at + 1500 * MS).step_by((SEC / 240) as usize) {
                let now = seen(t);
                for q in [Vec2::new(0.3, 0.4), Vec2::new(0.6, 0.7)] {
                    let d = self::at(&before, q).dist(self::at(&now, q));
                    assert!(d < 1080.0 * 0.02, "jumps {d} px at {t} ({fit:?}, {focus:?})");
                }
                before = now;
            }
            // With a second taken out the picture is another one, as close as it was.
            let ctx = divided(fit, focus, at + SEC);
            let close = |t: Us| {
                let v = video(&ctx.frame(t, w, h, true), SCREEN).unwrap();
                v.rect.w / v.uv.w
            };
            for ms in [0, 100, 300, 600, 1000] {
                let k = close(at + ms * MS) / close(at - MS);
                assert!((k - 1.0).abs() < 1e-3, "{k} after {ms} ms ({fit:?}, {focus:?})");
            }
        }
    }
}

#[test]
fn a_divided_clip_goes_on_after_who_changes_place() {
    let at = 9 * SEC;
    let shown = |clips: &[(Us, Us)], t: Us| {
        let ctx = plain(|p| {
            changes_place(p, at);
            p.clips = clips.iter().map(|(a, b)| Clip::take(RECORDED, *a, *b)).collect();
        });
        video(&ctx.frame(t, 1920, 1080, true), CAMERA).unwrap().uv
    };
    let whole = |t: Us| shown(&[(0, 40 * SEC)], t);
    let (left, right) = (whole(at - 2 * SEC), whole(at + 3 * SEC));
    let halfway = whole(at);
    assert!(
        left.x < halfway.x && halfway.x < right.x,
        "the camera is on its way"
    );
    for ms in (-1000..2000).step_by(50) {
        let t = at + ms * MS;
        let (only, twice) = (
            whole(t),
            shown(&[(0, at), (at, at + 200 * MS), (at + 200 * MS, 40 * SEC)], t),
        );
        assert_eq!(only, twice, "at {ms} ms");
    }
    // Where something was taken out the cut makes the move.
    let cut = [(0, at), (at + SEC, 40 * SEC)];
    assert_eq!((shown(&cut, at - 1), shown(&cut, at)), (left, right));
}

#[test]
fn motion_blur_is_the_real_displacement() {
    let ctx = plain(|p| {
        p.zooms = vec![Zoom {
            span: Span::take(RECORDED, 5 * SEC, 10 * SEC),
            focus: ZoomFocus::Fixed {
                at: Vec2::new(0.1, 0.8),
            },
            ..Zoom::default()
        }]
    });
    let t = 5 * SEC + 220 * MS;
    let (now, before) = (
        ctx.frame(t, 1920, 1080, true),
        ctx.frame(t - 500_000 / 60, 1920, 1080, true),
    );
    let (a, b) = (video(&before, SCREEN).unwrap(), video(&now, SCREEN).unwrap());
    let Some(Draw::Group(g)) = now.layers.iter().find(|d| matches!(d, Draw::Group(_))) else {
        panic!()
    };
    for q in [Vec2::new(0.2, 0.7), Vec2::new(0.6, 0.4)] {
        let real = at(&b, q) - at(&a, q);
        let said = g.blur.pan + (at(&b, q) - g.blur.center) * g.blur.zoom;
        assert!(real.dist(said) < 0.05 && real.len() > 2.0, "{real:?} {said:?}");
    }
}

#[test]
fn smart_crop_fills_a_vertical_video_and_follows_the_hand() {
    let ctx = plain(|p| {
        p.canvas.aspect = Aspect::Vertical;
        p.canvas.fit = ScreenFit::SmartCrop;
        p.camera.layout = CameraLayout::Hidden;
        p.cursor.hide_after = 0;
    });
    let tele = &demo::telemetry()[RECORDED];
    let mut moved = 0.0f32;
    let mut first = None;
    for i in 0..400 {
        let t = i * 100 * MS;
        let f = ctx.frame(t, 1080, 1920, true);
        let v = video(&f, SCREEN).unwrap();
        assert!(
            covers(v.rect, Rect::new(0.0, 0.0, 1080.0, 1920.0), 0.05),
            "{:?}",
            v.rect
        );
        // Not stretched.
        assert!((v.uv.w * 2560.0 / (v.uv.h * 1440.0) - 1080.0 / 1920.0).abs() < 1e-3);
        let p = tele.cursor_at(t).unwrap();
        assert!(
            p.x > v.uv.x && p.x < v.uv.right(),
            "pointer out of view at {t}: {p:?} {:?}",
            v.uv
        );
        moved = moved.max((v.uv.x - *first.get_or_insert(v.uv.x)).abs());
    }
    assert!(moved > 0.2);
}

#[test]
fn a_full_camera_replaces_the_page_and_layouts_change_smoothly() {
    let ctx = plain(|p| {
        p.camera_spans = vec![CameraSpan {
            id: "x".into(),
            span: Span::timeline(5 * SEC, 10 * SEC),
            layout: CameraLayout::Full,
            origin: Origin::Manual,
        }];
    });
    let f = ctx.frame(7 * SEC, 1920, 1080, false);
    assert_eq!(
        f.videos().iter().map(|v| v.path.as_str()).collect::<Vec<_>>(),
        [CAMERA]
    );
    let v = video(&f, CAMERA).unwrap();
    assert_eq!(
        (v.rect, v.radius, v.uv),
        (Rect::new(0.0, 0.0, 1920.0, 1080.0), 0.0, Rect::UNIT)
    );
    let mid = video(&ctx.frame(5 * SEC + 150 * MS, 1920, 1080, false), CAMERA)
        .unwrap()
        .rect;
    assert!(mid.w > 300.0 && mid.w < 1900.0);
}

#[test]
fn the_face_is_in_the_middle_of_the_camera_wherever_it_is() {
    for (aspect, w, h) in SIZES {
        for mirror in [true, false] {
            for layout in [CameraLayout::Full, CameraLayout::Split { camera_first: true }] {
                let ctx = plain(|p| {
                    changes_place(p, 20 * SEC);
                    p.canvas.aspect = aspect;
                    p.camera.mirror = mirror;
                    p.camera_spans = vec![CameraSpan {
                        id: "x".into(),
                        span: Span::timeline(10 * SEC, 30 * SEC),
                        layout,
                        origin: Origin::Manual,
                    }];
                });
                let face = |t: Us| {
                    let v = video(&ctx.frame(t, w, h, false), CAMERA).unwrap();
                    assert!(v.uv.x >= 0.0 && v.uv.y >= 0.0 && v.uv.right() <= 1.00001);
                    let x = if t < 20 * SEC { 0.36 } else { 0.64 };
                    ((x - v.uv.x) / v.uv.w, (0.5 - v.uv.y) / v.uv.h, v.rect.w)
                };
                let bubble = face(5 * SEC).2;
                for t in [5, 15, 25, 35] {
                    let (x, y, width) = face(t * SEC);
                    assert!((x - 0.5).abs() < 0.001 && (0.4..=0.501).contains(&y), "{x} {y}");
                    assert_eq!((10..30).contains(&t), width > bubble);
                }
            }
        }
    }
    // Whoever prefers the camera's picture as it is has it.
    let ctx = plain(|p| {
        changes_place(p, 20 * SEC);
        p.camera.center_face = false;
        p.camera.layout = CameraLayout::Full;
    });
    let v = video(&ctx.frame(5 * SEC, 1920, 1080, false), CAMERA).unwrap();
    assert_eq!(v.uv, Rect::UNIT);
}

#[test]
fn a_cut_does_not_make_the_camera_glide() {
    // They change place in what was taken out, or a moment before being seen elsewhere.
    for cut in [(18.0, 22.0), (19.0, 19.5), (20.3, 21.0)] {
        let ctx = plain(|p| {
            changes_place(p, 20 * SEC);
            p.camera.layout = CameraLayout::Full;
            p.clips[0].cuts = vec![Cut::new(secs(cut.0), secs(cut.1), CutReason::Silence)];
        });
        let uv = |t: Us| video(&ctx.frame(t, 1920, 1080, false), CAMERA).unwrap().uv;
        let joint = secs(cut.0);
        let (before, after) = (uv(joint - 1), uv(joint));
        assert!((after.center().x - before.center().x) > 0.2);
        for i in 0..200 {
            assert_eq!(uv(joint - 1 - i * 50 * MS), before);
            assert_eq!(uv(joint + i * 50 * MS), after);
        }
    }
    // Without a cut there it is a glide, whatever the clips are divided into.
    let whole = plain(|p| {
        changes_place(p, 20 * SEC);
        p.camera.layout = CameraLayout::Full;
    });
    let split = plain(|p| {
        changes_place(p, 20 * SEC);
        p.camera.layout = CameraLayout::Full;
        p.clips = vec![
            Clip::take(RECORDED, 0, 15 * SEC),
            Clip::take(RECORDED, 15 * SEC, 40 * SEC),
        ];
    });
    for i in 0..400 {
        let t = i * 100 * MS;
        let uv = |c: &SceneContext| video(&c.frame(t, 1920, 1080, false), CAMERA).unwrap().uv;
        assert_eq!(uv(&whole), uv(&split), "{t}");
    }
}

#[test]
fn a_presentation_fills_the_canvas_and_goes_back() {
    let lesson = |f: &dyn Fn(&mut Project)| {
        let (mut p, tel) = demo::lesson();
        f(&mut p);
        SceneContext::new(Arc::new(p), &tel)
    };
    for frame in [WindowFrame::None, WindowFrame::Browser] {
        let ctx = lesson(&|p| p.canvas.frame = frame);
        let screen = |t: Us| video(&ctx.frame(t, 1920, 1080, false), SCREEN).unwrap();
        let (before, full) = (screen(4 * SEC), screen(9 * SEC));
        assert!(before.rect.w < 1800.0 && before.radius > 0.0);
        assert!(
            covers(full.rect, Rect::new(0.0, 0.0, 1920.0, 1080.0), 0.1),
            "{full:?}"
        );
        assert_eq!((full.radius, full.corners, full.stroke), (0.0, None, None));
        // Grows and never shrinks on the way.
        let widths: Vec<f32> = (0..=12).map(|i| screen(5 * SEC + i * 60 * MS).rect.w).collect();
        assert!(widths.windows(2).all(|w| w[1] >= w[0] - 0.01), "{widths:?}");
        assert!(widths[4] > before.rect.w && widths[4] < 1919.0);
        assert_eq!(screen(18 * SEC).rect, before.rect);
        // The camera stays, in the same place.
        let cam = |t: Us| video(&ctx.frame(t, 1920, 1080, false), CAMERA).map(|v| v.rect);
        assert!(cam(9 * SEC).is_some() && cam(9 * SEC) == cam(3 * SEC));
    }
    let ctx = lesson(&|p| p.full_spans[0].camera = false);
    assert!(video(&ctx.frame(9 * SEC, 1920, 1080, false), CAMERA).is_none());
    // Side by side becomes the slides with the camera floating over them.
    let ctx = lesson(&|p| p.camera.layout = CameraLayout::Split { camera_first: false });
    let f = ctx.frame(9 * SEC, 1920, 1080, false);
    assert!(video(&f, SCREEN).unwrap().rect.w > 1919.0);
    assert!(video(&f, CAMERA).unwrap().rect.w < 500.0);
    // On a vertical video the slides are whole, edge to edge.
    let v = video(&lesson(&|_| {}).frame(9 * SEC, 1080, 1920, false), SCREEN).unwrap();
    assert_eq!((v.rect.x, v.rect.w, v.uv), (0.0, 1080.0, Rect::UNIT));
}

fn lines(f: &Frame) -> Vec<Line> {
    let mut v = vec![];
    walk(&f.layers, &mut |d| {
        if let Draw::Line(l) = d {
            v.push(l.clone());
        }
    });
    v
}

#[test]
fn drawings_follow_the_hand_the_zoom_and_the_cuts() {
    let (p, tel) = demo::lesson();
    let start = p.overlays.iter().map(|o| o.span.start).find(|s| *s < 20 * SEC);
    assert_eq!(start, Some(15 * SEC));
    let ctx = SceneContext::new(Arc::new(p.clone()), &tel);
    assert!(lines(&ctx.frame(14 * SEC + 900 * MS, 1920, 1080, false)).is_empty());
    let long = |l: &Line| l.points.windows(2).map(|w| (w[1] - w[0]).len()).sum::<f32>();
    let len = |t: Us| {
        let f = ctx.frame(t, 1920, 1080, false);
        lines(&f).first().map_or(0.0, long)
    };
    assert!(len(15 * SEC + 400 * MS) > 20.0);
    assert!(len(15 * SEC + 800 * MS) > 1.5 * len(15 * SEC + 400 * MS));
    let f = ctx.frame(17 * SEC + 500 * MS, 1920, 1080, false);
    let (l, v) = (lines(&f), video(&f, SCREEN).unwrap());
    assert_eq!(
        l.iter().map(|l| l.arrow).collect::<Vec<_>>(),
        [false, false, true]
    );
    // The arrow points where it was drawn.
    assert!((*l[2].points.last().unwrap() - at(&v, Vec2::new(0.56, 0.36))).len() < 0.5);
    assert!((l[1].width - 0.035 * v.rect.h / v.uv.h).abs() < 0.1 && l[1].color.a < 0.5);

    let mut near = p.clone();
    near.zooms = vec![Zoom {
        span: Span::take(RECORDED, 14 * SEC, 19 * SEC),
        scale: 2.0,
        focus: ZoomFocus::Fixed {
            at: Vec2::new(0.5, 0.4),
        },
        ..Zoom::default()
    }];
    let ctx = SceneContext::new(Arc::new(near), &tel);
    let f = ctx.frame(17 * SEC + 500 * MS, 1920, 1080, false);
    let (z, v) = (lines(&f), video(&f, SCREEN).unwrap());
    assert!((z[1].width / l[1].width - 2.0).abs() < 0.01);
    assert!((*z[2].points.last().unwrap() - at(&v, Vec2::new(0.56, 0.36))).len() < 1.0);

    // A second cut out of the middle of the hand's movement jumps ahead in the drawing too.
    let mut cut = p;
    cut.clips = vec![
        Clip::take(RECORDED, 0, 15 * SEC + 200 * MS),
        Clip::take(RECORDED, 16 * SEC, 40 * SEC),
    ];
    let ctx = SceneContext::new(Arc::new(cut), &tel);
    let f = ctx.frame(15 * SEC + 250 * MS, 1920, 1080, false);
    assert_eq!(lines(&f).first().map(|l| long(l) > 700.0), Some(true));
}

#[test]
fn a_whiteboard_covers_the_recording_and_what_it_hides_stays_under_it() {
    let (p, tel) = demo::lesson();
    let ctx = SceneContext::new(Arc::new(p.clone()), &tel);
    let page = BoardStyle::Grid.background();
    let board = |f: &Frame| {
        let mut v = vec![];
        walk(&f.layers, &mut |d| {
            if let Draw::Shape(s) = d {
                if s.fill == Paint::Solid(page) {
                    v.push(s.clone());
                }
            }
        });
        v.first().cloned()
    };
    for (w, h) in [(1920, 1080), (1080, 1920)] {
        let f = ctx.frame(27 * SEC, w, h, false);
        let (b, v) = (board(&f).unwrap(), video(&f, SCREEN).unwrap());
        assert_eq!((b.rect, b.radius, b.opacity), (v.rect, v.radius, 1.0));
        // Drawn on it: two axes and the curve. The marks made before it are gone.
        assert_eq!(lines(&f).len(), 3);
        assert!(cursor(&f).is_some(), "the hand is still seen");
        let mut order = vec![];
        walk(&f.layers, &mut |d| match d {
            Draw::Video(v) if v.source.path == SCREEN && v.blur == 0.0 => order.push("screen"),
            Draw::Shape(s) if s.fill == Paint::Solid(page) => order.push("board"),
            Draw::Line(_) => order.push("ink"),
            Draw::Cursor(_) => order.push("cursor"),
            _ => {}
        });
        order.dedup();
        assert_eq!(order, ["screen", "board", "ink", "cursor"]);
    }
    for t in [19 * SEC, 31 * SEC] {
        assert!(board(&ctx.frame(t, 1920, 1080, false)).is_none());
    }
    // Under a title bar only the lower corners are round, and the board fades as one sheet.
    let mut framed = p;
    framed.canvas.frame = WindowFrame::Browser;
    let ctx = SceneContext::new(Arc::new(framed), &tel);
    let f = ctx.frame(20 * SEC + 80 * MS, 1920, 1080, false);
    let mut sheets = 0;
    walk(&f.layers, &mut |d| {
        if let Draw::Group(g) = d {
            sheets += 1;
            assert!(g.opacity > 0.0 && g.opacity < 1.0);
            assert!(matches!(&g.layers[1], Draw::Shape(s) if s.radius == 0.0));
        }
    });
    assert_eq!(sheets, 1);
}

#[test]
fn a_whiteboard_added_later_covers_what_was_drawn_on_the_screen() {
    use crate::ink::{InkPoint, InkStroke};
    let overlay = |start: Us, kind: OverlayKind| Overlay {
        span: Span::take(RECORDED, start, 20 * SEC),
        space: Space::Screen,
        kind,
        ..Overlay::default()
    };
    let ink = |start: Us, y: f32| {
        let points = [(0, 0.2), (SEC, 0.8)].map(|(t, x)| InkPoint { t, x, y }).to_vec();
        let strokes = vec![InkStroke {
            points,
            ..InkStroke::default()
        }];
        overlay(start, OverlayKind::Ink { strokes })
    };
    let style = BoardStyle::White;
    // The one drawn on the board comes first in the list: what counts is when.
    let ctx = plain(|p| {
        p.overlays = vec![
            ink(12 * SEC, 0.7),
            ink(5 * SEC, 0.3),
            overlay(10 * SEC, OverlayKind::Board { style }),
        ]
    });
    let order = |t: Us| {
        let mut v = vec![];
        walk(&ctx.frame(t, 1920, 1080, false).layers, &mut |d| match d {
            Draw::Shape(s) if s.fill == Paint::Solid(style.background()) => v.push("board"),
            Draw::Line(l) if l.points[0].y < 540.0 => v.push("screen ink"),
            Draw::Line(_) => v.push("board ink"),
            _ => {}
        });
        v
    };
    assert_eq!(order(8 * SEC), ["screen ink"]);
    assert_eq!(order(15 * SEC), ["screen ink", "board", "board ink"]);
}

#[test]
fn the_camera_shrinks_in_its_corner_while_zoomed() {
    let ctx = plain(|p| {
        p.zooms = vec![Zoom {
            span: Span::take(RECORDED, 5 * SEC, 10 * SEC),
            ..Zoom::default()
        }]
    });
    let cam = |t: Us| video(&ctx.frame(t, 1920, 1080, true), CAMERA).unwrap().rect;
    let (a, b) = (cam(SEC), cam(7 * SEC));
    assert!((b.w / a.w - 0.7).abs() < 1e-3);
    assert!((b.right() - a.right()).abs() < 0.01 && (b.bottom() - a.bottom()).abs() < 0.01);
}

#[test]
fn a_camera_with_another_shape_is_not_stretched() {
    let ctx = plain(|p| {
        p.takes[0].camera_width = 640;
        p.takes[0].camera_height = 480;
    });
    let v = video(&ctx.frame(SEC, 1920, 1080, true), CAMERA).unwrap();
    assert!((v.uv.w * 640.0 / (v.uv.h * 480.0) - v.rect.w / v.rect.h).abs() < 1e-3);
}

/// The camera's outline, its picture, and how opaque they are together.
fn outlined(f: &Frame) -> Option<(Shape, Video, f32)> {
    let pair = |l: &[Draw]| {
        l.windows(2).find_map(|w| match w {
            [Draw::Shape(s), Draw::Video(v)] if v.source.path == CAMERA => Some((s.clone(), v.clone())),
            _ => None,
        })
    };
    let alone = pair(&f.layers).map(|(s, v)| (s, v, 1.0));
    alone.or_else(|| {
        f.layers.iter().find_map(|d| match d {
            Draw::Group(g) => pair(&g.layers).map(|(s, v)| (s, v, g.opacity)),
            _ => None,
        })
    })
}
fn thickness((s, v, _): &(Shape, Video, f32)) -> f32 {
    let sides = [
        v.rect.x - s.rect.x,
        v.rect.y - s.rect.y,
        s.rect.right() - v.rect.right(),
        s.rect.bottom() - v.rect.bottom(),
    ];
    assert!(
        sides.iter().all(|w| (w - sides[0]).abs() < 0.01),
        "the same all around: {sides:?}"
    );
    sides[0]
}
const LAYOUTS: [CameraLayout; 4] = [
    CameraLayout::Corner {
        corner: Corner::BottomRight,
    },
    CameraLayout::Free {
        at: Vec2::new(0.3, 0.4),
    },
    CameraLayout::Split { camera_first: true },
    CameraLayout::Split { camera_first: false },
];

#[test]
fn a_camera_from_before_the_outlines_looks_the_same() {
    // Nothing of what came later is in the file.
    let camera = |shape: &str| {
        serde_json::from_value::<CameraStyle>(serde_json::json!({
            "enabled": true, "layout": {"type": "corner", "corner": "bottom_right"}, "shape": shape,
            "size": 0.24, "margin": 0.035, "mirror": true, "shadow": 0.5, "border": 0.0,
            "border_color": "#FFFFFF", "shrink_on_zoom": true
        }))
        .unwrap()
    };
    for (shape, w, radius) in [
        ("circle", 259.2, 129.6),
        ("rounded", 259.2, 51.84),
        ("wide", 460.8, 31.104),
    ] {
        let ctx = plain(|p| p.camera = camera(shape));
        let f = ctx.frame(SEC, 1920, 1080, false);
        let v = f.layers.iter().rev().find_map(|d| match d {
            Draw::Video(v) if v.source.path == CAMERA => Some(v.clone()),
            _ => None,
        });
        let expected = Video {
            uv: v.as_ref().unwrap().uv,
            radius,
            mirror: true,
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 12.96),
                blur: 20.736,
                spread: 0.0,
                color: Color::BLACK.alpha(0.3),
            }),
            ..Video::new(
                v.as_ref().unwrap().source.clone(),
                Rect::new(1920.0 - 37.8 - w, 1080.0 - 37.8 - 259.2, w, 259.2),
            )
        };
        let (a, b) = (
            numbers(&[Draw::Video(v.unwrap())]),
            numbers(&[Draw::Video(expected)]),
        );
        assert_eq!(a.0, b.0, "{shape}");
        assert!(
            a.1.iter().zip(&b.1).all(|(x, y)| (x - y).abs() < 1e-3),
            "{a:?} {b:?}"
        );
    }
}

#[test]
fn the_outline_shows_in_every_layout_except_when_the_camera_fills_the_video() {
    for fit in [ScreenFit::Contain, ScreenFit::SmartCrop] {
        for shape in [CameraShape::Circle, CameraShape::Rounded, CameraShape::Wide] {
            for corners in [None, Some(0.0), Some(1.0)] {
                for layout in LAYOUTS {
                    let with = |border: f32| {
                        plain(|p| {
                            p.canvas.fit = fit;
                            p.camera.layout = layout;
                            p.camera.shape = shape;
                            p.camera.corners = corners;
                            p.camera.border = border;
                        })
                        .frame(SEC, 1920, 1080, false)
                    };
                    let bare = video(&with(0.0), CAMERA).unwrap();
                    let o = outlined(&with(0.01)).unwrap_or_else(|| panic!("no outline in {layout:?}"));
                    assert!((thickness(&o) - 10.8).abs() < 0.01);
                    // It is as large as the camera was, and what is inside it did not move.
                    let same = covers(o.0.rect, bare.rect, 0.01) && covers(bare.rect, o.0.rect, 0.01);
                    assert!(same, "{:?} {:?}", o.0.rect, bare.rect);
                    assert_eq!((o.0.radius, o.0.shadow), (bare.radius, bare.shadow));
                    assert_eq!((o.1.shadow, o.1.stroke, o.2), (None, None, 1.0));
                    for q in [Vec2::new(0.3, 0.4), Vec2::new(0.6, 0.7)] {
                        assert!(at(&bare, q).dist(at(&o.1, q)) < 0.05, "{layout:?}");
                    }
                    let floats = matches!(layout, CameraLayout::Corner { .. } | CameraLayout::Free { .. });
                    if floats {
                        let round = match (shape, corners) {
                            (CameraShape::Circle, _) | (_, Some(1.0)) => 0.5,
                            (_, Some(k)) => k * 0.5,
                            (CameraShape::Rounded, None) => 0.2,
                            (CameraShape::Wide, None) => 0.12,
                        };
                        assert!((bare.radius - round * bare.rect.h).abs() < 1e-3);
                        assert!((o.1.radius - (bare.radius - 10.8).max(0.0)).abs() < 1e-3);
                    }
                }
            }
        }
    }
    let full = plain(|p| {
        p.camera.layout = CameraLayout::Full;
        p.camera.border = 0.02;
        p.camera.shadow = 1.0;
    })
    .frame(SEC, 1920, 1080, false);
    let v = video(&full, CAMERA).unwrap();
    assert!(outlined(&full).is_none());
    assert_eq!((v.stroke, v.shadow, v.radius), (None, None, 0.0));
}

#[test]
fn the_outline_and_the_shadow_fade_on_the_way_to_full_screen() {
    let ctx = plain(|p| {
        p.camera.border = 0.012;
        p.camera.corners = Some(0.0);
        p.camera.shape = CameraShape::Wide;
        p.camera_spans = vec![CameraSpan {
            id: "x".into(),
            span: Span::timeline(5 * SEC, 10 * SEC),
            layout: CameraLayout::Full,
            origin: Origin::Auto,
        }];
    });
    for (from, there) in [(5 * SEC, true), (10 * SEC, false)] {
        let (mut widths, mut shadows) = (vec![], vec![]);
        for i in 0..=43 {
            let f = ctx.frame(from + i * SEC / 60, 1920, 1080, false);
            let o = outlined(&f);
            widths.push(o.as_ref().map_or(0.0, thickness));
            let s = o.map_or_else(|| video(&f, CAMERA).unwrap().shadow, |o| o.0.shadow);
            shadows.push(s.map_or(0.0, |s| s.color.a));
        }
        if !there {
            widths.reverse();
            shadows.reverse();
        }
        for (v, all) in [(&widths, 12.96), (&shadows, 0.3)] {
            assert!((v[0] - all).abs() < 0.01 && v[43] < all * 0.01, "{v:?}");
            assert!(
                v.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] < all * 0.1),
                "{v:?}"
            );
        }
    }
}

#[test]
fn a_camera_that_appears_fades_as_one_with_its_outline() {
    let ctx = plain(|p| {
        p.camera.border = 0.01;
        p.camera_spans = vec![CameraSpan {
            id: "x".into(),
            span: Span::timeline(5 * SEC, 10 * SEC),
            layout: CameraLayout::Hidden,
            origin: Origin::Manual,
        }];
    });
    let mut before = 0.0;
    for i in 1..20 {
        let f = ctx.frame(10 * SEC + i * SEC / 60, 1920, 1080, false);
        let (s, v, k) = outlined(&f).expect("an outline while it comes in");
        assert_eq!((s.opacity, v.opacity), (1.0, 1.0), "only the two together");
        assert!(k >= before && k <= 1.0);
        before = k;
    }
    assert!(before > 0.9);
}

#[test]
fn a_dark_shadow_falls_and_a_light_one_shines_all_around() {
    let shadow = |c: u32| {
        let ctx = plain(|p| {
            p.camera.shadow_color = Color::hex(c);
            p.camera.border = 0.004;
            p.camera.border_color_to = Some(Color::hex(0x22D3EE));
        });
        let (s, ..) = outlined(&ctx.frame(SEC, 1920, 1080, false)).unwrap();
        assert!(matches!(s.fill, Paint::Linear { to, .. } if to == Color::hex(0x22D3EE)));
        s.shadow.unwrap()
    };
    for dark in [0x000000, 0x12152D, 0x330D06] {
        let s = shadow(dark);
        assert!(s.offset.y > s.blur * 0.5 && s.spread == 0.0, "{dark:06X}: {s:?}");
    }
    for light in [0xFFFFFF, 0x22D3EE, 0xFF5A36, 0x7C3AED] {
        let s = shadow(light);
        assert!(s.offset == Vec2::ZERO && s.spread > 0.0, "{light:06X}: {s:?}");
    }
}

#[test]
fn a_translucent_outline_lets_the_picture_through() {
    let ctx = plain(|p| {
        p.camera.border = 0.01;
        p.camera.border_color = Color::WHITE.alpha(0.5);
    });
    let f = ctx.frame(SEC, 1920, 1080, false);
    let v = video(&f, CAMERA).unwrap();
    assert!(outlined(&f).is_none());
    assert_eq!(v.stroke, Some((10.8, Color::WHITE.alpha(0.5))));
}

#[test]
fn clicks_and_pointer_follow_the_zoom() {
    let click = |effect| {
        plain(|p| {
            p.cursor.click = effect;
            p.zooms = vec![Zoom {
                span: Span::take(RECORDED, 6 * SEC, 12 * SEC),
                scale: 2.0,
                ..Zoom::default()
            }]
        })
    };
    let t = secs(8.1);
    let hit = demo::telemetry()[RECORDED].cursor_at(t).unwrap();
    for effect in [
        ClickEffect::Ripple,
        ClickEffect::Rings,
        ClickEffect::Burst,
        ClickEffect::Spotlight,
    ] {
        let ctx = click(effect);
        // On the click the pointer is exactly there.
        let f = ctx.frame(t, 1920, 1080, true);
        let v = video(&f, SCREEN).unwrap();
        assert!(cursor(&f).unwrap().at.dist(at(&v, hit)) < 0.5);
        let f = ctx.frame(t + 200 * MS, 1920, 1080, true);
        let v = video(&f, SCREEN).unwrap();
        let p = at(&v, hit);
        let mut found = false;
        walk(&f.layers, &mut |d| {
            found |= match d {
                Draw::Shape(s) => s.ellipse && s.rect.center().dist(p) < 1.0,
                Draw::Line(l) => l.points[0].dist(p) < 150.0,
                Draw::Spotlight(s) => s.rect.center().dist(cursor(&f).unwrap().at) < 1.0 && s.dim > 0.2,
                _ => false,
            }
        });
        assert!(found, "{effect:?}");
    }
    let f = click(ClickEffect::None).frame(t + 200 * MS, 1920, 1080, true);
    assert!(!f.layers.iter().any(|d| matches!(d, Draw::Shape(s) if s.ellipse)));
}

#[test]
fn window_frames_put_the_picture_under_a_bar() {
    for frame in [WindowFrame::MacLight, WindowFrame::MacDark, WindowFrame::Browser] {
        let ctx = plain(|p| p.canvas.frame = frame);
        let f = ctx.frame(SEC, 1920, 1080, true);
        let v = video(&f, SCREEN).unwrap();
        let c = v.corners.unwrap();
        assert!(c[0] == 0.0 && c[1] == 0.0 && c[2] > 0.0 && c[3] > 0.0);
        let dots = f
            .layers
            .iter()
            .filter(|d| matches!(d, Draw::Shape(s) if s.ellipse && s.rect.bottom() < v.rect.y));
        assert!(dots.count() >= 3, "traffic lights");
    }
}

// ------------------------------------------------------------------------------------------- captions

/// Text of the captions at `t`: the last block, by construction.
fn caption(ctx: &SceneContext, t: Us, w: u32, h: u32) -> Option<TextBlock> {
    let i = ctx.cues.partition_point(|c| c.start <= t).checked_sub(1)?;
    (t < ctx.cues[i].end).then(|| match ctx.frame(t, w, h, true).layers.pop() {
        Some(Draw::Text(t)) => t,
        d => panic!("{d:?}"),
    })
}

#[test]
fn a_picture_behind_the_recording_can_be_darkened() {
    let veil = |background: serde_json::Value| {
        let ctx = plain(|p| p.canvas.background = serde_json::from_value(background).unwrap());
        let f = ctx.frame(SEC, 1920, 1080, true);
        let at = f.layers.iter().position(|d| matches!(d, Draw::Image(_))).unwrap();
        match &f.layers[at + 1] {
            Draw::Shape(s) if s.rect == Rect::new(0.0, 0.0, 1920.0, 1080.0) => Some(s.fill),
            _ => None,
        }
    };
    let dark = serde_json::json!({"type": "image", "path": "a.jpg", "blur": 0.2, "dim": 0.4});
    assert_eq!(veil(dark), Some(Paint::Solid(Color::BLACK.alpha(0.4))));
    // As the projects were written before there was a choice.
    let before = serde_json::json!({"type": "image", "path": "a.jpg", "blur": 0.2});
    assert_eq!(veil(before), None);
}

#[test]
fn captions_are_readable_still_and_clear_of_camera_and_lower_thirds() {
    let templates = [
        CaptionTemplate::Classic,
        CaptionTemplate::Karaoke,
        CaptionTemplate::Pill,
        CaptionTemplate::Pop,
        CaptionTemplate::Reveal,
    ];
    let places = [
        CaptionPosition::Bottom,
        CaptionPosition::Top,
        CaptionPosition::Middle,
    ];
    for (aspect, w, h) in SIZES {
        for template in templates {
            for (position, corner) in
                places
                    .into_iter()
                    .zip([Corner::BottomRight, Corner::TopLeft, Corner::BottomLeft])
            {
                let ctx = demo_with(|p| {
                    p.canvas.aspect = aspect;
                    p.captions.template = template;
                    p.captions.position = position;
                    p.camera.layout = CameraLayout::Corner { corner };
                    p.camera_spans.clear();
                    p.zooms.clear();
                    p.clips.iter_mut().for_each(|c| c.transition = None);
                });
                assert!(ctx.cues.len() > 8);
                for cue in &ctx.cues {
                    let mut place = None;
                    for k in 0..4 {
                        let t = cue.start + (cue.end - cue.start - 1) * k / 3;
                        let b = caption(&ctx, t, w, h).unwrap();
                        assert_eq!(*place.get_or_insert(b.rect), b.rect, "moves while it is read");
                        let page = Rect::new(0.0, 0.0, w as f32, h as f32).inset(4.0);
                        // The type itself: `rect` has room to spare on the sides.
                        let text = string(&b);
                        let wide = text
                            .split('\n')
                            .map(|l| text::width(l, b.font, 800, b.size))
                            .fold(0.0, f32::max);
                        let ink = Rect::from_center(b.rect.center(), wide * 0.96, b.rect.h * 0.9);
                        assert!(covers(page, ink, 0.0), "{template:?} {ink:?}");
                        assert_eq!(text.split_whitespace().count(), cue.words.len());
                        let f = ctx.frame(t, w, h, true);
                        if let Some(v) = video(&f, CAMERA) {
                            let hit = intersect(v.rect, ink);
                            assert!(
                                hit.is_none(),
                                "{aspect:?} {template:?} {position:?} over the camera {hit:?}"
                            );
                        }
                        let cv = Size::new(w, h);
                        for r in overlays::lower_thirds(&ctx, TimeRange::new(t, t + 1), &cv) {
                            assert!(
                                intersect(r, ink).is_none(),
                                "{aspect:?} {template:?} over the lower third"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_caption_read_while_the_camera_grows_is_not_left_over_the_mouth() {
    let square = |f: &dyn Fn(&mut Project)| {
        plain(|p| {
            p.canvas.aspect = Aspect::Square;
            f(p)
        })
    };
    let rect = |ctx: &SceneContext, t: Us| caption(ctx, t, 1080, 1080).unwrap().rect;
    let alone = square(&|p| p.camera.enabled = false);
    // The small camera leaves no room at its side, and the caption goes above it; with the camera over or under the
    // screen it goes between them.
    for layout in [
        CameraStyle::default().layout,
        CameraLayout::Split { camera_first: false },
        CameraLayout::Split { camera_first: true },
    ] {
        let small = square(&|p| p.camera.layout = layout);
        let above = |c: &&Cue| {
            let up = rect(&alone, c.start).y - rect(&small, c.start).y;
            c.end - c.start > SEC && c.start > SEC && up > 50.0
        };
        let cues: Vec<&Cue> = small.cues.iter().filter(above).collect();
        assert!(cues.len() > 3, "{layout:?}: {}", cues.len());
        for cue in cues {
            let part = |k: Us| cue.start + (cue.end - cue.start) * k / 10;
            // Wherever it is the longest there is nothing under it: the mouth, or the small camera.
            for (from, to, full) in [
                (part(2), 40 * SEC, true),
                (part(8), 40 * SEC, false),
                (0, part(2), false),
                (0, part(8), true),
            ] {
                let ctx = square(&|p| {
                    p.camera.layout = layout;
                    p.camera_spans = vec![shows(from, to, CameraLayout::Full)];
                });
                let usual = rect(if full { &alone } else { &small }, cue.start);
                for t in [cue.start, part(5), cue.end - 1] {
                    assert_eq!(rect(&ctx, t), usual, "{layout:?}, {full} at {t}");
                }
            }
        }
    }
}

#[test]
fn each_template_marks_the_word_being_said() {
    let with = |template| demo_with(|p| p.captions.template = template);
    // While a word in the middle of a cue is being said.
    let when = |ctx: &SceneContext| {
        let c = &ctx.cues[2];
        let i = c.words.len() / 2;
        ((c.words[i].start + c.words[i].end) / 2, i)
    };
    let words = |b: &TextBlock| -> Vec<TextSpan> {
        b.spans
            .iter()
            .filter(|s| !s.text.trim().is_empty())
            .cloned()
            .collect()
    };
    let brand = demo::project().brand.primary;

    let ctx = with(CaptionTemplate::Classic);
    let b = caption(&ctx, when(&ctx).0, 1920, 1080).unwrap();
    assert_eq!(b.spans.len(), 1);

    let ctx = with(CaptionTemplate::Karaoke);
    let (t, i) = when(&ctx);
    for (n, s) in words(&caption(&ctx, t, 1920, 1080).unwrap()).iter().enumerate() {
        assert_eq!((s.color.g - brand.g).abs() < 0.01, n == i, "{n} {i}");
    }
    let ctx = with(CaptionTemplate::Pill);
    let (t, i) = when(&ctx);
    for (n, s) in words(&caption(&ctx, t, 1920, 1080).unwrap()).iter().enumerate() {
        assert_eq!(s.pill.is_some(), n == i);
    }
    for template in [CaptionTemplate::Pop, CaptionTemplate::Reveal] {
        let ctx = with(template);
        let (t, i) = when(&ctx);
        let v = words(&caption(&ctx, t, 1920, 1080).unwrap());
        assert!(v[0].opacity == 1.0 && v[i].opacity > 0.1);
        assert!(
            v[i + 1..].iter().all(|s| s.opacity == 0.0),
            "{template:?} shows what was not said yet"
        );
    }
    let ctx = demo_with(|p| p.captions.uppercase = true);
    let s = string(&caption(&ctx, ctx.cues[0].start, 1920, 1080).unwrap());
    assert_eq!(s, s.to_uppercase());
    // Left out on request, and when turned off.
    let t = ctx.cues[2].start;
    assert!(ctx.frame(t, 1920, 1080, false).layers.len() < ctx.frame(t, 1920, 1080, true).layers.len());
}

#[test]
fn a_huge_word_shrinks_instead_of_leaving_the_picture() {
    let mut ctx = plain(|p| p.captions.size = 0.12);
    let word = |s: &str| CueWord {
        text: s.into(),
        start: SEC,
        end: 2 * SEC,
    };
    ctx.set_cues(vec![Cue {
        start: SEC,
        end: 3 * SEC,
        words: vec![
            word("inconstitucionalissimamente"),
            word("otorrinolaringologista"),
            word("  "),
            word(""),
        ],
        lines: vec![0, 1, 77],
    }]);
    let b = caption(&ctx, 2 * SEC, 1080, 1920).unwrap();
    assert!(text::width("inconstitucionalissimamente", b.font, 700, b.size) < 1080.0 * 0.9);
}

// ----------------------------------------------------------------------------------- keys and overlays

#[test]
fn key_badges_count_repetitions_and_stay_clear_of_captions() {
    let ctx = plain(|p| p.keys.position = CaptionPosition::Bottom);
    let has = |t: f64, s: &str| {
        texts(&ctx.frame(secs(t), 1920, 1080, true))
            .iter()
            .any(|b| string(b) == s)
    };
    assert!(has(24.5, "Ctrl") && has(24.5, "K") && !has(23.9, "K") && !has(26.0, "K"));
    assert!(has(29.2, "P") && !has(29.2, "×2") && has(29.7, "×2"));
    let f = ctx.frame(secs(29.7), 1920, 1080, true);
    let cap = texts(&f).into_iter().find(|b| string(b) == "Shift").unwrap().rect;
    for r in captions::areas(
        &ctx,
        TimeRange::new(secs(29.7), secs(29.8)),
        &Size::new(1920, 1080),
        4,
    ) {
        assert!(intersect(r, cap).is_none());
    }
}

#[test]
fn every_overlay_appears_moves_with_its_space_and_leaves() {
    let kinds = |rect: Rect| {
        vec![
            OverlayKind::Text {
                rect,
                text: "Olá, mundo".into(),
                style: TextStyle::default(),
            },
            OverlayKind::LowerThird {
                title: "Nome".into(),
                subtitle: "Cargo".into(),
                right: true,
            },
            OverlayKind::Callout {
                at: rect.at(Vec2::new(0.0, 0.0)),
                label_at: rect.at(Vec2::new(1.0, 1.0)),
                text: "Aqui".into(),
            },
            OverlayKind::Arrow {
                from: rect.at(Vec2::ZERO),
                to: rect.at(Vec2::new(1.0, 1.0)),
                color: None,
                width: 0.01,
            },
            OverlayKind::Outline {
                rect,
                color: None,
                width: 0.01,
                ellipse: true,
            },
            OverlayKind::Spotlight { rect, dim: 0.5 },
            OverlayKind::Image {
                rect,
                path: "x.png".into(),
                radius: 0.1,
            },
            OverlayKind::Step {
                at: rect.center(),
                number: 7,
            },
            OverlayKind::ProgressBar {
                top: true,
                color: None,
            },
            OverlayKind::Highlight(Highlight {
                text: "Salve antes de fechar".into(),
                ..Highlight::default()
            }),
            OverlayKind::Highlight(Highlight {
                look: HighlightLook::Number,
                text: "38%".into(),
                full: true,
                ..Highlight::default()
            }),
            OverlayKind::Motion {
                rect,
                scene: demo::project()
                    .overlays
                    .iter()
                    .find_map(|o| match &o.kind {
                        OverlayKind::Motion { scene, .. } => Some(scene.clone()),
                        _ => None,
                    })
                    .unwrap(),
            },
        ]
    };
    let anims = [
        AnimationKind::None,
        AnimationKind::Fade,
        AnimationKind::Rise,
        AnimationKind::Pop,
        AnimationKind::SlideLeft,
        AnimationKind::SlideRight,
        AnimationKind::Draw,
    ];
    let rect = Rect::new(0.3, 0.3, 0.2, 0.2);
    for space in [Space::Canvas, Space::Screen] {
        for kind in kinds(rect) {
            for anim in anims {
                let make = |on: bool| {
                    plain(|p| {
                        p.camera.enabled = false;
                        p.captions.enabled = false;
                        p.cursor.visible = false;
                        p.zooms = vec![Zoom {
                            span: Span::take(RECORDED, 4 * SEC, 9 * SEC),
                            focus: ZoomFocus::Fixed { at: rect.center() },
                            ..Zoom::default()
                        }];
                        if on {
                            let a = Animation {
                                kind: anim,
                                duration: 400 * MS,
                            };
                            p.overlays = vec![Overlay {
                                span: Span::take(RECORDED, 2 * SEC, 8 * SEC),
                                space,
                                kind: kind.clone(),
                                enter: a,
                                exit: a,
                                ..Overlay::default()
                            }];
                        }
                    })
                };
                let (ctx, without) = (make(true), make(false));
                let extra = |t: Us| {
                    let count = |c: &SceneContext| {
                        let mut n = 0;
                        walk(&c.frame(t, 1920, 1080, true).layers, &mut |_| n += 1);
                        n
                    };
                    count(&ctx) - count(&without)
                };
                assert_eq!(extra(2 * SEC - 1), 0);
                assert!(extra(3 * SEC) > 0, "{kind:?} {anim:?}");
                assert_eq!(extra(8 * SEC), 0);
                // No flash: the first and the last instants are nearly invisible unless told not to animate.
                if !matches!(anim, AnimationKind::None) {
                    for t in [2 * SEC, 8 * SEC - 1] {
                        numbers(&ctx.frame(t, 1920, 1080, true).layers);
                    }
                }
            }
        }
    }
    // One stuck to the recording grows with it; one of the canvas does not.
    let outline = |space, t| {
        let ctx = plain(|p| {
            p.zooms = vec![Zoom {
                span: Span::take(RECORDED, 4 * SEC, 9 * SEC),
                scale: 2.0,
                focus: ZoomFocus::Fixed { at: rect.center() },
                ..Zoom::default()
            }];
            p.overlays = vec![Overlay {
                span: Span::take(RECORDED, 2 * SEC, 8 * SEC),
                space,
                kind: OverlayKind::Outline {
                    rect,
                    color: Some(Color::hex(0x123456)),
                    width: 0.01,
                    ellipse: false,
                },
                ..Overlay::default()
            }];
        });
        let f = ctx.frame(t, 1920, 1080, true);
        let mut r = None;
        walk(&f.layers, &mut |d| {
            if let Draw::Shape(s) = d {
                if s.stroke.is_some_and(|s| s.1 == Color::hex(0x123456)) {
                    r = Some(s.rect);
                }
            }
        });
        (r.unwrap(), video(&f, SCREEN).unwrap())
    };
    let (a, b) = (outline(Space::Canvas, 3 * SEC), outline(Space::Canvas, 6 * SEC));
    assert_eq!(a.0, b.0);
    let (r, v) = outline(Space::Screen, 6 * SEC);
    assert!(at(&v, Vec2::new(0.3, 0.3)).dist(Vec2::new(r.x, r.y)) < 0.5);
    assert!(at(&v, Vec2::new(0.5, 0.5)).dist(Vec2::new(r.right(), r.bottom())) < 0.5);
}

#[test]
fn the_name_tag_goes_beside_the_camera_in_the_same_corner() {
    for (aspect, w, h) in SIZES {
        for (right, corner) in [(false, Corner::BottomLeft), (true, Corner::BottomRight)] {
            let ctx = plain(|p| {
                p.canvas.aspect = aspect;
                p.camera.layout = CameraLayout::Corner { corner };
                p.overlays = vec![Overlay {
                    span: Span::timeline(SEC, 6 * SEC),
                    kind: OverlayKind::LowerThird {
                        title: "Maria Aparecida dos Santos".into(),
                        subtitle: "Coordenadora de produto".into(),
                        right,
                    },
                    ..Overlay::default()
                }];
            });
            let cam = video(&ctx.frame(3 * SEC, w, h, true), CAMERA).unwrap().rect;
            let r = overlays::lower_thirds(&ctx, TimeRange::new(3 * SEC, 4 * SEC), &Size::new(w, h))[0];
            assert!(intersect(cam, r).is_none(), "{aspect:?} {cam:?} {r:?}");
            assert!(covers(Rect::new(0.0, 0.0, w as f32, h as f32), r, 0.0), "{r:?}");
        }
    }
}

#[test]
fn the_progress_bar_ends_full() {
    let ctx = demo_with(|_| {});
    let filled = |t: Us| {
        let mut x = 0.0f32;
        for d in &ctx.frame(t, 1920, 1080, false).layers {
            if let Draw::Shape(s) = d {
                let bar = s.rect.h < 9.0 && s.rect.bottom() > 1079.0;
                if bar && matches!(s.fill, Paint::Solid(c) if c == ctx.project.brand.primary) {
                    x = x.max(s.rect.right());
                }
            }
        }
        x / 1920.0
    };
    let half = filled(ctx.duration() / 2);
    assert!((half - 0.5).abs() < 0.01, "{half}");
    assert!(filled(ctx.duration() - 500 * MS) > 0.98);
}

// --------------------------------------------------------------------------------- cards, transitions

const CARDS: [CardTemplate; 5] = [
    CardTemplate::Rise,
    CardTemplate::Sweep,
    CardTemplate::Typewriter,
    CardTemplate::Burst,
    CardTemplate::Minimal,
];

#[test]
fn cards_show_all_their_text_inside_every_canvas() {
    let long =
        "Como preparar o ambiente de desenvolvimento e publicar a primeira versão do aplicativo sem dor";
    for (_, w, h) in SIZES {
        for template in CARDS {
            for (title, len) in [("Instalação", 3 * SEC), (long, 4 * SEC), (long, 900 * MS)] {
                let card = Card {
                    template,
                    title: title.into(),
                    subtitle: "Tudo o que você precisa saber para começar hoje mesmo".into(),
                    kicker: "Capítulo 1".into(),
                    background: None,
                };
                let ctx = demo_with(|p| p.clips = vec![Clip::card(card, len)]);
                let f = ctx.frame(len - 1, w, h, true);
                let mut said = String::new();
                for b in texts(&f) {
                    let text = string(b);
                    let wide = text
                        .split('\n')
                        .map(|l| text::width(l, b.font, 800, b.size))
                        .fold(0.0, f32::max);
                    let x = match b.align {
                        Align::Left => b.rect.x,
                        Align::Center => b.rect.center().x - wide / 2.0,
                        Align::Right => b.rect.right() - wide,
                    };
                    let r = Rect::new(x, b.rect.y, wide * 0.97, b.rect.h);
                    let page = Rect::new(0.0, 0.0, w as f32, h as f32);
                    assert!(covers(page, r, 1.0), "{template:?} {w}x{h}: {text} {r:?}");
                    assert!(
                        b.opacity > 0.6,
                        "{template:?} not there at the end: {text} {}",
                        b.opacity
                    );
                    assert!(b.spans.iter().all(|s| s.opacity > 0.9 && s.scale > 0.95));
                    said += &text;
                    said += " ";
                }
                let words: Vec<&str> = said.split_whitespace().collect();
                for w in title.split(' ') {
                    assert!(words.contains(&w), "{template:?} lost {w}: {said}");
                }
                assert!(said.contains("Capítulo 1") && said.contains("começar"));
            }
        }
    }
}

#[test]
fn cards_begin_empty_keep_moving_and_leave_before_a_plain_cut() {
    for template in CARDS {
        let card = Clip::card(
            Card {
                template,
                title: "Um título bom".into(),
                subtitle: "e um subtítulo".into(),
                ..Card::default()
            },
            4 * SEC,
        );
        let ctx = demo_with(|p| p.clips = vec![card.clone(), Clip::take(IMPORTED, 0, 4 * SEC)]);
        let seen = |t: Us| {
            texts(&ctx.frame(t, 1920, 1080, true))
                .iter()
                .map(|b| {
                    b.opacity
                        * b.spans
                            .iter()
                            .filter(|s| !s.text.trim().is_empty())
                            .map(|s| s.opacity)
                            .sum::<f32>()
                })
                .sum::<f32>()
        };
        assert!(seen(0) < 0.05, "{template:?} {}", seen(0));
        assert!(seen(3 * SEC) > 1.5);
        assert!(seen(4 * SEC - 10 * MS) < 0.05, "{template:?} does not leave");
        // Secondary movement: two moments of the reading time are not the same picture.
        assert!(ctx.frame(3 * SEC, 1920, 1080, true) != ctx.frame(3 * SEC + 300 * MS, 1920, 1080, true));
    }
}

#[test]
fn card_text_reads_on_any_background() {
    for color in [
        Color::WHITE,
        Color::hex(0xFFE680),
        Color::BLACK,
        Color::hex(0xFF5A36),
    ] {
        for template in [
            CardTemplate::Rise,
            CardTemplate::Sweep,
            CardTemplate::Burst,
            CardTemplate::Minimal,
        ] {
            let ctx = demo_with(|p| {
                p.clips = vec![Clip::card(
                    Card {
                        template,
                        title: "Legível".into(),
                        background: Some(Background::Solid { color }),
                        ..Card::default()
                    },
                    3 * SEC,
                )]
            });
            let f = ctx.frame(2 * SEC, 1920, 1080, true);
            let t = texts(&f)
                .into_iter()
                .find(|t| string(t).contains("Legível"))
                .unwrap();
            let (a, b) = (t.spans[0].color.luminance() + 0.05, color.luminance() + 0.05);
            assert!(a.max(b) / a.min(b) >= 3.0, "{template:?} on {color:?}");
        }
    }
}

#[test]
fn transitions_start_on_the_old_frame_and_end_on_the_new_one() {
    use TransitionKind::*;
    for kind in [Crossfade, DipToBlack, SlideLeft, SlideUp, ZoomThrough, Wipe] {
        let ctx = demo_with(|p| {
            p.clips = vec![
                Clip::take(RECORDED, 0, 4 * SEC),
                Clip {
                    transition: Some(Transition { kind, duration: SEC }),
                    ..Clip::take(IMPORTED, 0, 4 * SEC)
                },
            ];
            p.overlays.clear();
        });
        let videos = |t: Us| ctx.frame(t, 1920, 1080, false).videos();
        // Frozen on the last frame, whatever the instant.
        let last = VideoRef {
            path: SCREEN.into(),
            t: 4 * SEC - 1,
        };
        for ms in [0, 200, 400] {
            assert!(videos(4 * SEC + ms * MS).contains(&last), "{kind:?} at {ms}");
        }
        assert!(videos(4 * SEC + 800 * MS)
            .iter()
            .any(|v| v.path == "demo/importado.mp4"));
        assert!(!videos(5 * SEC).iter().any(|v| v.path == SCREEN));
        for i in 0..=60 {
            numbers(&ctx.frame(4 * SEC + i * SEC / 60, 1920, 1080, true).layers);
        }
        // Without one, a plain cut; and the first clip of all has nothing before it.
        let ctx = demo_with(|p| {
            p.clips = vec![Clip {
                transition: Some(Transition { kind, duration: SEC }),
                ..Clip::take(RECORDED, 0, 4 * SEC)
            }]
        });
        assert!(!ctx.frame(0, 1920, 1080, false).layers.is_empty());
    }
}

// --------------------------------------------------------------------------------- hostile documents

#[test]
fn empty_and_broken_documents_still_give_a_picture() {
    let empty = SceneContext::new(Arc::new(Project::default()), &TelemetryMap::new());
    assert_eq!(
        (empty.duration(), empty.frame(SEC, 1280, 720, true).layers.len()),
        (0, 1)
    );
    let sizes = [(0, 0), (1, 1), (u32::MAX, 3), (16, 9000)];
    let ctx = demo_with(|_| {});
    for (w, h) in sizes {
        for i in 0..40 {
            numbers(&ctx.frame(i * ctx.duration() / 40, w, h, true).layers);
        }
    }
    // Clips that point nowhere, no telemetry, files without a name.
    let mut p = demo::project();
    p.takes[0].screen.path.clear();
    p.takes[1].camera = Some(MediaRef::default());
    p.clips.push(Clip::take("nada", 0, SEC));
    let ctx = SceneContext::new(Arc::new(p), &TelemetryMap::new());
    for i in 0..60 {
        numbers(&ctx.frame(i * ctx.duration() / 60, 1920, 1080, true).layers);
    }
}

/// Paths of all the numbers of a JSON value.
fn leaves(v: &serde_json::Value, at: String, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Number(_) => out.push(at),
        serde_json::Value::Array(a) => a
            .iter()
            .enumerate()
            .for_each(|(i, v)| leaves(v, format!("{at}/{i}"), out)),
        serde_json::Value::Object(o) => o.iter().for_each(|(k, v)| leaves(v, format!("{at}/{k}"), out)),
        _ => {}
    }
}

#[test]
fn no_number_of_the_document_can_break_a_frame() {
    no_number_breaks(demo::project(), 300);
    let (mut p, _) = demo::lesson();
    for o in &mut p.overlays {
        if let OverlayKind::Ink { strokes } = &mut o.kind {
            strokes.iter_mut().for_each(|s| s.points.truncate(4));
        }
    }
    p.camera.border = 0.01;
    p.camera.border_color_to = Some(Color::BLACK);
    p.camera.corners = Some(0.3);
    no_number_breaks(p, 140);
}
fn no_number_breaks(mut p: Project, least: usize) {
    // The transcript belongs to the captions.
    p.takes[0].transcript = None;
    let doc = serde_json::to_value(&p).unwrap();
    let mut paths = vec![];
    leaves(&doc, String::new(), &mut paths);
    assert!(paths.len() > least, "{}", paths.len());
    let bad = [
        serde_json::json!(1e300),
        serde_json::json!(-1e300),
        serde_json::json!(0),
        serde_json::json!(i64::MAX),
        serde_json::json!(i64::MIN),
        serde_json::json!(-1),
    ];
    let tele = demo::telemetry();
    let mut tried = 0;
    for (i, path) in paths.iter().enumerate() {
        for k in 0..2 {
            let mut d = doc.clone();
            *d.pointer_mut(path).unwrap() = bad[(i + k * 3 + i / 6) % bad.len()].clone();
            let Ok(p) = serde_json::from_value::<Project>(d) else {
                continue;
            };
            let ctx = SceneContext::new(Arc::new(p), &tele);
            for n in 0..6 {
                numbers(
                    &ctx.frame(ctx.duration() / 6 * n + 77 * MS, 1920, 1080, true)
                        .layers,
                );
            }
            tried += 1;
        }
    }
    assert!(tried > least, "{tried}");
}

#[test]
fn numbers_that_json_cannot_hold_are_replaced() {
    let nan = f32::NAN;
    let ctx = demo_with(|p| {
        p.canvas.padding = nan;
        p.canvas.radius = f32::INFINITY;
        p.canvas.background = Background::Mesh {
            colors: vec![Color::rgba(nan, 2.0, -1.0, nan)],
            speed: nan,
        };
        p.brand.primary = Color::rgba(nan, nan, nan, nan);
        p.takes[0].crop = Rect::new(nan, 0.0, 0.0, -3.0);
        p.zooms[0].scale = nan;
        p.zooms[1].focus = ZoomFocus::Fixed {
            at: Vec2::new(nan, nan),
        };
        p.camera.size = nan;
        p.cursor.size = nan;
        p.cursor.smoothing = nan;
        p.captions.size = nan;
        p.clips[1].speeds[0].speed = f64::NAN;
        for o in &mut p.overlays {
            o.opacity = nan;
            if let OverlayKind::Motion { rect, scene } = &mut o.kind {
                rect.w = nan;
                for l in &mut scene.layers {
                    l.position.iter_mut().for_each(|k| k.t = nan);
                    l.scale.iter_mut().for_each(|k| k.v = nan);
                }
            }
        }
    });
    for i in 0..200 {
        numbers(&ctx.frame(i * ctx.duration() / 200, 1920, 1080, true).layers);
    }
}

#[test]
fn a_good_document_is_left_as_it_is() {
    let p = Arc::new(demo::project());
    let ctx = SceneContext::new(p.clone(), &demo::telemetry());
    assert!(Arc::ptr_eq(&p, &ctx.project));
    assert_eq!(demo::project(), *p, "the demonstration is always the same");
}

// ------------------------------------------------------------------------------------------- speed

/// Half an hour with 200 cuts, 90 zooms, 600 clicks and telemetry at 60 Hz.
fn long() -> (Project, TelemetryMap) {
    let len = 1800 * SEC;
    let mut p = demo::project();
    p.takes[0].duration = len;
    p.takes[0].transcript = None;
    // Somebody restless in front of the camera.
    let faces = (0..1800).map(|i| FaceAt {
        t: i * SEC,
        at: Rect::new(0.2 + (i / 10 % 3) as f32 * 0.2, 0.3, 0.17, 0.3),
    });
    p.takes[0].faces = Some(faces.collect());
    let mut clip = Clip::take(RECORDED, 0, len);
    clip.cuts = (0..200)
        .map(|i| Cut::new(i * 9 * SEC + 4 * SEC, i * 9 * SEC + 5 * SEC, CutReason::Silence))
        .collect();
    p.clips = vec![clip];
    p.zooms = (0..90)
        .map(|i| Zoom {
            span: Span::take(RECORDED, i * 20 * SEC, i * 20 * SEC + 8 * SEC),
            ..Zoom::default()
        })
        .collect();
    let mut tele = (*demo::telemetry()[RECORDED]).clone();
    let short = tele.clone();
    let lap = 40 * SEC;
    for n in 1..45 {
        tele.cursor
            .extend(short.cursor.iter().map(|c| crate::telemetry::CursorSample {
                t: c.t + n * lap,
                ..*c
            }));
        tele.clicks
            .extend(short.clicks.iter().map(|c| crate::telemetry::Click {
                t: c.t + n * lap,
                up: c.up + n * lap,
                ..*c
            }));
    }
    (p, HashMap::from([(RECORDED.to_string(), Arc::new(tele))]))
}

#[test]
fn building_and_drawing_are_fast() {
    // Four times looser without optimisation, and the best of several runs: the machine may be busy.
    let slack = if cfg!(debug_assertions) { 4 } else { 1 };
    let best = |f: &mut dyn FnMut()| {
        (0..7)
            .map(|_| {
                let t = Instant::now();
                f();
                t.elapsed()
            })
            .min()
            .unwrap()
    };
    for fit in [ScreenFit::Contain, ScreenFit::SmartCrop] {
        let (mut p, tele) = long();
        p.canvas.fit = fit;
        p.canvas.aspect = Aspect::Vertical;
        let p = Arc::new(p);
        let took = best(&mut || {
            SceneContext::new(p.clone(), &tele);
        });
        eprintln!("SceneContext::new, 30 min, {fit:?}: {took:?}");
        assert!(took.as_millis() < 100 * slack, "{took:?}");
        let mut ctx = SceneContext::new(p.clone(), &tele);
        let word = |t: Us| CueWord {
            text: "palavra".into(),
            start: t,
            end: t + 300 * MS,
        };
        ctx.set_cues(
            (0..700)
                .map(|i| Cue {
                    start: i * 2 * SEC,
                    end: i * 2 * SEC + 2 * SEC,
                    words: (0..7).map(|k| word(i * 2 * SEC + k * 300 * MS)).collect(),
                    lines: vec![0, 4],
                })
                .collect(),
        );
        let n = 300;
        let took = best(&mut || {
            for i in 0..n {
                std::hint::black_box(ctx.frame(i * ctx.duration() / n, 1080, 1920, true));
            }
        }) / n as u32;
        eprintln!("frame, 30 min, {fit:?}: {took:?}");
        assert!(took.as_micros() < 100 * slack, "{took:?}");
    }
    let ctx = demo_with(|_| {});
    let took = best(&mut || {
        for i in 0..300 {
            std::hint::black_box(ctx.frame(i * ctx.duration() / 300, 1920, 1080, true));
        }
    }) / 300;
    eprintln!("frame, demonstration: {took:?}");
    assert!(took.as_micros() < 100 * slack, "{took:?}");
}
