//! Pixel tests. They need any wgpu adapter; lavapipe (`mesa-vulkan-drivers`) is enough.

use parking_lot::{Mutex, MutexGuard};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use takeo_core::geom::{Color, Rect, Vec2};
use takeo_core::model::{Align, CursorSkin, FontFamily};
use takeo_core::scene::*;
use takeo_core::telemetry::CursorShape;
use takeo_media::{ColorSpace, Matrix, Nv12Frame};
use takeo_render::{measure, FrameSource, Gpu, RenderError, Renderer, RendererOptions};

static GPU: LazyLock<Gpu> =
    LazyLock::new(|| Gpu::headless().expect("no adapter: install mesa-vulkan-drivers"));

/// Shared, because a software adapter takes seconds to compile the pipelines.
static SHARED: LazyLock<Mutex<Renderer>> = LazyLock::new(|| {
    let opts = RendererOptions {
        base: PathBuf::from("/nonexistent"),
    };
    Mutex::new(Renderer::new(GPU.clone(), opts).expect("renderer"))
});
fn renderer() -> MutexGuard<'static, Renderer> {
    /// Who has it: when a driver hangs, the log must name the frame and not everyone who waits for it.
    static HOLDER: Mutex<String> = Mutex::new(String::new());
    let Some(r) = SHARED.try_lock_for(Duration::from_secs(150)) else {
        panic!("the renderer is stuck in {}", HOLDER.lock());
    };
    *HOLDER.lock() = std::thread::current().name().unwrap_or("?").into();
    r
}

#[derive(Default)]
struct Source {
    frames: HashMap<String, Arc<Nv12Frame>>,
    asked: usize,
}
impl FrameSource for Source {
    fn frame(&mut self, r: &VideoRef) -> Option<Arc<Nv12Frame>> {
        self.asked += 1;
        self.frames.get(&r.path).cloned()
    }
}
impl Source {
    fn with(path: &str, f: Nv12Frame) -> Self {
        Self {
            frames: HashMap::from([(path.to_string(), Arc::new(f))]),
            asked: 0,
        }
    }
}
fn vref(path: &str) -> VideoRef {
    VideoRef {
        path: path.into(),
        t: 0,
    }
}

/// Luma from a function, constant chroma.
fn nv12(w: u32, h: u32, (u, v): (u8, u8), luma: impl Fn(u32, u32) -> u8) -> Nv12Frame {
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    Nv12Frame {
        width: w,
        height: h,
        pts: 0,
        y: (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| luma(x, y))
            .collect(),
        y_stride: w,
        uv: [u, v].repeat((cw * ch) as usize),
        uv_stride: cw * 2,
        color: ColorSpace::default(),
    }
}

struct Picture {
    w: u32,
    h: u32,
    data: Vec<u8>,
}
impl Picture {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.w + x) * 4) as usize;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }
    fn r(&self, x: u32, y: u32) -> u8 {
        self.at(x, y)[0]
    }
    /// Sum of the red channel, in pixels of full brightness.
    fn light(&self) -> f64 {
        self.data.chunks_exact(4).map(|p| f64::from(p[0]) / 255.0).sum()
    }
    /// Standard deviation of the red channel inside a rectangle.
    fn contrast(&self, x: u32, y: u32, w: u32, h: u32) -> f64 {
        let v: Vec<f64> = (y..y + h)
            .flat_map(|y| (x..x + w).map(move |x| (x, y)))
            .map(|(x, y)| f64::from(self.r(x, y)))
            .collect();
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        (v.iter().map(|a| (a - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
    }
    /// Bounds `(left, top, right, bottom)`, exclusive at the end, of what is brighter than `min`.
    fn ink(&self, min: u8) -> Option<(u32, u32, u32, u32)> {
        let mut b: Option<(u32, u32, u32, u32)> = None;
        for y in 0..self.h {
            for x in 0..self.w {
                if self.r(x, y) > min {
                    let (l, t, r, z) = b.unwrap_or((x, y, x + 1, y + 1));
                    b = Some((l.min(x), t.min(y), r.max(x + 1), z.max(y + 1)));
                }
            }
        }
        b
    }
    fn max_difference(&self, o: &Picture) -> u8 {
        self.data
            .iter()
            .zip(&o.data)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(255)
    }
}

fn shoot(r: &mut Renderer, src: &mut Source, w: u32, h: u32, layers: Vec<Draw>) -> Picture {
    let data = r
        .render_rgba(
            &Frame {
                width: w,
                height: h,
                layers,
            },
            src,
        )
        .expect("rendered");
    assert_eq!(data.len(), (w * h * 4) as usize);
    assert!(
        data.chunks_exact(4).all(|p| p[3] == 255),
        "the frame must be opaque"
    );
    Picture { w, h, data }
}
fn draw(w: u32, h: u32, layers: Vec<Draw>) -> Picture {
    shoot(&mut renderer(), &mut Source::default(), w, h, layers)
}

fn gray(v: u8) -> Color {
    let v = f32::from(v) / 255.0;
    Color::rgba(v, v, v, 1.0)
}
fn solid(rect: Rect, c: Color) -> Draw {
    Draw::Shape(Shape {
        rect,
        fill: Paint::Solid(c),
        ..Default::default()
    })
}
fn fill(w: u32, h: u32, c: Color) -> Draw {
    solid(Rect::new(0.0, 0.0, w as f32, h as f32), c)
}
/// Vertical stripes, the easiest detail to lose.
fn stripes(w: u32, h: u32, step: u32) -> Vec<Draw> {
    (0..w / step)
        .step_by(2)
        .map(|i| {
            solid(
                Rect::new((i * step) as f32, 0.0, step as f32, h as f32),
                Color::WHITE,
            )
        })
        .collect()
}
fn text(s: &str, rect: Rect, size: f32) -> TextBlock {
    TextBlock {
        rect,
        spans: vec![TextSpan::new(s, Color::WHITE, 600)],
        size,
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------------------------- shapes

#[test]
fn colours_and_blending_are_in_gamma_space() {
    let half = |a| Color::WHITE.alpha(a);
    let p = draw(32, 32, vec![fill(32, 32, Color::hex(0x336699))]);
    assert_eq!(p.at(7, 9), [0x33, 0x66, 0x99], "a solid colour is exact");
    let p = draw(32, 32, vec![fill(32, 32, half(0.5))]);
    assert!(
        p.r(16, 16).abs_diff(128) <= 1,
        "50 % white is 128, not 188: {}",
        p.r(16, 16)
    );
    assert_eq!(draw(8, 8, vec![]).at(3, 3), [0, 0, 0], "an empty frame is black");
}

#[test]
fn layers_are_drawn_back_to_front() {
    let a = solid(Rect::new(0.0, 0.0, 40.0, 40.0), Color::hex(0xFF0000));
    let b = solid(Rect::new(20.0, 0.0, 40.0, 40.0), Color::hex(0x00FF00));
    let p = draw(64, 40, vec![a.clone(), b.clone()]);
    assert_eq!((p.at(10, 20), p.at(30, 20)), ([255, 0, 0], [0, 255, 0]));
    assert_eq!(draw(64, 40, vec![b, a]).at(30, 20), [255, 0, 0]);
}

#[test]
fn circles_ellipses_strokes_and_rotation_have_the_right_area() {
    let pi = std::f64::consts::PI;
    let base = Shape {
        rect: Rect::new(20.0, 20.0, 100.0, 100.0),
        ..Default::default()
    };
    let area = |s: Shape| draw(140, 140, vec![Draw::Shape(s)]).light();
    let circle = area(Shape {
        radius: 50.0,
        ..base.clone()
    });
    assert!(
        (circle - pi * 2500.0).abs() < 25.0,
        "a full radius is a circle: {circle}"
    );
    let circle = area(Shape {
        radius: 9999.0,
        ellipse: true,
        ..base.clone()
    });
    assert!((circle - pi * 2500.0).abs() < 25.0, "{circle}");
    let oval = Rect::new(20.0, 45.0, 100.0, 50.0);
    let oval = area(Shape {
        rect: oval,
        ellipse: true,
        ..base.clone()
    });
    assert!((oval - pi * 1250.0).abs() < 40.0, "{oval}");
    let ring = Shape {
        ellipse: true,
        fill: Paint::Solid(Color::CLEAR),
        stroke: Some((10.0, Color::WHITE)),
        ..base.clone()
    };
    let ring = area(ring);
    assert!(
        (ring - pi * (2500.0 - 1600.0)).abs() < 25.0,
        "the stroke is inside the edge: {ring}"
    );
    let bar = Shape {
        rect: Rect::new(20.0, 60.0, 100.0, 20.0),
        rotation: 90.0,
        ..base.clone()
    };
    let p = draw(140, 140, vec![Draw::Shape(bar)]);
    assert_eq!((p.r(70, 25), p.r(25, 70), p.r(70, 115)), (255, 0, 255));
    assert!((p.light() - 2000.0).abs() < 8.0);
    let half = Shape {
        rect: Rect::new(10.5, 10.0, 20.0, 20.0),
        ..base
    };
    let p = draw(40, 40, vec![Draw::Shape(half)]);
    assert!(
        p.r(10, 20).abs_diff(128) <= 1 && p.r(30, 20).abs_diff(128) <= 1,
        "edges on half a pixel"
    );
}

#[test]
fn gradients_follow_their_angle() {
    let paint = |angle| Paint::Linear {
        from: Color::BLACK,
        to: Color::WHITE,
        angle,
    };
    let shape = |angle| Shape {
        rect: Rect::new(0.0, 0.0, 100.0, 50.0),
        fill: paint(angle),
        ..Default::default()
    };
    let p = draw(100, 50, vec![Draw::Shape(shape(0.0))]);
    assert!(p.r(1, 25) < 8 && p.r(98, 25) > 247 && p.r(50, 5).abs_diff(128) < 4);
    let p = draw(100, 50, vec![Draw::Shape(shape(90.0))]);
    assert!(p.r(50, 1) < 10 && p.r(50, 48) > 245 && p.r(5, 25).abs_diff(130) < 6);
}

#[test]
fn shadows_are_gaussian_displaced_and_never_under_the_shape() {
    let shadow = Shadow {
        offset: Vec2::new(0.0, 30.0),
        blur: 8.0,
        spread: 0.0,
        color: Color::BLACK,
    };
    let shape = |fill| {
        let rect = Rect::new(50.0, 50.0, 100.0, 60.0);
        Draw::Shape(Shape {
            rect,
            fill: Paint::Solid(fill),
            shadow: Some(shadow),
            ..Default::default()
        })
    };
    let p = draw(200, 200, vec![fill(200, 200, Color::WHITE), shape(Color::CLEAR)]);
    // The lower edge of the shadow is at 140; a Gaussian is half dark there and 16 % one sigma further.
    let mid = (u32::from(p.r(100, 139)) + u32::from(p.r(100, 140))) / 2;
    assert!(mid.abs_diff(128) <= 4, "{mid}");
    let one = p.r(100, 148);
    assert!((205..=222).contains(&one), "one sigma away: {one}");
    assert!(p.r(100, 125) < 12, "{}", p.r(100, 125));
    assert_eq!(
        (p.r(100, 80), p.r(100, 30)),
        (255, 255),
        "a translucent shape is not darkened"
    );
    let p = draw(
        200,
        200,
        vec![fill(200, 200, Color::WHITE), shape(Color::hex(0xFF0000))],
    );
    assert_eq!(p.at(100, 80), [255, 0, 0]);
    // No light seam between the shape and its shadow.
    assert!(p.at(100, 111)[1] < 30, "{:?}", p.at(100, 111));
}

#[test]
fn mesh_covers_the_canvas_moves_and_uses_its_colours() {
    let mesh = |phase| {
        Draw::Mesh(Mesh {
            colors: vec![Color::hex(0x7C3AED), Color::hex(0xF97316)],
            phase,
            opacity: 1.0,
        })
    };
    let (a, b) = (draw(96, 54, vec![mesh(0.0)]), draw(96, 54, vec![mesh(6.0)]));
    assert!(a.max_difference(&b) > 8, "it must move");
    assert!(a.contrast(0, 0, 96, 54) > 10.0);
    assert!(
        (0..54).all(|y| (0..96).all(|x| a.r(x, y) > 90)),
        "no black holes between the colours"
    );
    // One frame later the change is small: no jumps.
    let c = draw(96, 54, vec![mesh(1.0 / 60.0)]);
    assert!(a.max_difference(&c) <= 4);
}

// ---------------------------------------------------------------------------------------------- video

#[test]
fn video_round_trips_within_one_code() {
    let mut r = renderer();
    // 130 is not a multiple of 256, so the row padding is covered too.
    let (w, h) = (130, 66);
    let rect = Rect::new(0.0, 0.0, w as f32, h as f32);
    for (y, u, v) in [
        (16, 128, 128),
        (235, 128, 128),
        (126, 128, 128),
        (63, 102, 240),
        (173, 42, 26),
        (32, 240, 118),
        (81, 100, 180),
    ] {
        let mut src = Source::with("a", nv12(w, h, (u, v), |_, _| y));
        let frame = Frame {
            width: w,
            height: h,
            layers: vec![Draw::Video(Video::new(vref("a"), rect))],
        };
        assert!(r.render_nv12(&frame, &mut src, 7).expect("rendered").is_none());
        let out = r.flush_nv12().expect("flushed").remove(0);
        assert_eq!((out.pts, out.width, out.height), (7, w, h));
        assert_eq!(
            (out.y.len(), out.uv.len()),
            ((w * h) as usize, (w * h / 2) as usize)
        );
        assert!(
            out.y.iter().all(|g| g.abs_diff(y) <= 1),
            "{:?} {}",
            (y, u, v),
            out.y[500]
        );
        assert!(
            out.uv
                .chunks(2)
                .all(|c| c[0].abs_diff(u) <= 1 && c[1].abs_diff(v) <= 1),
            "{:?}",
            (y, u, v)
        );
    }
}

#[test]
fn matrix_and_range_of_the_file_are_honoured() {
    let rect = Rect::new(0.0, 0.0, 16.0, 16.0);
    let shown = |matrix, full_range, y: u8, uv| {
        let mut f = nv12(16, 16, uv, |_, _| y);
        f.color = ColorSpace { matrix, full_range };
        let layers = vec![Draw::Video(Video::new(vref("a"), rect))];
        shoot(&mut renderer(), &mut Source::with("a", f), 16, 16, layers).at(8, 8)
    };
    assert_eq!(shown(Matrix::Bt709, true, 77, (128, 128)), [77; 3]);
    assert_eq!(shown(Matrix::Bt709, false, 235, (128, 128)), [255; 3]);
    // Pure red, encoded with each matrix.
    for (m, y, u, v) in [
        (Matrix::Bt601, 81, 90, 240),
        (Matrix::Bt709, 63, 102, 240),
        (Matrix::Bt2020, 74, 97, 240),
    ] {
        let [r, g, b] = shown(m, false, y, (u, v));
        assert!(r > 250 && g < 6 && b < 6, "{m:?}: {r} {g} {b}");
    }
}

#[test]
fn video_crop_mirror_brightness_and_corners() {
    let f = nv12(200, 100, (128, 128), |x, _| if x < 100 { 16 } else { 235 });
    let mut src = Source::with("a", f);
    let mut r = renderer();
    let base = Video::new(vref("a"), Rect::new(0.0, 0.0, 200.0, 100.0));
    let p = shoot(&mut r, &mut src, 200, 100, vec![Draw::Video(base.clone())]);
    assert_eq!((p.r(50, 50), p.r(150, 50)), (0, 255));
    let p = shoot(
        &mut r,
        &mut src,
        200,
        100,
        vec![Draw::Video(Video {
            mirror: true,
            ..base.clone()
        })],
    );
    assert_eq!((p.r(50, 50), p.r(150, 50)), (255, 0));
    // The crop does not bleed the neighbouring white into its edge.
    let crop = Video {
        uv: Rect::new(0.0, 0.0, 0.5, 1.0),
        ..base.clone()
    };
    let p = shoot(&mut r, &mut src, 200, 100, vec![Draw::Video(crop)]);
    assert_eq!(p.ink(2), None);
    let dim = Video {
        uv: Rect::new(0.5, 0.0, 0.5, 1.0),
        brightness: 0.5,
        ..base.clone()
    };
    let p = shoot(&mut r, &mut src, 200, 100, vec![Draw::Video(dim)]);
    assert!(p.r(100, 50).abs_diff(128) <= 1);
    let corners = Some([0.0, 0.0, 40.0, 0.0]);
    let v = Video {
        uv: Rect::new(0.6, 0.0, 0.4, 1.0),
        corners,
        ..base
    };
    let p = shoot(&mut r, &mut src, 200, 100, vec![Draw::Video(v)]);
    assert_eq!(
        (p.r(1, 1), p.r(198, 1), p.r(1, 98), p.r(198, 98)),
        (255, 255, 255, 0)
    );
}

#[test]
fn minified_video_averages_instead_of_skipping() {
    let mut r = renderer();
    let mut swing = |w: u32, h: u32, period: u32| {
        let f = nv12(w, h, (128, 128), |x, _| if x % period == 0 { 16 } else { 235 });
        let v = Video::new(vref("a"), Rect::new(0.0, 0.0, 200.0, 80.0));
        let p = shoot(&mut r, &mut Source::with("a", f), 200, 80, vec![Draw::Video(v)]);
        let row: Vec<u8> = (5..195).map(|x| p.r(x, 40)).collect();
        row.iter().max().unwrap() - row.iter().min().unwrap()
    };
    // One bilinear tap leaves more than 190 of 255 codes here.
    let dense = swing(500, 200, 3);
    assert!(dense < 70, "{dense}");
    let tiny = swing(2400, 960, 3);
    assert!(tiny < 20, "more than 4 times smaller goes through mips: {tiny}");
}

#[test]
fn enlarged_video_keeps_its_edges() {
    let f = nv12(40, 40, (128, 128), |x, _| if x < 20 { 40 } else { 200 });
    let v = Video::new(vref("a"), Rect::new(0.0, 0.0, 160.0, 160.0));
    let p = shoot(
        &mut renderer(),
        &mut Source::with("a", f),
        160,
        160,
        vec![Draw::Video(v)],
    );
    let (lo, hi) = (p.r(20, 80), p.r(140, 80));
    // Bilinear filtering climbs a quarter of the step per pixel here.
    let slope = f32::from(p.r(80, 80) - p.r(79, 80)) / f32::from(hi - lo);
    assert!(slope > 0.29, "{slope}");
}

#[test]
fn blurred_video_loses_detail_but_not_its_edges_or_level() {
    let f = nv12(160, 90, (128, 128), |x, _| if x / 5 % 2 == 0 { 16 } else { 235 });
    let v = Video {
        blur: 12.0,
        ..Video::new(vref("a"), Rect::new(20.0, 0.0, 160.0, 90.0))
    };
    let mut r = renderer();
    let mut src = Source::with("a", f);
    let p = shoot(&mut r, &mut src, 200, 90, vec![Draw::Video(v.clone())]);
    assert!(p.contrast(60, 20, 80, 50) < 6.0);
    assert!(p.r(100, 45).abs_diff(128) < 8, "{}", p.r(100, 45));
    assert_eq!(
        (p.r(19, 45), p.r(181, 45)),
        (0, 0),
        "the blur stays inside the rectangle"
    );
    assert!(p.r(21, 45) > 60);
    // The cached copy is the same picture.
    let q = shoot(&mut r, &mut src, 200, 90, vec![Draw::Video(v)]);
    assert_eq!(p.max_difference(&q), 0);
}

#[test]
fn each_reference_is_asked_once_and_bad_frames_draw_nothing() {
    let mut r = renderer();
    let mut src = Source::with("a", nv12(20, 20, (128, 128), |_, _| 235));
    let v = |p: &str, x| Draw::Video(Video::new(vref(p), Rect::new(x, 0.0, 20.0, 20.0)));
    let p = shoot(
        &mut r,
        &mut src,
        100,
        20,
        vec![v("a", 0.0), v("a", 40.0), v("missing", 60.0)],
    );
    assert_eq!(src.asked, 2);
    assert_eq!((p.r(10, 10), p.r(50, 10), p.r(70, 10)), (255, 255, 0));
    // A new frame of the same file replaces the texture's contents.
    src.frames
        .insert("a".into(), Arc::new(nv12(20, 20, (128, 128), |_, _| 126)));
    let p = shoot(&mut r, &mut src, 100, 20, vec![v("a", 0.0)]);
    assert!(p.r(10, 10).abs_diff(128) <= 1);
    let mut broken = nv12(20, 20, (128, 128), |_, _| 235);
    broken.uv.truncate(3);
    let p = shoot(&mut r, &mut Source::with("a", broken), 100, 20, vec![v("a", 0.0)]);
    assert_eq!(p.r(10, 10), 0);
}

// ---------------------------------------------------------------------------------------------- images

#[test]
fn images_cover_fit_and_survive_missing_files() {
    let dir = tempfile::tempdir().expect("folder");
    // Left half red, right half translucent green.
    let img = image::RgbaImage::from_fn(200, 100, |x, _| {
        image::Rgba(if x < 100 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 128]
        })
    });
    img.save(dir.path().join("a.png")).expect("saved");
    std::fs::write(dir.path().join("bad.png"), b"not an image").expect("saved");
    let mut r = Renderer::new(
        GPU.clone(),
        RendererOptions {
            base: dir.path().into(),
        },
    )
    .expect("renderer");
    let image = |path: &str, cover| Image {
        path: path.into(),
        rect: Rect::new(0.0, 0.0, 100.0, 100.0),
        radius: 0.0,
        cover,
        blur: 0.0,
        rotation: 0.0,
        opacity: 1.0,
    };
    let mut src = Source::default();
    let mut shot = |i: Image| shoot(&mut r, &mut src, 100, 100, vec![Draw::Image(i)]);
    let p = shot(image("a.png", true));
    assert_eq!(p.at(20, 5), [255, 0, 0]);
    assert!(
        p.at(80, 95)[1].abs_diff(128) <= 1,
        "translucent pixels are premultiplied once"
    );
    let p = shot(image("a.png", false));
    assert_eq!(
        (p.at(20, 50), p.at(20, 10)),
        ([255, 0, 0], [0, 0, 0]),
        "fits: 100 x 50 in the middle"
    );
    let p = shot(Image {
        rotation: 180.0,
        ..image("a.png", false)
    });
    assert_eq!(p.at(80, 50), [255, 0, 0]);
    let p = shot(Image {
        radius: 50.0,
        ..image("a.png", true)
    });
    assert_eq!((p.at(2, 2), p.at(20, 50)), ([0, 0, 0], [255, 0, 0]));
    let p = shot(Image {
        blur: 20.0,
        ..image("a.png", true)
    });
    let mid = p.at(50, 50);
    assert!(mid[0] > 90 && mid[0] < 165, "{mid:?}");
    for path in ["none.png", "bad.png", "", "../../etc/passwd"] {
        assert_eq!(shot(image(path, true)).ink(0), None, "{path}");
    }
}

// ---------------------------------------------------------------------------------------------- text

#[test]
fn text_is_where_measure_says() {
    let b = text("Olá, mundo", Rect::new(20.0, 10.0, 360.0, 100.0), 40.0);
    let p = draw(400, 120, vec![Draw::Text(b.clone())]);
    let (l, t, r, z) = p.ink(80).expect("text was drawn");
    let m = measure(&b);
    assert!(
        (l as f32 - m.x).abs() < 6.0 && (r as f32 - m.right()).abs() < 6.0,
        "{l}..{r} vs {m:?}"
    );
    // Capital letters are centred on the block's middle.
    assert!(t as f32 > m.y && (z as f32) < m.bottom(), "{t}..{z} vs {m:?}");
    let light = p.light();
    assert!(light > 1200.0 && light < 4000.0, "ink: {light}");
}

#[test]
fn text_wraps_and_weights_and_families_differ() {
    let mut b = text(
        "uma frase que quebra em linhas",
        Rect::new(0.0, 0.0, 200.0, 200.0),
        30.0,
    );
    let p = draw(200, 200, vec![Draw::Text(b.clone())]);
    let (l, t, r, z) = p.ink(80).expect("drawn");
    assert!(z - t > 60, "more than one line: {t}..{z}");
    assert!(l < 100 && r <= 200);
    let regular = p.light();
    b.spans[0].weight = 900;
    let black = draw(200, 200, vec![Draw::Text(b.clone())]).light();
    b.spans[0].weight = 200;
    let thin = draw(200, 200, vec![Draw::Text(b.clone())]).light();
    assert!(
        thin * 1.5 < regular && regular * 1.15 < black,
        "{thin} {regular} {black}"
    );
    let mut widths = vec![];
    for font in [FontFamily::Inter, FontFamily::Sora, FontFamily::JetbrainsMono] {
        b.font = font;
        b.rect.w = 2000.0;
        widths.push(measure(&b).w);
    }
    assert!(
        (widths[0] - widths[1]).abs() > 5.0 && (widths[1] - widths[2]).abs() > 5.0,
        "{widths:?}"
    );
}

#[test]
fn animating_a_span_never_moves_the_others() {
    let rect = Rect::new(0.0, 0.0, 400.0, 80.0);
    let mut b = text("", rect, 40.0);
    b.align = Align::Left;
    b.spans = ["um ", "dois ", "três"]
        .map(|t| TextSpan::new(t, Color::WHITE, 600))
        .into();
    let still = draw(400, 80, vec![Draw::Text(b.clone())]);
    let mut moved = b.clone();
    moved.spans[1].opacity = 0.0;
    let without = draw(400, 80, vec![Draw::Text(moved.clone())]);
    moved.spans[1].opacity = 1.0;
    moved.spans[1].offset = Vec2::new(0.0, -400.0);
    moved.spans[1].scale = 1.4;
    let away = draw(400, 80, vec![Draw::Text(moved)]);
    assert_eq!(
        without.max_difference(&away),
        0,
        "the first and the last word stayed"
    );
    assert!(still.light() > without.light() * 1.3);
}

#[test]
fn text_scale_is_redrawn_not_enlarged() {
    let rect = Rect::new(0.0, 0.0, 300.0, 200.0);
    let small = TextBlock {
        scale: 5.0,
        ..text("H", rect, 20.0)
    };
    let big = text("H", rect, 100.0);
    let (a, b) = (
        draw(300, 200, vec![Draw::Text(small)]),
        draw(300, 200, vec![Draw::Text(big.clone())]),
    );
    assert!(a.max_difference(&b) <= 6, "{}", a.max_difference(&b));
    // The same inside a zoomed group.
    let inner = vec![Draw::Text(text("H", Rect::new(0.0, 0.0, 300.0, 200.0), 20.0))];
    let g = Group {
        layers: inner,
        scale: 5.0,
        ..Default::default()
    };
    let c = draw(300, 200, vec![Draw::Group(g)]);
    assert!(c.max_difference(&b) <= 6, "{}", c.max_difference(&b));
    // A rotated bar of the H is horizontal.
    let turned = draw(
        300,
        200,
        vec![Draw::Text(TextBlock {
            rotation: 90.0,
            ..big
        })],
    );
    let ((l, t, r, z), (l2, t2, r2, z2)) = (b.ink(128).unwrap(), turned.ink(128).unwrap());
    assert!((r - l).abs_diff(z2 - t2) <= 2 && (z - t).abs_diff(r2 - l2) <= 2);
}

#[test]
fn boxes_pills_outlines_and_shadows_of_text() {
    let rect = Rect::new(0.0, 0.0, 300.0, 100.0);
    let mut b = text("Olá", rect, 40.0);
    b.background = Some(TextBox {
        color: Color::hex(0x0000FF),
        pad: Vec2::new(12.0, 6.0),
        radius: 0.0,
    });
    let m = measure(&b);
    let p = draw(300, 100, vec![Draw::Text(b.clone())]);
    let blue = |x: f32, y: f32| p.at(x as u32, y as u32)[2] > 200;
    assert!(
        blue(m.x - 10.0, 50.0) && !blue(m.x - 14.0, 50.0),
        "the box hugs the text, not the rectangle"
    );
    assert!(blue(150.0, m.y - 4.0) && !blue(150.0, m.y - 8.0));

    let mut b = text("", rect, 40.0);
    b.spans = vec![
        TextSpan::new("sem ", Color::WHITE, 600),
        TextSpan::new("com", Color::WHITE, 600),
    ];
    b.spans[1].pill = Some((Color::hex(0x0000FF), 4.0, 8.0));
    let p = draw(300, 100, vec![Draw::Text(b)]);
    let blue: Vec<u32> = (0..300).filter(|&x| p.at(x, 50) == [0, 0, 255]).collect();
    assert!(
        !blue.is_empty() && blue[0] > 150 - 20,
        "only behind the second word: {blue:?}"
    );

    let plain = text("Olá", rect, 40.0);
    let outlined = TextBlock {
        outline: Some((4.0, Color::hex(0x00FF00))),
        ..plain.clone()
    };
    let p = draw(300, 100, vec![Draw::Text(outlined.clone())]);
    let green = p.data.chunks(4).filter(|c| c[1] > 200 && c[0] < 60).count();
    assert!(green > 600, "{green}");
    assert!(
        (p.light() - draw(300, 100, vec![Draw::Text(plain.clone())]).light()).abs() < 40.0,
        "letters stay whole"
    );
    // Fading shows one picture: no green inside the letters.
    let faded = draw(
        300,
        100,
        vec![Draw::Text(TextBlock {
            opacity: 0.5,
            ..outlined
        })],
    );
    let core = faded
        .data
        .chunks(4)
        .filter(|c| c[0] > 120)
        .all(|c| c[0].abs_diff(c[1]) < 12);
    assert!(core);

    let shadow = Shadow {
        offset: Vec2::new(0.0, 30.0),
        blur: 3.0,
        spread: 0.0,
        color: Color::hex(0xFF0000),
    };
    let p = draw(
        300,
        100,
        vec![Draw::Text(TextBlock {
            shadow: Some(shadow),
            ..plain
        })],
    );
    let red = p.data.chunks(4).filter(|c| c[0] > 60 && c[1] < 10).count();
    assert!(red > 400, "{red}");
}

#[test]
fn other_scripts_and_emoji_fall_back_to_the_system() {
    let rect = Rect::new(0.0, 0.0, 200.0, 80.0);
    let p = draw(200, 80, vec![Draw::Text(text("Привет", rect, 40.0))]);
    assert!(p.light() > 500.0);
    // The machine that runs the tests may have no emoji font; then there is nothing to compare.
    let p = draw(200, 80, vec![Draw::Text(text("🚀", rect, 60.0))]);
    let coloured = p.data.chunks(4).filter(|c| c[0].abs_diff(c[2]) > 60).count();
    if std::path::Path::new("/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf").exists() {
        assert!(coloured > 200, "{coloured}");
        // Inter has a black heart of its own, which is right only without the emoji selector.
        let red = |s| draw(200, 80, vec![Draw::Text(text(s, rect, 60.0))]).data;
        let red = |s| red(s).chunks(4).filter(|c| c[0] > 180 && c[2] < 110).count();
        assert_eq!((red("❤️") > 200, red("❤")), (true, 0));
    }
}

// ---------------------------------------------------------------------------------------------- lines, cursor

fn line(points: &[(f32, f32)]) -> Line {
    Line {
        points: points.iter().map(|p| Vec2::new(p.0, p.1)).collect(),
        width: 10.0,
        color: Color::WHITE,
        arrow: false,
        draw: 1.0,
        shadow: None,
        opacity: 1.0,
    }
}

#[test]
fn lines_have_round_ends_draw_partially_and_join_without_seams() {
    let l = line(&[(20.0, 50.0), (120.0, 50.0)]);
    let full = draw(140, 100, vec![Draw::Line(l.clone())]);
    let want = 1000.0 + std::f64::consts::PI * 25.0;
    assert!((full.light() - want).abs() < 6.0, "{} vs {want}", full.light());
    let half = draw(
        140,
        100,
        vec![Draw::Line(Line {
            draw: 0.5,
            ..l.clone()
        })],
    );
    assert_eq!((half.r(60, 50), half.r(85, 50)), (255, 0));
    assert_eq!(
        draw(
            140,
            100,
            vec![Draw::Line(Line {
                draw: 0.0,
                ..l.clone()
            })]
        )
        .ink(0),
        None
    );
    // A translucent zigzag is one colour everywhere, joins included.
    let z = Line {
        color: Color::WHITE.alpha(0.5),
        ..line(&[(20.0, 80.0), (60.0, 20.0), (100.0, 80.0), (30.0, 50.0)])
    };
    let p = draw(140, 100, vec![Draw::Line(z)]);
    assert!(p.data.chunks(4).all(|c| c[0] <= 129), "overlaps must not add up");
    assert!(p.r(60, 21).abs_diff(128) <= 1);
}

#[test]
fn arrows_end_in_a_head_at_the_visible_point() {
    let l = Line {
        arrow: true,
        ..line(&[(20.0, 50.0), (180.0, 50.0)])
    };
    let p = draw(200, 100, vec![Draw::Line(l.clone())]);
    let (_, t, r, b) = p.ink(128).expect("drawn");
    assert!((178..=181).contains(&r), "the point is exactly at the end: {r}");
    assert!(b - t > 25, "the head is wider than the line: {}", b - t);
    assert!(
        p.r(176, 44) == 0,
        "the round end of the line does not stick out of the point"
    );
    let half = draw(200, 100, vec![Draw::Line(Line { draw: 0.5, ..l })]);
    let r = half.ink(128).expect("drawn").2;
    assert!((98..=101).contains(&r), "{r}");
}

#[test]
fn cursor_points_blurs_and_hides() {
    let base = Cursor {
        shape: CursorShape::Arrow,
        skin: CursorSkin::Light,
        at: Vec2::new(60.0, 40.0),
        size: 60.0,
        rotation: 0.0,
        velocity: Vec2::ZERO,
        opacity: 1.0,
    };
    let back = || fill(160, 120, gray(100));
    let p = draw(160, 120, vec![back(), Draw::Cursor(base)]);
    assert!(
        p.r(63, 50) > 230,
        "white body under the hot spot: {}",
        p.r(63, 50)
    );
    assert!(
        p.r(50, 30).abs_diff(100) < 6 && p.r(40, 60).abs_diff(100) < 6,
        "nothing before the hot spot"
    );
    let bright = |p: &Picture| {
        let row = (0..160).filter(|&x| p.r(x, 60) > 160).collect::<Vec<_>>();
        row.last().copied().unwrap_or(0) - row.first().copied().unwrap_or(0)
    };
    let fast = Cursor {
        velocity: Vec2::new(40.0, 0.0),
        ..base
    };
    let q = draw(160, 120, vec![back(), Draw::Cursor(fast)]);
    let spread = |p: &Picture| (0..160).filter(|&x| p.r(x, 60).abs_diff(100) > 12).count();
    assert!(spread(&q) > spread(&p) + 20, "{} {}", spread(&q), spread(&p));
    assert!(bright(&q) < 60);
    let hidden = Cursor {
        shape: CursorShape::Hidden,
        ..base
    };
    let p = draw(160, 120, vec![back(), Draw::Cursor(hidden)]);
    assert!((0..160).all(|x| p.r(x, 60) == 100));
}

// ---------------------------------------------------------------------------------------------- backdrop, spotlight

#[test]
fn blurred_backdrop_hides_detail_only_inside() {
    let secret = || Draw::Text(text("senha: 4711", Rect::new(0.0, 0.0, 300.0, 100.0), 36.0));
    let blur = Backdrop {
        rect: Rect::new(40.0, 10.0, 220.0, 80.0),
        radius: 0.0,
        mode: BackdropMode::Blur(16.0),
        opacity: 1.0,
    };
    let clear = draw(300, 100, vec![secret()]);
    let p = draw(300, 100, vec![secret(), Draw::Backdrop(blur)]);
    // What identifies a letter is the change from one pixel to the next few.
    let detail = |p: &Picture| {
        (60..240)
            .map(|x| u32::from(p.r(x, 50).abs_diff(p.r(x + 4, 50))))
            .max()
            .unwrap_or(0)
    };
    assert!(detail(&clear) > 200, "{}", detail(&clear));
    assert!(detail(&p) < 14, "{}", detail(&p));
    assert!(p.r(150, 50) > 20, "the light is still there");
    let border = draw(300, 100, stripes(300, 100, 10));
    let mut layers = stripes(300, 100, 10);
    layers.push(Draw::Backdrop(blur));
    let q = draw(300, 100, layers);
    assert!(
        (0..39).all(|x| q.r(x, 50) == border.r(x, 50)),
        "nothing changes outside"
    );
}

#[test]
fn the_blur_has_the_sigma_asked_for() {
    // An edge blurred by a Gaussian is its cumulative curve: 16 % and 84 % are one sigma from the middle.
    for sigma in [2.0, 6.0, 20.0] {
        let layers = vec![
            solid(Rect::new(150.0, 0.0, 150.0, 40.0), Color::WHITE),
            Draw::Backdrop(Backdrop {
                rect: Rect::new(0.0, 0.0, 300.0, 40.0),
                radius: 0.0,
                mode: BackdropMode::Blur(sigma),
                opacity: 1.0,
            }),
        ];
        let p = draw(300, 40, layers);
        let cross = |v: u8| (0..300).find(|&x| p.r(x, 20) >= v).unwrap_or(0) as f32;
        let measured = (cross(214) - cross(41)) / 2.0;
        assert!(
            (measured - sigma).abs() < 0.12 * sigma + 0.6,
            "{measured} instead of {sigma}"
        );
        assert!(
            (cross(128) - 150.0).abs() <= 1.0 + sigma * 0.05,
            "the edge moved to {}",
            cross(128)
        );
    }
}

#[test]
fn pixelate_averages_square_blocks() {
    let mut layers = stripes(200, 100, 5);
    layers.push(Draw::Backdrop(Backdrop {
        rect: Rect::new(20.0, 20.0, 160.0, 60.0),
        radius: 0.0,
        mode: BackdropMode::Pixelate(20.0),
        opacity: 1.0,
    }));
    let p = draw(200, 100, layers);
    let [a, b] = [p.r(30, 30), p.r(130, 70)];
    assert!(
        a.abs_diff(128) <= 2 && b.abs_diff(128) <= 2,
        "the mean of the stripes: {a} {b}"
    );
    assert!((20..40).all(|x| p.r(x, 25) == a), "each block is flat");
    // Blocks of different content differ, with a hard border on the grid.
    let mut layers = vec![solid(Rect::new(0.0, 0.0, 60.0, 100.0), Color::WHITE)];
    layers.push(Draw::Backdrop(Backdrop {
        rect: Rect::new(20.0, 0.0, 160.0, 100.0),
        radius: 0.0,
        mode: BackdropMode::Pixelate(32.0),
        opacity: 1.0,
    }));
    let p = draw(200, 100, layers);
    assert_eq!((p.r(51, 50), p.r(85, 50)), (255, 0));
    assert!(
        p.r(53, 50).abs_diff(64) <= 6 && p.r(82, 50) == p.r(53, 50),
        "8 of 32 pixels: {}",
        p.r(53, 50)
    );
}

#[test]
fn a_backdrop_in_a_translucent_group_leaves_no_sharp_copy() {
    let mut layers: Vec<Draw> = stripes(200, 60, 6);
    layers.push(Draw::Backdrop(Backdrop {
        rect: Rect::new(0.0, 0.0, 200.0, 60.0),
        radius: 0.0,
        mode: BackdropMode::Blur(10.0),
        opacity: 1.0,
    }));
    let p = draw(
        200,
        60,
        vec![Draw::Group(Group {
            layers,
            ..Default::default()
        })],
    );
    assert!(p.contrast(40, 5, 120, 50) < 4.0, "{}", p.contrast(40, 5, 120, 50));
}

#[test]
fn spotlight_darkens_only_outside() {
    let s = Spotlight {
        rect: Rect::new(40.0, 20.0, 80.0, 60.0),
        radius: 0.0,
        dim: 0.6,
        feather: 0.0,
    };
    let p = draw(160, 100, vec![fill(160, 100, gray(200)), Draw::Spotlight(s)]);
    assert_eq!((p.r(80, 50), p.r(10, 50)), (200, 80));
    let p = draw(
        160,
        100,
        vec![
            fill(160, 100, gray(200)),
            Draw::Spotlight(Spotlight { feather: 20.0, ..s }),
        ],
    );
    assert_eq!(p.r(119, 50), 200, "the feather is outside the lit area");
    assert!(p.r(130, 50) < 200 && p.r(130, 50) > 80 && p.r(145, 50) == 80);
    // In a group it darkens the group, not what is behind it.
    let g = Group {
        layers: vec![Draw::Spotlight(s)],
        ..Default::default()
    };
    let p = draw(160, 100, vec![fill(160, 100, gray(200)), Draw::Group(g)]);
    assert_eq!(p.r(10, 50), 200);
}

// ---------------------------------------------------------------------------------------------- groups

fn scene() -> Vec<Draw> {
    vec![
        Draw::Shape(Shape {
            rect: Rect::new(30.0, 20.0, 120.0, 70.0),
            radius: 16.0,
            fill: Paint::Linear {
                from: Color::hex(0x4D8DFF),
                to: Color::hex(0xFF5C8A),
                angle: 30.0,
            },
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 4.0),
                blur: 6.0,
                spread: 0.0,
                color: Color::BLACK,
            }),
            ..Default::default()
        }),
        Draw::Text(text("Takeo", Rect::new(30.0, 20.0, 120.0, 70.0), 28.0)),
    ]
}
fn grouped(g: Group) -> Picture {
    let layers = vec![
        fill(180, 110, gray(230)),
        Draw::Group(Group { layers: scene(), ..g }),
    ];
    draw(180, 110, layers)
}
fn plain(extra: impl FnOnce(&mut Vec<Draw>)) -> Picture {
    let mut layers = vec![fill(180, 110, gray(230))];
    extra(&mut layers);
    draw(180, 110, layers)
}

#[test]
fn a_neutral_group_changes_nothing() {
    let want = plain(|l| l.extend(scene()));
    assert_eq!(grouped(Group::default()).max_difference(&want), 0);
    // With a clip that cuts nothing the group goes through its own texture and must still match.
    let through = Group {
        clip: Some((Rect::new(-50.0, -50.0, 400.0, 400.0), 0.0)),
        ..Default::default()
    };
    let got = grouped(through).max_difference(&want);
    assert!(got <= 2, "{got}");
}

#[test]
fn group_opacity_fades_one_picture() {
    let two = |a: f32| {
        let r = Rect::new(0.0, 0.0, 40.0, 40.0);
        let layers = vec![solid(r, Color::hex(0xFF0000)), solid(r, Color::WHITE)];
        Draw::Group(Group {
            layers,
            opacity: a,
            ..Default::default()
        })
    };
    let p = draw(40, 40, vec![two(0.5)]);
    let [r, g, _] = p.at(20, 20);
    assert!(
        r.abs_diff(128) <= 1 && g.abs_diff(128) <= 1,
        "the red below must not show: {r} {g}"
    );
    assert_eq!(draw(40, 40, vec![two(0.0)]).ink(0), None);
}

#[test]
fn group_moves_scales_and_clips() {
    let dot = || solid(Rect::new(40.0, 40.0, 20.0, 20.0), Color::WHITE);
    let g = |g: Group| {
        draw(
            100,
            100,
            vec![Draw::Group(Group {
                layers: vec![dot()],
                ..g
            })],
        )
    };
    let p = g(Group {
        offset: Vec2::new(20.0, -10.0),
        ..Default::default()
    });
    assert_eq!(p.ink(128), Some((60, 30, 80, 50)));
    let p = g(Group {
        scale: 2.0,
        ..Default::default()
    });
    assert_eq!(
        p.ink(128),
        Some((30, 30, 70, 70)),
        "around the centre of the canvas"
    );
    let p = g(Group {
        clip: Some((Rect::new(0.0, 0.0, 50.0, 100.0), 0.0)),
        ..Default::default()
    });
    assert_eq!(p.ink(128), Some((40, 40, 50, 60)));
    // The clip is a window: the content moves behind it.
    let window = Some((Rect::new(0.0, 0.0, 50.0, 100.0), 0.0));
    let p = g(Group {
        clip: window,
        offset: Vec2::new(-15.0, 0.0),
        ..Default::default()
    });
    assert_eq!(p.ink(128), Some((25, 40, 45, 60)));
    let round = Group {
        clip: Some((Rect::new(40.0, 40.0, 20.0, 20.0), 10.0)),
        ..Default::default()
    };
    let area = g(round).light();
    assert!((area - std::f64::consts::PI * 100.0).abs() < 6.0, "{area}");
}

#[test]
fn tilt_is_a_perspective_around_the_centre() {
    let sheet = || solid(Rect::new(50.0, 25.0, 100.0, 50.0), Color::WHITE);
    let tilt = |x, y| {
        let g = Group {
            layers: vec![sheet()],
            tilt: Vec2::new(x, y),
            ..Default::default()
        };
        draw(200, 100, vec![Draw::Group(g)])
    };
    let p = tilt(40.0, 0.0);
    let height = |x: u32| (0..100).filter(|&y| p.r(x, y) > 128).count();
    let (l, _, r, _) = p.ink(128).expect("drawn");
    assert!(r - l < 85, "it looks narrower: {l}..{r}");
    assert!(
        height(l + 2) > height(r - 3) + 4,
        "the right side is further: {} {}",
        height(l + 2),
        height(r - 3)
    );
    assert_eq!(p.r(100, 50), 255);
    let p = tilt(0.0, 40.0);
    let width = |y: u32| (0..200).filter(|&x| p.r(x, y) > 128).count();
    let (_, t, _, b) = p.ink(128).expect("drawn");
    assert!(width(b - 3) > width(t + 2) + 4, "the top is further");
    // An almost flat tilt is almost the flat picture: the sheet is not shifted by its supersampling.
    let flat = draw(200, 100, vec![sheet()]);
    assert_eq!(tilt(0.02, 0.0).ink(128), flat.ink(128));
}

#[test]
fn a_deep_zoom_of_a_tilted_picture_is_drawn() {
    // Whole, the sheet would be 40 times the canvas and fit in no texture.
    let g = Group {
        layers: vec![fill(1000, 500, Color::WHITE)],
        tilt: Vec2::new(1.0, 0.5),
        scale: 40.0,
        ..Default::default()
    };
    let p = draw(1000, 500, vec![Draw::Group(g)]);
    for (x, y) in [(0, 0), (999, 0), (500, 250), (0, 499), (999, 499)] {
        assert_eq!(p.r(x, y), 255, "{x} {y}");
    }
}

#[test]
fn motion_blur_leaves_no_stripes() {
    // One bright column exposed over 24 pixels is an even grey band, not a comb.
    let column = solid(Rect::new(50.0, 0.0, 1.0, 20.0), Color::WHITE);
    let blur = MotionBlur {
        pan: Vec2::new(24.0, 0.0),
        ..Default::default()
    };
    let layers = vec![Draw::Group(Group {
        layers: vec![column],
        blur,
        ..Default::default()
    })];
    let p = draw(100, 20, layers);
    let band: Vec<u8> = (42..59).map(|x| p.r(x, 10)).collect();
    let (lo, hi) = (band.iter().min().expect("band"), band.iter().max().expect("band"));
    assert!(*lo >= 9 && hi - lo <= 2, "{band:?}");
}

#[test]
fn motion_blur_smears_along_the_movement() {
    let bar = || solid(Rect::new(90.0, 20.0, 20.0, 60.0), Color::WHITE);
    let blur = |b: MotionBlur| {
        let g = Group {
            layers: vec![bar()],
            blur: b,
            ..Default::default()
        };
        draw(200, 100, vec![Draw::Group(g)])
    };
    let partial =
        |p: &Picture, xs: std::ops::Range<u32>, y| xs.filter(|&x| (10..245).contains(&p.r(x, y))).count();
    let p = blur(MotionBlur {
        pan: Vec2::new(16.0, 0.0),
        ..Default::default()
    });
    let n = partial(&p, 0..200, 50);
    assert!((26..=34).contains(&n), "two edges of 16 pixels: {n}");
    assert!(
        (p.light() - 1200.0).abs() < 12.0,
        "light is spread, not created: {}",
        p.light()
    );
    assert_eq!(p.r(100, 21), 255, "nothing moves vertically");
    let p = blur(MotionBlur {
        pan: Vec2::new(0.0, 16.0),
        ..Default::default()
    });
    assert_eq!(partial(&p, 0..200, 50), 0);
    // A zoom blurs more the further it is from its centre.
    let z = blur(MotionBlur {
        zoom: 0.3,
        center: Vec2::new(0.0, 50.0),
        ..Default::default()
    });
    assert!(partial(&z, 0..200, 50) > 40);
    let z = blur(MotionBlur {
        zoom: 0.3,
        center: Vec2::new(110.0, 50.0),
        ..Default::default()
    });
    assert!(partial(&z, 105..200, 50) <= 3 && partial(&z, 0..100, 50) >= 4);
    // A full canvas has nothing to blend with outside its border.
    let g = Group {
        layers: vec![fill(100, 50, Color::WHITE)],
        blur: MotionBlur {
            pan: Vec2::new(30.0, 0.0),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(draw(100, 50, vec![Draw::Group(g)]).r(0, 25), 255);
}

#[test]
fn nested_groups_compose() {
    let inner = Group {
        layers: vec![solid(Rect::new(40.0, 40.0, 20.0, 20.0), Color::WHITE)],
        opacity: 0.5,
        offset: Vec2::new(10.0, 0.0),
        ..Default::default()
    };
    let outer = Group {
        layers: vec![Draw::Group(inner)],
        scale: 2.0,
        opacity: 0.5,
        ..Default::default()
    };
    let p = draw(100, 100, vec![Draw::Group(outer)]);
    assert!(p.r(70, 50).abs_diff(64) <= 2, "{}", p.r(70, 50));
    assert_eq!(p.ink(20), Some((50, 30, 90, 70)));
    let mut deep = solid(Rect::new(0.0, 0.0, 9.0, 9.0), Color::WHITE);
    for _ in 0..200 {
        deep = Draw::Group(Group {
            layers: vec![deep],
            opacity: 0.99,
            ..Default::default()
        });
    }
    draw(20, 20, vec![deep]);
}

// ---------------------------------------------------------------------------------------------- export, errors

#[test]
fn nv12_ring_is_three_deep_and_keeps_the_order() {
    let mut r = renderer();
    let mut src = Source::default();
    let mut out = vec![];
    for i in 0..8u8 {
        let f = Frame {
            width: 64,
            height: 36,
            layers: vec![fill(64, 36, gray(i * 30))],
        };
        let got = r.render_nv12(&f, &mut src, i64::from(i) * 100).expect("rendered");
        assert_eq!(got.is_some(), i >= 2, "frame {i}");
        out.extend(got);
    }
    out.extend(r.flush_nv12().expect("flushed"));
    assert!(r.flush_nv12().expect("flushed").is_empty());
    assert_eq!(
        out.iter().map(|f| f.pts).collect::<Vec<_>>(),
        (0..8).map(|i| i * 100).collect::<Vec<_>>()
    );
    for (i, f) in out.iter().enumerate() {
        let want = 16.0 + 219.0 * (i as f32 * 30.0) / 255.0;
        assert!(
            (f32::from(f.y[1000]) - want).abs() <= 1.0,
            "frame {i}: {} vs {want}",
            f.y[1000]
        );
        assert_eq!(f.uv[300], 128);
    }
}

#[test]
fn impossible_sizes_are_errors() {
    let mut r = renderer();
    let mut src = Source::default();
    let f = |width, height| Frame {
        width,
        height,
        layers: vec![],
    };
    for (w, h) in [(101, 100), (100, 101)] {
        let e = r.render_nv12(&f(w, h), &mut src, 0).expect_err("odd");
        assert!(e.to_string().contains("pares"), "{e}");
    }
    for (w, h) in [(0, 10), (10, 0), (u32::MAX, 10)] {
        assert!(r.render(&f(w, h), &mut src).is_err());
    }
    assert!(r.render(&f(10, 10), &mut src).is_ok(), "still usable");
}

#[test]
fn the_texture_can_be_sampled_and_is_stable() {
    let mut r = renderer();
    let mut src = Source::default();
    let f = |w| Frame {
        width: w,
        height: 10,
        layers: vec![],
    };
    let a = r.render(&f(20), &mut src).expect("rendered").clone();
    use wgpu::TextureUsages as U;
    assert!(a
        .usage()
        .contains(U::TEXTURE_BINDING | U::COPY_SRC | U::RENDER_ATTACHMENT));
    assert_eq!(a.format(), wgpu::TextureFormat::Rgba8Unorm);
    assert_eq!(&a, r.render(&f(20), &mut src).expect("rendered"));
    assert_ne!(&a, r.render(&f(22), &mut src).expect("rendered"));
}

#[test]
fn a_lost_device_is_an_error_for_every_renderer_on_it() {
    let gpu = Gpu::headless().expect("adapter");
    // wgpu numbers the devices of each instance from zero, so this one looks the same as the first.
    let other = Gpu::headless().expect("adapter");
    let opts = || RendererOptions { base: PathBuf::new() };
    let mut a = Renderer::new(gpu.clone(), opts()).expect("renderer");
    let mut b = Renderer::new(gpu.clone(), opts()).expect("renderer");
    let f = Frame {
        width: 16,
        height: 16,
        layers: vec![],
    };
    a.render_rgba(&f, &mut Source::default()).expect("works before");
    gpu.device.destroy();
    let e = a.render_rgba(&f, &mut Source::default()).expect_err("lost");
    assert!(matches!(e, RenderError::DeviceLost), "{e:?}");
    let e = b.render_nv12(&f, &mut Source::default(), 0).expect_err("lost");
    assert!(matches!(e, RenderError::DeviceLost), "{e:?}");
    assert!(Renderer::new(gpu, opts()).is_err());
    let mut c = Renderer::new(other, opts()).expect("another device goes on");
    c.render_rgba(&f, &mut Source::default()).expect("works");
}

/// Quads are cut near the attachment, which must not be seen.
#[test]
fn enormous_shapes_cover_exactly_what_they_should() {
    let far = 1e6;
    let shape = |rect: Rect, rotation: f32| {
        Draw::Shape(Shape {
            rect,
            rotation,
            fill: Paint::Solid(Color::WHITE),
            ..Default::default()
        })
    };
    let p = draw(40, 40, vec![shape(Rect::new(10.0, -far, far, 2.0 * far), 0.0)]);
    assert_eq!(p.ink(128), Some((10, 0, 40, 40)));
    let p = draw(40, 40, vec![shape(Rect::new(-far, 15.0, far + 25.0, 5.0), 0.0)]);
    assert_eq!(p.ink(128), Some((0, 15, 25, 20)));
    // A band 10 pixels wide that turns around the centre of the canvas
    let band = Rect::new(20.0 - far, 15.0, 2.0 * far, 10.0);
    let p = draw(40, 40, vec![shape(band, 90.0)]);
    assert_eq!(p.ink(128), Some((15, 0, 25, 40)));
    let p = draw(40, 40, vec![shape(band, 45.0)]);
    assert!(
        (p.light() - 10.0 * 2f64.sqrt() * 40.0 + 50.0).abs() < 12.0,
        "{}",
        p.light()
    );
}

/// Straight to the log: what a test prints is lost when the step of the CI runs out of time.
fn say(s: &str) {
    let _ = std::io::Write::write_all(&mut std::io::stderr(), format!("{s}\n").as_bytes());
}
/// The fewest layers that still make the driver hang, each try on a device of its own.
fn shrink(mut layers: Vec<Draw>, hangs: &dyn Fn(&[Draw]) -> bool) -> Vec<Draw> {
    let mut i = 0;
    while i < layers.len() {
        let mut less = layers.clone();
        less.remove(i);
        if !less.is_empty() && hangs(&less) {
            layers = less;
        } else {
            i += 1;
        }
    }
    if let [Draw::Group(g)] = &layers[..] {
        let with = |layers: Vec<Draw>| Draw::Group(Group { layers, ..g.clone() });
        let inner = shrink(g.layers.clone(), &|l| hangs(&[with(l.to_vec())]));
        return vec![with(inner)];
    }
    layers
}

/// One layer of each kind, with `v` wherever a number goes.
fn hostile(v: f32, rect: Rect) -> Vec<Draw> {
    let shadow = Some(Shadow {
        offset: Vec2::new(v, 0.0),
        blur: v,
        spread: v,
        color: Color::BLACK,
    });
    let stroke = Some((v, Color::WHITE));
    let p = Vec2::new(v, 5.0);
    let mut b = text("oi", rect, 20.0);
    (b.shadow, b.outline, b.scale, b.rotation) = (shadow, stroke, v, v);
    b.spans[0].scale = v;
    b.spans[0].pill = Some((Color::WHITE, v, v));
    let blurs = [BackdropMode::Blur(v), BackdropMode::Pixelate(v)];
    let backdrop = |mode| {
        Draw::Backdrop(Backdrop {
            rect,
            radius: v,
            mode,
            opacity: 1.0,
        })
    };
    let layers = vec![
        Draw::Shape(Shape {
            rect,
            radius: v,
            stroke,
            shadow,
            rotation: v,
            ..Default::default()
        }),
        Draw::Mesh(Mesh {
            colors: vec![],
            phase: v,
            opacity: 1.0,
        }),
        Draw::Mesh(Mesh {
            colors: vec![Color::rgba(v, v, v, v)],
            phase: v,
            opacity: v,
        }),
        Draw::Video(Video {
            uv: Rect::new(v, 0.0, 1.0, v),
            radius: v,
            blur: v,
            brightness: v,
            shadow,
            stroke,
            ..Video::new(vref("a"), rect)
        }),
        Draw::Text(b),
        Draw::Text(text("oi", rect, v)),
        Draw::Line(Line {
            width: v,
            draw: v,
            shadow,
            ..line(&[(v, 0.0), (5.0, 5.0), (9.0, v)])
        }),
        Draw::Cursor(Cursor {
            shape: CursorShape::Hand,
            skin: CursorSkin::Dark,
            at: p,
            size: v,
            rotation: v,
            velocity: p,
            opacity: v,
        }),
        backdrop(blurs[0]),
        backdrop(blurs[1]),
        Draw::Spotlight(Spotlight {
            rect,
            radius: v,
            dim: 0.5,
            feather: v,
        }),
    ];
    let g = Group {
        layers: layers.clone(),
        clip: Some((rect, v)),
        tilt: Vec2::new(v, 5.0),
        offset: p,
        scale: 1.1,
        blur: MotionBlur {
            pan: p,
            zoom: v,
            center: p,
        },
        ..Default::default()
    };
    let mut all = layers;
    all.push(Draw::Group(g));
    all
}

/// Temporary: which numbers of one figure freeze the software graphics of Windows. Each case has a process of its own.
#[test]
#[ignore = "temporary"]
fn hunt() {
    let cases = |only: Option<usize>| -> Vec<String> {
        let mut names = vec![];
        let mut case = |name: &str, warm: bool, layers: Vec<Draw>| {
            if only == Some(names.len()) {
                let opts = RendererOptions { base: PathBuf::new() };
                let mut r = Renderer::new(Gpu::headless().expect("adapter"), opts).expect("renderer");
                let mut src = Source::with("a", nv12(20, 20, (128, 128), |_, _| 235));
                let mut go = |layers: Vec<Draw>| {
                    let t = std::time::Instant::now();
                    let f = Frame {
                        width: 32,
                        height: 32,
                        layers,
                    };
                    let r = r
                        .render_rgba(&f, &mut src)
                        .map(|_| "ok")
                        .map_err(|e| e.to_string());
                    say(&format!("CASE {name}: {r:?} {:?}", t.elapsed()));
                };
                if warm {
                    go(hostile(3.0, Rect::new(5.0, 5.0, 20.0, 20.0)));
                }
                go(layers.clone());
                go(layers);
                std::process::exit(0);
            }
            names.push(name.to_string());
        };
        for (n, v, rect) in [
            ("A", 1e6, Rect::new(0.0, 0.0, 1e6, 10.0)),
            ("B", 3000.0, Rect::new(0.0, 0.0, 3000.0, 10.0)),
        ] {
            let all = hostile(v, rect);
            let Draw::Shape(base) = all[0].clone() else {
                unreachable!()
            };
            let first = Draw::Shape(base);
            for k in 1..all.len() {
                let what = format!("{:?}", all[k]).chars().take(9).collect::<String>();
                case(
                    &format!("{n} shape + {k} {what}"),
                    true,
                    vec![first.clone(), all[k].clone()],
                );
                let mut most = all.clone();
                most.remove(k);
                case(&format!("{n} everything but {k} {what}"), true, most);
            }
            let Some(Draw::Group(g)) = all.last().cloned() else {
                unreachable!()
            };
            for (what, g) in [
                (
                    "no tilt",
                    Group {
                        tilt: Vec2::ZERO,
                        ..g.clone()
                    },
                ),
                (
                    "no exposure",
                    Group {
                        blur: Default::default(),
                        ..g.clone()
                    },
                ),
                (
                    "no clip",
                    Group {
                        clip: None,
                        ..g.clone()
                    },
                ),
                (
                    "no offset",
                    Group {
                        offset: Vec2::ZERO,
                        ..g.clone()
                    },
                ),
                (
                    "no layers",
                    Group {
                        layers: vec![],
                        ..g.clone()
                    },
                ),
                (
                    "one layer",
                    Group {
                        layers: vec![first.clone()],
                        ..g.clone()
                    },
                ),
            ] {
                let mut l = all[..all.len() - 1].to_vec();
                l.push(Draw::Group(g));
                case(&format!("{n} everything, group {what}"), true, l);
            }
        }
        names
    };
    if let Ok(n) = std::env::var("HUNT") {
        cases(n.parse().ok());
        return;
    }
    let mut stacks = 0;
    for (i, name) in cases(None).iter().enumerate() {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["hunt", "--exact", "--ignored", "--nocapture"])
            .env("HUNT", i.to_string())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let began = std::time::Instant::now();
        while c.try_wait().unwrap().is_none() {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if began.elapsed().as_secs() < 20 {
                continue;
            }
            say(&format!("CASE {name}: FROZEN"));
            if stacks < 6 {
                stacks += 1;
                let cdb = r"C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe";
                let _ = std::process::Command::new(cdb)
                    .args(["-p", &c.id().to_string(), "-y"])
                    .arg(r"srv*C:\sym*https://msdl.microsoft.com/download/symbols")
                    .args(["-c", "!runaway 7; ~*kn 30; qd"])
                    .status();
            }
            let _ = c.kill();
            let _ = c.wait();
            break;
        }
    }
}

#[test]
fn hostile_numbers_never_break_a_frame() {
    let bad = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        0.0,
        -10.0,
        1e30,
        1e7,
        1e6,
        3000.0,
        1e-30,
    ];
    // On a device of its own: a driver that hangs would take the other tests with it.
    let own = || {
        let opts = RendererOptions { base: PathBuf::new() };
        Renderer::new(Gpu::headless().expect("adapter"), opts).expect("renderer")
    };
    let mut r = own();
    let mut src = Source::with("a", nv12(20, 20, (128, 128), |_, _| 235));
    let began = std::time::Instant::now();
    for v in bad {
        for rect in [
            Rect::new(v, 0.0, 10.0, 10.0),
            Rect::new(0.0, 0.0, v, 10.0),
            Rect::new(5.0, 5.0, 20.0, 20.0),
        ] {
            let all = hostile(v, rect);
            // One at a time first, to know which.
            for layers in all.iter().map(|l| vec![l.clone()]).chain([all.clone()]) {
                let f = Frame {
                    width: 32,
                    height: 32,
                    layers,
                };
                let t = std::time::Instant::now();
                if let Err(e) = r.render_rgba(&f, &mut src) {
                    say(&format!("{v} {rect:?}: {e}"));
                    let hangs = |layers: &[Draw]| {
                        let mut r = own();
                        let layers = layers.to_vec();
                        let bad = r
                            .render_rgba(
                                &Frame { layers, ..f.clone() },
                                &mut Source::with("a", nv12(20, 20, (128, 128), |_, _| 235)),
                            )
                            .is_err();
                        // Waiting for the driver that hangs would hang this too.
                        std::mem::forget(r);
                        bad
                    };
                    let few = shrink(f.layers.clone(), &hangs);
                    say(&format!("the fewest layers: {few:#?}"));
                    panic!("{v} {rect:?}: {e}");
                }
                if t.elapsed().as_secs() >= 5 {
                    say(&format!(
                        "{v} {rect:?}: {} layers took {:?}",
                        f.layers.len(),
                        t.elapsed()
                    ));
                }
            }
        }
    }
    say(&format!("hostile numbers: {:?}", began.elapsed()));
    let p = shoot(&mut r, &mut src, 32, 32, vec![fill(32, 32, Color::WHITE)]);
    assert_eq!(p.r(16, 16), 255);
}
