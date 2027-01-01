//! What the camera sees, for the person to look at.

use crate::common::{small_rgb, small_yuv, Plane, Small};
use objc2::rc::autoreleasepool;
use objc2_core_video::*;
use takeo_media::apple::{matrix, HeldBuffer, Lock};
use takeo_media::ColorSpace;

fn plane<'a, const N: usize>(
    b: &'a Lock,
    i: usize,
    size: (usize, usize),
    step: usize,
    at: [usize; N],
) -> Option<Plane<'a, N>> {
    let (bytes, stride) = b.plane(i, size.0 * step, size.1)?;
    Some(Plane {
        bytes,
        stride,
        size,
        step,
        at,
    })
}

/// A picture in small. Takes some milliseconds, which the queue of the camera does not have.
pub fn small(picture: HeldBuffer) -> Option<Small> {
    autoreleasepool(|_| {
        let b = &*picture.0;
        let locked = Lock::new(b, CVPixelBufferLockFlags::ReadOnly).ok()?;
        let (w, h) = (CVPixelBufferGetWidth(b), CVPixelBufferGetHeight(b));
        let half = w.div_ceil(2);
        let format = CVPixelBufferGetPixelFormatType(b).to_be_bytes();
        let (y, uv) = match &format {
            b"420v" | b"420f" => (
                plane(&locked, 0, (w, h), 1, [0])?,
                plane(&locked, 1, (half, h.div_ceil(2)), 2, [0, 1])?,
            ),
            // Two pixels in four bytes.
            b"2vuy" => (
                plane(&locked, 0, (w, h), 2, [1])?,
                plane(&locked, 0, (half, h), 4, [0, 2])?,
            ),
            b"yuvs" => (
                plane(&locked, 0, (w, h), 2, [0])?,
                plane(&locked, 0, (half, h), 4, [1, 3])?,
            ),
            b"BGRA" => return small_rgb(plane(&locked, 0, (w, h), 4, [2, 1, 0, 3])?),
            _ => return None,
        };
        let color = ColorSpace {
            matrix: matrix(b, h as u32),
            full_range: &format == b"420f",
        };
        small_yuv(y, uv, color)
    })
}
