//! GPU compositor: draws a `takeo_core::scene::Frame` into a texture. The same code serves the preview (on the
//! interface's own device) and the export (on its own thread, with the result converted to NV12 on the GPU).
//!
//! How the ambiguous corners of the contract are read here:
//! - a group is scaled around the centre of the canvas, moved by its offset, exposed (motion blur), cut by `clip`,
//!   tilted together with that clip, and faded, in this order. So `clip`, `pan` and `center` are in the coordinates
//!   that the group is placed in, not in its own scaled ones: a camera can move behind a fixed window;
//! - positive tilts take the right side (x) and the top (y) away, as `rotateY` and `rotateX` do in CSS;
//! - shadows are not drawn under the shape that casts them, so they do not darken a translucent one.

mod atlas;
mod cursor;
mod gpu;
mod media;
mod paint;
mod pipes;
mod readback;
mod text;

pub use gpu::Gpu;
pub use text::measure;

use gpu::{LostFlag, Scopes};
use paint::{Painter, Recorder};
use pipes::{Inst, Pipe, Pipes, Pool, Surface, TARGET};
use readback::Ring;
use std::path::PathBuf;
use std::sync::Arc;
use takeo_core::geom::Vec2;
use takeo_core::scene::{Frame, VideoRef};
use takeo_media::Nv12Frame;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("nenhuma placa de vídeo compatível: {0}")]
    NoGpu(String),
    /// The driver was updated, restarted or removed the device. A new `Gpu` and a new `Renderer` are needed.
    #[error("a placa de vídeo parou de responder")]
    DeviceLost,
    #[error("{0}")]
    Gpu(String),
}

/// Where the renderer finds the pixels of a `VideoRef`. `None` draws nothing in its place.
pub trait FrameSource {
    fn frame(&mut self, r: &VideoRef) -> Option<Arc<Nv12Frame>>;
}

pub struct RendererOptions {
    /// Folder that relative image paths refer to.
    pub base: PathBuf,
}

/// Keeps pipelines, fonts, text and image caches between frames. One per thread.
pub struct Renderer {
    gpu: Gpu,
    lost: LostFlag,
    pipes: Pipes,
    pool: Pool,
    images: media::Images,
    videos: media::Videos,
    cursors: cursor::Cursors,
    atlas: atlas::Atlas,
    blurs: paint::Blurs,
    root: Option<Surface>,
    insts: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    ring: Ring,
}

impl Renderer {
    pub fn new(gpu: Gpu, opts: RendererOptions) -> Result<Self, RenderError> {
        let lost = LostFlag::watch(&gpu.device);
        lost.poll(&gpu)?;
        let scopes = Scopes::open(&gpu.device);
        let pipes = Pipes::new(&gpu.device);
        scopes.close()?;
        Ok(Self {
            lost,
            pipes,
            pool: Pool::default(),
            images: media::Images::new(opts.base),
            videos: media::Videos::default(),
            cursors: cursor::Cursors::default(),
            atlas: atlas::Atlas::default(),
            blurs: paint::Blurs::default(),
            root: None,
            insts: None,
            ring: Ring::default(),
            gpu,
        })
    }

    /// Reads image files again the next time they are drawn, for when one was replaced under the same name.
    pub fn forget_images(&mut self) {
        self.images.forget();
        self.blurs.clear();
    }

    /// The commands that draw into the renderer's own texture (`Rgba8Unorm`, sRGB-encoded values, opaque), and that
    /// texture. `Gpu::submit` has to have them before the next call, which changes what they draw from. The texture
    /// stays the same while the size does, so the interface only has to register it again when the size changes. A
    /// landscape that is not open yet is drawn from its thumbnail.
    pub fn render(
        &mut self,
        frame: &Frame,
        src: &mut dyn FrameSource,
    ) -> Result<(wgpu::CommandBuffer, &wgpu::Texture), RenderError> {
        self.images.wait = false;
        self.draw(frame, src)
    }
    /// What the last `render` drew from a thumbnail can be drawn sharp now.
    pub fn needs_repaint(&self) -> bool {
        self.images.sharper()
    }
    fn draw(
        &mut self,
        frame: &Frame,
        src: &mut dyn FrameSource,
    ) -> Result<(wgpu::CommandBuffer, &wgpu::Texture), RenderError> {
        let commands = self.guarded(|r| Ok(r.record(frame, src, None)?.finish()))?;
        match &self.root {
            Some(root) => Ok((commands, &root.texture)),
            None => Err(RenderError::Gpu("nada foi desenhado".into())),
        }
    }

    /// `render` + readback, for thumbnails, GIF and tests: tightly packed RGBA.
    pub fn render_rgba(&mut self, frame: &Frame, src: &mut dyn FrameSource) -> Result<Vec<u8>, RenderError> {
        self.images.wait = true;
        let commands = self.draw(frame, src)?.0;
        self.gpu.submit(commands)?;
        self.guarded(|r| match &r.root {
            Some(root) => readback::read_rgba(&r.gpu, &r.lost, &root.texture),
            None => Err(RenderError::Gpu("nada foi desenhado".into())),
        })
    }

    /// For the export: renders, converts to BT.709 limited NV12 on the GPU and queues the readback. Returns the
    /// oldest finished frame once the queue (3 deep) is full, so the GPU never waits for the CPU. `pts` comes
    /// back with its frame. Both sides must be even.
    pub fn render_nv12(
        &mut self,
        frame: &Frame,
        src: &mut dyn FrameSource,
        pts: i64,
    ) -> Result<Option<Nv12Frame>, RenderError> {
        let (w, h) = (frame.width, frame.height);
        if w % 2 != 0 || h % 2 != 0 {
            return Err(RenderError::Gpu(format!(
                "o vídeo precisa de largura e altura pares, não {w}×{h}"
            )));
        }
        self.check_size(frame)?;
        self.images.wait = true;
        let out = self.guarded(|r| {
            let planes = r.ring.planes(&r.gpu, (w, h));
            let encoder = r.record(frame, src, Some(&planes))?;
            r.ring.push(&r.gpu, encoder, pts);
            if r.ring.is_full() {
                r.ring.pop(&r.gpu, &r.lost)
            } else {
                Ok(None)
            }
        });
        if out.is_err() {
            self.ring.abandon();
        }
        out
    }

    /// Remaining frames of `render_nv12`, in order.
    pub fn flush_nv12(&mut self) -> Result<Vec<Nv12Frame>, RenderError> {
        let out = self.guarded(|r| {
            let mut out = vec![];
            while let Some(f) = r.ring.pop(&r.gpu, &r.lost)? {
                out.push(f);
            }
            Ok(out)
        });
        if out.is_err() {
            self.ring.abandon();
        }
        out
    }

    /// Turns the driver's complaints during `f` into an error.
    fn guarded<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, RenderError>) -> Result<T, RenderError> {
        self.lost.poll(&self.gpu)?;
        let scopes = Scopes::open(&self.gpu.device);
        let out = f(self);
        let raised = scopes.close();
        if out.is_err() || raised.is_err() {
            self.lost.poll(&self.gpu)?;
        }
        self.lost.check()?;
        let out = out?;
        raised.map(|()| out)
    }

    fn check_size(&self, frame: &Frame) -> Result<(), RenderError> {
        let max = self.gpu.device.limits().max_texture_dimension_2d;
        let (w, h) = (frame.width, frame.height);
        if w == 0 || h == 0 || w > max || h > max {
            return Err(RenderError::Gpu(format!(
                "tamanho de imagem inválido para esta placa: {w}×{h}"
            )));
        }
        Ok(())
    }

    /// Commands that draw `frame` into the root texture and, for the export, into the NV12 planes.
    fn record(
        &mut self,
        frame: &Frame,
        src: &mut dyn FrameSource,
        nv12: Option<&[wgpu::TextureView; 2]>,
    ) -> Result<wgpu::CommandEncoder, RenderError> {
        self.check_size(frame)?;
        let size = (frame.width, frame.height);
        if self.root.as_ref().is_none_or(|r| r.size != size) {
            self.root = Some(Surface::new(
                &self.gpu.device,
                &self.pipes,
                "frame",
                size,
                1,
                TARGET,
            ));
        }
        let Some(root) = &self.root else {
            return Err(RenderError::Gpu("nada foi desenhado".into()));
        };
        self.atlas.begin_frame();
        self.images.begin_frame(&self.gpu, &self.pipes);
        self.cursors.begin_frame();
        self.videos.begin_frame(&mut self.pool);
        self.blurs.begin_frame(&mut self.pool);
        let mut painter = Painter {
            gpu: &self.gpu,
            pipes: &self.pipes,
            pool: &mut self.pool,
            images: &mut self.images,
            videos: &mut self.videos,
            cursors: &mut self.cursors,
            atlas: &mut self.atlas,
            blurs: &mut self.blurs,
            src,
            rec: Recorder::default(),
            canvas: Vec2::new(size.0 as f32, size.1 as f32),
        };
        painter.frame(&frame.layers, root);
        let mut rec = painter.rec;
        self.pool.end_frame();

        if let Some([y, uv]) = nv12 {
            let half = (size.0 / 2, size.1 / 2);
            for (view, pipe, (w, h)) in [(y, Pipe::ToY, size), (uv, Pipe::ToUv, half)] {
                let (w, h) = (w as f32, h as f32);
                rec.fill(
                    view,
                    pipe,
                    &root.bind,
                    Inst {
                        rect: [0.0, 0.0, w, h],
                        tgt: [w, h, 0.0, 0.0],
                        ..Inst::default()
                    },
                );
            }
        }

        let d = &self.gpu.device;
        let bytes: &[u8] = bytemuck::cast_slice(&rec.insts);
        if self
            .insts
            .as_ref()
            .is_none_or(|(b, _)| b.size() < bytes.len() as u64)
        {
            let buffer = d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("insts"),
                size: (bytes.len() as u64).next_power_of_two().max(16 << 10),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("insts"),
                layout: &self.pipes.insts_l,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            self.insts = Some((buffer, bind));
        }
        let mut encoder = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        if let Some((buffer, bind)) = &self.insts {
            if !bytes.is_empty() {
                self.gpu.queue.write_buffer(buffer, 0, bytes);
            }
            rec.encode(&mut encoder, &self.pipes, bind);
        }
        Ok(encoder)
    }
}
