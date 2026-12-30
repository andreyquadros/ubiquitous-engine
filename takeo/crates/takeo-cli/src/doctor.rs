//! Tries for real what the program needs: drawing, encoding and decoding a small video. Asking the system what it
//! supports is not the same thing.

use takeo_capture::{self as capture, Permission, PermissionState};
use takeo_core::geom::{Color, Rect};
use takeo_core::scene::{Draw, Frame, Paint, Shape, VideoRef};
use takeo_media::{create_encoder, open_video, probe, DecodeOptions, EncoderConfig, Nv12Frame, VideoCodec};
use takeo_render::{FrameSource, Gpu, Renderer, RendererOptions};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Level {
    Ok,
    /// Worse, but it works.
    Warning,
    /// Recording or exporting is impossible.
    Failure,
    Info,
}
struct Report {
    failures: usize,
}
impl Report {
    fn say(&mut self, l: Level, what: &str, detail: impl std::fmt::Display) {
        let mark = match l {
            Level::Ok => "ok   ",
            Level::Warning => "aviso",
            Level::Failure => "FALHA",
            Level::Info => "     ",
        };
        println!("{mark}  {what}: {detail}");
        self.failures += usize::from(l == Level::Failure);
    }
}

struct NoVideo;
impl FrameSource for NoVideo {
    fn frame(&mut self, _: &VideoRef) -> Option<std::sync::Arc<Nv12Frame>> {
        None
    }
}

/// True when this machine can record and export.
pub fn run() -> bool {
    let mut r = Report { failures: 0 };
    println!(
        "Takeo {} em {} {}",
        option_env!("TAKEO_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("\nExportação");
    let mut picture = None;
    match Gpu::headless() {
        Err(e) => r.say(Level::Failure, "Placa de vídeo", e),
        Ok(gpu) => {
            let i = gpu.device.adapter_info();
            let name = format!("{} ({:?}, {:?})", i.name, i.backend, i.device_type);
            if i.device_type == wgpu::DeviceType::Cpu {
                r.say(
                    Level::Warning,
                    "Placa de vídeo",
                    format!("{name}, emulada: exportar será lento"),
                );
            } else {
                r.say(Level::Ok, "Placa de vídeo", name);
            }
            match draw(gpu) {
                Ok(f) => {
                    r.say(Level::Ok, "Composição", "desenha e converte");
                    picture = Some(f);
                }
                Err(e) => r.say(Level::Failure, "Composição", e),
            }
        }
    }
    // They are files of the installation, and not a part of this program.
    match takeo_scenery::ALL.iter().find_map(|s| s.full().err()) {
        None => r.say(Level::Ok, "Paisagens", takeo_scenery::ALL.len()),
        Some(e) => r.say(Level::Warning, "Paisagens", e),
    }
    let picture = picture.unwrap_or_else(grey);
    for (codec, name, required) in [
        (VideoCodec::H264, "H.264", true),
        (VideoCodec::Hevc, "HEVC", false),
    ] {
        match round_trip(codec, &picture) {
            Ok(encoder) => r.say(Level::Ok, name, format!("grava com {encoder} e lê de volta")),
            Err(e) if required => r.say(Level::Failure, name, e),
            Err(e) => r.say(Level::Warning, name, format!("indisponível ({e})")),
        }
    }
    match encodes(3840, 2160, 60) {
        Ok(encoder) => r.say(Level::Ok, "4K a 60 quadros", encoder),
        Err(e) => r.say(Level::Warning, "4K a 60 quadros", format!("indisponível ({e})")),
    }

    println!("\nGravação");
    for (p, name) in [
        (Permission::Screen, "Permissão da tela"),
        (Permission::Microphone, "Permissão do microfone"),
        (Permission::Camera, "Permissão da câmera"),
        (Permission::Input, "Permissão de cliques e atalhos"),
    ] {
        match capture::permission(p) {
            PermissionState::Granted => r.say(Level::Ok, name, "concedida"),
            PermissionState::Denied => r.say(Level::Warning, name, "negada; mude nos ajustes do sistema"),
            PermissionState::Unknown => r.say(Level::Warning, name, "ainda não pedida"),
        }
    }
    match capture::displays() {
        Ok(d) if d.is_empty() => r.say(Level::Failure, "Monitores", "nenhum"),
        Ok(all) => {
            for d in all {
                r.say(
                    Level::Ok,
                    "Monitor",
                    format!("{} ({}x{})", d.name, d.width, d.height),
                );
            }
        }
        // It is there; the person only has to allow it.
        Err(capture::CaptureError::Permission(_)) => {
            r.say(Level::Warning, "Monitores", "só aparecem com a permissão da tela")
        }
        Err(e) => r.say(Level::Failure, "Monitores", e),
    }
    for (what, all) in [
        ("Câmera", capture::cameras()),
        ("Microfone", capture::microphones()),
    ] {
        match all {
            Ok(v) if v.is_empty() => r.say(Level::Info, what, "nenhum dispositivo"),
            Ok(v) => v.iter().for_each(|d| r.say(Level::Ok, what, &d.name)),
            Err(e) => r.say(Level::Warning, what, e),
        }
    }

    println!();
    if r.failures == 0 {
        println!("Este computador grava e exporta.");
    } else {
        println!("Este computador não consegue gravar ou exportar: veja as falhas acima.");
    }
    r.failures == 0
}

const SIZE: (u32, u32) = (1280, 720);

fn draw(gpu: Gpu) -> anyhow::Result<Nv12Frame> {
    let mut r = Renderer::new(
        gpu,
        RendererOptions {
            base: std::env::temp_dir(),
        },
    )?;
    let frame = Frame {
        width: SIZE.0,
        height: SIZE.1,
        layers: vec![Draw::Shape(Shape {
            rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32),
            fill: Paint::Solid(Color::WHITE),
            ..Default::default()
        })],
        ..Default::default()
    };
    let mut out = r.render_nv12(&frame, &mut NoVideo, 0)?;
    if out.is_none() {
        out = r.flush_nv12()?.into_iter().next();
    }
    let f = out.ok_or_else(|| anyhow::anyhow!("nenhum quadro saiu"))?;
    // White in limited range is 235: a driver that draws nothing gives zeros without complaining.
    match f.y.get(f.y.len() / 2) {
        Some(230..=240) => Ok(f),
        v => Err(anyhow::anyhow!("a imagem saiu errada (luz {v:?})")),
    }
}
fn grey() -> Nv12Frame {
    blank(SIZE.0, SIZE.1)
}
fn blank(width: u32, height: u32) -> Nv12Frame {
    let luma = width as usize * height as usize;
    Nv12Frame {
        width,
        height,
        pts: 0,
        y: vec![128; luma],
        y_stride: width,
        uv: vec![128; luma / 2],
        uv_stride: width,
        color: Default::default(),
    }
}
fn config(dir: &std::path::Path, codec: VideoCodec, w: u32, h: u32, fps: u32) -> EncoderConfig {
    EncoderConfig {
        path: dir.join("teste.mp4"),
        width: w,
        height: h,
        fps,
        codec,
        bitrate: takeo_engine::bitrate(w, h, fps, takeo_core::model::Quality::High, codec),
        audio: true,
    }
}
fn round_trip(codec: VideoCodec, picture: &Nv12Frame) -> anyhow::Result<String> {
    let dir = tempfile::tempdir()?;
    let c = config(dir.path(), codec, picture.width, picture.height, 30);
    let mut e = create_encoder(&c)?;
    let name = e.name();
    let mut f = picture.clone();
    for i in 0..15 {
        f.pts = takeo_core::time::frame_to_us(i, 30);
        e.push_audio(&vec![0.0; 3200])?;
        e.push_video(&f)?;
    }
    e.finish()?;
    let info = probe(&c.path)?;
    anyhow::ensure!(info.has_audio, "o som não foi gravado");
    let mut d = open_video(&c.path, DecodeOptions::default())?;
    let mut n = 0;
    while let Some(back) = d.next_frame()? {
        let (a, b) = (back.y.get(back.y.len() / 2), f.y.get(f.y.len() / 2));
        anyhow::ensure!(
            matches!((a, b), (Some(a), Some(b)) if a.abs_diff(*b) < 12),
            "a imagem voltou diferente"
        );
        n += 1;
    }
    anyhow::ensure!(n == 15, "voltaram {n} quadros de 15");
    Ok(name)
}
fn encodes(w: u32, h: u32, fps: u32) -> anyhow::Result<String> {
    let dir = tempfile::tempdir()?;
    let codec = takeo_engine::video_codec(Default::default(), w, h);
    let mut e = create_encoder(&config(dir.path(), codec, w, h, fps))?;
    let name = e.name();
    let mut f = blank(w, h);
    for i in 0..5 {
        f.pts = takeo_core::time::frame_to_us(i, fps);
        e.push_video(&f)?;
    }
    e.finish()?;
    Ok(name)
}
