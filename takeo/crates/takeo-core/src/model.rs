//! The project document: everything needed to render the video, and nothing that can be derived from it.
//!
//! A project lives in a folder `Name.takeo/` holding `project.json` and the recorded files. Paths inside the
//! document are relative to that folder and never leave it, so a project can be moved, zipped or handed over.
//!
//! Two clocks exist. *Take time* runs along a recording (0 = its first video frame, pauses already removed).
//! *Timeline time* runs along the edited video. Whatever describes something that happened in the recording
//! (a zoom on a click, a blur over a password, the transcript) is anchored to take time, so cutting a silence
//! before it moves it along; whatever belongs to the edit (a watermark, music) is anchored to the timeline.

use crate::geom::{Color, Rect, Vec2};
use crate::ink::{BoardStyle, InkStroke};
use crate::motion::MotionScene;
use crate::time::{TimeRange, Us, MS, SEC};
use serde::{Deserialize, Serialize};

/// A version refuses a project with a larger number than its own. This goes up when the one before would lose something
/// by saving it. 2: the colours and the corners of the camera, and the face in the middle of it. 3: the animated
/// highlights.
pub const SCHEMA_VERSION: u32 = 3;
pub type Id = String;

/// Short random id with a readable prefix (`zoom-1f3a9c2e`).
pub fn new_id(prefix: &str) -> Id {
    let u = uuid::Uuid::new_v4().simple().to_string();
    format!("{prefix}-{}", &u[..10])
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub schema: u32,
    pub id: Id,
    pub name: String,
    /// The name that the program gave (a date, the name of a file). While `name` is still this one nobody named
    /// the video, and it is no title to show.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub auto_name: String,
    /// RFC 3339; informative only.
    pub created_at: String,
    pub meta: Metadata,
    pub brand: BrandKit,
    pub takes: Vec<Take>,
    /// The main track, in order. Clips never overlap and never leave gaps.
    pub clips: Vec<Clip>,
    pub canvas: Canvas,
    pub camera: CameraStyle,
    /// Where the camera changes layout (full screen while presenting, hidden during a demo...).
    pub camera_spans: Vec<CameraSpan>,
    /// Moments in which the recording takes the whole canvas.
    #[serde(default)]
    pub full_spans: Vec<FullSpan>,
    pub cursor: CursorStyle,
    pub keys: KeyStyle,
    pub zooms: Vec<Zoom>,
    pub captions: CaptionStyle,
    pub overlays: Vec<Overlay>,
    pub audio: AudioSettings,
    pub music: Vec<MusicTrack>,
    pub chapters: Vec<Chapter>,
    pub export: ExportSettings,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            schema: SCHEMA_VERSION,
            id: new_id("project"),
            name: "Sem título".into(),
            auto_name: String::new(),
            created_at: String::new(),
            meta: Metadata::default(),
            brand: BrandKit::default(),
            takes: vec![],
            clips: vec![],
            canvas: Canvas::default(),
            camera: CameraStyle::default(),
            camera_spans: vec![],
            full_spans: vec![],
            cursor: CursorStyle::default(),
            keys: KeyStyle::default(),
            zooms: vec![],
            captions: CaptionStyle::default(),
            overlays: vec![],
            audio: AudioSettings::default(),
            music: vec![],
            chapters: vec![],
            export: ExportSettings::default(),
        }
    }
}

impl Project {
    pub fn take(&self, id: &str) -> Option<&Take> {
        self.takes.iter().find(|t| t.id == id)
    }
    pub fn take_mut(&mut self, id: &str) -> Option<&mut Take> {
        self.takes.iter_mut().find(|t| t.id == id)
    }
    /// A project holding one whole, unedited take.
    pub fn from_take(name: &str, take: Take) -> Self {
        let clip = Clip::take(&take.id, 0, take.duration);
        Self {
            name: name.into(),
            takes: vec![take],
            clips: vec![clip],
            ..Default::default()
        }
    }
}

/// Text to publish next to the video.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Metadata {
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
}

/// Applied by every template, so one change restyles the whole video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrandKit {
    pub name: String,
    pub primary: Color,
    pub secondary: Color,
    pub text: Color,
    pub font: FontFamily,
    pub logo: Option<String>,
}
impl Default for BrandKit {
    fn default() -> Self {
        Self {
            name: String::new(),
            primary: Color::hex(0xFF5A36),
            secondary: Color::hex(0x2B2F77),
            text: Color::WHITE,
            font: FontFamily::Sora,
            logo: None,
        }
    }
}

/// The families embedded in the renderer, so a project looks the same on every machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontFamily {
    #[default]
    Inter,
    Sora,
    JetbrainsMono,
}

// ---------------------------------------------------------------------------------------------- takes

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Take {
    pub id: Id,
    pub name: String,
    /// The screen recording, or an imported video.
    pub screen: MediaRef,
    pub camera: Option<MediaRef>,
    pub mic: Option<MediaRef>,
    pub system: Option<MediaRef>,
    pub duration: Us,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Size of the camera's picture in pixels; 0 when it is not known, and 16:9 is assumed.
    pub camera_width: u32,
    pub camera_height: u32,
    /// Take time in which the camera sent nothing, because it was unplugged or stopped: its file repeats the last picture.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub camera_gaps: Vec<TimeRange>,
    /// Path of the telemetry file (`telemetry::Telemetry` as JSON).
    pub telemetry: Option<String>,
    pub transcript: Option<Transcript>,
    pub translations: Vec<Translation>,
    /// Part of the recording that is shown, 0..1.
    pub crop: Rect,
    /// Where the person's face is in the camera's picture, in order: only the moments at which it changed place.
    /// Empty when it was looked for and nobody was there, `None` when nobody looked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faces: Option<Vec<FaceAt>>,
}
impl Default for Take {
    fn default() -> Self {
        Self {
            id: new_id("take"),
            name: String::new(),
            screen: MediaRef::default(),
            camera: None,
            mic: None,
            system: None,
            duration: 0,
            width: 1920,
            height: 1080,
            fps: 60,
            camera_width: 0,
            camera_height: 0,
            camera_gaps: vec![],
            telemetry: None,
            transcript: None,
            translations: vec![],
            crop: Rect::UNIT,
            faces: None,
        }
    }
}
/// A face in the camera's picture, from the eyebrows to the chin.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaceAt {
    /// Take time.
    pub t: Us,
    /// 0..1 of the picture as recorded, not mirrored.
    pub at: Rect,
}
impl Take {
    /// Width over height of the camera's picture.
    pub fn camera_aspect(&self) -> f32 {
        if self.camera_width == 0 || self.camera_height == 0 {
            return 16.0 / 9.0;
        }
        (self.camera_width as f32 / self.camera_height as f32).clamp(0.2, 5.0)
    }
    /// When there is no picture of the camera, in take time: it was turned on with the recording already going, or lost
    /// its cable.
    pub fn without_camera(&self) -> impl Iterator<Item = TimeRange> + '_ {
        let late = self.camera.as_ref().map_or(0, MediaRef::late);
        std::iter::once(TimeRange::new(0, late)).chain(self.camera_gaps.iter().copied())
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaRef {
    pub path: String,
    /// Take time of this file's first sample. Devices start at slightly different instants; without it the
    /// voice runs ahead of the lips. One that was turned on in the middle of the recording starts minutes later.
    pub offset: Us,
    /// True when `path` is a video whose own audio track must be heard (imported videos).
    pub has_audio: bool,
}
impl MediaRef {
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            offset: 0,
            has_audio: false,
        }
    }
    /// Until when there is nothing of it, because it was turned on with the recording already going; 0 for the
    /// others. Some tenths of a second are what any device takes to open.
    pub fn late(&self) -> Us {
        if self.offset > 500 * MS {
            self.offset
        } else {
            0
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Transcript {
    /// BCP 47 language (`pt`, `en`...).
    pub lang: String,
    /// In order, in take time.
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Word {
    /// Without surrounding spaces, punctuation included.
    pub text: String,
    pub start: Us,
    pub end: Us,
    /// 0..1; 1 when the engine does not say.
    pub confidence: f32,
    /// The word ends a sentence/segment according to the recogniser.
    pub ends_segment: bool,
}
impl Word {
    pub fn new(text: &str, start: Us, end: Us) -> Self {
        Self {
            text: text.into(),
            start,
            end,
            confidence: 1.0,
            ends_segment: false,
        }
    }
}

/// Captions in another language: whole cues, because words do not map one to one.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Translation {
    pub lang: String,
    pub cues: Vec<TextCue>,
}
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TextCue {
    pub start: Us,
    pub end: Us,
    pub text: String,
}

// ---------------------------------------------------------------------------------------------- clips

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clip {
    pub id: Id,
    pub source: ClipSource,
    /// Range of the source: take time for a take, `0..duration` for a card.
    pub range: TimeRange,
    /// Parts of `range` that are not shown. Cuts are data instead of clip splits: two hundred silences stay
    /// one clip on the timeline, each can be brought back, and running the automatic edit again replaces only
    /// its own. After a trim some may lie outside `range`: they are kept so that dragging the edge back finds
    /// them again, and whoever draws them intersects them with `range`.
    pub cuts: Vec<Cut>,
    /// Stretches that do not play at normal speed (may also exceed `range`). They never overlap; if they do,
    /// the last one wins.
    pub speeds: Vec<SpeedSpan>,
    /// Linear gain of the clip's own audio.
    pub volume: f32,
    pub transition: Option<Transition>,
}
impl Default for Clip {
    fn default() -> Self {
        Self {
            id: new_id("clip"),
            source: ClipSource::Take { take: String::new() },
            range: TimeRange::default(),
            cuts: vec![],
            speeds: vec![],
            volume: 1.0,
            transition: None,
        }
    }
}
impl Clip {
    pub const MIN_SPEED: f64 = 0.25;
    pub const MAX_SPEED: f64 = 16.0;
    pub fn take(take: &str, start: Us, end: Us) -> Self {
        Self {
            source: ClipSource::Take { take: take.into() },
            range: TimeRange::new(start, end),
            ..Default::default()
        }
    }
    pub fn card(card: Card, duration: Us) -> Self {
        Self {
            source: ClipSource::Card { card },
            range: TimeRange::new(0, duration),
            ..Default::default()
        }
    }
    pub fn take_id(&self) -> Option<&str> {
        match &self.source {
            ClipSource::Take { take } => Some(take),
            ClipSource::Card { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    pub id: Id,
    /// Same clock as `Clip::range`.
    pub range: TimeRange,
    pub reason: CutReason,
    /// The person brought it back. It is kept, disabled, so that the automatic edit does not cut it again.
    #[serde(default)]
    pub dismissed: bool,
}
impl Cut {
    pub fn new(start: Us, end: Us, reason: CutReason) -> Self {
        Self {
            id: new_id("cut"),
            range: TimeRange::new(start, end),
            reason,
            dismissed: false,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutReason {
    Manual,
    Silence,
    Filler,
    Retake,
    Ai,
}
impl CutReason {
    pub fn origin(self) -> Origin {
        match self {
            CutReason::Manual => Origin::Manual,
            CutReason::Ai => Origin::Ai,
            _ => Origin::Auto,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpeedSpan {
    pub range: TimeRange,
    /// `Clip::MIN_SPEED..=Clip::MAX_SPEED`
    pub speed: f64,
    #[serde(default)]
    pub origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClipSource {
    Take { take: Id },
    Card { card: Card },
}

/// A full-screen animated card: opening, chapter, closing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    pub template: CardTemplate,
    pub title: String,
    pub subtitle: String,
    /// Small text above the title (`Capítulo 2`, the channel...).
    pub kicker: String,
    /// `None` uses the brand gradient.
    pub background: Option<Background>,
}
impl Default for Card {
    fn default() -> Self {
        Self {
            template: CardTemplate::Rise,
            title: String::new(),
            subtitle: String::new(),
            kicker: String::new(),
            background: None,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardTemplate {
    /// Words rise one after the other over a moving gradient.
    #[default]
    Rise,
    /// Big type revealed by a sweeping colour block.
    Sweep,
    /// Letters typed with a caret, monospaced.
    Typewriter,
    /// Concentric rings burst behind the title.
    Burst,
    /// Quiet fade, for closings.
    Minimal,
}

/// Played over the first `duration` of the incoming clip, on top of the last frame of the previous one. It
/// takes no time from the timeline, so adding one never moves a caption or desynchronises the voice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    pub duration: Us,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    Crossfade,
    DipToBlack,
    SlideLeft,
    SlideUp,
    ZoomThrough,
    Wipe,
}

// ------------------------------------------------------------------------------------- spans and zooms

/// Which clock a span is written in.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Anchor {
    #[default]
    Timeline,
    /// Covers recorded content: shrinks and stretches with cuts and speed (zoom, blur, camera layout).
    Take { take: Id },
    /// Starts on a recorded instant but lasts `end - start` of *finished* video, so it stays readable whatever
    /// happens to the speed or the cuts after it (callouts, lower thirds, chapters).
    TakePoint { take: Id },
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Span {
    #[serde(default)]
    pub anchor: Anchor,
    pub start: Us,
    pub end: Us,
}
impl Span {
    pub fn timeline(start: Us, end: Us) -> Self {
        Self {
            anchor: Anchor::Timeline,
            start,
            end,
        }
    }
    pub fn take(take: &str, start: Us, end: Us) -> Self {
        Self {
            anchor: Anchor::Take { take: take.into() },
            start,
            end,
        }
    }
    pub fn take_point(take: &str, start: Us, duration: Us) -> Self {
        Self {
            anchor: Anchor::TakePoint { take: take.into() },
            start,
            end: start + duration,
        }
    }
    pub fn range(&self) -> TimeRange {
        TimeRange::new(self.start, self.end)
    }
}

/// Who created an element. Running the automatic edit again replaces what it made and keeps the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    #[default]
    Manual,
    Auto,
    Ai,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Zoom {
    pub id: Id,
    pub span: Span,
    /// 1.0..=6.0
    pub scale: f32,
    pub focus: ZoomFocus,
    pub ease_in: Us,
    pub ease_out: Us,
    /// Degrees of 3D tilt while zoomed (0 = flat).
    pub tilt: Vec2,
    pub origin: Origin,
}
impl Default for Zoom {
    fn default() -> Self {
        Self {
            id: new_id("zoom"),
            span: Span::default(),
            scale: 1.8,
            focus: ZoomFocus::FollowCursor,
            ease_in: 650 * MS,
            ease_out: 750 * MS,
            tilt: Vec2::ZERO,
            origin: Origin::Manual,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ZoomFocus {
    /// Fixed point of the recording, 0..1.
    Fixed { at: Vec2 },
    /// Follows the cursor with a dead zone, so the picture rests while the hand is still.
    #[default]
    FollowCursor,
}

// ---------------------------------------------------------------------------------------------- style

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Canvas {
    pub aspect: Aspect,
    pub background: Background,
    /// Space around the recording, as a fraction of the canvas' shorter side (0..0.4).
    pub padding: f32,
    /// Corner radius, as a fraction of the recording's shorter side on canvas (0..0.5).
    pub radius: f32,
    /// 0..1
    pub shadow: f32,
    pub frame: WindowFrame,
    /// How the recording fits a canvas of a different shape.
    pub fit: ScreenFit,
}
impl Canvas {
    /// For one that somebody just chose, to be seen: a recording that fills the video would hide it.
    pub fn set_background(&mut self, b: Background) {
        (self.background, self.fit) = (b, ScreenFit::Contain);
    }
}
impl Default for Canvas {
    fn default() -> Self {
        Self {
            aspect: Aspect::Wide,
            background: Background::default(),
            padding: 0.07,
            radius: 0.022,
            shadow: 0.55,
            frame: WindowFrame::None,
            fit: ScreenFit::Contain,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aspect {
    /// 16:9
    #[default]
    Wide,
    /// 9:16
    Vertical,
    /// 1:1
    Square,
    /// 4:5
    Portrait,
    /// 4:3
    Classic,
    /// Same shape as the first take.
    Source,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenFit {
    #[default]
    Contain,
    /// Fills the frame and follows the cursor: what makes a wide recording work on a vertical video.
    SmartCrop,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowFrame {
    #[default]
    None,
    MacLight,
    MacDark,
    Browser,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Background {
    Solid {
        color: Color,
    },
    Gradient {
        from: Color,
        to: Color,
        angle: f32,
    },
    /// Soft blobs of colour that drift slowly.
    Mesh {
        colors: Vec<Color>,
        speed: f32,
    },
    Image {
        /// A file, or `builtin:scenery/<slug>` for the landscapes of `takeo-scenery`.
        path: String,
        blur: f32,
        #[serde(default)]
        dim: f32,
    },
    /// The recording itself, enlarged and blurred.
    BlurredScreen {
        blur: f32,
        dim: f32,
    },
}
impl Background {
    /// A picture in the place of this one, with the same adjustments when this is a picture too.
    pub fn picture(&self, path: String) -> Self {
        let (blur, dim) = match self {
            Background::Image { blur, dim, .. } => (*blur, *dim),
            _ => (0.0, 0.0),
        };
        Background::Image { path, blur, dim }
    }
}
impl Default for Background {
    fn default() -> Self {
        Background::Mesh {
            colors: vec![
                Color::hex(0x1B1F4B),
                Color::hex(0x5B3FD6),
                Color::hex(0xFF5A36),
                Color::hex(0x0E1230),
            ],
            speed: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraStyle {
    pub enabled: bool,
    pub layout: CameraLayout,
    pub shape: CameraShape,
    /// Diameter/height as a fraction of the canvas' shorter side.
    pub size: f32,
    /// Distance from the canvas edge, same unit.
    pub margin: f32,
    pub mirror: bool,
    pub shadow: f32,
    pub border: f32,
    pub border_color: Color,
    /// With a second colour the outline goes from one to the other.
    pub border_color_to: Option<Color>,
    /// A dark one is a shadow, a light one a glow.
    pub shadow_color: Color,
    /// 0 = straight corners, 1 = as round as they get. `None`: as the shape asks. A circle has none.
    pub corners: Option<f32>,
    /// Keeps the face in the middle, when it is known where it is.
    pub center_face: bool,
    /// How close: 1 = as much of the camera's picture as fits.
    pub zoom: f32,
    /// Shrinks while the screen is zoomed, to stay out of the way.
    pub shrink_on_zoom: bool,
}
impl Default for CameraStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            layout: CameraLayout::Corner {
                corner: Corner::BottomRight,
            },
            shape: CameraShape::Circle,
            size: 0.24,
            margin: 0.035,
            mirror: true,
            shadow: 0.5,
            border: 0.0,
            border_color: Color::WHITE,
            border_color_to: None,
            shadow_color: Color::BLACK,
            corners: None,
            center_face: true,
            zoom: 1.0,
            shrink_on_zoom: true,
        }
    }
}
impl CameraStyle {
    /// The thickness of an outline just turned on.
    pub const OUTLINE: f32 = 0.009;
    /// How round the corners are, 0..1: what `corners` says, or what the shape asks.
    pub fn roundness(&self) -> f32 {
        match (self.shape, self.corners) {
            (CameraShape::Circle, _) => 1.0,
            (_, Some(k)) => k,
            (CameraShape::Rounded, None) => 0.4,
            (CameraShape::Wide, None) => 0.24,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CameraLayout {
    Hidden,
    Corner {
        corner: Corner,
    },
    /// Centre in 0..1 of the canvas.
    Free {
        at: Vec2,
    },
    /// Camera fills the canvas.
    Full,
    /// Screen and camera share the canvas (side by side when wide, stacked when tall).
    Split {
        camera_first: bool,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraShape {
    #[default]
    Circle,
    Rounded,
    Wide,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraSpan {
    pub id: Id,
    pub span: Span,
    pub layout: CameraLayout,
    #[serde(default)]
    pub origin: Origin,
}

/// Presentation moment: the screen grows until it fills the canvas, without margin, frame or rounded corners, and
/// comes back at the end. With `camera` false the camera leaves too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FullSpan {
    pub id: Id,
    pub span: Span,
    #[serde(default = "yes")]
    pub camera: bool,
    #[serde(default)]
    pub origin: Origin,
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CursorStyle {
    pub visible: bool,
    /// 1 = natural size.
    pub size: f32,
    /// 0 = raw path, 1 = very smooth.
    pub smoothing: f32,
    pub skin: CursorSkin,
    pub click: ClickEffect,
    /// `None` uses the brand colour.
    pub click_color: Option<Color>,
    /// Hides the cursor after it rests this long (0 = never).
    pub hide_after: Us,
    /// Rotates slightly with horizontal speed.
    pub sway: f32,
    pub motion_blur: f32,
    /// A soft click sound on every click, 0..1.
    pub click_sound: f32,
}
impl Default for CursorStyle {
    fn default() -> Self {
        Self {
            visible: true,
            size: 1.6,
            smoothing: 0.55,
            skin: CursorSkin::Dark,
            click: ClickEffect::Ripple,
            click_color: None,
            hide_after: 3 * SEC,
            sway: 0.35,
            motion_blur: 0.5,
            click_sound: 0.0,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorSkin {
    #[default]
    Dark,
    Light,
    Dot,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickEffect {
    None,
    #[default]
    Ripple,
    Rings,
    Burst,
    Spotlight,
}

/// Badges with the shortcuts pressed while recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyStyle {
    pub enabled: bool,
    pub size: f32,
    /// Only combinations with a modifier: what is typed (passwords included) is never recorded in clear.
    pub position: CaptionPosition,
}
impl Default for KeyStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            size: 1.0,
            position: CaptionPosition::Top,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptionStyle {
    pub enabled: bool,
    pub template: CaptionTemplate,
    pub font: FontFamily,
    /// Font size as a fraction of the canvas' shorter side.
    pub size: f32,
    pub position: CaptionPosition,
    pub color: Color,
    /// Colour of the word being spoken; `None` uses the brand colour.
    pub highlight: Option<Color>,
    /// Opacity of the box behind the text, 0..1.
    pub background: f32,
    pub uppercase: bool,
    pub max_lines: u8,
    /// Language to show; `None` shows what was said.
    pub lang: Option<String>,
}
impl Default for CaptionStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            template: CaptionTemplate::Karaoke,
            font: FontFamily::Inter,
            size: 0.042,
            position: CaptionPosition::Bottom,
            color: Color::WHITE,
            highlight: None,
            background: 0.82,
            uppercase: false,
            max_lines: 2,
            lang: None,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionTemplate {
    /// Whole line, no animation.
    Classic,
    /// The word being spoken changes colour.
    #[default]
    Karaoke,
    /// A pill follows the word being spoken.
    Pill,
    /// Few big words that pop, for short vertical videos.
    Pop,
    /// Words appear as they are spoken.
    Reveal,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionPosition {
    Top,
    Middle,
    #[default]
    Bottom,
}

// ------------------------------------------------------------------------------------------- overlays

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overlay {
    pub id: Id,
    pub span: Span,
    /// `Screen` elements stick to the recording and follow its zoom; `Canvas` ones stay put.
    pub space: Space,
    pub kind: OverlayKind,
    pub enter: Animation,
    pub exit: Animation,
    pub opacity: f32,
    pub origin: Origin,
}
impl Default for Overlay {
    fn default() -> Self {
        Self {
            id: new_id("overlay"),
            span: Span::default(),
            space: Space::Canvas,
            kind: OverlayKind::Text {
                rect: Rect::new(0.3, 0.4, 0.4, 0.2),
                text: String::new(),
                style: TextStyle::default(),
            },
            enter: Animation::default(),
            exit: Animation::default(),
            opacity: 1.0,
            origin: Origin::Manual,
        }
    }
}
impl Overlay {
    /// Takes it to another moment. The parts of a highlight still know when their words are said, so that a little to one
    /// side or the other they still come in with the voice.
    pub fn take_to(&mut self, span: Span) {
        if let OverlayKind::Highlight(h) = &mut self.kind {
            if self.span.anchor == span.anchor {
                let by = self.span.start - span.start;
                h.beats.iter_mut().for_each(|b| *b = b.saturating_add(by));
            } else {
                h.beats.clear();
            }
        }
        self.span = span;
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Space {
    #[default]
    Canvas,
    Screen,
}
/// All coordinates are 0..1 of the overlay's space.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OverlayKind {
    Text {
        rect: Rect,
        text: String,
        #[serde(default)]
        style: TextStyle,
    },
    LowerThird {
        title: String,
        subtitle: String,
        #[serde(default)]
        right: bool,
    },
    /// A label with a line to the point it talks about.
    Callout { at: Vec2, label_at: Vec2, text: String },
    Arrow {
        from: Vec2,
        to: Vec2,
        #[serde(default)]
        color: Option<Color>,
        #[serde(default = "default_stroke")]
        width: f32,
    },
    /// Outline around something.
    Outline {
        rect: Rect,
        #[serde(default)]
        color: Option<Color>,
        #[serde(default = "default_stroke")]
        width: f32,
        #[serde(default)]
        ellipse: bool,
    },
    /// Darkens everything but the rectangle.
    Spotlight {
        rect: Rect,
        #[serde(default = "default_dim")]
        dim: f32,
    },
    /// Hides sensitive content.
    Redact {
        rect: Rect,
        #[serde(default)]
        mode: RedactMode,
    },
    Image {
        rect: Rect,
        path: String,
        #[serde(default)]
        radius: f32,
    },
    /// Numbered badge.
    Step { at: Vec2, number: u32 },
    ProgressBar {
        #[serde(default)]
        top: bool,
        #[serde(default)]
        color: Option<Color>,
    },
    /// Freehand drawing and marks, redrawn with the rhythm of the hand.
    Ink { strokes: Vec<InkStroke> },
    /// Whiteboard covering the whole space.
    Board {
        #[serde(default)]
        style: BoardStyle,
    },
    /// Free motion graphics: layers with keyframes.
    Motion { rect: Rect, scene: MotionScene },
    /// Motion graphics made of what is being said, drawn as it is said.
    Highlight(Highlight),
}
fn default_stroke() -> f32 {
    0.006
}
fn default_dim() -> f32 {
    0.6
}
/// A sentence, a number, a list or a before and after, animated with the voice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Highlight {
    pub look: HighlightLook,
    /// Small line above the text.
    pub kicker: String,
    /// One item per line in a list; before and after, one per line, in a comparison. Words between `*` get the colour.
    pub text: String,
    /// Small line below the text.
    pub detail: String,
    /// Name of one of the `icons`; empty for none.
    pub icon: String,
    /// Takes the whole picture, out of focus behind it, instead of a panel beside what is shown.
    pub full: bool,
    /// The middle of the panel, 0..1 of the canvas. `None` is where it hides the least.
    pub at: Option<Vec2>,
    /// 1 is as large as they usually are.
    pub size: f32,
    /// `None` uses the brand's.
    pub color: Option<Color>,
    /// When each word is said (each line, in a list and in a comparison), from the start of the element and in the
    /// clock of its span. What was said before that is there from the first moment. Without them the words come one
    /// after the other.
    pub beats: Vec<Us>,
}
impl Default for Highlight {
    fn default() -> Self {
        Self {
            look: HighlightLook::Phrase,
            kicker: String::new(),
            text: String::new(),
            detail: String::new(),
            icon: String::new(),
            full: false,
            at: None,
            size: 1.0,
            color: None,
            beats: vec![],
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HighlightLook {
    /// Words that arrive one by one.
    #[default]
    Phrase,
    /// A number that counts up to its value.
    Number,
    /// Numbered lines that build up.
    List,
    /// What was, struck out, and what is.
    Compare,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedactMode {
    #[default]
    Blur,
    Pixelate,
    Solid,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextStyle {
    pub font: FontFamily,
    /// Fraction of the canvas' shorter side.
    pub size: f32,
    pub weight: u16,
    /// `None` uses the brand's text colour.
    pub color: Option<Color>,
    pub background: Option<Color>,
    pub align: Align,
}
impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font: FontFamily::Sora,
            size: 0.06,
            weight: 700,
            color: None,
            background: None,
            align: Align::Center,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Animation {
    pub kind: AnimationKind,
    pub duration: Us,
}
impl Default for Animation {
    fn default() -> Self {
        Self {
            kind: AnimationKind::Rise,
            duration: 350 * MS,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimationKind {
    None,
    Fade,
    #[default]
    Rise,
    Pop,
    SlideLeft,
    SlideRight,
    /// Lines draw themselves, text is written word by word.
    Draw,
}

// ---------------------------------------------------------------------------------------- audio, output

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub mic_volume: f32,
    pub system_volume: f32,
    /// Removes steady noise from the microphone.
    pub denoise: bool,
    /// High-pass, light compression and presence on the voice.
    pub enhance_voice: bool,
    /// Integrated loudness target in LUFS; `None` leaves it alone. -14 is what YouTube normalises to.
    pub loudness: Option<f32>,
    /// Keeps the pitch of sped-up speech.
    pub preserve_pitch: bool,
    /// Clips played faster than this are silent: sped-up waiting sounds like noise.
    pub mute_above_speed: f64,
}
impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            mic_volume: 1.0,
            system_volume: 0.7,
            denoise: true,
            enhance_voice: true,
            loudness: Some(-14.0),
            preserve_pitch: true,
            mute_above_speed: 2.0,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicTrack {
    pub id: Id,
    /// A file, or `builtin:<name>` for the generated beds in `takeo-media`.
    pub path: String,
    pub span: Span,
    /// Position in the file where playback starts.
    pub offset: Us,
    pub volume: f32,
    pub looped: bool,
    pub fade_in: Us,
    pub fade_out: Us,
    /// How many dB the music drops while someone speaks (0 = no ducking).
    pub duck_db: f32,
    pub origin: Origin,
}
impl Default for MusicTrack {
    fn default() -> Self {
        Self {
            id: new_id("music"),
            path: String::new(),
            span: Span::default(),
            offset: 0,
            volume: 0.22,
            looped: true,
            fade_in: 800 * MS,
            fade_out: 1500 * MS,
            duck_db: 12.0,
            origin: Origin::Manual,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub id: Id,
    pub title: String,
    /// A point (`start`) in take or timeline time; `end` is ignored.
    pub at: Span,
    #[serde(default)]
    pub origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportSettings {
    pub format: ExportFormat,
    /// Shorter side in pixels: 720, 1080, 1440, 2160.
    pub resolution: u32,
    pub fps: u32,
    pub quality: Quality,
    pub burn_captions: bool,
    /// Writes `.srt` and `.vtt` next to the video.
    pub sidecar_captions: bool,
}
impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            format: ExportFormat::Mp4H264,
            resolution: 1080,
            fps: 60,
            quality: Quality::High,
            burn_captions: true,
            sidecar_captions: false,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    #[default]
    Mp4H264,
    Mp4Hevc,
    Gif,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Draft,
    Standard,
    #[default]
    High,
    Max,
}

impl Project {
    /// Output size in pixels for a shorter side of `short`, always even (H.264 4:2:0 needs it).
    pub fn output_size(&self, short: u32) -> (u32, u32) {
        let aspect = match self.canvas.aspect {
            Aspect::Wide => 16.0 / 9.0,
            Aspect::Vertical => 9.0 / 16.0,
            Aspect::Square => 1.0,
            Aspect::Portrait => 4.0 / 5.0,
            Aspect::Classic => 4.0 / 3.0,
            Aspect::Source => self
                .takes
                .first()
                .map(|t| (t.width as f64 * t.crop.w as f64) / (t.height as f64 * t.crop.h as f64).max(1.0))
                .filter(|a| a.is_finite() && *a > 0.0)
                .unwrap_or(16.0 / 9.0)
                .clamp(0.25, 4.0),
        };
        let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
        let s = short as f64;
        if aspect >= 1.0 {
            (even(s * aspect), even(s))
        } else {
            (even(s), even(s / aspect))
        }
    }
}
