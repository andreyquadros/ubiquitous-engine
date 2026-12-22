//! Geometry and pixel layouts. No system call here, so this file is tested on every system
//! (`tests/windows_pure.rs`).

/// Rounded down to even: 4:2:0 has 2x2 chroma, and encoders refuse odd sizes.
pub fn even(v: u32) -> u32 {
    (v & !1).max(2)
}

/// Rectangle in physical pixels. Positions may be negative: left of the main monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}
impl PxRect {
    pub const fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x.saturating_add_unsigned(self.w)
    }
    pub fn bottom(&self) -> i32 {
        self.y.saturating_add_unsigned(self.h)
    }
    /// The part inside a `w` x `h` picture, with an even size of at least 2x2.
    pub fn clamp_to(&self, w: u32, h: u32) -> PxRect {
        let axis = |at: i32, end: i32, size: u32| {
            let size = size.clamp(2, i32::MAX as u32) as i32;
            let a = at.clamp(0, size - 2);
            let b = end.clamp(a + 2, size);
            (a, even((b - a) as u32))
        };
        let (x, w) = axis(self.x, self.right(), w);
        let (y, h) = axis(self.y, self.bottom(), h);
        PxRect { x, y, w, h }
    }
}

/// Fit of `src` inside `dst` keeping its shape, centred and even: a window that changes size during the
/// recording, whose picture size cannot change.
pub fn letterbox(src: (u32, u32), dst: (u32, u32)) -> PxRect {
    let (sw, sh) = (src.0.max(1) as u64, src.1.max(1) as u64);
    let (dw, dh) = (dst.0 as u64, dst.1 as u64);
    let (w, h) = if sw * dh >= dw * sh {
        (dw, dw * sh / sw)
    } else {
        (dh * sw / sh, dh)
    };
    let (w, h) = (even(w as u32).min(dst.0), even(h as u32).min(dst.1));
    PxRect {
        x: (((dst.0 - w) / 2) & !1) as i32,
        y: (((dst.1 - h) / 2) & !1) as i32,
        w,
        h,
    }
}

/// Largest size that H.264 level 5.2 takes, keeping the shape: 36,864 macroblocks and 4096 pixels a side, which is
/// also the limit of the hardware encoders. Idea from openscreen (MIT).
pub fn fit_h264(w: u32, h: u32, fps: u32) -> (u32, u32) {
    let (w, h) = (even(w), even(h));
    let blocks = |w: u32, h: u32| w.div_ceil(16) as u64 * h.div_ceil(16) as u64;
    if w <= 4096 && h <= 4096 && blocks(w, h) <= 36_864 {
        return (w, h);
    }
    let cap = 36_864u64.min(2_073_600 / fps.max(1) as u64).max(1);
    let area = w as f64 * h as f64;
    let mut k = (4096.0 / w as f64)
        .min(4096.0 / h as f64)
        .min((cap as f64 * 256.0 / area).sqrt());
    loop {
        let r = |v: u32| (((v as f64 * k) / 2.0).round() as u32 * 2).max(2);
        if blocks(r(w), r(h)) <= cap {
            return (r(w), r(h));
        }
        k *= 0.999;
    }
}

/// Size of a decoded picture whose longest side is at most `max`.
pub fn fit(w: u32, h: u32, max: Option<u32>) -> (u32, u32) {
    match max {
        Some(m) if m > 0 && w.max(h) > m => {
            let k = m as f64 / w.max(h) as f64;
            let f = |v: u32| (((v as f64 * k / 2.0).round() as u32) * 2).max(2);
            (f(w), f(h))
        }
        _ => (w, h),
    }
}

/// Mean rate for screen content, about 0.14 bit per pixel at 60 frames a second.
pub fn suggested_bitrate(w: u32, h: u32, fps: u32) -> u32 {
    (w as f64 * h as f64 * (fps.max(1) as f64).sqrt() * 1.1).clamp(4e6, 60e6) as u32
}

/// BGRA (sRGB, full range) to packed NV12 (BT.709, limited range), nearest neighbour when `out` has another size.
/// The way out when the graphics card has no video processor (virtual machines). `dr` is where the picture goes; the
/// rest is black. False when `bgra` is too short or a size is odd.
pub fn bgra_to_nv12(
    bgra: &[u8],
    stride: usize,
    (sw, sh): (u32, u32),
    (w, h): (u32, u32),
    dr: PxRect,
    out: &mut Vec<u8>,
) -> bool {
    let (sw, sh, w, h) = (sw as usize, sh as usize, w as usize, h as usize);
    let (dx, dy, dw, dh) = (dr.x as usize, dr.y as usize, dr.w as usize, dr.h as usize);
    let odd = |v: usize| !v.is_multiple_of(2);
    if sw == 0 || sh == 0 || stride < sw * 4 || bgra.len() < stride * (sh - 1) + sw * 4 {
        return false;
    }
    if [w, h, dx, dy, dw, dh].into_iter().any(odd) || dr.x < 0 || dr.y < 0 || dx + dw > w || dy + dh > h {
        return false;
    }
    out.clear();
    out.resize(w * h, 16);
    out.resize(w * h * 3 / 2, 128);
    if dw == 0 || dh == 0 {
        return true;
    }
    let cols: Vec<usize> = (0..dw).map(|x| x * sw / dw * 4).collect();
    let row = |y: usize| &bgra[y * sh / dh * stride..][..sw * 4];
    let (luma, chroma) = out.split_at_mut(w * h);
    for y in 0..dh {
        let r = row(y);
        for (o, &c) in luma[(dy + y) * w + dx..][..dw].iter_mut().zip(&cols) {
            let (b, g, r) = (r[c] as i32, r[c + 1] as i32, r[c + 2] as i32);
            *o = (16 + ((11966 * r + 40254 * g + 4064 * b + 32768) >> 16)) as u8;
        }
    }
    for y in (0..dh).step_by(2) {
        let (a, c) = (row(y), row(y + 1));
        let line = &mut chroma[(dy + y) / 2 * w + dx..][..dw];
        for (o, x) in line.chunks_exact_mut(2).zip(cols.chunks_exact(2)) {
            let s =
                |k: usize| a[x[0] + k] as i32 + a[x[1] + k] as i32 + c[x[0] + k] as i32 + c[x[1] + k] as i32;
            let (b, g, r) = (s(0), s(1), s(2));
            o[0] = (128 + ((-6596 * r - 22189 * g + 28785 * b + 131072) >> 18)) as u8;
            o[1] = (128 + ((28785 * r - 26145 * g - 2640 * b + 131072) >> 18)) as u8;
        }
    }
    true
}

/// Kr and Kb of a matrix.
fn weights(m: crate::Matrix) -> (f64, f64) {
    match m {
        crate::Matrix::Bt601 => (0.299, 0.114),
        crate::Matrix::Bt709 => (0.2126, 0.0722),
        crate::Matrix::Bt2020 => (0.2627, 0.0593),
    }
}
/// Brings packed NV12 to BT.709 limited range, in place. Cameras speak BT.601 or full range, and the file says
/// BT.709: skin would turn greenish.
pub fn to_bt709(y: &mut [u8], uv: &mut [u8], w: u32, from: crate::ColorSpace) {
    if from == crate::ColorSpace::default() || w < 2 {
        return;
    }
    let (kr, kb) = weights(from.matrix);
    let (sy, sc, black) = if from.full_range {
        (255.0, 255.0, 0)
    } else {
        (219.0, 224.0, 16)
    };
    let (qr, qb) = weights(crate::Matrix::Bt709);
    let rgb = |y: f64, cb: f64, cr: f64| {
        let (r, b) = (y + 2.0 * (1.0 - kr) * cr, y + 2.0 * (1.0 - kb) * cb);
        (r, (y - kr * r - kb * b) / (1.0 - kr - kb), b)
    };
    // The whole conversion is linear, so where the three axes land says everything.
    let axis = |a: f64, b: f64, c: f64| {
        let (r, g, b) = rgb(a, b, c);
        let y = qr * r + (1.0 - qr - qb) * g + qb * b;
        [
            219.0 * y,
            224.0 * (b - y) / (2.0 * (1.0 - qb)),
            224.0 * (r - y) / (2.0 * (1.0 - qr)),
        ]
        .map(|v| (v * 65536.0).round() as i32)
    };
    let (ky, ku, kv) = (
        axis(1.0 / sy, 0.0, 0.0),
        axis(0.0, 1.0 / sc, 0.0),
        axis(0.0, 0.0, 1.0 / sc),
    );
    let w = w as usize & !1;
    let clip = |v: i32, base: i32| (base + ((v + 32768) >> 16)).clamp(0, 255) as u8;
    for (rows, colours) in y.chunks_mut(w * 2).zip(uv.chunks_mut(w)) {
        let (a, b) = rows.split_at_mut(w.min(rows.len()));
        for ((a, b), c) in a
            .chunks_exact_mut(2)
            .zip(b.chunks_exact_mut(2))
            .zip(colours.chunks_exact_mut(2))
        {
            let (u, v) = (c[0] as i32 - 128, c[1] as i32 - 128);
            let shift = ku[0] * u + kv[0] * v;
            for p in a.iter_mut().chain(b) {
                *p = clip(ky[0] * (*p as i32 - black) + shift, 16);
            }
            // The Y axis has no colour in either matrix.
            c[0] = clip(ku[1] * u + kv[1] * v, 128);
            c[1] = clip(ku[2] * u + kv[2] * v, 128);
        }
    }
}

/// Where the planes are in the memory of a decoded surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    pub pitch: usize,
    /// ALLOCATED rows (1088 for 1080p): the colour plane starts after them, not after the visible height.
    pub rows: usize,
}
impl Surface {
    /// `declared` is the height of the media type. Decoders are free to pad more than they declare, and then only the
    /// length of the buffer tells where the colours start.
    pub fn from_len(len: usize, pitch: usize, declared: usize) -> Option<Surface> {
        if pitch == 0 {
            return None;
        }
        let rows = len / pitch * 2 / 3;
        // Only whole blocks in an exact 4:2:0 layout are evidence; any other surplus is just padding at the end.
        let exact = rows.is_multiple_of(16) && pitch * rows * 3 / 2 == len;
        let rows = if exact && rows >= declared { rows } else { declared };
        (rows >= 2 && len / pitch >= rows + rows / 2).then_some(Surface { pitch, rows })
    }
}

/// Copies the visible part of an NV12 surface to packed planes. False when it does not fit in `src`.
pub fn copy_nv12(src: &[u8], s: Surface, crop: PxRect, y: &mut Vec<u8>, uv: &mut Vec<u8>) -> bool {
    y.clear();
    uv.clear();
    if crop.x < 0 || crop.y < 0 || crop.w < 2 || crop.h < 2 {
        return false;
    }
    let (cx, cy) = (crop.x as usize & !1, crop.y as usize & !1);
    let (w, h) = (crop.w as usize & !1, crop.h as usize & !1);
    if cx + w > s.pitch || cy + h > s.rows || src.len() < (s.rows + (cy + h) / 2 - 1) * s.pitch + cx + w {
        return false;
    }
    y.reserve_exact(w * h);
    uv.reserve_exact(w * h / 2);
    for r in cy..cy + h {
        y.extend_from_slice(&src[r * s.pitch + cx..][..w]);
    }
    for r in s.rows + cy / 2..s.rows + (cy + h) / 2 {
        uv.extend_from_slice(&src[r * s.pitch + cx..][..w]);
    }
    true
}

/// Packs planes that may have padded rows into `out` (`w * h * 3 / 2` bytes). False when a plane is too short.
pub fn pack_nv12(
    (y, y_stride): (&[u8], usize),
    (uv, uv_stride): (&[u8], usize),
    (w, h): (usize, usize),
    out: &mut [u8],
) -> bool {
    let enough =
        |len: usize, stride: usize, rows: usize| rows > 0 && stride >= w && len >= stride * (rows - 1) + w;
    if w == 0 || !enough(y.len(), y_stride, h) || !enough(uv.len(), uv_stride, h / 2) {
        return false;
    }
    if out.len() != w * h * 3 / 2 {
        return false;
    }
    let (oy, ouv) = out.split_at_mut(w * h);
    for (o, i) in oy.chunks_exact_mut(w).zip(y.chunks(y_stride)) {
        o.copy_from_slice(&i[..w]);
    }
    for (o, i) in ouv.chunks_exact_mut(w).zip(uv.chunks(uv_stride)) {
        o.copy_from_slice(&i[..w]);
    }
    true
}

/// Turns packed NV12 planes clockwise. Returns the new size; angles other than 90, 180 and 270 change nothing.
pub fn rotate_nv12(w: u32, h: u32, y: &mut Vec<u8>, uv: &mut Vec<u8>, degrees: u32) -> (u32, u32) {
    let (wu, hu) = (w as usize, h as usize);
    if wu < 2 || hu < 2 || y.len() != wu * hu || uv.len() != wu * hu / 2 {
        return (w, h);
    }
    match degrees {
        90 | 270 => {
            *y = turn::<1>(y, wu, hu, degrees == 90);
            *uv = turn::<2>(uv, wu / 2, hu / 2, degrees == 90);
            (h, w)
        }
        180 => {
            y.reverse();
            uv.reverse();
            // Reversing the bytes also swapped U and V.
            uv.chunks_exact_mut(2).for_each(|p| p.swap(0, 1));
            (w, h)
        }
        _ => (w, h),
    }
}
/// `N` bytes per pixel. In blocks, because walking a whole column misses the cache at every pixel.
fn turn<const N: usize>(src: &[u8], w: usize, h: usize, clockwise: bool) -> Vec<u8> {
    const B: usize = 32;
    let mut out = vec![0; w * h * N];
    for by in (0..h).step_by(B) {
        for bx in (0..w).step_by(B) {
            for y in by..(by + B).min(h) {
                for x in bx..(bx + B).min(w) {
                    let (ox, oy) = if clockwise { (h - 1 - y, x) } else { (y, w - 1 - x) };
                    let (o, i) = ((oy * h + ox) * N, (y * w + x) * N);
                    out[o..o + N].copy_from_slice(&src[i..i + N]);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_colours_become_bt709() {
        use crate::{ColorSpace, Matrix};
        // The colours of SMPTE bars (75%) as ITU-R BT.601 and BT.709 write them: Y, Cb, Cr.
        let bars = [
            ([180, 128, 128], [180, 128, 128]),
            ([162, 44, 142], [168, 44, 136]),
            ([131, 156, 44], [145, 147, 44]),
            ([112, 72, 58], [134, 63, 52]),
            ([84, 184, 198], [63, 193, 204]),
            ([65, 100, 212], [51, 109, 212]),
            ([35, 212, 114], [28, 212, 120]),
        ];
        for (sd, hd) in bars {
            let (mut y, mut uv) = (vec![sd[0]; 16], [sd[1], sd[2]].repeat(4));
            let from = ColorSpace {
                matrix: Matrix::Bt601,
                full_range: false,
            };
            to_bt709(&mut y, &mut uv, 4, from);
            for (got, want) in [y[0], uv[0], uv[1]].into_iter().zip(hd) {
                assert!(got.abs_diff(want as u8) <= 1, "{sd:?}: {got} for {want}");
            }
            assert!(y.iter().all(|v| *v == y[0]) && uv.chunks(2).all(|c| c == &uv[..2]));
        }
        // Full range: white is 255.
        let (mut y, mut uv) = (vec![255, 0, 255, 0], vec![128, 128]);
        let from = ColorSpace {
            matrix: Matrix::Bt709,
            full_range: true,
        };
        to_bt709(&mut y, &mut uv, 2, from);
        assert_eq!((y, uv), (vec![235, 16, 235, 16], vec![128, 128]));
        // Planes cut short do not panic.
        to_bt709(&mut [0; 3], &mut [0; 1], 4, from);
    }

    #[test]
    fn geometry() {
        assert_eq!(
            letterbox((1000, 1000), (1920, 1080)),
            PxRect::new(420, 0, 1080, 1080)
        );
        assert_eq!(
            letterbox((3840, 2160), (1920, 1080)),
            PxRect::new(0, 0, 1920, 1080)
        );
        let r = PxRect::new(-5, 10, 5000, 101).clamp_to(1920, 1080);
        assert_eq!(r, PxRect::new(0, 10, 1920, 100));
        // Hostile rectangles still give something valid.
        for r in [
            PxRect::new(i32::MIN, i32::MAX, u32::MAX, 0),
            PxRect::new(5000, 5000, 1, 1),
        ] {
            let c = r.clamp_to(1921, 1081);
            assert!(c.x >= 0 && c.right() <= 1921 && c.bottom() <= 1081 && c.w >= 2 && c.h >= 2);
            assert!(c.w % 2 == 0 && c.h % 2 == 0);
        }
        assert_eq!(fit_h264(3840, 2160, 60), (3840, 2160));
        assert_eq!(fit_h264(5120, 2160, 60), (4096, 1728));
        let (w, h) = fit_h264(1200, 7680, 60);
        assert!(h <= 4096 && (w as f64 / h as f64 - 1200.0 / 7680.0).abs() < 0.002);
        assert_eq!(fit(3840, 2160, Some(960)), (960, 540));
        assert_eq!(fit(640, 360, Some(960)), (640, 360));
    }

    #[test]
    fn colours_are_bt709_limited() {
        let px = |b, g, r| {
            let mut o = vec![];
            let bgra = [b, g, r, 255].repeat(4);
            assert!(bgra_to_nv12(
                &bgra,
                8,
                (2, 2),
                (2, 2),
                PxRect::new(0, 0, 2, 2),
                &mut o
            ));
            (o[0], o[4], o[5])
        };
        assert_eq!(px(255, 255, 255), (235, 128, 128));
        assert_eq!(px(0, 0, 0), (16, 128, 128));
        assert_eq!(px(0, 0, 255), (63, 102, 240)); // BT.601 would give 82, 90, 240
    }

    #[test]
    fn conversion_scales_and_paints_the_bars_black() {
        let mut o = vec![];
        let white = vec![255u8; 4 * 4 * 4];
        assert!(bgra_to_nv12(
            &white,
            16,
            (4, 4),
            (16, 8),
            PxRect::new(4, 0, 8, 8),
            &mut o
        ));
        assert_eq!((o[0], o[4], o[11], o[12]), (16, 235, 235, 16));
        assert!(o[128..].iter().all(|&v| v == 128));
        assert!(!bgra_to_nv12(
            &white[..40],
            16,
            (4, 4),
            (4, 4),
            PxRect::new(0, 0, 4, 4),
            &mut o
        ));
    }

    #[test]
    fn colours_start_after_the_allocated_rows() {
        // 4x4 visible in an 8x16 surface whose media type says 4 rows.
        let s = Surface::from_len(8 * 16 * 3 / 2, 8, 4).unwrap();
        assert_eq!(s, Surface { pitch: 8, rows: 16 });
        let mut b = vec![0u8; 8 * 16 * 3 / 2];
        b[8 * 16] = 77;
        let (mut y, mut uv) = (vec![], vec![]);
        assert!(copy_nv12(&b, s, PxRect::new(0, 0, 4, 4), &mut y, &mut uv));
        assert_eq!((y.len(), uv.len(), uv[0]), (16, 8, 77));
        // Loose bytes at the end are not rows.
        assert_eq!(Surface::from_len(8 * 6 * 3 / 2 + 5, 8, 6).unwrap().rows, 6);
        assert_eq!(Surface::from_len(8 * 8 * 3 / 2, 8, 6).unwrap().rows, 6);
        assert_eq!(Surface::from_len(100, 8, 1080), None);
        assert_eq!(Surface::from_len(100, 0, 2), None);
        assert!(!copy_nv12(
            &b[..180],
            s,
            PxRect::new(0, 0, 8, 16),
            &mut y,
            &mut uv
        ));
        assert!(!copy_nv12(&b, s, PxRect::new(2, 0, 8, 4), &mut y, &mut uv));
    }

    #[test]
    fn packing_honours_strides_and_refuses_short_planes() {
        let y: Vec<u8> = (0..5 * 4).collect(); // 4 rows of 4 + 1 of padding
        let uv: Vec<u8> = (100..100 + 6 * 2).collect();
        let mut o = vec![0; 24];
        assert!(pack_nv12((&y, 5), (&uv, 6), (4, 4), &mut o));
        assert_eq!(&o[..8], &[0, 1, 2, 3, 5, 6, 7, 8]);
        assert_eq!(&o[16..], &[100, 101, 102, 103, 106, 107, 108, 109]);
        // The last row may come without its padding, but not incomplete.
        assert!(pack_nv12((&y[..19], 5), (&uv, 6), (4, 4), &mut o));
        assert!(!pack_nv12((&y[..18], 5), (&uv, 6), (4, 4), &mut o));
        assert!(!pack_nv12((&y, 3), (&uv, 6), (4, 4), &mut o));
        assert!(!pack_nv12((&y, 0), (&uv, 0), (4, 4), &mut o));
    }

    #[test]
    fn turning_clockwise() {
        let y0: Vec<u8> = (0..8).collect(); // 4x2
        let uv0 = vec![1, 2, 3, 4];
        let (mut y, mut uv) = (y0.clone(), uv0.clone());
        assert_eq!(rotate_nv12(4, 2, &mut y, &mut uv, 90), (2, 4));
        assert_eq!((&y[..], &uv[..]), (&[4, 0, 5, 1, 6, 2, 7, 3][..], &uv0[..]));
        assert_eq!(rotate_nv12(2, 4, &mut y, &mut uv, 270), (4, 2));
        assert_eq!((&y, &uv), (&y0, &uv0));
        assert_eq!(rotate_nv12(4, 2, &mut y, &mut uv, 180), (4, 2));
        assert_eq!((&y[..2], &uv[..]), (&[7, 6][..], &[3, 4, 1, 2][..]));
    }
}
