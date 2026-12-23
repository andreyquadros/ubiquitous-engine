//! The pointers, drawn by us as vector art: the operating systems' own are copyrighted and too small to enlarge.
//!
//! Coordinates are in units of the arrow's height, with the hot spot at the origin.

use crate::pipes::{Pipes, Surface};
use crate::Gpu;
use std::collections::HashMap;
use takeo_core::model::CursorSkin;
use takeo_core::telemetry::CursorShape;
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};
use wgpu::TextureUsages;

/// Pixels of the sprite per pixel on screen: a pointer that moves by fractions of a pixel stays sharp.
pub const SUPERSAMPLE: f32 = 2.0;
/// Every pointer fits in this distance from its hot spot, shadow included.
const REACH: f32 = 1.35;
const MAX_SIDE: f32 = 2048.0;

pub struct Sprite {
    pub surface: Surface,
    /// Side of the square, in arrow heights; the hot spot is at its centre.
    pub extent: f32,
    used: u64,
}

type Key = (CursorShape, u8, u32);

#[derive(Default)]
pub struct Cursors {
    map: HashMap<Key, Option<Sprite>>,
    clock: u64,
}
impl Cursors {
    pub fn begin_frame(&mut self) {
        self.clock += 1;
        let now = self.clock;
        self.map
            .retain(|_, s| s.as_ref().is_some_and(|s| now - s.used < 90));
    }
    pub fn get(
        &mut self,
        gpu: &Gpu,
        pipes: &Pipes,
        (shape, skin, size): (CursorShape, CursorSkin, f32),
    ) -> Option<&Sprite> {
        // The dot stands for the finger, whatever the pointer is doing.
        let shape = if skin == CursorSkin::Dot {
            CursorShape::Arrow
        } else {
            shape
        };
        let unit = (size * SUPERSAMPLE).round().clamp(4.0, MAX_SIDE / (2.0 * REACH));
        let sprite = self
            .map
            .entry((shape, skin as u8, unit as u32))
            .or_insert_with(|| {
                let pixels = draw(shape, skin, unit)?;
                let side = (pixels.width(), pixels.height());
                let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
                let surface = Surface::new(&gpu.device, pipes, "cursor", side, 1, usage);
                crate::pipes::write(
                    &gpu.queue,
                    &surface.texture,
                    (0, 0),
                    pixels.data(),
                    side.0 * 4,
                    side,
                );
                Some(Sprite {
                    surface,
                    extent: side.0 as f32 / unit,
                    used: 0,
                })
            });
        let sprite = sprite.as_mut()?;
        sprite.used = self.clock;
        Some(sprite)
    }
}

struct Skin {
    fill: Color,
    edge: Color,
}

/// Premultiplied sprite with the hot spot in the middle.
fn draw(shape: CursorShape, skin: CursorSkin, unit: f32) -> Option<Pixmap> {
    let side = (unit * REACH * 2.0).ceil() as u32;
    let (black, white) = (Color::from_rgba8(16, 17, 20, 255), Color::WHITE);
    let colors = match skin {
        CursorSkin::Light => Skin {
            fill: white,
            edge: black,
        },
        CursorSkin::Dark | CursorSkin::Dot => Skin {
            fill: black,
            edge: white,
        },
    };
    let mut art = Pixmap::new(side, side)?;
    let middle = side as f32 / 2.0;
    let mut pen = Pen {
        to: &mut art,
        base: Transform::from_translate(middle, middle).pre_scale(unit, unit),
    };
    if skin == CursorSkin::Dot {
        pen.dot()?;
    } else {
        pen.pointer(shape, &colors)?;
    }
    let mut out = shadow(&art, unit)?;
    out.draw_pixmap(
        0,
        0,
        art.as_ref(),
        &Default::default(),
        Transform::identity(),
        None,
    );
    Some(out)
}

struct Pen<'a> {
    to: &'a mut Pixmap,
    base: Transform,
}
impl Pen<'_> {
    fn fill(&mut self, path: &Path, color: Color) {
        let paint = Paint {
            shader: tiny_skia::Shader::SolidColor(color),
            ..Default::default()
        };
        self.to
            .fill_path(path, &paint, FillRule::Winding, self.base, None);
    }
    fn stroke(&mut self, path: &Path, width: f32, color: Color) {
        let paint = Paint {
            shader: tiny_skia::Shader::SolidColor(color),
            ..Default::default()
        };
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        self.to.stroke_path(path, &paint, &stroke, self.base, None);
    }
    /// Lines of the given width with an edge around their union.
    fn outlined(&mut self, path: &Path, width: f32, skin: &Skin) {
        self.stroke(path, width + 2.0 * EDGE, skin.edge);
        self.stroke(path, width, skin.fill);
    }

    fn dot(&mut self) -> Option<()> {
        let circle = PathBuilder::from_circle(0.0, 0.0, 0.30)?;
        self.fill(&circle, Color::from_rgba8(16, 17, 20, 120));
        self.stroke(&circle, 0.055, Color::WHITE);
        Some(())
    }

    fn pointer(&mut self, shape: CursorShape, skin: &Skin) -> Option<()> {
        match shape {
            CursorShape::Hidden => return None,
            CursorShape::Arrow => {
                let p = polygon(&[
                    (0.0, 0.0),
                    (0.0, 0.845),
                    (0.196, 0.662),
                    (0.322, 0.960),
                    (0.452, 0.905),
                    (0.327, 0.612),
                    (0.592, 0.590),
                ])?;
                self.stroke(&p, 2.0 * EDGE, skin.edge);
                self.fill(&p, skin.fill);
                self.stroke(&p, 0.02, skin.fill);
            }
            CursorShape::Hand => {
                let fingers = [
                    (0.0, 0.075, 0.0, 0.60, 0.150),
                    (0.150, 0.395, 0.150, 0.60, 0.150),
                    (0.298, 0.430, 0.298, 0.62, 0.146),
                    (0.436, 0.485, 0.436, 0.66, 0.130),
                    (-0.205, 0.560, 0.0, 0.790, 0.145),
                ];
                let mut palm = PathBuilder::new();
                palm.move_to(-0.075, 0.50);
                palm.line_to(0.501, 0.58);
                palm.cubic_to(0.505, 0.80, 0.46, 0.86, 0.425, 1.0);
                palm.line_to(0.03, 1.0);
                palm.cubic_to(0.02, 0.92, -0.05, 0.88, -0.075, 0.78);
                palm.close();
                let palm = palm.finish()?;
                let gaps = [
                    (0.075, 0.50, 0.075, 0.68),
                    (0.224, 0.52, 0.224, 0.68),
                    (0.369, 0.55, 0.369, 0.68),
                ];
                self.hand(&fingers, &palm, &gaps, skin)?;
            }
            CursorShape::Grab => {
                let fingers = [
                    (-0.215, -0.155, -0.215, 0.08, 0.150),
                    (-0.068, -0.205, -0.068, 0.08, 0.150),
                    (0.080, -0.195, 0.080, 0.08, 0.148),
                    (0.222, -0.130, 0.222, 0.10, 0.138),
                    (-0.330, 0.090, -0.150, 0.250, 0.140),
                ];
                let mut palm = PathBuilder::new();
                palm.move_to(-0.29, 0.0);
                palm.line_to(0.291, 0.0);
                palm.cubic_to(0.295, 0.24, 0.25, 0.30, 0.215, 0.42);
                palm.line_to(-0.18, 0.42);
                palm.cubic_to(-0.19, 0.34, -0.26, 0.30, -0.29, 0.20);
                palm.close();
                let palm = palm.finish()?;
                let gaps = [
                    (-0.142, -0.16, -0.142, 0.03),
                    (0.006, -0.16, 0.006, 0.03),
                    (0.152, -0.13, 0.152, 0.03),
                ];
                self.hand(&fingers, &palm, &gaps, skin)?;
            }
            CursorShape::Text => {
                let mut b = PathBuilder::new();
                for y in [-1.0, 1.0] {
                    b.move_to(-0.135, y * 0.43);
                    b.quad_to(0.0, y * 0.43, 0.0, y * 0.33);
                    b.quad_to(0.0, y * 0.43, 0.135, y * 0.43);
                }
                b.move_to(0.0, -0.33);
                b.line_to(0.0, 0.33);
                self.outlined(&b.finish()?, 0.055, skin);
            }
            CursorShape::Crosshair => {
                let p = segments(&[(-0.42, 0.0, 0.42, 0.0), (0.0, -0.42, 0.0, 0.42)])?;
                self.outlined(&p, 0.05, skin);
            }
            CursorShape::ResizeH | CursorShape::ResizeV | CursorShape::ResizeDiag => {
                let angle = match shape {
                    CursorShape::ResizeH => 0.0,
                    CursorShape::ResizeV => 90.0,
                    _ => 45.0,
                };
                self.base = self.base.pre_concat(Transform::from_rotate(angle));
                let p = polygon(&[
                    (-0.46, 0.0),
                    (-0.23, -0.20),
                    (-0.23, -0.055),
                    (0.23, -0.055),
                    (0.23, -0.20),
                    (0.46, 0.0),
                    (0.23, 0.20),
                    (0.23, 0.055),
                    (-0.23, 0.055),
                    (-0.23, 0.20),
                ])?;
                self.stroke(&p, 2.0 * EDGE, skin.edge);
                self.fill(&p, skin.fill);
                self.stroke(&p, 0.02, skin.fill);
            }
            CursorShape::NotAllowed => {
                let mut b = PathBuilder::new();
                b.push_circle(0.0, 0.0, 0.36);
                b.move_to(-0.2546, -0.2546);
                b.line_to(0.2546, 0.2546);
                self.outlined(&b.finish()?, 0.105, skin);
            }
        }
        Some(())
    }

    /// Fingers are thick lines `(x0, y0, x1, y1, width)`; the edge goes around the union of all the pieces.
    fn hand(
        &mut self,
        fingers: &[(f32, f32, f32, f32, f32)],
        palm: &Path,
        gaps: &[(f32, f32, f32, f32)],
        skin: &Skin,
    ) -> Option<()> {
        for (grow, color) in [(2.0 * EDGE, skin.edge), (0.0, skin.fill)] {
            for &(x0, y0, x1, y1, w) in fingers {
                self.stroke(&segments(&[(x0, y0, x1, y1)])?, w + grow, color);
            }
            self.stroke(palm, 0.02 + grow, color);
            self.fill(palm, color);
        }
        for &gap in gaps {
            self.stroke(&segments(&[gap])?, 0.026, skin.edge);
        }
        Some(())
    }
}
/// Width of the contrasting edge.
const EDGE: f32 = 0.052;

fn polygon(points: &[(f32, f32)]) -> Option<Path> {
    let mut b = PathBuilder::new();
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 {
            b.move_to(x, y);
        } else {
            b.line_to(x, y);
        }
    }
    b.close();
    b.finish()
}
fn segments(lines: &[(f32, f32, f32, f32)]) -> Option<Path> {
    let mut b = PathBuilder::new();
    for &(x0, y0, x1, y1) in lines {
        b.move_to(x0, y0);
        b.line_to(x1, y1);
    }
    b.finish()
}

/// Soft black copy of the silhouette, a little below it.
fn shadow(art: &Pixmap, unit: f32) -> Option<Pixmap> {
    const OPACITY: f32 = 0.42;
    let (w, h) = (art.width() as usize, art.height() as usize);
    let mut a: Vec<f32> = art
        .pixels()
        .iter()
        .map(|p| f32::from(p.alpha()) * OPACITY)
        .collect();
    let radius = (unit * 0.045).round().max(1.0) as usize;
    let mut line = vec![0.0; w.max(h)];
    // Three boxes are practically a Gaussian.
    for _ in 0..3 {
        for row in a.chunks_exact_mut(w) {
            box_blur(row.iter_mut(), &mut line, radius);
        }
        for x in 0..w {
            box_blur(a[x..].iter_mut().step_by(w), &mut line, radius);
        }
    }
    let mut out = Pixmap::new(art.width(), art.height())?;
    let down = (unit * 0.045).round() as usize * w;
    for (px, v) in out.data_mut().chunks_exact_mut(4).skip(down).zip(&a) {
        px[3] = v.round() as u8;
    }
    Some(out)
}
fn box_blur<'a>(cells: impl Iterator<Item = &'a mut f32>, line: &mut [f32], r: usize) {
    let mut cells: Vec<&mut f32> = cells.collect();
    let n = cells.len();
    for (l, c) in line.iter_mut().zip(&cells) {
        *l = **c;
    }
    let mut sum: f32 = line[..r.min(n)].iter().sum();
    for (i, c) in cells.iter_mut().enumerate() {
        if i + r < n {
            sum += line[i + r];
        }
        if i > r {
            sum -= line[i - r - 1];
        }
        **c = sum.max(0.0) / (2 * r + 1) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [CursorShape; 9] = [
        CursorShape::Arrow,
        CursorShape::Hand,
        CursorShape::Text,
        CursorShape::Grab,
        CursorShape::Crosshair,
        CursorShape::ResizeH,
        CursorShape::ResizeV,
        CursorShape::ResizeDiag,
        CursorShape::NotAllowed,
    ];

    #[test]
    fn every_pointer_fits_its_sprite_and_has_both_colours() {
        for skin in [CursorSkin::Dark, CursorSkin::Light, CursorSkin::Dot] {
            for shape in ALL {
                let p = draw(shape, skin, 80.0).expect("drawn");
                let (w, h) = (p.width(), p.height());
                let alpha = |x, y| p.pixel(x, y).map_or(0, |c| c.alpha());
                for i in 0..w {
                    assert_eq!((alpha(i, 0), alpha(i, h - 1)), (0, 0), "{shape:?} is cut");
                    assert_eq!((alpha(0, i), alpha(w - 1, i)), (0, 0), "{shape:?} is cut");
                }
                let count = |f: &dyn Fn(u8) -> bool| {
                    p.pixels()
                        .iter()
                        .filter(|c| c.alpha() == 255 && f(c.red()))
                        .count()
                };
                assert!(count(&|r| r > 250) > 50, "{shape:?} {skin:?} lacks white");
                if skin != CursorSkin::Dot {
                    assert!(count(&|r| r < 20) > 50, "{shape:?} {skin:?} lacks black");
                }
            }
        }
        assert!(draw(CursorShape::Hidden, CursorSkin::Dark, 80.0).is_none());
    }

    #[test]
    fn the_arrow_points_at_its_hot_spot_and_has_the_promised_height() {
        let p = draw(CursorShape::Arrow, CursorSkin::Dark, 200.0).expect("drawn");
        let c = p.width() / 2;
        assert!(p.pixel(c + 1, c + 4).is_some_and(|c| c.alpha() == 255));
        assert!(p.pixel(c - 14, c - 14).is_some_and(|c| c.alpha() < 40));
        let solid = |y: u32| (0..p.width()).any(|x| p.pixel(x, y).is_some_and(|c| c.alpha() == 255));
        let rows = (0..p.height()).filter(|&y| solid(y)).count();
        assert!((195..=215).contains(&rows), "{rows}");
    }
}
