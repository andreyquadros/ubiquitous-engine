//! Motion graphics made of what is being said: a sentence, a number, a list, a before and after. Each part
//! arrives when it is said, in a panel beside what is being shown or over the whole picture, out of focus
//! behind it.

use super::captions::{self, margins};
use super::draw::*;
use super::ease;
use super::keys;
use super::overlays::lower_thirds;
use super::text::{fit, Fitted, Type};
use super::xform::*;
use super::SceneContext;
use crate::figure::{is_power, Figure};
use crate::geom::{Color, Rect, Vec2};
use crate::icons;
use crate::model::{Align, AnimationKind, FontFamily, Highlight, HighlightLook, Overlay, OverlayKind};
use crate::motion::progress;
use crate::time::{to_secs, TimeRange, Us};
use std::f32::consts::TAU;

/// The panel, and what darkens the picture under the big letters.
pub(super) const INK: Color = Color::hex(0x10121A);
/// Lines of a list that can still be read at once.
const MOST_ROWS: usize = 8;
/// Seconds for which a value is read, once it is there, before the highlight begins to leave.
const READ: f32 = 0.7;
/// A count that would take about as little as this is not seen as one: the value comes as it is.
const COUNT: f32 = 0.3;
/// What is waits this long for what was to be struck out.
const STRUCK: f32 = 0.27;

// ---------------------------------------------------------------------------------------- what it says

/// What is written in a highlight, ready to be measured.
struct Words {
    kicker: String,
    lines: Vec<String>,
    /// Which words are between `*`, over all the lines. Only those of a sentence have a colour for that.
    marks: Vec<bool>,
    detail: String,
}
impl Words {
    fn of(h: &Highlight) -> Self {
        let line = |s: &str| glued(&s.split_whitespace().collect::<Vec<_>>().join(" "));
        let (mut lines, marks) = marked(&h.text);
        match h.look {
            _ if marks.is_empty() => lines.clear(),
            HighlightLook::Phrase => {}
            // A number is one line, whatever was typed.
            HighlightLook::Number => lines = vec![lines.join(" ")],
            HighlightLook::List => {
                lines.retain(|l| !l.is_empty());
                lines.truncate(MOST_ROWS);
            }
            HighlightLook::Compare => {
                // What was, even with nothing written yet, and all the rest is what is.
                let is = lines.split_off(1).join(" ");
                lines.push(is);
            }
        }
        lines.iter_mut().for_each(|l| *l = line(l));
        Self {
            kicker: line(&h.kicker).to_uppercase(),
            lines,
            marks,
            detail: line(&h.detail),
        }
    }
}
/// What is read as one thing stays on one line: a currency with its value, and a value with its thousands. And
/// the sign of a value is a sign, not a hyphen.
fn glued(line: &str) -> String {
    let digit = |c: char| c.is_ascii_digit();
    let mut out = String::with_capacity(line.len() + 8);
    let mut before = "";
    for w in line.split(' ') {
        let number = w.trim_start_matches(['-', '−', '+']).starts_with(digit);
        let money = before.ends_with(['$', '€', '£', '¥']) || ["USD", "EUR", "BRL"].contains(&before);
        let of_it = before.ends_with(digit) && (is_power(w) || w.starts_with(['%', '€', '£']));
        match (before.is_empty(), number && money || of_it) {
            (true, _) => {}
            (_, true) => out.push(NEVER_BROKEN),
            (_, false) => out.push(' '),
        }
        match w.strip_prefix('-').filter(|_| number) {
            Some(value) => out.extend(["−", value]),
            None => out.push_str(w),
        }
        before = w;
    }
    out
}
/// The space that never ends a line.
const NEVER_BROKEN: char = '\u{a0}';

/// The words of each line without the `*` around some of them, and which those are. One that has no pair stays.
pub fn marked(text: &str) -> (Vec<String>, Vec<bool>) {
    // The point after the last word may be out of the marks: `*aqui*.`
    let end = |w: &str| {
        w.trim_end_matches(|c: char| c != '*' && !c.is_alphanumeric())
            .len()
    };
    let closes = |w: &str| {
        let t = &w[..end(w)];
        t.ends_with('*') && t.chars().any(|c| c != '*')
    };
    let (mut lines, mut marks) = (vec![], vec![]);
    for line in text.split('\n') {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (mut on, mut out) = (false, vec![]);
        for (i, w) in words.iter().enumerate() {
            let opens = !on && w.starts_with('*') && w.chars().any(|c| c != '*');
            on |= opens && words[i..].iter().any(|w| closes(w));
            let last = on && closes(w);
            let mut w = String::from(if on && opens { w.trim_start_matches('*') } else { w });
            if last {
                let (text, after) = w.split_at(end(&w));
                w = format!("{}{after}", text.trim_end_matches('*'));
            }
            marks.push(on);
            on &= !last;
            out.push(w);
        }
        lines.push(out.join(" "));
    }
    (lines, marks)
}

/// When each of the `n` parts arrives, in seconds from the start of the element, which begins to leave `leaves`
/// seconds after it. Negative: it was there before.
fn beats(ctx: &SceneContext, o: &Overlay, h: &Highlight, r: TimeRange, n: usize, leaves: f32) -> Vec<f32> {
    /// The panel is there before what it says.
    const FIRST: f32 = 0.16;
    let len = to_secs(r.len()) as f32;
    let share = |most: f32, of: f32| most.min(of / n.max(1) as f32);
    let step = match h.look {
        HighlightLook::Phrase => share(0.085, 0.9),
        HighlightLook::List => share(0.4, len * 0.5),
        HighlightLook::Number | HighlightLook::Compare => share(0.7, len * 0.5),
    };
    // Somebody who changed the number of words changed what they are: the times are of others.
    let said = Some(h).filter(|h| h.beats.len() == n);
    let said = said.and_then(|h| ctx.map.said(o, h, r)).unwrap_or_default();
    // What is may be told before what was.
    let compare = h.look == HighlightLook::Compare;
    // Whatever became of the times, all of it is read before it leaves.
    let read = match h.look {
        HighlightLook::Phrase | HighlightLook::List => 0.5,
        HighlightLook::Number => READ + COUNT,
        HighlightLook::Compare => READ + COUNT + STRUCK,
    };
    let end = (leaves - read).max(FIRST);
    let mut last = FIRST;
    let mut beat = |i: usize| {
        let t = match said.get(i) {
            Some(_) if h.beats[i] < 0 => return -1.0,
            Some(t) => ease::since(*t, r.start),
            None => FIRST + 0.1 + step * i as f32,
        };
        // In order.
        last = t.max(if compare { FIRST } else { last }).min(end);
        last
    };
    (0..n).map(&mut beat).collect()
}

// ------------------------------------------------------------------------------------------- measures

/// Lengths as fractions of the shorter side of the video.
struct Sizes {
    kicker: f32,
    text: f32,
    number: f32,
    row: f32,
    versus: f32,
    detail: f32,
    icon: f32,
    /// Between the lines of the column.
    line: f32,
    /// Between the icon and the column.
    gap: f32,
    pad: Vec2,
}
const PANEL: Sizes = Sizes {
    kicker: 0.0235,
    text: 0.051,
    number: 0.112,
    row: 0.0375,
    versus: 0.062,
    detail: 0.029,
    icon: 0.1,
    line: 0.0115,
    gap: 0.03,
    pad: Vec2::new(0.037, 0.034),
};
const FULL: Sizes = Sizes {
    kicker: 0.031,
    text: 0.108,
    number: 0.23,
    row: 0.062,
    versus: 0.13,
    detail: 0.043,
    icon: 0.12,
    line: 0.034,
    gap: 0.045,
    pad: Vec2::ZERO,
};

enum Item<'a> {
    Kicker(Fitted<'a>),
    Words(Fitted<'a>),
    /// The number, its unit and the line under them, or the gauge around them.
    Number {
        number: Fitted<'a>,
        unit: Fitted<'a>,
        /// Radius of the gauge.
        gauge: f32,
    },
    /// A line of a list: which one, and the size of its number.
    Row(usize, Fitted<'a>, f32),
    Versus {
        old: Fitted<'a>,
        new: Fitted<'a>,
        /// Room for the arrow, across or down.
        arrow: f32,
        beside: bool,
    },
    Detail(Fitted<'a>),
}
/// Things one under the other.
#[derive(Default)]
struct Column<'a> {
    items: Vec<(f32, Vec2, Item<'a>)>,
    size: Vec2,
}
impl<'a> Column<'a> {
    fn push(&mut self, item: Item<'a>, size: Vec2, gap: f32) {
        let y = self.size.y + if self.items.is_empty() { 0.0 } else { gap };
        self.items.push((y, size, item));
        self.size = Vec2::new(self.size.x.max(size.x), y + size.y);
    }
    fn text(&mut self, item: impl Fn(Fitted<'a>) -> Item<'a>, f: Fitted<'a>, gap: f32) {
        if !f.is_empty() {
            let size = Vec2::new(f.w, f.h);
            self.push(item(f), size, gap);
        }
    }
}

/// A highlight as it is written, measured and coloured.
struct Page<'a> {
    h: &'a Highlight,
    words: &'a Words,
    /// The numbers of the lines, for those that count.
    figures: &'a [Option<Figure<'a>>],
    /// The lines without the unit of their number.
    big: &'a [String],
    z: &'a Sizes,
    font: FontFamily,
    s: f32,
    accent: Color,
    on_accent: Color,
    /// The same colour for what is thin: letters and lines.
    letters: Color,
}
impl<'a> Page<'a> {
    fn small(&self, size: f32, weight: u16) -> Type {
        Type::new(FontFamily::Inter, weight, size * self.s).lh(1.3)
    }
    fn title(&self, size: f32, weight: u16, line_height: f32) -> Type {
        Type::new(self.font, weight, size * self.s).lh(line_height)
    }
    fn gauge(&self) -> Option<f32> {
        let f = self.figures.first()?.as_ref()?;
        f.share().filter(|_| self.h.look == HighlightLook::Number)
    }
    /// Side of the icon, or of the gauge that takes its place in a panel.
    fn icon(&self) -> f32 {
        let gauge = self.gauge().is_some();
        let s = self.z.icon * self.s;
        match (gauge, self.h.full) {
            (true, true) => 0.0,
            (true, false) => s * 1.3,
            _ if icons::strokes(&self.h.icon).is_some() => s,
            _ => 0.0,
        }
    }
    fn column(&self, w: f32) -> Column<'a> {
        let (z, s, full) = (self.z, self.s, self.h.full);
        let mut c = Column::default();
        let kicker = fit(&self.words.kicker, self.small(z.kicker, 700), w, s, 2);
        c.text(Item::Kicker, kicker, 0.0);
        let line = z.line * s;
        let first = line
            * if self.h.look == HighlightLook::List {
                1.5
            } else {
                0.7
            };
        match self.h.look {
            HighlightLook::Phrase => {
                let f = fit(&self.big[0], self.title(z.text, 700, 1.17), w, s * 3.0, 5);
                c.text(Item::Words, f, first);
            }
            HighlightLook::Number => {
                let around = full && self.gauge().is_some();
                let size = z.number * if around { 0.62 } else { 1.0 };
                let gauge = if around { z.number * s * 0.95 } else { 0.0 };
                let w = if around { gauge * 1.5 } else { w };
                let number = fit(&self.big[0], self.title(size, 800, 1.05).tabular(), w, s, 1);
                let apart = number.ty.size * 0.17;
                let unit = self.figures[0].as_ref().map_or("", |f| f.unit);
                let ty = self.title(size * 0.36, 650, 1.12);
                let beside = w - number.w - apart;
                let whole = fit(unit, ty, beside.max(1.0), number.h, 2);
                let fits = !around && whole.ty.size >= ty.size * 0.8 && whole.h <= number.h;
                let unit = if fits { whole } else { fit(unit, ty, w, s, 2) };
                let inner = match (unit.is_empty(), fits) {
                    (true, _) => Vec2::new(number.w, number.h),
                    (_, true) => Vec2::new(number.w + apart + unit.w, number.h),
                    _ => Vec2::new(number.w.max(unit.w), number.h + unit.h),
                };
                let size = if around {
                    Vec2::new(gauge * 2.0, gauge * 2.0)
                } else {
                    inner
                };
                c.push(
                    Item::Number { number, unit, gauge },
                    size,
                    first * if around { 1.6 } else { 0.4 },
                );
            }
            HighlightLook::List => {
                let many = self.big.len().max(4) as f32;
                let size = z.row * (4.0 / many).sqrt();
                let disc = size * s * 1.5;
                let aside = disc * 1.42;
                let row = |l: &'a String, size: f32| {
                    fit(l, self.title(size, 600, 1.22), (w - aside).max(1.0), s, 2)
                };
                // All with the letters of the one that needs them smaller, unless it is a whole paragraph.
                let least = self.big.iter().map(|l| row(l, size).ty.size / s);
                let least = least.fold(size, f32::min).max(size * 0.5);
                for (i, l) in self.big.iter().enumerate() {
                    let f = row(l, least);
                    let size = Vec2::new(f.w + aside, f.h.max(disc));
                    c.push(
                        Item::Row(i, f, disc),
                        size,
                        if i == 0 { first } else { line * 1.2 },
                    );
                }
            }
            HighlightLook::Compare => {
                let one = |i: usize, size: f32, w: f32| {
                    let text = self.big.get(i).map_or("", String::as_str);
                    let k = if i == 0 { 0.8 } else { 1.0 };
                    fit(text, self.title(size * k, 750, 1.12).tabular(), w, s, 2)
                };
                let both = self.big.iter().all(|l| !l.is_empty());
                let apart = |k: f32| if both { k } else { 0.0 };
                // On one line, with no more room than it takes.
                let alone = |i: usize, size: f32| one(i, size, one(i, size, s * 40.0).w * 1.05);
                let across = |size: f32| {
                    let (old, new) = (alone(0, size), alone(1, size));
                    let arrow = size * s * apart(1.75);
                    (old.w + arrow + new.w, old, new, arrow)
                };
                // Side by side it is read at once, so it may be somewhat smaller for that.
                let most = across(z.versus).0;
                let (across, old, new, arrow) = across(z.versus * (w / most.max(1.0)).clamp(0.72, 1.0));
                if across <= w * 1.01 {
                    let size = Vec2::new(across, old.h.max(new.h));
                    c.push(
                        Item::Versus {
                            old,
                            new,
                            arrow,
                            beside: true,
                        },
                        size,
                        first,
                    );
                } else {
                    let (old, new) = (one(0, z.versus, w), one(1, z.versus, w));
                    let arrow = z.versus * s * apart(1.1);
                    let size = Vec2::new(old.w.max(new.w), old.h + arrow + new.h);
                    c.push(
                        Item::Versus {
                            old,
                            new,
                            arrow,
                            beside: false,
                        },
                        size,
                        first,
                    );
                }
            }
        }
        let detail = fit(&self.words.detail, self.small(z.detail, 500), w, s, 3);
        c.text(Item::Detail, detail, line);
        c
    }
}

/// Everything measured for the space there is: the shrinking is of the whole, so the parts keep their
/// proportions.
struct Layout<'a> {
    page: Page<'a>,
    column: Column<'a>,
    icon: f32,
    /// Of the panel, or of the group in the middle of the picture.
    size: Vec2,
}
/// Over the whole picture it goes on growing while it is read, `age` seconds after it appeared.
fn grown(age: f32) -> f32 {
    1.0 + 0.012 * age.clamp(0.0, 8.0)
}
impl<'a> Layout<'a> {
    /// `free` is the height that the captions and the badges leave to the whole picture.
    fn new(mut page: Page<'a>, free: f32, cv: &Canvas) -> Self {
        let full = page.h.full;
        let wide = cv.w > cv.h * 1.05;
        // Larger or smaller, it is written in the same lines.
        let k = page.h.size;
        let most = |w: f32, h: f32| Vec2::new((w * k).min(cv.w * 0.94), (h * k).min(cv.h * 0.9));
        let room = match (full, wide) {
            (true, true) => Vec2::new(cv.w * 0.8, free.min(cv.h * 0.72)),
            (true, false) => Vec2::new(cv.w * 0.86, free.min(cv.h * 0.56)),
            (false, true) => most((0.78 * cv.s).min(cv.w * 0.46), cv.h * 0.62),
            (false, false) => most(cv.w * 0.88, cv.h * 0.4),
        };
        loop {
            let (z, s) = (page.z, page.s);
            let icon = page.icon();
            let pad = z.pad * s;
            let gap = if icon > 0.0 { z.gap * s } else { 0.0 };
            let across = if full { 0.0 } else { icon + gap };
            let column = page.column((room.x - 2.0 * pad.x - across).max(1.0));
            let inner = if full {
                Vec2::new(column.size.x.max(icon), column.size.y + icon + gap)
            } else {
                Vec2::new(column.size.x + across, column.size.y.max(icon))
            };
            let size = inner + pad * 2.0;
            if (size.x <= room.x * 1.01 && size.y <= room.y) || s < cv.s * 0.3 {
                return Self {
                    page,
                    column,
                    icon,
                    size,
                };
            }
            page.s *= 0.93;
        }
    }
}

// ------------------------------------------------------------------------------------------- the place

/// The top and the bottom of the largest part of the picture that the captions and the badges leave free.
fn free(ctx: &SceneContext, during: TimeRange, cv: &Canvas) -> (f32, f32) {
    let (edge, apart) = (0.06 * cv.s, 0.03 * cv.s);
    let mut taken = captions::areas(ctx, during, cv, 24);
    taken.extend(keys::areas(ctx, during, cv));
    taken.sort_by(|a, b| a.y.total_cmp(&b.y));
    // Under the last one there is only the edge.
    let edges = taken.iter().map(|r| (r.y - apart, r.bottom() + apart));
    let (mut best, mut from) = ((edge, edge), edge);
    for (top, bottom) in edges.chain([(cv.h - edge, cv.h)]) {
        if top - from > best.1 - best.0 {
            best = (from, top);
        }
        from = from.max(bottom);
    }
    // With no room between them it is read under them, which is better than not at all.
    let least = 0.3 * cv.h;
    if best.1 - best.0 < least {
        let mid = ((best.0 + best.1) / 2.0).clamp(edge + least / 2.0, cv.h - edge - least / 2.0);
        best = (mid - least / 2.0, mid + least / 2.0);
    }
    best
}

/// The place of a panel that nobody has moved: the middle, 0..1 of the picture, and how much of its size it
/// has there. It is looked for on a picture of one size, so that the preview and the finished video have it in
/// the same place. `alone` does not look at the other panels.
fn place(ctx: &SceneContext, o: &Overlay, h: &Highlight, r: TimeRange, alone: bool) -> Option<(Vec2, f32)> {
    let (w, tall) = ctx.project.output_size(1080);
    let cv = Canvas::new(w, tall);
    let words = Words::of(h);
    let (figures, big) = figures(h, &words, ctx.decimal_comma);
    if words.lines.is_empty() {
        return None;
    }
    let page = Page::new(ctx, h, &words, &figures, &big, &cv);
    let size = Layout::new(page, cv.h, &cv).size;
    let mut before = vec![];
    if !alone {
        // The ones that come before it keep their place. Of more than two at once, each looks at the first.
        let earlier = ctx.overlays.iter().take_while(|(x, _)| !std::ptr::eq(x, o));
        for (x, ranges) in earlier {
            let OverlayKind::Highlight(hx) = &x.kind else {
                continue;
            };
            let Some(rx) = ranges.iter().find(|x| x.overlaps(&r)).filter(|_| !hx.full) else {
                continue;
            };
            before.extend(panel_of(ctx, x, hx, *rx, &cv));
            if before.len() == 3 {
                break;
            }
        }
    }
    let (rect, k) = spot(ctx, size, h.size == 1.0, r, before, &cv);
    let mid = rect.center();
    Some((Vec2::new(mid.x / cv.w, mid.y / cv.h), k))
}
/// The panel of another highlight.
fn panel_of(ctx: &SceneContext, o: &Overlay, h: &Highlight, r: TimeRange, cv: &Canvas) -> Option<Rect> {
    let words = Words::of(h);
    let (figures, big) = figures(h, &words, ctx.decimal_comma);
    if words.lines.is_empty() {
        return None;
    }
    let size = Layout::new(Page::new(ctx, h, &words, &figures, &big, cv), cv.h, cv).size;
    let (at, k) = match h.at {
        Some(at) => (at, 1.0),
        None => place(ctx, o, h, r, true)?,
    };
    Some(Rect::from_center(
        Vec2::new(at.x * cv.w, at.y * cv.h),
        size.x * k,
        size.y * k,
    ))
}

/// Where a panel of `size` hides the least while `during` lasts: clear of the camera, the captions, the
/// badges, the face and what somebody placed, and away from where the pointer goes. With `smaller`, some of
/// its size is given up when there is no such place for all of it.
fn spot(
    ctx: &SceneContext,
    size: Vec2,
    smaller: bool,
    during: TimeRange,
    panels: Vec<Rect>,
    cv: &Canvas,
) -> (Rect, f32) {
    let s = cv.s;
    let wide = cv.w > cv.h * 1.05;
    // What there is, and how bad it is to be over it.
    let mut others: Vec<(Rect, f32)> = vec![];
    let bubbles = ctx.bubbles(during, cv);
    let bubble = bubbles.iter().copied().reduce(union);
    others.extend(bubbles.into_iter().chain(panels).map(|r| (r, 30.0)));
    others.extend(lower_thirds(ctx, during, cv).into_iter().map(|r| (r, 30.0)));
    others.extend(
        captions::areas(ctx, during, cv, 24)
            .into_iter()
            .map(|r| (r, 30.0)),
    );
    others.extend(keys::areas(ctx, during, cv).into_iter().map(|r| (r, 12.0)));
    others.extend(ctx.placed(during, cv).into_iter().map(|r| (r, 12.0)));
    // The empty space around the recording comes before what is on it, above all where there is some of it.
    let (over, next) = if wide { (0.8, 0.12) } else { (1.6, 0.05) };
    others.extend(ctx.recording_over(during, cv).map(|r| (r, over)));
    // A few looks are enough: what is asked is where things happen, not how.
    const LOOKS: Us = 24;
    let pins = ctx.pins(during);
    for i in 0..LOOKS {
        let t = during.start + during.len() * (2 * i + 1) / (2 * LOOKS);
        let one = |of: f32| of / LOOKS as f32;
        others.extend(ctx.face_on(t, cv).map(|r| (r, one(20.0))));
        others.extend(ctx.pinned(&pins, t, cv).into_iter().map(|r| (r, one(12.0))));
        let near = |p| Rect::from_center(p, 0.09 * s, 0.09 * s);
        others.extend(ctx.pointer_on(t, cv).map(|p| (near(p), one(6.0))));
    }
    let hidden = |r: Rect| -> f32 {
        let r = grow(r, 0.012 * s);
        // To touch it is already bad.
        let part = |(o, w): &(Rect, f32)| {
            let share = |i: Rect| i.w * i.h / (o.w * o.h).min(r.w * r.h).max(1.0);
            intersect(r, *o).map_or(0.0, |i| w * (0.35 + share(i)))
        };
        others.iter().map(part).sum()
    };
    let mut best = (f32::MAX, Rect::new(0.0, 0.0, size.x, size.y), 1.0);
    let sizes: &[f32] = if smaller { &[1.0, 0.86, 0.74] } else { &[1.0] };
    for k in sizes {
        for (i, r) in places(size * *k, bubble, cv).into_iter().enumerate() {
            let cost = hidden(r) + next * i as f32 + 8.0 * (1.0 - k);
            if cost < best.0 {
                best = (cost, r, *k);
            }
        }
        // Clear of everything that matters.
        if best.0 < 1.5 {
            break;
        }
    }
    (best.1, best.2)
}
/// The places of a panel, the best ones first.
fn places(size: Vec2, bubble: Option<Rect>, cv: &Canvas) -> Vec<Rect> {
    let (top, bottom) = margins(cv);
    let (low, high) = (cv.h * top, cv.h * (1.0 - bottom));
    let left = 0.04 * cv.s;
    let right = cv.w - left - size.x;
    let middle = (cv.w - size.x) / 2.0;
    let y = |k: f32| low + (high - low - size.y).max(0.0) * k;
    let mut at: Vec<(f32, f32)> = vec![];
    if cv.w > cv.h * 1.05 {
        // Beside the camera there is already something to look at: the other side comes first.
        let on_the_right = bubble.is_some_and(|b| b.center().x > cv.w / 2.0);
        let (a, b) = if on_the_right {
            (left, right)
        } else {
            (right, left)
        };
        at.extend([
            (a, y(0.38)),
            (b, y(0.38)),
            (a, y(0.0)),
            (b, y(0.0)),
            (a, y(1.0)),
            (b, y(1.0)),
        ]);
        at.extend([(middle, y(0.0)), (middle, y(1.0))]);
    } else {
        at.extend([0.72, 0.12, 0.42, 1.0, 0.0, 0.55, 0.28].map(|k| (middle, y(k))));
        at.extend([(left, y(0.0)), (right, y(0.0)), (left, y(1.0)), (right, y(1.0))]);
        // Where the buttons may cover a part of it, when nothing else is left.
        at.push((middle, low * 0.66));
    }
    at.into_iter()
        .map(|(x, y)| Rect::new(x, y, size.x, size.y))
        .collect()
}

// ----------------------------------------------------------------------------------------- the drawing

/// A colour of at least this luminance, whatever the brand is.
fn bright(mut c: Color, least: f32) -> Color {
    while c.luminance() < least {
        c = c.lerp(Color::WHITE, 0.15);
    }
    c
}

/// The instant.
struct Now<'a> {
    page: &'a Page<'a>,
    beats: &'a [f32],
    /// Seconds since it appeared, on a clock that runs faster in a very short one.
    open: f32,
    age: f32,
    /// The age at which it begins to leave.
    leaves: f32,
}

impl<'a> Page<'a> {
    fn new(
        ctx: &SceneContext,
        h: &'a Highlight,
        words: &'a Words,
        figures: &'a [Option<Figure<'a>>],
        big: &'a [String],
        cv: &Canvas,
    ) -> Self {
        let brand = &ctx.project.brand;
        // White is read over the first, and the second is read over the dark.
        let color = h.color.unwrap_or(brand.primary).alpha(1.0);
        let accent = bright(color, 0.16);
        Self {
            h,
            words,
            figures,
            big,
            z: if h.full { &FULL } else { &PANEL },
            font: brand.font,
            // The size is of a panel.
            s: cv.s * if h.full { 1.0 } else { h.size },
            accent,
            on_accent: accent.readable_on(),
            letters: bright(color, 0.28),
        }
    }
}

/// Everything a highlight adds to the picture, back to front. Returns its panel, when it is one.
pub fn draw(
    ctx: &SceneContext,
    o: &Overlay,
    h: &Highlight,
    r: TimeRange,
    t: Us,
    cv: &Canvas,
    out: &mut Vec<Draw>,
) -> Option<Panel> {
    let words = Words::of(h);
    let n = match h.look {
        HighlightLook::Phrase => words.marks.len(),
        _ => words.lines.len(),
    };
    if n == 0 {
        return None;
    }
    let (figures, big) = figures(h, &words, ctx.decimal_comma);
    let page = Page::new(ctx, h, &words, &figures, &big, cv);
    let len = to_secs(r.len()) as f32;
    let still = o.enter.kind == AnimationKind::None;
    // Whoever switched the movement off sees it as it is after a while.
    let age = if still { 3.0 } else { ease::since(t, r.start) };
    let largest = grown(if still { age } else { len });
    let (top, bottom) = if h.full { free(ctx, r, cv) } else { (0.0, cv.h) };
    let l = Layout::new(page, (bottom - top) / largest, cv);
    let open = if still {
        9.0
    } else {
        age / (len / 2.0).clamp(0.3, 1.0)
    };
    let exit = if o.exit.kind == AnimationKind::None {
        0
    } else {
        o.exit.duration.clamp(0, r.len() * 45 / 100)
    };
    let gone = if exit == 0 {
        0.0
    } else {
        ease::smooth(progress(t, r.end - exit, exit))
    };
    let leaves = len - to_secs(exit) as f32;
    let beats = if still {
        vec![-1.0; n]
    } else {
        beats(ctx, o, h, r, n, leaves)
    };
    let now = Now {
        page: &l.page,
        beats: &beats,
        open,
        age,
        leaves,
    };
    let mut v = vec![];
    let mut there = None;
    if h.full {
        let k = ease::smooth(ease::part(open, 0.0, 0.38)) * (1.0 - gone) * o.opacity;
        behind(ctx, &now, k, cv, out);
        // In the middle of the picture, unless something else is there.
        let half = l.size.y * largest / 2.0;
        let mid = Vec2::new(cv.w / 2.0, (cv.h / 2.0).min(bottom - half).max(top + half));
        whole(&now, &l, mid, cv, &mut v);
        transform_all(&mut v, mid, grown(age) - 0.05 * gone, Vec2::ZERO);
        fade_all(&mut v, (1.0 - gone) * o.opacity);
    } else {
        let k = ease::spring(ease::part(open, 0.0, 0.55));
        let rect = panel(&now, &l, &mut v);
        let (at, fit) = match h.at {
            Some(at) => (at, 1.0),
            None => place(ctx, o, h, r, false)?,
        };
        let mid = Vec2::new(at.x * cv.w, at.y * cv.h);
        // It comes from the side of the picture where it is.
        let side = ((mid.x - cv.w / 2.0) / cv.w * 2.0).clamp(-1.0, 1.0);
        let from = Vec2::new(side * 0.05 * cv.s, 0.028 * cv.s * (1.0 - side.abs()));
        let by = from * (1.0 - k + gone * 0.7);
        transform_all(
            &mut v,
            rect.center(),
            fit * (0.9 + 0.1 * k - 0.04 * gone),
            mid - rect.center() + by,
        );
        fade_all(&mut v, ease::ramp(0.0, 0.16, open) * (1.0 - gone) * o.opacity);
        there = Some(Panel {
            id: o.id.clone(),
            rect: Rect::from_center(mid, rect.w * fit, rect.h * fit),
            size: h.size * fit,
        });
    }
    out.append(&mut v);
    there
}

/// The numbers of the lines, and the lines without the unit that is written smaller beside them.
fn figures<'a>(
    h: &Highlight,
    words: &'a Words,
    decimal_comma: bool,
) -> (Vec<Option<Figure<'a>>>, Vec<String>) {
    let counts = matches!(h.look, HighlightLook::Number | HighlightLook::Compare);
    let of = |l: &'a String| Figure::of(l, decimal_comma).filter(|_| counts);
    let figures: Vec<_> = words.lines.iter().map(of).collect();
    let mut big = words.lines.clone();
    match h.look {
        HighlightLook::Phrase => big = vec![words.lines.join("\n")],
        HighlightLook::Number => {
            if let Some(Some(f)) = figures.first() {
                big[0] = f.big();
            }
        }
        _ => {}
    }
    (figures, big)
}

/// The picture out of focus, darkened, with a glow of the brand that moves slowly.
fn behind(ctx: &SceneContext, now: &Now, k: f32, cv: &Canvas, out: &mut Vec<Draw>) {
    if k <= 0.001 {
        return;
    }
    let brand = &ctx.project.brand;
    out.push(Draw::Backdrop(Backdrop {
        rect: cv.rect(),
        radius: 0.0,
        mode: BackdropMode::Blur(cv.s * 0.03),
        opacity: k,
    }));
    let dark = |c: Color, k: f32| c.lerp(Color::hex(0x07080D), k);
    out.push(Draw::Mesh(Mesh {
        colors: vec![
            dark(brand.secondary, 0.62),
            dark(now.page.accent, 0.68),
            dark(brand.secondary, 0.82),
            dark(brand.secondary, 0.74),
        ],
        phase: now.age * 1.4,
        opacity: k * 0.86,
    }));
}

/// The group around `mid`.
fn whole(now: &Now, l: &Layout, mid: Vec2, cv: &Canvas, out: &mut Vec<Draw>) {
    let (p, s) = (now.page, now.page.s);
    let words = Rect::from_center(mid, l.size.x, l.size.y);
    // Rings that open behind the words and go on growing while they are read.
    for i in 0..3 {
        let e = ease::part(now.open, 0.06 * i as f32, 1.1);
        let r = cv.s * (0.5 + 0.17 * i as f32) * (0.6 + 0.4 * ease::out(e)) * (1.0 + 0.012 * now.age);
        let color = if i == 1 { p.accent } else { Color::WHITE };
        out.push(Draw::Shape(ring(
            mid,
            r,
            cv.s * 0.0022,
            color.alpha((0.17 - 0.04 * i as f32) * ease::ramp(0.0, 0.4, e)),
        )));
        let a = TAU * (0.12 + 0.37 * i as f32) + now.age * (0.22 - 0.05 * i as f32);
        let dot = mid + Vec2::new(a.cos(), a.sin()) * r;
        // A dot goes around the words, and is not seen where its way is over them.
        let away = Vec2::new(
            (words.x - dot.x).max(dot.x - words.right()).max(0.0),
            (words.y - dot.y).max(dot.y - words.bottom()).max(0.0),
        );
        let clear = ease::ramp(0.02 * cv.s, 0.06 * cv.s, away.x.hypot(away.y));
        out.push(Draw::Shape(Shape {
            opacity: ease::ramp(0.2, 0.7, e) * 0.8 * clear,
            ..disc(dot, cv.s * (0.0095 - 0.002 * i as f32), color)
        }));
    }
    let mut y = mid.y - l.size.y / 2.0;
    if l.icon > 0.0 {
        now.tile(
            Rect::from_center(Vec2::new(mid.x, y + l.icon / 2.0), l.icon, l.icon),
            out,
        );
        y += l.icon + p.z.gap * s;
    }
    let left = mid.x - l.column.size.x / 2.0;
    now.column(&l.column, Vec2::new(left, y), Align::Center, out);
}

/// The panel at the origin; returns its rectangle.
fn panel(now: &Now, l: &Layout, out: &mut Vec<Draw>) -> Rect {
    let (p, s) = (now.page, now.page.s);
    let rect = Rect::new(0.0, 0.0, l.size.x, l.size.y);
    let radius = 0.026 * s;
    out.push(Draw::Shape(Shape {
        shadow: Some(drop_shadow(0.075 * s, 0.5)),
        fill: Paint::Linear {
            from: INK.lerp(p.accent, 0.1).alpha(0.965),
            to: INK.alpha(0.965),
            angle: 65.0,
        },
        stroke: Some((0.0014 * s, Color::WHITE.alpha(0.13))),
        ..fill(rect, radius, INK)
    }));
    let pad = p.z.pad * s;
    let list = p.h.look == HighlightLook::List;
    let inner = rect.h - 2.0 * pad.y;
    let mut x = pad.x;
    if l.icon > 0.0 {
        let y = if list {
            pad.y
        } else {
            pad.y + (inner - l.icon) / 2.0
        };
        now.tile(Rect::new(x, y, l.icon, l.icon), out);
        x += l.icon + p.z.gap * s;
    }
    let y = pad.y + (inner - l.column.size.y) / 2.0;
    now.column(&l.column, Vec2::new(x, y), Align::Left, out);
    rect
}

impl Now<'_> {
    /// How far in part `i` is, in a movement that takes `dur` seconds.
    fn part(&self, i: usize, dur: f32) -> f32 {
        self.beats.get(i).map_or(1.0, |b| self.since(*b, dur))
    }
    fn since(&self, beat: f32, dur: f32) -> f32 {
        if beat >= 0.0 {
            ease::part(self.age, beat - 0.05, dur)
        } else {
            1.0
        }
    }
    /// Seconds that a count from `beat` takes: `most`, or as many as leave its value to be read. [`COUNT`]
    /// when there is no time for one.
    fn takes(&self, beat: f32, most: f32) -> f32 {
        match most.min(self.leaves - READ - beat) {
            some if some > COUNT * 1.1 => some,
            _ => COUNT,
        }
    }
    /// The icon on its square, or the gauge.
    fn tile(&self, r: Rect, out: &mut Vec<Draw>) {
        let p = self.page;
        let (c, side) = (r.center(), r.w);
        let e = ease::part(self.open, 0.08, 0.5);
        if e <= 0.0 {
            return;
        }
        let strokes = icons::strokes(&p.h.icon);
        let drawn = ease::part(self.open, 0.2, 0.75);
        let mut v = vec![];
        let (size, color);
        if let Some(share) = p.gauge() {
            let width = side * 0.105;
            let radius = side / 2.0;
            v.push(Draw::Shape(ring(c, radius, width, Color::WHITE.alpha(0.13))));
            let k = share * ease::out(self.part(0, 1.1));
            v.push(Draw::Line(arc(c, radius - width / 2.0, width, k, p.accent)));
            (size, color) = (side * 0.44, Color::WHITE);
        } else {
            let echo = ease::part(self.open, 0.3, 0.8);
            if echo > 0.0 && echo < 1.0 {
                v.push(Draw::Shape(Shape {
                    stroke: Some((side * 0.035, p.accent.alpha(0.6 * (1.0 - echo)))),
                    ..fill(
                        grow(r, side * 0.28 * ease::out(echo)),
                        side * (0.28 + 0.2 * echo),
                        Color::CLEAR,
                    )
                }));
            }
            v.push(Draw::Shape(Shape {
                fill: Paint::Linear {
                    from: p.accent.lerp(Color::WHITE, 0.16),
                    to: p.accent.lerp(Color::BLACK, 0.12),
                    angle: 60.0,
                },
                ..fill(r, side * 0.28, p.accent)
            }));
            (size, color) = (side * 0.6, p.on_accent);
        }
        if let Some(strokes) = strokes {
            icon(strokes, Rect::from_center(c, size, size), color, drawn, &mut v);
        }
        transform_all(&mut v, c, 0.5 + 0.5 * ease::back(e), Vec2::ZERO);
        fade_all(&mut v, ease::ramp(0.0, 0.35, e));
        out.append(&mut v);
    }

    fn column(&self, c: &Column, at: Vec2, align: Align, out: &mut Vec<Draw>) {
        let p = self.page;
        let centred = align == Align::Center;
        // The numbers of a list are one under the other, wherever the list is.
        let rows = c.items.iter().filter(|i| matches!(i.2, Item::Row(..)));
        let widest = rows.map(|i| i.1.x).fold(0.0, f32::max);
        for (y, size, item) in &c.items {
            let own = if matches!(item, Item::Row(..)) {
                widest
            } else {
                size.x
            };
            let x = at.x + if centred { (c.size.x - own) / 2.0 } else { 0.0 };
            let r = Rect::new(x, at.y + y, size.x, size.y);
            let from = if centred { r.center().x } else { r.x };
            // The small lines come with the panel; what is said has its own time.
            let small = |f: &Fitted, start: f32, color: Color| {
                let e = ease::part(self.open, start, 0.5);
                let k = ease::out(e);
                let by = f.ty.size * 0.8 * (1.0 - k);
                Draw::Text(TextBlock {
                    opacity: ease::ramp(0.0, 0.7, e),
                    ..f.block(from, r.y + by, align, f.plain(color))
                })
            };
            match item {
                Item::Kicker(f) => out.push(small(f, 0.12, p.letters)),
                Item::Detail(f) => {
                    let after = self.beats.first().map_or(0.0, |b| b.max(0.0));
                    let k = ease::out(ease::part(self.age, after + 0.25, 0.5));
                    let still = self.open > 8.0;
                    out.push(Draw::Text(TextBlock {
                        opacity: if still { 1.0 } else { k },
                        ..f.block(from, r.y, align, f.plain(Color::WHITE.alpha(0.76)))
                    }));
                }
                Item::Words(f) => out.push(self.words(f, from, r.y, align)),
                Item::Number { number, unit, gauge } => self.number(number, unit, *gauge, r, align, out),
                Item::Row(i, f, disc) => self.row(*i, f, *disc, r, out),
                Item::Versus {
                    old,
                    new,
                    arrow,
                    beside,
                } => self.versus(old, new, *arrow, *beside, r, align, out),
            }
        }
    }

    fn words(&self, f: &Fitted, x: f32, y: f32, align: Align) -> Draw {
        let p = self.page;
        let size = f.ty.size;
        let full = p.h.full;
        let marks = &p.words.marks;
        let word = |i: usize, w: &str| {
            let e = self.part(i, if full { 0.5 } else { 0.4 });
            let k = ease::spring(e);
            let mut s = TextSpan::new(w, Color::WHITE, f.ty.weight);
            s.opacity = ease::ramp(0.0, 0.45, e);
            s.offset.y = (1.0 - k) * size * 0.6;
            s.scale = 0.88 + 0.12 * ease::back(e);
            match marks.get(i) {
                Some(true) if full => {
                    // Over the whole picture they have a marker behind them.
                    let k = ease::spring(ease::part(self.part(i, 0.8), 0.25, 0.75));
                    s.color = p.letters.lerp(p.on_accent, k);
                    if k > 0.0 {
                        s.pill = Some((p.accent.fade(k), size * 0.12 * k, size * 0.16));
                    }
                }
                Some(true) => s.color = p.letters,
                _ => {}
            }
            s
        };
        // Those that are never apart are still two, each with its time.
        let space = |s: &str| TextSpan::new(s, Color::CLEAR, f.ty.weight);
        let (mut spans, mut i) = (vec![], 0);
        for (l, line) in f.lines.iter().enumerate() {
            for (n, together) in line.iter().enumerate() {
                if n > 0 || l > 0 {
                    spans.push(space(if n > 0 { " " } else { "\n" }));
                }
                for (k, w) in together.split(NEVER_BROKEN).enumerate() {
                    if k > 0 {
                        spans.push(space("\u{a0}"));
                    }
                    spans.push(word(i, w));
                    i += 1;
                }
            }
        }
        Draw::Text(TextBlock {
            shadow: full.then(|| Shadow {
                offset: Vec2::new(0.0, size * 0.05),
                blur: size * 0.2,
                spread: 0.0,
                color: Color::BLACK.alpha(0.35),
            }),
            ..f.block(x, y, align, spans)
        })
    }

    /// The number of line `i` on its way from `from` to its value, `e` of the way (0..1), and its size.
    fn counted(&self, i: usize, e: f32, from: f64, f: &Fitted, color: Color) -> (Vec<TextSpan>, f32) {
        let weight = f.ty.weight;
        let Some(fig) = self
            .page
            .figures
            .get(i)
            .and_then(Option::as_ref)
            .filter(|f| f.value >= 10.0 || from > f.value)
        else {
            return (f.plain(color), ease::back(ease::part(e, 0.0, 0.42)));
        };
        if e >= 1.0 {
            return (f.plain(color), 1.0);
        }
        // In the lines in which the value will be, and with digits that all have the same width: nothing moves.
        let lines: Vec<String> = f.lines.iter().map(|l| l.join(" ")).collect();
        let lines = lines.join("\n");
        let (at, end) = (fig.before.len(), fig.before.len() + fig.digits.len());
        let (Some(before), Some(rest)) = (lines.get(..at), lines.get(end..)) else {
            return (f.plain(color), 1.0);
        };
        let from = fig.from(from);
        let k = ease::out(ease::part(e, 0.0, 0.9)) as f64;
        let text = fig.write(from + (fig.value - from) * k);
        let span = |t: &str, color: Color| TextSpan::new(t, color, weight);
        let mut v = vec![span(before, color), span(&text, color), span(rest, color)];
        // What is missing keeps its room, where it lets the currency and what is after the number stay still.
        let missing = fig.digits.len().saturating_sub(text.len());
        let at = match before.chars().last() {
            Some(_) if rest.is_empty() => 3,
            Some(c) if c.is_whitespace() => 1,
            _ => 0,
        };
        v.insert(at, span(&fig.digits[..missing], color.alpha(0.0)));
        // Lands with a small jump.
        (
            v.into_iter().filter(|s| !s.text.is_empty()).collect(),
            1.0 + 0.06 * bump(ease::part(e, 0.72, 0.28)),
        )
    }

    fn number(&self, f: &Fitted, unit: &Fitted, gauge: f32, r: Rect, align: Align, out: &mut Vec<Draw>) {
        let p = self.page;
        let beat = self.beats.first().copied().unwrap_or(-1.0);
        let dur = self.takes(beat, 1.15);
        let e = self.since(beat, dur);
        let shown = ease::ramp(0.0, 0.2, e);
        let c = r.center();
        if gauge > 0.0 {
            let width = gauge * 0.085;
            let k = ease::out(ease::part(self.open, 0.05, 0.6));
            out.push(Draw::Shape(ring(
                c,
                gauge * (0.85 + 0.15 * k),
                width,
                Color::WHITE.alpha(0.13 * k),
            )));
            let share = p.gauge().unwrap_or(0.0) * ease::out(ease::part(e, 0.0, 0.9));
            if share > 0.0 {
                out.push(Draw::Line(arc(c, gauge - width / 2.0, width, share, p.accent)));
            }
        }
        let way = if dur > COUNT { e } else { 1.0 };
        let (spans, scale) = self.counted(0, way, 0.0, f, Color::WHITE);
        let block = |x: f32, y: f32, align: Align| TextBlock {
            opacity: shown,
            scale,
            ..f.block(x, y, align, spans.clone())
        };
        let small = |x: f32, y: f32, align: Align| {
            let k = ease::out(ease::part(e, 0.15, 0.5));
            Draw::Text(TextBlock {
                opacity: k,
                ..unit.block(
                    x,
                    y + unit.ty.size * 0.4 * (1.0 - k),
                    align,
                    unit.plain(p.letters),
                )
            })
        };
        let x = if align == Align::Center { c.x } else { r.x };
        if unit.is_empty() {
            out.push(Draw::Text(block(x, c.y - f.h / 2.0, align)));
        } else if gauge == 0.0 && r.h < f.h + unit.h * 0.5 {
            out.push(Draw::Text(block(r.x, r.y, Align::Left)));
            // The letters of both sizes stand on the same line.
            let base = |f: &Fitted| f.ty.size * 0.34;
            let last = unit.lines.len() as f32 - 1.0;
            let y =
                c.y + base(f) - base(unit) - unit.h / 2.0 - last * unit.ty.size * unit.ty.line_height / 2.0;
            out.push(small(r.right() - unit.w, y, Align::Left));
        } else {
            let y = c.y - (f.h + unit.h) / 2.0;
            out.push(Draw::Text(block(x, y, align)));
            out.push(small(x, y + f.h, align));
        }
    }

    fn row(&self, i: usize, f: &Fitted, side: f32, r: Rect, out: &mut Vec<Draw>) {
        let p = self.page;
        let e = self.part(i, 0.5);
        if e <= 0.0 {
            return;
        }
        // Done when the next one has come long after it. Where nothing comes, nothing is done.
        let gap = |n: usize| self.beats.get(n).map(|b| b - self.beats[i].max(-0.2));
        let told = self.beats[i] < 0.0 && self.beats.iter().any(|b| *b >= 0.0);
        let done = match gap(i + 1) {
            Some(g) if g >= 0.9 || told => ease::smooth(self.part(i + 1, 0.4)),
            _ => 0.0,
        };
        let k = ease::spring(e);
        let c = Vec2::new(r.x + side / 2.0, r.center().y);
        let mut v = vec![Draw::Shape(disc(
            c,
            side / 2.0,
            p.accent.lerp(Color::hex(0x343844), done),
        ))];
        let number = (i + 1).to_string();
        let n = fit(
            &number,
            Type::new(FontFamily::Sora, 750, side * 0.52),
            side,
            side,
            1,
        );
        let color = p.on_accent.lerp(Color::WHITE, done);
        if done < 1.0 {
            v.push(Draw::Text(TextBlock {
                opacity: 1.0 - done,
                ..n.block(c.x, c.y - n.h / 2.0, Align::Center, n.plain(color))
            }));
        }
        if done > 0.0 {
            let tick = [(-0.2, 0.02), (-0.06, 0.16), (0.21, -0.14)];
            v.push(Draw::Line(Line {
                points: tick.iter().map(|(x, y)| c + Vec2::new(*x, *y) * side).collect(),
                width: side * 0.085,
                color: p.letters,
                arrow: false,
                draw: done,
                shadow: None,
                opacity: ease::ramp(0.0, 0.1, done),
            }));
        }
        transform_all(&mut v, c, 0.4 + 0.6 * ease::back(e), Vec2::ZERO);
        let x = r.right() - f.w + (1.0 - k) * f.ty.size * 1.2;
        let text = Color::WHITE.alpha(1.0 - 0.36 * done);
        v.push(Draw::Text(f.block(
            x,
            r.center().y - f.h / 2.0,
            Align::Left,
            f.plain(text),
        )));
        fade_all(&mut v, ease::ramp(0.0, 0.5, e));
        out.append(&mut v);
    }

    #[allow(clippy::too_many_arguments)]
    fn versus(
        &self,
        old: &Fitted,
        new: &Fitted,
        arrow: f32,
        beside: bool,
        r: Rect,
        align: Align,
        out: &mut Vec<Draw>,
    ) {
        let p = self.page;
        let (was, is) = (self.beats[0], self.beats[1]);
        let both = !old.is_empty() && !new.is_empty();
        // What is may have been told first: it is there when the other comes, only to be struck out.
        let back = !both || is < was;
        let turn = if back { was + 0.4 } else { is };
        let e = if both { self.since(turn, 0.9) } else { 0.0 };
        let (a, b);
        if beside {
            a = Rect::new(r.x, r.center().y - old.h / 2.0, old.w, old.h);
            b = Rect::new(r.right() - new.w, r.center().y - new.h / 2.0, new.w, new.h);
        } else {
            let x = |w: f32| {
                if align == Align::Center {
                    r.center().x - w / 2.0
                } else {
                    r.x
                }
            };
            a = Rect::new(x(old.w), r.y, old.w, old.h);
            b = Rect::new(x(new.w), r.bottom() - new.h, new.w, new.h);
        }
        let first = if old.is_empty() {
            0.0
        } else {
            self.since(was, 0.45)
        };
        // Both as the rest of the column is: one under the other, or around the middle.
        let from = |r: Rect| match align {
            Align::Center => r.center().x,
            _ => r.x,
        };
        let k = ease::spring(first);
        let gone = ease::smooth(ease::part(e, 0.0, 0.4));
        if first > 0.0 {
            let color = Color::WHITE.alpha(1.0 - 0.45 * gone);
            out.push(Draw::Text(TextBlock {
                opacity: ease::ramp(0.0, 0.5, first),
                ..old.block(
                    from(a),
                    a.y + (1.0 - k) * old.ty.size * 0.5,
                    align,
                    old.plain(color),
                )
            }));
        }
        if gone > 0.0 {
            // One line for each line of text, through the middle of the small letters.
            let each = old.h / old.lines.len().max(1) as f32;
            for i in 0..old.lines.len() {
                let y = a.y + each * (i as f32 + 0.54);
                let over = old.ty.size * 0.1;
                let words = old.ty.width(&old.lines[i].join(" ")).min(a.w);
                let x = from(a) - if align == Align::Center { words / 2.0 } else { 0.0 };
                out.push(Draw::Line(line(
                    Vec2::new(x - over, y),
                    Vec2::new(x + words + over, y),
                    old.ty.size * 0.075,
                    p.letters,
                    gone,
                )));
            }
        }
        let k = ease::out(ease::part(e, 0.15, 0.4));
        if k > 0.0 {
            let (from, to) = if beside {
                let (x, half) = (a.right() + arrow / 2.0, arrow * 0.27);
                (
                    Vec2::new(x - half, r.center().y),
                    Vec2::new(x + half, r.center().y),
                )
            } else {
                let x = if align == Align::Center {
                    r.center().x
                } else {
                    r.x + arrow * 0.3
                };
                (
                    Vec2::new(x, a.bottom() + arrow * 0.1),
                    Vec2::new(x, b.y - arrow * 0.08),
                )
            };
            let mut l = line(from, to, new.ty.size * 0.07, Color::WHITE.alpha(0.7), k);
            l.arrow = true;
            out.push(Draw::Line(l));
        }
        let comes = if back { is } else { is + STRUCK };
        let dur = self.takes(comes, 0.8);
        let e = if new.is_empty() {
            0.0
        } else {
            self.since(comes, dur.min(0.63))
        };
        if e > 0.0 {
            let same = |i: usize| p.figures.get(i).and_then(Option::as_ref);
            // Counts from the old value when both are of the same thing.
            let before = match (same(0), same(1)) {
                _ if back => 0.0,
                (Some(a), Some(b)) if a.unit == b.unit && a.after == b.after && a.before == b.before => {
                    a.value
                }
                _ => 0.0,
            };
            let way = if dur > COUNT { self.since(comes, dur) } else { 1.0 };
            let (spans, scale) = self.counted(1, way, before, new, p.letters);
            out.push(Draw::Text(TextBlock {
                opacity: ease::ramp(0.0, 0.3, e),
                scale: scale * (0.75 + 0.25 * ease::back(e)),
                ..new.block(from(b), b.y, align, spans)
            }));
        }
    }
}

/// Up and back, 0 at both ends.
fn bump(k: f32) -> f32 {
    (k * std::f32::consts::PI).sin()
}
fn line(from: Vec2, to: Vec2, width: f32, color: Color, draw: f32) -> Line {
    Line {
        points: vec![from, to],
        width,
        color,
        arrow: false,
        draw,
        shadow: None,
        opacity: 1.0,
    }
}
/// A part of a circle, from the top and to the right.
fn arc(c: Vec2, radius: f32, width: f32, share: f32, color: Color) -> Line {
    let n = (64.0 * share).ceil().max(1.0) as usize;
    let at = |i: usize| {
        let a = TAU * (share * i as f32 / n as f32 - 0.25);
        c + Vec2::new(a.cos(), a.sin()) * radius
    };
    Line {
        points: (0..=n).map(at).collect(),
        ..line(c, c, width, color, 1.0)
    }
}
/// The strokes one after the other, as a hand would do it.
fn icon(strokes: &icons::Strokes, r: Rect, color: Color, k: f32, out: &mut Vec<Draw>) {
    let length = |s: &[Vec2]| s.windows(2).map(|w| w[0].dist(w[1])).sum::<f32>().max(0.05);
    let total: f32 = strokes.iter().map(|s| length(s)).sum();
    let mut before = 0.0;
    for s in strokes {
        let l = length(s);
        // Each one starts a little before the one before it ends.
        let e = ease::part(k * total, before * 0.85, l + 0.15 * before);
        before += l;
        if e > 0.0 {
            out.push(Draw::Line(Line {
                points: s.iter().map(|p| r.at(*p)).collect(),
                ..line(
                    r.center(),
                    r.center(),
                    icons::WEIGHT * r.w,
                    color,
                    ease::smooth(e),
                )
            }));
        }
    }
}
