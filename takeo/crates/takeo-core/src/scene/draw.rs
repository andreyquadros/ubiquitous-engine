use crate::geom::{Color, Rect, Vec2};
use crate::model::{Align, CursorSkin, FontFamily, Id};
use crate::telemetry::CursorShape;
use crate::time::Us;

/// All coordinates are pixels of a `width` x `height` canvas, origin at the top left.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Back to front.
    pub layers: Vec<Draw>,
    /// The panels of the highlights, which find their own place, for whoever moves them.
    pub panels: Vec<Panel>,
}
/// Where the panel of a highlight is.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub id: Id,
    pub rect: Rect,
    /// [`Highlight::size`](crate::model::Highlight::size) with which it looks like this wherever it is taken: it may
    /// have been made smaller to have a place.
    pub size: f32,
}

/// A video frame the renderer needs. `t` is time inside the *file* (offsets already applied), so the media
/// layer can ask its decoder for it directly.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VideoRef {
    /// Path as written in the project.
    pub path: String,
    pub t: Us,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Draw {
    Shape(Shape),
    Mesh(Mesh),
    Video(Video),
    Image(Image),
    Text(TextBlock),
    Line(Line),
    Cursor(Cursor),
    /// Blurs or pixelates what is already drawn below, inside `rect`.
    Backdrop(Backdrop),
    /// Darkens everything drawn so far outside `rect`.
    Spotlight(Spotlight),
    Group(Group),
}

/// Rounded rectangle; an ellipse when `ellipse`.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: f32,
    pub ellipse: bool,
    pub fill: Paint,
    /// Drawn inside the edge.
    pub stroke: Option<(f32, Color)>,
    pub shadow: Option<Shadow>,
    /// Degrees, around the centre.
    pub rotation: f32,
    pub opacity: f32,
}
impl Default for Shape {
    fn default() -> Self {
        Self {
            rect: Rect::default(),
            radius: 0.0,
            ellipse: false,
            fill: Paint::Solid(Color::WHITE),
            stroke: None,
            shadow: None,
            rotation: 0.0,
            opacity: 1.0,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    Solid(Color),
    /// `angle` in degrees: 0 = left to right, 90 = top to bottom.
    Linear {
        from: Color,
        to: Color,
        angle: f32,
    },
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub offset: Vec2,
    /// Gaussian sigma in pixels.
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}
/// Full-canvas animated gradient of 2 to 4 colours. `phase` is in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    pub colors: Vec<Color>,
    pub phase: f32,
    pub opacity: f32,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    pub source: VideoRef,
    pub rect: Rect,
    /// Part of the frame shown, 0..1.
    pub uv: Rect,
    pub radius: f32,
    /// `[top-left, top-right, bottom-right, bottom-left]` override of `radius`, for a video under a title bar.
    pub corners: Option<[f32; 4]>,
    pub mirror: bool,
    /// Gaussian sigma in canvas pixels (blurred backgrounds).
    pub blur: f32,
    /// Multiplies the colour, 1 = untouched.
    pub brightness: f32,
    pub shadow: Option<Shadow>,
    pub stroke: Option<(f32, Color)>,
    pub opacity: f32,
}
impl Video {
    pub fn new(source: VideoRef, rect: Rect) -> Self {
        Self {
            source,
            rect,
            uv: Rect::UNIT,
            radius: 0.0,
            corners: None,
            mirror: false,
            blur: 0.0,
            brightness: 1.0,
            shadow: None,
            stroke: None,
            opacity: 1.0,
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub path: String,
    pub rect: Rect,
    pub radius: f32,
    /// Fills `rect` cropping the excess; otherwise fits inside it.
    pub cover: bool,
    pub blur: f32,
    pub rotation: f32,
    pub opacity: f32,
}

/// Text laid out inside `rect` and wrapped at its width.
#[derive(Debug, Clone, PartialEq)]
pub struct TextBlock {
    pub rect: Rect,
    pub spans: Vec<TextSpan>,
    pub font: FontFamily,
    /// Pixels.
    pub size: f32,
    pub line_height: f32,
    pub align: Align,
    pub valign: VAlign,
    /// Box fitted to the laid-out text (not to `rect`).
    pub background: Option<TextBox>,
    pub shadow: Option<Shadow>,
    /// Outline of the glyphs, `(pixels, colour)`.
    pub outline: Option<(f32, Color)>,
    /// Digits of the same width, for a number that changes: nothing beside it moves.
    pub tabular: bool,
    pub rotation: f32,
    /// Scale around the centre of the laid-out text.
    pub scale: f32,
    pub opacity: f32,
}
impl Default for TextBlock {
    fn default() -> Self {
        Self {
            rect: Rect::default(),
            spans: vec![],
            font: FontFamily::Inter,
            size: 32.0,
            line_height: 1.25,
            align: Align::Center,
            valign: VAlign::Middle,
            background: None,
            shadow: None,
            outline: None,
            tabular: false,
            rotation: 0.0,
            scale: 1.0,
            opacity: 1.0,
        }
    }
}
/// Styling and animating a span never moves the others: the layout only depends on text, font, weight and size.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSpan {
    /// Spaces and line breaks are explicit.
    pub text: String,
    pub color: Color,
    pub weight: u16,
    /// Pill behind the span: `(colour, padding px, radius px)`.
    pub pill: Option<(Color, f32, f32)>,
    pub opacity: f32,
    pub offset: Vec2,
    pub scale: f32,
}
impl TextSpan {
    pub fn new(text: impl Into<String>, color: Color, weight: u16) -> Self {
        Self {
            text: text.into(),
            color,
            weight,
            pill: None,
            opacity: 1.0,
            offset: Vec2::ZERO,
            scale: 1.0,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextBox {
    pub color: Color,
    pub pad: Vec2,
    pub radius: f32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

/// Polyline with round caps and joins.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub points: Vec<Vec2>,
    pub width: f32,
    pub color: Color,
    /// Arrow head at the last visible point.
    pub arrow: bool,
    /// Fraction of the length that is drawn, 0..1.
    pub draw: f32,
    pub shadow: Option<Shadow>,
    pub opacity: f32,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cursor {
    pub shape: CursorShape,
    pub skin: CursorSkin,
    /// Where the hot spot goes.
    pub at: Vec2,
    /// Height of the arrow in pixels.
    pub size: f32,
    pub rotation: f32,
    /// Displacement during one frame's exposure, for motion blur.
    pub velocity: Vec2,
    pub opacity: f32,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Backdrop {
    pub rect: Rect,
    pub radius: f32,
    pub mode: BackdropMode,
    pub opacity: f32,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackdropMode {
    /// Gaussian sigma in pixels.
    Blur(f32),
    /// Block size in pixels.
    Pixelate(f32),
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spotlight {
    pub rect: Rect,
    pub radius: f32,
    /// 0..1
    pub dim: f32,
    pub feather: f32,
}
/// Draws `layers` on a transparent canvas of the same size, then puts it on the frame with an effect.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub layers: Vec<Draw>,
    pub opacity: f32,
    /// Nothing is drawn outside this rounded rectangle `(rect, radius)`.
    pub clip: Option<(Rect, f32)>,
    /// Degrees around the vertical (x) and horizontal (y) axes through the canvas centre.
    pub tilt: Vec2,
    pub offset: Vec2,
    /// Around the canvas centre.
    pub scale: f32,
    pub blur: MotionBlur,
}
impl Default for Group {
    fn default() -> Self {
        Self {
            layers: vec![],
            opacity: 1.0,
            clip: None,
            tilt: Vec2::ZERO,
            offset: Vec2::ZERO,
            scale: 1.0,
            blur: MotionBlur::default(),
        }
    }
}
/// Movement of the group during one exposure.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MotionBlur {
    pub pan: Vec2,
    /// Relative growth, e.g. 0.03 = 3 %.
    pub zoom: f32,
    pub center: Vec2,
}

impl Frame {
    /// Every video frame the picture needs, without repetition.
    pub fn videos(&self) -> Vec<VideoRef> {
        fn walk(l: &[Draw], out: &mut Vec<VideoRef>) {
            for d in l {
                match d {
                    Draw::Video(v) if !out.contains(&v.source) => out.push(v.source.clone()),
                    Draw::Group(g) => walk(&g.layers, out),
                    _ => {}
                }
            }
        }
        let mut out = vec![];
        walk(&self.layers, &mut out);
        out
    }
}
