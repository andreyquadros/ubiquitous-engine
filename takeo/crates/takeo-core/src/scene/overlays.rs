//! Elements placed over the video, on the canvas or stuck to the recording, and how each one comes and goes.

use super::draw::*;
use super::ease;
use super::graphics;
use super::highlight;
use super::ink;
use super::screen::redact;
use super::text::{fit, Fitted, Type};
use super::view::View;
use super::xform::*;
use super::SceneContext;
use crate::geom::{Color, Rect, Vec2};
use crate::model::{
    Align, Anchor, AnimationKind, BrandKit, FontFamily, Overlay, OverlayKind, Space, TextStyle,
};
use crate::motion::progress;
use crate::time::{TimeRange, Us};

/// The space an element is written in.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    /// Where 0..1 lands.
    pub area: Rect,
    /// What sizes "as a fraction of the shorter side" multiply.
    pub unit: f32,
    pub cv: Canvas,
}
impl Place {
    pub fn canvas(cv: &Canvas) -> Self {
        Self {
            area: cv.rect(),
            unit: cv.s,
            cv: *cv,
        }
    }
}

/// How far in the element is at one instant.
#[derive(Debug, Clone, Copy)]
struct Anim {
    opacity: f32,
    offset: Vec2,
    scale: f32,
    /// How much of its lines and words is there.
    draw: f32,
    /// Seconds since it appeared.
    age: f32,
    enter: AnimationKind,
}

fn anim(o: &Overlay, r: TimeRange, t: Us, unit: f32) -> Anim {
    let most = (r.len() as f64 * 0.45) as Us;
    let (d_in, d_out) = (o.enter.duration.min(most), o.exit.duration.min(most));
    let into = progress(t, r.start, d_in);
    let left = 1.0 - progress(t, r.end - d_out, d_out);
    let mut a = Anim {
        opacity: 1.0,
        offset: Vec2::ZERO,
        scale: 1.0,
        draw: 1.0,
        age: ease::since(t, r.start),
        enter: o.enter.kind,
    };
    let slide = |from: f32, k: f32| Vec2::new(from * unit * (1.0 - k), 0.0);
    match o.enter.kind {
        AnimationKind::None => {}
        AnimationKind::Fade => a.opacity = ease::smooth(into),
        AnimationKind::Rise => {
            a.opacity = ease::ramp(0.0, 0.7, into);
            a.offset.y = 0.035 * unit * (1.0 - ease::out(into));
            a.draw = ease::smooth(into);
        }
        AnimationKind::Pop => {
            a.opacity = ease::ramp(0.0, 0.4, into);
            a.scale = 0.6 + 0.4 * ease::back(into);
        }
        AnimationKind::SlideLeft => {
            a.opacity = ease::ramp(0.0, 0.7, into);
            a.offset = slide(0.14, ease::out(into));
        }
        AnimationKind::SlideRight => {
            a.opacity = ease::ramp(0.0, 0.7, into);
            a.offset = slide(-0.14, ease::out(into));
        }
        AnimationKind::Draw => a.draw = ease::smooth(into),
    }
    if left < 1.0 {
        // Leaving is quieter than arriving.
        let gone = 1.0 - ease::smooth(left);
        match o.exit.kind {
            AnimationKind::None => {}
            AnimationKind::Fade | AnimationKind::Draw => a.opacity *= 1.0 - gone,
            AnimationKind::Rise => {
                a.opacity *= 1.0 - gone;
                a.offset.y -= 0.02 * unit * gone;
            }
            AnimationKind::Pop => {
                a.opacity *= 1.0 - gone;
                a.scale *= 1.0 - 0.25 * gone;
            }
            AnimationKind::SlideLeft => {
                a.opacity *= 1.0 - gone;
                a.offset.x -= 0.1 * unit * gone;
            }
            AnimationKind::SlideRight => {
                a.opacity *= 1.0 - gone;
                a.offset.x += 0.1 * unit * gone;
            }
        }
    }
    a.opacity *= o.opacity;
    a
}

fn active(ctx: &SceneContext, t: Us) -> impl Iterator<Item = (&Overlay, TimeRange)> {
    ctx.overlays
        .iter()
        .filter_map(move |(o, ranges)| ranges.iter().find(|r| r.contains(t)).map(|r| (o, *r)))
}
/// These belong to the video, not to a place in the recording.
fn on_canvas(o: &Overlay) -> bool {
    o.space == Space::Canvas
        || matches!(
            o.kind,
            OverlayKind::LowerThird { .. } | OverlayKind::ProgressBar { .. } | OverlayKind::Highlight(_)
        )
}

/// Time since the start of the drawing, in its own clock: the recording's when it was drawn there, so a cut in the
/// middle takes the same part from both.
fn drawing_time(ctx: &SceneContext, o: &Overlay, r: TimeRange, t: Us) -> Us {
    match &o.span.anchor {
        Anchor::Take { take } => ctx
            .map
            .at(t)
            .filter(|s| s.take.as_ref() == Some(take))
            .map_or(t - r.start, |s| s.to_source(t) - o.span.start),
        Anchor::Timeline => t - o.span.start,
        Anchor::TakePoint { .. } => t - r.start,
    }
}

/// A mark made on the screen before a whiteboard was opened over it.
fn under_board(ctx: &SceneContext, t: Us, o: &Overlay, r: TimeRange) -> bool {
    matches!(o.kind, OverlayKind::Ink { .. })
        && active(ctx, t)
            .any(|(b, br)| matches!(b.kind, OverlayKind::Board { .. }) && !on_canvas(b) && r.start < br.start)
}

/// Whiteboards lie right over the recording, under every other element, and end where it ends.
pub fn screen_boards(ctx: &SceneContext, t: Us, view: &View, place: &Place, out: &mut Vec<Draw>) {
    for (o, r) in active(ctx, t).filter(|(o, _)| !on_canvas(o)) {
        if under_board(ctx, t, o, r) {
            overlay(ctx, o, r, t, place, out);
        }
    }
    for (o, r) in active(ctx, t).filter(|(o, _)| !on_canvas(o)) {
        if let OverlayKind::Board { style } = o.kind {
            let opacity = anim(o, r, t, view.unit).opacity;
            if opacity > 0.001 {
                let under_bar = view.bar > 0.0;
                ink::board(
                    style,
                    view.full,
                    view.visible,
                    view.radius,
                    under_bar,
                    opacity,
                    out,
                );
            }
        }
    }
}
pub fn screen_overlays(ctx: &SceneContext, t: Us, place: &Place, out: &mut Vec<Draw>) {
    for (o, r) in
        active(ctx, t).filter(|(o, _)| !on_canvas(o) && !matches!(o.kind, OverlayKind::Board { .. }))
    {
        if !under_board(ctx, t, o, r) {
            overlay(ctx, o, r, t, place, out);
        }
    }
}
/// Returns the panels of the highlights.
pub fn canvas_overlays(ctx: &SceneContext, t: Us, cv: &Canvas, out: &mut Vec<Draw>) -> Vec<Panel> {
    let mut panels = vec![];
    let place = Place::canvas(cv);
    for (o, ranges) in &ctx.redactions {
        if o.space == Space::Canvas && ranges.iter().any(|r| r.contains(t)) {
            if let OverlayKind::Redact { rect, mode } = &o.kind {
                redact(place.area.sub(*rect), *mode, place.area, cv.s, cv, out);
            }
        }
    }
    for (o, r) in active(ctx, t).filter(|(o, _)| on_canvas(o)) {
        if let OverlayKind::Highlight(h) = &o.kind {
            panels.extend(highlight::draw(ctx, o, h, r, t, cv, out));
        } else {
            overlay(ctx, o, r, t, &place, out);
        }
    }
    panels
}

fn overlay(ctx: &SceneContext, o: &Overlay, r: TimeRange, t: Us, place: &Place, out: &mut Vec<Draw>) {
    let a = anim(o, r, t, place.unit);
    if a.opacity <= 0.001 {
        return;
    }
    let brand = &ctx.project.brand;
    let u = place.unit;
    let mut v = vec![];
    let pivot;
    match &o.kind {
        OverlayKind::Text { rect, text, style } => {
            let rect = place.area.sub(*rect);
            pivot = rect.center();
            text_box(rect, text, style, brand, u, &a, &mut v);
        }
        OverlayKind::LowerThird {
            title,
            subtitle,
            right,
        } => {
            let Some(l) = LowerThird::new(ctx, title, subtitle, *right, r, &place.cv) else {
                return;
            };
            l.draw(brand, progress_of(o, r, t), &mut v);
            // It has an entry of its own; the generic movement would fight with it.
            fade_all(
                &mut v,
                if a.enter == AnimationKind::Fade {
                    a.opacity
                } else {
                    o.opacity
                },
            );
            out.append(&mut v);
            return;
        }
        OverlayKind::Callout { at, label_at, text } => {
            let (at, label) = (place.area.at(*at), place.area.at(*label_at));
            pivot = label;
            callout(at, label, text, brand, u, place, &a, &mut v);
        }
        OverlayKind::Arrow {
            from,
            to,
            color,
            width,
        } => {
            let (from, to) = (place.area.at(*from), place.area.at(*to));
            pivot = to;
            v.push(Draw::Line(Line {
                points: vec![from, to],
                width: width * u,
                color: color.unwrap_or(brand.primary),
                arrow: true,
                draw: a.draw,
                shadow: Some(drop_shadow(0.012 * u, 0.35)),
                opacity: 1.0,
            }));
        }
        OverlayKind::Outline {
            rect,
            color,
            width,
            ellipse,
        } => {
            let rect = place.area.sub(*rect);
            pivot = rect.center();
            let color = color.unwrap_or(brand.primary);
            let width = width * u;
            let radius = if *ellipse {
                0.0
            } else {
                (0.014 * u).min(rect.w.min(rect.h) / 2.0)
            };
            if a.draw < 1.0 {
                v.push(Draw::Line(Line {
                    points: perimeter(rect.inset(width / 2.0), radius, *ellipse),
                    width,
                    color,
                    arrow: false,
                    draw: a.draw,
                    shadow: None,
                    opacity: 1.0,
                }));
            } else {
                v.push(Draw::Shape(Shape {
                    ellipse: *ellipse,
                    stroke: Some((width, color)),
                    ..fill(rect, radius, Color::CLEAR)
                }));
            }
        }
        OverlayKind::Spotlight { rect, dim } => {
            // Closes in on the subject.
            let k = 1.0 - a.opacity.min(1.0) / o.opacity.max(1e-3);
            let rect = grow(place.area.sub(*rect), u * (0.006 + 0.12 * k));
            v.push(Draw::Spotlight(Spotlight {
                rect,
                radius: (0.016 * u).min(rect.w.min(rect.h) / 2.0),
                dim: *dim,
                feather: 0.012 * u,
            }));
            fade_all(&mut v, a.opacity);
            out.append(&mut v);
            return;
        }
        OverlayKind::Ink { strokes } => {
            pivot = place.area.center();
            ink::strokes(strokes, drawing_time(ctx, o, r, t), place.area, &mut v);
        }
        OverlayKind::Board { style } => {
            ink::board(*style, place.area, place.area, 0.0, false, a.opacity, out);
            return;
        }
        // Kept apart, with no animation (`SceneContext::redactions`).
        OverlayKind::Redact { .. } => return,
        OverlayKind::Image { rect, path, radius } => {
            if path.is_empty() {
                return;
            }
            let rect = place.area.sub(*rect);
            pivot = rect.center();
            v.push(Draw::Image(Image {
                path: path.clone(),
                rect,
                radius: radius * rect.w.min(rect.h),
                // Round corners only show on a filled rectangle; a logo must not be cropped.
                cover: *radius > 0.0,
                blur: 0.0,
                rotation: 0.0,
                opacity: 1.0,
            }));
        }
        OverlayKind::Step { at, number } => {
            let at = place.area.at(*at);
            pivot = at;
            step(at, *number, brand, u, &a, &mut v);
        }
        OverlayKind::ProgressBar { top, color } => {
            progress_bar(
                ctx,
                t,
                *top,
                color.unwrap_or(brand.primary),
                &place.cv,
                &a,
                &mut v,
            );
            fade_all(&mut v, a.opacity);
            out.append(&mut v);
            return;
        }
        // Always over the canvas, with an entry of its own and the time of each word.
        OverlayKind::Highlight(_) => return,
        OverlayKind::Motion { rect, scene } => {
            let rect = place.area.sub(*rect);
            pivot = rect.center();
            graphics::draw(
                scene,
                rect,
                progress(t, r.start, r.len()),
                brand,
                ctx.decimal_comma,
                &mut v,
            );
        }
    }
    transform_all(&mut v, pivot, a.scale, a.offset);
    fade_all(&mut v, a.opacity);
    out.append(&mut v);
}

/// `(in, out)`: seconds-like progress of a choreographed element, both 0..1.
fn progress_of(o: &Overlay, r: TimeRange, t: Us) -> (f32, f32) {
    let most = (r.len() as f64 * 0.45) as Us;
    // Several parts one after the other need more time than a single one.
    let long = |d: Us| (d as f64 * 1.9) as Us;
    let d_in = if o.enter.kind == AnimationKind::None {
        0
    } else {
        long(o.enter.duration).min(most)
    };
    let d_out = if o.exit.kind == AnimationKind::None {
        0
    } else {
        o.exit.duration.min(most)
    };
    (progress(t, r.start, d_in), progress(t, r.end - d_out, d_out))
}

/// Shrinks and wraps, but never drops what someone wrote: past that it overflows.
fn fit_all<'a>(text: &'a str, ty: Type, w: f32, h: f32) -> Fitted<'a> {
    let f = fit(text, ty, w, h, 12);
    let cut = f.lines.last().and_then(|l| l.last()).is_some_and(|w| *w == "…");
    if cut && !text.trim_end().ends_with('…') {
        return fit(
            text,
            Type {
                size: f.ty.size,
                ..ty
            },
            w,
            f32::MAX,
            usize::MAX,
        );
    }
    f
}

fn text_box(
    rect: Rect,
    text: &str,
    style: &TextStyle,
    brand: &BrandKit,
    u: f32,
    a: &Anim,
    out: &mut Vec<Draw>,
) {
    let ty = Type::new(style.font, style.weight, style.size * u).lh(1.18);
    let pad = if style.background.is_some() {
        Vec2::new(0.5, 0.28)
    } else {
        Vec2::ZERO
    };
    let f = fit_all(
        text,
        ty,
        (rect.w - 2.0 * pad.x * ty.size).max(rect.w * 0.5),
        (rect.h - 2.0 * pad.y * ty.size).max(rect.h * 0.5),
    );
    if f.is_empty() {
        return;
    }
    let color = style.color.unwrap_or(match style.background {
        Some(b) if b.a > 0.5 => b.readable_on(),
        _ => brand.text,
    });
    let size = f.ty.size;
    let n = f.words() as f32;
    // "Draw" writes the text word by word.
    let spans = f.spans(color, |i, s| {
        if a.enter == AnimationKind::Draw {
            let k = ease::out(a.draw * (n + 3.0) / 4.0 - i as f32 / 4.0);
            s.opacity = k;
            s.offset.y = (1.0 - k) * size * 0.35;
        }
    });
    let (x, y) = match style.align {
        Align::Left => (rect.x + pad.x * size, rect.center().y),
        Align::Center => (rect.center().x, rect.center().y),
        Align::Right => (rect.right() - pad.x * size, rect.center().y),
    };
    out.push(Draw::Text(TextBlock {
        background: style.background.map(|color| TextBox {
            color,
            pad: pad * size,
            radius: size * 0.28,
        }),
        shadow: style.background.is_none().then(|| Shadow {
            offset: Vec2::new(0.0, size * 0.04),
            blur: size * 0.12,
            spread: 0.0,
            color: Color::BLACK.alpha(if color.luminance() > 0.4 { 0.45 } else { 0.0 }),
        }),
        ..f.block(x, y - f.h / 2.0, style.align, spans)
    }));
}

#[allow(clippy::too_many_arguments)]
fn callout(
    at: Vec2,
    label: Vec2,
    text: &str,
    brand: &BrandKit,
    u: f32,
    place: &Place,
    a: &Anim,
    out: &mut Vec<Draw>,
) {
    let ty = Type::new(brand.font, 650, 0.032 * u).lh(1.22);
    let f = fit_all(text, ty, 0.46 * u, 0.3 * u);
    let pad = Vec2::new(0.7, 0.42) * f.ty.size;
    let size = Vec2::new(f.w + 2.0 * pad.x, f.h + 2.0 * pad.y);
    // The label stays whole wherever the point is; the page is the limit, not the recording.
    let page = place.cv.rect().inset(0.015 * place.cv.s);
    let keep = |v: f32, len: f32, lo: f32, hi: f32| {
        if hi - lo > len {
            v.clamp(lo + len / 2.0, hi - len / 2.0)
        } else {
            (lo + hi) / 2.0
        }
    };
    let inside = page.contains(at);
    let c = if inside {
        Vec2::new(
            keep(label.x, size.x, page.x, page.right()),
            keep(label.y, size.y, page.y, page.bottom()),
        )
    } else {
        label
    };
    let rect = Rect::from_center(c, size.x, size.y);
    let line = ease::part(a.draw, 0.15, 0.6);
    let shown = ease::part(a.draw, 0.55, 0.45);
    let dot = 0.0085 * u;
    if !f.is_empty() || at != c {
        // From the point to the nearest edge of the label.
        let d = c - at;
        let k = [(d.x.abs(), rect.w / 2.0), (d.y.abs(), rect.h / 2.0)]
            .iter()
            .map(|(d, half)| if *d > half * 0.98 { half * 0.98 / d } else { 1.0 })
            .fold(1.0, f32::min);
        let end = c - d * k;
        if d.len() > dot && k < 1.0 {
            out.push(Draw::Line(Line {
                points: vec![at, end],
                width: 0.0036 * u,
                color: brand.primary,
                arrow: false,
                draw: line,
                shadow: Some(drop_shadow(0.008 * u, 0.3)),
                opacity: ease::ramp(0.0, 0.05, line),
            }));
        }
    }
    let pop = ease::back(ease::part(a.draw, 0.0, 0.35)).max(0.0);
    // The point breathes, so the eye finds it again.
    let wave = (a.age * 0.55).fract();
    out.push(Draw::Shape(ring(
        at,
        dot * (1.0 + 1.9 * ease::out(wave)),
        dot * 0.28,
        brand.primary.alpha(0.55 * (1.0 - wave) * pop.min(1.0)),
    )));
    out.push(Draw::Shape(Shape {
        stroke: Some((dot * 0.35, Color::WHITE)),
        ..disc(at, dot * pop, brand.primary)
    }));
    if f.is_empty() || shown <= 0.0 {
        return;
    }
    let k = ease::out(shown);
    let from = (at - c) * (1.0 / (at - c).len().max(1.0)) * (0.012 * u * (1.0 - k));
    let ink = Color::hex(0x14161C);
    let mut v = vec![
        Draw::Shape(Shape {
            shadow: Some(drop_shadow(0.028 * u, 0.35)),
            stroke: Some((0.0012 * u, Color::WHITE.alpha(0.1))),
            ..fill(
                rect,
                (0.35 * f.ty.size + 0.002 * u).min(rect.h / 2.0),
                ink.alpha(0.94),
            )
        }),
        Draw::Text(f.block(c.x, rect.y + pad.y, Align::Center, f.plain(Color::WHITE))),
    ];
    transform_all(&mut v, c, 0.92 + 0.08 * k, from);
    fade_all(&mut v, ease::ramp(0.0, 0.7, shown));
    out.append(&mut v);
}

fn step(at: Vec2, number: u32, brand: &BrandKit, u: f32, a: &Anim, out: &mut Vec<Draw>) {
    let r = 0.029 * u;
    let echo = ease::part(a.age, 0.12, 0.7);
    if echo > 0.0 && echo < 1.0 {
        out.push(Draw::Shape(ring(
            at,
            r * (1.0 + 0.9 * ease::out(echo)),
            r * 0.12,
            brand.primary.alpha(0.7 * (1.0 - echo)),
        )));
    }
    out.push(Draw::Shape(Shape {
        stroke: Some((r * 0.11, Color::WHITE)),
        shadow: Some(drop_shadow(r * 0.5, 0.4)),
        ..disc(at, r, brand.primary)
    }));
    let text = number.to_string();
    let f = fit(
        &text,
        Type::new(FontFamily::Sora, 750, r * 1.05),
        r * 1.35,
        r * 1.5,
        1,
    );
    let spans = f.plain(brand.primary.readable_on());
    out.push(Draw::Text(f.block(at.x, at.y - f.h / 2.0, Align::Center, spans)));
}

fn progress_bar(
    ctx: &SceneContext,
    t: Us,
    top: bool,
    color: Color,
    cv: &Canvas,
    a: &Anim,
    out: &mut Vec<Draw>,
) {
    let total = ctx.map.duration.max(1) as f64;
    let h = cv.s * 0.0075;
    // Comes from outside the frame.
    let y = if top {
        -h * (1.0 - a.draw)
    } else {
        cv.h - h * a.draw
    };
    let done = (t as f64 / total).clamp(0.0, 1.0) as f32 * cv.w;
    let gap = cv.s * 0.003;
    let min = cv.s * 0.02;
    // One piece per chapter, as in the players people know.
    let mut from = 0.0;
    let ends = ctx
        .chapters
        .iter()
        .map(|c| (*c as f64 / total) as f32 * cv.w)
        .chain([cv.w]);
    for end in ends {
        if end - from < min && end < cv.w {
            continue;
        }
        let right = if end < cv.w { end - gap } else { end };
        out.push(Draw::Shape(fill(
            Rect::new(from, y, right - from, h),
            0.0,
            Color::WHITE.alpha(0.24),
        )));
        if done > from {
            out.push(Draw::Shape(fill(
                Rect::new(from, y, done.min(right) - from, h),
                0.0,
                color,
            )));
        }
        from = end;
    }
}

/// Rounded rectangle or ellipse as a closed line that starts at the top left, to be drawn along.
fn perimeter(r: Rect, radius: f32, ellipse: bool) -> Vec<Vec2> {
    let c = r.center();
    let mut v = vec![];
    if ellipse {
        for i in 0..=72 {
            let a = (i as f32 / 72.0 - 0.375) * std::f32::consts::TAU;
            v.push(Vec2::new(c.x + a.cos() * r.w / 2.0, c.y + a.sin() * r.h / 2.0));
        }
        return v;
    }
    let q = radius.min(r.w / 2.0).min(r.h / 2.0);
    v.push(Vec2::new(r.x + q, r.y));
    let corners = [
        (Vec2::new(r.right() - q, r.y + q), -0.25),
        (Vec2::new(r.right() - q, r.bottom() - q), 0.0),
        (Vec2::new(r.x + q, r.bottom() - q), 0.25),
        (Vec2::new(r.x + q, r.y + q), 0.5),
    ];
    for (c, from) in corners {
        for i in 0..=6 {
            let a = (from + 0.25 * i as f32 / 6.0) * std::f32::consts::TAU;
            v.push(Vec2::new(c.x + a.cos() * q, c.y + a.sin() * q));
        }
    }
    v
}

// ----------------------------------------------------------------------------------------- lower third

/// Name strip: an accent grows, a panel slides out of it, and the two lines arrive one after the other.
pub struct LowerThird<'a> {
    pub rect: Rect,
    title: Fitted<'a>,
    subtitle: Fitted<'a>,
    right: bool,
    s: f32,
}
impl<'a> LowerThird<'a> {
    pub fn new(
        ctx: &SceneContext,
        title: &'a str,
        subtitle: &'a str,
        right: bool,
        r: TimeRange,
        cv: &Canvas,
    ) -> Option<Self> {
        let s = cv.s;
        let font = ctx.project.brand.font;
        let max = if cv.w > cv.h * 1.05 {
            cv.w * 0.46
        } else {
            cv.w * 0.8
        };
        let title = fit(title, Type::new(font, 750, 0.04 * s).lh(1.16), max, 0.1 * s, 2);
        let subtitle = fit(
            subtitle,
            Type::new(FontFamily::Inter, 500, 0.0255 * s).lh(1.28),
            max,
            0.07 * s,
            2,
        );
        if title.is_empty() && subtitle.is_empty() {
            return None;
        }
        let gap = if title.is_empty() || subtitle.is_empty() {
            0.0
        } else {
            0.006 * s
        };
        let w = title.w.max(subtitle.w) + 0.062 * s;
        let h = title.h + gap + subtitle.h + 0.036 * s;
        let edge = 0.05 * s + ctx.project.canvas.padding.min(0.06) * 0.3 * s;
        let bottom = cv.h * if cv.tall() { 0.8 } else { 0.915 };
        let x = if right { cv.w - edge - w } else { edge };
        let mut rect = Rect::new(x, bottom - h, w, h);
        // Next to the camera when it is in the same corner, as a name tag; above it when there is no room.
        if let Some(b) = ctx
            .bubble_over(r, cv)
            .filter(|b| intersect(*b, grow(rect, 0.015 * s)).is_some())
        {
            let beside = if right {
                b.x - 0.025 * s - w
            } else {
                b.right() + 0.025 * s
            };
            if beside >= edge * 0.5 && beside + w <= cv.w - edge * 0.5 {
                rect.x = beside;
                rect.y = (b.center().y - h / 2.0).min(rect.y);
            } else {
                rect.y = b.y - 0.025 * s - h;
            }
        }
        Some(Self {
            rect,
            title,
            subtitle,
            right,
            s,
        })
    }
    fn draw(&self, brand: &BrandKit, (into, gone): (f32, f32), out: &mut Vec<Draw>) {
        let (s, r) = (self.s, self.rect);
        let gone = ease::smooth(gone);
        let accent = ease::spring(ease::part(into, 0.0, 0.45)) * (1.0 - ease::part(gone, 0.6, 0.4));
        let open = ease::spring(ease::part(into, 0.15, 0.65)) * (1.0 - ease::part(gone, 0.0, 0.8));
        let bar = 0.0085 * s;
        let bar_x = if self.right { r.right() - bar } else { r.x };
        if open > 0.0 {
            let radius = 0.012 * s;
            let mut v = vec![Draw::Shape(fill(r, radius, Color::hex(0x101218).alpha(0.88)))];
            let line = |k: f32, f: &Fitted, y: f32, color: Color, v: &mut Vec<Draw>| {
                if f.is_empty() || k <= 0.0 {
                    return;
                }
                let k = ease::out(k);
                let dir = if self.right { 1.0 } else { -1.0 };
                let (x, align) = if self.right {
                    (r.right() - 0.034 * s, Align::Right)
                } else {
                    (r.x + 0.034 * s, Align::Left)
                };
                v.push(Draw::Text(TextBlock {
                    opacity: k,
                    ..f.block(x + dir * 0.03 * s * (1.0 - k), y, align, f.plain(color))
                }));
            };
            let y = r.y + 0.018 * s;
            line(ease::part(into, 0.35, 0.5), &self.title, y, Color::WHITE, &mut v);
            let below = r.bottom() - 0.018 * s - self.subtitle.h;
            let soft = Color::WHITE.alpha(0.74);
            line(ease::part(into, 0.5, 0.5), &self.subtitle, below, soft, &mut v);
            if open < 1.0 {
                let w = r.w * open;
                let x = if self.right { r.right() - w } else { r.x };
                v = vec![Draw::Group(Group {
                    layers: v,
                    clip: Some((Rect::new(x, r.y, w, r.h), radius.min(w / 2.0))),
                    ..Group::default()
                })];
            }
            out.append(&mut v);
        }
        if accent > 0.0 {
            let h = r.h * accent;
            out.push(Draw::Shape(fill(
                Rect::new(bar_x, r.center().y - h / 2.0, bar, h),
                bar / 2.0,
                brand.primary,
            )));
        }
    }
}

/// Lower thirds on screen at some moment of `during`, for captions to stay clear of them.
pub fn lower_thirds(ctx: &SceneContext, during: TimeRange, cv: &Canvas) -> Vec<Rect> {
    ctx.overlays
        .iter()
        .filter_map(|(o, ranges)| {
            let OverlayKind::LowerThird {
                title,
                subtitle,
                right,
            } = &o.kind
            else {
                return None;
            };
            let r = ranges.iter().find(|r| r.overlaps(&during))?;
            LowerThird::new(ctx, title, subtitle, *right, *r, cv).map(|l| l.rect)
        })
        .collect()
}
