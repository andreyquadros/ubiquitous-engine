use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}
impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub fn lerp(self, o: Vec2, k: f32) -> Vec2 {
        Vec2::new(self.x + (o.x - self.x) * k, self.y + (o.y - self.y) * k)
    }
    pub fn dist(self, o: Vec2) -> f32 {
        (self.x - o.x).hypot(self.y - o.y)
    }
    pub fn len(self) -> f32 {
        self.x.hypot(self.y)
    }
}
impl std::ops::Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}
impl std::ops::Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.y - o.y)
    }
}
impl std::ops::Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, k: f32) -> Vec2 {
        Vec2::new(self.x * k, self.y * k)
    }
}

/// Origin at the top left, y down.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub const UNIT: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    };
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn from_center(c: Vec2, w: f32, h: f32) -> Self {
        Self::new(c.x - w / 2.0, c.y - h / 2.0, w, h)
    }
    pub fn center(&self) -> Vec2 {
        Vec2::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }
    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(
            self.x + d,
            self.y + d,
            (self.w - 2.0 * d).max(0.0),
            (self.h - 2.0 * d).max(0.0),
        )
    }
    /// Maps a point given in 0..1 of this rectangle to absolute coordinates.
    pub fn at(&self, n: Vec2) -> Vec2 {
        Vec2::new(self.x + n.x * self.w, self.y + n.y * self.h)
    }
    /// Maps a normalised rectangle to absolute coordinates.
    pub fn sub(&self, n: Rect) -> Rect {
        Rect::new(
            self.x + n.x * self.w,
            self.y + n.y * self.h,
            n.w * self.w,
            n.h * self.h,
        )
    }
    /// Scales around `pivot`, then translates.
    pub fn transformed(&self, pivot: Vec2, scale: f32, translate: Vec2) -> Rect {
        Rect::new(
            pivot.x + (self.x - pivot.x) * scale + translate.x,
            pivot.y + (self.y - pivot.y) * scale + translate.y,
            self.w * scale,
            self.h * scale,
        )
    }
    /// The largest rectangle of the given aspect ratio (w/h) centred inside this one.
    pub fn fit(&self, aspect: f32) -> Rect {
        let (w, h) = if self.w / self.h.max(1e-6) > aspect {
            (self.h * aspect, self.h)
        } else {
            (self.w, self.w / aspect)
        };
        Rect::from_center(self.center(), w, h)
    }
}

/// Straight-alpha sRGB, 0..1. Serialised as `#RRGGBBAA` so that a project file and an AI answer read the same.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}
impl Color {
    pub const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);
    pub const CLEAR: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
    pub const fn hex(v: u32) -> Self {
        Self::rgba(
            ((v >> 16) & 255) as f32 / 255.0,
            ((v >> 8) & 255) as f32 / 255.0,
            (v & 255) as f32 / 255.0,
            1.0,
        )
    }
    pub fn alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }
    pub fn fade(self, k: f32) -> Self {
        Self {
            a: self.a * k,
            ..self
        }
    }
    pub fn lerp(self, o: Color, k: f32) -> Color {
        let f = |a: f32, b: f32| a + (b - a) * k;
        Color::rgba(f(self.r, o.r), f(self.g, o.g), f(self.b, o.b), f(self.a, o.a))
    }
    /// WCAG relative luminance.
    pub fn luminance(self) -> f32 {
        let l = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * l(self.r) + 0.7152 * l(self.g) + 0.0722 * l(self.b)
    }
    /// Black or white, whichever reads better on top of this colour.
    pub fn readable_on(self) -> Color {
        if self.luminance() > 0.36 {
            Color::hex(0x0B0D12)
        } else {
            Color::WHITE
        }
    }
    pub fn parse(s: &str) -> Option<Color> {
        let s = s.trim().trim_start_matches('#');
        if !s.is_ascii() {
            return None;
        }
        let s = match s.len() {
            3 | 4 => s.chars().flat_map(|c| [c, c]).collect::<String>(),
            _ => s.to_string(),
        };
        let v = u32::from_str_radix(&s, 16).ok()?;
        match s.len() {
            6 => Some(Color::hex(v)),
            8 => Some(Color::hex(v >> 8).alpha((v & 255) as f32 / 255.0)),
            _ => None,
        }
    }
    pub fn to_hex(self) -> String {
        let b = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        if b(self.a) == 255 {
            format!("#{:02X}{:02X}{:02X}", b(self.r), b(self.g), b(self.b))
        } else {
            format!(
                "#{:02X}{:02X}{:02X}{:02X}",
                b(self.r),
                b(self.g),
                b(self.b),
                b(self.a)
            )
        }
    }
}
impl Default for Color {
    fn default() -> Self {
        Color::WHITE
    }
}
impl Serialize for Color {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}
impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Color::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid colour: {s}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colours_round_trip() {
        for s in ["#4D8DFF", "#4D8DFF80"] {
            assert_eq!(Color::parse(s).unwrap().to_hex(), s);
        }
        assert_eq!(Color::parse("fff").unwrap(), Color::WHITE);
        assert!(Color::parse("#12").is_none());
        assert!(Color::parse("é1234").is_none());
    }
    #[test]
    fn fit_keeps_aspect() {
        let r = Rect::new(0.0, 0.0, 1920.0, 1080.0).fit(9.0 / 16.0);
        assert!((r.h - 1080.0).abs() < 1e-3 && (r.w - 607.5).abs() < 1e-3);
    }
}
