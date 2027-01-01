//! Text layout and glyph rasterisation. One engine per process: scanning the system's fonts is slow, and the
//! preview, the export and `measure` must agree on every line break.

use cosmic_text::fontdb::{self, Database, Source as FontSource};
use cosmic_text::{Attrs, Buffer, Fallback, Family, FontSystem, Hinting, Metrics, PlatformFallback, Shaping};
use cosmic_text::{FeatureTag, FontFeatures, Weight, Wrap};
use parking_lot::{Mutex, MutexGuard};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use swash::scale::{image::Content, Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Cap, Join, Stroke, Vector};
use takeo_core::geom::Rect;
use takeo_core::model::{Align, FontFamily};
use takeo_core::scene::{TextBlock, VAlign};
use unicode_segmentation::UnicodeSegmentation;

static ENGINE: LazyLock<Mutex<Engine>> = LazyLock::new(|| Mutex::new(Engine::new()));

pub(crate) fn engine() -> MutexGuard<'static, Engine> {
    ENGINE.lock()
}

/// Where the text of `block` ends up inside its rectangle, in canvas pixels: as wide as its longest line and as
/// tall as its lines. The padding of the background, the scale and the rotation are not included.
pub fn measure(block: &TextBlock) -> Rect {
    let Some(layout) = engine().layout(block) else {
        return Rect::new(block.rect.x, block.rect.y, 0.0, 0.0);
    };
    layout.place(block)
}

/// Lines of a block. Positions are relative to the left edge of its rectangle and to the top of its first line.
pub(crate) struct Layout {
    pub glyphs: Vec<Glyph>,
    /// Piece of a span on one line: what its pill covers and what it scales around.
    pub pieces: Vec<Piece>,
    pub bounds: Rect,
}
#[derive(Clone, Copy)]
pub(crate) struct Glyph {
    pub font: fontdb::ID,
    pub weight: Weight,
    pub id: u16,
    /// Origin on the baseline.
    pub x: f32,
    pub y: f32,
    pub piece: usize,
}
#[derive(Clone, Copy)]
pub(crate) struct Piece {
    pub span: usize,
    pub rect: Rect,
}

impl Layout {
    /// `bounds` moved to the canvas.
    pub fn place(&self, block: &TextBlock) -> Rect {
        let free = block.rect.h - self.bounds.h;
        let dy = match block.valign {
            VAlign::Top => 0.0,
            VAlign::Middle => free / 2.0,
            VAlign::Bottom => free,
        };
        Rect::new(
            block.rect.x + self.bounds.x,
            block.rect.y + dy,
            self.bounds.w,
            self.bounds.h,
        )
    }
}

#[derive(PartialEq, Eq, Hash)]
struct LayoutKey {
    font: FontFamily,
    align: u8,
    tabular: bool,
    /// Width, size and line height.
    metrics: [u32; 3],
    spans: Vec<(String, u16)>,
}

/// Identifies one rasterised glyph. Lengths are in sixteenths of a pixel, positions in quarters.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct GlyphKey {
    pub font: fontdb::ID,
    pub weight: Weight,
    pub id: u16,
    pub size: u32,
    pub frac: (u8, u8),
    /// Width of the outline around the edge, 0 for the glyph itself.
    pub stroke: u32,
}
pub(crate) struct Raster {
    pub width: u32,
    pub height: u32,
    /// From the origin to the top left corner, y down.
    pub left: i32,
    pub top: i32,
    pub pixels: Pixels,
}
pub(crate) enum Pixels {
    Mask(Vec<u8>),
    /// Premultiplied, for emoji.
    Color(Vec<u8>),
}

pub(crate) struct Engine {
    fonts: FontSystem,
    /// Reading every installed font takes up to a second, so it waits for a character the embedded ones lack.
    system_fonts: bool,
    /// Ascent and descent of the embedded families, in ems.
    metrics: HashMap<FontFamily, (f32, f32)>,
    scale: ScaleContext,
    cache: HashMap<LayoutKey, (Arc<Layout>, u64)>,
    clock: u64,
}

/// Emoji fonts go first: general fonts have monochrome versions of some emoji.
struct EmojiFirst(&'static [&'static str]);
impl Fallback for EmojiFirst {
    fn common_fallback(&self) -> &[&'static str] {
        self.0
    }
    fn forbidden_fallback(&self) -> &[&'static str] {
        PlatformFallback.forbidden_fallback()
    }
    fn script_fallback(&self, script: unicode_script::Script, locale: &str) -> &[&'static str] {
        PlatformFallback.script_fallback(script, locale)
    }
}
const EMOJI: [&str; 3] = ["Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji"];
static FALLBACK: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut v = EMOJI.to_vec();
    v.extend(PlatformFallback.common_fallback());
    v
});

fn new_system(locale: String, db: Database) -> FontSystem {
    FontSystem::new_with_locale_and_db_and_fallback(locale, db, EmojiFirst(FALLBACK.as_slice()))
}

/// The embedded families get names of their own: the machine may have another version of the same font, and the
/// text would then break differently there.
fn family_name(f: FontFamily) -> &'static str {
    match f {
        FontFamily::Inter => "Takeo Inter",
        FontFamily::Sora => "Takeo Sora",
        FontFamily::JetbrainsMono => "Takeo JetBrains Mono",
    }
}

/// Follows a character that also exists as plain text to ask for its emoji, as in a red heart.
const EMOJI_STYLE: char = '\u{FE0F}';

/// Runs of `text`, and whether each must come from the emoji font even though the text font has the character.
fn split_emoji(text: &str) -> Vec<(&str, bool)> {
    if !text.contains(EMOJI_STYLE) {
        return vec![(text, false)];
    }
    let mut runs: Vec<(usize, bool)> = vec![];
    for (at, cluster) in text.grapheme_indices(true) {
        let emoji = cluster.contains(EMOJI_STYLE);
        if runs.last().is_none_or(|r| r.1 != emoji) {
            runs.push((at, emoji));
        }
    }
    let ends = runs.iter().skip(1).map(|r| r.0).chain([text.len()]);
    let cut = runs.iter().zip(ends);
    cut.filter_map(|(r, end)| Some((text.get(r.0..end)?, r.1)))
        .collect()
}

/// Extra space between letters, in ems. Inter is spaced for small interface text and looks loose in titles and
/// captions. It does not depend on the size, or the lines of a video exported in 4K would break in other places.
fn tracking(font: FontFamily) -> f32 {
    match font {
        FontFamily::Inter => -0.015,
        _ => 0.0,
    }
}

impl Engine {
    fn new() -> Self {
        let mut db = Database::new();
        let files: [(FontFamily, &'static [u8]); 3] = [
            (FontFamily::Inter, include_bytes!("../fonts/Inter.ttf")),
            (FontFamily::Sora, include_bytes!("../fonts/Sora.ttf")),
            (
                FontFamily::JetbrainsMono,
                include_bytes!("../fonts/JetBrainsMono.ttf"),
            ),
        ];
        let mut ids = vec![];
        for (family, data) in files {
            for id in db.load_font_source(FontSource::Binary(Arc::new(data))) {
                if let Some(mut face) = db.face(id).cloned() {
                    db.remove_face(id);
                    for name in &mut face.families {
                        name.0 = family_name(family).into();
                    }
                    ids.push((family, db.push_face_info(face)));
                }
            }
        }
        let locale = sys_locale::get_locale().unwrap_or_else(|| "pt-BR".into());
        let mut fonts = new_system(locale, db);
        let metrics = ids.into_iter().filter_map(|(family, id)| {
            let font = fonts.get_font(id, Weight::NORMAL)?;
            let (m, em) = (font.metrics(), f32::from(font.metrics().units_per_em).max(1.0));
            Some((family, (m.ascent / em, -m.descent / em)))
        });
        let metrics = metrics.collect();
        Self {
            fonts,
            metrics,
            system_fonts: false,
            scale: ScaleContext::new(),
            cache: HashMap::new(),
            clock: 0,
        }
    }

    fn load_system_fonts(&mut self) {
        let start = std::time::Instant::now();
        let empty = new_system(String::new(), Database::new());
        let (locale, mut db) = std::mem::replace(&mut self.fonts, empty).into_locale_and_db();
        db.load_system_fonts();
        tracing::debug!(faces = db.len(), elapsed = ?start.elapsed(), "fontes do sistema carregadas");
        self.fonts = new_system(locale, db);
        self.system_fonts = true;
    }

    fn emoji_family(&self) -> Option<&'static str> {
        let db = self.fonts.db();
        let installed = |name: &str| db.faces().any(|f| f.families.iter().any(|x| x.0 == name));
        EMOJI.into_iter().find(|name| installed(name))
    }

    /// `None` when there is nothing to draw.
    pub fn layout(&mut self, b: &TextBlock) -> Option<Arc<Layout>> {
        let usable = |v: f32| v.is_finite() && v > 0.0;
        if !usable(b.size) || !usable(b.line_height) || !b.rect.w.is_finite() || !b.rect.h.is_finite() {
            return None;
        }
        if b.spans.iter().all(|s| s.text.is_empty()) {
            return None;
        }
        let key = LayoutKey {
            font: b.font,
            align: b.align as u8,
            tabular: b.tabular,
            metrics: [b.rect.w, b.size, b.line_height].map(f32::to_bits),
            spans: b.spans.iter().map(|s| (s.text.clone(), s.weight)).collect(),
        };
        self.clock += 1;
        if let Some((layout, used)) = self.cache.get_mut(&key) {
            *used = self.clock;
            return Some(layout.clone());
        }
        let mut layout = self.shape(b);
        let wants_emoji = b.spans.iter().any(|s| s.text.contains(EMOJI_STYLE));
        if !self.system_fonts && (wants_emoji || layout.glyphs.iter().any(|g| g.id == 0)) {
            self.load_system_fonts();
            layout = self.shape(b);
        }
        if self.cache.len() >= 512 {
            let old = self.clock.saturating_sub(256);
            self.cache.retain(|_, (_, used)| *used > old);
        }
        let layout = Arc::new(layout);
        self.cache.insert(key, (layout.clone(), self.clock));
        Some(layout)
    }

    fn shape(&mut self, b: &TextBlock) -> Layout {
        let (ascent, descent) = self.metrics.get(&b.font).copied().unwrap_or((0.95, 0.25));
        let line = b.size * b.line_height;
        let mut base = Attrs::new()
            .family(Family::Name(family_name(b.font)))
            .letter_spacing(tracking(b.font));
        if b.tabular {
            // Of the whole block: the engine looks at the first letter of a word to know how to write all of it.
            let mut features = FontFeatures::new();
            features.enable(FeatureTag::new(b"tnum"));
            base = base.font_features(features);
        }
        let mut buffer = Buffer::new_empty(Metrics::new(b.size, line));
        buffer.set_hinting(Hinting::Disabled);
        buffer.set_wrap(Wrap::WordOrGlyph);
        // Half a pixel of slack: a rectangle that is exactly as wide as the measured text must not break it.
        buffer.set_size((b.rect.w > 0.0).then_some(b.rect.w + 0.5), None);
        let emoji = self.emoji_family();
        let mut spans = vec![];
        for (i, s) in b.spans.iter().enumerate() {
            // Outside this range the shaper and the rasteriser clamp differently.
            let weight = Weight(s.weight.clamp(100, 900));
            let plain = base.clone().weight(weight).metadata(i);
            for (text, is_emoji) in split_emoji(&s.text) {
                let attrs = match &emoji {
                    Some(name) if is_emoji => Attrs::new().family(Family::Name(name)).metadata(i),
                    _ => plain.clone(),
                };
                spans.push((text, attrs));
            }
        }
        buffer.set_rich_text(spans, &base, Shaping::Advanced, Some(cosmic_text::Align::Left));
        buffer.shape_until_scroll(&mut self.fonts, false);

        let mut out = Layout {
            glyphs: vec![],
            pieces: vec![],
            bounds: Rect::default(),
        };
        let (mut left, mut right) = (f32::MAX, f32::MIN);
        let mut lines = 0;
        for run in buffer.layout_runs() {
            let top = lines as f32 * line;
            lines += 1;
            // The baseline comes from the embedded font, so an emoji does not push its line down.
            let baseline = top + (line + (ascent - descent) * b.size) / 2.0;
            let blank = |g: &cosmic_text::LayoutGlyph| {
                run.text
                    .get(g.start..g.end)
                    .is_none_or(|t| t.chars().all(char::is_whitespace))
            };
            // Alignment ignores the space where the line was broken, but not an indentation.
            let ink = run.glyphs.iter().filter(|g| !blank(g));
            let (mut x0, x1) = ink.fold((f32::MAX, f32::MIN), |(a, z), g| (a.min(g.x), z.max(g.x + g.w)));
            if x0 > x1 {
                continue;
            }
            if !run.rtl {
                x0 = 0.0;
            }
            let free = b.rect.w.max(0.0) - (x1 - x0);
            let dx = match b.align {
                Align::Left => 0.0,
                Align::Center => free / 2.0,
                Align::Right => free,
            } - x0;
            left = left.min(x0 + dx);
            right = right.max(x1 + dx);

            let first = out.pieces.len();
            let half = (ascent + descent) * b.size / 2.0;
            for g in run.glyphs {
                if blank(g) {
                    continue;
                }
                let span = g.metadata.min(b.spans.len().saturating_sub(1));
                let (a, z) = (g.x + dx, g.x + g.w + dx);
                let known = out.pieces[first..].iter().position(|p| p.span == span);
                let piece = match known {
                    Some(i) => {
                        let r = &mut out.pieces[first + i].rect;
                        let end = r.right().max(z);
                        r.x = r.x.min(a);
                        r.w = end - r.x;
                        first + i
                    }
                    None => {
                        let rect = Rect::new(a, top + line / 2.0 - half, z - a, 2.0 * half);
                        out.pieces.push(Piece { span, rect });
                        out.pieces.len() - 1
                    }
                };
                out.glyphs.push(Glyph {
                    font: g.font_id,
                    weight: g.font_weight,
                    id: g.glyph_id,
                    x: g.x + g.x_offset * g.font_size + dx,
                    y: baseline + g.y - g.y_offset * g.font_size,
                    piece,
                });
            }
        }
        if left <= right {
            out.bounds = Rect::new(left, 0.0, right - left, lines as f32 * line);
        }
        out
    }

    /// `None` for glyphs without ink.
    pub fn raster(&mut self, key: &GlyphKey) -> Option<Raster> {
        let font = self.fonts.get_font(key.font, key.weight)?;
        let font = font.as_swash();
        let mut scaler = self.scale.builder(font).size(key.size as f32 / 16.0).hint(false);
        if font
            .variations()
            .find_by_tag(swash::tag_from_bytes(b"wght"))
            .is_some()
        {
            scaler = scaler.variations([("wght", f32::from(key.weight.0))]);
        }
        let mut scaler = scaler.build();
        let sources = [
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Outline,
        ];
        let stroked = key.stroke > 0;
        let mut render = Render::new(if stroked { &sources[2..] } else { &sources });
        // zeno's y axis points up.
        render.offset(Vector::new(
            f32::from(key.frac.0) / 4.0,
            -f32::from(key.frac.1) / 4.0,
        ));
        if stroked {
            let mut stroke = Stroke::new(key.stroke as f32 / 8.0);
            stroke.join(Join::Round).cap(Cap::Round);
            render.style(stroke);
        }
        let image = render.render(&mut scaler, key.id)?;
        let p = image.placement;
        if p.width == 0 || p.height == 0 {
            return None;
        }
        let area = p.width as usize * p.height as usize;
        let pixels = match image.content {
            Content::Mask if image.data.len() >= area => Pixels::Mask(image.data),
            Content::Color if image.data.len() >= area * 4 => {
                let mut data = image.data;
                for px in data.chunks_exact_mut(4) {
                    let a = u32::from(px[3]);
                    for c in &mut px[..3] {
                        *c = ((u32::from(*c) * a + 127) / 255) as u8;
                    }
                }
                Pixels::Color(data)
            }
            _ => return None,
        };
        Some(Raster {
            width: p.width,
            height: p.height,
            left: p.left,
            top: -p.top,
            pixels,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use takeo_core::geom::Color;
    use takeo_core::scene::TextSpan;

    fn block(text: &str, w: f32) -> TextBlock {
        TextBlock {
            rect: Rect::new(100.0, 50.0, w, 300.0),
            spans: vec![TextSpan::new(text, Color::WHITE, 500)],
            size: 40.0,
            ..Default::default()
        }
    }

    #[test]
    fn measures_hug_the_text_and_follow_the_alignment() {
        let mut b = block("Olá", 600.0);
        let r = measure(&b);
        assert!(r.w > 50.0 && r.w < 90.0, "{r:?}");
        assert!((r.h - 50.0).abs() < 1e-3, "one line of 40 px x 1.25: {r:?}");
        assert!(
            (r.center().x - 400.0).abs() < 0.1 && (r.center().y - 200.0).abs() < 0.1,
            "{r:?}"
        );
        b.align = Align::Left;
        b.valign = VAlign::Top;
        let r = measure(&b);
        assert_eq!((r.x, r.y), (100.0, 50.0));
        b.align = Align::Right;
        b.valign = VAlign::Bottom;
        let r = measure(&b);
        assert!(
            (r.right() - 700.0).abs() < 0.01 && (r.bottom() - 350.0).abs() < 0.01,
            "{r:?}"
        );
    }

    #[test]
    fn wraps_words_breaks_long_ones_and_keeps_explicit_breaks() {
        let lines = |t: &str, w| (measure(&block(t, w)).h / 50.0).round() as i32;
        assert_eq!(lines("um dois três quatro", 2000.0), 1);
        assert_eq!(lines("um dois três quatro", 260.0), 2);
        assert_eq!(lines("um\n\ntrês", 2000.0), 3);
        let r = measure(&block("Anticonstitucionalissimamente", 200.0));
        assert!(r.w <= 200.5 && r.h >= 150.0, "{r:?}");
        // The measured width is always enough for the same text.
        let r = measure(&block("um dois três quatro", 2000.0));
        assert_eq!(lines("um dois três quatro", r.w), 1);
    }

    #[test]
    fn weight_changes_the_shape_not_only_the_name() {
        let mut b = block("minimo", 2000.0);
        let light = measure(&b).w;
        b.spans[0].weight = 900;
        assert!(
            measure(&b).w > light * 1.05,
            "a variable font must really get wider"
        );
    }

    #[test]
    fn splitting_a_text_into_spans_does_not_move_it() {
        let whole = measure(&block("Grave a tela", 2000.0));
        let mut b = block("", 2000.0);
        b.spans = ["Grave", " a ", "tela"]
            .map(|t| TextSpan::new(t, Color::WHITE, 500))
            .into();
        b.spans[1].scale = 3.0;
        b.spans[2].offset.x = 50.0;
        assert!((measure(&b).w - whole.w).abs() < 0.6);
    }

    #[test]
    fn only_emoji_clusters_leave_the_text_font() {
        let runs = split_emoji("a ❤️👩‍❤️‍👨 ❤ b");
        assert_eq!(runs, [("a ", false), ("❤️👩‍❤️‍👨", true), (" ❤ b", false)]);
        assert_eq!(split_emoji("ação"), [("ação", false)]);
        assert_eq!(split_emoji("\u{FE0F}"), [("\u{FE0F}", true)]);
    }

    #[test]
    fn line_breaks_do_not_depend_on_the_resolution() {
        let a = block("Uma legenda que precisa de algumas linhas para caber", 210.0);
        let mut b = a.clone();
        (b.rect.w, b.size) = (a.rect.w * 4.0, a.size * 4.0);
        let (a, b) = (measure(&a), measure(&b));
        assert!(
            (a.h * 4.0 - b.h).abs() < 0.1 && (a.w * 4.0 - b.w).abs() < 1.0,
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn hostile_blocks_are_empty_not_fatal() {
        for (size, lh, w) in [
            (f32::NAN, 1.2, 10.0),
            (0.0, 1.2, 10.0),
            (20.0, -1.0, 10.0),
            (20.0, 1.0, f32::INFINITY),
        ] {
            let b = TextBlock {
                size,
                line_height: lh,
                ..block("x", w)
            };
            assert_eq!(measure(&b).w, 0.0);
        }
        assert_eq!(measure(&block("   \n ", 100.0)).w, 0.0);
        assert!(measure(&block("x", -5.0)).w > 0.0, "no width means no wrapping");
    }
}
