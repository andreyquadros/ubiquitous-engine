//! Draws moments of the demonstration projects to PNG files, to be looked at.
//!
//! `cargo run --release -p takeo-render --example moments -- <folder> <project|lesson|highlights> <height> <seconds>...`
//!
//! `highlights` shows one animated highlight after the other, each for four seconds, and takes the shape of the video
//! after a dash: `highlights-vertical`, `highlights-square`; `highlights-camera` with the person in the whole picture.

use image::RgbaImage;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use takeo_core::geom::{Color, Rect};
use takeo_core::model::*;
use takeo_core::scene::*;
use takeo_core::{demo, time::secs};
use takeo_media::Nv12Frame;
use takeo_render::{FrameSource, Gpu, Renderer, RendererOptions};

/// One still picture for each file of the project.
struct Stills {
    screen: Arc<Nv12Frame>,
    camera: Arc<Nv12Frame>,
}
impl FrameSource for Stills {
    fn frame(&mut self, r: &VideoRef) -> Option<Arc<Nv12Frame>> {
        Some(if r.path.contains("camera") {
            self.camera.clone()
        } else {
            self.screen.clone()
        })
    }
}
struct Nothing;
impl FrameSource for Nothing {
    fn frame(&mut self, _: &VideoRef) -> Option<Arc<Nv12Frame>> {
        None
    }
}

fn rect(r: [f32; 4], radius: f32, c: u32) -> Draw {
    Draw::Shape(Shape {
        rect: Rect::new(r[0], r[1], r[2], r[3]),
        radius,
        fill: Paint::Solid(Color::hex(c)),
        ..Default::default()
    })
}
fn text(s: &str, size: f32, x: f32, y: f32, c: u32) -> Draw {
    Draw::Text(TextBlock {
        rect: Rect::new(x, y, 1800.0, size * 1.3),
        spans: vec![TextSpan::new(s, Color::hex(c), 600)],
        size,
        align: Align::Left,
        ..Default::default()
    })
}
/// A slide with writing up to its edges: whatever is cut off or covered shows.
fn slide() -> Vec<Draw> {
    let mut v = vec![rect([0.0, 0.0, 2560.0, 1440.0], 0.0, 0xF6F7FB)];
    for x in 0..32 {
        let c = if x % 2 == 0 { 0x2A3180 } else { 0xFF5A36 };
        v.push(rect([x as f32 * 80.0, 0.0, 80.0, 16.0], 0.0, c));
        v.push(rect([x as f32 * 80.0, 1424.0, 80.0, 16.0], 0.0, c));
    }
    v.push(text("Resultados do trimestre", 120.0, 160.0, 140.0, 0x171B45));
    for (i, h) in [300.0, 420.0, 380.0, 560.0, 700.0].into_iter().enumerate() {
        v.push(rect(
            [200.0 + i as f32 * 440.0, 1240.0 - h, 300.0, h],
            24.0,
            0x5B63D9,
        ));
        v.push(text(
            &format!("{}", 2021 + i),
            56.0,
            270.0 + i as f32 * 440.0,
            1270.0,
            0x171B45,
        ));
    }
    v
}
fn person() -> Vec<Draw> {
    vec![
        rect([0.0, 0.0, 1280.0, 720.0], 0.0, 0x9FB4C7),
        rect([360.0, 520.0, 560.0, 400.0], 200.0, 0x24476B),
        rect([500.0, 180.0, 280.0, 360.0], 140.0, 0xE3B08C),
    ]
}

/// One of each look, in a panel and in the whole picture.
fn highlights(shape: &str) -> Project {
    use HighlightLook::*;
    let one = |look, kicker: &str, text: &str, detail: &str, icon: &str| Highlight {
        look,
        kicker: kicker.into(),
        text: text.into(),
        detail: detail.into(),
        icon: icon.into(),
        ..Highlight::default()
    };
    let list = "Abra o painel de filtros\nEscolha a região\nExporte o relatório";
    let all = [
        one(
            Phrase,
            "O mais importante",
            "Salve *antes* de fechar a planilha",
            "",
            "lightbulb",
        ),
        one(
            Number,
            "Reduzimos o custo em",
            "38%",
            "já no primeiro mês",
            "trending-down",
        ),
        one(Number, "Economia de", "R$ 1.200 por mês", "", "wallet"),
        one(List, "Três passos", list, "", "list-checks"),
        one(
            Compare,
            "Tempo por relatório",
            "30 minutos\n2 minutos",
            "",
            "timer",
        ),
        // Told the other way round: what is comes before what was.
        Highlight {
            beats: vec![secs(1.6), secs(0.2)],
            ..one(
                Compare,
                "Para fechar o caixa",
                "4 horas\n30 minutos",
                "todo dia",
                "clock",
            )
        },
    ];
    let mut p = demo::project();
    p.overlays.clear();
    p.zooms.clear();
    p.full_spans.clear();
    p.camera_spans.clear();
    p.canvas.aspect = match shape {
        "vertical" => Aspect::Vertical,
        "square" => Aspect::Square,
        _ => Aspect::Wide,
    };
    if shape == "camera" {
        p.camera.layout = CameraLayout::Full;
    }
    for full in [false, true] {
        for h in &all {
            let start = secs(4.0) * p.overlays.len() as i64;
            p.overlays.push(Overlay {
                id: format!("highlight-{}", p.overlays.len()),
                span: Span::timeline(start, start + secs(3.9)),
                kind: OverlayKind::Highlight(Highlight { full, ..h.clone() }),
                ..Overlay::default()
            });
        }
    }
    p
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "moments".into()));
    let which = args.next().unwrap_or_else(|| "lesson".into());
    let height: u32 = args.next().map_or(Ok(1080), |a| a.parse())?;
    let times: Vec<f64> = args.map(|a| a.parse()).collect::<Result<_, _>>()?;
    std::fs::create_dir_all(&out)?;

    let mut r = Renderer::new(Gpu::headless()?, RendererOptions { base: out.clone() })?;
    let mut still = |width, height, layers| -> Result<_, Box<dyn std::error::Error>> {
        let f = Frame {
            width,
            height,
            layers,
            ..Default::default()
        };
        r.render_nv12(&f, &mut Nothing, 0)?;
        Ok(Arc::new(r.flush_nv12()?.pop().ok_or("no frame")?))
    };
    let mut src = Stills {
        screen: still(2560, 1440, slide())?,
        camera: still(1280, 720, person())?,
    };
    let (project, telemetry) = match which.as_str() {
        "project" => (demo::project(), demo::telemetry()),
        w if w.starts_with("highlights") => {
            let shape = w.trim_start_matches("highlights").trim_start_matches('-');
            (highlights(shape), demo::telemetry())
        }
        _ => demo::lesson(),
    };
    let (w, h) = project.output_size(height);
    let ctx = SceneContext::new(Arc::new(project), &telemetry);
    println!("{which}: {:.1} s, {w}x{h}", ctx.duration() as f64 / 1e6);
    for t in times {
        let f = ctx.frame(secs(t), w, h, true);
        let start = Instant::now();
        let px = r.render_rgba(&f, &mut src)?;
        println!("{t:7.2} s: {} layers, {:?}", f.layers.len(), start.elapsed());
        RgbaImage::from_raw(w, h, px)
            .ok_or("size")?
            .save(out.join(format!("{which}-{t:06.2}.png")))?;
    }
    Ok(())
}
