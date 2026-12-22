//! What the hand did while the screen was recorded. The cursor is not in the picture: it is recorded apart and
//! drawn again, which is what lets it be smoothed, resized and highlighted afterwards.

use crate::geom::Vec2;
use crate::ink::{BoardSpan, InkStroke};
use crate::time::Us;
use serde::{Deserialize, Serialize};

/// Times are take time; positions are 0..1 of the recorded area (they may fall outside when the cursor leaves it).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Telemetry {
    pub cursor: Vec<CursorSample>,
    pub clicks: Vec<Click>,
    pub scrolls: Vec<Scroll>,
    pub keys: Vec<KeyPress>,
    pub shapes: Vec<ShapeChange>,
    /// Moments marked with the "zoom here" hotkey.
    pub marks: Vec<Us>,
    /// Text typed recently, without saying what: used to zoom on forms.
    pub typing: Vec<Us>,
    /// Drawn over the screen while recording, not present in the picture.
    pub ink: Vec<InkStroke>,
    pub boards: Vec<BoardSpan>,
    /// When the window in front started or stopped covering the whole display (a slide show, a player).
    pub fullscreen: Vec<FullscreenChange>,
    /// Physical pixels per logical point of the recorded display.
    pub scale: f32,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CursorSample {
    pub t: Us,
    pub x: f32,
    pub y: f32,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Click {
    pub t: Us,
    pub x: f32,
    pub y: f32,
    pub button: Button,
    /// When the button was released (drag when far from `t`).
    pub up: Us,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Left,
    Right,
    Middle,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Scroll {
    pub t: Us,
    pub dy: f32,
}
/// Only combinations with ctrl/cmd/alt and named keys (Enter, Esc, F5...) are kept. Plain characters are never
/// stored, so a password typed during a recording cannot end up in the project folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPress {
    pub t: Us,
    /// Ready to show: `["⌘", "K"]`, `["Ctrl", "Shift", "P"]`.
    pub keys: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShapeChange {
    pub t: Us,
    pub shape: CursorShape,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    #[default]
    Arrow,
    Hand,
    Text,
    Grab,
    Crosshair,
    ResizeH,
    ResizeV,
    ResizeDiag,
    NotAllowed,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullscreenChange {
    pub t: Us,
    pub on: bool,
}

impl Telemetry {
    /// Raw position at `t`, linear between samples.
    pub fn cursor_at(&self, t: Us) -> Option<Vec2> {
        let i = self.cursor.partition_point(|s| s.t <= t);
        match (
            i.checked_sub(1).and_then(|i| self.cursor.get(i)),
            self.cursor.get(i),
        ) {
            (Some(a), Some(b)) => {
                let k = (t - a.t) as f32 / (b.t - a.t).max(1) as f32;
                Some(Vec2::new(a.x, a.y).lerp(Vec2::new(b.x, b.y), k))
            }
            (Some(a), None) => Some(Vec2::new(a.x, a.y)),
            (None, Some(b)) => Some(Vec2::new(b.x, b.y)),
            (None, None) => None,
        }
    }
    pub fn shape_at(&self, t: Us) -> CursorShape {
        let i = self.shapes.partition_point(|s| s.t <= t);
        i.checked_sub(1).map(|i| self.shapes[i].shape).unwrap_or_default()
    }
}
