//! A document can come from another version, another program or a damaged disk. Every number is made finite and
//! reasonable once, here, so that nothing after this needs to ask.

use crate::geom::{Color, Rect, Vec2};
use crate::model::*;
use crate::motion::{Key, MotionShape};
use crate::time::{TimeRange, Us, SEC};
use std::sync::Arc;

/// Far beyond any video, and far from overflowing when added up.
const MAX_TIME: Us = 1000 * 3600 * SEC;
const MAX_CHARS: usize = 4000;

/// The same document when nothing was wrong with it.
pub fn sane(p: Arc<Project>) -> Arc<Project> {
    let mut c = (*p).clone();
    project(&mut c);
    if c == *p {
        p
    } else {
        Arc::new(c)
    }
}

pub fn num(v: &mut f32, lo: f32, hi: f32, default: f32) {
    *v = if v.is_finite() { v.clamp(lo, hi) } else { default };
}
fn time(t: &mut Us) {
    *t = (*t).clamp(-MAX_TIME, MAX_TIME);
}
fn range(r: &mut TimeRange) {
    time(&mut r.start);
    time(&mut r.end);
}
fn span(s: &mut Span) {
    time(&mut s.start);
    time(&mut s.end);
}
fn vec2(v: &mut Vec2, lim: f32, default: f32) {
    num(&mut v.x, -lim, lim, default);
    num(&mut v.y, -lim, lim, default);
}
fn color(c: &mut Color) {
    for v in [&mut c.r, &mut c.g, &mut c.b, &mut c.a] {
        num(v, 0.0, 1.0, 1.0);
    }
}
fn color_opt(c: &mut Option<Color>) {
    if let Some(c) = c {
        color(c);
    }
}
/// A rectangle drawn backwards is still that rectangle.
fn rect(r: &mut Rect, default: Rect) {
    if ![r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) {
        *r = default;
    }
    if r.w < 0.0 {
        r.x += r.w;
        r.w = -r.w;
    }
    if r.h < 0.0 {
        r.y += r.h;
        r.h = -r.h;
    }
    for v in [&mut r.x, &mut r.y, &mut r.w, &mut r.h] {
        num(v, -20.0, 20.0, 0.0);
    }
}
fn text(s: &mut String) {
    if s.len() > MAX_CHARS {
        *s = s.chars().take(MAX_CHARS).collect();
    }
}
fn media(m: &mut MediaRef) {
    time(&mut m.offset);
}
fn background(b: &mut Background) {
    match b {
        Background::Solid { color: c } => color(c),
        Background::Gradient { from, to, angle } => {
            color(from);
            color(to);
            num(angle, -3600.0, 3600.0, 0.0);
        }
        Background::Mesh { colors, speed } => {
            colors.iter_mut().for_each(color);
            num(speed, 0.0, 10.0, 1.0);
        }
        Background::Image { blur, dim, .. } => {
            num(blur, 0.0, 1.0, 0.0);
            num(dim, 0.0, 1.0, 0.0);
        }
        Background::BlurredScreen { blur, dim } => {
            num(blur, 0.0, 1.0, 0.5);
            num(dim, 0.0, 1.0, 0.3);
        }
    }
}
fn layout(l: &mut CameraLayout) {
    if let CameraLayout::Free { at } = l {
        num(&mut at.x, 0.0, 1.0, 0.5);
        num(&mut at.y, 0.0, 1.0, 0.5);
    }
}
fn keys<T>(v: &mut [Key<T>], mut f: impl FnMut(&mut T)) {
    for k in v.iter_mut() {
        num(&mut k.t, 0.0, 1.0, 0.0);
        f(&mut k.v);
    }
    v.sort_by(|a, b| a.t.total_cmp(&b.t));
}

fn overlay(o: &mut Overlay) {
    span(&mut o.span);
    num(&mut o.opacity, 0.0, 1.0, 1.0);
    for a in [&mut o.enter, &mut o.exit] {
        a.duration = a.duration.clamp(0, 10 * SEC);
    }
    let boxed = Rect::new(0.3, 0.3, 0.4, 0.4);
    match &mut o.kind {
        OverlayKind::Text {
            rect: r,
            text: t,
            style,
        } => {
            rect(r, boxed);
            text(t);
            num(&mut style.size, 0.002, 2.0, 0.06);
            style.weight = style.weight.clamp(100, 900);
            color_opt(&mut style.color);
            color_opt(&mut style.background);
        }
        OverlayKind::LowerThird { title, subtitle, .. } => {
            text(title);
            text(subtitle);
        }
        OverlayKind::Callout {
            at,
            label_at,
            text: t,
        } => {
            vec2(at, 5.0, 0.5);
            vec2(label_at, 5.0, 0.5);
            text(t);
        }
        OverlayKind::Arrow {
            from,
            to,
            color,
            width,
        } => {
            vec2(from, 5.0, 0.5);
            vec2(to, 5.0, 0.5);
            color_opt(color);
            num(width, 0.0, 0.2, 0.006);
        }
        OverlayKind::Outline {
            rect: r,
            color,
            width,
            ..
        } => {
            rect(r, boxed);
            color_opt(color);
            num(width, 0.0, 0.2, 0.006);
        }
        OverlayKind::Spotlight { rect: r, dim } => {
            rect(r, boxed);
            num(dim, 0.0, 1.0, 0.6);
        }
        OverlayKind::Board { .. } => {}
        OverlayKind::Ink { strokes } => {
            for s in strokes {
                color(&mut s.color);
                num(&mut s.width, 0.0005, 0.2, 0.006);
                for p in &mut s.points {
                    time(&mut p.t);
                    for v in [&mut p.x, &mut p.y] {
                        num(v, -5.0, 5.0, 0.5);
                    }
                }
                s.points.sort_by_key(|p| p.t);
                if let Some(e) = &mut s.erased {
                    time(e);
                }
            }
        }
        // Not knowing what had to be hidden, everything is.
        OverlayKind::Redact { rect: r, .. } => rect(r, Rect::new(-1.0, -1.0, 3.0, 3.0)),
        OverlayKind::Image { rect: r, radius, .. } => {
            rect(r, boxed);
            num(radius, 0.0, 0.5, 0.0);
        }
        OverlayKind::Step { at, .. } => vec2(at, 5.0, 0.5),
        OverlayKind::ProgressBar { color, .. } => color_opt(color),
        OverlayKind::Highlight(h) => {
            text(&mut h.kicker);
            text(&mut h.text);
            text(&mut h.detail);
            if let Some(at) = &mut h.at {
                vec2(at, 5.0, 0.5);
            }
            num(&mut h.size, 0.1, 10.0, 1.0);
            color_opt(&mut h.color);
            h.beats.iter_mut().for_each(time);
        }
        OverlayKind::Motion { rect: r, scene } => {
            rect(r, boxed);
            for l in &mut scene.layers {
                color_opt(&mut l.color);
                keys(&mut l.position, |v| vec2(v, 20.0, 0.5));
                keys(&mut l.scale, |v| num(v, 0.0, 50.0, 1.0));
                keys(&mut l.rotation, |v| num(v, -1e5, 1e5, 0.0));
                keys(&mut l.opacity, |v| num(v, 0.0, 1.0, 1.0));
                keys(&mut l.draw, |v| num(v, 0.0, 1.0, 1.0));
                match &mut l.shape {
                    MotionShape::Rect { size, radius, stroke } => {
                        vec2(size, 20.0, 0.2);
                        *size = Vec2::new(size.x.abs(), size.y.abs());
                        num(radius, 0.0, 1.0, 0.0);
                        num(stroke, 0.0, 1.0, 0.0);
                    }
                    MotionShape::Ellipse { size, stroke } => {
                        vec2(size, 20.0, 0.2);
                        *size = Vec2::new(size.x.abs(), size.y.abs());
                        num(stroke, 0.0, 1.0, 0.0);
                    }
                    MotionShape::Line { points, width, .. } => {
                        points.iter_mut().for_each(|p| vec2(p, 20.0, 0.0));
                        num(width, 0.0, 1.0, 0.01);
                    }
                    MotionShape::Text {
                        text: t,
                        size,
                        weight,
                        ..
                    } => {
                        *weight = (*weight).clamp(100, 900);
                        text(t);
                        num(size, 0.001, 5.0, 0.2);
                    }
                    MotionShape::Counter {
                        from,
                        to,
                        prefix,
                        suffix,
                        decimals,
                        size,
                    } => {
                        for v in [from, to] {
                            *v = if v.is_finite() { v.clamp(-1e15, 1e15) } else { 0.0 };
                        }
                        text(prefix);
                        text(suffix);
                        *decimals = (*decimals).min(6);
                        num(size, 0.001, 5.0, 0.2);
                    }
                }
            }
        }
    }
}

fn project(p: &mut Project) {
    for c in [&mut p.brand.primary, &mut p.brand.secondary, &mut p.brand.text] {
        color(c);
    }
    for t in &mut p.takes {
        t.duration = t.duration.clamp(0, MAX_TIME);
        for m in [
            Some(&mut t.screen),
            t.camera.as_mut(),
            t.mic.as_mut(),
            t.system.as_mut(),
        ]
        .into_iter()
        .flatten()
        {
            media(m);
        }
        let mut c = t.crop;
        rect(&mut c, Rect::UNIT);
        let (x1, y1) = (c.right().min(1.0), c.bottom().min(1.0));
        c.x = c.x.max(0.0);
        c.y = c.y.max(0.0);
        // Only what is wrong changes: recomputing a good width would alter its last bits, and the document.
        if c.w > x1 - c.x + 1e-5 {
            c.w = x1 - c.x;
        }
        if c.h > y1 - c.y + 1e-5 {
            c.h = y1 - c.y;
        }
        t.crop = if c.w < 0.01 || c.h < 0.01 { Rect::UNIT } else { c };
        t.camera_gaps.iter_mut().for_each(range);
        for f in t.faces.iter_mut().flatten() {
            time(&mut f.t);
            rect(&mut f.at, Rect::new(0.4, 0.3, 0.2, 0.3));
        }
        for w in t.transcript.iter_mut().flat_map(|t| &mut t.words) {
            time(&mut w.start);
            time(&mut w.end);
        }
        for c in t.translations.iter_mut().flat_map(|t| &mut t.cues) {
            time(&mut c.start);
            time(&mut c.end);
        }
    }
    for c in &mut p.clips {
        range(&mut c.range);
        c.cuts.iter_mut().for_each(|k| range(&mut k.range));
        c.speeds.iter_mut().for_each(|s| range(&mut s.range));
        if let Some(t) = &mut c.transition {
            t.duration = t.duration.clamp(0, 10 * SEC);
        }
        if let ClipSource::Card { card } = &mut c.source {
            text(&mut card.title);
            text(&mut card.subtitle);
            text(&mut card.kicker);
            if let Some(b) = &mut card.background {
                background(b);
            }
        }
    }
    background(&mut p.canvas.background);
    num(&mut p.canvas.padding, 0.0, 0.4, 0.07);
    num(&mut p.canvas.radius, 0.0, 0.5, 0.022);
    num(&mut p.canvas.shadow, 0.0, 1.0, 0.55);
    let c = &mut p.camera;
    layout(&mut c.layout);
    num(&mut c.size, 0.02, 1.0, 0.24);
    num(&mut c.margin, 0.0, 0.5, 0.035);
    num(&mut c.shadow, 0.0, 1.0, 0.5);
    num(&mut c.border, 0.0, 0.1, 0.0);
    color(&mut c.border_color);
    color_opt(&mut c.border_color_to);
    color(&mut c.shadow_color);
    if let Some(k) = &mut c.corners {
        num(k, 0.0, 1.0, 0.4);
    }
    num(&mut c.zoom, 1.0, 4.0, 1.0);
    for s in &mut p.camera_spans {
        span(&mut s.span);
        layout(&mut s.layout);
    }
    for s in &mut p.full_spans {
        span(&mut s.span);
    }
    let c = &mut p.cursor;
    num(&mut c.size, 0.1, 10.0, 1.6);
    num(&mut c.smoothing, 0.0, 1.0, 0.55);
    num(&mut c.sway, 0.0, 1.0, 0.35);
    num(&mut c.motion_blur, 0.0, 1.0, 0.5);
    c.hide_after = c.hide_after.clamp(0, MAX_TIME);
    color_opt(&mut c.click_color);
    num(&mut p.keys.size, 0.25, 4.0, 1.0);
    for z in &mut p.zooms {
        span(&mut z.span);
        num(&mut z.scale, 1.0, 8.0, 1.8);
        z.ease_in = z.ease_in.clamp(0, 5 * SEC);
        z.ease_out = z.ease_out.clamp(0, 5 * SEC);
        num(&mut z.tilt.x, -35.0, 35.0, 0.0);
        num(&mut z.tilt.y, -35.0, 35.0, 0.0);
        if let ZoomFocus::Fixed { at } = &mut z.focus {
            num(&mut at.x, 0.0, 1.0, 0.5);
            num(&mut at.y, 0.0, 1.0, 0.5);
        }
    }
    let c = &mut p.captions;
    num(&mut c.size, 0.01, 0.3, 0.042);
    num(&mut c.background, 0.0, 1.0, 0.82);
    c.max_lines = c.max_lines.clamp(1, 6);
    color(&mut c.color);
    color_opt(&mut c.highlight);
    p.overlays.iter_mut().for_each(overlay);
    p.chapters.iter_mut().for_each(|c| span(&mut c.at));
    p.export.fps = p.export.fps.clamp(1, 240);
}
