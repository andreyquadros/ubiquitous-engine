//! Between RGBA and NV12 on the processor. The renderer does this on the GPU; here it serves thumbnails, the GIF,
//! the demonstration take and the tests.

use crate::*;

/// Fixed-point weights with 16 fractional bits: luma of red and blue for each matrix.
fn weights(m: Matrix) -> (f32, f32) {
    match m {
        Matrix::Bt709 => (0.2126, 0.0722),
        Matrix::Bt601 => (0.299, 0.114),
        Matrix::Bt2020 => (0.2627, 0.0593),
    }
}

/// BT.709 limited range, what `Encoder` takes. `rgba` is tightly packed; alpha is ignored. Sizes must be even.
pub fn rgba_to_nv12(rgba: &[u8], width: u32, height: u32, pts: Us) -> Result<Nv12Frame> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || w % 2 != 0 || h % 2 != 0 || rgba.len() != w * h * 4 {
        return Err(MediaError::Unsupported(format!("imagem de {width}x{height}")));
    }
    let (kr, kb) = weights(Matrix::Bt709);
    let kg = 1.0 - kr - kb;
    let fix = |v: f32| (v * 65536.0).round() as i32;
    let ys = 219.0 / 255.0;
    let (yr, yg, yb) = (fix(kr * ys), fix(kg * ys), fix(kb * ys));
    let cs = 224.0 / 255.0;
    // Four pixels are added before scaling, hence the quarter.
    let (ub, vr) = (0.5 * cs / 4.0, 0.5 * cs / 4.0);
    let (ur, ug) = (-kr / (1.0 - kb) * ub, -kg / (1.0 - kb) * ub);
    let (vg, vb) = (-kg / (1.0 - kr) * vr, -kb / (1.0 - kr) * vr);
    let (ur, ug, ub) = (fix(ur), fix(ug), fix(ub));
    let (vr, vg, vb) = (fix(vr), fix(vg), fix(vb));
    let mut y = vec![0u8; w * h];
    let mut uv = vec![0u8; w * h / 2];
    for ((src, y), uv) in rgba
        .chunks_exact(w * 8)
        .zip(y.chunks_exact_mut(w * 2))
        .zip(uv.chunks_exact_mut(w))
    {
        for (p, o) in src.chunks_exact(4).zip(y.iter_mut()) {
            let v = yr * p[0] as i32 + yg * p[1] as i32 + yb * p[2] as i32;
            *o = ((v + (16 << 16) + 32768) >> 16) as u8;
        }
        let (a, b) = src.split_at(w * 4);
        for ((a, b), o) in a
            .chunks_exact(8)
            .zip(b.chunks_exact(8))
            .zip(uv.chunks_exact_mut(2))
        {
            let s = |c: usize| a[c] as i32 + a[c + 4] as i32 + b[c] as i32 + b[c + 4] as i32;
            let (r, g, b) = (s(0), s(1), s(2));
            let c = |v: i32| ((v + (128 << 16) + 32768) >> 16).clamp(0, 255) as u8;
            o[0] = c(ur * r + ug * g + ub * b);
            o[1] = c(vr * r + vg * g + vb * b);
        }
    }
    Ok(Nv12Frame {
        width,
        height,
        pts,
        y,
        y_stride: width,
        uv,
        uv_stride: width,
        color: ColorSpace::default(),
    })
}

/// Tightly packed opaque RGBA, whatever the matrix, range and strides of the frame. Chroma is interpolated as
/// H.264 places it: aligned with the left pixel, between the two rows.
pub fn nv12_to_rgba(f: &Nv12Frame) -> Result<Vec<u8>> {
    let (w, h) = (f.width as usize, f.height as usize);
    let (ys, us) = (f.y_stride as usize, f.uv_stride as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    if w == 0
        || h == 0
        || ys < w
        || us < cw * 2
        || f.y.len() < ys * (h - 1) + w
        || f.uv.len() < us * (ch - 1) + cw * 2
    {
        return Err(MediaError::Backend("quadro de vídeo incompleto".into()));
    }
    let (kr, kb) = weights(f.color.matrix);
    let kg = 1.0 - kr - kb;
    let (off, ky, kc) = if f.color.full_range {
        (0.0, 1.0, 1.0)
    } else {
        (16.0, 255.0 / 219.0, 255.0 / 224.0)
    };
    let (rv, bu) = (2.0 * (1.0 - kr) * kc, 2.0 * (1.0 - kb) * kc);
    let (gu, gv) = (-bu * kb / kg, -rv * kr / kg);
    let mut out = vec![255u8; w * h * 4];
    let mut row = vec![[0f32; 2]; cw + 1];
    for (j, line) in out.chunks_exact_mut(w * 4).enumerate() {
        // Three quarters of the nearest chroma row and one of the next nearest.
        let near = j / 2;
        let far = if j % 2 == 0 {
            near.saturating_sub(1)
        } else {
            (near + 1).min(ch - 1)
        };
        let (a, b) = (&f.uv[near * us..][..cw * 2], &f.uv[far * us..][..cw * 2]);
        for (o, (a, b)) in row.iter_mut().zip(a.chunks_exact(2).zip(b.chunks_exact(2))) {
            *o = [0, 1].map(|c| a[c] as f32 * 0.75 + b[c] as f32 * 0.25 - 128.0);
        }
        row[cw] = row[cw - 1];
        for (i, (p, y)) in line.chunks_exact_mut(4).zip(&f.y[j * ys..]).enumerate() {
            let c = i / 2;
            let [u, v] = if i % 2 == 0 {
                row[c]
            } else {
                [0, 1].map(|k| (row[c][k] + row[c + 1][k]) * 0.5)
            };
            let y = (*y as f32 - off) * ky + 0.5;
            p[0] = (y + rv * v) as u8;
            p[1] = (y + gu * u + gv * v) as u8;
            p[2] = (y + bu * u) as u8;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_colours_have_the_values_of_the_standard() {
        // BT.709 limited range, from the definition.
        for (rgb, want) in [
            ([255, 255, 255], (235, 128, 128)),
            ([0, 0, 0], (16, 128, 128)),
            ([255, 0, 0], (63, 102, 240)),
            ([0, 255, 0], (173, 42, 26)),
            ([0, 0, 255], (32, 240, 118)),
        ] {
            let px = [rgb[0], rgb[1], rgb[2], 255];
            let f = rgba_to_nv12(&px.repeat(4), 2, 2, 0).unwrap();
            let near = |a: u8, b: i32| (a as i32 - b).abs() <= 1;
            assert!(
                near(f.y[0], want.0) && near(f.uv[0], want.1) && near(f.uv[1], want.2),
                "{rgb:?}: {} {:?}",
                f.y[0],
                f.uv
            );
        }
    }
    #[test]
    fn there_and_back() {
        let (w, h) = (64u32, 32u32);
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % w * 4) as u8, (i / w * 8) as u8, 90, 255])
            .collect();
        let back = nv12_to_rgba(&rgba_to_nv12(&px, w, h, 0).unwrap()).unwrap();
        let worst = px.iter().zip(&back).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 9, "{worst}");
        let mean = px
            .iter()
            .zip(&back)
            .map(|(a, b)| a.abs_diff(*b) as f64)
            .sum::<f64>()
            / px.len() as f64;
        assert!(mean < 1.5, "{mean}");
    }
    #[test]
    fn wrong_sizes_are_errors() {
        assert!(rgba_to_nv12(&[0; 12], 3, 1, 0).is_err());
        assert!(rgba_to_nv12(&[0; 12], 2, 2, 0).is_err());
        let mut f = rgba_to_nv12(&[0; 64], 4, 4, 0).unwrap();
        f.uv.truncate(5);
        assert!(nv12_to_rgba(&f).is_err());
    }
}
