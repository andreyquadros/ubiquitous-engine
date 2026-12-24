use crate::gpu::LostFlag;
use crate::pipes::{texture, view, RGBA};
use crate::{Gpu, RenderError};
use std::collections::VecDeque;
use std::sync::mpsc;
use std::time::Duration;
use takeo_media::{ColorSpace, Matrix, Nv12Frame};
use wgpu::*;

struct Planes {
    size: (u32, u32),
    y: Texture,
    uv: Texture,
    views: [TextureView; 2],
}
struct Pending {
    buffer: Buffer,
    at: SubmissionIndex,
    done: mpsc::Receiver<Result<(), BufferAsyncError>>,
    size: (u32, u32),
    pts: i64,
}

/// Frames on their way from the GPU. Handing back the oldest only when three are waiting lets the GPU work while
/// the CPU encodes.
#[derive(Default)]
pub struct Ring {
    planes: Option<Planes>,
    free: Vec<Buffer>,
    busy: VecDeque<Pending>,
}

fn stride(row: u32) -> u32 {
    row.next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT)
}
fn copy(e: &mut CommandEncoder, t: &Texture, buffer: &Buffer, offset: u64, row: u32) {
    let layout = TexelCopyBufferLayout {
        offset,
        bytes_per_row: Some(stride(row)),
        rows_per_image: None,
    };
    e.copy_texture_to_buffer(
        t.as_image_copy(),
        TexelCopyBufferInfo { buffer, layout },
        t.size(),
    );
}
fn map(buffer: &Buffer) -> mpsc::Receiver<Result<(), BufferAsyncError>> {
    let (tx, rx) = mpsc::channel();
    buffer.slice(..).map_async(MapMode::Read, move |r| {
        // Nobody listens any more when the frame was abandoned.
        let _ = tx.send(r);
    });
    rx
}
/// A frame takes seconds only on a software adapter. A driver that hangs must not freeze the application.
const PATIENCE: Duration = Duration::from_secs(30);

/// Waits for one submission, not for the whole queue: waiting for everything would undo the ring.
fn wait(
    gpu: &Gpu,
    lost: &LostFlag,
    at: SubmissionIndex,
    done: &mpsc::Receiver<Result<(), BufferAsyncError>>,
) -> Result<(), RenderError> {
    let until = PollType::Wait {
        submission_index: Some(at),
        timeout: Some(PATIENCE),
    };
    lost.wait(gpu, until)?;
    // Another thread that asked the same device may have been told first, and passes it on a moment later.
    match done.recv_timeout(PATIENCE) {
        Ok(Ok(())) => Ok(()),
        _ => Err(RenderError::DeviceLost),
    }
}
/// Rows without the padding the GPU needs.
fn tight(data: &[u8], row: u32, rows: u32) -> Vec<u8> {
    let (row, rows) = (row as usize, rows as usize);
    let mut out = Vec::with_capacity(row * rows);
    for line in data.chunks(stride(row as u32) as usize).take(rows) {
        out.extend_from_slice(&line[..row]);
    }
    out
}

impl Ring {
    pub const DEPTH: usize = 3;

    /// Targets of the conversion to NV12 for this size.
    pub fn planes(&mut self, gpu: &Gpu, size: (u32, u32)) -> [TextureView; 2] {
        if let Some(p) = self.planes.as_ref().filter(|p| p.size == size) {
            return p.views.clone();
        }
        let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
        let y = texture(&gpu.device, "nv12 luma", size, 1, TextureFormat::R8Unorm, usage);
        let half = (size.0 / 2, size.1 / 2);
        let uv = texture(
            &gpu.device,
            "nv12 chroma",
            half,
            1,
            TextureFormat::Rg8Unorm,
            usage,
        );
        let views = [view(&y), view(&uv)];
        self.planes = Some(Planes {
            size,
            y,
            uv,
            views: views.clone(),
        });
        self.free.clear();
        views
    }
    /// Queues the copy of the planes. Submits `e`.
    pub fn push(&mut self, gpu: &Gpu, mut e: CommandEncoder, pts: i64) {
        let Some(p) = &self.planes else { return };
        let (w, h) = p.size;
        let luma = u64::from(stride(w)) * u64::from(h);
        let buffer = self.free.pop().unwrap_or_else(|| {
            gpu.device.create_buffer(&BufferDescriptor {
                label: Some("nv12 readback"),
                size: luma + luma / 2,
                usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        });
        copy(&mut e, &p.y, &buffer, 0, w);
        copy(&mut e, &p.uv, &buffer, luma, w);
        let at = gpu.queue.submit([e.finish()]);
        let done = map(&buffer);
        self.busy.push_back(Pending {
            buffer,
            at,
            done,
            size: p.size,
            pts,
        });
    }
    pub fn is_full(&self) -> bool {
        self.busy.len() >= Self::DEPTH
    }
    /// The oldest frame.
    pub fn pop(&mut self, gpu: &Gpu, lost: &LostFlag) -> Result<Option<Nv12Frame>, RenderError> {
        let Some(p) = self.busy.pop_front() else {
            return Ok(None);
        };
        wait(gpu, lost, p.at, &p.done)?;
        let (w, h) = p.size;
        let frame = {
            let data = p.buffer.slice(..).get_mapped_range();
            let data = data.map_err(|e| RenderError::Gpu(e.to_string()))?;
            let (y, uv) = data.split_at(stride(w) as usize * h as usize);
            Nv12Frame {
                width: w,
                height: h,
                pts: p.pts,
                y: tight(y, w, h),
                y_stride: w,
                uv: tight(uv, w, h / 2),
                uv_stride: w,
                color: ColorSpace {
                    matrix: Matrix::Bt709,
                    full_range: false,
                },
            }
        };
        p.buffer.unmap();
        if self.planes.as_ref().is_some_and(|q| q.size == p.size) {
            self.free.push(p.buffer);
        }
        Ok(Some(frame))
    }
    /// Forgets frames that will not be collected, for example after an error.
    pub fn abandon(&mut self) {
        self.busy.clear();
    }
}

/// Waits for `t` and returns its pixels, tightly packed.
pub fn read_rgba(gpu: &Gpu, lost: &LostFlag, t: &Texture) -> Result<Vec<u8>, RenderError> {
    debug_assert_eq!(t.format(), RGBA);
    let row = t.width() * 4;
    let buffer = gpu.device.create_buffer(&BufferDescriptor {
        label: Some("rgba readback"),
        size: u64::from(stride(row)) * u64::from(t.height()),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut e = gpu.device.create_command_encoder(&Default::default());
    copy(&mut e, t, &buffer, 0, row);
    let at = gpu.queue.submit([e.finish()]);
    let done = map(&buffer);
    wait(gpu, lost, at, &done)?;
    let data = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| RenderError::Gpu(e.to_string()))?;
    Ok(tight(&data, row, t.height()))
}
