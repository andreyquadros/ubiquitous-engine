//! Shortcut badges: key caps that press down each time the shortcut is used.

use super::captions::{self, clear, margins};
use super::draw::*;
use super::ease;
use super::overlays::lower_thirds;
use super::pointer::KeyAt;
use super::text::{fit, width, Type};
use super::xform::*;
use super::SceneContext;
use crate::geom::{Color, Rect, Vec2};
use crate::model::{Align, CaptionPosition, FontFamily};
use crate::time::{TimeRange, Us, MS};

const STAY: Us = 1400 * MS;
/// The same shortcut again within this time adds to the badge on screen.
const REPEAT: Us = 1200 * MS;

#[derive(Debug, Clone, PartialEq)]
pub struct Badge {
    pub range: TimeRange,
    pub keys: Vec<String>,
    pub presses: Vec<Us>,
    /// The one before was still there: this one takes its place without a pause.
    follows: bool,
}

pub fn badges(keys: &[KeyAt], ends: &[Us]) -> Vec<Badge> {
    let mut v: Vec<Badge> = vec![];
    for k in keys {
        // A badge does not outlive the clip in which it was pressed.
        let clip = ends[ends
            .partition_point(|e| *e <= k.t)
            .min(ends.len().saturating_sub(1))..]
            .first()
            .copied()
            .unwrap_or(Us::MAX);
        let end = (k.t + STAY).min(clip);
        let follows = match v.last_mut() {
            Some(l)
                if l.keys == k.keys
                    && k.t - l.presses.last().copied().unwrap_or(k.t) < REPEAT
                    && l.range.end >= k.t =>
            {
                l.range.end = end;
                l.presses.push(k.t);
                continue;
            }
            Some(l) if l.range.end > k.t => {
                l.range.end = k.t;
                true
            }
            _ => false,
        };
        v.push(Badge {
            range: TimeRange::new(k.t, end),
            keys: k.keys.clone(),
            presses: vec![k.t],
            follows,
        });
    }
    v.retain(|b| !b.range.is_empty());
    v
}

/// A badge measured and in its place, which does not depend on the instant.
struct Placed {
    area: Rect,
    /// Of the keys.
    h: f32,
    /// Width of each one.
    caps: Vec<f32>,
    /// "×3"
    count: String,
}
fn place(ctx: &SceneContext, b: &Badge, captions: bool, cv: &Canvas) -> Placed {
    let style = &ctx.project.keys;
    // A full row of modifiers must fit a phone.
    let mut h = 0.062 * style.size * cv.s;
    let count = if b.presses.len() > 1 {
        format!("×{}", b.presses.len())
    } else {
        String::new()
    };
    let widths = |h: f32| -> (Vec<f32>, f32, f32) {
        let caps: Vec<f32> = b
            .keys
            .iter()
            .map(|k| (width(k, FontFamily::Inter, 650, h * 0.46) + h * 0.62).max(h))
            .collect();
        let extra = if count.is_empty() {
            0.0
        } else {
            width(&count, FontFamily::Inter, 700, h * 0.42) + h * 0.2
        };
        let total = caps.iter().sum::<f32>() + h * 0.16 * (caps.len() as f32 - 1.0) + extra;
        (caps, extra, total)
    };
    let (mut caps, _, mut total) = widths(h);
    let room = cv.w * 0.86;
    if total > room {
        h *= room / total;
        (caps, _, total) = widths(h);
    }
    let (top, bottom) = margins(cv);
    let mut area = Rect::new(
        (cv.w - total) / 2.0,
        match style.position {
            CaptionPosition::Top => cv.h * top,
            CaptionPosition::Middle => (cv.h - h) / 2.0,
            CaptionPosition::Bottom => cv.h * (1.0 - bottom) - h,
        },
        total,
        h,
    );
    let mut others = lower_thirds(ctx, b.range, cv);
    others.extend(ctx.bubble_over(b.range, cv));
    if captions && ctx.project.captions.enabled {
        others.extend(captions::areas(ctx, b.range, cv, 4));
    }
    clear(&mut area, style.position, &others, cv);
    Placed { area, h, caps, count }
}
/// Places taken by the badges shown in `during`.
pub fn areas(ctx: &SceneContext, during: TimeRange, cv: &Canvas) -> Vec<Rect> {
    if !ctx.project.keys.enabled {
        return vec![];
    }
    let from = ctx.badges.partition_point(|b| b.range.end <= during.start);
    ctx.badges[from..]
        .iter()
        .take_while(|b| b.range.start < during.end)
        .take(8)
        .map(|b| place(ctx, b, true, cv).area)
        .collect()
}

pub fn draw(ctx: &SceneContext, t: Us, captions: bool, cv: &Canvas, out: &mut Vec<Draw>) {
    let style = &ctx.project.keys;
    let i = ctx.badges.partition_point(|b| b.range.start <= t);
    let Some(b) = i.checked_sub(1).and_then(|i| ctx.badges.get(i)) else {
        return;
    };
    if !style.enabled || !b.range.contains(t) {
        return;
    }
    let Placed { area, h, caps, count } = place(ctx, b, captions, cv);
    let times = b.presses.iter().filter(|p| **p <= t).count();
    let into = ease::part(ease::since(t, b.range.start), 0.0, 0.22);
    let left = ease::since(b.range.end, t);
    let next = ctx.badges.get(i).is_some_and(|n| n.follows);
    let gone = if next { 1.0 } else { ease::ramp(0.0, 0.25, left) };
    let opacity = if b.follows {
        1.0
    } else {
        ease::ramp(0.0, 0.6, into)
    } * gone;
    // The last press, seen on the caps: down fast, up slowly.
    let e = b.presses[..times].last().map_or(1.0, |p| ease::since(t, *p));
    let press = ease::ramp(0.0, 0.05, e) * (1.0 - ease::ramp(0.09, 0.3, e));

    let mut v = vec![];
    let mut x = area.x;
    let radius = h * 0.24;
    let lip = h * 0.09;
    for (key, w) in b.keys.iter().zip(&caps) {
        let y = area.y + lip * press;
        v.push(Draw::Shape(Shape {
            shadow: Some(drop_shadow(h * 0.22, 0.4)),
            ..fill(Rect::new(x, area.y + lip, *w, h), radius, Color::hex(0x0B0C10))
        }));
        v.push(Draw::Shape(Shape {
            stroke: Some((h * 0.02, Color::WHITE.alpha(0.16))),
            fill: Paint::Linear {
                from: Color::hex(0x3A3D48),
                to: Color::hex(0x24262E),
                angle: 90.0,
            },
            ..fill(Rect::new(x, y, *w, h), radius, Color::BLACK)
        }));
        let f = fit(
            key,
            Type::new(FontFamily::Inter, 650, h * 0.46),
            w - h * 0.2,
            h,
            1,
        );
        if !f.is_empty() {
            let spans = f.plain(Color::WHITE);
            v.push(Draw::Text(f.block(
                x + w / 2.0,
                y + (h - f.h) / 2.0,
                Align::Center,
                spans,
            )));
        }
        x += w + h * 0.16;
    }
    if times > 1 {
        let f = fit(&count, Type::new(FontFamily::Inter, 700, h * 0.42), cv.w, h, 1);
        let k = 1.0 + 0.18 * press;
        let spans = f.plain(Color::WHITE);
        let mut b = f.block(x + h * 0.04, area.y + (h - f.h) / 2.0, Align::Left, spans);
        b.scale = k;
        b.shadow = Some(drop_shadow(h * 0.1, 0.6));
        // The number grows with each press but keeps its place.
        b.spans = vec![TextSpan::new(format!("×{times}"), Color::WHITE, 700)];
        v.push(Draw::Text(b));
    }
    let dir = if style.position == CaptionPosition::Top {
        -1.0
    } else {
        1.0
    };
    let k = if b.follows {
        1.0
    } else {
        0.86 + 0.14 * ease::back(into)
    };
    let by = Vec2::new(
        0.0,
        if b.follows {
            0.0
        } else {
            dir * h * 0.3 * (1.0 - ease::out(into))
        },
    );
    transform_all(&mut v, area.center(), k, by);
    fade_all(&mut v, opacity);
    out.append(&mut v);
}
