//! Edits as data. The interface, the CLI and the AI assistant change a project only through `EditOp`, so every
//! change is validated in one place, can be undone, and an invented or out-of-range value from a model is
//! clamped or refused instead of breaking the document.

use crate::model::*;
use crate::time::Us;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OpError {
    #[error("não existe: {0}")]
    NotFound(String),
    #[error("valor inválido: {0}")]
    Invalid(String),
}

/// Times called `at`, `start` and `end` are timeline time unless the field is a `Span`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EditOp {
    // --- main track
    Split {
        at: Us,
    },
    /// Hides a stretch of the finished video, joining what is left (whole cards are deleted, takes get a `Cut`).
    CutRange {
        start: Us,
        end: Us,
    },
    /// Removes words of the transcript (by index) from the video.
    CutWords {
        take: Id,
        words: Vec<usize>,
    },
    /// Brings back a stretch of the recording that had been cut, in its original place.
    RestoreRange {
        take: Id,
        start: Us,
        end: Us,
    },
    DeleteClip {
        id: Id,
    },
    MoveClip {
        id: Id,
        to: usize,
    },
    /// Take/card time.
    TrimClip {
        id: Id,
        start: Us,
        end: Us,
    },
    SetSpeed {
        id: Id,
        speed: f64,
    },
    /// Splits as needed and changes the speed of the stretch.
    SpeedRange {
        start: Us,
        end: Us,
        speed: f64,
    },
    SetClipVolume {
        id: Id,
        volume: f32,
    },
    SetTransition {
        id: Id,
        transition: Option<Transition>,
    },
    InsertCard {
        index: usize,
        card: Card,
        duration: Us,
    },
    UpdateCard {
        id: Id,
        card: Card,
    },
    // --- elements; with an id that exists the element is replaced, otherwise added
    PutZoom {
        zoom: Zoom,
    },
    PutOverlay {
        overlay: Box<Overlay>,
    },
    PutCameraSpan {
        span: CameraSpan,
    },
    PutMusic {
        track: MusicTrack,
    },
    PutChapter {
        chapter: Chapter,
    },
    /// Any zoom, overlay, camera span, music track or chapter.
    Remove {
        id: Id,
    },
    // --- text
    SetWord {
        take: Id,
        index: usize,
        text: String,
    },
    SetTranscript {
        take: Id,
        transcript: Option<Transcript>,
    },
    PutTranslation {
        take: Id,
        translation: Translation,
    },
    SetMeta {
        meta: Metadata,
    },
    Rename {
        name: String,
    },
    // --- style
    SetCanvas {
        canvas: Canvas,
    },
    SetCamera {
        camera: CameraStyle,
    },
    SetCursor {
        cursor: CursorStyle,
    },
    SetKeys {
        keys: KeyStyle,
    },
    SetCaptions {
        captions: CaptionStyle,
    },
    SetAudio {
        audio: AudioSettings,
    },
    SetBrand {
        brand: BrandKit,
    },
    SetExport {
        export: ExportSettings,
    },
    SetCrop {
        take: Id,
        crop: crate::geom::Rect,
    },
}

/// Applies one edit. On error the project is untouched.
pub fn apply(_project: &mut Project, _op: &EditOp) -> Result<(), OpError> {
    Err(OpError::Invalid("not implemented".into()))
}

/// Undo by snapshots: a project is small (the media stays on disk) and an exact copy cannot get an inverse wrong.
#[derive(Debug, Clone)]
pub struct History {
    past: Vec<Arc<Project>>,
    now: Arc<Project>,
    future: Vec<Arc<Project>>,
    /// Key of the last coalesced edit: dragging a slider is one undo step, not a hundred.
    last_key: Option<String>,
}
impl History {
    const LIMIT: usize = 200;
    pub fn new(p: Project) -> Self {
        Self {
            past: vec![],
            now: Arc::new(p),
            future: vec![],
            last_key: None,
        }
    }
    pub fn project(&self) -> &Arc<Project> {
        &self.now
    }
    pub fn apply(&mut self, op: &EditOp) -> Result<(), OpError> {
        self.apply_all(std::slice::from_ref(op), None)
    }
    /// All or nothing, as one undo step. Consecutive edits with the same `coalesce` key are joined.
    pub fn apply_all(&mut self, ops: &[EditOp], coalesce: Option<&str>) -> Result<(), OpError> {
        let mut p = (*self.now).clone();
        for op in ops {
            apply(&mut p, op)?;
        }
        self.push(p, coalesce);
        Ok(())
    }
    /// Replaces the whole document (automatic edit), as one undo step.
    pub fn push(&mut self, p: Project, coalesce: Option<&str>) {
        if p == *self.now {
            return;
        }
        let joined = coalesce.is_some() && self.last_key.as_deref() == coalesce && !self.past.is_empty();
        let old = std::mem::replace(&mut self.now, Arc::new(p));
        if !joined {
            self.past.push(old);
            if self.past.len() > Self::LIMIT {
                self.past.remove(0);
            }
        }
        self.future.clear();
        self.last_key = coalesce.map(str::to_string);
    }
    /// Ends a drag: the next edit with the same key starts a new undo step.
    pub fn seal(&mut self) {
        self.last_key = None;
    }
    pub fn undo(&mut self) -> bool {
        let Some(p) = self.past.pop() else { return false };
        self.future.push(std::mem::replace(&mut self.now, p));
        self.last_key = None;
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(p) = self.future.pop() else { return false };
        self.past.push(std::mem::replace(&mut self.now, p));
        self.last_key = None;
        true
    }
    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }
}
