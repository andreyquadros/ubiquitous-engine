//! Text measurement without a font engine. The advances are the real ones of the embedded families, rounded up,
//! so a line that fits here fits in the renderer; what is decided here (line breaks, size) is then written in
//! the `TextBlock` explicitly.

use super::draw::{TextBlock, TextSpan, VAlign};
use crate::geom::{Color, Rect};
use crate::model::{Align, FontFamily};

/// Advances of U+0020..=U+007E in hundredths of an em, at weights 400 and 800.
#[rustfmt::skip]
const INTER: [[u8; 95]; 2] = [
    [29,29,47,64,65,99,65,30,37,37,51,67,29,46,29,37,64,41,61,62,65,60,63,57,62,63,29,31,67,67,67,52,97,69,66,74,73,61,60,75,75,27,58,68,57,91,76,77,64,77,65,65,65,75,69,99,69,68,63,37,37,37,48,46,33,57,62,58,62,59,38,62,60,25,25,55,25,88,60,60,62,62,38,53,33,60,57,82,55,57,56,43,34,43,67],
    [22,36,59,66,67,103,69,36,39,39,59,69,36,48,36,40,70,45,64,66,69,64,67,59,67,67,36,36,69,69,69,58,104,77,67,75,73,61,59,76,75,29,59,74,57,95,77,78,66,79,67,67,68,73,77,106,77,76,68,39,40,39,50,49,39,59,64,60,64,61,41,64,64,29,29,60,29,93,64,62,64,64,42,58,39,64,62,87,60,62,59,49,39,49,69],
];
#[rustfmt::skip]
const SORA: [[u8; 95]; 2] = [
    [23,30,43,70,66,85,69,27,38,38,57,59,27,51,27,35,75,42,62,62,65,63,66,58,64,66,27,27,59,59,59,56,113,76,68,80,80,60,56,84,81,32,64,68,55,92,85,87,64,87,70,69,60,79,71,105,70,66,66,38,35,38,58,58,30,58,69,61,69,62,38,68,64,31,32,58,29,97,64,68,69,69,41,54,43,63,56,85,56,55,49,38,38,38,50],
    [21,33,52,74,65,91,75,27,40,40,58,60,28,51,28,43,77,43,64,64,69,66,70,62,68,70,28,28,60,59,60,57,113,79,70,81,78,60,56,84,80,34,65,78,57,99,89,87,68,87,74,66,63,78,75,108,73,66,65,40,43,40,64,60,30,60,71,62,71,63,39,69,66,35,35,67,33,99,66,69,71,71,43,57,44,65,61,95,62,58,51,40,38,40,56],
];
/// Every glyph of the monospaced family.
pub const MONO: f32 = 0.6;
/// Rounding and hinting of the renderer.
const SAFETY: f32 = 1.02;

fn base_letter(c: char) -> Option<char> {
    Some(match c {
        'à'..='å' => 'a',
        'À'..='Å' => 'A',
        'ç' => 'c',
        'Ç' => 'C',
        'è'..='ë' => 'e',
        'È'..='Ë' => 'E',
        // The accent is wider than the letter.
        'ì'..='ï' | 'Ì'..='Ï' => 'f',
        'ñ' => 'n',
        'Ñ' => 'N',
        'ò'..='ö' | 'ø' => 'o',
        'Ò'..='Ö' | 'Ø' => 'O',
        'ù'..='ü' => 'u',
        'Ù'..='Ü' => 'U',
        'ý' | 'ÿ' => 'y',
        'Ý' => 'Y',
        '‘' | '’' | '·' | '\u{a0}' | '\u{202f}' => '.',
        '“' | '”' | '«' | '»' | '–' | '•' => '=',
        'ª' | 'º' | '°' => 't',
        _ => return None,
    })
}

/// Advance of one character in ems, never less than the real one for Latin text.
pub fn advance(c: char, font: FontFamily, weight: u16) -> f32 {
    let mono = font == FontFamily::JetbrainsMono;
    let c = match c {
        '\n' | '\r' | '\u{300}'..='\u{36f}' | '\u{200b}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}' => {
            return 0.0
        }
        c if (' '..='~').contains(&c) => c,
        c => match base_letter(c) {
            Some(b) => b,
            // Hangul, CJK and full-width forms fill the em; emoji go over it.
            None => {
                return match c as u32 {
                    0x1F000.. => 1.35,
                    0x1100..=0x11FF | 0x2E80..=0xFFEF => 1.05,
                    0x100..=0x24F if mono => MONO,
                    _ => 1.12,
                }
            }
        },
    };
    if mono {
        return MONO;
    }
    let table = if font == FontFamily::Inter { &INTER } else { &SORA };
    let i = (c as usize - 32).min(94);
    let k = ((weight as f32 - 400.0) / 400.0).clamp(0.0, 1.0);
    let (a, b) = (table[0][i] as f32, table[1][i] as f32);
    (a + (b - a) * k) / 100.0
}

/// Width of a single line at `size` pixels.
pub fn width(s: &str, font: FontFamily, weight: u16, size: f32) -> f32 {
    s.chars().map(|c| advance(c, font, weight)).sum::<f32>() * size * SAFETY
}

#[derive(Debug, Clone, Copy)]
pub struct Type {
    pub font: FontFamily,
    pub weight: u16,
    pub size: f32,
    pub line_height: f32,
    /// See [`TextBlock::tabular`].
    pub tabular: bool,
}
impl Type {
    pub fn new(font: FontFamily, weight: u16, size: f32) -> Self {
        Self {
            font,
            weight,
            size,
            line_height: 1.25,
            tabular: false,
        }
    }
    pub fn lh(self, line_height: f32) -> Self {
        Self { line_height, ..self }
    }
    pub fn tabular(self) -> Self {
        Self {
            tabular: true,
            ..self
        }
    }
    fn advance(&self, c: char) -> f32 {
        let as_a_digit = c.is_ascii_digit() || matches!(c, '+' | '−' | '=' | '×');
        match (self.font, c) {
            (FontFamily::Inter, _) if self.tabular && (as_a_digit || "-*<>~±".contains(c)) => 0.65,
            (FontFamily::Inter, '(' | ')' | '[' | ']' | '{' | '}') if self.tabular => 0.4,
            (FontFamily::Inter, '.' | ',' | ':' | ';') if self.tabular => 0.27,
            (FontFamily::Sora, _) if self.tabular && (as_a_digit || "$£¥€".contains(c)) => 0.68,
            _ => advance(c, self.font, self.weight),
        }
    }
    fn ems(&self, s: &str) -> f32 {
        s.chars().map(|c| self.advance(c)).sum::<f32>() * SAFETY
    }
    pub fn width(&self, s: &str) -> f32 {
        self.ems(s) * self.size
    }
}

/// Text already broken into lines at a size that fits.
#[derive(Debug, Clone)]
pub struct Fitted<'a> {
    pub ty: Type,
    pub lines: Vec<Vec<&'a str>>,
    pub w: f32,
    pub h: f32,
    /// Width to give to the block, so the renderer never adds a break of its own.
    pub room: f32,
}

/// Nothing longer is ever readable on a frame, and it keeps a hostile document from costing seconds.
const MAX_WORDS: usize = 400;

/// Wraps `text` in `max_w` and shrinks it until it fits `max_h` and `max_lines`; what still does not fit at 35 %
/// of the size is cut with an ellipsis. Lines are balanced, so a title never leaves one word alone.
pub fn fit<'a>(text: &'a str, ty: Type, max_w: f32, max_h: f32, max_lines: usize) -> Fitted<'a> {
    let (max_w, max_h, max_lines) = (max_w.max(1.0), max_h.max(1.0), max_lines.max(1));
    let space = ty.ems(" ");
    // (word, width in ems, starts a paragraph)
    let mut words: Vec<(&str, f32, bool)> = vec![];
    for para in text.split('\n') {
        // A no-break space is white space to `split_whitespace`, and here it must not be.
        let glued = |c: char| c.is_whitespace() && c != '\u{a0}' && c != '\u{202f}';
        for (i, w) in para.split(glued).filter(|w| !w.is_empty()).enumerate() {
            if words.len() < MAX_WORDS {
                words.push((w, ty.ems(w), i == 0 && !words.is_empty()));
            }
        }
    }
    let wrap = |room: f32| -> (Vec<usize>, f32) {
        let (mut starts, mut widest, mut line) = (vec![], 0.0f32, 0.0f32);
        for (i, &(_, w, hard)) in words.iter().enumerate() {
            if i == 0 || hard || line + space + w > room {
                starts.push(i);
                line = w;
            } else {
                line += space + w;
            }
            widest = widest.max(line);
        }
        (starts, widest)
    };
    let mut size = ty.size.max(0.01);
    let floor = size * 0.35;
    let (mut starts, mut widest) = wrap(max_w / size);
    let fits = |starts: &[usize], widest: f32, size: f32| {
        starts.len() <= max_lines
            && starts.len() as f32 * size * ty.line_height <= max_h * 1.001
            && widest * size <= max_w * 1.001
    };
    while !fits(&starts, widest, size) && size > floor {
        size *= 0.94;
        (starts, widest) = wrap(max_w / size);
    }
    // An ellipsis can shorten a text, not a word: that one goes on shrinking.
    let longest = words.iter().map(|w| w.1).fold(0.0, f32::max);
    if longest * size > max_w {
        size = max_w / longest;
        (starts, widest) = wrap(max_w / size * 1.0001);
    }
    if starts.len() > 1 && starts.len() <= max_lines {
        let (mut lo, mut hi) = (widest * 0.4, widest);
        for _ in 0..7 {
            let mid = (lo + hi) / 2.0;
            let (s, w) = wrap(mid);
            if s.len() == starts.len() && w <= widest {
                (hi, starts, widest) = (mid, s, w);
            } else {
                lo = mid;
            }
        }
    }
    let rows = max_lines.min(((max_h / (size * ty.line_height)) + 0.01).max(1.0) as usize);
    let cut = starts.len() > rows;
    starts.truncate(rows);
    let mut lines: Vec<Vec<&str>> = starts
        .iter()
        .enumerate()
        .map(|(i, &a)| {
            let b = starts.get(i + 1).copied().unwrap_or(words.len());
            words[a..b].iter().map(|w| w.0).collect()
        })
        .collect();
    if cut {
        // The last line took everything that was left: keep what fits next to the ellipsis.
        if let Some(last) = lines.last_mut() {
            let (mut n, mut line) = (0, 0.0);
            for w in last.iter() {
                line += ty.ems(w) + space;
                if line + 1.1 > max_w / size && n > 0 {
                    break;
                }
                n += 1;
            }
            last.truncate(n);
            last.push("…");
        }
        let across = |l: &Vec<&str>| {
            l.iter().map(|w| ty.ems(w)).sum::<f32>() + space * l.len().saturating_sub(1) as f32
        };
        widest = lines.iter().map(across).fold(0.0, f32::max);
        // After a word that takes all the room there is none for the ellipsis.
        size = size.min(max_w / widest.max(0.01));
    }
    let ty = Type { size, ..ty };
    Fitted {
        w: (widest * size).min(max_w),
        h: lines.len() as f32 * size * ty.line_height,
        room: max_w.max(widest * size) * 1.04,
        ty,
        lines,
    }
}

impl Fitted<'_> {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
    pub fn words(&self) -> usize {
        self.lines.iter().map(Vec::len).sum()
    }
    /// One span per word, with the separators apart, so that a word can move or carry a pill on its own.
    /// `f` receives the index of the word and its plain span.
    pub fn spans(&self, color: Color, mut f: impl FnMut(usize, &mut TextSpan)) -> Vec<TextSpan> {
        let mut out = Vec::with_capacity(self.words() * 2);
        let mut n = 0;
        for (l, line) in self.lines.iter().enumerate() {
            for (i, w) in line.iter().enumerate() {
                if n > 0 {
                    let sep = if i == 0 && l > 0 { "\n" } else { " " };
                    out.push(TextSpan::new(sep, Color::CLEAR, self.ty.weight));
                }
                let mut s = TextSpan::new(*w, color, self.ty.weight);
                f(n, &mut s);
                out.push(s);
                n += 1;
            }
        }
        out
    }
    pub fn plain(&self, color: Color) -> Vec<TextSpan> {
        let text: Vec<String> = self.lines.iter().map(|l| l.join(" ")).collect();
        vec![TextSpan::new(text.join("\n"), color, self.ty.weight)]
    }
    /// A block whose text starts at `x` (left), ends there (right) or is centred on it.
    pub fn block(&self, x: f32, y: f32, align: Align, spans: Vec<TextSpan>) -> TextBlock {
        let left = match align {
            Align::Left => x,
            Align::Center => x - self.room / 2.0,
            Align::Right => x - self.room,
        };
        TextBlock {
            rect: Rect::new(left, y, self.room, self.h),
            spans,
            font: self.ty.font,
            size: self.ty.size,
            line_height: self.ty.line_height,
            tabular: self.ty.tabular,
            align,
            valign: VAlign::Middle,
            ..TextBlock::default()
        }
    }
}

/// `text` written up to `k` (0..1) with the rest present but transparent: nothing moves while it is typed.
pub fn typed(text: &str, k: f32, color: Color, weight: u16) -> Vec<TextSpan> {
    let n = text.chars().count();
    let shown = (n as f32 * k.clamp(0.0, 1.0)).round() as usize;
    let at = text.char_indices().nth(shown).map_or(text.len(), |c| c.0);
    let mut v = vec![];
    if at > 0 {
        v.push(TextSpan::new(&text[..at], color, weight));
    }
    if at < text.len() {
        v.push(TextSpan {
            opacity: 0.0,
            ..TextSpan::new(&text[at..], color, weight)
        });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ty(size: f32) -> Type {
        Type::new(FontFamily::Inter, 700, size)
    }
    #[test]
    fn long_text_shrinks_and_wraps_inside_the_box() {
        let t = "Como gravar uma demonstração completa do produto em cinco minutos sem editar nada";
        let f = fit(t, ty(100.0), 600.0, 260.0, 3);
        assert!(
            f.lines.len() <= 3 && f.w <= 600.0 && f.h <= 261.0 && f.ty.size < 100.0,
            "{f:?}"
        );
        assert_eq!(f.words(), t.split(' ').count());
        for l in &f.lines {
            assert!(f.ty.width(&l.join(" ")) <= 600.5);
        }
    }
    #[test]
    fn a_title_never_leaves_a_word_alone() {
        let f = fit("Um título de duas linhas bonito", ty(100.0), 1500.0, 1000.0, 3);
        assert_eq!(f.lines.len(), 2);
        assert!(f.lines[1].len() >= 2, "{:?}", f.lines);
    }
    #[test]
    fn what_cannot_fit_is_cut_with_an_ellipsis_and_hostile_text_is_cheap() {
        let t = "palavra ".repeat(200_000);
        let f = fit(&t, ty(50.0), 300.0, 120.0, 2);
        assert!(f.lines.len() <= 2 && f.lines.last().unwrap().last() == Some(&"…"));
        // What is written is as wide as it says, for a box around it.
        for (t, room) in [
            (
                "um dois três quatro cinco seis sete oito nove dez onze doze",
                330.0,
            ),
            ("Inconstitucionalissimamente falando de tudo que há", 250.0),
        ] {
            let f = fit(t, ty(50.0), room, 60.0, 1);
            let wide = f.ty.width(&f.lines[0].join(" "));
            assert_eq!(f.lines[0].last(), Some(&"…"));
            assert!((f.w - wide).abs() < 0.5 && wide <= room + 0.5, "{f:?} {wide}");
        }
        assert!(fit("", ty(50.0), 300.0, 100.0, 2).is_empty());
        assert!(fit("a\n\n\nb", ty(50.0), 300.0, 1000.0, 9).lines.len() == 2);
        let _ = fit("x", ty(0.0), 0.0, f32::NAN, 0);
    }
    #[test]
    fn spans_spell_the_text_with_explicit_breaks() {
        let f = fit("um dois três quatro", ty(100.0), 480.0, 900.0, 4);
        let s: String = f
            .spans(Color::WHITE, |_, _| {})
            .iter()
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(
            s.split_whitespace().collect::<Vec<_>>(),
            ["um", "dois", "três", "quatro"]
        );
        assert_eq!(s.matches('\n').count(), f.lines.len() - 1);
        assert_eq!(s, f.plain(Color::WHITE)[0].text);
    }
    #[test]
    fn typing_keeps_the_whole_text_in_the_layout() {
        for k in [0.0, 0.3, 0.77, 1.0, 9.0] {
            let v = typed("ação já", k, Color::WHITE, 400);
            assert_eq!(v.iter().map(|s| s.text.as_str()).collect::<String>(), "ação já");
        }
        assert_eq!(typed("ação", 0.5, Color::WHITE, 400)[0].text, "aç");
    }
}
