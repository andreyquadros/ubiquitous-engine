//! How things on the timeline look.

use super::lanes::Item;
use super::{Scale, Wave};
use crate::editor::desk::Desk;
use crate::editor::doc::{clock, number};
use crate::editor::kit;
use crate::theme::{mono, semibold, Tokens};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rangef, Rect, Shape, Stroke, StrokeKind};
use takeo_core::model::{ClipSource, CutReason};
use takeo_core::time::{secs, to_secs, Us};

pub fn item(p: &Painter, r: Rect, seen: Rect, color: Color32, i: &Item, hot: bool, on: bool) {
    let fill = Tokens::BG0.lerp_to_gamma(color, if on || hot { 0.72 } else { 0.55 });
    p.rect_filled(r, 6, fill);
    if r.width() > 16.0 {
        let left = r.left().max(seen.left()) + 8.0;
        let clip = p.with_clip_rect(r.shrink2(vec2(4.0, 0.0)).intersect(p.clip_rect()));
        let c = Tokens::TEXT;
        let icon = clip.text(
            pos2(left, r.center().y),
            Align2::LEFT_CENTER,
            i.icon,
            FontId::proportional(13.0),
            c,
        );
        if r.right() - icon.right() > 16.0 {
            kit::elided(
                &clip,
                (pos2(icon.right() + 5.0, r.center().y), Align2::LEFT_CENTER),
                &i.label,
                semibold(11.5),
                c,
                r.right() - icon.right() - 12.0,
            );
        }
    }
    edges(p, r, hot, on);
}
fn edges(p: &Painter, r: Rect, hot: bool, on: bool) {
    if (hot || on) && r.width() > 22.0 {
        for x in [r.left() + 3.5, r.right() - 3.5] {
            p.vline(
                x,
                Rangef::new(r.center().y - 6.0, r.center().y + 6.0),
                Stroke::new(2.0, Color32::from_white_alpha(170)),
            );
        }
    }
    if on {
        p.rect_stroke(r, 6, Stroke::new(2.0, Color32::WHITE), StrokeKind::Inside);
    }
}

pub fn caption(p: &Painter, r: Rect, seen: Rect, i: &Item, hot: bool) {
    let r = r.shrink2(vec2(0.5, 1.0));
    let fill = Tokens::BG0.lerp_to_gamma(Tokens::CAPTION, if hot { 0.45 } else { 0.22 });
    p.rect_filled(r, 4, fill);
    if r.width() > 24.0 {
        kit::elided(
            p,
            (
                pos2(r.left().max(seen.left()) + 6.0, r.center().y),
                Align2::LEFT_CENTER,
            ),
            &i.label,
            FontId::proportional(11.0),
            Tokens::TEXT2.lerp_to_gamma(Tokens::CAPTION, 0.25),
            r.right() - r.left().max(seen.left()) - 10.0,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn clip(
    p: &Painter,
    r: Rect,
    seen: Rect,
    d: &Desk,
    index: usize,
    i: &Item,
    hot: bool,
    on: bool,
    s: Scale,
    wave: Wave,
) {
    let Some(c) = d.p().clips.get(index) else { return };
    let take = match &c.source {
        ClipSource::Take { take } => d.p().take(take),
        ClipSource::Card { .. } => None,
    };
    let base = if take.is_some() {
        Tokens::VIDEO
    } else {
        Tokens::MUSIC
    };
    p.rect_filled(
        r,
        7,
        Tokens::BG0.lerp_to_gamma(base, if hot || on { 0.62 } else { 0.5 }),
    );
    let inside = p.with_clip_rect(r.intersect(p.clip_rect()));
    // The name ends where the first mark of speed begins.
    let mut free = r.right() - 7.0;
    // Where it does not play at normal speed.
    for g in d.doc.map().segments.iter().filter(|g| g.clip == index) {
        let x = Rangef::new(s.x(g.out.start), s.x(g.out.end));
        if x.max < seen.left() || x.min > seen.right() || (g.speed - 1.0).abs() < 1e-6 {
            continue;
        }
        let q = Rect::from_x_y_ranges(x, r.y_range());
        inside.rect_filled(q, 0.0, Color32::from_white_alpha(18));
        if q.width() > 26.0 {
            if q.right() - 42.0 > r.left() + 30.0 {
                free = free.min(q.right() - 42.0);
            }
            let text = format!("{}×", number(g.speed, 2));
            inside.text(
                pos2(q.right() - 6.0, r.top() + 11.0),
                Align2::RIGHT_CENTER,
                text,
                mono(10.5),
                Tokens::TEXT,
            );
        }
    }
    if let Some(t) = take {
        let voice = [
            t.mic.as_ref(),
            Some(&t.screen).filter(|s| s.has_audio),
            t.system.as_ref(),
        ];
        if let Some(m) = voice.into_iter().flatten().find(|m| !m.path.is_empty()) {
            if let Some(peaks) = wave(&m.path) {
                let gain = c.volume.clamp(0.0, 1.5);
                waveform(&inside, r, seen, d, index, m.offset, &peaks, gain, s, base);
            }
        }
    }
    let left = r.left().max(seen.left()) + 9.0;
    let icon = inside.text(
        pos2(left, r.top() + 12.0),
        Align2::LEFT_CENTER,
        i.icon,
        FontId::proportional(13.0),
        Tokens::TEXT,
    );
    kit::elided(
        &inside,
        (pos2(icon.right() + 5.0, r.top() + 12.0), Align2::LEFT_CENTER),
        &i.label,
        semibold(11.5),
        Tokens::TEXT,
        (free - icon.right() - 5.0).min(260.0),
    );
    if c.transition.is_some() {
        let w = 13.0f32.min(r.width() / 2.0);
        p.add(Shape::convex_polygon(
            vec![
                r.left_bottom() + vec2(1.0, -2.0),
                r.left_bottom() + vec2(w, -2.0),
                r.left_bottom() + vec2(1.0, -2.0 - w),
            ],
            Color32::from_white_alpha(120),
            Stroke::NONE,
        ));
    }
    edges(p, r, hot, on);
}

/// One mesh per clip, one bar per two physical pixels, visible columns only.
#[allow(clippy::too_many_arguments)]
fn waveform(
    p: &Painter,
    r: Rect,
    seen: Rect,
    d: &Desk,
    index: usize,
    offset: Us,
    peaks: &super::peaks::Peaks,
    gain: f32,
    s: Scale,
    base: Color32,
) {
    let step = 2.0 / p.pixels_per_point();
    let (a, b) = (r.left().max(seen.left()), r.right().min(seen.right()));
    let n = ((b - a) / step).max(0.0) as usize;
    let color = base.lerp_to_gamma(Color32::WHITE, 0.45);
    let (cy, h) = (r.bottom() - 19.0, 16.0);
    let mut m = Mesh::default();
    m.reserve_vertices(n * 4);
    m.reserve_triangles(n * 2);
    let segs = &d.doc.map().segments;
    let mut k = segs.partition_point(|g| g.out.end <= s.t(a));
    for i in 0..n {
        let x = a + i as f32 * step;
        let (t0, t1) = (s.t(x), s.t(x + step));
        while segs.get(k).is_some_and(|g| g.out.end <= t0) {
            k += 1;
        }
        let Some(g) = segs.get(k).filter(|g| g.clip == index) else {
            continue;
        };
        let from = g.to_source(t0) - offset;
        let to = from + ((t1 - t0) as f64 * g.speed) as Us;
        // Silence is a thin line; where nothing was recorded there is none.
        let Some(v) = peaks.max(to_secs(from), to_secs(to)) else {
            continue;
        };
        let v = (v * gain * h).clamp(0.6, h);
        let i = m.vertices.len() as u32;
        for pos in [
            pos2(x, cy - v),
            pos2(x + step * 0.62, cy - v),
            pos2(x + step * 0.62, cy + v),
            pos2(x, cy + v),
        ] {
            m.vertices.push(Vertex {
                pos,
                uv: WHITE_UV,
                color,
            });
        }
        m.add_triangle(i, i + 1, i + 2);
        m.add_triangle(i, i + 2, i + 3);
    }
    p.add(m);
}

pub fn seam(p: &Painter, x: f32, row: Rect, hot: bool, on: bool, reason: CutReason) {
    let y = row.bottom();
    p.vline(x, row.y_range(), Stroke::new(1.5, Tokens::BG0));
    let color = if on || hot {
        Color32::WHITE
    } else {
        match reason {
            CutReason::Manual => Tokens::TEXT2,
            CutReason::Ai => Tokens::FOCUS,
            _ => Tokens::WARN,
        }
    };
    let w = if on || hot { 6.0 } else { 4.5 };
    p.add(Shape::convex_polygon(
        vec![pos2(x - w, y + 1.0), pos2(x, y - w * 1.7), pos2(x + w, y + 1.0)],
        color,
        Stroke::new(1.0, Tokens::BG0),
    ));
}

pub fn flag(p: &Painter, x: f32, ruler: Rect, tag: Rect, title: &str, hot: bool) {
    let c = if hot { Tokens::TEXT } else { Tokens::TEXT2 };
    p.vline(x, ruler.y_range(), Stroke::new(1.5, c));
    p.rect_filled(tag, 3, if hot { Tokens::BG4 } else { Tokens::BG3 });
    if tag.width() > 22.0 {
        kit::elided(
            p,
            (tag.left_center() + vec2(5.0, 0.0), Align2::LEFT_CENTER),
            title,
            FontId::proportional(10.5),
            c,
            tag.width() - 8.0,
        );
    }
}

pub fn ticks(p: &Painter, r: Rect, s: Scale) {
    let step = [
        0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0,
    ]
    .into_iter()
    .find(|v| v * s.pps >= 74.0)
    .unwrap_or(1800.0);
    let sub = step / 5.0;
    let mut i = (s.scroll / sub).floor() as i64;
    // Where the last number ends: a mark through it would change what it reads.
    let mut busy = f32::MIN;
    loop {
        let t = i as f64 * sub;
        let x = s.x(secs(t));
        if x > r.right() {
            break;
        }
        if x >= r.left() {
            if i % 5 == 0 {
                let text = p.text(
                    pos2(x + 4.0, r.bottom() - 11.0),
                    Align2::LEFT_TOP,
                    clock(secs(t), step < 1.0),
                    mono(10.0),
                    Tokens::TEXT3,
                );
                busy = text.right() + 2.0;
                p.vline(
                    x,
                    Rangef::new(r.bottom() - 9.0, r.bottom()),
                    Stroke::new(1.0, Tokens::TEXT3),
                );
            } else if x > busy {
                p.vline(
                    x,
                    Rangef::new(r.bottom() - 4.0, r.bottom()),
                    Stroke::new(1.0, Tokens::BG4),
                );
            }
        }
        i += 1;
    }
}
