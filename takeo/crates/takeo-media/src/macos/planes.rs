//! Pixel arithmetic of the macOS backend that needs no Apple framework, so it is tested on every system.

use crate::Nv12Frame;

/// Bytes of a plane with `rows` rows, or `None` when they do not fit in memory.
pub fn plane_len(stride: usize, row: usize, rows: usize) -> Option<usize> {
    match rows.checked_sub(1) {
        None => Some(0),
        Some(n) => stride.checked_mul(n)?.checked_add(row),
    }
}

/// Copies `rows` rows of `row` bytes between buffers with different strides. `false` (and nothing is copied)
/// when one of them is too short.
pub fn copy_rows(
    src: &[u8],
    src_stride: usize,
    dst: &mut [u8],
    dst_stride: usize,
    row: usize,
    rows: usize,
) -> bool {
    let fits = |len: usize, stride: usize| {
        stride >= row && plane_len(stride, row, rows).is_some_and(|need| len >= need)
    };
    if !fits(src.len(), src_stride) || !fits(dst.len(), dst_stride) {
        return false;
    }
    if row == 0 || rows == 0 {
        return true;
    }
    if src_stride == dst_stride {
        let n = src_stride * (rows - 1) + row;
        dst[..n].copy_from_slice(&src[..n]);
        return true;
    }
    for (d, s) in dst.chunks_mut(dst_stride).zip(src.chunks(src_stride)).take(rows) {
        d[..row].copy_from_slice(&s[..row]);
    }
    true
}

/// Clockwise quarter turns (0..=3) of a track's transform `[a b; c d]`. Mirroring and odd angles are ignored.
pub fn quarter_turns(a: f64, b: f64) -> u8 {
    ((b.atan2(a) / std::f64::consts::FRAC_PI_2).round() as i32).rem_euclid(4) as u8
}

/// Even size with the same shape whose longest side is at most `max`. Never enlarges.
pub fn fit_even(w: u32, h: u32, max: Option<u32>) -> (u32, u32) {
    let long = w.max(h).max(1);
    let k = max.map_or(1.0, |m| (m.max(2) as f64 / long as f64).min(1.0));
    let even = |v: u32| (((v as f64 * k / 2.0).round() as u32) * 2).max(2);
    (even(w), even(h))
}

/// Turns a picture clockwise: phones record sideways and leave a note in the file.
pub fn rotate(f: Nv12Frame, turns: u8) -> Nv12Frame {
    if turns.is_multiple_of(4) {
        return f;
    }
    let (w, h) = (f.width as usize, f.height as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let y = turn::<1>(&f.y, f.y_stride as usize, w, h, turns);
    let uv = turn::<2>(&f.uv, f.uv_stride as usize, cw, ch, turns);
    let (w, h, cw) = if turns % 2 == 1 { (h, w, ch) } else { (w, h, cw) };
    Nv12Frame {
        width: w as u32,
        height: h as u32,
        y,
        y_stride: w as u32,
        uv,
        uv_stride: cw as u32 * 2,
        ..f
    }
}

/// `N` bytes per pixel. In blocks, because reading a plane down its columns misses the cache on every pixel.
fn turn<const N: usize>(src: &[u8], stride: usize, w: usize, h: usize, turns: u8) -> Vec<u8> {
    const BLOCK: usize = 32;
    let (ow, oh) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; ow * oh * N];
    for by in (0..oh).step_by(BLOCK) {
        for bx in (0..ow).step_by(BLOCK) {
            for y in by..(by + BLOCK).min(oh) {
                for x in bx..(bx + BLOCK).min(ow) {
                    let (sx, sy) = match turns % 4 {
                        1 => (y, h - 1 - x),
                        2 => (w - 1 - x, h - 1 - y),
                        3 => (w - 1 - y, x),
                        _ => (x, y),
                    };
                    let (i, o) = (sy * stride + sx * N, (y * ow + x) * N);
                    if let (Some(s), Some(d)) = (src.get(i..i + N), out.get_mut(o..o + N)) {
                        d.copy_from_slice(s);
                    }
                }
            }
        }
    }
    out
}

/// Joins stamped chunks of decoded sound into one stream that starts at time 0. Values are stereo frames.
/// Gaps become silence and what precedes the start (or repeats) is skipped.
pub fn place(next: i64, at: i64, frames: usize) -> (usize, usize) {
    // Below 10 ms it is rounding of the container's clock, not a hole.
    const SLACK: i64 = 480;
    match at.saturating_sub(next) {
        d if d > SLACK => (d as usize, 0),
        d if d < -SLACK => (0, (d.unsigned_abs() as usize).min(frames)),
        _ => (0, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColorSpace;

    #[test]
    fn rows_are_copied_across_strides_and_short_buffers_refused() {
        let src = [1, 2, 3, 9, 4, 5, 6]; // stride 4, the last row without padding
        let mut dst = [0u8; 8];
        assert!(copy_rows(&src, 4, &mut dst, 5, 3, 2));
        assert_eq!(dst, [1, 2, 3, 0, 0, 4, 5, 6]);
        assert!(!copy_rows(&src[..6], 4, &mut dst, 5, 3, 2));
        assert!(!copy_rows(&src, 2, &mut dst, 5, 3, 2));
        assert!(!copy_rows(&src, 4, &mut dst[..7], 5, 3, 2));
        assert!(!copy_rows(&src, usize::MAX, &mut dst, 5, 3, 3));
        let mut same = [0u8; 7];
        assert!(copy_rows(&src, 4, &mut same, 4, 3, 2));
        assert_eq!((same[0], same[4], same[6]), (1, 4, 6));
    }

    #[test]
    fn a_quarter_turn_moves_the_top_left_corner_to_the_top_right() {
        // 4x2 picture, stride 5; chroma 2x1.
        let f = Nv12Frame {
            width: 4,
            height: 2,
            pts: 7,
            y: vec![1, 2, 3, 4, 0, 5, 6, 7, 8],
            y_stride: 5,
            uv: vec![10, 11, 20, 21],
            uv_stride: 4,
            color: ColorSpace::default(),
        };
        let r = rotate(f.clone(), 1);
        assert_eq!(
            (r.width, r.height, r.y_stride, r.uv_stride, r.pts),
            (2, 4, 2, 2, 7)
        );
        assert_eq!(r.y, [5, 1, 6, 2, 7, 3, 8, 4]);
        assert_eq!(r.uv, [10, 11, 20, 21]);
        let half = rotate(f.clone(), 2);
        assert_eq!(half.y, [8, 7, 6, 5, 4, 3, 2, 1]);
        assert_eq!(half.uv, [20, 21, 10, 11]);
        assert_eq!(rotate(f, 3).y, [4, 8, 3, 7, 2, 6, 1, 5]);
        assert_eq!(rotate(rotate(half, 1), 1).y, [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn transforms_become_quarter_turns() {
        assert_eq!(
            [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)].map(|(a, b)| quarter_turns(a, b)),
            [0, 1, 2, 3]
        );
        assert_eq!(quarter_turns(f64::NAN, 0.0), 0);
    }

    #[test]
    fn sizes_shrink_keep_the_shape_and_stay_even() {
        assert_eq!(fit_even(3840, 2160, Some(1280)), (1280, 720));
        assert_eq!(fit_even(1080, 1920, Some(960)), (540, 960));
        assert_eq!(fit_even(640, 360, Some(1280)), (640, 360));
        assert_eq!(fit_even(853, 481, None), (854, 482));
        assert_eq!(fit_even(4000, 3, Some(100)), (100, 2));
        assert_eq!(fit_even(0, 0, Some(0)), (2, 2));
    }

    #[test]
    fn sound_chunks_are_aligned_to_time_zero() {
        assert_eq!(place(0, -2112, 1024), (0, 1024)); // all of it is encoder delay
        assert_eq!(place(0, -600, 1024), (0, 600));
        assert_eq!(place(0, 48_000, 1024), (48_000, 0));
        assert_eq!(place(1024, 1025, 1024), (0, 0));
        assert_eq!(place(i64::MAX, i64::MIN, 10), (0, 10));
    }
}
