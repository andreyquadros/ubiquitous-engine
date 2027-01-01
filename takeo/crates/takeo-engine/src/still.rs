//! One picture of a project, for lists and previews.

use crate::decode::Reader;
use crate::{ProjectDir, Result};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::Arc;
use takeo_core::model::Project;
use takeo_core::scene::{SceneContext, TelemetryMap, VideoRef};
use takeo_core::time::Us;
use takeo_media::{DecodeOptions, Nv12Frame};
use takeo_render::{FrameSource, Gpu, RenderError, Renderer, RendererOptions};

struct Direct<'a>(&'a ProjectDir, u32);
impl FrameSource for Direct<'_> {
    fn frame(&mut self, r: &VideoRef) -> Option<Arc<Nv12Frame>> {
        let opts = DecodeOptions {
            max_size: Some(self.1),
        };
        // A project whose recording was lost still has a cover: the rest of the picture.
        Reader::open(&self.0.resolve(&r.path), opts)
            .and_then(|mut d| d.at(r.t))
            .inspect_err(|e| tracing::debug!(path = %r.path, error = %e, "no frame for the thumbnail"))
            .ok()
            .flatten()
            .map(|s| s.frame)
    }
}

/// Opening the graphics card takes longer than drawing, and a list asks for many.
static RENDERER: Mutex<Option<(PathBuf, Renderer)>> = Mutex::new(None);

/// The picture of `project` at `t`, as `(width, height, RGBA)`, with the longer side equal to `max_side`. Takes a
/// moment (opens the video, draws): call it from a worker thread.
pub fn thumbnail(dir: &ProjectDir, project: &Project, t: Us, max_side: u32) -> Result<(u32, u32, Vec<u8>)> {
    let max_side = max_side.clamp(16, 4096);
    let (w, h) = project.output_size(1080);
    let k = max_side as f64 / w.max(h) as f64;
    let even = |v: u32| ((v as f64 * k / 2.0).round() as u32 * 2).max(2);
    let (w, h) = (even(w), even(h));
    let telemetry: TelemetryMap = dir
        .telemetry(project, &mut |w| tracing::debug!("{w}"))
        .into_iter()
        .map(|(id, t)| (id, Arc::new(t)))
        .collect();
    let ctx = SceneContext::new(Arc::new(project.clone()), &telemetry);
    let frame = ctx.frame(t, w, h, true);
    let mut src = Direct(dir, max_side.max(640));

    let mut kept = RENDERER.lock();
    let again = kept.take().filter(|(base, _)| *base == dir.dir);
    if let Some((base, mut r)) = again {
        // The person may have replaced the background or the logo.
        r.forget_images();
        match r.render_rgba(&frame, &mut src) {
            Ok(px) => {
                *kept = Some((base, r));
                return Ok((w, h, px));
            }
            // The driver restarted since the last time.
            Err(RenderError::DeviceLost) => {}
            Err(e) => return Err(e.into()),
        }
    }
    let mut r = Renderer::new(
        Gpu::headless()?,
        RendererOptions {
            base: dir.dir.clone(),
        },
    )?;
    let px = r.render_rgba(&frame, &mut src)?;
    *kept = Some((dir.dir.clone(), r));
    Ok((w, h, px))
}
