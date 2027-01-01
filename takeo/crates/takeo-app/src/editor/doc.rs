//! The document being edited: undo, saving by itself, and what is computed once per change (timeline map, captions).
//! Nothing in the interface changes a project except through `edit`.

use super::engine::Engine;
use super::text::*;
use crate::i18n::{lang, Lang};
use crate::said::said;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_core::captions::Cue;
use takeo_core::model::*;
use takeo_core::ops::{EditOp, History};
use takeo_core::time::Us;
use takeo_core::timeline::TimelineMap;
use takeo_engine::ProjectDir;

/// Long enough to join a burst of edits, short enough that a crash loses nothing that matters.
const SAVE_AFTER: Duration = Duration::from_millis(900);
const RETRY_AFTER: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
pub enum SaveState {
    Saved,
    Pending,
    Saving,
    Failed(String),
}

/// How a save ended.
type Saved = Result<(), String>;

pub struct Doc {
    pub dir: ProjectDir,
    engine: Arc<dyn Engine>,
    history: History,
    map: Arc<TimelineMap>,
    cues: Arc<Vec<Cue>>,
    /// Grows with every change, for the caches of the screens.
    rev: u64,
    /// The `rev` in which the recordings or the main track changed for the last time.
    track_rev: u64,
    saved: Arc<Project>,
    changed: Instant,
    saving: Option<(Arc<Project>, Receiver<Saved>)>,
    failed: Option<(String, Instant)>,
    /// Last refused edit, until someone shows it.
    pub error: Option<String>,
}

impl Doc {
    pub fn new(engine: Arc<dyn Engine>, dir: ProjectDir, p: Project) -> Self {
        let history = History::new(p);
        let p = history.project().clone();
        let map = Arc::new(TimelineMap::new(&p));
        Self {
            cues: Arc::new(takeo_core::captions::cues(&p, &map)),
            map,
            rev: 1,
            track_rev: 1,
            saved: p,
            history,
            dir,
            engine,
            changed: Instant::now(),
            saving: None,
            failed: None,
            error: None,
        }
    }
    pub fn p(&self) -> &Arc<Project> {
        self.history.project()
    }
    pub fn map(&self) -> &Arc<TimelineMap> {
        &self.map
    }
    /// The captions in the language being shown, in timeline time, even while they are turned off.
    pub fn cues(&self) -> &Arc<Vec<Cue>> {
        &self.cues
    }
    pub fn rev(&self) -> u64 {
        self.rev
    }
    /// Like `rev`, for what depends only on the recordings and on what was cut from them.
    pub fn track_rev(&self) -> u64 {
        self.track_rev
    }
    pub fn duration(&self) -> Us {
        self.map.duration
    }

    /// One undo step, all or nothing. Edits with the same `key` in a row are joined until `seal`. False when it
    /// was refused, with the reason in `error`.
    pub fn edit(&mut self, ops: &[EditOp], key: Option<&str>) -> bool {
        if ops.is_empty() {
            return true;
        }
        let before = self.p().clone();
        match self.history.apply_all(ops, key) {
            Ok(()) => {
                self.refresh(&before);
                true
            }
            Err(e) => {
                self.error = Some(said(&e));
                false
            }
        }
    }
    pub fn op(&mut self, op: EditOp) -> bool {
        self.edit(&[op], None)
    }
    /// A whole new version of the project (automatic edit), as one undo step.
    pub fn replace(&mut self, p: Project) {
        let before = self.p().clone();
        self.history.push(p, None);
        self.refresh(&before);
    }
    /// What was found out about the recordings, which is no edit of the person: see [`History::learn`].
    pub fn learn(&mut self, found: impl Fn(&mut Project), step: bool) {
        let before = self.p().clone();
        self.history.learn(found, step);
        self.refresh(&before);
    }
    /// The gesture ended.
    pub fn seal(&mut self) {
        self.history.seal()
    }
    pub fn undo(&mut self) -> bool {
        let before = self.p().clone();
        let done = self.history.undo();
        self.refresh(&before);
        done
    }
    pub fn redo(&mut self) -> bool {
        let before = self.p().clone();
        let done = self.history.redo();
        self.refresh(&before);
        done
    }
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    fn refresh(&mut self, before: &Arc<Project>) {
        let p = self.p().clone();
        if Arc::ptr_eq(before, &p) {
            return;
        }
        self.rev += 1;
        self.changed = Instant::now();
        // A drag of a colour must not lay out the captions of a whole lecture again.
        let (track, takes) = (before.clips == p.clips, before.takes == p.takes);
        if !track || !takes {
            self.track_rev = self.rev;
        }
        if !track {
            self.map = Arc::new(TimelineMap::new(&p));
        }
        let same_text = takes && before.captions == p.captions && before.canvas.aspect == p.canvas.aspect;
        if !track || !same_text {
            self.cues = Arc::new(takeo_core::captions::cues(&p, &self.map));
        }
    }

    // --- saving

    pub fn state(&self) -> SaveState {
        if self.saving.is_some() {
            return SaveState::Saving;
        }
        if let Some((e, _)) = &self.failed {
            return SaveState::Failed(e.clone());
        }
        if self.dirty() {
            SaveState::Pending
        } else {
            SaveState::Saved
        }
    }
    /// Also while it is being tried again.
    pub fn refused(&self) -> bool {
        self.failed.is_some()
    }
    fn dirty(&self) -> bool {
        !Arc::ptr_eq(&self.saved, self.p()) && *self.saved != **self.p()
    }
    /// Saves on a worker when the person stops for a moment.
    pub fn autosave(&mut self, ctx: &egui::Context) {
        if let Some((what, rx)) = &self.saving {
            match rx.try_recv() {
                Ok(r) => {
                    let what = what.clone();
                    self.finish(what, r);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let what = what.clone();
                    self.finish(what, Err(t(K::SaveStopped).into()));
                }
                Err(_) => return,
            }
        }
        if !self.dirty() {
            self.failed = None;
            return;
        }
        let since = self
            .failed
            .as_ref()
            .map_or(self.changed, |f| f.1.max(self.changed));
        let wait = if self.failed.is_some() {
            RETRY_AFTER
        } else {
            SAVE_AFTER
        };
        let left = wait.saturating_sub(since.elapsed());
        if !left.is_zero() {
            ctx.request_repaint_after(left);
            return;
        }
        let (tx, rx) = channel();
        let (engine, dir, p, ctx) = (
            self.engine.clone(),
            self.dir.clone(),
            self.p().clone(),
            ctx.clone(),
        );
        self.saving = Some((p.clone(), rx));
        std::thread::spawn(move || {
            let _ = tx.send(engine.save(&dir, &p).map_err(|e| said(&e)));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
    }
    fn finish(&mut self, what: Arc<Project>, r: Result<(), String>) {
        self.saving = None;
        match r {
            Ok(()) => {
                self.saved = what;
                self.failed = None;
            }
            Err(e) => {
                tracing::warn!("save: {e}");
                self.failed = Some((e, Instant::now()));
            }
        }
    }
    /// Now, waiting for whatever is being written: two writers must never meet on the same file.
    pub fn save(&mut self) -> anyhow::Result<()> {
        if let Some((what, rx)) = self.saving.take() {
            let r = rx.recv().unwrap_or_else(|_| Err(t(K::SaveStopped).into()));
            self.finish(what, r);
        }
        if !self.dirty() {
            return Ok(());
        }
        let p = self.p().clone();
        let r = self.engine.save(&self.dir, &p).map_err(|e| said(&e));
        self.finish(p, r);
        match &self.failed {
            Some((e, _)) => Err(anyhow::anyhow!("{e}")),
            None => Ok(()),
        }
    }
}

/// What an edit does, in the language of the interface.
pub fn describe(op: &EditOp) -> String {
    if lang() == Lang::PtBr {
        return takeo_core::ops::describe(op);
    }
    let at = |t: Us| clock(t, false);
    let when = |s: &Span| match s.anchor {
        Anchor::Timeline => format!(" at {}", at(s.start)),
        _ => format!(" at {} of the recording", at(s.start)),
    };
    let count = |n: usize| {
        if n == 1 {
            "1 word".into()
        } else {
            format!("{n} words")
        }
    };
    match op {
        EditOp::Split { at: x } => format!("Split at {}", at(*x)),
        EditOp::CutRange { start, end } => format!("Cut {} to {}", at(*start), at(*end)),
        EditOp::CutWords { words, .. } => format!("Cut {}", count(words.len())),
        EditOp::RestoreRange { .. } => "Bring back a cut".into(),
        EditOp::DeleteClip { .. } => "Delete clip".into(),
        EditOp::MoveClip { .. } => "Move clip".into(),
        EditOp::TrimClip { .. } => "Trim clip".into(),
        EditOp::SetSpeed { speed, .. } => format!("Clip speed {speed}×"),
        EditOp::SpeedRange { start, end, speed } => {
            format!("Speed {speed}× from {} to {}", at(*start), at(*end))
        }
        EditOp::SetClipVolume { volume, .. } => format!("Clip volume {:.0}%", volume * 100.0),
        EditOp::SetTransition { transition, .. } => match transition {
            Some(_) => "Add transition".into(),
            None => "Remove transition".into(),
        },
        EditOp::InsertCard { card, .. } => format!("Add card “{}”", card.title),
        EditOp::UpdateCard { card, .. } => format!("Edit card “{}”", card.title),
        EditOp::PutZoom { zoom } => format!("Zoom {:.1}×{}", zoom.scale, when(&zoom.span)),
        EditOp::PutOverlay { overlay } => format!("{}{}", overlay_name(&overlay.kind), when(&overlay.span)),
        EditOp::PutCameraSpan { span } => format!("Camera layout{}", when(&span.span)),
        EditOp::PutFullSpan { span } => format!("Full screen{}", when(&span.span)),
        EditOp::PutMusic { .. } => "Music".into(),
        EditOp::PutChapter { chapter } => format!("Chapter “{}”", chapter.title),
        EditOp::Remove { .. } => "Remove element".into(),
        EditOp::SetWord { text, .. } => format!("Correct a word to “{text}”"),
        EditOp::SetTranscript { .. } => "Update transcript".into(),
        EditOp::PutTranslation { translation, .. } => format!("Captions in {}", translation.lang),
        EditOp::SetMeta { .. } => "Title and description".into(),
        EditOp::Rename { name } => format!("Rename to “{name}”"),
        EditOp::SetCanvas { .. } => "Background and frame".into(),
        EditOp::SetCamera { .. } => "Camera style".into(),
        EditOp::SetCursor { .. } => "Pointer style".into(),
        EditOp::SetKeys { .. } => "Shortcut badges".into(),
        EditOp::SetCaptions { .. } => "Caption style".into(),
        EditOp::SetAudio { .. } => "Sound settings".into(),
        EditOp::SetBrand { .. } => "Brand".into(),
        EditOp::SetExport { .. } => "Export settings".into(),
        EditOp::SetCrop { .. } => "Crop recording".into(),
    }
}

/// Short name of an element, as in the "add" menu.
pub fn overlay_name(k: &OverlayKind) -> &'static str {
    t(match k {
        OverlayKind::Text { .. } => K::ElText,
        OverlayKind::LowerThird { .. } => K::ElLowerThird,
        OverlayKind::Callout { .. } => K::ElCallout,
        OverlayKind::Arrow { .. } => K::ElArrow,
        OverlayKind::Outline { .. } => K::ElOutline,
        OverlayKind::Spotlight { .. } => K::ElSpotlight,
        OverlayKind::Redact { .. } => K::ElRedact,
        OverlayKind::Image { .. } => K::ElImage,
        OverlayKind::Step { .. } => K::ElStep,
        OverlayKind::ProgressBar { .. } => K::ElProgress,
        OverlayKind::Ink { .. } => K::ElInk,
        OverlayKind::Board { .. } => K::ElBoard,
        OverlayKind::Motion { .. } => K::ElMotion,
        OverlayKind::Highlight(_) => K::ElHighlight,
    })
}

/// `1:05`, `1:05.3`, `1:02:03`.
pub fn clock(t: Us, tenths: bool) -> String {
    let t = t.max(0) as u64;
    let (s, tenth) = (t / 1_000_000, t / 100_000 % 10);
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    let mut out = if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    };
    if tenths {
        out += &format!("{}{tenth}", if lang() == Lang::PtBr { ',' } else { '.' });
    }
    out
}
/// `3,2 s`, `1 min 05 s`. With no-break spaces: a number never ends a line without its unit.
pub fn length(t: Us) -> String {
    let t = t.max(0);
    if t < 60_000_000 {
        return format!("{}\u{a0}s", number(t as f64 / 1e6, 1));
    }
    let s = (t + 500_000) / 1_000_000;
    if s < 3600 {
        format!("{}\u{a0}min\u{a0}{:02}\u{a0}s", s / 60, s % 60)
    } else {
        format!("{}\u{a0}h\u{a0}{:02}\u{a0}min", s / 3600, s / 60 % 60)
    }
}
/// With the decimal mark of the language and no trailing zeros.
pub fn number(v: f64, decimals: usize) -> String {
    let mut s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    }
    if lang() == Lang::PtBr {
        s = s.replace('.', ",");
    }
    s
}
