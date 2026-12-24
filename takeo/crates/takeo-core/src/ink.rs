//! Drawing over the screen and whiteboards.
//!
//! What is drawn while recording never enters the picture: like the cursor, it is kept as data and drawn again.
//! So a stroke can be recoloured, erased or moved afterwards, stays sharp in 4K, and follows the zoom.

use crate::geom::{Color, Vec2};
use crate::model::{Anchor, Animation, AnimationKind, Id, Origin, Overlay, OverlayKind, Space, Span};
use crate::telemetry::Telemetry;
use crate::time::{Us, MS};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InkTool {
    #[default]
    Pen,
    /// Wide and translucent, under the content's contrast.
    Highlighter,
    /// The other tools use only the first and the last point.
    Line,
    Arrow,
    Rect,
    Ellipse,
}

/// `t` counts from the start of what holds the stroke: the take in `Telemetry`, the overlay in the project.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InkPoint {
    pub t: Us,
    pub x: f32,
    pub y: f32,
}
impl InkPoint {
    pub fn at(&self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }
}

/// Coordinates are 0..1 of the recorded area; `width` is a fraction of its height.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InkStroke {
    pub tool: InkTool,
    pub color: Color,
    pub width: f32,
    pub points: Vec<InkPoint>,
    /// When it was undone or cleared; `None` stays until the end of the overlay.
    pub erased: Option<Us>,
}
impl Default for InkStroke {
    fn default() -> Self {
        Self {
            tool: InkTool::Pen,
            color: Color::hex(0xFF5A36),
            width: 0.006,
            points: vec![],
            erased: None,
        }
    }
}
impl InkStroke {
    pub fn start(&self) -> Us {
        self.points.first().map_or(0, |p| p.t)
    }
    pub fn end(&self) -> Us {
        self.points.last().map_or(0, |p| p.t)
    }
    /// What is already drawn at `t`: the tip advances between samples, so slow motion stays smooth. Empty when
    /// it has not started or was erased.
    pub fn visible(&self, t: Us) -> Vec<Vec2> {
        if self.erased.is_some_and(|e| t >= e) {
            return vec![];
        }
        let n = self.points.partition_point(|p| p.t <= t);
        let mut out: Vec<Vec2> = self.points[..n].iter().map(InkPoint::at).collect();
        if let (Some(a), Some(b)) = (n.checked_sub(1).map(|i| self.points[i]), self.points.get(n)) {
            let k = (t - a.t) as f32 / (b.t - a.t).max(1) as f32;
            out.push(a.at().lerp(b.at(), k));
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoardStyle {
    #[default]
    White,
    /// White with a faint grid.
    Grid,
    Black,
}
impl BoardStyle {
    pub fn background(self) -> Color {
        match self {
            Self::White | Self::Grid => Color::hex(0xFBFBFD),
            Self::Black => Color::hex(0x121424),
        }
    }
}
/// A whiteboard that covered the screen for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardSpan {
    pub start: Us,
    pub end: Us,
    pub style: BoardStyle,
}

/// Strokes closer than this belong to the same drawing.
const GAP: Us = 4000 * MS;
/// How long a finished drawing stays when nothing erased it.
const HOLD: Us = 3000 * MS;
const FADE: Us = 250 * MS;

/// Turns what was drawn during a take into overlays: one per whiteboard and one per group of strokes, so each
/// drawing is a single, movable block of the timeline.
pub fn overlays(take: &Id, duration: Us, telemetry: &Telemetry) -> Vec<Overlay> {
    let overlay = |start: Us, end: Us, kind| Overlay {
        span: Span {
            anchor: Anchor::Take { take: take.clone() },
            start,
            end: end.min(duration),
        },
        space: Space::Screen,
        kind,
        // The hand's own rhythm is the entrance.
        enter: Animation {
            kind: AnimationKind::None,
            duration: 0,
        },
        exit: Animation {
            kind: AnimationKind::Fade,
            duration: FADE,
        },
        origin: Origin::Auto,
        ..Default::default()
    };
    let mut boards: Vec<BoardSpan> = telemetry
        .boards
        .iter()
        .copied()
        .filter(|b| b.end > b.start)
        .collect();
    boards.sort_by_key(|b| b.start);
    let board_of = |t: Us| boards.iter().position(|b| (b.start..b.end).contains(&t));
    let mut out: Vec<Overlay> = boards
        .iter()
        .filter(|b| b.start < duration)
        .map(|b| Overlay {
            enter: Animation {
                kind: AnimationKind::Fade,
                duration: FADE,
            },
            ..overlay(b.start, b.end, OverlayKind::Board { style: b.style })
        })
        .collect();

    let mut strokes: Vec<&InkStroke> = telemetry
        .ink
        .iter()
        .filter(|s| !s.points.is_empty() && s.start() < duration && s.erased.is_none_or(|e| e > s.start()))
        .collect();
    strokes.sort_by_key(|s| s.start());
    let mut groups: Vec<(Option<usize>, Vec<&InkStroke>)> = vec![];
    for s in strokes {
        let board = board_of(s.start());
        match groups.last_mut() {
            // Everything on one board is one drawing, however long the pauses. So is what is added to marks the
            // person left on the screen until erasing them by hand.
            Some((b, g))
                if *b == board
                    && (board.is_some()
                        || g.iter().any(|x| x.erased.is_some_and(|e| e > s.start()))
                        || s.start() - g.iter().map(|s| s.end()).max().unwrap_or(0) < GAP) =>
            {
                g.push(s)
            }
            _ => groups.push((board, vec![s])),
        }
    }
    for i in 0..groups.len() {
        let next = groups.get(i + 1).map(|(_, g)| g[0].start());
        let (board, g) = &groups[i];
        let start = g[0].start();
        let last = g.iter().map(|s| s.end()).max().unwrap_or(start);
        let end = match board {
            Some(b) => boards[*b].end,
            None => {
                let kept = g.iter().any(|s| s.erased.is_none());
                let erased = g.iter().filter_map(|s| s.erased).max().unwrap_or(last);
                let end = if kept { (last + HOLD).max(erased) } else { erased };
                // A new drawing replaces the one before it, but never cuts the hand that is still moving.
                next.map_or(end, |n| end.min(n.max(last)))
            }
        };
        let strokes = g
            .iter()
            .map(|s| InkStroke {
                points: s
                    .points
                    .iter()
                    .map(|p| InkPoint { t: p.t - start, ..*p })
                    .collect(),
                erased: s.erased.map(|e| e - start),
                ..(*s).clone()
            })
            .collect();
        out.push(overlay(
            start,
            end.max(start + FADE),
            OverlayKind::Ink { strokes },
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::SEC;

    fn stroke(from: Us, to: Us) -> InkStroke {
        InkStroke {
            points: vec![
                InkPoint {
                    t: from,
                    x: 0.0,
                    y: 0.0,
                },
                InkPoint {
                    t: to,
                    x: 1.0,
                    y: 0.5,
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn a_stroke_grows_with_the_hand_and_disappears_when_erased() {
        let s = InkStroke {
            erased: Some(5 * SEC),
            ..stroke(SEC, 3 * SEC)
        };
        assert!(s.visible(0).is_empty());
        assert_eq!(s.visible(2 * SEC), vec![Vec2::ZERO, Vec2::new(0.5, 0.25)]);
        assert_eq!(s.visible(4 * SEC).len(), 2);
        assert!(s.visible(5 * SEC).is_empty());
    }

    #[test]
    fn drawings_become_blocks_with_their_own_time() {
        let tel = Telemetry {
            // Two strokes together, one far away.
            ink: vec![
                stroke(20 * SEC, 21 * SEC),
                stroke(2 * SEC, 3 * SEC),
                stroke(4 * SEC, 5 * SEC),
            ],
            ..Default::default()
        };
        let o = overlays(&"t".to_string(), 60 * SEC, &tel);
        assert_eq!(o.len(), 2);
        assert_eq!((o[0].span.start, o[0].span.end), (2 * SEC, 8 * SEC));
        let OverlayKind::Ink { strokes } = &o[0].kind else {
            panic!()
        };
        assert_eq!(
            strokes.iter().map(|s| s.start()).collect::<Vec<_>>(),
            [0, 2 * SEC]
        );
        assert_eq!(o[1].span.start, 20 * SEC);
    }

    #[test]
    fn a_whiteboard_keeps_its_drawing_until_it_closes_and_lies_under_it() {
        let tel = Telemetry {
            ink: vec![stroke(11 * SEC, 12 * SEC), stroke(25 * SEC, 26 * SEC)],
            boards: vec![BoardSpan {
                start: 10 * SEC,
                end: 40 * SEC,
                style: BoardStyle::Grid,
            }],
            ..Default::default()
        };
        let o = overlays(&"t".to_string(), 30 * SEC, &tel);
        assert_eq!(o.len(), 2);
        assert!(matches!(
            o[0].kind,
            OverlayKind::Board {
                style: BoardStyle::Grid
            }
        ));
        assert!(matches!(&o[1].kind, OverlayKind::Ink { strokes } if strokes.len() == 2));
        assert_eq!((o[0].span.end, o[1].span.end), (30 * SEC, 30 * SEC));
    }

    #[test]
    fn what_was_erased_ends_when_it_was_erased() {
        let tel = Telemetry {
            ink: vec![InkStroke {
                erased: Some(4 * SEC),
                ..stroke(SEC, 2 * SEC)
            }],
            ..Default::default()
        };
        assert_eq!(overlays(&"t".to_string(), 60 * SEC, &tel)[0].span.end, 4 * SEC);
    }
    #[test]
    fn marks_that_were_still_there_stay_when_more_is_drawn_much_later() {
        let until = |s, erased| InkStroke {
            erased: Some(erased * SEC),
            ..s
        };
        let tel = Telemetry {
            ink: vec![
                until(stroke(SEC, 2 * SEC), 40),
                until(stroke(30 * SEC, 31 * SEC), 40),
                stroke(50 * SEC, 51 * SEC),
            ],
            ..Default::default()
        };
        let o = overlays(&"t".to_string(), 60 * SEC, &tel);
        assert_eq!(o.len(), 2);
        assert!(matches!(&o[0].kind, OverlayKind::Ink { strokes } if strokes.len() == 2));
        assert_eq!((o[0].span.start, o[0].span.end), (SEC, 40 * SEC));
    }
}
