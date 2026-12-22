//! `Nv12Frame` <-> `CVPixelBuffer`. One copy in each direction, row by row only when the strides differ.

use super::apple::NV12;
use crate::planes::{copy_rows, plane_len};
use crate::*;
use objc2_core_foundation::CFString;
use objc2_core_video::*;
use std::ptr::null_mut;

struct Lock<'a>(&'a CVPixelBuffer, CVPixelBufferLockFlags);
impl<'a> Lock<'a> {
    fn new(b: &'a CVPixelBuffer, flags: CVPixelBufferLockFlags) -> Result<Self> {
        // SAFETY: `b` is alive; the matching unlock runs on drop with the same flags.
        match unsafe { CVPixelBufferLockBaseAddress(b, flags) } {
            0 => Ok(Self(b, flags)),
            e => Err(MediaError::Backend(format!("CVPixelBufferLockBaseAddress: {e}"))),
        }
    }
}
impl Drop for Lock<'_> {
    fn drop(&mut self) {
        // SAFETY: pairs the lock taken in `new`.
        unsafe { CVPixelBufferUnlockBaseAddress(self.0, self.1) };
    }
}

fn check_nv12(b: &CVPixelBuffer) -> Result<()> {
    if CVPixelBufferGetPixelFormatType(b) != NV12 || CVPixelBufferGetPlaneCount(b) != 2 {
        return Err(MediaError::Backend("formato de pixel inesperado".into()));
    }
    Ok(())
}
/// Bytes per picture row of plane `i`, which is at most its stride.
fn row_bytes(b: &CVPixelBuffer, i: usize) -> usize {
    CVPixelBufferGetWidthOfPlane(b, i) * (i + 1)
}

/// `source_height` is the height in the file: a scaled picture says nothing about the standard it follows.
pub fn to_frame(b: &CVPixelBuffer, pts: Us, source_height: u32) -> Result<Nv12Frame> {
    check_nv12(b)?;
    let _lock = Lock::new(b, CVPixelBufferLockFlags::ReadOnly)?;
    let plane = |i: usize| -> Result<(Vec<u8>, u32)> {
        let p = CVPixelBufferGetBaseAddressOfPlane(b, i) as *const u8;
        let (stride, rows) = (
            CVPixelBufferGetBytesPerRowOfPlane(b, i),
            CVPixelBufferGetHeightOfPlane(b, i),
        );
        let len = plane_len(stride, row_bytes(b, i), rows).filter(|_| stride >= row_bytes(b, i));
        let (Some(len), false) = (len, p.is_null()) else {
            return Err(MediaError::Backend("quadro sem dados".into()));
        };
        let mut v = Vec::with_capacity(stride * rows);
        // SAFETY: the buffer is locked and a plane spans `rows` rows of `stride` bytes; the padding after the
        // last row is not read, because nothing guarantees that it is mapped.
        v.extend_from_slice(unsafe { std::slice::from_raw_parts(p, len) });
        v.resize(stride * rows, 0);
        Ok((v, stride as u32))
    };
    let (y, y_stride) = plane(0)?;
    let (uv, uv_stride) = plane(1)?;
    Ok(Nv12Frame {
        width: CVPixelBufferGetWidth(b) as u32,
        height: CVPixelBufferGetHeight(b) as u32,
        pts,
        y,
        y_stride,
        uv,
        uv_stride,
        color: ColorSpace {
            matrix: matrix(b, source_height),
            full_range: false,
        },
    })
}

fn matrix(b: &CVPixelBuffer, source_height: u32) -> Matrix {
    // SAFETY: the mode is an optional out parameter; the constants belong to CoreVideo.
    let (a, bt601, bt2020) = unsafe {
        (
            b.attachment(kCVImageBufferYCbCrMatrixKey, null_mut()),
            kCVImageBufferYCbCrMatrix_ITU_R_601_4,
            kCVImageBufferYCbCrMatrix_ITU_R_2020,
        )
    };
    match a.and_then(|a| a.downcast::<CFString>().ok()) {
        Some(s) if *s == *bt601 => Matrix::Bt601,
        Some(s) if *s == *bt2020 => Matrix::Bt2020,
        Some(_) => Matrix::Bt709,
        // The convention of every player for files that do not say.
        None if source_height < 720 => Matrix::Bt601,
        None => Matrix::Bt709,
    }
}

/// Copies into a buffer nobody else is reading. The sizes must match.
pub fn fill(b: &CVPixelBuffer, f: &Nv12Frame) -> Result<()> {
    check_nv12(b)?;
    let _lock = Lock::new(b, CVPixelBufferLockFlags(0))?;
    for (i, (src, stride)) in [(&f.y, f.y_stride), (&f.uv, f.uv_stride)].into_iter().enumerate() {
        let p = CVPixelBufferGetBaseAddressOfPlane(b, i) as *mut u8;
        let (dst_stride, rows) = (
            CVPixelBufferGetBytesPerRowOfPlane(b, i),
            CVPixelBufferGetHeightOfPlane(b, i),
        );
        let len = plane_len(dst_stride, row_bytes(b, i), rows).filter(|_| dst_stride >= row_bytes(b, i));
        let (Some(len), false) = (len, p.is_null()) else {
            return Err(MediaError::Backend("quadro sem memória".into()));
        };
        // SAFETY: the buffer is locked for writing, comes fresh from our pool (no other reader), and `len`
        // covers `rows` rows without the padding of the last one.
        let dst = unsafe { std::slice::from_raw_parts_mut(p, len) };
        if !copy_rows(src, stride as usize, dst, dst_stride, row_bytes(b, i), rows) {
            return Err(MediaError::Backend(
                "quadro menor do que as suas dimensões".into(),
            ));
        }
    }
    Ok(())
}
