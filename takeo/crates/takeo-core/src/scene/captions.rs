//! Captions: five ways of showing the words being said, in a place that is safe on every shape of canvas and
//! clear of the camera and of the lower thirds.

use super::draw::*;
use super::ease;
use super::overlays::lower_thirds;
use super::text::{fit, Fitted, Type};
use super::xform::{fill, grow, intersect, Canvas};
use super::SceneContext;
use crate::captions::Cue;
use crate::geom::{Color, Rect, Vec2};
use crate::model::{Align, CameraLayout, CaptionPosition, CaptionTemplate};
use crate::time::{TimeRange, Us, MS};

/// Distance from the edge, as a fraction of the height. On a phone the buttons and the description of the app
/// cover the bottom fifth.
pub fn margins(cv: &Canvas) -> (f32, f32) {
    if cv.h > cv.w * 1.5 {
        (0.13, 0.21)
    } else if cv.h >= cv.w * 0.95 {
        (0.08, 0.1)
    } else {
        (0.07, 0.075)
    }
}
/// Index of the cue on screen. The last one to start wins where two overlap.
fn cue_at(cues: &[Cue], t: Us) -> Option<usize> {
    let i = cues.partition_point(|c| c.start <= t);
    (i.saturating_sub(4)..i).rev().find(|i| t < cues[*i].end)
}

struct Placed<'a> {
    fitted: Fitted<'a>,
    /// Box around the text, padding included.
    area: Rect,
    pad: Vec2,
}

fn text_of(ctx: &SceneContext, cue: &Cue) -> String {
    // Words joined with their line breaks. A break inside a word would shift the words after it.
    let mut s = String::new();
    for (i, w) in cue.words.iter().enumerate() {
        if i > 0 {
            s.push(if cue.lines.contains(&i) { '\n' } else { ' ' });
        }
        let mut any = false;
        for part in w.text.split_whitespace() {
            if any {
                s.push('\u{a0}');
            }
            any = true;
            if ctx.project.captions.uppercase {
                s.extend(part.chars().flat_map(char::to_uppercase));
            } else {
                s.push_str(part);
            }
        }
        if !any {
            s.push('\u{200b}');
        }
    }
    s
}

/// Where a cue goes. It depends on the whole cue and not on the instant, so it never moves while it is read.
fn place<'a>(ctx: &SceneContext, cue: &Cue, text: &'a str, cv: &Canvas) -> Placed<'a> {
    let style = &ctx.project.captions;
    let pop = style.template == CaptionTemplate::Pop;
    let size = style.size * cv.s * if pop { 1.65 } else { 1.0 };
    let weight = match style.template {
        CaptionTemplate::Classic => 550,
        CaptionTemplate::Karaoke | CaptionTemplate::Reveal => 650,
        CaptionTemplate::Pill => 700,
        CaptionTemplate::Pop => 800,
    };
    let ty = Type::new(style.font, weight, size).lh(if pop { 1.12 } else { 1.3 });
    let widest = if cv.w > cv.h * 1.05 {
        cv.w * 0.72
    } else {
        cv.w * 0.86
    };
    let during = TimeRange::new(cue.start, cue.end.max(cue.start + 1));
    // Above the small camera, or between it and the screen, is the mouth of the person when they take the whole
    // picture: read while one becomes the other, it goes where it is clear for longer.
    let middle = (cue.start + cue.end) / 2;
    let small = ctx.camera_at(middle) != CameraLayout::Full;
    let bubble = ctx
        .bubble_over(during, cv)
        .filter(|_| small)
        .map(|b| grow(b, 0.02 * cv.s));
    let (top, bottom) = margins(cv);
    let seam = ctx
        .seam_at(middle, cv)
        .filter(|_| style.position == CaptionPosition::Bottom);

    let layout = |max_w: f32| {
        let rows = (cue.lines.len().max(usize::from(style.max_lines))).min(6);
        let fitted = fit(text, ty, max_w, cv.h * 0.4, rows);
        let pad = Vec2::new(0.55, 0.3) * fitted.ty.size;
        let (w, h) = (fitted.w + 2.0 * pad.x, fitted.h + 2.0 * pad.y);
        let y = match (style.position, seam) {
            (_, Some(y)) => y - h / 2.0,
            (CaptionPosition::Top, _) => cv.h * top,
            (CaptionPosition::Middle, _) => (cv.h - h) / 2.0,
            (CaptionPosition::Bottom, _) => cv.h * (1.0 - bottom) - h,
        };
        Placed {
            area: Rect::new((cv.w - w) / 2.0, y, w, h),
            fitted,
            pad,
        }
    };
    let mut p = layout(widest);
    let Some(b) = bubble.filter(|_| seam.is_none()) else {
        clear(&mut p.area, style.position, &lower_thirds(ctx, during, cv), cv);
        return p;
    };
    if intersect(p.area, b).is_some() {
        // Narrower but still centred reads better than off centre, as long as there is width left.
        let mid = cv.w / 2.0;
        let room = 2.0 * (b.x - mid).max(mid - b.right());
        let narrow = layout((room - 2.0 * p.pad.x).max(1.0));
        if room > cv.w * 0.42 && narrow.fitted.ty.size >= p.fitted.ty.size * 0.86 {
            p = narrow;
        }
    }
    let mut others = lower_thirds(ctx, during, cv);
    others.push(b);
    clear(&mut p.area, style.position, &others, cv);
    p
}

/// Moves `r` vertically until it touches none of `others`: up from the bottom, down from the top.
pub fn clear(r: &mut Rect, position: CaptionPosition, others: &[Rect], cv: &Canvas) {
    let from = r.y;
    let gap = 0.018 * cv.s;
    for _ in 0..others.len().min(8) + 1 {
        let Some(o) = others
            .iter()
            .find(|o| intersect(grow(**o, gap * 0.5), *r).is_some())
        else {
            return;
        };
        r.y = match position {
            CaptionPosition::Top => o.bottom() + gap,
            _ => o.y - gap - r.h,
        };
        if r.y < 0.02 * cv.h || r.bottom() > 0.98 * cv.h {
            // No free place: where it was asked to be.
            r.y = from;
            return;
        }
    }
}

/// Places taken by the first `most` captions shown during `t`, for others to stay clear of them.
pub fn areas(ctx: &SceneContext, during: TimeRange, cv: &Canvas, most: usize) -> Vec<Rect> {
    let from = ctx.cues.partition_point(|c| c.end <= during.start);
    ctx.cues[from..]
        .iter()
        .take_while(|c| c.start < during.end)
        .take(most)
        .map(|c| place(ctx, c, &text_of(ctx, c), cv).area)
        .collect()
}

pub fn draw(ctx: &SceneContext, t: Us, cv: &Canvas, out: &mut Vec<Draw>) {
    let style = &ctx.project.captions;
    let Some(n) = cue_at(&ctx.cues, t).filter(|_| style.enabled) else {
        return;
    };
    let cue = &ctx.cues[n];
    if cue.words.is_empty() {
        return;
    }
    let text = text_of(ctx, cue);
    let p = place(ctx, cue, &text, cv);
    if p.fitted.is_empty() {
        return;
    }
    let size = p.fitted.ty.size;
    let high = style.highlight.unwrap_or(ctx.project.brand.primary);
    // 0 before the word, 1 while it is said (until the next one starts, if it is close), 0 after.
    let said = |i: usize| -> f32 {
        let Some(w) = cue.words.get(i) else { return 0.0 };
        let end = match cue.words.get(i + 1) {
            Some(n) if n.start - w.end < 500 * MS => n.start,
            _ => w.end + 120 * MS,
        };
        let edge = 70.0 * MS as f32;
        ease::ramp(-edge, edge * 0.5, (t - w.start) as f32)
            * (1.0 - ease::ramp(-edge, edge * 0.5, (t - end) as f32))
    };
    let after = |i: usize| cue.words.get(i).map_or(1.0, |w| ease::since(t, w.start));
    let base = style.color;
    let spans = match style.template {
        CaptionTemplate::Classic => p.fitted.plain(base),
        CaptionTemplate::Karaoke => p.fitted.spans(base, |i, s| s.color = base.lerp(high, said(i))),
        CaptionTemplate::Pill => p.fitted.spans(base, |i, s| {
            let k = said(i);
            s.color = base.lerp(high.readable_on(), k);
            if k > 0.0 {
                s.pill = Some((high.fade(k), size * 0.17, size * 0.24));
            }
        }),
        CaptionTemplate::Pop => p.fitted.spans(base, |i, s| {
            let e = after(i);
            // All appear with the cue, small and dim; each one jumps when it is said.
            let k = ease::part(e, -0.04, 0.2);
            s.opacity = ease::lerp(0.0, 1.0, ease::ramp(0.0, 0.5, k));
            s.scale = 0.55 + 0.45 * ease::back(k) + 0.08 * said(i);
            s.color = base.lerp(high, said(i));
        }),
        CaptionTemplate::Reveal => p.fitted.spans(base, |i, s| {
            let k = ease::out(ease::part(after(i), -0.06, 0.24));
            s.opacity = k;
            s.offset.y = (1.0 - k) * size * 0.28;
        }),
    };
    let still = matches!(style.template, CaptionTemplate::Classic | CaptionTemplate::Pop);
    // Consecutive cues replace each other at once; only the first after a pause fades in.
    let before = n.checked_sub(1).and_then(|n| ctx.cues.get(n));
    let fresh = before.is_none_or(|c| cue.start - c.end >= 250 * MS);
    let k = if still || !fresh {
        1.0
    } else {
        ease::ramp(0.0, 0.14, ease::since(t, cue.start))
    };
    let boxed = style.background > 0.01 && style.template != CaptionTemplate::Pop;
    if boxed {
        // With one box for the whole cue the words can come one by one without it growing.
        out.push(Draw::Shape(Shape {
            opacity: k,
            ..fill(p.area, size * 0.32, Color::hex(0x0B0D12).alpha(style.background))
        }));
    }
    let light = base.luminance() > 0.4;
    out.push(Draw::Text(TextBlock {
        opacity: k,
        outline: (!boxed && style.template == CaptionTemplate::Pop)
            .then_some((size * 0.075, if light { Color::BLACK } else { Color::WHITE })),
        shadow: (!boxed).then_some(Shadow {
            offset: Vec2::new(0.0, size * 0.05),
            blur: size * 0.14,
            spread: 0.0,
            color: Color::BLACK.alpha(if light { 0.65 } else { 0.0 }),
        }),
        ..p.fitted
            .block(p.area.center().x, p.area.y + p.pad.y, Align::Center, spans)
    }));
}
