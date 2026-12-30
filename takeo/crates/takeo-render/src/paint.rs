//! Turns a `Frame` into render passes. Everything here runs on the CPU and only records; the passes are encoded in
//! the same order afterwards, which is what lets temporary textures be reused within a frame.

use crate::atlas::Atlas;
use crate::cursor::{Cursors, SUPERSAMPLE};
use crate::media::{Images, Videos};
use crate::pipes::{Inst, Pipe, Pipes, Pool, Surface};
use crate::text::{engine, GlyphKey, Layout};
use crate::{FrameSource, Gpu};
use std::collections::HashMap;
use std::ops::Range;
use takeo_core::geom::{Color, Rect, Vec2};
use takeo_core::scene::*;
use wgpu::{BindGroup, TextureView};

/// Distance from the eye to the canvas in units of its longest side: a gentle lens, without wide-angle distortion.
const EYE: f32 = 1.6;
/// Nesting beyond this is a mistake in the project, and each level costs a texture as big as the canvas.
const MAX_DEPTH: usize = 12;

// ---------------------------------------------------------------------------------------------- recording

pub struct Cmd {
    pub pipe: Pipe,
    pub bind: Option<BindGroup>,
    pub insts: Range<u32>,
}
pub struct Pass {
    pub view: TextureView,
    pub clear: Option<wgpu::Color>,
    /// Pixels in use, from the top left corner.
    pub size: (u32, u32),
    target: u64,
    pub cmds: Vec<Cmd>,
}
#[derive(Default)]
pub struct Recorder {
    pub insts: Vec<Inst>,
    pub passes: Vec<Pass>,
    targets: u64,
}

impl Recorder {
    /// One pass that covers the whole of `view`.
    pub fn fill(&mut self, view: &TextureView, pipe: Pipe, bind: &BindGroup, inst: Inst) {
        let i = self.insts.len() as u32;
        let size = (inst.rect[2] as u32, inst.rect[3] as u32);
        self.insts.push(inst);
        let cmds = vec![Cmd {
            pipe,
            bind: Some(bind.clone()),
            insts: i..i + 1,
        }];
        let clear = Some(wgpu::Color::BLACK);
        self.targets += 1;
        self.passes.push(Pass {
            view: view.clone(),
            clear,
            size,
            target: self.targets,
            cmds,
        });
    }
    pub fn encode(&self, e: &mut wgpu::CommandEncoder, pipes: &Pipes, insts: &BindGroup) {
        for p in &self.passes {
            let load = p.clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear);
            let mut pass = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &p.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_scissor_rect(0, 0, p.size.0, p.size.1);
            pass.set_bind_group(0, insts, &[]);
            for c in &p.cmds {
                pass.set_pipeline(pipes.get(c.pipe));
                pass.set_bind_group(1, c.bind.as_ref(), &[]);
                pass.draw(0..4, c.insts.clone());
            }
        }
    }
}

/// Something to draw on. Several may exist over the life of one texture.
#[derive(Clone)]
struct Target {
    id: u64,
    view: TextureView,
    /// The same texture, to read from.
    bind: BindGroup,
    texture: (u32, u32),
    /// Part of the canvas it holds, in whole pixels.
    area: Area,
    /// Nothing below shows through.
    opaque: bool,
}

/// Rectangle in whole pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Area {
    x: i32,
    y: i32,
    w: u32,
    h: u32,
}
impl Area {
    /// Smallest one that holds `r`; `None` if empty.
    fn around(r: Rect) -> Option<Area> {
        if !finite(&[r.x, r.y, r.w, r.h]) || r.w <= 0.0 || r.h <= 0.0 {
            return None;
        }
        let lim = |v: f32| v.clamp(-1e6, 1e6) as i32;
        let (x, y) = (lim(r.x.floor()), lim(r.y.floor()));
        let (w, h) = (lim(r.right().ceil()) - x, lim(r.bottom().ceil()) - y);
        (w > 0 && h > 0).then_some(Area {
            x,
            y,
            w: w as u32,
            h: h as u32,
        })
    }
    fn rect(&self) -> Rect {
        Rect::new(self.x as f32, self.y as f32, self.w as f32, self.h as f32)
    }
    fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }
}

fn finite(v: &[f32]) -> bool {
    v.iter().all(|v| v.is_finite())
}
fn grow(r: Rect, d: f32) -> Rect {
    Rect::new(r.x - d, r.y - d, r.w + 2.0 * d, r.h + 2.0 * d)
}
fn cut(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Rect::new(
        x,
        y,
        (a.right().min(b.right()) - x).max(0.0),
        (a.bottom().min(b.bottom()) - y).max(0.0),
    )
}
fn join(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}
fn arr(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.w, r.h]
}
fn premul(c: Color, k: f32) -> [f32; 4] {
    let c = Color::rgba(c.r, c.g, c.b, c.a * k);
    let u = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    let a = u(c.a);
    [u(c.r) * a, u(c.g) * a, u(c.b) * a, a]
}
/// Opacity as a usable number; `None` when nothing would be seen.
fn visible(opacity: f32) -> Option<f32> {
    (opacity > 0.0005).then_some(opacity.min(1.0))
}
/// False for NaN, unlike the opposite of `v <= limit`.
fn above(v: f32, limit: f32) -> bool {
    v > limit
}
/// Degrees -> `(cos, sin)`, exact when there is no rotation.
fn turn(degrees: f32) -> (f32, f32) {
    if degrees == 0.0 || !degrees.is_finite() {
        return (1.0, 0.0);
    }
    let (s, c) = degrees.to_radians().sin_cos();
    (c, s)
}

/// Extent and exponent of the superellipse of a corner of radius `r` in a box whose half height is `h`. The curve
/// passes where a circle of that radius would; a full radius is a true circle.
fn corner(r: f32, h: f32) -> (f32, f32) {
    let r = if r.is_finite() { r.clamp(0.0, h) } else { 0.0 };
    if r <= 0.0 {
        return (0.0, 2.0);
    }
    let t = ((r / h - 0.5) / 0.5).clamp(0.0, 1.0);
    let n = 3.0 - t * t * (3.0 - 2.0 * t);
    ((r * 0.292_893_22 / (1.0 - 2f32.powf(-1.0 / n))).min(h), n)
}
fn corners(radii: [f32; 4], w: f32, h: f32) -> ([f32; 4], [f32; 4]) {
    let c = radii.map(|r| corner(r, w.min(h) / 2.0));
    (c.map(|c| c.0), c.map(|c| c.1))
}

/// Uniform scale and translation from the coordinates of a draw list to the pixels of the canvas being drawn.
/// Applying a group's zoom here, instead of enlarging its picture, keeps text and edges sharp at any scale.
#[derive(Clone, Copy)]
struct Xf {
    s: f32,
    t: Vec2,
}
impl Xf {
    fn pt(&self, p: Vec2) -> Vec2 {
        p * self.s + self.t
    }
    fn rect(&self, r: Rect) -> Rect {
        let p = self.pt(Vec2::new(r.x, r.y));
        Rect::new(p.x, p.y, r.w * self.s, r.h * self.s)
    }
    fn shadow(&self, s: Shadow) -> Shadow {
        Shadow {
            offset: s.offset * self.s,
            blur: s.blur * self.s,
            spread: s.spread * self.s,
            color: s.color,
        }
    }
}

// ---------------------------------------------------------------------------------------------- painter

/// Blurred copy of a still image or of a video frame.
pub struct CachedBlur {
    surface: Surface,
    /// Pixels in use.
    size: (u32, u32),
    used: u64,
}
#[derive(PartialEq, Eq, Hash, Clone)]
pub struct BlurKey {
    video: bool,
    id: u64,
    numbers: [u32; 7],
}
#[derive(Default)]
pub struct Blurs {
    map: HashMap<BlurKey, CachedBlur>,
    clock: u64,
}
impl Blurs {
    pub fn begin_frame(&mut self, pool: &mut Pool) {
        self.clock += 1;
        let now = self.clock;
        for (_, b) in self.map.extract_if(|_, b| now - b.used > 2) {
            pool.put(b.surface);
        }
    }
    pub fn clear(&mut self) {
        self.map.clear();
    }
}

pub struct Painter<'a> {
    pub gpu: &'a Gpu,
    pub pipes: &'a Pipes,
    pub pool: &'a mut Pool,
    pub images: &'a mut Images,
    pub videos: &'a mut Videos,
    pub cursors: &'a mut Cursors,
    pub atlas: &'a mut Atlas,
    pub blurs: &'a mut Blurs,
    pub src: &'a mut dyn FrameSource,
    pub rec: Recorder,
    pub canvas: Vec2,
}

/// What a filter reads: a part of a texture, in its pixels.
struct Input {
    bind: BindGroup,
    texture: (u32, u32),
    part: Rect,
}

/// Coordinates beyond this, in pixels, are damaged data: 32 bits no longer hold half a pixel there.
const FARTHEST: f32 = 4e6;

impl Painter<'_> {
    pub fn frame(&mut self, layers: &[Draw], root: &Surface) {
        let area = Area {
            x: 0,
            y: 0,
            w: root.size.0,
            h: root.size.1,
        };
        let mut target = self.target(root, area, Some(wgpu::Color::BLACK));
        target.opaque = true;
        self.layers(
            layers,
            Xf {
                s: 1.0,
                t: Vec2::ZERO,
            },
            &target,
            0,
        );
    }

    // ---- recording

    fn target(&mut self, s: &Surface, area: Area, clear: Option<wgpu::Color>) -> Target {
        self.rec.targets += 1;
        let id = self.rec.targets;
        let view = s.levels[0].0.clone();
        let t = Target {
            id,
            view,
            bind: s.bind.clone(),
            texture: s.size,
            area,
            opaque: false,
        };
        self.pass(&t, clear);
        t
    }
    fn pass(&mut self, t: &Target, clear: Option<wgpu::Color>) {
        let size = (t.area.w.min(t.texture.0), t.area.h.min(t.texture.1));
        let pass = Pass {
            view: t.view.clone(),
            clear,
            size,
            target: t.id,
            cmds: vec![],
        };
        self.rec.passes.push(pass);
    }
    fn temp(&mut self, area: Area, mips: bool) -> (Surface, Target) {
        let s = self.pool.get(&self.gpu.device, self.pipes, area.size(), mips);
        let t = self.target(&s, area, Some(wgpu::Color::TRANSPARENT));
        (s, t)
    }
    fn draw(&mut self, t: &Target, pipe: Pipe, bind: Option<&BindGroup>, mut inst: Inst) {
        if !inst.rect.iter().all(|v| v.abs() <= FARTHEST)
            || !finite(bytemuck::cast_ref::<_, [f32; 40]>(&inst))
        {
            return;
        }
        inst.tgt = [
            t.texture.0 as f32,
            t.texture.1 as f32,
            t.area.x as f32,
            t.area.y as f32,
        ];
        let quad = Rect::new(inst.rect[0], inst.rect[1], inst.rect[2], inst.rect[3]);
        if !matches!(pipe, Pipe::Tilt | Pipe::Group) {
            let (c, reach) = (quad.center(), quad.w.hypot(quad.h) / 2.0 + inst.xf[3] * 1.5);
            let seen = Rect::new(inst.tgt[2], inst.tgt[3], inst.tgt[0], inst.tgt[1]);
            if c.x + reach < seen.x
                || c.x - reach > seen.right()
                || c.y + reach < seen.y
                || c.y - reach > seen.bottom()
            {
                return;
            }
        }
        if self.rec.passes.last().is_none_or(|p| p.target != t.id) {
            self.pass(t, None);
        }
        let i = self.rec.insts.len() as u32;
        self.rec.insts.push(inst);
        let Some(pass) = self.rec.passes.last_mut() else {
            return;
        };
        match pass.cmds.last_mut() {
            Some(c) if c.pipe == pipe && c.bind.as_ref() == bind && c.insts.end == i => c.insts.end += 1,
            _ => pass.cmds.push(Cmd {
                pipe,
                bind: bind.cloned(),
                insts: i..i + 1,
            }),
        }
    }
    /// One pass that fills a new surface of `size` from a texture. `uv` and `aux` are the filter's.
    fn filter(&mut self, size: (u32, u32), pipe: Pipe, bind: &BindGroup, inst: Inst) -> Surface {
        let (s, t) = self.temp(
            Area {
                x: 0,
                y: 0,
                w: size.0,
                h: size.1,
            },
            false,
        );
        self.draw(
            &t,
            pipe,
            Some(bind),
            Inst {
                rect: [0.0, 0.0, size.0 as f32, size.1 as f32],
                ..inst
            },
        );
        s
    }
    fn build_mips(&mut self, s: &Surface) {
        for k in 1..s.levels.len() as u32 {
            let (w, h) = s.level_size(k);
            self.rec.targets += 1;
            let t = Target {
                id: self.rec.targets,
                view: s.levels[k as usize].0.clone(),
                bind: s.bind.clone(),
                texture: (w, h),
                area: Area { x: 0, y: 0, w, h },
                opaque: false,
            };
            let rect = [0.0, 0.0, w as f32, h as f32];
            self.draw(
                &t,
                Pipe::Half,
                Some(&s.levels[k as usize - 1].1),
                Inst {
                    rect,
                    ..Default::default()
                },
            );
        }
    }

    // ---- filters

    /// Texture coordinates of `part` and the bounds that keep bilinear taps inside it.
    fn uv(part: Rect, texture: (u32, u32)) -> ([f32; 4], [f32; 4]) {
        let (w, h) = (texture.0 as f32, texture.1 as f32);
        let (hx, hy) = (0.5f32.min(part.w / 2.0), 0.5f32.min(part.h / 2.0));
        (
            [part.x / w, part.y / h, part.w / w, part.h / h],
            [
                (part.x + hx) / w,
                (part.y + hy) / h,
                (part.right() - hx) / w,
                (part.bottom() - hy) / h,
            ],
        )
    }

    /// True Gaussian of `sigma` source pixels. Returns the surface, the pixels in use and how many times smaller
    /// than the input it is.
    fn blur(&mut self, input: Input, sigma: f32) -> (Surface, (u32, u32), f32) {
        // Halving first makes the cost independent of the radius. What each step already blurs is discounted.
        let steps = if sigma > 4.0 {
            (sigma / 2.0).log2().floor().min(10.0) as u32
        } else {
            0
        };
        let shrink = (1u32 << steps) as f32;
        let mut variance = sigma * sigma - 1.25 * (shrink * shrink - 1.0) / 3.0;
        if steps > 0 {
            variance -= shrink * shrink / 6.0;
        }
        let s = variance.max(0.01).sqrt() / shrink;

        let mut now: Option<Surface> = None;
        let (mut bind, mut texture, mut part) = (input.bind, input.texture, input.part);
        for _ in 0..steps {
            let size = (
                (part.w / 2.0).ceil().max(1.0) as u32,
                (part.h / 2.0).ceil().max(1.0) as u32,
            );
            let whole = Rect::new(part.x, part.y, size.0 as f32 * 2.0, size.1 as f32 * 2.0);
            let bound = Self::uv(part, texture).1;
            let aux = [1.0 / texture.0 as f32, 1.0 / texture.1 as f32, 0.0, 0.0];
            let inst = Inst {
                uv: Self::uv(whole, texture).0,
                bound,
                aux,
                ..Default::default()
            };
            let next = self.filter(size, Pipe::Down, &bind, inst);
            bind = next.bind.clone();
            texture = next.size;
            part = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
            if let Some(old) = now.replace(next) {
                self.pool.put(old);
            }
        }
        let size = (part.w.ceil().max(1.0) as u32, part.h.ceil().max(1.0) as u32);
        let pairs = ((3.0 * s).ceil() / 2.0).ceil().clamp(1.0, 12.0);
        for (dx, dy) in [(1.0, 0.0), (0.0, 1.0)] {
            let (uv, bound) = Self::uv(part, texture);
            let aux = [dx / texture.0 as f32, dy / texture.1 as f32, s, pairs];
            let next = self.filter(
                size,
                Pipe::Gauss,
                &bind,
                Inst {
                    uv,
                    bound,
                    aux,
                    ..Default::default()
                },
            );
            bind = next.bind.clone();
            texture = next.size;
            part = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
            if let Some(old) = now.replace(next) {
                self.pool.put(old);
            }
        }
        // Two passes always ran, so there is a surface.
        let out = now.unwrap_or_else(|| self.pool.get(&self.gpu.device, self.pipes, size, false));
        (out, size, shrink)
    }

    // ---- layers

    fn layers(&mut self, layers: &[Draw], xf: Xf, t: &Target, depth: usize) {
        for d in layers {
            match d {
                Draw::Shape(s) => self.shape(s, xf, t),
                Draw::Mesh(m) => self.mesh(m, xf, t),
                Draw::Video(v) => self.video(v, xf, t),
                Draw::Image(i) => self.image(i, xf, t),
                Draw::Text(b) => self.text(b, xf, t),
                Draw::Line(l) => self.line(l, xf, t),
                Draw::Cursor(c) => self.cursor(c, xf, t),
                Draw::Backdrop(b) => self.backdrop(b, xf, t),
                Draw::Spotlight(s) => self.spotlight(s, xf, t),
                Draw::Group(g) => self.group(g, xf, t, depth),
            }
        }
    }

    fn shape(&mut self, s: &Shape, xf: Xf, t: &Target) {
        let Some(opacity) = visible(s.opacity) else { return };
        let rect = xf.rect(s.rect);
        if !finite(&arr(rect)) || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let rot = turn(s.rotation);
        if let Some(shadow) = s.shadow {
            let radii = if s.ellipse {
                None
            } else {
                Some([s.radius * xf.s; 4])
            };
            self.shadow(rect, radii, xf.shadow(shadow), rot, opacity, t);
        }
        let (c0, c1, axis, mut flags) = match s.fill {
            Paint::Solid(c) => (premul(c, 1.0), [0.0; 4], [0.0; 2], 0.0),
            Paint::Linear { from, to, angle } => {
                // As in CSS the colours are reached exactly at the corners; on the contour, where these are round.
                let (cos, sin) = turn(angle);
                let round = (2.0 * s.radius * xf.s).clamp(0.0, rect.w.min(rect.h));
                let length = ((rect.w - round) * cos).abs() + ((rect.h - round) * sin).abs() + round;
                (
                    premul(from, 1.0),
                    premul(to, 1.0),
                    [cos / length, sin / length],
                    2.0,
                )
            }
        };
        if s.ellipse {
            flags += 1.0;
        }
        let stroke = s.stroke.filter(|(w, c)| *w > 0.0 && c.a > 0.0);
        if c0[3] <= 0.0 && c1[3] <= 0.0 && stroke.is_none() {
            return;
        }
        let (width, color) = stroke.unwrap_or((0.0, Color::CLEAR));
        let (e, n) = corners([s.radius * xf.s; 4], rect.w, rect.h);
        let inst = Inst {
            rect: arr(rect),
            c0,
            c1,
            bound: premul(color, 1.0),
            e,
            n,
            aux: [axis[0], axis[1], width * xf.s, flags],
            xf: [rot.0, rot.1, opacity, 1.0],
            ..Default::default()
        };
        self.draw(t, Pipe::Shape, None, inst);
    }

    /// Shadow of a rounded box, or of an ellipse when `radii` is `None`. Like a CSS box shadow it is not drawn
    /// under the box, so it does not darken a translucent one.
    fn shadow(
        &mut self,
        of: Rect,
        radii: Option<[f32; 4]>,
        s: Shadow,
        rot: (f32, f32),
        opacity: f32,
        t: &Target,
    ) {
        let color = premul(s.color, 1.0);
        let around = grow(of, s.spread);
        if color[3] <= 0.0 || !finite(&[s.blur, s.spread, s.offset.x, s.offset.y]) {
            return;
        }
        if around.w <= 0.0 || around.h <= 0.0 {
            return;
        }
        let sigma = s.blur.max(0.35);
        let half = around.w.min(around.h) / 2.0;
        let grown = |r: f32| {
            if r > 0.0 {
                (r + s.spread).clamp(0.0, half)
            } else {
                0.0
            }
        };
        let (e, n) = corners(radii.unwrap_or_default(), of.w, of.h);
        // The box and its shadow turn around the same point: the offset stays where the light puts it.
        let back = Vec2::new(
            -(s.offset.x * rot.0 + s.offset.y * rot.1),
            -(s.offset.y * rot.0 - s.offset.x * rot.1),
        );
        let rect = Rect::new(around.x + s.offset.x, around.y + s.offset.y, around.w, around.h);
        let inst = Inst {
            rect: arr(rect),
            c0: color,
            e: radii.unwrap_or_default().map(grown),
            bound: [back.x, back.y, of.w / 2.0, of.h / 2.0],
            c1: e,
            n,
            aux: [sigma, if radii.is_none() { 1.0 } else { 0.0 }, 0.0, 0.0],
            xf: [rot.0, rot.1, opacity, 3.0 * sigma + 1.0],
            ..Default::default()
        };
        self.draw(t, Pipe::Shadow, None, inst);
    }

    fn mesh(&mut self, m: &Mesh, xf: Xf, t: &Target) {
        let Some(opacity) = visible(m.opacity) else { return };
        if m.colors.is_empty() {
            return;
        }
        // The field has four centres; with fewer colours they repeat on opposite corners.
        let count = m.colors.len().min(4);
        let c: [[f32; 4]; 4] = std::array::from_fn(|i| oklab(m.colors[i % count]));
        let canvas = xf.rect(Rect::new(0.0, 0.0, self.canvas.x, self.canvas.y));
        // Beyond this a float no longer resolves a frame's worth of movement.
        let phase = if m.phase.is_finite() {
            m.phase % 100_000.0
        } else {
            0.0
        };
        let inst = Inst {
            rect: arr(canvas),
            c0: c[0],
            c1: c[1],
            e: c[2],
            n: c[3],
            aux: [phase, 0.0, 0.0, 0.0],
            xf: [1.0, 0.0, opacity, 0.0],
            ..Default::default()
        };
        self.draw(t, Pipe::Mesh, None, inst);
    }

    fn video(&mut self, v: &Video, xf: Xf, t: &Target) {
        let Some(opacity) = visible(v.opacity) else { return };
        let rect = xf.rect(v.rect);
        if !finite(&arr(rect)) || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let Some(serial) = self
            .videos
            .get(self.gpu, self.pipes, self.pool, self.src, &v.source)
        else {
            return;
        };
        let radii = v.corners.unwrap_or([v.radius; 4]).map(|r| r * xf.s);
        if let Some(s) = v.shadow {
            self.shadow(rect, Some(radii), xf.shadow(s), (1.0, 0.0), opacity, t);
        }
        let crop = cut(v.uv, Rect::UNIT);
        if !finite(&arr(v.uv)) || crop.w <= 0.0 || crop.h <= 0.0 {
            return;
        }
        let brightness = if v.brightness.is_finite() {
            v.brightness.max(0.0)
        } else {
            1.0
        };
        let (e, n) = corners(radii, rect.w, rect.h);
        let sigma = v.blur * xf.s;
        if sigma > 0.3 {
            let numbers = [rect.w, rect.h, crop.x, crop.y, crop.w, crop.h, sigma].map(f32::to_bits);
            let key = BlurKey {
                video: true,
                id: serial,
                numbers,
            };
            let drawn = self.cached_blur(key, rect, sigma, |p, small, t| {
                let of = Rect::new(0.0, 0.0, small.0, small.1);
                p.video_quad(serial, crop, of, Inst::default(), 1.0, t);
            });
            let inst = Inst {
                e,
                n,
                xf: [1.0, 0.0, opacity, 1.0],
                ..Default::default()
            };
            if let Some((bind, uv, bound)) = drawn {
                self.blurred_quad(rect, &bind, uv, bound, v.mirror, brightness, inst, t);
            }
        } else {
            let mut inst = Inst {
                e,
                n,
                xf: [1.0, 0.0, opacity, 1.0],
                ..Default::default()
            };
            if v.mirror {
                inst.uv[2] = -1.0;
            }
            self.video_quad(serial, crop, rect, inst, brightness, t);
        }
        if let Some((w, c)) = v.stroke.filter(|(w, _)| *w > 0.0) {
            let inst = Inst {
                rect: arr(rect),
                bound: premul(c, 1.0),
                e,
                n,
                aux: [0.0, 0.0, w * xf.s, 0.0],
                xf: [1.0, 0.0, opacity, 1.0],
                ..Default::default()
            };
            self.draw(t, Pipe::Shape, None, inst);
        }
    }

    /// `inst.uv[2] < 0` mirrors.
    fn video_quad(&mut self, serial: u64, crop: Rect, rect: Rect, inst: Inst, brightness: f32, t: &Target) {
        let Some(v) = self.videos.by_serial(serial) else {
            return;
        };
        let (w, h) = (v.size.0 as f32, v.size.1 as f32);
        let texels = [w * crop.w / rect.w, h * crop.h / rect.h];
        let part = Rect::new(crop.x * w, crop.y * h, crop.w * w, crop.h * h);
        let mirrored = inst.uv[2] < 0.0;
        let flip = |uv: [f32; 4]| {
            if mirrored {
                [uv[0] + uv[2], uv[1], -uv[2], uv[3]]
            } else {
                uv
            }
        };
        // The video shader covers 4 texels per pixel; beyond that a chain of smaller copies takes over.
        if texels[0].max(texels[1]) <= 4.0 {
            let bind = v.bind.clone();
            let (uv, bound) = Self::uv(part, v.size);
            let aux = [texels[0], texels[1], brightness, 0.0];
            let inst = Inst {
                rect: arr(rect),
                uv: flip(uv),
                bound,
                aux,
                ..inst
            };
            self.draw(t, Pipe::Video, Some(&bind), inst);
            return;
        }
        let (size, bind) = (v.size, v.bind.clone());
        let ready = v.small.as_ref().map(|s| (s.bind.clone(), s.size));
        let (bind, small) = match ready {
            Some(r) => r,
            None => {
                let area = Area {
                    x: 0,
                    y: 0,
                    w: size.0.div_ceil(4),
                    h: size.1.div_ceil(4),
                };
                let (s, st) = self.temp(area, true);
                let aux = [4.0, 4.0, 1.0, 0.0];
                let (uv, bound) = Self::uv(Rect::new(0.0, 0.0, w, h), size);
                let inst = Inst {
                    rect: [0.0, 0.0, area.w as f32, area.h as f32],
                    uv,
                    bound,
                    aux,
                    ..Default::default()
                };
                self.draw(&st, Pipe::Video, Some(&bind), inst);
                self.build_mips(&s);
                let out = (s.bind.clone(), s.size);
                if let Some(v) = self.videos.by_serial(serial) {
                    v.small = Some(s);
                }
                out
            }
        };
        let k = (small.0 as f32 / w, small.1 as f32 / h);
        let part = Rect::new(part.x * k.0, part.y * k.1, part.w * k.0, part.h * k.1);
        let (uv, bound) = Self::uv(part, small);
        let aux = [texels[0] * k.0, texels[1] * k.1, brightness, 0.0];
        self.draw(
            t,
            Pipe::Sprite,
            Some(&bind),
            Inst {
                rect: arr(rect),
                uv: flip(uv),
                bound,
                aux,
                ..inst
            },
        );
    }

    /// Blur of a picture that fills `rect`, kept while it does not change. `paint` draws it on a small canvas.
    fn cached_blur(
        &mut self,
        key: BlurKey,
        rect: Rect,
        sigma: f32,
        paint: impl FnOnce(&mut Self, (f32, f32), &Target),
    ) -> Option<(BindGroup, [f32; 4], [f32; 4])> {
        let now = self.blurs.clock;
        let hit = self.blurs.map.get_mut(&key).map(|b| {
            b.used = now;
            (b.surface.bind.clone(), b.surface.size, b.size)
        });
        let (bind, texture, size) = match hit {
            Some(h) => h,
            None => {
                // Drawn small from the start: detail that the blur would remove is never computed.
                let max = 4096.0f32.min(self.gpu.device.limits().max_texture_dimension_2d as f32);
                let mut shrink = if sigma > 4.0 {
                    (sigma / 2.0).log2().floor().exp2()
                } else {
                    1.0
                };
                shrink = shrink.max(rect.w.max(rect.h) / max);
                let size = (
                    (rect.w / shrink).ceil().max(1.0),
                    (rect.h / shrink).ceil().max(1.0),
                );
                let (s, st) = self.temp(Area::around(Rect::new(0.0, 0.0, size.0, size.1))?, false);
                paint(self, size, &st);
                let part = Rect::new(0.0, 0.0, size.0, size.1);
                let input = Input {
                    bind: s.bind.clone(),
                    texture: s.size,
                    part,
                };
                let (out, used, _) = self.blur(input, (sigma * size.0 / rect.w).min(4.0));
                self.pool.put(s);
                let ready = (out.bind.clone(), out.size, used);
                self.blurs.map.insert(
                    key,
                    CachedBlur {
                        surface: out,
                        size: used,
                        used: now,
                    },
                );
                ready
            }
        };
        let (uv, bound) = Self::uv(Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32), texture);
        Some((bind, uv, bound))
    }
    #[allow(clippy::too_many_arguments)]
    fn blurred_quad(
        &mut self,
        rect: Rect,
        bind: &BindGroup,
        mut uv: [f32; 4],
        bound: [f32; 4],
        mirror: bool,
        brightness: f32,
        inst: Inst,
        t: &Target,
    ) {
        if mirror {
            uv = [uv[0] + uv[2], uv[1], -uv[2], uv[3]];
        }
        let aux = [1.0, 1.0, brightness, 1.0];
        self.draw(
            t,
            Pipe::Sprite,
            Some(bind),
            Inst {
                rect: arr(rect),
                uv,
                bound,
                aux,
                ..inst
            },
        );
    }

    fn image(&mut self, i: &Image, xf: Xf, t: &Target) {
        let Some(opacity) = visible(i.opacity) else { return };
        let mut rect = xf.rect(i.rect);
        if !finite(&arr(rect)) || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        // Without `xf`: a movement does not ask for a bigger picture halfway.
        let Some(p) = self.images.get(self.gpu, self.pipes, &i.path, i.rect) else {
            return;
        };
        let id = p.id;
        let size = p.surface.size;
        let bind = p.surface.bind.clone();
        if !std::mem::replace(&mut p.mips_ready, true) {
            let levels = Surface {
                size,
                bind: bind.clone(),
                levels: p.surface.levels.clone(),
                texture: p.surface.texture.clone(),
            };
            self.build_mips(&levels);
        }
        let whole = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
        let part = if i.cover {
            whole.fit(rect.w / rect.h)
        } else {
            rect = rect.fit(whole.w / whole.h);
            whole
        };
        let rot = turn(i.rotation);
        let (e, n) = corners([i.radius * xf.s; 4], rect.w, rect.h);
        let look = Inst {
            e,
            n,
            xf: [rot.0, rot.1, opacity, 1.0],
            ..Default::default()
        };
        let (uv, bound) = Self::uv(part, size);
        let quad = move |rect: Rect, look: Inst| Inst {
            rect: arr(rect),
            uv,
            bound,
            aux: [part.w / rect.w, part.h / rect.h, 1.0, 0.0],
            ..look
        };
        let sigma = i.blur * xf.s;
        if sigma > 0.3 {
            let numbers = [rect.w, rect.h, part.x, part.y, part.w, part.h, sigma].map(f32::to_bits);
            let key = BlurKey {
                video: false,
                id,
                numbers,
            };
            let drawn = self.cached_blur(key, rect, sigma, |p, small, t| {
                let of = Rect::new(0.0, 0.0, small.0, small.1);
                p.draw(t, Pipe::Sprite, Some(&bind), quad(of, Inst::default()));
            });
            if let Some((bind, uv, bound)) = drawn {
                self.blurred_quad(rect, &bind, uv, bound, false, 1.0, look, t);
            }
        } else {
            self.draw(t, Pipe::Sprite, Some(&bind), quad(rect, look));
        }
    }

    // ---- text

    fn text(&mut self, b: &TextBlock, xf: Xf, t: &Target) {
        let Some(opacity) = visible(b.opacity) else { return };
        if !above(b.scale, 0.0) || !finite(&[b.scale, b.rect.x, b.rect.y]) {
            return;
        }
        let Some(layout) = engine().layout(b) else { return };
        if layout.glyphs.is_empty() {
            return;
        }
        let at = layout.place(b);
        let rot = turn(b.rotation);
        let place = Placed {
            // Layout coordinates start at the left edge of the rectangle and at the top of the first line.
            origin: Vec2::new(b.rect.x, at.y),
            pivot: at.center(),
            scale: b.scale,
            rot,
            xf,
        };
        let outline = b.outline.filter(|(w, c)| *w > 0.0 && w.is_finite() && c.a > 0.0);
        let boxed = b.background.map(|bg| {
            let s = b.scale;
            let r = Rect::new(
                at.x - bg.pad.x,
                at.y - bg.pad.y,
                at.w + 2.0 * bg.pad.x,
                at.h + 2.0 * bg.pad.y,
            );
            (
                xf.rect(Rect::from_center(at.center(), r.w * s, r.h * s)),
                bg.radius * s * xf.s,
                bg.color,
            )
        });

        if let Some(s) = b.shadow.filter(|s| s.color.a > 0.0) {
            let s = Shadow {
                blur: s.blur * b.scale,
                spread: s.spread * b.scale,
                ..s
            };
            let s = Shadow {
                offset: s.offset * b.scale,
                ..s
            };
            let s = xf.shadow(s);
            match boxed {
                Some((r, radius, _)) => self.shadow(r, Some([radius; 4]), s, rot, opacity, t),
                None => self.text_shadow(b, &layout, &place, outline, self.bounded(s), opacity, t),
            }
        }

        // Faded as one picture: otherwise the box and the outline would show through the letters.
        let stacked = boxed.is_some() || outline.is_some() || b.spans.iter().any(|s| s.pill.is_some());
        let area = (opacity < 0.999 && stacked).then(|| {
            let mut r = self.text_extent(b, &layout, &place, outline.map_or(0.0, |o| o.0));
            if let Some((q, ..)) = boxed {
                r = join(r, spin(q, rot));
            }
            Area::around(cut(grow(r, 2.0), t.area.rect()))
        });
        match area {
            None => self.text_on(b, &layout, &place, outline, boxed, opacity, t),
            Some(None) => {}
            Some(Some(area)) => {
                let (s, st) = self.temp(area, false);
                self.text_on(b, &layout, &place, outline, boxed, 1.0, &st);
                self.stamp(&s, area, opacity, t);
                self.pool.put(s);
            }
        }
    }
    /// Copies a temporary layer to where it belongs.
    fn stamp(&mut self, s: &Surface, area: Area, opacity: f32, t: &Target) {
        let (uv, bound) = Self::uv(Rect::new(0.0, 0.0, area.w as f32, area.h as f32), s.size);
        let inst = Inst {
            rect: arr(area.rect()),
            uv,
            bound,
            aux: [1.0, 1.0, 1.0, 0.0],
            xf: [1.0, 0.0, opacity, 0.0],
            ..Default::default()
        };
        self.draw(t, Pipe::Sprite, Some(&s.bind), inst);
    }

    #[allow(clippy::too_many_arguments)]
    fn text_on(
        &mut self,
        b: &TextBlock,
        layout: &Layout,
        place: &Placed,
        outline: Option<(f32, Color)>,
        boxed: Option<(Rect, f32, Color)>,
        opacity: f32,
        t: &Target,
    ) {
        if let Some((r, radius, color)) = boxed {
            self.fill_box(r, radius, premul(color, opacity), place.rot, t);
        }
        self.pills(b, layout, place, opacity, None, t);
        if let Some((w, color)) = outline {
            self.glyphs(b, layout, place, w, opacity, Some(color), t);
        }
        self.glyphs(b, layout, place, 0.0, opacity, None, t);
    }
    fn fill_box(&mut self, r: Rect, radius: f32, c0: [f32; 4], rot: (f32, f32), t: &Target) {
        if c0[3] <= 0.0 || r.w <= 0.0 || r.h <= 0.0 || !finite(&arr(r)) {
            return;
        }
        let (e, n) = corners([radius; 4], r.w, r.h);
        let xf = [rot.0, rot.1, 1.0, 1.0];
        self.draw(
            t,
            Pipe::Shape,
            None,
            Inst {
                rect: arr(r),
                c0,
                e,
                n,
                xf,
                ..Default::default()
            },
        );
    }
    fn pills(
        &mut self,
        b: &TextBlock,
        l: &Layout,
        place: &Placed,
        opacity: f32,
        tint: Option<Color>,
        t: &Target,
    ) {
        for piece in &l.pieces {
            let Some(s) = b.spans.get(piece.span) else {
                continue;
            };
            let Some((color, pad, radius)) = s.pill else {
                continue;
            };
            let Some(o) = visible(s.opacity * opacity) else {
                continue;
            };
            if !above(s.scale, 0.0) {
                continue;
            }
            let (centre, k) = place.piece(piece.rect, s, piece.rect.center());
            let r = Rect::from_center(
                centre,
                (piece.rect.w + 2.0 * pad) * k,
                (piece.rect.h + 2.0 * pad) * k,
            );
            let color = tint.map_or(color, |c| c.fade(color.a));
            self.fill_box(r, radius * k, premul(color, o), place.rot, t);
        }
    }

    /// Everything the glyphs and pills cover, in canvas pixels.
    fn text_extent(&self, b: &TextBlock, l: &Layout, place: &Placed, extra: f32) -> Rect {
        let mut all: Option<Rect> = None;
        for p in &l.pieces {
            let Some(s) = b.spans.get(p.span) else { continue };
            let pad = s.pill.map_or(0.0, |p| p.1.max(0.0));
            let (c, k) = place.piece(p.rect, s, p.rect.center());
            // Accents, tails and italics leave the box of their line; a third of an em holds them.
            let room = 2.0 * (pad + extra + b.size * 0.35);
            let r = Rect::from_center(c, (p.rect.w + room) * k, (p.rect.h + room) * k);
            let r = spin(r, place.rot);
            if finite(&arr(r)) {
                all = Some(all.map_or(r, |a| join(a, r)));
            }
        }
        all.unwrap_or_default()
    }

    /// `extra` > 0 draws the outline of that width instead of the glyphs. `tint` replaces every colour.
    #[allow(clippy::too_many_arguments)]
    fn glyphs(
        &mut self,
        b: &TextBlock,
        l: &Layout,
        place: &Placed,
        extra: f32,
        opacity: f32,
        tint: Option<Color>,
        t: &Target,
    ) {
        let seen = grow(t.area.rect(), 2.0);
        for g in &l.glyphs {
            let piece = l.pieces[g.piece];
            let Some(span) = b.spans.get(piece.span) else {
                continue;
            };
            let Some(o) = visible(span.opacity * opacity) else {
                continue;
            };
            if !above(span.scale, 0.0) {
                continue;
            }
            let (p, k) = place.piece(piece.rect, span, Vec2::new(g.x, g.y));
            let px = b.size * k;
            if !finite(&[p.x, p.y, px]) || px < 0.5 {
                continue;
            }
            // Glyphs far outside must not fill the atlas.
            let reach = 2.0 * px + extra * k;
            if p.x + reach < seen.x
                || p.x - reach > seen.right()
                || p.y + reach < seen.y
                || p.y - reach > seen.bottom()
            {
                continue;
            }
            // Rasterised at the size and quarter of a pixel where it lands; bilinear filtering does the small rest,
            // so slow movements are smooth.
            let size = (px.min(Atlas::MAX_SIZE) * 16.0).round().max(8.0);
            let ratio = px * 16.0 / size;
            let still = place.rot == (1.0, 0.0) && ratio < 1.01;
            let quarter = |v: f32| if still { (v * 4.0).round() / 4.0 } else { v };
            let snapped = Vec2::new(quarter(p.x), quarter(p.y));
            let whole = Vec2::new(snapped.x.floor(), snapped.y.floor());
            let frac = if still {
                (
                    ((snapped.x - whole.x) * 4.0) as u8,
                    ((snapped.y - whole.y) * 4.0) as u8,
                )
            } else {
                (0, 0)
            };
            let base = if still { whole + (p - snapped) } else { p };
            let stroke = if extra > 0.0 {
                ((extra * k / ratio) * 16.0).round().clamp(1.0, 4096.0)
            } else {
                0.0
            };
            let key = GlyphKey {
                font: g.font,
                weight: g.weight,
                id: g.id,
                size: size as u32,
                frac,
                stroke: stroke as u32,
            };
            let Some(slot) = self.atlas.get(self.gpu, self.pipes, &key) else {
                continue;
            };
            let Some(bind) = self.atlas.bind(&slot).cloned() else {
                continue;
            };
            let (w, h) = (slot.size[0] * ratio, slot.size[1] * ratio);
            let mid = Vec2::new(slot.offset[0] * ratio + w / 2.0, slot.offset[1] * ratio + h / 2.0);
            let (cos, sin) = place.rot;
            let c = base + Vec2::new(mid.x * cos - mid.y * sin, mid.x * sin + mid.y * cos);
            let color = tint.unwrap_or(span.color);
            let mut inst = Inst {
                rect: [c.x - w / 2.0, c.y - h / 2.0, w, h],
                uv: slot.uv,
                c0: premul(color, o),
                xf: [cos, sin, 1.0, 0.0],
                ..Default::default()
            };
            let pipe = match (slot.color, tint) {
                (false, _) => Pipe::Glyph,
                (true, Some(_)) => Pipe::Tint,
                (true, None) => {
                    inst.aux = [1.0, 1.0, 1.0, 0.0];
                    inst.xf[2] = o;
                    Pipe::Sprite
                }
            };
            self.draw(t, pipe, Some(&bind), inst);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text_shadow(
        &mut self,
        b: &TextBlock,
        l: &Layout,
        place: &Placed,
        outline: Option<(f32, Color)>,
        s: Shadow,
        opacity: f32,
        t: &Target,
    ) {
        if !finite(&[s.blur, s.spread, s.offset.x, s.offset.y]) {
            return;
        }
        let sigma = s.blur;
        let extra = outline.map_or(0.0, |o| o.0) + (s.spread / (b.scale * place.xf.s)).max(0.0);
        let seen = t.area.rect();
        let seen = Rect::new(seen.x - s.offset.x, seen.y - s.offset.y, seen.w, seen.h);
        let reach = 3.0 * sigma + 2.0;
        let r = cut(
            grow(self.text_extent(b, l, place, extra), reach),
            grow(seen, reach),
        );
        let Some(area) = Area::around(r) else { return };
        let (layer, lt) = self.temp(area, false);
        let ink = s.color.alpha(1.0);
        self.pills(b, l, place, 1.0, Some(ink), &lt);
        if extra > 0.0 {
            self.glyphs(b, l, place, extra, 1.0, Some(ink), &lt);
        }
        self.glyphs(b, l, place, 0.0, 1.0, Some(ink), &lt);
        self.soften(layer, area, sigma, s.offset, premul(s.color, opacity), t);
    }

    /// A shadow that is drawn before it is blurred needs a margin of three times its blur around the picture, so
    /// damaged data would ask for gigabytes. Wider than this it is an even haze anyway.
    fn bounded(&self, s: Shadow) -> Shadow {
        let most = (self.canvas.len() / 8.0).max(64.0);
        Shadow {
            blur: s.blur.clamp(0.0, most),
            spread: s.spread.min(most),
            ..s
        }
    }
    /// Draws the alpha of `layer` blurred, displaced and in one colour, and gives the surface back.
    fn soften(&mut self, layer: Surface, area: Area, sigma: f32, offset: Vec2, c0: [f32; 4], t: &Target) {
        let whole = Rect::new(0.0, 0.0, area.w as f32, area.h as f32);
        let r = area.rect();
        let mut rect = Rect::new(r.x + offset.x, r.y + offset.y, r.w, r.h);
        let (source, part) = if sigma > 0.3 {
            let input = Input {
                bind: layer.bind.clone(),
                texture: layer.size,
                part: whole,
            };
            let (s, size, shrink) = self.blur(input, sigma);
            self.pool.put(layer);
            // The last column of a halved picture may stand for less than a whole step.
            let (w, h) = (size.0 as f32, size.1 as f32);
            (rect.w, rect.h) = (w * shrink, h * shrink);
            (s, Rect::new(0.0, 0.0, w, h))
        } else {
            (layer, whole)
        };
        let (uv, bound) = Self::uv(part, source.size);
        let inst = Inst {
            rect: arr(rect),
            uv,
            bound,
            c0,
            ..Default::default()
        };
        self.draw(t, Pipe::Tint, Some(&source.bind), inst);
        self.pool.put(source);
    }

    // ---- lines

    fn line(&mut self, l: &Line, xf: Xf, t: &Target) {
        let Some(opacity) = visible(l.opacity) else { return };
        let width = l.width * xf.s;
        if !above(width, 0.0) || !width.is_finite() || l.color.a <= 0.0 {
            return;
        }
        let points: Vec<Vec2> = l
            .points
            .iter()
            .map(|p| xf.pt(*p))
            .filter(|p| finite(&[p.x, p.y]))
            .collect();
        let Some(stroke) = Stroke::new(&points, width, l.draw, l.arrow) else {
            return;
        };
        if let Some(s) = l.shadow.filter(|s| s.color.a > 0.0) {
            let s = self.bounded(xf.shadow(s));
            if finite(&[s.blur, s.spread, s.offset.x, s.offset.y]) {
                let sigma = s.blur;
                let seen = t.area.rect();
                let seen = Rect::new(seen.x - s.offset.x, seen.y - s.offset.y, seen.w, seen.h);
                let reach = 3.0 * sigma + 2.0 + s.spread.max(0.0);
                let r = cut(grow(stroke.bounds, reach), grow(seen, reach));
                if let Some(area) = Area::around(r) {
                    let (layer, lt) = self.temp(area, false);
                    self.stroke(&stroke, s.spread, [1.0; 4], &lt);
                    self.soften(layer, area, sigma, s.offset, premul(s.color, opacity), t);
                }
            }
        }
        let Some(area) = Area::around(cut(grow(stroke.bounds, 2.0), t.area.rect())) else {
            return;
        };
        let (layer, lt) = self.temp(area, false);
        self.stroke(&stroke, 0.0, premul(l.color.alpha(1.0), 1.0), &lt);
        self.stamp(&layer, area, opacity * l.color.a.min(1.0), t);
        self.pool.put(layer);
    }
    fn stroke(&mut self, s: &Stroke, spread: f32, c0: [f32; 4], t: &Target) {
        let r = (s.radius + spread).max(0.0);
        for w in s.path.windows(2) {
            let (a, b) = (w[0], w[1]);
            let len = a.dist(b);
            let rot = if len > 0.0 {
                ((b.x - a.x) / len, (b.y - a.y) / len)
            } else {
                (1.0, 0.0)
            };
            let inst = Inst {
                rect: arr(Rect::from_center(a.lerp(b, 0.5), len + 2.0 * r, 2.0 * r)),
                c0,
                aux: [len / 2.0, r, 0.0, 0.0],
                xf: [rot.0, rot.1, 1.0, 1.0],
                ..Default::default()
            };
            self.draw(t, Pipe::Stroke, None, inst);
        }
        if let Some(h) = &s.head {
            // The quad is centred on the middle of the head's axis.
            let mid = h.tip - Vec2::new(h.dir.0, h.dir.1) * (h.length / 2.0);
            let round = h.round;
            let inst = Inst {
                rect: arr(Rect::from_center(
                    mid,
                    h.length + 2.0 * spread,
                    2.0 * (h.half + spread),
                )),
                c0,
                bound: [
                    round - h.length / 2.0,
                    h.half - round,
                    h.length / 2.0 - round,
                    round + spread,
                ],
                aux: [0.0, 0.0, 1.0, 0.0],
                xf: [h.dir.0, h.dir.1, 1.0, 1.0],
                ..Default::default()
            };
            self.draw(t, Pipe::Stroke, None, inst);
        }
    }

    // ---- cursor, privacy, focus

    fn cursor(&mut self, c: &Cursor, xf: Xf, t: &Target) {
        let Some(opacity) = visible(c.opacity) else { return };
        let (at, size) = (xf.pt(c.at), c.size * xf.s);
        if !above(size, 0.5) || size > FARTHEST || !finite(&[at.x, at.y]) {
            return;
        }
        let Some(s) = self.cursors.get(self.gpu, self.pipes, (c.shape, c.skin, size)) else {
            return;
        };
        let (bind, side) = (s.surface.bind.clone(), s.extent * size);
        let travel = c.velocity * xf.s;
        // Nothing real moves further than this in one exposure, and more taps would show as copies.
        let limit = self.canvas.len() * xf.s * 0.25;
        let len = if finite(&[travel.x, travel.y]) {
            travel.len()
        } else {
            0.0
        };
        let travel = if len > limit {
            travel * (limit / len)
        } else {
            travel
        };
        let len = len.min(limit);
        let rot = turn(c.rotation);
        let rect = arr(Rect::from_center(at, side, side));
        if len < 1.0 {
            let inst = Inst {
                rect,
                aux: [SUPERSAMPLE, SUPERSAMPLE, 1.0, 0.0],
                xf: [rot.0, rot.1, opacity, 0.0],
                ..Default::default()
            };
            self.draw(t, Pipe::Sprite, Some(&bind), inst);
        } else {
            let taps = len.ceil().clamp(3.0, 64.0);
            let inst = Inst {
                rect,
                aux: [travel.x, travel.y, taps, 0.0],
                xf: [rot.0, rot.1, opacity, len / 2.0 + 1.0],
                ..Default::default()
            };
            self.draw(t, Pipe::Smear, Some(&bind), inst);
        }
    }

    fn backdrop(&mut self, b: &Backdrop, xf: Xf, t: &Target) {
        let Some(opacity) = visible(b.opacity) else { return };
        let rect = xf.rect(b.rect);
        let seen = cut(rect, t.area.rect());
        if !finite(&arr(rect)) || seen.w <= 0.0 || seen.h <= 0.0 {
            return;
        }
        let texel = |r: Rect| Rect::new(r.x - t.area.x as f32, r.y - t.area.y as f32, r.w, r.h);
        let (e, n) = corners([b.radius * xf.s; 4], rect.w, rect.h);
        let (surface, uv, bound, flags) = match b.mode {
            BackdropMode::Blur(sigma) => {
                let sigma = sigma * xf.s;
                if !above(sigma, 0.3) || !sigma.is_finite() {
                    return;
                }
                // The neighbourhood counts too, or the blur would change abruptly at the edge.
                let near = cut(grow(seen, 3.0 * sigma), t.area.rect());
                let Some(area) = Area::around(near) else { return };
                let part = texel(area.rect());
                let input = Input {
                    bind: t.bind.clone(),
                    texture: t.texture,
                    part,
                };
                let (s, size, k) = self.blur(input, sigma);
                let (x, y) = (area.x as f32, area.y as f32);
                let part = Rect::new((rect.x - x) / k, (rect.y - y) / k, rect.w / k, rect.h / k);
                let uv = Self::uv(part, s.size).0;
                let bound = Self::uv(Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32), s.size).1;
                (s, uv, bound, 1.0)
            }
            BackdropMode::Pixelate(block) => {
                let block = block * xf.s;
                if !block.is_finite() {
                    return;
                }
                let block = block.max(2.0).max(rect.w.max(rect.h) / 4096.0);
                let size = ((rect.w / block).ceil() as u32, (rect.h / block).ceil() as u32);
                let grid = Rect::new(rect.x, rect.y, size.0 as f32 * block, size.1 as f32 * block);
                let uv = Self::uv(texel(grid), t.texture).0;
                let bound = Self::uv(texel(seen), t.texture).1;
                let taps = (block / 2.0).ceil().clamp(1.0, 8.0);
                let aux = [block / t.texture.0 as f32, block / t.texture.1 as f32, taps, 0.0];
                let inst = Inst {
                    uv,
                    bound,
                    aux,
                    ..Default::default()
                };
                let s = self.filter(size, Pipe::Blocks, &t.bind, inst);
                let part = Rect::new(0.0, 0.0, rect.w / block, rect.h / block);
                let whole = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
                let (uv, bound) = (Self::uv(part, s.size).0, Self::uv(whole, s.size).1);
                (s, uv, bound, 2.0)
            }
        };
        let look = Inst {
            rect: arr(rect),
            e,
            n,
            xf: [1.0, 0.0, opacity, 1.0],
            ..Default::default()
        };
        // On a transparent layer the blur is translucent too, and drawing it over the sharp original would leave the
        // hidden content showing: it has to be removed first.
        let pipe = if t.opaque {
            Pipe::Sprite
        } else {
            self.draw(t, Pipe::Erase, None, Inst { c0: [1.0; 4], ..look });
            Pipe::SpriteAdd
        };
        self.draw(
            t,
            pipe,
            Some(&surface.bind),
            Inst {
                uv,
                bound,
                aux: [1.0, 1.0, 1.0, flags],
                ..look
            },
        );
        self.pool.put(surface);
    }

    fn spotlight(&mut self, s: &Spotlight, xf: Xf, t: &Target) {
        let Some(dim) = visible(s.dim) else { return };
        let r = xf.rect(s.rect);
        if !finite(&arr(r)) {
            return;
        }
        // An empty focus leaves everything in the dark, which is what an animation that opens it starts from.
        let r = Rect::from_center(r.center(), r.w.max(0.01), r.h.max(0.01));
        let all = t.area.rect();
        let c = r.center() - all.center();
        let (e, n) = corners([s.radius * xf.s; 4], r.w, r.h);
        let feather = if s.feather.is_finite() {
            s.feather * xf.s
        } else {
            0.0
        };
        let inst = Inst {
            rect: arr(all),
            bound: [c.x, c.y, r.w / 2.0, r.h / 2.0],
            e,
            n,
            aux: [dim, feather, 0.0, 0.0],
            ..Default::default()
        };
        self.draw(t, Pipe::Spotlight, None, inst);
    }

    // ---- groups

    fn group(&mut self, g: &Group, parent: Xf, t: &Target, depth: usize) {
        let Some(opacity) = visible(g.opacity) else { return };
        let numbers = [
            g.scale,
            g.offset.x,
            g.offset.y,
            g.tilt.x,
            g.tilt.y,
            g.blur.zoom,
            g.blur.center.x,
        ];
        if g.layers.is_empty() || !above(g.scale, 0.0) || !finite(&numbers) {
            return;
        }
        if depth >= MAX_DEPTH {
            tracing::warn!("grupos aninhados demais; um deles não foi desenhado");
            return;
        }
        let middle = self.canvas * 0.5;
        let canvas = Rect::new(0.0, 0.0, self.canvas.x, self.canvas.y);
        // Scale around the centre of the canvas, then offset: still in the coordinates of the parent.
        let place = Xf {
            s: g.scale,
            t: middle * (1.0 - g.scale) + g.offset,
        };
        let tilted = g.tilt.x.abs() > 0.01 || g.tilt.y.abs() > 0.01;
        let corner = [
            Vec2::ZERO,
            Vec2::new(canvas.w, 0.0),
            self.canvas,
            Vec2::new(0.0, canvas.h),
        ];
        let farthest = corner.iter().map(|c| c.dist(g.blur.center)).fold(0.0, f32::max);
        let exposure = (g.blur.pan.len() + g.blur.zoom.abs() * farthest) * parent.s;
        let blurred = exposure.is_finite() && exposure > 0.75;
        // Drawing straight on the parent is the same picture when nothing acts on the group as a whole.
        let covers = place.rect(canvas) == canvas || (g.scale >= 1.0 && g.offset == Vec2::ZERO);
        let reads = g
            .layers
            .iter()
            .any(|d| matches!(d, Draw::Backdrop(_) | Draw::Spotlight(_)));
        if !tilted && !blurred && g.clip.is_none() && opacity >= 0.999 && covers && !reads {
            let xf = Xf {
                s: parent.s * place.s,
                t: parent.pt(place.t),
            };
            return self.layers(&g.layers, xf, t, depth + 1);
        }

        // A tilted picture is resampled, so it is drawn larger than it will be seen.
        let max = self.gpu.device.limits().max_texture_dimension_2d as f32;
        let longest = canvas.w.max(canvas.h) * parent.s;
        let dense = if tilted {
            (2880.0 / longest).clamp(1.0, 1.5).min((max - 2.0) / longest)
        } else {
            1.0
        };
        // `own`: from the parent's coordinates (after scale and offset) to the pixels of the group's canvas.
        let own = if tilted {
            Xf {
                s: parent.s * dense,
                t: Vec2::ZERO,
            }
        } else {
            parent
        };
        let inner = Xf {
            s: own.s * place.s,
            t: own.pt(place.t),
        };
        let sheet = inner.rect(canvas);
        let clip = g.clip.map(|(r, radius)| (own.rect(r), radius * own.s));
        if clip.is_some_and(|(r, _)| !finite(&arr(r)) || r.w <= 0.0 || r.h <= 0.0) {
            return;
        }
        let mut need = sheet;
        if let Some((r, _)) = clip {
            need = cut(need, grow(r, 1.0));
        }
        let rows = if tilted {
            tilt_rows(g.tilt, self.canvas, own.s, parent)
        } else {
            IDENTITY
        };
        // Only what will be seen: a deep zoom of a tilted picture would not fit in a texture.
        let seen = if tilted {
            seen_through(&rows, grow(t.area.rect(), 16.0))
        } else {
            Some(t.area.rect())
        };
        if let Some(seen) = seen {
            need = cut(need, seen);
        }
        // Nothing sensible goes behind the eye or that far, and software adapters take minutes to draw it.
        if tilted && !lands_near(&rows, grow(need, 2.0)) {
            tracing::warn!("grupo inclinado demais; não foi desenhado");
            return;
        }
        let mut full = need;
        let reach = if blurred {
            exposure * own.s / parent.s / 2.0 + 2.0
        } else {
            0.0
        };
        if blurred {
            let around = if tilted {
                sheet
            } else {
                cut(sheet, grow(t.area.rect(), reach))
            };
            full = cut(grow(full, reach), around);
        }
        let Some(area) = Area::around(full) else { return };
        if area.w as f32 > max || area.h as f32 > max {
            tracing::warn!(area.w, area.h, "grupo grande demais para a placa de vídeo");
            return;
        }
        // One tap per pixel leaves no stripes. When they would be further apart, they read a smaller copy of the
        // picture instead.
        let travel = if blurred { exposure * own.s / parent.s } else { 0.0 };
        let taps = if blurred {
            travel.ceil().clamp(3.0, 48.0)
        } else {
            1.0
        };
        let lod = (travel / taps).max(1.0).log2();
        let (s, st) = self.temp(area, tilted || lod > 0.0);
        self.layers(&g.layers, inner, &st, depth + 1);
        if s.levels.len() > 1 {
            self.build_mips(&s);
        }

        // The quad: the visible part of the group's canvas.
        let quad = need;
        let (clip, radius) = clip.unwrap_or((grow(quad, 8.0), 0.0));
        let (e, n) = corner_pair(radius, clip);
        let centre = own.pt(g.blur.center);
        let pan = g.blur.pan * own.s;
        // The exposure may reach outside the quad, but not outside what was drawn.
        let held = cut(sheet, area.rect());
        let [mut c0, mut c1, mut e2] = rows;
        (c0[3], c1[3], e2[3]) = (lod, held.right(), held.bottom());
        let inst = Inst {
            rect: arr(quad),
            uv: [
                1.0 / s.size.0 as f32,
                1.0 / s.size.1 as f32,
                area.x as f32,
                area.y as f32,
            ],
            bound: [clip.center().x, clip.center().y, clip.w / 2.0, clip.h / 2.0],
            c0,
            c1,
            e: e2,
            n: [e, n, centre.x, centre.y],
            aux: if blurred {
                [pan.x, pan.y, g.blur.zoom, taps]
            } else {
                [0.0, 0.0, 0.0, 1.0]
            },
            xf: [held.x, held.y, opacity, if tilted { 2.0 } else { 0.0 }],
            ..Default::default()
        };
        self.draw(
            t,
            if tilted { Pipe::Tilt } else { Pipe::Group },
            Some(&s.bind),
            inst,
        );
        self.pool.put(s);
    }
}

const IDENTITY: [[f32; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

fn corner_pair(radius: f32, r: Rect) -> (f32, f32) {
    corner(radius, r.w.min(r.h) / 2.0)
}

/// Homography from a group's pixels (`dense` per unit of the canvas) to the parent's. As in CSS, a positive angle
/// around the vertical axis takes the right side away, and one around the horizontal axis takes the top away.
fn tilt_rows(tilt: Vec2, canvas: Vec2, dense: f32, parent: Xf) -> [[f32; 4]; 3] {
    let (ca, sa) = turn(tilt.x.clamp(-75.0, 75.0));
    let (cb, sb) = turn(-tilt.y.clamp(-75.0, 75.0));
    let (cx, cy) = (canvas.x / 2.0, canvas.y / 2.0);
    let eye = EYE * canvas.x.max(canvas.y);
    let k = 1.0 / dense;
    // From the centre: turn around y, then around x; depth grows away from the eye.
    let from = |x: [f32; 2]| [x[0] * k, x[1] * k, -(x[0] * cx + x[1] * cy)];
    let (x, y, z) = (from([ca, 0.0]), from([-sa * sb, cb]), from([sa * cb, sb]));
    let w = [z[0] / eye, z[1] / eye, z[2] / eye + 1.0];
    let row = |v: [f32; 3], c: f32, off: f32| {
        let m = |i: usize| parent.s * (v[i] + c * w[i]) + off * w[i];
        [m(0), m(1), m(2), 0.0]
    };
    [
        row(x, cx, parent.t.x),
        row(y, cy, parent.t.y),
        [w[0], w[1], w[2], 0.0],
    ]
}

/// Bounds, in the group's pixels, of what is seen inside `r` of the parent. `None` when the horizon is in it.
fn seen_through(rows: &[[f32; 4]; 3], r: Rect) -> Option<Rect> {
    let m = rows.map(|r| [f64::from(r[0]), f64::from(r[1]), f64::from(r[2])]);
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    // Columns of the inverse, times the determinant.
    let inv = [cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1])];
    let det = (0..3).map(|i| m[0][i] * inv[0][i]).sum::<f64>();
    let mut b: Option<Rect> = None;
    for (x, y) in corners_of(r) {
        let at = |i: usize| (inv[0][i] * x + inv[1][i] * y + inv[2][i]) / det;
        let w = at(2);
        if !w.is_finite() || w < 1e-3 {
            return None;
        }
        let p = Rect::new((at(0) / w) as f32, (at(1) / w) as f32, 0.0, 0.0);
        b = Some(b.map_or(p, |b| join(b, p)));
    }
    b.filter(|b| finite(&arr(*b)))
}
fn corners_of(r: Rect) -> [(f64, f64); 4] {
    let (l, t, right, b) = (r.x.into(), r.y.into(), r.right().into(), r.bottom().into());
    [(l, t), (right, t), (l, b), (right, b)]
}
/// Whether a rectangle of the group is drawn in front of the eye and at coordinates a rasteriser can work with.
fn lands_near(rows: &[[f32; 4]; 3], r: Rect) -> bool {
    corners_of(r).iter().all(|(x, y)| {
        let at = |r: [f32; 4]| f64::from(r[0]) * x + f64::from(r[1]) * y + f64::from(r[2]);
        let w = at(rows[2]);
        w > 0.02 && (at(rows[0]) / w).abs() < 65536.0 && (at(rows[1]) / w).abs() < 65536.0
    })
}

/// Bounds of a rectangle after it turns around its centre.
fn spin(r: Rect, (cos, sin): (f32, f32)) -> Rect {
    let (c, s) = (cos.abs(), sin.abs());
    Rect::from_center(r.center(), r.w * c + r.h * s, r.w * s + r.h * c)
}

/// Where a text block is on the canvas.
struct Placed {
    origin: Vec2,
    pivot: Vec2,
    scale: f32,
    rot: (f32, f32),
    xf: Xf,
}
impl Placed {
    /// Point `p` of the piece `rect` (both in layout coordinates) in canvas pixels, and the total scale there.
    fn piece(&self, rect: Rect, span: &TextSpan, p: Vec2) -> (Vec2, f32) {
        let c = rect.center();
        let p = c + (p - c) * span.scale + span.offset + self.origin;
        let d = (p - self.pivot) * self.scale;
        let (cos, sin) = self.rot;
        let p = self.pivot + Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
        (self.xf.pt(p), self.xf.s * self.scale * span.scale)
    }
}

/// The visible part of a line, ready to draw.
struct Stroke {
    path: Vec<Vec2>,
    radius: f32,
    head: Option<Head>,
    bounds: Rect,
}
struct Head {
    tip: Vec2,
    dir: (f32, f32),
    length: f32,
    half: f32,
    round: f32,
}
impl Stroke {
    fn new(points: &[Vec2], width: f32, draw: f32, arrow: bool) -> Option<Stroke> {
        let first = *points.first()?;
        let total: f32 = points.windows(2).map(|w| w[0].dist(w[1])).sum();
        let seen = total
            * if draw.is_finite() {
                draw.clamp(0.0, 1.0)
            } else {
                0.0
            };
        if draw.is_nan() || draw <= 0.0 || !total.is_finite() {
            return None;
        }
        let radius = width / 2.0;
        let mut head = None;
        let mut path = cut_path(points, seen);
        if arrow && seen > 0.0 {
            let tip = path.last().copied().unwrap_or(first);
            // The head grows with the line until it has its full size, always with some line behind it.
            let length = (width * 4.2).min(seen * 0.7);
            let back = cut_path(points, seen - length).last().copied().unwrap_or(first);
            let d = back.dist(tip);
            if d > 1e-3 {
                let dir = ((tip.x - back.x) / d, (tip.y - back.y) / d);
                let half = length * 0.46;
                head = Some(Head {
                    tip,
                    dir,
                    length,
                    half,
                    round: length * 0.10,
                });
                // The line stops inside the head: a round cap must not stick out of the point.
                path = cut_path(points, seen - length * 0.6);
            }
        }
        if path.len() == 1 {
            path.push(path[0]);
        }
        let reach = radius.max(head.as_ref().map_or(0.0, |h| h.half));
        let ends = path.iter().chain(head.as_ref().map(|h| &h.tip));
        let dots = ends.map(|p| Rect::from_center(*p, 2.0 * reach, 2.0 * reach));
        let bounds = dots.reduce(join)?;
        Some(Stroke {
            path,
            radius,
            head,
            bounds,
        })
    }
}
/// The first `length` pixels of a polyline.
fn cut_path(points: &[Vec2], length: f32) -> Vec<Vec2> {
    let mut left = length.max(0.0);
    let mut out: Vec<Vec2> = points.first().copied().into_iter().collect();
    for w in points.windows(2) {
        let d = w[0].dist(w[1]);
        if d <= 0.0 {
            continue;
        }
        if d >= left {
            out.push(w[0].lerp(w[1], left / d));
            break;
        }
        out.push(w[1]);
        left -= d;
    }
    out
}

/// sRGB -> OKLab (Björn Ottosson's matrices).
fn oklab(c: Color) -> [f32; 4] {
    let l = |v: f32| {
        let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (l(c.r), l(c.g), l(c.b));
    let x = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let y = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let z = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * x + 0.793_617_8 * y - 0.004_072_047 * z,
        1.977_998_5 * x - 2.428_592_2 * y + 0.450_593_7 * z,
        0.025_904_037 * x + 0.782_771_77 * y - 0.808_675_77 * z,
        0.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_stops_at_the_fraction_asked_for() {
        let pts = [
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(100.0, 100.0),
        ];
        let s = Stroke::new(&pts, 4.0, 0.75, false).expect("drawn");
        assert_eq!(s.path, vec![pts[0], pts[1], Vec2::new(100.0, 50.0)]);
        assert!(Stroke::new(&pts, 4.0, 0.0, false).is_none());
        assert!(Stroke::new(&pts, 4.0, f32::NAN, true).is_none());
        assert!(Stroke::new(&[], 4.0, 1.0, true).is_none());
        // A single point is a dot, and a line without length has no direction for a head.
        let dot = Stroke::new(&[pts[1]; 3], 4.0, 1.0, true).expect("dot");
        assert!(dot.head.is_none() && dot.path.len() == 2);
    }

    #[test]
    fn the_head_points_along_the_end_of_the_line() {
        let pts = [
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(100.0, 100.0),
        ];
        let h = Stroke::new(&pts, 4.0, 1.0, true)
            .and_then(|s| s.head)
            .expect("head");
        assert_eq!(h.tip, pts[2]);
        assert!(h.dir.0.abs() < 1e-3 && h.dir.1 > 0.999);
    }

    #[test]
    fn tilt_keeps_the_centre_and_takes_the_right_side_away() {
        let c = Vec2::new(200.0, 100.0);
        let rows = tilt_rows(
            Vec2::new(30.0, 0.0),
            c,
            1.0,
            Xf {
                s: 1.0,
                t: Vec2::ZERO,
            },
        );
        let at = |x: f32, y: f32| {
            let d = |r: [f32; 4]| r[0] * x + r[1] * y + r[2];
            Vec2::new(d(rows[0]) / d(rows[2]), d(rows[1]) / d(rows[2]))
        };
        assert!(at(100.0, 50.0).dist(Vec2::new(100.0, 50.0)) < 1e-3);
        let height = |x| at(x, 100.0).y - at(x, 0.0).y;
        assert!(
            height(200.0) < 95.0 && height(0.0) > 105.0,
            "{} {}",
            height(200.0),
            height(0.0)
        );
        let rows = tilt_rows(
            Vec2::new(0.0, 30.0),
            c,
            1.0,
            Xf {
                s: 1.0,
                t: Vec2::ZERO,
            },
        );
        let w = |y: f32| rows[2][0] * 100.0 + rows[2][1] * y + rows[2][2];
        assert!(
            w(0.0) > 1.0 && w(100.0) < 1.0,
            "a positive angle takes the top away"
        );
    }

    #[test]
    fn what_is_seen_of_a_tilted_sheet_is_what_lands_on_the_picture() {
        let here = Xf {
            s: 1.0,
            t: Vec2::ZERO,
        };
        let c = Vec2::new(200.0, 100.0);
        let rows = tilt_rows(Vec2::new(20.0, -15.0), c, 1.0, here);
        let screen = Rect::new(0.0, 0.0, 200.0, 100.0);
        let seen = seen_through(&rows, screen).expect("no horizon");
        let mut land = Rect::new(100.0, 50.0, 0.0, 0.0);
        for (x, y) in corners_of(seen) {
            let d = |r: [f32; 4]| r[0] * x as f32 + r[1] * y as f32 + r[2];
            let p = Rect::new(d(rows[0]) / d(rows[2]), d(rows[1]) / d(rows[2]), 0.0, 0.0);
            land = join(land, p);
        }
        assert_eq!(
            cut(land, screen),
            screen,
            "a part that is seen is missing: {land:?}"
        );
        assert!(land.w < 400.0 && land.h < 200.0, "{land:?}");
        assert!(lands_near(&rows, seen));
        // Far to the left of a sheet whose left side comes closer: behind the eye.
        let steep = tilt_rows(Vec2::new(75.0, 0.0), c, 1.0, here);
        assert!(!lands_near(&steep, Rect::new(-1e6, 0.0, 200.0, 100.0)));
    }
}
