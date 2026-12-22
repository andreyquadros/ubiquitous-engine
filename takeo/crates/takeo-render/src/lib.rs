//! GPU compositor: draws a `takeo_core::scene::Frame` into a texture. The same code serves the preview (on the
//! interface's own device) and the export (on its own thread, with the result converted to NV12 on the GPU).

use std::path::PathBuf;
use std::sync::Arc;
use takeo_core::scene::{Frame, VideoRef};
use takeo_media::Nv12Frame;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("nenhuma placa de vídeo compatível: {0}")]
    NoGpu(String),
    #[error("{0}")]
    Gpu(String),
}

/// A shared wgpu device. Clones share it.
#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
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
    _gpu: Gpu,
}
impl Gpu {
    /// Opens the fastest adapter, without a window.
    pub fn headless() -> Result<Self, RenderError> {
        todo!()
    }
}
impl Renderer {
    pub fn new(_gpu: Gpu, _opts: RendererOptions) -> Result<Self, RenderError> {
        todo!()
    }
    /// Draws into the renderer's own texture (`Rgba8Unorm`, sRGB-encoded values, opaque) and returns it. It is
    /// valid until the next call.
    pub fn render(
        &mut self,
        _frame: &Frame,
        _src: &mut dyn FrameSource,
    ) -> Result<&wgpu::Texture, RenderError> {
        todo!()
    }
    /// `render` + readback, for thumbnails, GIF and tests: tightly packed RGBA.
    pub fn render_rgba(
        &mut self,
        _frame: &Frame,
        _src: &mut dyn FrameSource,
    ) -> Result<Vec<u8>, RenderError> {
        todo!()
    }
    /// For the export: renders, converts to BT.709 limited NV12 on the GPU and queues the readback. Returns the
    /// oldest finished frame once the queue (3 deep) is full, so the GPU never waits for the CPU. `pts` comes
    /// back with its frame.
    pub fn render_nv12(
        &mut self,
        _frame: &Frame,
        _src: &mut dyn FrameSource,
        _pts: i64,
    ) -> Result<Option<Nv12Frame>, RenderError> {
        todo!()
    }
    /// Remaining frames of `render_nv12`, in order.
    pub fn flush_nv12(&mut self) -> Result<Vec<Nv12Frame>, RenderError> {
        todo!()
    }
}
