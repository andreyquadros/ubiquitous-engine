use crate::pipes::{texture, view, write, Pipes, RGBA};
use crate::text::{engine, GlyphKey, Pixels};
use crate::Gpu;
use std::collections::HashMap;
use wgpu::{BindGroup, Texture, TextureFormat, TextureUsages};

const SIDE: u32 = 2048;
/// Above this many pages the ones that the last frame did not use are dropped.
const KEEP: usize = 3;

#[derive(Clone, Copy)]
pub struct Slot {
    page: u64,
    pub color: bool,
    /// Texture coordinates `x y w h`, with the transparent border.
    pub uv: [f32; 4],
    /// From the glyph's origin to the quad, border included.
    pub offset: [f32; 2],
    pub size: [f32; 2],
}

struct Page {
    id: u64,
    color: bool,
    texture: Texture,
    bind: BindGroup,
    /// Shelves: `(y, height, next free x)`.
    shelves: Vec<(u32, u32, u32)>,
    used: u64,
}
impl Page {
    fn place(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        // A shelf much taller than the glyph would waste its space.
        let fits = |s: &&mut (u32, u32, u32)| s.1 >= h && s.1 <= h + h / 4 + 4 && s.2 + w <= SIDE;
        if let Some(s) = self.shelves.iter_mut().filter(fits).min_by_key(|s| s.1) {
            let at = (s.2, s.0);
            s.2 += w;
            return Some(at);
        }
        let y = self.shelves.last().map_or(0, |s| s.0 + s.1);
        if y + h > SIDE || w > SIDE {
            return None;
        }
        self.shelves.push((y, h, w));
        Some((0, y))
    }
}

/// Rasterised glyphs of every size in use.
#[derive(Default)]
pub struct Atlas {
    slots: HashMap<GlyphKey, Option<Slot>>,
    pages: Vec<Page>,
    next: u64,
    clock: u64,
}

impl Atlas {
    /// The biggest glyph size, in pixels, that surely fits a page.
    pub const MAX_SIZE: f32 = 900.0;

    pub fn begin_frame(&mut self) {
        self.clock += 1;
        if self.pages.len() > KEEP {
            let last = self.clock - 1;
            self.pages.retain(|p| p.used >= last);
            let pages = &self.pages;
            self.slots
                .retain(|_, s| s.is_none_or(|s| pages.iter().any(|p| p.id == s.page)));
        }
        if self.slots.len() > 50_000 {
            self.slots.clear();
            self.pages.clear();
        }
    }

    /// `None` for glyphs without ink.
    pub fn get(&mut self, gpu: &Gpu, pipes: &Pipes, key: &GlyphKey) -> Option<Slot> {
        let slot = match self.slots.get(key) {
            Some(s) => *s,
            None => {
                let s = self.add(gpu, pipes, key);
                self.slots.insert(*key, s);
                s
            }
        }?;
        let clock = self.clock;
        if let Some(p) = self.pages.iter_mut().find(|p| p.id == slot.page) {
            p.used = clock;
        }
        Some(slot)
    }
    pub fn bind(&self, s: &Slot) -> Option<&BindGroup> {
        self.pages.iter().find(|p| p.id == s.page).map(|p| &p.bind)
    }

    fn add(&mut self, gpu: &Gpu, pipes: &Pipes, key: &GlyphKey) -> Option<Slot> {
        let r = engine().raster(key)?;
        let (color, bytes, data) = match &r.pixels {
            Pixels::Mask(d) => (false, 1, d),
            Pixels::Color(d) => (true, 4, d),
        };
        // One transparent texel around it, so that bilinear filtering fades the edge instead of cutting it.
        let (w, h) = (r.width + 2, r.height + 2);
        if w > SIDE || h > SIDE {
            return None;
        }
        let mut padded = vec![0u8; (w * h) as usize * bytes];
        let (src, dst) = (r.width as usize * bytes, w as usize * bytes);
        for (row, line) in data.chunks_exact(src).take(r.height as usize).enumerate() {
            let at = (row + 1) * dst + bytes;
            padded[at..at + src].copy_from_slice(line);
        }
        let mut found = None;
        for (i, p) in self.pages.iter_mut().enumerate() {
            if p.color == color {
                if let Some(at) = p.place(w, h) {
                    found = Some((i, at));
                    break;
                }
            }
        }
        let (i, (x, y)) = match found {
            Some(f) => f,
            None => {
                let format = if color { RGBA } else { TextureFormat::R8Unorm };
                let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
                let t = texture(&gpu.device, "glyphs", (SIDE, SIDE), 1, format, usage);
                let bind = pipes.bind_rgba(&gpu.device, &view(&t));
                self.next += 1;
                let mut page = Page {
                    id: self.next,
                    color,
                    texture: t,
                    bind,
                    shelves: vec![],
                    used: self.clock,
                };
                let at = page.place(w, h)?;
                self.pages.push(page);
                (self.pages.len() - 1, at)
            }
        };
        let page = &self.pages[i];
        write(
            &gpu.queue,
            &page.texture,
            (x, y),
            &padded,
            w * bytes as u32,
            (w, h),
        );
        let s = SIDE as f32;
        Some(Slot {
            page: page.id,
            color,
            uv: [x as f32 / s, y as f32 / s, w as f32 / s, h as f32 / s],
            offset: [r.left as f32 - 1.0, r.top as f32 - 1.0],
            size: [w as f32, h as f32],
        })
    }
}
