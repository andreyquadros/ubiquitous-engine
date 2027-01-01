//! Pixels that come from files: images and video frames, uploaded once.

use crate::pipes::{mip_count, texture, view, write, Pipes, Pool, Surface, TARGET};
use crate::{FrameSource, Gpu};
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use takeo_core::geom::Rect;
use takeo_core::scene::VideoRef;
use takeo_media::{ColorSpace, Matrix, Nv12Frame};
use takeo_scenery::Scenery;
use wgpu::util::DeviceExt;
use wgpu::{BindGroup, BufferUsages, Texture, TextureFormat, TextureUsages};

// ---------------------------------------------------------------------------------------------- images

pub struct Picture {
    pub id: u64,
    pub surface: Surface,
    /// The smaller levels were already drawn.
    pub mips_ready: bool,
    used: u64,
    bytes: u64,
}
enum Entry {
    Ready(Picture),
    /// Logged once and tried again from time to time: the person may put the file back.
    Missing(Instant),
}
const RETRY: Duration = Duration::from_secs(2);
const BUDGET: u64 = 512 << 20;
/// Landscapes kept open, 44 MB each in full: a card may have its own, and the person tries one after the other.
const SCENERY: usize = 3;

pub struct Images {
    base: PathBuf,
    map: HashMap<String, Entry>,
    /// The last one drawn comes first.
    scenery: Vec<(&'static str, Picture)>,
    opening: Option<(&'static Scenery, JoinHandle<image::RgbaImage>)>,
    /// A landscape takes a moment to open. The export waits for it; the preview shows it small meanwhile.
    pub wait: bool,
    next: u64,
    clock: u64,
}
impl Images {
    pub fn new(base: PathBuf) -> Self {
        Self {
            base,
            map: HashMap::new(),
            scenery: vec![],
            opening: None,
            wait: true,
            next: 0,
            clock: 0,
        }
    }
    pub fn forget(&mut self) {
        self.map.clear();
    }
    pub fn begin_frame(&mut self, gpu: &Gpu, pipes: &Pipes) {
        self.clock += 1;
        let size = |e: &Entry| if let Entry::Ready(p) = e { p.bytes } else { 0 };
        if self.map.values().map(size).sum::<u64>() > BUDGET {
            let last = self.clock - 1;
            self.map
                .retain(|_, e| !matches!(e, Entry::Ready(p) if p.used < last));
        }
        // Even when nothing shows it any more: while it waits here, `sharper` asks for another drawing.
        if let Some((of, work)) = self.opening.take_if(|(_, work)| work.is_finished()) {
            if let Ok(img) = work.join() {
                self.keep(gpu, pipes, of, &img);
            }
        }
    }
    /// `rect` is where it goes, which tells how big a landscape has to be.
    pub fn get(&mut self, gpu: &Gpu, pipes: &Pipes, path: &str, rect: Rect) -> Option<&mut Picture> {
        if path.is_empty() {
            return None;
        }
        if path.starts_with(takeo_scenery::PREFIX) {
            return self.landscape(gpu, pipes, takeo_scenery::from_path(path)?, rect);
        }
        let first = match self.map.get(path) {
            Some(Entry::Ready(_)) => None,
            Some(Entry::Missing(at)) if at.elapsed() < RETRY => return None,
            Some(Entry::Missing(_)) => Some(false),
            None => Some(true),
        };
        if let Some(first) = first {
            let limit = gpu.device.limits().max_texture_dimension_2d.min(8192);
            let entry = match load(&self.base.join(path), limit) {
                Ok(img) => Entry::Ready(self.upload(gpu, pipes, &img)),
                Err(e) => {
                    if first {
                        tracing::warn!(path, "imagem não desenhada: {e}");
                    }
                    Entry::Missing(Instant::now())
                }
            };
            self.map.insert(path.to_string(), entry);
        }
        match self.map.get_mut(path) {
            Some(Entry::Ready(p)) => {
                p.used = self.clock;
                Some(p)
            }
            _ => None,
        }
    }

    fn landscape(
        &mut self,
        gpu: &Gpu,
        pipes: &Pipes,
        s: &'static Scenery,
        rect: Rect,
    ) -> Option<&mut Picture> {
        let width = rect.w.max(rect.h * 16.0 / 9.0);
        let need = [640, 1920]
            .into_iter()
            .find(|w| width <= *w as f32)
            .unwrap_or(3840);
        let known = self.scenery.iter().position(|(slug, _)| *slug == s.slug);
        let have = known.map_or(0, |i| self.scenery[i].1.surface.size.0);
        if have < need {
            if self.wait {
                self.keep(gpu, pipes, s, &open(s, need));
            } else {
                if have == 0 {
                    self.keep(gpu, pipes, s, &open(s, 640));
                }
                if need > 640 && self.opening.is_none() {
                    let work = std::thread::Builder::new().name("takeo-scenery".into());
                    self.opening = work.spawn(move || open(s, need)).ok().map(|work| (s, work));
                }
            }
        }
        let at = self.scenery.iter().position(|(slug, _)| *slug == s.slug)?;
        self.scenery[..=at].rotate_right(1);
        self.scenery.first_mut().map(|(_, p)| p)
    }
    /// In the place of a smaller one of the same landscape, or of the one that was drawn longest ago.
    fn keep(&mut self, gpu: &Gpu, pipes: &Pipes, s: &Scenery, img: &image::RgbaImage) {
        let p = self.upload(gpu, pipes, img);
        self.scenery.retain(|(slug, _)| *slug != s.slug);
        self.scenery.truncate(SCENERY - 1);
        self.scenery.insert(0, (s.slug, p));
    }
    /// The landscape that was drawn small can be drawn sharp now.
    pub fn sharper(&self) -> bool {
        self.opening.as_ref().is_some_and(|(_, work)| work.is_finished())
    }

    fn upload(&mut self, gpu: &Gpu, pipes: &Pipes, img: &image::RgbaImage) -> Picture {
        self.next += 1;
        let size = img.dimensions();
        let mips = mip_count(size.0, size.1);
        let usage = TARGET | TextureUsages::COPY_DST;
        let surface = Surface::new(&gpu.device, pipes, "image", size, mips, usage);
        write(&gpu.queue, &surface.texture, (0, 0), img, size.0 * 4, size);
        Picture {
            id: self.next,
            surface,
            mips_ready: false,
            used: 0,
            bytes: u64::from(size.0) * u64::from(size.1) * 16 / 3,
        }
    }
}

fn open(s: &Scenery, width: u32) -> image::RgbaImage {
    let large = || image::load_from_memory(&s.full()?);
    let lost = |e: &image::ImageError| tracing::warn!("landscape {}: {e}", s.slug);
    let large = (width > 640).then(large).and_then(|r| r.inspect_err(lost).ok());
    // The large ones are files of the installation, and files get lost: better without detail than without it.
    let img = large.unwrap_or_else(|| image::load_from_memory(s.thumb).unwrap_or_default());
    let img = match img.width().cmp(&width) {
        Ordering::Equal => img,
        Ordering::Greater => img.thumbnail_exact(width, width * 9 / 16),
        Ordering::Less => img.resize_exact(width, width * 9 / 16, FilterType::CatmullRom),
    };
    img.into_rgba8()
}

/// Decodes to premultiplied RGBA, upright, no side above `limit`.
fn load(path: &Path, limit: u32) -> image::ImageResult<image::RgbaImage> {
    let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    if img.width().max(img.height()) > limit {
        img = img.resize(limit, limit, FilterType::Triangle);
    }
    let mut img = img.into_rgba8();
    for px in img.pixels_mut() {
        let a = u32::from(px.0[3]);
        if a < 255 {
            for c in &mut px.0[..3] {
                *c = ((u32::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
    Ok(img)
}

// ---------------------------------------------------------------------------------------------- video

pub struct VideoTexture {
    /// Changes with every upload, so a cached blur knows when it is stale.
    pub serial: u64,
    pub size: (u32, u32),
    pub bind: BindGroup,
    /// Quarter-size RGBA copy with mips, only made for pictures drawn more than 4 times smaller.
    pub small: Option<Surface>,
    color: ColorSpace,
    y: Texture,
    uv: Texture,
    /// Held, so its address cannot be given to another frame while it is compared.
    frame: Arc<Nv12Frame>,
    path: String,
    used: u64,
}

#[derive(Default)]
pub struct Videos {
    slots: Vec<VideoTexture>,
    /// Answers of this frame, so that the source is asked once per reference.
    asked: HashMap<VideoRef, Option<u64>>,
    warned: Vec<String>,
    next: u64,
    clock: u64,
}
impl Videos {
    pub fn begin_frame(&mut self, pool: &mut Pool) {
        self.clock += 1;
        self.asked.clear();
        let now = self.clock;
        for old in self.slots.extract_if(.., |s| now - s.used > 90) {
            old.small.into_iter().for_each(|s| pool.put(s));
        }
    }
    pub fn by_serial(&mut self, serial: u64) -> Option<&mut VideoTexture> {
        self.slots.iter_mut().find(|s| s.serial == serial)
    }
    /// Serial of the texture that holds the frame of `r`.
    pub fn get(
        &mut self,
        gpu: &Gpu,
        pipes: &Pipes,
        pool: &mut Pool,
        src: &mut dyn FrameSource,
        r: &VideoRef,
    ) -> Option<u64> {
        if let Some(known) = self.asked.get(r) {
            return *known;
        }
        let serial = src.frame(r).and_then(|f| {
            let max = gpu.device.limits().max_texture_dimension_2d;
            if !is_sound(&f, max) {
                if !self.warned.contains(&r.path) {
                    tracing::warn!(path = %r.path, f.width, f.height, "quadro de vídeo inválido");
                    self.warned.push(r.path.clone());
                }
                return None;
            }
            Some(self.upload(gpu, pipes, pool, &r.path, f))
        });
        self.asked.insert(r.clone(), serial);
        serial
    }

    fn upload(&mut self, gpu: &Gpu, pipes: &Pipes, pool: &mut Pool, path: &str, f: Arc<Nv12Frame>) -> u64 {
        let clock = self.clock;
        if let Some(s) = self.slots.iter_mut().find(|s| Arc::ptr_eq(&s.frame, &f)) {
            s.used = clock;
            return s.serial;
        }
        self.next += 1;
        let size = (f.width, f.height);
        let half = (f.width.div_ceil(2), f.height.div_ceil(2));
        // Prefer the texture that showed this same file, so two files side by side do not trade places.
        let free = |s: &&mut VideoTexture| s.used < clock && s.size == size && s.color == f.color;
        let reuse = self
            .slots
            .iter_mut()
            .filter(free)
            .min_by_key(|s| (s.path != path, s.used));
        let slot = match reuse {
            Some(s) => s,
            None => {
                let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
                let y = texture(&gpu.device, "luma", size, 1, TextureFormat::R8Unorm, usage);
                let uv = texture(&gpu.device, "chroma", half, 1, TextureFormat::Rg8Unorm, usage);
                let yuv = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("yuv"),
                    contents: bytemuck::cast_slice(&yuv_matrix(f.color)),
                    usage: BufferUsages::UNIFORM,
                });
                let bind = pipes.bind_video(&gpu.device, &view(&y), &view(&uv), &yuv);
                self.slots.push(VideoTexture {
                    serial: 0,
                    size,
                    bind,
                    small: None,
                    color: f.color,
                    y,
                    uv,
                    frame: f.clone(),
                    path: String::new(),
                    used: 0,
                });
                let last = self.slots.len() - 1;
                &mut self.slots[last]
            }
        };
        write(&gpu.queue, &slot.y, (0, 0), &f.y, f.y_stride, size);
        write(&gpu.queue, &slot.uv, (0, 0), &f.uv, f.uv_stride, half);
        if let Some(s) = slot.small.take() {
            pool.put(s);
        }
        slot.frame = f;
        slot.path = path.to_string();
        slot.serial = self.next;
        slot.used = clock;
        slot.serial
    }
}

/// The planes really have the rows they promise; wgpu would otherwise reject the whole frame.
fn is_sound(f: &Nv12Frame, max: u32) -> bool {
    let plane = |len: usize, stride: u32, row: u32, rows: u32| {
        stride >= row && len as u64 >= u64::from(stride) * u64::from(rows - 1) + u64::from(row)
    };
    (1..=max).contains(&f.width)
        && (1..=max).contains(&f.height)
        && plane(f.y.len(), f.y_stride, f.width, f.height)
        && f.uv_stride.is_multiple_of(2)
        && plane(
            f.uv.len(),
            f.uv_stride,
            f.width.div_ceil(2) * 2,
            f.height.div_ceil(2),
        )
}

/// `rgb = M * (y, u, v, 1)`. Matrix and range fold into one, so the shader has no branches.
fn yuv_matrix(c: ColorSpace) -> [[f32; 4]; 3] {
    let (kr, kb) = match c.matrix {
        Matrix::Bt601 => (0.299, 0.114),
        Matrix::Bt709 => (0.2126, 0.0722),
        Matrix::Bt2020 => (0.2627, 0.0593),
    };
    let kg = 1.0 - kr - kb;
    let (ys, y0, cs) = if c.full_range {
        (1.0, 0.0, 1.0)
    } else {
        (255.0 / 219.0, 16.0 / 255.0, 255.0 / 224.0)
    };
    // Chroma is centred on 128/255 in both ranges; 0.5 tints the greys.
    let c0 = 128.0 / 255.0;
    let row = |u: f32, v: f32| [ys, u * cs, v * cs, -y0 * ys - (u + v) * cs * c0];
    [
        row(0.0, 2.0 * (1.0 - kr)),
        row(-2.0 * (1.0 - kb) * kb / kg, -2.0 * (1.0 - kr) * kr / kg),
        row(2.0 * (1.0 - kb), 0.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yuv_matrix_matches_the_published_709_coefficients() {
        let m = yuv_matrix(ColorSpace::default());
        for (got, want) in [
            (m[0][2], 1.5748),
            (m[1][1], -0.1873),
            (m[1][2], -0.4681),
            (m[2][1], 1.8556),
        ] {
            assert!((got * 224.0 / 255.0 - want).abs() < 1e-3);
        }
    }

    #[test]
    fn a_landscape_is_as_big_as_it_is_drawn_and_the_preview_does_not_wait_for_it() {
        let gpu = Gpu::headless().expect("no adapter: install mesa-vulkan-drivers");
        let pipes = Pipes::new(&gpu.device);
        let mut all = Images::new(PathBuf::new());
        let width = |all: &mut Images, slug: &str, w: f32, h: f32| {
            let path = format!("{}{slug}", takeo_scenery::PREFIX);
            all.begin_frame(&gpu, &pipes);
            let p = all.get(&gpu, &pipes, &path, Rect::new(0.0, 0.0, w, h))?;
            Some(p.surface.size.0)
        };
        assert_eq!(width(&mut all, "moon", 640.0, 360.0), None);
        assert_eq!(width(&mut all, "dunes", 640.0, 360.0), Some(640));
        assert_eq!(width(&mut all, "dunes", 1920.0, 1080.0), Some(1920));
        // An upright video shows a slice of it, as tall as the picture.
        assert_eq!(width(&mut all, "dunes", 1080.0, 1920.0), Some(3840));
        assert_eq!(width(&mut all, "dunes", 640.0, 360.0), Some(3840), "it was open");

        all.wait = false;
        assert_eq!(width(&mut all, "fjord", 1920.0, 1080.0), Some(640));
        let start = Instant::now();
        while !all.sharper() {
            assert!(start.elapsed() < Duration::from_secs(60), "never opened");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(width(&mut all, "fjord", 1920.0, 1080.0), Some(1920));
        assert!(!all.sharper(), "nothing else to open");

        for slug in ["lagoon", "aurora", "silk-coral"] {
            width(&mut all, slug, 64.0, 36.0);
        }
        assert_eq!(all.scenery.len(), SCENERY);
        assert_eq!(all.scenery[0].0, "silk-coral");
    }

    #[test]
    fn a_landscape_that_lost_its_file_is_there_without_detail() {
        let dunes = takeo_scenery::find("dunes").expect("landscape");
        let lost = Scenery {
            slug: "lost",
            ..*dunes
        };
        let (whole, small) = (open(dunes, 1280), open(&lost, 1280));
        assert_eq!(whole.dimensions(), (1280, 720));
        assert_eq!(small.dimensions(), (1280, 720));
        let apart = whole
            .iter()
            .zip(small.iter())
            .map(|(a, b)| u64::from(a.abs_diff(*b)));
        assert!(apart.sum::<u64>() / (whole.len() as u64) < 8);
    }

    #[test]
    fn short_or_absurd_planes_are_refused() {
        let ok = Nv12Frame {
            width: 5,
            height: 3,
            pts: 0,
            y: vec![0; 8 * 2 + 5],
            y_stride: 8,
            uv: vec![0; 8 + 6],
            uv_stride: 8,
            color: Default::default(),
        };
        assert!(is_sound(&ok, 8192));
        assert!(!is_sound(
            &Nv12Frame {
                y_stride: 4,
                ..ok.clone()
            },
            8192
        ));
        assert!(!is_sound(
            &Nv12Frame {
                uv: vec![0; 13],
                ..ok.clone()
            },
            8192
        ));
        assert!(!is_sound(
            &Nv12Frame {
                width: 0,
                ..ok.clone()
            },
            8192
        ));
        assert!(!is_sound(
            &Nv12Frame {
                height: 9000,
                ..ok.clone()
            },
            8192
        ));
        assert!(!is_sound(
            &Nv12Frame {
                y_stride: u32::MAX,
                uv_stride: u32::MAX,
                ..ok
            },
            8192
        ));
    }
}
