//! Openings, chapters and closings: five small pieces of motion design. Each one has a main movement (how the
//! title arrives), a secondary one that never stops, so the card is alive while it is read, and a place for the
//! brand's colours and logo.

use super::draw::*;
use super::ease;
use super::screen::background;
use super::text::{fit, typed, Fitted, Type, MONO};
use super::xform::*;
use super::SceneContext;
use crate::geom::{Color, Rect, Vec2};
use crate::model::{Align, Background, BrandKit, Card, CardTemplate, FontFamily};
use crate::time::Us;

/// One card at one instant.
struct Page<'a> {
    card: &'a Card,
    brand: &'a BrandKit,
    cv: Canvas,
    /// Seconds since it started, on a clock that runs faster on a card too short for the full entry.
    t: f32,
    /// Real seconds, for what goes on moving.
    age: f32,
    dur: f32,
    /// Colours that read on the background.
    text: Color,
    accent: Color,
}

/// Contrast ratio of WCAG.
fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.luminance() + 0.05, b.luminance() + 0.05);
    a.max(b) / a.min(b)
}
fn dark(c: Color, k: f32) -> Color {
    c.lerp(Color::hex(0x07080D), k)
}

/// `at` is timeline time, `t` and `dur` are seconds of the card's own clock. `exit` when it has to leave the
/// stage by itself, because no transition will do it.
pub fn draw(ctx: &SceneContext, card: &Card, at: Us, t: f32, dur: f32, exit: bool, cv: &Canvas) -> Vec<Draw> {
    let brand = &ctx.project.brand;
    let mut out = vec![];
    // The colour behind the title, as far as it can be known.
    let base = match &card.background {
        Some(b) => {
            background(ctx, b, at, cv, &mut out);
            match b {
                Background::Solid { color } => *color,
                Background::Gradient { from, to, .. } => from.lerp(*to, 0.5),
                Background::Mesh { colors, .. } if !colors.is_empty() => {
                    let k = 1.0 / colors.len() as f32;
                    colors.iter().fold(Color::BLACK, |a, c| {
                        Color::rgba(a.r + c.r * k, a.g + c.g * k, a.b + c.b * k, 1.0)
                    })
                }
                Background::Mesh { .. } => brand.secondary,
                Background::Image { .. } | Background::BlurredScreen { .. } => {
                    // Nothing is known about the picture, so it is darkened until white reads on it.
                    out.push(Draw::Shape(fill(cv.rect(), 0.0, Color::hex(0x07080D).alpha(0.5))));
                    Color::hex(0x20222A)
                }
            }
        }
        None => own_background(card.template, brand, at, cv, &mut out),
    };
    let text = if contrast(brand.text, base) >= 3.0 {
        brand.text
    } else {
        base.readable_on()
    };
    let accent = if contrast(brand.primary, base) >= 1.8 {
        brand.primary
    } else {
        text
    };
    let hurry = (dur / 2.4).clamp(0.2, 1.0);
    let p = Page {
        card,
        brand,
        cv: *cv,
        t: t / hurry,
        age: t,
        dur,
        text,
        accent,
    };
    let mut front = match card.template {
        CardTemplate::Rise => rise(&p),
        CardTemplate::Sweep => sweep(&p),
        CardTemplate::Typewriter => typewriter(&p),
        CardTemplate::Burst => burst(&p),
        CardTemplate::Minimal => minimal(&p),
    };
    if exit {
        let k = ease::part(t, dur - 0.32 * hurry, 0.3 * hurry);
        if k > 0.0 {
            let k = k * k;
            transform_all(
                &mut front,
                cv.center(),
                1.0 + 0.04 * k,
                Vec2::new(0.0, -0.02 * cv.s * k),
            );
            fade_all(&mut front, 1.0 - k);
        }
    }
    out.append(&mut front);
    out
}

/// Brand background of each template; returns its average colour.
fn own_background(k: CardTemplate, b: &BrandKit, at: Us, cv: &Canvas, out: &mut Vec<Draw>) -> Color {
    let age = crate::time::to_secs(at) as f32;
    let linear = |from: Color, to: Color, angle: f32| {
        Draw::Shape(Shape {
            fill: Paint::Linear { from, to, angle },
            ..fill(cv.rect(), 0.0, from)
        })
    };
    match k {
        CardTemplate::Rise => {
            out.push(Draw::Mesh(Mesh {
                colors: vec![
                    dark(b.secondary, 0.35),
                    b.secondary,
                    b.primary.lerp(b.secondary, 0.35),
                    dark(b.secondary, 0.72),
                ],
                phase: age * 1.6,
                opacity: 1.0,
            }));
            b.secondary.lerp(b.primary, 0.15)
        }
        CardTemplate::Sweep => {
            out.push(linear(dark(b.secondary, 0.45), dark(b.secondary, 0.7), 35.0));
            dark(b.secondary, 0.58)
        }
        CardTemplate::Typewriter => {
            out.push(linear(dark(b.secondary, 0.2), dark(b.primary, 0.72), 40.0));
            Color::hex(0x12141B)
        }
        CardTemplate::Burst => {
            out.push(linear(b.secondary, dark(b.secondary, 0.55), 90.0));
            dark(b.secondary, 0.28)
        }
        CardTemplate::Minimal => {
            out.push(linear(dark(b.secondary, 0.8), dark(b.secondary, 0.9), 90.0));
            dark(b.secondary, 0.85)
        }
    }
}

impl Page<'_> {
    /// Entry of something at `start`.
    fn k(&self, start: f32, dur: f32) -> f32 {
        ease::spring(ease::part(self.t, start, dur))
    }
    fn title_font(&self, size: f32, weight: u16) -> Type {
        Type::new(self.brand.font, weight, size * self.cv.s).lh(1.08)
    }
    fn small(&self, size: f32, weight: u16) -> Type {
        Type::new(FontFamily::Inter, weight, size * self.cv.s).lh(1.35)
    }
    /// Width for text; a phone gives almost all of it.
    fn column(&self, wide: f32) -> f32 {
        if self.cv.w > self.cv.h * 1.05 {
            self.cv.w * wide
        } else {
            self.cv.w * 0.84
        }
    }
    fn logo(&self, center: Vec2, h: f32, start: f32, out: &mut Vec<Draw>) {
        let Some(path) = self.brand.logo.as_ref().filter(|p| !p.is_empty()) else {
            return;
        };
        let k = ease::part(self.t, start, 0.55);
        if k > 0.0 {
            let z = 0.7 + 0.3 * ease::back(k);
            out.push(Draw::Image(Image {
                path: path.clone(),
                rect: Rect::from_center(center, h * 3.2 * z, h * z),
                radius: 0.0,
                cover: false,
                blur: 0.0,
                rotation: 0.0,
                opacity: ease::ramp(0.0, 0.5, k),
            }));
        }
    }
    fn has_logo(&self) -> bool {
        self.brand.logo.as_ref().is_some_and(|p| !p.is_empty())
    }
    /// Words rising one after the other.
    fn risen(&self, f: &Fitted, color: Color, start: f32, by: f32, dur: f32) -> Vec<TextSpan> {
        // A long title does not take longer to arrive.
        let by = by.min(0.6 / f.words().max(1) as f32);
        let size = f.ty.size;
        f.spans(color, |i, s| {
            let e = ease::part(self.t, start + by * i as f32, dur);
            let k = ease::spring(e);
            s.opacity = ease::ramp(0.0, 0.45, e);
            s.offset.y = (1.0 - k) * size * 0.75;
            s.scale = 0.94 + 0.06 * k;
        })
    }
}

fn soft_shadow(size: f32) -> Option<Shadow> {
    Some(Shadow {
        offset: Vec2::new(0.0, size * 0.05),
        blur: size * 0.2,
        spread: 0.0,
        color: Color::BLACK.alpha(0.28),
    })
}

/// Centred stack: logo, kicker, title, accent line, subtitle.
fn rise(p: &Page) -> Vec<Draw> {
    let (cv, s) = (&p.cv, p.cv.s);
    let mut v = vec![];
    // An orbit off the corner, with its planet: the movement that goes on.
    let c = Vec2::new(cv.w * 0.93, cv.h * 0.98);
    let open = p.k(0.0, 1.3);
    // The planets start where they never pass over the title.
    for (n, (r, turn)) in [(0.42, 1.1), (0.6, 1.42), (0.8, 1.5)].into_iter().enumerate() {
        let r = r * s * (0.75 + 0.25 * open) * (1.0 + 0.012 * p.age);
        v.push(Draw::Shape(ring(
            c,
            r,
            s * 0.0022,
            p.text.alpha((0.24 - 0.06 * n as f32) * open),
        )));
        let a = std::f32::consts::PI * turn + p.age * (0.16 - 0.04 * n as f32);
        let at = c + Vec2::new(a.cos(), a.sin()) * r;
        let color = if n == 1 { p.accent } else { p.text.alpha(0.7) };
        v.push(Draw::Shape(Shape {
            opacity: open,
            ..disc(at, s * (0.012 - 0.0025 * n as f32), color)
        }));
    }
    let glow = Vec2::new(cv.w * 0.08 + (p.age * 0.3).sin() * s * 0.02, cv.h * 0.1);
    v.push(Draw::Shape(Shape {
        opacity: open,
        ..disc(glow, s * 0.3, p.text.alpha(0.05))
    }));

    let col = p.column(0.76);
    let kicker = fit(&p.card.kicker, p.small(0.027, 650), col * 0.9, s * 0.08, 1);
    let title = fit(&p.card.title, p.title_font(0.128, 800), col, cv.h * 0.44, 4);
    let sub = fit(&p.card.subtitle, p.small(0.038, 450), col * 0.86, cv.h * 0.16, 3);
    let logo = if p.has_logo() { s * 0.09 } else { 0.0 };
    let gap = s * 0.034;
    let h = |x: f32, g: f32| if x > 0.0 { x + g } else { 0.0 };
    let kicker_h = if kicker.is_empty() {
        0.0
    } else {
        kicker.h + s * 0.024
    };
    let line = if title.is_empty() { 0.0 } else { s * 0.007 };
    let total = h(logo, gap) + h(kicker_h, gap) + title.h + h(line, gap * 1.1) + h(sub.h, gap);
    let (x, mut y) = (cv.w / 2.0, (cv.h - total) / 2.0);
    if logo > 0.0 {
        p.logo(Vec2::new(x, y + logo / 2.0), logo, 0.0, &mut v);
        y += logo + gap;
    }
    if !kicker.is_empty() {
        let k = p.k(0.1, 0.7);
        let r = Rect::from_center(
            Vec2::new(x, y + kicker_h / 2.0 + (1.0 - k) * s * 0.03),
            kicker.w + s * 0.052,
            kicker_h,
        );
        v.push(Draw::Shape(Shape {
            stroke: Some((s * 0.0016, p.text.alpha(0.3))),
            opacity: k,
            ..fill(r, r.h / 2.0, p.text.alpha(0.12))
        }));
        v.push(Draw::Text(TextBlock {
            opacity: k,
            ..kicker.block(
                x,
                r.center().y - kicker.h / 2.0,
                Align::Center,
                kicker.plain(p.text),
            )
        }));
        y += kicker_h + gap;
    }
    if !title.is_empty() {
        let spans = p.risen(&title, p.text, 0.2, 0.075, 0.85);
        v.push(Draw::Text(TextBlock {
            shadow: soft_shadow(title.ty.size),
            ..title.block(x, y, Align::Center, spans)
        }));
        y += title.h + gap;
        let k = p.k(0.65, 0.8);
        if k > 0.0 {
            let w = s * 0.13 * k;
            v.push(Draw::Shape(fill(
                Rect::from_center(Vec2::new(x, y + line / 2.0), w, line),
                line / 2.0,
                p.accent,
            )));
        }
        y += line + gap * 1.1;
    }
    if !sub.is_empty() {
        let k = p.k(0.75, 0.8);
        v.push(Draw::Text(TextBlock {
            opacity: k,
            ..sub.block(
                x,
                y + (1.0 - k) * s * 0.025,
                Align::Center,
                sub.plain(p.text.fade(0.84)),
            )
        }));
    }
    v
}

/// Left-aligned type, each line uncovered by a block of colour that sweeps over it.
fn sweep(p: &Page) -> Vec<Draw> {
    let (cv, s) = (&p.cv, p.cv.s);
    let wide = cv.w > cv.h * 1.05;
    let mut v = vec![];
    // Two leaning slabs come in from the right and keep drifting.
    let slab = |start: f32, x: f32, w: f32, color: Color, drift: f32| {
        let k = p.k(start, 1.1);
        let size = Vec2::new(w * s, cv.w.max(cv.h) * 1.7);
        let home = if wide { cv.w * x } else { cv.w * (x + 0.12) };
        let at = Vec2::new(home + (1.0 - k) * cv.w * 0.6 - drift * p.age * s, cv.h * 0.5);
        Draw::Shape(Shape {
            rotation: 14.0,
            ..fill(Rect::from_center(at, size.x, size.y), 0.0, color)
        })
    };
    v.push(slab(0.0, 0.99, 0.34, p.brand.primary, 0.006));
    v.push(slab(0.1, 0.875, 0.035, p.text.alpha(0.85), 0.014));
    v.push(slab(0.18, 0.835, 0.014, p.accent.alpha(0.7), 0.02));

    let left = cv.w * 0.08;
    let col = p.column(0.62).min(cv.w - 2.0 * left);
    let kicker = fit(&p.card.kicker, p.small(0.029, 650), col - s * 0.09, s * 0.08, 1);
    let title = fit(&p.card.title, p.title_font(0.142, 800), col, cv.h * 0.5, 4);
    let sub = fit(&p.card.subtitle, p.small(0.038, 450), col, cv.h * 0.16, 3);
    let gap = s * 0.036;
    let total = [kicker.h, title.h, sub.h]
        .iter()
        .filter(|h| **h > 0.0)
        .map(|h| h + gap)
        .sum::<f32>()
        - gap;
    let mut y = (cv.h - total.max(0.0)) / 2.0;
    if !kicker.is_empty() {
        let k = p.k(0.15, 0.6);
        let mid = y + kicker.h / 2.0;
        v.push(Draw::Shape(fill(
            Rect::new(left, mid - s * 0.003, s * 0.06 * k, s * 0.006),
            s * 0.003,
            p.accent,
        )));
        v.push(Draw::Text(TextBlock {
            opacity: ease::part(k, 0.3, 0.7),
            ..kicker.block(left + s * 0.085, y, Align::Left, kicker.plain(p.text.fade(0.9)))
        }));
        y += kicker.h + gap;
    }
    let ty = title.ty;
    let row = ty.size * ty.line_height;
    let by = 0.13f32.min(0.4 / title.lines.len().max(1) as f32);
    for (i, line) in title.lines.iter().enumerate() {
        let text = line.join(" ");
        let (w, start) = (ty.width(&text) + ty.size * 0.12, 0.2 + by * i as f32);
        let cover = ease::smooth(ease::part(p.t, start, 0.42));
        let reveal = ease::smooth(ease::part(p.t, start + 0.42, 0.5));
        let r = Rect::new(left, y + row * i as f32, w, row);
        if reveal > 0.0 {
            let block = Draw::Text(TextBlock {
                rect: Rect::new(left, r.y, w * 1.1, row),
                spans: vec![TextSpan::new(text, p.text, ty.weight)],
                font: ty.font,
                size: ty.size,
                line_height: ty.line_height,
                align: Align::Left,
                ..TextBlock::default()
            });
            v.push(if reveal < 1.0 {
                // Room above and below for accents and descenders.
                let seen = Rect::new(
                    left - ty.size * 0.1,
                    r.y - row * 0.2,
                    w * reveal + ty.size * 0.1,
                    row * 1.4,
                );
                Draw::Group(Group {
                    layers: vec![block],
                    clip: Some((seen, 0.0)),
                    ..Group::default()
                })
            } else {
                block
            });
        }
        if cover > 0.0 && reveal < 1.0 {
            let bar = Rect::new(
                left + w * reveal,
                r.y + row * 0.04,
                w * (cover - reveal).max(0.0),
                row * 0.94,
            );
            v.push(Draw::Shape(fill(bar, s * 0.004, p.accent)));
        }
    }
    y += title.h + gap;
    if !sub.is_empty() {
        let k = p.k(0.85, 0.8);
        v.push(Draw::Text(TextBlock {
            opacity: k,
            ..sub.block(
                left - (1.0 - k) * s * 0.03,
                y,
                Align::Left,
                sub.plain(p.text.fade(0.8)),
            )
        }));
    }
    let h = s * 0.065;
    p.logo(Vec2::new(left + h * 1.6, cv.h * 0.08 + h / 2.0), h, 0.3, &mut v);
    v
}

/// A terminal window where the title is typed.
fn typewriter(p: &Page) -> Vec<Draw> {
    let (cv, s) = (&p.cv, p.cv.s);
    let mut v = vec![];
    let mono = FontFamily::JetbrainsMono;
    let w = if cv.w > cv.h * 1.05 {
        cv.w * 0.7
    } else {
        cv.w * 0.88
    };
    let pad = s * 0.055;
    let inner = w - 2.0 * pad;
    let kicker = fit(
        &p.card.kicker,
        Type::new(mono, 500, 0.026 * s),
        inner - 0.05 * s,
        s * 0.06,
        1,
    );
    // The prompt takes two columns in front of every line.
    let ty = Type::new(mono, 700, 0.078 * s).lh(1.28);
    let title = fit(
        &p.card.title,
        ty,
        inner / (1.0 + 2.0 * MONO * 0.078 * s / inner),
        cv.h * 0.42,
        4,
    );
    let sub = fit(
        &p.card.subtitle,
        Type::new(mono, 400, 0.032 * s).lh(1.4),
        inner,
        cv.h * 0.16,
        3,
    );
    let bar = s * 0.052;
    let gap = s * 0.028;
    let body: f32 = [kicker.h, title.h, sub.h]
        .iter()
        .filter(|h| **h > 0.0)
        .map(|h| h + gap)
        .sum::<f32>()
        - gap;
    let h = bar + pad * 1.6 + body.max(s * 0.1);

    let k = p.k(0.0, 0.8);
    let float = (p.age * 0.9).sin() * s * 0.003;
    let win = Rect::new(
        (cv.w - w) / 2.0,
        (cv.h - h) / 2.0 + (1.0 - k) * s * 0.07 + float,
        w,
        h,
    );
    let paper = Color::hex(0x12141B);
    // A second window peeks out behind the first.
    v.push(Draw::Shape(Shape {
        opacity: k,
        ..fill(
            win.transformed(win.center(), 0.965, Vec2::new(0.0, -s * 0.034 * p.k(0.25, 0.9))),
            s * 0.02,
            p.brand.primary.alpha(0.55),
        )
    }));
    v.push(Draw::Shape(Shape {
        opacity: k,
        shadow: Some(drop_shadow(s * 0.1, 0.5)),
        stroke: Some((s * 0.0014, Color::WHITE.alpha(0.12))),
        ..fill(win, s * 0.02, paper)
    }));
    for (i, c) in [0xFF5F57, 0xFEBC2E, 0x28C840].into_iter().enumerate() {
        let at = Vec2::new(win.x + bar * (0.6 + 0.42 * i as f32), win.y + bar / 2.0);
        v.push(Draw::Shape(Shape {
            opacity: k,
            ..disc(at, bar * 0.13, Color::hex(c))
        }));
    }
    let ink = Color::hex(0xF2F4F8);
    let accent = if contrast(p.brand.primary, paper) >= 2.5 {
        p.brand.primary
    } else {
        ink
    };
    let left = win.x + pad;
    let mut y = win.y + bar + pad * 0.6;
    if !kicker.is_empty() {
        let text = format!("# {}", kicker.lines[0].join(" "));
        let ty = kicker.ty;
        v.push(Draw::Text(TextBlock {
            rect: Rect::new(left, y, inner, kicker.h),
            spans: vec![TextSpan::new(text, ink.alpha(0.5), ty.weight)],
            font: mono,
            size: ty.size,
            line_height: ty.line_height,
            align: Align::Left,
            opacity: p.k(0.25, 0.5),
            ..TextBlock::default()
        }));
        y += kicker.h + gap;
    }
    let ty = title.ty;
    let (col, row) = (MONO * ty.size, ty.size * ty.line_height);
    let lines: Vec<String> = title.lines.iter().map(|l| l.join(" ")).collect();
    let total: usize = lines.iter().map(|l| l.chars().count()).sum();
    // At a human pace, faster for a long title.
    let typing = (total as f32 * 0.055).clamp(0.2, (p.dur * 0.5).clamp(0.4, 1.7));
    let written = ease::part(p.t, 0.4, typing) * total as f32;
    let mut before = 0;
    let mut caret = Vec2::new(left + 2.0 * col, y);
    for (i, line) in lines.iter().enumerate() {
        let n = line.chars().count();
        let here = (written - before as f32).clamp(0.0, n as f32);
        let line_y = y + row * i as f32;
        if here > 0.0 || i == 0 {
            caret = Vec2::new(left + (2.0 + here.round()) * col, line_y);
        }
        if i == 0 {
            v.push(Draw::Text(TextBlock {
                rect: Rect::new(left, line_y, col * 3.0, row),
                spans: vec![TextSpan::new(">", accent, ty.weight)],
                font: mono,
                size: ty.size,
                line_height: ty.line_height,
                align: Align::Left,
                opacity: p.k(0.2, 0.4),
                ..TextBlock::default()
            }));
        }
        if here > 0.0 {
            v.push(Draw::Text(TextBlock {
                rect: Rect::new(left + 2.0 * col, line_y, (n as f32 + 2.0) * col, row),
                spans: typed(line, here / n.max(1) as f32, ink, ty.weight),
                font: mono,
                size: ty.size,
                line_height: ty.line_height,
                align: Align::Left,
                ..TextBlock::default()
            }));
        }
        before += n;
    }
    if !lines.is_empty() {
        // Solid while typing, blinking at rest.
        let rest = p.t - 0.4 - typing;
        let on = rest < 0.0 || (rest * 1.7).fract() < 0.55;
        if on && k > 0.5 {
            let r = Rect::new(caret.x + col * 0.08, caret.y + row * 0.14, col * 0.84, row * 0.72);
            v.push(Draw::Shape(fill(r, col * 0.08, accent.alpha(0.92))));
        }
        y += title.h + gap;
    }
    if !sub.is_empty() {
        let e = p.k(0.45 + typing, 0.6);
        v.push(Draw::Text(TextBlock {
            opacity: e,
            ..sub.block(
                left,
                y + (1.0 - e) * s * 0.012,
                Align::Left,
                sub.plain(ink.alpha(0.72)),
            )
        }));
    }
    let h = s * 0.06;
    p.logo(
        Vec2::new(cv.w / 2.0, (win.y - h * 1.3).max(cv.h * 0.03 + h / 2.0)),
        h,
        0.4,
        &mut v,
    );
    v
}

/// Rings and sparks burst from behind a title that pops.
fn burst(p: &Page) -> Vec<Draw> {
    let (cv, s) = (&p.cv, p.cv.s);
    let c = cv.center();
    let mut v = vec![];
    let halo = p.k(0.0, 0.9);
    v.push(Draw::Shape(disc(
        c,
        s * 0.47 * halo * (1.0 + 0.01 * (p.age * 1.3).sin()),
        p.brand.primary.lerp(p.brand.secondary, 0.55).alpha(0.5),
    )));
    let rings = [
        (0.014, 0.95),
        (0.004, 0.5),
        (0.007, 0.45),
        (0.003, 0.3),
        (0.002, 0.2),
    ];
    for (n, (width, opacity)) in rings.into_iter().enumerate() {
        let k = p.k(0.05 + 0.07 * n as f32, 1.0);
        if k <= 0.0 {
            continue;
        }
        let r = s * (0.3 + 0.115 * n as f32) * (0.25 + 0.75 * k) + s * 0.006 * p.age * (n + 1) as f32;
        let color = if n % 2 == 0 { p.accent } else { p.text };
        let width = s * width * (2.0 - k);
        // Steps back once the title is there to be read.
        let opacity = opacity * (1.0 - 0.6 * ease::ramp(0.5, 1.1, p.t) * f32::from(n == 0));
        v.push(Draw::Shape(ring(c, r, width, color.alpha(k * opacity))));
    }
    // Sparks fly once; small dots stay turning slowly on the second ring.
    let fly = ease::part(p.t, 0.08, 0.75);
    if fly > 0.0 && fly < 1.0 {
        for n in 0..16 {
            let a = std::f32::consts::TAU * (n as f32 + 0.5 * (n % 2) as f32) / 16.0;
            let dir = Vec2::new(a.cos(), a.sin());
            let reach = s * if n % 2 == 0 { 0.62 } else { 0.52 };
            let (far, near) = (ease::out(fly), ease::out((fly - 0.2).max(0.0)));
            v.push(Draw::Line(Line {
                points: vec![
                    c + dir * ease::lerp(s * 0.2, reach, near),
                    c + dir * ease::lerp(s * 0.2, reach, far),
                ],
                width: s * 0.006 * (1.0 - 0.6 * fly),
                color: if n % 3 == 0 { p.text } else { p.accent },
                arrow: false,
                draw: 1.0,
                shadow: None,
                opacity: 1.0 - ease::ramp(0.55, 1.0, fly),
            }));
        }
    }
    let turn = p.k(0.5, 0.8);
    for n in 0..3 {
        let a = std::f32::consts::TAU * n as f32 / 3.0 + 0.6 + p.age * 0.22;
        let at = c + Vec2::new(a.cos(), a.sin()) * (s * 0.415 + s * 0.012 * p.age);
        v.push(Draw::Shape(disc(at, s * 0.009 * turn, p.text)));
    }

    let col = p.column(0.8);
    let kicker = fit(&p.card.kicker, p.small(0.03, 700), col * 0.8, s * 0.08, 1);
    let title = fit(&p.card.title, p.title_font(0.15, 800), col, cv.h * 0.48, 4);
    let sub = fit(&p.card.subtitle, p.small(0.038, 500), col * 0.8, cv.h * 0.14, 3);
    let gap = s * 0.028;
    let total: f32 = [kicker.h, title.h, sub.h]
        .iter()
        .filter(|h| **h > 0.0)
        .map(|h| h + gap)
        .sum::<f32>()
        - gap;
    let mut y = (cv.h - total.max(0.0)) / 2.0;
    let (logo, top) = (s * 0.075, y);
    if !kicker.is_empty() {
        let k = p.k(0.3, 0.6);
        v.push(Draw::Text(TextBlock {
            opacity: k,
            ..kicker.block(
                c.x,
                y - (1.0 - k) * s * 0.02,
                Align::Center,
                kicker.plain(p.text.fade(0.92)),
            )
        }));
        y += kicker.h + gap;
    }
    if !title.is_empty() {
        let by = 0.09f32.min(0.5 / title.words() as f32);
        let spans = title.spans(p.text, |i, sp| {
            let e = ease::part(p.t, 0.22 + by * i as f32, 0.5);
            sp.scale = 0.4 + 0.6 * ease::back(e);
            sp.opacity = ease::ramp(0.0, 0.35, e);
        });
        v.push(Draw::Text(TextBlock {
            shadow: soft_shadow(title.ty.size),
            ..title.block(c.x, y, Align::Center, spans)
        }));
        y += title.h + gap;
    }
    if !sub.is_empty() {
        let k = p.k(0.7, 0.7);
        v.push(Draw::Text(TextBlock {
            opacity: k,
            ..sub.block(
                c.x,
                y + (1.0 - k) * s * 0.02,
                Align::Center,
                sub.plain(p.text.fade(0.88)),
            )
        }));
    }
    p.logo(
        Vec2::new(c.x, (top - gap * 1.6 - logo / 2.0).max(cv.h * 0.03 + logo / 2.0)),
        logo,
        0.35,
        &mut v,
    );
    v
}

/// Very little, slowly: for closings.
fn minimal(p: &Page) -> Vec<Draw> {
    let (cv, s) = (&p.cv, p.cv.s);
    let mut v = vec![];
    // Light that crosses the page while it is on screen.
    let k = ease::part(p.age, 0.0, p.dur.max(3.0));
    for (r, a) in [(0.62, 0.05), (0.42, 0.06), (0.24, 0.06)] {
        let at = Vec2::new(cv.w * (0.3 + 0.4 * ease::smooth(k)), cv.h * 1.12);
        v.push(Draw::Shape(Shape {
            opacity: ease::part(p.t, 0.0, 1.2),
            ..disc(at, r * s, p.accent.alpha(a))
        }));
    }
    let col = p.column(0.66);
    let kicker = fit(&p.card.kicker, p.small(0.026, 600), col, s * 0.07, 1);
    let title = fit(
        &p.card.title,
        p.title_font(0.088, 600).lh(1.16),
        col,
        cv.h * 0.4,
        4,
    );
    let sub = fit(&p.card.subtitle, p.small(0.034, 400), col, cv.h * 0.16, 3);
    let gap = s * 0.036;
    let logo = if p.has_logo() { s * 0.085 } else { 0.0 };
    let total: f32 = [logo * 1.2, kicker.h, title.h, sub.h]
        .iter()
        .filter(|h| **h > 0.0)
        .map(|h| h + gap)
        .sum::<f32>()
        + gap * 0.4;
    let mut y = (cv.h - total) / 2.0;
    let x = cv.w / 2.0;
    let mut text = vec![];
    if logo > 0.0 {
        p.logo(Vec2::new(x, y + logo / 2.0), logo, 0.0, &mut text);
        y += logo * 1.2 + gap;
    }
    let line = |f: &Fitted, start: f32, color: Color, y: &mut f32, text: &mut Vec<Draw>| {
        if !f.is_empty() {
            text.push(Draw::Text(TextBlock {
                opacity: ease::smooth(ease::part(p.t, start, 0.9)),
                ..f.block(x, *y, Align::Center, f.plain(color))
            }));
            *y += f.h + gap;
        }
    };
    line(&kicker, 0.1, p.accent, &mut y, &mut text);
    line(&title, 0.25, p.text, &mut y, &mut text);
    if !title.is_empty() && !sub.is_empty() {
        let w = s * 0.22 * ease::smooth(ease::part(p.t, 0.55, 1.0));
        text.push(Draw::Shape(fill(
            Rect::from_center(Vec2::new(x, y - gap * 0.3), w, (s * 0.0018).max(0.1)),
            0.0,
            p.text.alpha(0.35),
        )));
        y += gap * 0.4;
    }
    line(&sub, 0.6, p.text.fade(0.7), &mut y, &mut text);
    // Barely perceptible, but without it the card looks like a frozen video.
    transform_all(&mut text, cv.center(), 1.0 + 0.02 * k, Vec2::ZERO);
    v.append(&mut text);
    v
}
