//! The pen and the whiteboard while recording: what is on the screen now, and what the recording has to know.
//!
//! Every action goes through here once and comes out as an [`InkEvent`]. The strokes drawn on the screen are kept
//! in the same coordinates the recording keeps them, so the video shows what the person saw.

use egui::epaint::{Mesh, PathShape, PathStroke, Vertex, WHITE_UV};
use egui::{pos2, Color32, Painter, Pos2, Shape, Stroke, StrokeKind};
use takeo_capture::InkEvent;
use takeo_core::geom::{Color, Rect, Vec2};
use takeo_core::ink::{BoardStyle, InkPoint, InkStroke, InkTool};

pub const COLORS: [Color; 6] = [
    Color::hex(0xFF5A36),
    Color::hex(0xFFC53D),
    Color::hex(0x3DD68C),
    Color::hex(0x4C8DFF),
    Color::hex(0xFFFFFF),
    Color::hex(0x171B45),
];
/// Fractions of the recorded height: 3, 6 and 11 pixels in a 1080p video.
pub const WIDTHS: [f32; 3] = [0.0028, 0.0055, 0.0100];
/// A highlighter covers a line of text and lets it be read.
const MARKER: (f32, f32) = (5.0, 0.38);
/// Part of each new sample that is followed at once; the rest catches up. Takes the tremor out of the hand.
const FOLLOW: f32 = 0.6;

pub type Send<'a> = &'a mut dyn FnMut(InkEvent);

pub struct Pen {
    /// A tool is active and the screen belongs to us. Otherwise the clicks go to the programs below.
    pub drawing: bool,
    pub tool: InkTool,
    pub color: Color,
    pub width: f32,
    pub board: Option<BoardStyle>,
    /// Visible now, 0..1 of the recorded area.
    strokes: Vec<InkStroke>,
    down: bool,
    tip: Vec2,
    from: Vec2,
}
impl Default for Pen {
    fn default() -> Self {
        Self {
            drawing: false,
            tool: InkTool::Pen,
            color: COLORS[0],
            width: WIDTHS[1],
            board: None,
            strokes: vec![],
            down: false,
            tip: Vec2::ZERO,
            from: Vec2::ZERO,
        }
    }
}

fn freehand(t: InkTool) -> bool {
    matches!(t, InkTool::Pen | InkTool::Highlighter)
}
/// Shift: straight or at 45 degrees for lines, equal sides for boxes.
fn constrained(tool: InkTool, a: Vec2, b: Vec2) -> Vec2 {
    let d = b - a;
    match tool {
        InkTool::Line | InkTool::Arrow => {
            let step = std::f32::consts::FRAC_PI_4;
            let angle = (d.y.atan2(d.x) / step).round() * step;
            // The projection, so the tip stays under the hand.
            let len = d.x * angle.cos() + d.y * angle.sin();
            Vec2::new(a.x + len * angle.cos(), a.y + len * angle.sin())
        }
        _ => {
            let side = d.x.abs().max(d.y.abs());
            Vec2::new(a.x + side.copysign(d.x), a.y + side.copysign(d.y))
        }
    }
}

impl Pen {
    pub fn strokes(&self) -> &[InkStroke] {
        &self.strokes
    }
    /// Something of ours is over the screen.
    pub fn visible(&self) -> bool {
        self.board.is_some() || !self.strokes.is_empty()
    }
    pub fn start(&mut self) {
        self.drawing = true;
    }
    /// Gives the mouse back and keeps what was drawn, to go on clicking around it. A board covers everything, so
    /// there is nothing to click: it closes.
    pub fn rest(&mut self, send: Send) {
        self.end(send);
        if self.board.is_some() {
            self.leave(send);
        }
        self.drawing = false;
    }
    /// The end of drawing: what was on the screen goes away.
    pub fn leave(&mut self, send: Send) {
        self.end(send);
        if self.board.take().is_some() {
            send(InkEvent::Board(None));
        } else if !self.strokes.is_empty() {
            send(InkEvent::Clear);
        }
        self.strokes.clear();
        self.drawing = false;
    }

    /// Positions are global; `area` is what is being recorded.
    pub fn begin(&mut self, at: Vec2, area: Rect, send: Send) {
        self.end(send);
        let (k, alpha) = if self.tool == InkTool::Highlighter {
            MARKER
        } else {
            (1.0, 1.0)
        };
        let (color, width) = (self.color.alpha(alpha), self.width * k);
        send(InkEvent::Begin {
            tool: self.tool,
            color,
            width,
            at,
        });
        self.strokes.push(InkStroke {
            tool: self.tool,
            color,
            width,
            points: vec![normal(at, area)],
            erased: None,
        });
        (self.down, self.tip, self.from) = (true, at, at);
    }
    pub fn extend(&mut self, at: Vec2, area: Rect, shift: bool, send: Send) {
        if !self.down {
            return;
        }
        let to = if freehand(self.tool) {
            self.tip.lerp(at, FOLLOW)
        } else if shift {
            constrained(self.tool, self.from, at)
        } else {
            at
        };
        self.put(to, area, send);
    }
    fn put(&mut self, to: Vec2, area: Rect, send: Send) {
        // Below a third of a pixel nothing changes on the screen and the project only grows.
        if to.dist(self.tip) < 0.3 {
            return;
        }
        self.tip = to;
        send(InkEvent::Extend(to));
        if let Some(s) = self.strokes.last_mut() {
            if !freehand(s.tool) {
                s.points.truncate(1);
            }
            s.points.push(normal(to, area));
        }
    }
    /// `at` is where the button was released: the line ends there, not where the smoothing was.
    pub fn finish(&mut self, at: Vec2, area: Rect, shift: bool, send: Send) {
        if self.down && freehand(self.tool) {
            self.put(at, area, send);
        } else {
            self.extend(at, area, shift, send);
        }
        self.end(send);
    }
    pub fn end(&mut self, send: Send) {
        if std::mem::take(&mut self.down) {
            send(InkEvent::End);
        }
    }
    pub fn undo(&mut self, send: Send) {
        self.end(send);
        if self.strokes.pop().is_some() {
            send(InkEvent::Undo);
        }
    }
    pub fn clear(&mut self, send: Send) {
        self.end(send);
        if !self.strokes.is_empty() {
            self.strokes.clear();
            send(InkEvent::Clear);
        }
    }
    /// Opens a board, changes its style, or closes it with `None`. The drawing survives a change of style.
    pub fn set_board(&mut self, style: Option<BoardStyle>, send: Send) {
        if self.board == style {
            return;
        }
        self.end(send);
        if self.board.is_none() || style.is_none() {
            self.strokes.clear();
        }
        self.board = style;
        send(InkEvent::Board(style));
        let Some(b) = style else { return };
        self.drawing = true;
        // White on white, or ink on black, would look like a broken pen.
        let (paper, a) = (b.background().luminance(), self.color.luminance());
        if (paper - a).abs() < 0.12 {
            self.color = if paper > 0.5 { COLORS[5] } else { COLORS[4] };
        }
    }
}

fn normal(p: Vec2, area: Rect) -> InkPoint {
    InkPoint {
        t: 0,
        x: (p.x - area.x) / area.w.max(1.0),
        y: (p.y - area.y) / area.h.max(1.0),
    }
}

// ------------------------------------------------------------------------------------------- picture

pub fn color32(c: Color) -> Color32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(b(c.r), b(c.g), b(c.b), b(c.a))
}

/// `area` in points of this window.
pub fn paint(p: &Painter, area: egui::Rect, board: Option<BoardStyle>, strokes: &[InkStroke]) {
    let p = p.with_clip_rect(area);
    if let Some(b) = board {
        p.rect_filled(area, 0, color32(b.background()));
        if b == BoardStyle::Grid {
            // Same proportion as in the video: 18 squares in the height.
            let step = area.height() / 18.0;
            let line = Stroke::new(1.0, Color32::from_rgb(0xE3, 0xE5, 0xEF));
            let n = |len: f32| 1..=(len / step.max(4.0)) as i32;
            for i in n(area.width()) {
                p.vline(area.left() + i as f32 * step, area.y_range(), line);
            }
            for i in n(area.height()) {
                p.hline(area.x_range(), area.top() + i as f32 * step, line);
            }
        }
    }
    for s in strokes {
        stroke(&p, area, s);
    }
}

fn stroke(p: &Painter, area: egui::Rect, s: &InkStroke) {
    let pts: Vec<Pos2> = s
        .points
        .iter()
        .map(|q| pos2(area.left() + q.x * area.width(), area.top() + q.y * area.height()))
        .collect();
    let (w, c) = ((s.width * area.height()).max(1.0), color32(s.color));
    let (Some(&a), Some(&b)) = (pts.first(), pts.last()) else {
        return;
    };
    match s.tool {
        InkTool::Pen => {
            line(p, &pts, w, c);
        }
        InkTool::Line => line(p, &pts, w, c),
        InkTool::Highlighter => {
            p.add(Shape::mesh(ribbon(&pts, w, c)));
        }
        InkTool::Arrow => {
            // As the compositor draws it: the head grows with the line until it has its full size.
            let len = a.distance(b);
            if len < 0.5 {
                p.circle_filled(a, w / 2.0, c);
                return;
            }
            let dir = (b - a) / len;
            let head = (w * 4.2).min(len * 0.7);
            line(p, &[a, a + dir * (len - head * 0.6)], w, c);
            let (half, round) = (head * 0.46, head * 0.10);
            let side = dir.rot90();
            let k = 1.0 - round / half.max(0.1);
            let back = b - dir * (head - round);
            let tri = vec![b - dir * round, back + side * half * k, back - side * half * k];
            p.add(PathShape::convex_polygon(
                tri.clone(),
                c,
                PathStroke::new(round * 2.0, c),
            ));
            for q in tri {
                p.circle_filled(q, round, c);
            }
        }
        InkTool::Rect => {
            p.rect_stroke(
                egui::Rect::from_two_pos(a, b),
                (w * 1.2).min(255.0),
                Stroke::new(w, c),
                StrokeKind::Middle,
            );
        }
        InkTool::Ellipse => {
            let r = egui::Rect::from_two_pos(a, b);
            // egui's own ellipse has too few sides to look round at this size.
            let points = (0..128)
                .map(|i| {
                    let (sin, cos) = (std::f32::consts::TAU * i as f32 / 128.0).sin_cos();
                    r.center() + egui::vec2(cos * r.width(), sin * r.height()) / 2.0
                })
                .collect();
            p.add(egui::Shape::closed_line(points, Stroke::new(w, c)));
        }
    }
}

/// Opaque polyline with round joins and ends: a dot on each point hides every seam.
fn line(p: &Painter, pts: &[Pos2], w: f32, c: Color32) {
    for q in pts {
        p.circle_filled(*q, w / 2.0, c);
    }
    for s in pts.windows(2) {
        p.line_segment([s[0], s[1]], Stroke::new(w, c));
    }
}

/// Translucent polyline drawn as a single surface, so it does not get darker where its pieces meet.
fn ribbon(pts: &[Pos2], w: f32, c: Color32) -> Mesh {
    let r = w / 2.0;
    let mut path: Vec<Pos2> = vec![];
    for q in pts {
        if path.last().is_none_or(|l| l.distance(*q) > r * 0.15) {
            path.push(*q);
        }
    }
    if path.len() == 1 {
        path.push(path[0] + egui::vec2(0.01, 0.0));
    }
    let mut m = Mesh::default();
    let mut add = |q: Pos2, c: Color32| {
        m.vertices.push(Vertex {
            pos: q,
            uv: WHITE_UV,
            color: c,
        });
        m.vertices.len() as u32 - 1
    };
    let dir = |i: usize| (path[i + 1] - path[i]).normalized();
    let n = path.len();
    // Cross-sections from one end to the other. The ends are half circles made of ever shorter sections.
    let mut sections: Vec<(Pos2, egui::Vec2, f32)> = vec![];
    const CAP: i32 = 8;
    for i in (0..=CAP).rev() {
        let a = i as f32 / CAP as f32 * std::f32::consts::FRAC_PI_2;
        sections.push((path[0] - dir(0) * r * a.sin(), dir(0).rot90(), r * a.cos()));
    }
    for (i, q) in path.iter().enumerate().take(n - 1).skip(1) {
        let across = (dir(i - 1).rot90() + dir(i).rot90()).normalized();
        // Wider at a corner, but never a spike.
        let k = across.dot(dir(i).rot90()).max(0.7);
        sections.push((*q, across, r / k));
    }
    for i in 0..=CAP {
        let a = i as f32 / CAP as f32 * std::f32::consts::FRAC_PI_2;
        sections.push((
            path[n - 1] + dir(n - 2) * r * a.sin(),
            dir(n - 2).rot90(),
            r * a.cos(),
        ));
    }
    let feather = 0.7;
    let rows: Vec<[u32; 4]> = sections
        .iter()
        .map(|(q, v, h)| {
            [
                add(*q - *v * (h + feather), Color32::TRANSPARENT),
                add(*q - *v * *h, c),
                add(*q + *v * *h, c),
                add(*q + *v * (h + feather), Color32::TRANSPARENT),
            ]
        })
        .collect();
    for w in rows.windows(2) {
        for j in 0..3 {
            m.add_triangle(w[0][j], w[0][j + 1], w[1][j]);
            m.add_triangle(w[0][j + 1], w[1][j + 1], w[1][j]);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    const AREA: Rect = Rect::new(100.0, 50.0, 1000.0, 500.0);

    fn go(f: impl FnOnce(&mut Pen, Send)) -> (Pen, Vec<InkEvent>) {
        let (mut p, mut v) = (Pen::default(), vec![]);
        f(&mut p, &mut |e| v.push(e));
        (p, v)
    }

    #[test]
    fn a_stroke_ends_where_the_hand_ended() {
        let end = Vec2::new(500.0, 300.0);
        let (p, v) = go(|p, s| {
            p.begin(Vec2::new(100.0, 50.0), AREA, s);
            for i in 1..=20 {
                p.extend(Vec2::new(100.0 + i as f32 * 20.0, 50.0), AREA, false, s);
            }
            p.finish(end, AREA, false, s);
        });
        assert!(matches!(v[0], InkEvent::Begin { at, .. } if at == Vec2::new(100.0, 50.0)));
        assert_eq!(v[v.len() - 2..], [InkEvent::Extend(end), InkEvent::End]);
        let s = &p.strokes()[0];
        assert_eq!((s.points[0].x, s.points[0].y), (0.0, 0.0));
        assert_eq!(s.points.last().map(|q| (q.x, q.y)), Some((0.4, 0.5)));
        // What was sent and what is on the screen are the same points.
        assert_eq!(v.len() - 1, s.points.len());
    }

    #[test]
    fn shapes_keep_two_points_and_shift_makes_them_regular() {
        let (p, v) = go(|p, s| {
            p.tool = InkTool::Rect;
            p.begin(Vec2::new(200.0, 200.0), AREA, s);
            p.extend(Vec2::new(300.0, 220.0), AREA, false, s);
            p.finish(Vec2::new(260.0, 230.0), AREA, true, s);
        });
        assert_eq!(p.strokes()[0].points.len(), 2);
        assert_eq!(v[v.len() - 2], InkEvent::Extend(Vec2::new(260.0, 260.0)));
        let snapped = constrained(InkTool::Arrow, Vec2::ZERO, Vec2::new(100.0, 8.0));
        assert!(
            (snapped.x - 100.0).abs() < 0.01 && snapped.y.abs() < 0.01,
            "{snapped:?}"
        );
    }

    #[test]
    fn resting_keeps_the_drawing_and_leaving_erases_it() {
        let draw = |p: &mut Pen, s: Send| {
            p.start();
            p.begin(Vec2::new(200.0, 200.0), AREA, s);
            p.finish(Vec2::new(300.0, 300.0), AREA, false, s);
        };
        let (p, v) = go(|p, s| {
            draw(p, s);
            p.rest(s);
        });
        assert!(!p.drawing && p.visible());
        assert!(!v.contains(&InkEvent::Clear));
        let (p, v) = go(|p, s| {
            draw(p, s);
            p.leave(s);
            p.leave(s);
        });
        assert!(!p.drawing && !p.visible());
        assert_eq!(v.iter().filter(|e| **e == InkEvent::Clear).count(), 1);
    }

    #[test]
    fn a_board_starts_clean_and_closes_with_the_drawing() {
        let (p, v) = go(|p, s| {
            p.color = COLORS[4];
            p.begin(Vec2::new(200.0, 200.0), AREA, s);
            p.set_board(Some(BoardStyle::White), s);
            assert!(p.strokes().is_empty() && p.drawing);
            assert_eq!(p.color, COLORS[5], "white ink cannot be seen on white");
            p.begin(Vec2::new(200.0, 200.0), AREA, s);
            p.set_board(Some(BoardStyle::Black), s);
            assert_eq!(p.strokes().len(), 1);
            assert_eq!(p.color, COLORS[4]);
            p.leave(s);
        });
        assert!(!p.visible());
        assert_eq!(v.last(), Some(&InkEvent::Board(None)));
        // The stroke under the pen was closed before each change.
        let ends = v.iter().filter(|e| **e == InkEvent::End).count();
        assert_eq!(ends, 2);
    }

    #[test]
    fn undoing_nothing_is_silent() {
        let (_, v) = go(|p, s| {
            p.undo(s);
            p.clear(s);
            p.end(s);
            p.extend(Vec2::ZERO, AREA, false, s);
        });
        assert!(v.is_empty());
    }

    #[test]
    fn a_highlighter_is_one_surface() {
        for pts in [
            vec![pos2(5.0, 5.0)],
            vec![pos2(0.0, 0.0), pos2(0.0, 0.0)],
            vec![pos2(0.0, 0.0), pos2(50.0, 0.0), pos2(0.0, 1.0)],
        ] {
            let m = ribbon(&pts, 20.0, Color32::from_white_alpha(90));
            assert!(m.is_valid());
            assert!(m.vertices.iter().all(|v| v.pos.is_finite()), "{pts:?}");
            // No vertex further than the width allows, even at a sharp corner.
            let far = |q: Pos2| pts.iter().map(|p| p.distance(q)).fold(f32::MAX, f32::min);
            assert!(m.vertices.iter().all(|v| far(v.pos) < 16.0), "{pts:?}");
        }
    }
}
