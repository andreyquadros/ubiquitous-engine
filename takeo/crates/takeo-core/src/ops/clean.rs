//! Cleans the values of the document: the same rules serve an edit that arrives (`strict`, which refuses what
//! makes no sense) and a file being repaired (`lenient`, which fixes what it can and writes down what it did).

use super::OpError;
use crate::geom::{Color, Rect, Vec2};
use crate::icons;
use crate::ink::InkStroke;
use crate::model::*;
use crate::motion::{Key, MotionLayer, MotionScene, MotionShape};
use crate::time::{Us, MS, SEC};

pub(super) type R = Result<(), OpError>;

/// Longest recording or video accepted. It also keeps every sum of times far from overflowing.
pub const MAX_TIME: Us = 7 * 24 * 3600 * SEC;
pub const MAX_CLIPS: usize = 2_000;
/// Cuts, and also speed changes, of one clip.
pub const MAX_CUTS: usize = 20_000;
pub const MAX_ZOOMS: usize = 2_000;
pub const MAX_OVERLAYS: usize = 2_000;
pub const MAX_CAMERA_SPANS: usize = 2_000;
pub const MAX_MUSIC: usize = 64;
pub const MAX_CHAPTERS: usize = 500;
/// Layers of a motion scene.
pub const MAX_LAYERS: usize = 64;
/// Keys of one animated property.
pub const MAX_KEYS: usize = 256;
pub const MAX_WORDS: usize = 200_000;
pub const MAX_CUES: usize = 50_000;
pub const MAX_TRANSLATIONS: usize = 50;
pub const MAX_FACES: usize = 50_000;
pub const MIN_CARD: Us = 200 * MS;
pub const MAX_CARD: Us = 300 * SEC;
/// Highest linear gain (+12 dB).
pub const MAX_VOLUME: f32 = 4.0;

const MAX_POINTS: usize = 256;
const MAX_STROKES: usize = 5_000;
/// Over all the strokes of a drawing; a hand drawing without a pause takes half an hour to get there.
const MAX_INK_POINTS: usize = 200_000;
const MAX_TAGS: usize = 50;
const MAX_FADE: Us = 60 * SEC;
/// Smallest side of an element, so that it can still be seen and grabbed.
const MIN_SIDE: f32 = 0.002;
const MIN_CROP: f32 = 0.05;

/// Characters that show nothing but change what is around them: controls, bidirectional overrides (which can
/// make a caption read differently from what is stored) and invisible marks. Joiners stay: emoji and some
/// scripts need them.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{61C}' | '\u{180E}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
}

/// Text safe to draw and store. Spaces at the ends are kept, otherwise a field bound to the document would eat
/// the space between two words while the person types.
pub fn clean_text(s: &str, max_chars: usize, max_lines: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max_chars * 4));
    let (mut chars, mut lines) = (0, 1);
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        let c = match c {
            '\r' if it.peek() == Some(&'\n') => continue,
            '\r' | '\u{B}' | '\u{C}' | '\u{85}' | '\u{2028}' | '\u{2029}' => '\n',
            '\t' => ' ',
            c => c,
        };
        let c = match c {
            '\n' if max_lines <= 1 => ' ',
            '\n' if lines == max_lines => break,
            '\n' => {
                lines += 1;
                '\n'
            }
            c if is_hidden(c) => continue,
            c => c,
        };
        if chars == max_chars {
            // Half an emoji sequence would leave a joiner hanging.
            let end = out
                .trim_end_matches(|c: char| c == '\u{200D}' || c.is_whitespace())
                .len();
            out.truncate(end);
            break;
        }
        out.push(c);
        chars += 1;
    }
    out
}
/// One line without spaces around it: names, words, tags.
pub fn clean_line(s: &str, max_chars: usize) -> String {
    clean_text(s.trim(), max_chars, 1).trim().to_string()
}
fn clean_lang(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| if c == '_' { '-' } else { c })
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(35)
        .collect()
}
pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && clean_line(id, 64) == id
}
fn invalid(what: impl Into<String>) -> OpError {
    OpError::Invalid(what.into())
}
/// Too long, empty or with control characters: no file has such a name.
fn check_path(p: &str) -> R {
    if p.trim().is_empty() {
        Err(invalid("falta o arquivo"))
    } else if p.len() > 4096 || p.chars().any(char::is_control) {
        Err(invalid("caminho de arquivo"))
    } else {
        Ok(())
    }
}

pub(super) struct Cleaner {
    strict: bool,
    /// Ids and durations of the takes.
    takes: Vec<(Id, Us)>,
    /// What is being cleaned, for the notes.
    pub what: String,
    /// What a lenient pass changed.
    pub notes: Vec<String>,
}

impl Cleaner {
    pub fn strict(p: &Project) -> Self {
        Self {
            strict: true,
            ..Self::lenient(p)
        }
    }
    pub fn lenient(p: &Project) -> Self {
        Self {
            strict: false,
            takes: p
                .takes
                .iter()
                .map(|t| (t.id.clone(), t.duration.clamp(0, MAX_TIME)))
                .collect(),
            what: String::new(),
            notes: vec![],
        }
    }
    pub fn note(&mut self, msg: impl std::fmt::Display) {
        if !self.strict {
            self.notes.push(match self.what.is_empty() {
                true => msg.to_string(),
                false => format!("{}: {msg}", self.what),
            });
        }
    }
    pub fn take_duration(&self, id: &str) -> Result<Us, OpError> {
        self.takes
            .iter()
            .find(|t| t.0 == id)
            .map(|t| t.1)
            .ok_or_else(|| OpError::NotFound(format!("gravação {}", clean_line(id, 64))))
    }

    // --- numbers, text, lists

    /// `or` replaces what is not a number when repairing.
    fn num(&mut self, v: &mut f64, lo: f64, hi: f64, or: f64, label: &str) -> R {
        if !v.is_finite() && self.strict {
            return Err(invalid(format!("{label} não é um número")));
        }
        let n = if v.is_nan() { or } else { v.clamp(lo, hi) };
        if n != *v {
            *v = n;
            self.note(format!("{label} fora do intervalo"));
        }
        Ok(())
    }
    fn num32(&mut self, v: &mut f32, lo: f32, hi: f32, or: f32, label: &str) -> R {
        let mut d = *v as f64;
        self.num(&mut d, lo as f64, hi as f64, or as f64, label)?;
        *v = d as f32;
        Ok(())
    }
    fn unit(&mut self, v: &mut f32, or: f32, label: &str) -> R {
        self.num32(v, 0.0, 1.0, or, label)
    }
    fn vec2(&mut self, v: &mut Vec2, lo: f32, hi: f32, or: f32, label: &str) -> R {
        self.num32(&mut v.x, lo, hi, or, label)?;
        self.num32(&mut v.y, lo, hi, or, label)
    }
    fn int<T: Ord + Copy>(&mut self, v: &mut T, lo: T, hi: T, label: &str) {
        let n = (*v).clamp(lo, hi);
        if n != *v {
            *v = n;
            self.note(format!("{label} fora do intervalo"));
        }
    }
    pub fn volume(&mut self, v: &mut f32) -> R {
        self.num32(v, 0.0, MAX_VOLUME, 1.0, "volume")
    }
    pub fn speed(&mut self, v: &mut f64) -> R {
        // Slower than the minimum is a clamp; zero or backwards is a mistake.
        if self.strict && *v <= 0.0 {
            return Err(invalid("a velocidade precisa ser maior que zero"));
        }
        self.num(v, Clip::MIN_SPEED, Clip::MAX_SPEED, 1.0, "velocidade")
    }
    fn color(&mut self, c: &mut Color) -> R {
        for v in [&mut c.r, &mut c.g, &mut c.b, &mut c.a] {
            self.unit(v, 1.0, "cor")?;
        }
        Ok(())
    }
    fn color_opt(&mut self, c: &mut Option<Color>) -> R {
        c.as_mut().map_or(Ok(()), |c| self.color(c))
    }
    fn set(&mut self, s: &mut String, n: String, label: &str) {
        if n != *s {
            *s = n;
            self.note(format!("{label} com caracteres inválidos ou longo demais"));
        }
    }
    fn text(&mut self, s: &mut String, max: usize, lines: usize, label: &str) {
        let n = clean_text(s, max, lines);
        self.set(s, n, label);
    }
    pub fn limit<T>(&mut self, v: &mut Vec<T>, max: usize, label: &str) -> R {
        if v.len() > max {
            if self.strict {
                return Err(invalid(format!("{label} demais (o limite é {max})")));
            }
            v.truncate(max);
            self.note(format!("{label} demais"));
        }
        Ok(())
    }
    /// Cleans each item. The first bad one stops a strict pass; a lenient pass drops it and goes on.
    pub fn each<T>(&mut self, v: &mut Vec<T>, mut f: impl FnMut(&mut Self, &mut T) -> R) -> R {
        let mut first = None;
        v.retain_mut(|x| match f(self, x) {
            Ok(()) => true,
            Err(e) => {
                self.note(format!("removido ({e})"));
                first.get_or_insert(e);
                false
            }
        });
        match first {
            Some(e) if self.strict => Err(e),
            _ => Ok(()),
        }
    }
    pub fn sort_by_time<T>(&mut self, v: &mut [T], key: impl Fn(&T) -> (Us, Us), label: &str) {
        if !v.is_sorted_by_key(&key) {
            v.sort_by_key(&key);
            self.note(format!("{label} fora de ordem"));
        }
    }

    // --- geometry

    fn finite_rect(&mut self, r: &mut Rect) -> R {
        self.num32(&mut r.x, -1e6, 1e6, 0.0, "posição")?;
        self.num32(&mut r.y, -1e6, 1e6, 0.0, "posição")?;
        self.num32(&mut r.w, -1e6, 1e6, 1.0, "tamanho")?;
        self.num32(&mut r.h, -1e6, 1e6, 1.0, "tamanho")
    }
    /// A box that can be dragged: one that sticks out is pushed back in, keeping its size.
    fn boxed(&mut self, r: &mut Rect) -> R {
        self.finite_rect(r)?;
        if r.w <= 0.0 || r.h <= 0.0 {
            return Err(invalid("retângulo vazio"));
        }
        let old = *r;
        r.w = r.w.clamp(MIN_SIDE, 1.0);
        r.h = r.h.clamp(MIN_SIDE, 1.0);
        r.x = r.x.clamp(0.0, 1.0 - r.w);
        r.y = r.y.clamp(0.0, 1.0 - r.h);
        if *r != old {
            self.note("retângulo fora do quadro");
        }
        Ok(())
    }
    /// An area of the picture (a blur, a crop): what sticks out is cut off. Pushing it back would uncover or
    /// hide something else.
    fn area(&mut self, r: &mut Rect, min: f32) -> R {
        self.finite_rect(r)?;
        let old = *r;
        for (at, len) in [(&mut r.x, &mut r.w), (&mut r.y, &mut r.h)] {
            if *len <= 0.0 {
                return Err(invalid("retângulo vazio"));
            }
            if *at < 0.0 {
                *len += *at;
                *at = 0.0;
            }
            if *at >= 1.0 || *len <= 0.0 {
                return Err(invalid("retângulo fora do quadro"));
            }
            // The tolerances keep rounding from changing the value again on a second pass.
            if *at + *len > 1.0 + 1e-6 {
                *len = 1.0 - *at;
            }
            if *len < min * 0.999 {
                *len = min;
                *at = at.min(1.0 - min);
            }
        }
        if *r != old {
            self.note("área fora do quadro");
        }
        Ok(())
    }
    pub fn crop(&mut self, r: &mut Rect) -> R {
        match self.area(r, MIN_CROP) {
            Err(_) if !self.strict => {
                *r = Rect::UNIT;
                self.note("recorte inválido");
                Ok(())
            }
            x => x,
        }
    }

    // --- spans

    pub fn span(&mut self, s: &mut Span) -> R {
        match &s.anchor {
            Anchor::Timeline => {
                self.int(&mut s.start, 0, MAX_TIME, "tempo");
                self.int(&mut s.end, 0, MAX_TIME, "tempo");
            }
            Anchor::Take { take } => {
                let d = self.take_duration(take)?;
                self.int(&mut s.start, 0, d, "tempo");
                self.int(&mut s.end, 0, d, "tempo");
            }
            Anchor::TakePoint { take } => {
                let d = self.take_duration(take)?;
                if s.start >= d {
                    return Err(invalid("instante depois do fim da gravação"));
                }
                // The end is not an instant of the take: moving the start must not change how long it lasts.
                let mut len = s.end.saturating_sub(s.start);
                self.int(&mut len, 0, MAX_TIME, "duração");
                self.int(&mut s.start, 0, d, "tempo");
                s.end = s.start + len;
            }
        }
        if s.end <= s.start {
            return Err(invalid("intervalo vazio"));
        }
        Ok(())
    }
    fn point(&mut self, s: &mut Span) -> R {
        match &s.anchor {
            Anchor::Timeline => self.int(&mut s.start, 0, MAX_TIME, "tempo"),
            Anchor::Take { take } | Anchor::TakePoint { take } => {
                let d = self.take_duration(take)?;
                if s.start >= d {
                    return Err(invalid("instante depois do fim da gravação"));
                }
                self.int(&mut s.start, 0, d, "tempo");
            }
        }
        self.int(&mut s.end, s.start, 2 * MAX_TIME, "tempo");
        Ok(())
    }

    // --- elements

    pub fn zoom(&mut self, z: &mut Zoom) -> R {
        self.span(&mut z.span)?;
        self.num32(&mut z.scale, 1.0, 6.0, 1.8, "escala")?;
        self.vec2(&mut z.tilt, -45.0, 45.0, 0.0, "inclinação")?;
        self.int(&mut z.ease_in, 0, 10 * SEC, "entrada");
        self.int(&mut z.ease_out, 0, 10 * SEC, "saída");
        if let ZoomFocus::Fixed { at } = &mut z.focus {
            self.vec2(at, 0.0, 1.0, 0.5, "foco")?;
        }
        Ok(())
    }
    pub fn full_span(&mut self, s: &mut FullSpan) -> R {
        self.span(&mut s.span)
    }
    fn ink(&mut self, strokes: &mut Vec<InkStroke>) -> R {
        self.limit(strokes, MAX_STROKES, "traços")?;
        let mut left = MAX_INK_POINTS;
        for s in strokes.iter_mut() {
            self.color(&mut s.color)?;
            self.num32(&mut s.width, 0.0005, 0.2, 0.006, "espessura")?;
            self.limit(&mut s.points, left, "pontos do desenho")?;
            left -= s.points.len();
            for p in &mut s.points {
                self.num32(&mut p.x, -1.0, 2.0, 0.5, "posição")?;
                self.num32(&mut p.y, -1.0, 2.0, 0.5, "posição")?;
                self.int(&mut p.t, 0, MAX_TIME, "tempo do desenho");
            }
            if let Some(e) = &mut s.erased {
                self.int(e, 0, MAX_TIME, "tempo do desenho");
            }
            self.sort_by_time(&mut s.points, |p| (p.t, 0), "pontos do desenho");
        }
        let n = strokes.len();
        strokes.retain(|s| !s.points.is_empty());
        if strokes.is_empty() {
            return Err(invalid("desenho vazio"));
        }
        if strokes.len() != n {
            self.note("traços vazios");
        }
        Ok(())
    }
    pub fn camera_span(&mut self, c: &mut CameraSpan) -> R {
        self.span(&mut c.span)?;
        self.layout(&mut c.layout)
    }
    pub fn music(&mut self, m: &mut MusicTrack) -> R {
        check_path(&m.path)?;
        self.span(&mut m.span)?;
        self.int(&mut m.offset, 0, MAX_TIME, "início no arquivo");
        self.num32(&mut m.volume, 0.0, MAX_VOLUME, 0.22, "volume")?;
        self.int(&mut m.fade_in, 0, MAX_FADE, "entrada");
        self.int(&mut m.fade_out, 0, MAX_FADE, "saída");
        self.num32(&mut m.duck_db, 0.0, 60.0, 12.0, "redução na fala")
    }
    pub fn chapter(&mut self, c: &mut Chapter) -> R {
        self.text(&mut c.title, 120, 1, "título");
        if c.title.trim().is_empty() {
            return Err(invalid("capítulo sem título"));
        }
        self.point(&mut c.at)
    }
    pub fn overlay(&mut self, o: &mut Overlay) -> R {
        self.span(&mut o.span)?;
        self.unit(&mut o.opacity, 1.0, "opacidade")?;
        self.int(&mut o.enter.duration, 0, 10 * SEC, "entrada");
        self.int(&mut o.exit.duration, 0, 10 * SEC, "saída");
        match &mut o.kind {
            OverlayKind::Text { rect, text, style } => {
                self.boxed(rect)?;
                self.text(text, 2_000, 20, "texto");
                self.num32(&mut style.size, 0.01, 0.5, 0.06, "tamanho do texto")?;
                self.int(&mut style.weight, 100, 900, "peso do texto");
                self.color_opt(&mut style.color)?;
                self.color_opt(&mut style.background)
            }
            OverlayKind::LowerThird { title, subtitle, .. } => {
                self.text(title, 120, 2, "título");
                self.text(subtitle, 200, 2, "subtítulo");
                Ok(())
            }
            OverlayKind::Callout { at, label_at, text } => {
                self.text(text, 300, 4, "texto");
                self.vec2(at, 0.0, 1.0, 0.5, "posição")?;
                self.vec2(label_at, 0.0, 1.0, 0.5, "posição")
            }
            OverlayKind::Arrow {
                from,
                to,
                color,
                width,
            } => {
                self.vec2(from, 0.0, 1.0, 0.5, "posição")?;
                self.vec2(to, 0.0, 1.0, 0.5, "posição")?;
                self.color_opt(color)?;
                self.stroke(width)
            }
            OverlayKind::Outline {
                rect, color, width, ..
            } => {
                self.area(rect, MIN_SIDE)?;
                self.color_opt(color)?;
                self.stroke(width)
            }
            OverlayKind::Spotlight { rect, dim } => {
                self.area(rect, MIN_SIDE)?;
                self.unit(dim, 0.6, "escurecimento")
            }
            OverlayKind::Redact { rect, .. } => self.area(rect, MIN_SIDE),
            OverlayKind::Image { rect, path, radius } => {
                check_path(path)?;
                self.boxed(rect)?;
                self.num32(radius, 0.0, 0.5, 0.0, "cantos")
            }
            OverlayKind::Step { at, number } => {
                self.int(number, 0, 999, "número");
                self.vec2(at, 0.0, 1.0, 0.5, "posição")
            }
            OverlayKind::ProgressBar { color, .. } => self.color_opt(color),
            OverlayKind::Board { .. } => Ok(()),
            OverlayKind::Ink { strokes } => self.ink(strokes),
            OverlayKind::Motion { rect, scene } => {
                self.boxed(rect)?;
                self.scene(scene)
            }
            OverlayKind::Highlight(h) => self.highlight(h),
        }
    }
    fn highlight(&mut self, h: &mut Highlight) -> R {
        self.text(&mut h.kicker, 60, 1, "chapéu");
        self.text(&mut h.text, 300, 8, "texto");
        self.text(&mut h.detail, 160, 2, "detalhe");
        // One that does not exist is only not drawn: it is no reason to lose the words.
        if !h.icon.is_empty() && icons::strokes(&h.icon).is_none() {
            h.icon.clear();
            self.note("ícone desconhecido");
        }
        if let Some(at) = &mut h.at {
            self.vec2(at, 0.0, 1.0, 0.5, "posição")?;
        }
        self.num32(&mut h.size, 0.4, 2.5, 1.0, "tamanho")?;
        self.limit(&mut h.beats, 300, "tempos das palavras")?;
        for b in &mut h.beats {
            self.int(b, -MAX_TIME, MAX_TIME, "tempo da palavra");
        }
        self.color_opt(&mut h.color)
    }
    fn stroke(&mut self, w: &mut f32) -> R {
        self.num32(w, 0.0005, 0.1, 0.006, "espessura")
    }
    fn scene(&mut self, s: &mut MotionScene) -> R {
        self.limit(&mut s.layers, MAX_LAYERS, "camadas")?;
        self.each(&mut s.layers, Self::layer)
    }
    fn layer(&mut self, l: &mut MotionLayer) -> R {
        self.color_opt(&mut l.color)?;
        // Positions far outside are how a layer flies in.
        self.keys(&mut l.position, |c, v| c.vec2(v, -10.0, 10.0, 0.5, "posição"))?;
        self.keys(&mut l.scale, |c, v| c.num32(v, 0.0, 50.0, 1.0, "escala"))?;
        self.keys(&mut l.rotation, |c, v| c.num32(v, -36e3, 36e3, 0.0, "rotação"))?;
        self.keys(&mut l.opacity, |c, v| c.unit(v, 1.0, "opacidade"))?;
        self.keys(&mut l.draw, |c, v| c.unit(v, 1.0, "traçado"))?;
        match &mut l.shape {
            MotionShape::Rect { size, radius, stroke } => {
                self.vec2(size, 0.0, 10.0, 0.2, "tamanho")?;
                self.unit(radius, 0.0, "cantos")?;
                self.unit(stroke, 0.0, "espessura")
            }
            MotionShape::Ellipse { size, stroke } => {
                self.vec2(size, 0.0, 10.0, 0.2, "tamanho")?;
                self.unit(stroke, 0.0, "espessura")
            }
            MotionShape::Line { points, width, .. } => {
                self.limit(points, MAX_POINTS, "pontos")?;
                if points.len() < 2 {
                    return Err(invalid("linha com menos de dois pontos"));
                }
                for p in points {
                    self.vec2(p, -10.0, 10.0, 0.0, "ponto")?;
                }
                self.num32(width, 0.0005, 0.5, 0.01, "espessura")
            }
            MotionShape::Text {
                text, size, weight, ..
            } => {
                self.text(text, 500, 8, "texto");
                self.int(weight, 100, 900, "peso do texto");
                self.num32(size, 0.01, 2.0, 0.2, "tamanho do texto")
            }
            MotionShape::Counter {
                from,
                to,
                prefix,
                suffix,
                decimals,
                size,
            } => {
                self.num(from, -1e12, 1e12, 0.0, "número")?;
                self.num(to, -1e12, 1e12, 0.0, "número")?;
                self.text(prefix, 40, 1, "prefixo");
                self.text(suffix, 40, 1, "sufixo");
                self.int(decimals, 0, 6, "casas decimais");
                self.num32(size, 0.01, 2.0, 0.2, "tamanho do texto")
            }
        }
    }
    fn keys<T>(&mut self, v: &mut Vec<Key<T>>, f: impl Fn(&mut Self, &mut T) -> R) -> R {
        self.limit(v, MAX_KEYS, "quadros-chave")?;
        for k in v.iter_mut() {
            self.num32(&mut k.t, 0.0, 1.0, 0.0, "instante do quadro-chave")?;
            f(self, &mut k.v)?;
        }
        if !v.is_sorted_by(|a, b| a.t <= b.t) {
            v.sort_by(|a, b| a.t.total_cmp(&b.t));
            self.note("quadros-chave fora de ordem");
        }
        Ok(())
    }

    // --- cards and text

    pub fn card(&mut self, c: &mut Card) -> R {
        self.text(&mut c.title, 200, 4, "título");
        self.text(&mut c.subtitle, 300, 4, "subtítulo");
        self.text(&mut c.kicker, 100, 1, "chapéu");
        if let Some(b) = &mut c.background {
            if let Err(e) = self.background(b) {
                if self.strict {
                    return Err(e);
                }
                c.background = None;
                self.note(e);
            }
        }
        Ok(())
    }
    pub fn transition(&mut self, t: &mut Transition) {
        self.int(&mut t.duration, 50 * MS, 5 * SEC, "duração da transição");
    }
    pub fn word_text(&mut self, s: &mut String) -> R {
        let n = clean_line(s, 100);
        self.set(s, n, "palavra");
        if s.is_empty() {
            return Err(invalid("palavra vazia"));
        }
        Ok(())
    }
    /// Recognisers give words with no length and a few microseconds past the end; those are fixed instead of
    /// costing the whole transcript. What lies entirely outside the recording goes away.
    pub fn transcript(&mut self, t: &mut Transcript, duration: Us) -> R {
        let lang = clean_lang(&t.lang);
        self.set(&mut t.lang, lang, "idioma");
        self.limit(&mut t.words, MAX_WORDS, "palavras")?;
        let (n, last) = (t.words.len(), duration - MS);
        t.words
            .retain(|w| last >= 0 && w.start <= last && !clean_line(&w.text, 100).is_empty());
        if t.words.len() != n {
            self.note("palavras vazias ou depois do fim da gravação");
        }
        for w in &mut t.words {
            self.word_text(&mut w.text)?;
            self.unit(&mut w.confidence, 1.0, "confiança")?;
            self.int(&mut w.start, 0, last, "tempo da palavra");
            self.int(&mut w.end, w.start + MS, duration, "tempo da palavra");
        }
        self.sort_by_time(&mut t.words, |w| (w.start, w.end), "palavras");
        Ok(())
    }
    pub fn translation(&mut self, t: &mut Translation, duration: Us) -> R {
        let lang = clean_lang(&t.lang);
        self.set(&mut t.lang, lang, "idioma");
        if t.lang.is_empty() {
            return Err(invalid("tradução sem idioma"));
        }
        self.limit(&mut t.cues, MAX_CUES, "legendas")?;
        for c in &mut t.cues {
            self.text(&mut c.text, 500, 4, "legenda");
            self.int(&mut c.start, 0, duration, "tempo da legenda");
            self.int(&mut c.end, 0, duration, "tempo da legenda");
        }
        let n = t.cues.len();
        t.cues.retain(|c| c.end > c.start && !c.text.trim().is_empty());
        if t.cues.len() != n {
            self.note("legendas vazias");
        }
        self.sort_by_time(&mut t.cues, |c| (c.start, c.end), "legendas");
        Ok(())
    }
    pub fn meta(&mut self, m: &mut Metadata) -> R {
        self.text(&mut m.title, 200, 1, "título");
        self.text(&mut m.description, 5_000, 300, "descrição");
        let mut tags: Vec<String> = vec![];
        for t in &m.tags {
            let t = clean_line(t, 100);
            let t = t
                .trim_start_matches(|c: char| c == '#' || c.is_whitespace())
                .to_string();
            let known = |o: &String| o.to_lowercase() == t.to_lowercase();
            if !t.is_empty() && tags.len() < MAX_TAGS && !tags.iter().any(known) {
                tags.push(t);
            }
        }
        if tags != m.tags {
            m.tags = tags;
            self.note("etiquetas repetidas ou inválidas");
        }
        Ok(())
    }
    pub fn name(&mut self, s: &mut String) -> R {
        self.text(s, 120, 1, "nome");
        if s.trim().is_empty() {
            if self.strict {
                return Err(invalid("nome vazio"));
            }
            *s = "Sem título".into();
            self.note("nome vazio");
        }
        Ok(())
    }

    // --- style

    fn background(&mut self, b: &mut Background) -> R {
        match b {
            Background::Solid { color } => self.color(color),
            Background::Gradient { from, to, angle } => {
                self.color(from)?;
                self.color(to)?;
                self.num32(angle, -360.0, 360.0, 0.0, "ângulo")
            }
            Background::Mesh { colors, speed } => {
                if colors.is_empty() {
                    return Err(invalid("fundo sem cores"));
                }
                self.limit(colors, 8, "cores")?;
                for c in colors {
                    self.color(c)?;
                }
                self.num32(speed, 0.0, 10.0, 1.0, "velocidade do fundo")
            }
            Background::Image { path, blur, dim } => {
                check_path(path)?;
                self.num32(blur, 0.0, 200.0, 0.0, "desfoque")?;
                self.unit(dim, 0.0, "escurecimento")
            }
            Background::BlurredScreen { blur, dim } => {
                self.num32(blur, 0.0, 200.0, 0.5, "desfoque")?;
                self.unit(dim, 0.3, "escurecimento")
            }
        }
    }
    pub fn canvas(&mut self, c: &mut Canvas) -> R {
        if let Err(e) = self.background(&mut c.background) {
            if self.strict {
                return Err(e);
            }
            c.background = Background::default();
            self.note(e);
        }
        self.num32(&mut c.padding, 0.0, 0.4, 0.07, "margem")?;
        self.num32(&mut c.radius, 0.0, 0.5, 0.022, "cantos")?;
        self.unit(&mut c.shadow, 0.55, "sombra")
    }
    fn layout(&mut self, l: &mut CameraLayout) -> R {
        match l {
            CameraLayout::Free { at } => self.vec2(at, 0.0, 1.0, 0.5, "posição da câmera"),
            _ => Ok(()),
        }
    }
    pub fn camera(&mut self, c: &mut CameraStyle) -> R {
        self.layout(&mut c.layout)?;
        self.num32(&mut c.size, 0.05, 1.0, 0.24, "tamanho da câmera")?;
        self.num32(&mut c.margin, 0.0, 0.5, 0.035, "margem da câmera")?;
        self.unit(&mut c.shadow, 0.5, "sombra da câmera")?;
        self.num32(&mut c.border, 0.0, 0.1, 0.0, "borda da câmera")?;
        if let Some(k) = &mut c.corners {
            self.unit(k, 0.4, "cantos da câmera")?;
        }
        self.num32(&mut c.zoom, 1.0, 4.0, 1.0, "aproximação da câmera")?;
        self.color(&mut c.shadow_color)?;
        self.color_opt(&mut c.border_color_to)?;
        self.color(&mut c.border_color)
    }
    /// The faces found in a camera's picture. They come from a computation, so what is wrong just goes.
    pub fn faces(&mut self, v: &mut Vec<FaceAt>) {
        let n = v.len();
        v.retain(|f| {
            let r = f.at;
            let numbers = [r.x, r.y, r.w, r.h]
                .iter()
                .all(|n| n.is_finite() && (-0.5..=1.5).contains(n));
            numbers && r.w > 0.0 && r.h > 0.0 && (-MAX_TIME..=MAX_TIME).contains(&f.t)
        });
        v.sort_by_key(|f| f.t);
        v.truncate(MAX_FACES);
        if v.len() != n {
            self.note("rosto na câmera");
        }
    }
    pub fn cursor(&mut self, c: &mut CursorStyle) -> R {
        self.num32(&mut c.size, 0.2, 8.0, 1.6, "tamanho do cursor")?;
        self.unit(&mut c.smoothing, 0.55, "suavização")?;
        self.unit(&mut c.sway, 0.35, "balanço")?;
        self.unit(&mut c.motion_blur, 0.5, "rastro")?;
        self.unit(&mut c.click_sound, 0.0, "som do clique")?;
        self.int(&mut c.hide_after, 0, 3600 * SEC, "tempo para esconder o cursor");
        self.color_opt(&mut c.click_color)
    }
    pub fn key_style(&mut self, k: &mut KeyStyle) -> R {
        self.num32(&mut k.size, 0.25, 4.0, 1.0, "tamanho das teclas")
    }
    pub fn captions(&mut self, c: &mut CaptionStyle) -> R {
        self.num32(&mut c.size, 0.01, 0.3, 0.042, "tamanho da legenda")?;
        self.unit(&mut c.background, 0.6, "fundo da legenda")?;
        self.int(&mut c.max_lines, 1, 6, "linhas da legenda");
        self.color(&mut c.color)?;
        self.color_opt(&mut c.highlight)?;
        let lang = c.lang.as_deref().map(clean_lang).filter(|l| !l.is_empty());
        if lang != c.lang {
            c.lang = lang;
            self.note("idioma da legenda");
        }
        Ok(())
    }
    pub fn audio(&mut self, a: &mut AudioSettings) -> R {
        self.num32(&mut a.mic_volume, 0.0, MAX_VOLUME, 1.0, "volume do microfone")?;
        self.num32(&mut a.system_volume, 0.0, MAX_VOLUME, 0.7, "volume do sistema")?;
        self.num(
            &mut a.mute_above_speed,
            1.0,
            Clip::MAX_SPEED,
            2.0,
            "limite para silenciar",
        )?;
        a.loudness
            .as_mut()
            .map_or(Ok(()), |l| self.num32(l, -40.0, -5.0, -14.0, "volume final"))
    }
    pub fn brand(&mut self, b: &mut BrandKit) -> R {
        self.text(&mut b.name, 100, 1, "nome da marca");
        for c in [&mut b.primary, &mut b.secondary, &mut b.text] {
            self.color(c)?;
        }
        if let Some(Err(e)) = b.logo.as_deref().map(check_path) {
            if self.strict && b.logo.as_deref() != Some("") {
                return Err(e);
            }
            b.logo = None;
            self.note(e);
        }
        Ok(())
    }
    pub fn export(&mut self, e: &mut ExportSettings) {
        self.int(&mut e.resolution, 144, 2160, "resolução");
        self.int(&mut e.fps, 5, 120, "quadros por segundo");
    }
}
