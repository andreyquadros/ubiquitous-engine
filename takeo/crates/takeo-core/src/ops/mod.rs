//! Edits as data. The interface, the CLI and the AI assistant change a project only through `EditOp`, so every
//! change is validated in one place, can be undone, and an invented or out-of-range value from a model is
//! clamped or refused instead of breaking the document.

mod check;
mod clean;
mod describe;
#[cfg(test)]
mod tests;
mod track;

pub use check::{repair, validate};
pub use clean::*;
pub use describe::describe;

use crate::model::*;
use crate::time::Us;
use crate::timeline::{keep_music, TimelineMap};
use clean::{valid_id, Cleaner};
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
    /// `to` is the position the clip ends up in; past the end means last.
    MoveClip {
        id: Id,
        to: usize,
    },
    /// Take/card time. A card has nothing to skip, so only its length changes.
    TrimClip {
        id: Id,
        start: Us,
        end: Us,
    },
    SetSpeed {
        id: Id,
        speed: f64,
    },
    /// Changes the speed of the stretch, overwriting the speeds inside it. Cards are left alone.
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
    // --- elements; with an id that exists the element is replaced, otherwise added (an empty id gets a new one)
    PutZoom {
        zoom: Zoom,
    },
    PutOverlay {
        overlay: Box<Overlay>,
    },
    PutCameraSpan {
        span: CameraSpan,
    },
    PutFullSpan {
        span: FullSpan,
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

/// Applies one edit made by a person. On error the project is untouched. Out-of-range values are clamped; what
/// makes no sense (unknown id, empty range, not a number) is refused.
///
/// The project is expected to pass `validate`: whoever loads one from disk calls `repair` first.
pub fn apply(project: &mut Project, op: &EditOp) -> Result<(), OpError> {
    apply_by(project, op, Origin::Manual)
}
/// The same for an edit proposed by a model: cuts, speeds and new elements are recorded as `Ai`, which is what
/// lets a later run tell them from the person's work.
pub fn apply_ai(project: &mut Project, op: &EditOp) -> Result<(), OpError> {
    apply_by(project, op, Origin::Ai)
}

fn apply_by(p: &mut Project, op: &EditOp, by: Origin) -> Result<(), OpError> {
    let mut c = Cleaner::strict(p);
    let reason = if by == Origin::Ai {
        CutReason::Ai
    } else {
        CutReason::Manual
    };
    let before = TimelineMap::new(p).duration;
    // Everything that can fail comes before the first write to `p`.
    match op {
        EditOp::Split { at } => p.clips = track::split(p, *at)?,
        EditOp::CutRange { start, end } => p.clips = track::cut_range(p, *start, *end, reason)?,
        EditOp::CutWords { take, words } => {
            let t = find_take(p, take)?;
            if words.is_empty() {
                return Err(OpError::Invalid("nenhuma palavra escolhida".into()));
            }
            p.clips = track::cut_words(p, t, words, reason)?;
        }
        EditOp::RestoreRange { take, start, end } => {
            p.clips = track::restore_range(p, find_take(p, take)?, *start, *end)?
        }
        EditOp::DeleteClip { id } => {
            let i = track::index_of(p, id)?;
            p.clips.remove(i);
        }
        EditOp::MoveClip { id, to } => p.clips = track::move_clip(p, id, *to)?,
        EditOp::TrimClip { id, start, end } => p.clips = track::trim(p, id, *start, *end)?,
        EditOp::SetSpeed { id, speed } => {
            let mut speed = *speed;
            c.speed(&mut speed)?;
            p.clips = track::set_speed(p, id, speed, by)?;
        }
        EditOp::SpeedRange { start, end, speed } => {
            let mut speed = *speed;
            c.speed(&mut speed)?;
            p.clips = track::speed_range(p, *start, *end, speed, by)?;
        }
        EditOp::SetClipVolume { id, volume } => {
            let i = track::index_of(p, id)?;
            let mut volume = *volume;
            c.volume(&mut volume)?;
            p.clips[i].volume = volume;
        }
        EditOp::SetTransition { id, transition } => {
            let i = track::index_of(p, id)?;
            let mut t = transition.clone();
            if let Some(t) = &mut t {
                c.transition(t);
            }
            p.clips[i].transition = t;
        }
        EditOp::InsertCard {
            index,
            card,
            duration,
        } => {
            let card = cleaned(card, |x| c.card(x))?;
            p.clips = track::insert_card(p, *index, card, *duration)?;
            if by == Origin::Ai && *index == 0 {
                crate::autoedit::sign_opening(&mut p.clips[0]);
            }
        }
        EditOp::UpdateCard { id, card } => {
            let i = track::index_of(p, id)?;
            let new = cleaned(card, |x| c.card(x))?;
            let untouched = crate::autoedit::untouched_opening(&p.clips[i]);
            match &mut p.clips[i].source {
                ClipSource::Card { card } => *card = new,
                ClipSource::Take { .. } => {
                    return Err(OpError::Invalid("este clipe não é um cartão".into()));
                }
            }
            if by == Origin::Ai && untouched {
                crate::autoedit::sign_opening(&mut p.clips[i]);
            }
        }
        EditOp::PutZoom { zoom } => put(p, &mut c, zoom, by)?,
        EditOp::PutOverlay { overlay } => put(p, &mut c, &**overlay, by)?,
        EditOp::PutCameraSpan { span } => put(p, &mut c, span, by)?,
        EditOp::PutFullSpan { span } => put(p, &mut c, span, by)?,
        EditOp::PutMusic { track } => put(p, &mut c, track, by)?,
        EditOp::PutChapter { chapter } => put(p, &mut c, chapter, by)?,
        EditOp::Remove { id } => {
            fn take_out<T: Element>(p: &mut Project, id: &str) -> bool {
                let v = T::list_mut(p);
                let i = v.iter().position(|e| e.id() == id);
                i.map(|i| v.remove(i)).is_some()
            }
            let removed = take_out::<Zoom>(p, id)
                || take_out::<Overlay>(p, id)
                || take_out::<CameraSpan>(p, id)
                || take_out::<FullSpan>(p, id)
                || take_out::<MusicTrack>(p, id)
                || take_out::<Chapter>(p, id);
            if !removed {
                return Err(OpError::NotFound(format!("elemento {}", clean_line(id, 64))));
            }
        }
        EditOp::SetWord { take, index, text } => {
            let word = cleaned(text, |x| c.word_text(x))?;
            let w = find_take_mut(p, take)?
                .transcript
                .as_mut()
                .and_then(|t| t.words.get_mut(*index))
                .ok_or_else(|| OpError::NotFound("palavra da transcrição".into()))?;
            let old = std::mem::replace(&mut w.text, word);
            // Who corrects it knows what was said.
            w.confidence = 1.0;
            crate::autoedit::reword(p, take, *index, &old);
        }
        EditOp::SetTranscript { take, transcript } => {
            let d = c.take_duration(take)?;
            let mut t = transcript.clone();
            if let Some(t) = &mut t {
                c.transcript(t, d)?;
            }
            find_take_mut(p, take)?.transcript = t;
        }
        EditOp::PutTranslation { take, translation } => {
            let d = c.take_duration(take)?;
            let new = cleaned(translation, |x| c.translation(x, d))?;
            let list = &mut find_take_mut(p, take)?.translations;
            match list.iter().position(|o| o.lang.eq_ignore_ascii_case(&new.lang)) {
                Some(i) => list[i] = new,
                None if list.len() >= MAX_TRANSLATIONS => {
                    return Err(too_many("traduções", MAX_TRANSLATIONS));
                }
                None => list.push(new),
            }
        }
        EditOp::SetMeta { meta } => p.meta = cleaned(meta, |x| c.meta(x))?,
        EditOp::Rename { name } => p.name = cleaned(name, |x| c.name(x))?,
        EditOp::SetCanvas { canvas } => p.canvas = cleaned(canvas, |x| c.canvas(x))?,
        EditOp::SetCamera { camera } => p.camera = cleaned(camera, |x| c.camera(x))?,
        EditOp::SetCursor { cursor } => p.cursor = cleaned(cursor, |x| c.cursor(x))?,
        EditOp::SetKeys { keys } => p.keys = cleaned(keys, |x| c.key_style(x))?,
        EditOp::SetCaptions { captions } => p.captions = cleaned(captions, |x| c.captions(x))?,
        EditOp::SetAudio { audio } => p.audio = cleaned(audio, |x| c.audio(x))?,
        EditOp::SetBrand { brand } => p.brand = cleaned(brand, |x| c.brand(x))?,
        EditOp::SetExport { export } => {
            let mut e = export.clone();
            c.export(&mut e);
            p.export = e;
        }
        EditOp::SetCrop { take, crop } => {
            let crop = cleaned(crop, |x| c.crop(x))?;
            find_take_mut(p, take)?.crop = crop;
        }
    }
    let now = TimelineMap::new(p).duration;
    if now != before {
        keep_music(&mut p.music, before, now);
    }
    Ok(())
}

fn cleaned<T: Clone>(v: &T, f: impl FnOnce(&mut T) -> Result<(), OpError>) -> Result<T, OpError> {
    let mut v = v.clone();
    f(&mut v)?;
    Ok(v)
}
fn no_take(id: &str) -> OpError {
    OpError::NotFound(format!("gravação {}", clean_line(id, 64)))
}
fn find_take<'a>(p: &'a Project, id: &str) -> Result<&'a Take, OpError> {
    p.take(id).ok_or_else(|| no_take(id))
}
fn find_take_mut<'a>(p: &'a mut Project, id: &str) -> Result<&'a mut Take, OpError> {
    p.take_mut(id).ok_or_else(|| no_take(id))
}
fn too_many(what: &str, max: usize) -> OpError {
    OpError::Invalid(format!("{what} demais (o limite é {max})"))
}

/// What zooms, overlays, camera spans, music and chapters have in common.
trait Element: Clone + PartialEq {
    const MAX: usize;
    const PREFIX: &'static str;
    /// For messages.
    const NAME: &'static str;
    const PLURAL: &'static str;
    fn id(&self) -> &Id;
    fn id_mut(&mut self) -> &mut Id;
    fn origin_mut(&mut self) -> &mut Origin;
    fn span(&self) -> &Span;
    fn list_mut(p: &mut Project) -> &mut Vec<Self>;
    fn clean(&mut self, c: &mut Cleaner) -> Result<(), OpError>;
}
macro_rules! element {
    ($t:ty, $list:ident, $span:ident, $clean:ident, $max:expr, $prefix:literal, $name:literal, $plural:literal) => {
        impl Element for $t {
            const MAX: usize = $max;
            const PREFIX: &'static str = $prefix;
            const NAME: &'static str = $name;
            const PLURAL: &'static str = $plural;
            fn id(&self) -> &Id {
                &self.id
            }
            fn id_mut(&mut self) -> &mut Id {
                &mut self.id
            }
            fn origin_mut(&mut self) -> &mut Origin {
                &mut self.origin
            }
            fn span(&self) -> &Span {
                &self.$span
            }
            fn list_mut(p: &mut Project) -> &mut Vec<Self> {
                &mut p.$list
            }
            fn clean(&mut self, c: &mut Cleaner) -> Result<(), OpError> {
                c.$clean(self)
            }
        }
    };
}
element!(Zoom, zooms, span, zoom, MAX_ZOOMS, "zoom", "zoom", "zooms");
element!(
    Overlay,
    overlays,
    span,
    overlay,
    MAX_OVERLAYS,
    "overlay",
    "elemento",
    "elementos"
);
element!(
    CameraSpan,
    camera_spans,
    span,
    camera_span,
    MAX_CAMERA_SPANS,
    "camera",
    "trecho da câmera",
    "trechos da câmera"
);
element!(
    FullSpan,
    full_spans,
    span,
    full_span,
    MAX_CAMERA_SPANS,
    "full",
    "trecho em tela cheia",
    "trechos em tela cheia"
);
element!(MusicTrack, music, span, music, MAX_MUSIC, "music", "música", "músicas");
element!(
    Chapter,
    chapters,
    at,
    chapter,
    MAX_CHAPTERS,
    "chapter",
    "capítulo",
    "capítulos"
);

fn put<T: Element>(p: &mut Project, c: &mut Cleaner, new: &T, by: Origin) -> Result<(), OpError> {
    let mut new = cleaned(new, |x| x.clean(c))?;
    if new.id().is_empty() {
        *new.id_mut() = new_id(T::PREFIX);
    } else if !valid_id(new.id()) {
        return Err(OpError::Invalid("identificador".into()));
    }
    if let Some(i) = T::list_mut(p).iter().position(|e| e.id() == new.id()) {
        let old = &mut T::list_mut(p)[i];
        if *old == new {
            return Ok(());
        }
        // What the person adjusted is theirs from now on: the next automatic edit must not throw it away. And
        // a model that improves something of theirs does not become its owner.
        let was = *old.origin_mut();
        let origin = new.origin_mut();
        *origin = match (by, was, *origin) {
            (Origin::Ai, Origin::Manual, _) => Origin::Manual,
            (Origin::Ai, ..) => Origin::Ai,
            (_, was, o) if o == was || o == Origin::Auto => Origin::Manual,
            (_, _, o) => o,
        };
        *old = new;
        return Ok(());
    }
    if check::has_id(p, new.id()) {
        return Err(OpError::Invalid("identificador já usado por outra coisa".into()));
    }
    if T::list_mut(p).len() >= T::MAX {
        return Err(too_many(T::PLURAL, T::MAX));
    }
    // An invented time: the element would exist and never be seen. Only for new ones, because a cut may leave
    // an existing element past the end and it must still be editable.
    let end = TimelineMap::new(p).duration;
    if new.span().anchor == Anchor::Timeline && end > 0 && new.span().start >= end {
        return Err(OpError::Invalid("começa depois do fim do vídeo".into()));
    }
    if by == Origin::Ai {
        *new.origin_mut() = Origin::Ai;
    }
    T::list_mut(p).push(new);
    Ok(())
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
            self.remember(old);
        }
        self.future.clear();
        self.last_key = coalesce.map(str::to_string);
    }
    /// Takes in what was found out about the recordings. Nobody did it, so what was undone can still be redone, with it.
    /// A `step` is undone like an edit; without one there is nothing to see of it, and nothing to undo.
    pub fn learn(&mut self, found: impl Fn(&mut Project), step: bool) {
        let with = |p: &Project| {
            let mut p = p.clone();
            found(&mut p);
            Arc::new(p)
        };
        self.future.iter_mut().for_each(|p| *p = with(p));
        let now = with(&self.now);
        if now == self.now {
            return;
        }
        let old = std::mem::replace(&mut self.now, now);
        if step {
            self.remember(old);
            self.last_key = None;
        }
    }
    fn remember(&mut self, old: Arc<Project>) {
        self.past.push(old);
        if self.past.len() > Self::LIMIT {
            self.past.remove(0);
        }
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
