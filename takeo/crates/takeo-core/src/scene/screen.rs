//! The recording on its page: background, window, hidden areas, pointer, clicks and the camera.

use super::draw::*;
use super::ease;
use super::overlays::{screen_boards, screen_overlays, Place};
use super::view::{blur_length, View};
use super::xform::*;
use super::{ClipKind, SceneContext};
use crate::geom::{Color, Rect, Vec2};
use crate::model::{Background, ClickEffect, OverlayKind, RedactMode, Take, WindowFrame};
use crate::time::{to_secs, Us, MS, SEC};
use crate::timeline::Segment;

const INK: Color = Color::hex(0x0B0D12);

/// Time inside the file for an instant of the recording. Before its first frame, the first frame.
pub fn file_time(src: Us, offset: Us) -> Us {
    src.saturating_sub(offset).max(0)
}
fn screen_ref(take: &Take, src: Us) -> VideoRef {
    VideoRef {
        path: take.screen.path.clone(),
        t: file_time(src, take.screen.offset),
    }
}
/// `aspect` cropped to fill `rect`, in 0..1 of the source.
fn cover(aspect: f32, rect: Rect) -> Rect {
    let r = rect.w / rect.h.max(1e-3) / aspect.max(1e-3);
    Rect::UNIT.sub(Rect::from_center(
        Vec2::new(0.5, 0.5),
        r.min(1.0),
        (1.0 / r).min(1.0),
    ))
}

/// Everything a take shows at `t`, in segment `i`.
pub fn take_layers(
    ctx: &SceneContext,
    i: usize,
    seg: &Segment,
    take: &Take,
    t: Us,
    cv: &Canvas,
) -> Vec<Draw> {
    let mut out = vec![];
    let Some(view) = ctx.view(i, t, cv) else {
        background(ctx, &ctx.project.canvas.background, t, cv, &mut out);
        return out;
    };
    let src = seg.to_source(t);
    let cam = view
        .cam
        .filter(|c| c.opacity > 0.0 && c.rect.w > 0.5 && c.rect.h > 0.5);
    let hidden = cam.is_some_and(|c| c.opacity >= 1.0 && c.round <= 0.0 && covers(c.rect, cv.rect(), 0.01));
    if !hidden {
        let mut front = vec![];
        if !take.screen.path.is_empty() {
            screen(ctx, i, take, src, t, &view, cv, &mut front);
        }
        // A window that covers the page saves drawing it, except when an effect may let its edges through.
        let effect = front.iter().any(|d| matches!(d, Draw::Group(_)));
        if effect || front.is_empty() || !covers(grow(view.visible, -view.radius), cv.rect(), 0.01) {
            background(ctx, &ctx.project.canvas.background, t, cv, &mut out);
        }
        out.append(&mut front);
    }
    if let (Some(c), Some(media)) = (cam, &take.camera) {
        let style = &ctx.project.camera;
        let short = c.rect.w.min(c.rect.h);
        out.push(Draw::Video(Video {
            uv: cover(take.camera_aspect(), c.rect),
            radius: c.round * short,
            mirror: style.mirror,
            shadow: (style.shadow * c.bubble > 0.0).then(|| Shadow {
                offset: Vec2::new(0.0, short * 0.05),
                blur: short * 0.08,
                spread: 0.0,
                color: Color::BLACK.alpha(0.6 * style.shadow * c.bubble),
            }),
            stroke: (style.border > 0.0 && c.round > 0.0)
                .then_some((style.border * cv.s, style.border_color)),
            opacity: c.opacity,
            ..Video::new(
                VideoRef {
                    path: media.path.clone(),
                    t: file_time(src, media.offset),
                },
                c.rect,
            )
        }));
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn screen(
    ctx: &SceneContext,
    i: usize,
    take: &Take,
    src: Us,
    t: Us,
    view: &View,
    cv: &Canvas,
    out: &mut Vec<Draw>,
) {
    let canvas = &ctx.project.canvas;
    let framed = view.bar > 0.0 && canvas.frame != WindowFrame::None;
    // Outside its pane nothing may be drawn on the page or on the camera next to it.
    let clipped = view.overflow < 0.999 && !covers(view.visible, cv.rect(), 0.01);
    let height = ease::lerp(1.0, view.zoom, view.overflow) * cv.s;
    let shadow = (view.shadow > 0.0).then(|| Shadow {
        offset: Vec2::new(0.0, height * 0.02),
        blur: height * 0.032,
        spread: 0.0,
        color: Color::BLACK.alpha(0.62 * view.shadow),
    });
    let mut layers = vec![];
    if let (true, Some(_)) = (clipped, shadow) {
        out.push(Draw::Shape(Shape {
            shadow,
            ..fill(view.window, view.radius, INK)
        }));
    }
    let shadow = shadow.filter(|_| !clipped);
    if framed {
        title_bar(canvas.frame, view, shadow, &mut layers);
    }
    layers.push(Draw::Video(Video {
        uv: view.uv(),
        radius: view.radius,
        corners: framed.then_some([0.0, 0.0, view.radius, view.radius]),
        shadow: shadow.filter(|_| !framed),
        // A hairline of light keeps a dark window apart from a dark page.
        stroke: (view.radius > 0.0 && !framed).then_some((height * 0.0011, Color::WHITE.alpha(0.12))),
        ..Video::new(screen_ref(take, src), view.visible)
    }));
    redactions(ctx, t, view.full, view.visible, view.unit, cv, &mut layers);
    let place = Place {
        area: view.full,
        unit: view.unit,
        cv: *cv,
    };
    screen_boards(ctx, t, view, &place, &mut layers);
    screen_overlays(ctx, t, &place, &mut layers);
    pointer(ctx, i, t, view, cv, &mut layers);
    if clipped {
        layers = vec![Draw::Group(Group {
            layers,
            clip: Some((view.window, view.radius)),
            ..Group::default()
        })];
    }

    // Exposure of half a frame, as a film camera. Next to a cut there is no "before".
    let exposure = 500_000 / ctx.project.export.fps.clamp(10, 120) as Us;
    let blur = ctx
        .view_before(i, t, exposure, cv)
        .map(|b| view.motion_from(&b, cv))
        .filter(|b| !clipped && blur_length(b, cv) > cv.s * 0.0006);
    let tilted = view.tilt.len() > 0.01;
    if !tilted && blur.is_none() {
        out.append(&mut layers);
        return;
    }
    let mut scale = 1.0;
    if tilted {
        // Turned, the far side comes inside the frame: more than the canvas has to be drawn for it to reach
        // the edges.
        let side = |deg: f32| {
            let a = deg.to_radians().abs();
            (1.0 + 0.5 * a.sin()) / a.cos().max(0.5)
        };
        scale = side(view.tilt.x) * side(view.tilt.y);
        transform_all(&mut layers, cv.center(), 1.0 / scale, Vec2::ZERO);
    }
    out.push(Draw::Group(Group {
        layers,
        tilt: if tilted { view.tilt } else { Vec2::ZERO },
        scale,
        blur: blur.unwrap_or_default(),
        ..Group::default()
    }));
}

fn title_bar(frame: WindowFrame, view: &View, shadow: Option<Shadow>, out: &mut Vec<Draw>) {
    let (page, line, ink) = match frame {
        WindowFrame::MacDark => (Color::hex(0x2A2C33), Color::hex(0x1B1C21), Color::hex(0x9DA1AC)),
        _ => (Color::hex(0xECEDF1), Color::hex(0xD3D5DC), Color::hex(0x80848F)),
    };
    let (w, bar) = (view.window, view.bar);
    out.push(Draw::Shape(Shape {
        shadow,
        ..fill(w, view.radius, page)
    }));
    let y = w.y + bar / 2.0;
    let r = bar
        * if frame == WindowFrame::Browser {
            0.115
        } else {
            0.16
        };
    let step = r * 3.4;
    for (i, c) in [0xFF5F57, 0xFEBC2E, 0x28C840].into_iter().enumerate() {
        let x = w.x + bar * 0.55 + i as f32 * step;
        out.push(Draw::Shape(disc(Vec2::new(x, y), r, Color::hex(c))));
    }
    if frame == WindowFrame::Browser {
        let after = w.x + bar * 0.55 + 3.0 * step;
        let c = bar * 0.13;
        for (i, dir) in [-1.0, 1.0].into_iter().enumerate() {
            let x = after + bar * (0.35 + 0.55 * i as f32);
            out.push(Draw::Line(Line {
                points: vec![
                    Vec2::new(x - dir * c * 0.5, y - c),
                    Vec2::new(x + dir * c * 0.5, y),
                    Vec2::new(x - dir * c * 0.5, y + c),
                ],
                width: bar * 0.04,
                color: if i == 0 { ink } else { ink.fade(0.45) },
                arrow: false,
                draw: 1.0,
                shadow: None,
                opacity: 1.0,
            }));
        }
        let h = bar * 0.58;
        let width = (w.w * 0.46).min(w.right() - after - bar * 2.4);
        if width > h * 2.0 {
            let pill = Rect::from_center(Vec2::new(w.x + w.w / 2.0, y), width, h);
            out.push(Draw::Shape(fill(pill, h / 2.0, Color::WHITE)));
            // A padlock and the hint of an address: writing one would be inventing it.
            let x = pill.x + h * 0.6;
            out.push(Draw::Shape(fill(
                Rect::from_center(Vec2::new(x, y + h * 0.07), h * 0.32, h * 0.25),
                h * 0.05,
                ink,
            )));
            out.push(Draw::Shape(ring(
                Vec2::new(x, y - h * 0.08),
                h * 0.12,
                h * 0.05,
                ink,
            )));
            let hint = Rect::new(x + h * 0.45, y - h * 0.09, (width * 0.4).min(h * 6.0), h * 0.18);
            out.push(Draw::Shape(fill(hint, h * 0.09, line)));
        }
    }
    out.push(Draw::Shape(fill(
        Rect::new(w.x, w.y + bar - bar * 0.025, w.w, bar * 0.025),
        0.0,
        line,
    )));
}

/// What hides sensitive content, `full` being where the whole recording lands. Whenever there is a doubt it
/// covers more: a margin all around, no transparency, no entry animation, and in time a little before and
/// after (see `SceneContext::new`).
pub fn redactions(
    ctx: &SceneContext,
    t: Us,
    full: Rect,
    visible: Rect,
    unit: f32,
    cv: &Canvas,
    out: &mut Vec<Draw>,
) {
    for (o, ranges) in &ctx.redactions {
        if o.space == crate::model::Space::Screen && ranges.iter().any(|r| r.contains(t)) {
            if let OverlayKind::Redact { rect, mode } = &o.kind {
                redact(full.sub(*rect), *mode, visible, unit, cv, out);
            }
        }
    }
}
pub fn redact(area: Rect, mode: RedactMode, visible: Rect, unit: f32, cv: &Canvas, out: &mut Vec<Draw>) {
    let margin = unit * 0.008 + cv.s * 0.001;
    let area = grow(area, margin);
    let Some(rect) = intersect(area, grow(visible, cv.s * 0.002)) else {
        return;
    };
    // Rounded no further than the margin, so the corners of the content stay inside.
    let radius = margin.min(rect.w.min(rect.h) / 2.0);
    let small = area.w.min(area.h);
    out.push(match mode {
        RedactMode::Solid => Draw::Shape(fill(rect, radius, Color::hex(0x14161C))),
        // Strong enough for the largest type that fits in the area.
        RedactMode::Blur => Draw::Backdrop(Backdrop {
            rect,
            radius,
            mode: BackdropMode::Blur((small * 0.35).clamp(unit * 0.018, unit * 0.06)),
            opacity: 1.0,
        }),
        RedactMode::Pixelate => Draw::Backdrop(Backdrop {
            rect,
            radius,
            mode: BackdropMode::Pixelate((small * 0.4).clamp(unit * 0.03, unit * 0.08)),
            opacity: 1.0,
        }),
    });
}

// ------------------------------------------------------------------------------------------ background

pub fn background(ctx: &SceneContext, b: &Background, t: Us, cv: &Canvas, out: &mut Vec<Draw>) {
    let solid = |c: Color| Draw::Shape(fill(cv.rect(), 0.0, c.alpha(1.0)));
    match b {
        Background::Solid { color } => out.push(solid(*color)),
        Background::Gradient { from, to, angle } => out.push(Draw::Shape(Shape {
            fill: Paint::Linear {
                from: from.alpha(1.0),
                to: to.alpha(1.0),
                angle: *angle,
            },
            ..fill(cv.rect(), 0.0, INK)
        })),
        Background::Mesh { colors, speed } => {
            let brand = &ctx.project.brand;
            let mut c: Vec<Color> = colors.iter().take(4).map(|c| c.alpha(1.0)).collect();
            match c.len() {
                0 => c = vec![brand.secondary, brand.primary],
                1 => c.push(c[0].lerp(brand.secondary, 0.35)),
                _ => {}
            }
            out.push(Draw::Mesh(Mesh {
                colors: c,
                phase: to_secs(t) as f32 * speed,
                opacity: 1.0,
            }));
        }
        Background::Image { path, blur, dim } => {
            // Under it in case the file is missing.
            out.push(solid(ctx.project.brand.secondary.lerp(Color::BLACK, 0.5)));
            if !path.is_empty() {
                let sigma = blur * 0.05 * cv.s;
                out.push(Draw::Image(Image {
                    path: path.clone(),
                    // Blurring fades the edges: they go out of the frame.
                    rect: grow(cv.rect(), sigma * 2.5),
                    radius: 0.0,
                    cover: true,
                    blur: sigma,
                    rotation: 0.0,
                    opacity: 1.0,
                }));
            }
            if *dim > 0.0 {
                out.push(Draw::Shape(fill(cv.rect(), 0.0, Color::BLACK.alpha(*dim))));
            }
        }
        Background::BlurredScreen { blur, dim } => {
            out.push(solid(INK));
            let Some((take, src, at)) = nearest_screen(ctx, t) else {
                return;
            };
            let sigma = (0.15 + 0.85 * blur) * 0.07 * cv.s;
            let rect = grow(cv.rect(), sigma * 2.5);
            let part = cover(ctx.aspect_of(take), rect);
            let uv = take.crop.sub(part);
            out.push(Draw::Video(Video {
                uv,
                blur: sigma,
                brightness: 1.0 - dim,
                ..Video::new(screen_ref(take, src), rect)
            }));
            // What is hidden in the window would still be there, larger, behind it.
            let full = Rect::new(
                rect.x - uv.x / uv.w * rect.w,
                rect.y - uv.y / uv.h * rect.h,
                rect.w / uv.w,
                rect.h / uv.h,
            );
            redactions(ctx, at, full, rect, full.w.min(full.h), cv, out);
        }
    }
}

/// The recording on screen at `t`; on a card, the one that comes next (or came before), still.
fn nearest_screen(ctx: &SceneContext, t: Us) -> Option<(&Take, Us, Us)> {
    let i = ctx.segment_at(t)?;
    let of = |j: usize, at: Us| {
        let seg = ctx.map.segments.get(j)?;
        let ClipKind::Take(take) = ctx.clips.get(ctx.clip_of(j)?)?.kind else {
            return None;
        };
        let take = ctx
            .project
            .takes
            .get(take)
            .filter(|t| !t.screen.path.is_empty())?;
        Some((take, seg.to_source(at), at))
    };
    of(i, t).or_else(|| {
        let n = ctx.map.segments.len();
        (i + 1..n)
            .find_map(|j| of(j, ctx.map.segments[j].out.start))
            .or_else(|| (0..i).rev().find_map(|j| of(j, ctx.map.segments[j].out.end - 1)))
    })
}

// --------------------------------------------------------------------------------------------- pointer

/// Seconds each click effect lasts.
const EFFECT: f32 = 0.6;

fn pointer(ctx: &SceneContext, i: usize, t: Us, view: &View, cv: &Canvas, out: &mut Vec<Draw>) {
    let style = &ctx.project.cursor;
    if !style.visible {
        return;
    }
    let Some(p) = ctx.pointer.state(&ctx.map, i, t, style.sway) else {
        return;
    };
    // Grows with the zoom, less than the picture does: at 3x a full-size arrow would hide the button.
    let px = 0.026 * style.size * (view.unit / view.zoom) * view.zoom.powf(0.7);
    let at = view.at(p.at);
    // Outside what is seen there is nothing under the pointer to point at.
    let v = view.visible;
    let outside = Vec2::new(
        (v.x - at.x).max(at.x - v.right()),
        (v.y - at.y).max(at.y - v.bottom()),
    );
    let seen = 1.0 - ease::ramp(0.0, 0.06 * cv.s, outside.x.max(outside.y));

    clicks(ctx, t, view, at, px, out);
    if p.opacity * seen <= 0.002 {
        return;
    }
    let exposure = (style.motion_blur * SEC as f32 / ctx.project.export.fps.clamp(10, 120) as f32) as Us;
    let velocity = ctx
        .segment_before(i, t, exposure)
        .and_then(|(j, s)| ctx.pointer.position(&ctx.map, j, s))
        .map_or(Vec2::ZERO, |(b, _)| at - view.at(b));
    out.push(Draw::Cursor(Cursor {
        shape: p.shape,
        skin: style.skin,
        at,
        size: px * p.size,
        rotation: p.lean,
        velocity,
        opacity: p.opacity * seen,
    }));
}

fn clicks(ctx: &SceneContext, t: Us, view: &View, pointer: Vec2, px: f32, out: &mut Vec<Draw>) {
    let style = &ctx.project.cursor;
    let color = style.click_color.unwrap_or(ctx.project.brand.primary);
    let all = &ctx.pointer.clicks;
    let Some(clip) = ctx
        .segment_at(t)
        .and_then(|i| ctx.clip_of(i))
        .and_then(|c| ctx.clips.get(c))
    else {
        return;
    };
    let now = |span: f32| {
        let from = all.partition_point(|c| c.t < t - (span * SEC as f32) as Us);
        let end = all.partition_point(|c| c.t <= t);
        all[from.max(end.saturating_sub(6))..end]
            .iter()
            .filter(|c| clip.out.contains(c.t))
    };
    if style.click == ClickEffect::Spotlight {
        // One light for a burst of clicks, or it would flash.
        let k = all[all.partition_point(|c| c.t < t - 1200 * MS)..]
            .iter()
            .take_while(|c| c.t <= t + 150 * MS)
            .filter(|c| clip.out.contains(c.t))
            .map(|c| {
                let e = ease::since(t, c.t);
                ease::ramp(-0.15, 0.05, e) * (1.0 - ease::ramp(0.5, 1.15, e))
            })
            .fold(0.0, f32::max);
        if k > 0.002 {
            let r = px * (4.6 - 0.8 * k);
            out.push(Draw::Spotlight(Spotlight {
                rect: Rect::from_center(pointer, 2.0 * r, 2.0 * r),
                radius: r,
                dim: 0.42 * k,
                feather: r * 0.35,
            }));
        }
        return;
    }
    for c in now(EFFECT + 0.2) {
        // 50 ms late, when the pointer is at its smallest.
        let e = ease::since(t, c.t) - 0.05;
        let at = view.at(c.at);
        match style.click {
            ClickEffect::None | ClickEffect::Spotlight => {}
            ClickEffect::Ripple => {
                let k = ease::part(e, 0.0, 0.45);
                if k > 0.0 && k < 1.0 {
                    let (r, a) = (px * (0.25 + 1.15 * ease::out(k)), (1.0 - k) * (1.0 - k));
                    out.push(Draw::Shape(disc(at, r, color.alpha(0.28 * a))));
                    out.push(Draw::Shape(ring(
                        at,
                        r,
                        px * 0.09 * (1.0 - 0.6 * k),
                        color.alpha(0.9 * a),
                    )));
                }
            }
            ClickEffect::Rings => {
                for n in 0..3 {
                    let k = ease::part(e, 0.09 * n as f32, 0.5);
                    if k > 0.0 && k < 1.0 {
                        let r = px * (0.2 + (1.0 + 0.35 * n as f32) * ease::out(k));
                        let a = (1.0 - k) * (0.95 - 0.22 * n as f32);
                        out.push(Draw::Shape(ring(at, r, px * 0.07, color.alpha(a))));
                    }
                }
            }
            ClickEffect::Burst => {
                let k = ease::part(e, 0.0, 0.42);
                if k > 0.0 && k < 1.0 {
                    for n in 0..8 {
                        let a = (n as f32 + 0.5) * std::f32::consts::TAU / 8.0;
                        let dir = Vec2::new(a.cos(), a.sin());
                        let far = px * (0.45 + 1.05 * ease::out(k));
                        let near = px * (0.45 + 1.05 * ease::out((k - 0.22).max(0.0)));
                        out.push(Draw::Line(Line {
                            points: vec![at + dir * near, at + dir * far],
                            width: px * 0.085 * (1.0 - 0.5 * k),
                            color,
                            arrow: false,
                            draw: 1.0,
                            shadow: None,
                            opacity: 1.0 - ease::ramp(0.6, 1.0, k),
                        }));
                    }
                }
            }
        }
    }
}
