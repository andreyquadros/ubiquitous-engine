//! Draws every primitive to PNG files, to be looked at.
//!
//! `cargo run --release -p takeo-render --example gallery -- <folder> [name]`

use image::RgbaImage;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use takeo_core::geom::{Color, Rect, Vec2};
use takeo_core::model::{Align, CursorSkin, FontFamily};
use takeo_core::scene::*;
use takeo_core::telemetry::CursorShape;
use takeo_media::Nv12Frame;
use takeo_render::{measure, FrameSource, Gpu, Renderer, RendererOptions};

const W: f32 = 1280.0;
const H: f32 = 720.0;
const INK: Color = Color::hex(0x0B0D12);
const MIST: Color = Color::hex(0xE8ECF4);

/// A made-up application window, as a decoder would deliver it.
struct Recording(Arc<Nv12Frame>);
impl FrameSource for Recording {
    fn frame(&mut self, r: &VideoRef) -> Option<Arc<Nv12Frame>> {
        (r.path == "screen").then(|| self.0.clone())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "gallery".into()));
    let only = args.next();
    std::fs::create_dir_all(&out)?;
    let mut r = Renderer::new(Gpu::headless()?, RendererOptions { base: out.clone() })?;
    // The recording is the renderer's own picture of an application, twice as dense as the canvas.
    let app = Frame {
        width: 2560,
        height: 1440,
        layers: app_window(),
        ..Default::default()
    };
    let mut src = Recording(Arc::new(empty(2, 2)));
    r.render_nv12(&app, &mut src, 0)?;
    let screen = r.flush_nv12()?.pop().ok_or("no frame")?;
    let mut src = Recording(Arc::new(screen));
    r.render_rgba(&canvas(photo()), &mut src)
        .map(|p| save(&out.join("photo.png"), 1280, 720, p))??;

    for (name, layers) in [
        ("shapes", shapes()),
        ("mesh", mesh()),
        ("text", texts()),
        ("captions", captions()),
        ("lines", lines()),
        ("cursors", cursors()),
        ("video", video()),
        ("images", images()),
        ("backdrop", backdrop()),
        ("spotlight", spotlight()),
        ("group", groups()),
        ("tilt", tilt()),
        ("motion", motion()),
        ("zoom", zoom()),
    ] {
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        let frame = canvas(layers);
        r.render_rgba(&frame, &mut src)?; // the first one pays for the caches
        let start = std::time::Instant::now();
        let pixels = r.render_rgba(&frame, &mut src)?;
        println!("{name}: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
        save(&out.join(format!("{name}.png")), 1280, 720, pixels)?;
    }
    Ok(())
}
fn canvas(layers: Vec<Draw>) -> Frame {
    Frame {
        width: W as u32,
        height: H as u32,
        layers,
        ..Default::default()
    }
}
fn save(path: &Path, w: u32, h: u32, data: Vec<u8>) -> Result<(), Box<dyn std::error::Error>> {
    Ok(RgbaImage::from_raw(w, h, data).ok_or("size")?.save(path)?)
}
fn empty(w: u32, h: u32) -> Nv12Frame {
    Nv12Frame {
        width: w,
        height: h,
        pts: 0,
        y: vec![16; (w * h) as usize],
        y_stride: w,
        uv: vec![128; (w * h / 2) as usize],
        uv_stride: w,
        color: Default::default(),
    }
}

fn fill(c: Color) -> Draw {
    boxed(Rect::new(0.0, 0.0, W, H), 0.0, c)
}
fn boxed(rect: Rect, radius: f32, c: Color) -> Draw {
    Draw::Shape(Shape {
        rect,
        radius,
        fill: Paint::Solid(c),
        ..Default::default()
    })
}
fn write(s: &str, rect: Rect, size: f32, weight: u16, color: Color) -> TextBlock {
    TextBlock {
        rect,
        spans: vec![TextSpan::new(s, color, weight)],
        size,
        ..Default::default()
    }
}
fn label(s: &str, x: f32, y: f32) -> Draw {
    let b = write(s, Rect::new(x, y, 400.0, 20.0), 14.0, 500, Color::hex(0x7A8296));
    Draw::Text(TextBlock {
        align: Align::Left,
        ..b
    })
}
fn soft(blur: f32, y: f32, a: f32) -> Option<Shadow> {
    Some(Shadow {
        offset: Vec2::new(0.0, y),
        blur,
        spread: 0.0,
        color: INK.alpha(a),
    })
}
fn wallpaper() -> Draw {
    let colors = vec![
        Color::hex(0x5B4BFF),
        Color::hex(0xFF6FA5),
        Color::hex(0xFFB36B),
        Color::hex(0x2BC5F4),
    ];
    Draw::Mesh(Mesh {
        colors,
        phase: 3.0,
        opacity: 1.0,
    })
}

fn app_window() -> Vec<Draw> {
    let mut l = vec![boxed(Rect::new(0.0, 0.0, 2560.0, 1440.0), 0.0, Color::WHITE)];
    l.push(boxed(
        Rect::new(0.0, 0.0, 480.0, 1440.0),
        0.0,
        Color::hex(0xF3F4F8),
    ));
    for i in 0..9 {
        let y = 130.0 + i as f32 * 84.0;
        if i == 2 {
            l.push(boxed(
                Rect::new(24.0, y - 16.0, 432.0, 68.0),
                16.0,
                Color::hex(0xDDE3FF),
            ));
        }
        let names = [
            "Início",
            "Projetos",
            "Relatórios",
            "Clientes",
            "Agenda",
            "Equipe",
            "Arquivos",
            "Metas",
            "Ajustes",
        ];
        let c = if i == 2 {
            Color::hex(0x3347D9)
        } else {
            Color::hex(0x4A5164)
        };
        l.push(boxed(Rect::new(52.0, y + 2.0, 32.0, 32.0), 9.0, c.alpha(0.55)));
        let b = write(names[i], Rect::new(108.0, y, 340.0, 36.0), 28.0, 500, c);
        l.push(Draw::Text(TextBlock {
            align: Align::Left,
            ..b
        }));
    }
    let left = |b: TextBlock| {
        Draw::Text(TextBlock {
            align: Align::Left,
            ..b
        })
    };
    l.push(left(write(
        "Relatórios de vendas",
        Rect::new(560.0, 90.0, 1400.0, 90.0),
        64.0,
        700,
        INK,
    )));
    let p = "Resumo do trimestre, atualizado há 3 minutos. Os valores já incluem as devoluções.";
    l.push(left(write(
        p,
        Rect::new(560.0, 190.0, 1500.0, 40.0),
        28.0,
        400,
        Color::hex(0x5B6275),
    )));
    for (i, (name, value)) in [
        ("Receita", "R$ 482.910"),
        ("Pedidos", "3.274"),
        ("Ticket médio", "R$ 147,50"),
    ]
    .iter()
    .enumerate()
    {
        let x = 560.0 + i as f32 * 640.0;
        l.push(Draw::Shape(Shape {
            rect: Rect::new(x, 280.0, 600.0, 220.0),
            radius: 28.0,
            fill: Paint::Solid(Color::WHITE),
            stroke: Some((2.0, Color::hex(0xE1E4EC))),
            shadow: soft(16.0, 8.0, 0.08),
            ..Default::default()
        }));
        l.push(left(write(
            name,
            Rect::new(x + 40.0, 316.0, 500.0, 40.0),
            28.0,
            500,
            Color::hex(0x5B6275),
        )));
        l.push(left(write(
            value,
            Rect::new(x + 40.0, 376.0, 520.0, 80.0),
            60.0,
            700,
            INK,
        )));
    }
    for i in 0..18 {
        let v = [
            0.4, 0.55, 0.48, 0.62, 0.7, 0.58, 0.66, 0.8, 0.74, 0.69, 0.85, 0.92, 0.78, 0.88, 0.97, 0.9, 0.82,
            1.0,
        ][i];
        let h = 700.0 * v;
        let fill = Paint::Linear {
            from: Color::hex(0x6F7DFF),
            to: Color::hex(0x3347D9),
            angle: 90.0,
        };
        let rect = Rect::new(570.0 + i as f32 * 104.0, 1340.0 - h, 72.0, h);
        l.push(Draw::Shape(Shape {
            rect,
            radius: 14.0,
            fill,
            ..Default::default()
        }));
    }
    l
}

fn photo() -> Vec<Draw> {
    let mut l = vec![Draw::Shape(Shape {
        rect: Rect::new(0.0, 0.0, W, H),
        fill: Paint::Linear {
            from: Color::hex(0x1B2A6B),
            to: Color::hex(0xFF9E7A),
            angle: 90.0,
        },
        ..Default::default()
    })];
    let sun = Shape {
        rect: Rect::new(820.0, 300.0, 180.0, 180.0),
        ellipse: true,
        fill: Paint::Solid(Color::hex(0xFFE9B8)),
        ..Default::default()
    };
    l.push(Draw::Shape(sun));
    for (i, c) in [0x5A3F7F, 0x3A2C63, 0x1C1840].into_iter().enumerate() {
        for k in 0..6 {
            let rect = Rect::new(
                k as f32 * 280.0 - 200.0 + i as f32 * 90.0,
                430.0 + i as f32 * 90.0,
                380.0,
                380.0,
            );
            let fill = Paint::Solid(Color::hex(c));
            l.push(Draw::Shape(Shape {
                rect,
                radius: 30.0,
                fill,
                rotation: 45.0,
                ..Default::default()
            }));
        }
    }
    l
}

fn shapes() -> Vec<Draw> {
    let mut l = vec![fill(MIST)];
    for (i, r) in [0.0, 12.0, 32.0, 64.0, 80.0].into_iter().enumerate() {
        let x = 60.0 + i as f32 * 236.0;
        l.push(Draw::Shape(Shape {
            rect: Rect::new(x, 50.0, 190.0, 160.0),
            radius: r,
            fill: Paint::Solid(Color::WHITE),
            shadow: soft(18.0, 12.0, 0.25),
            ..Default::default()
        }));
        l.push(label(&format!("raio {r}"), x, 226.0));
    }
    let blue = Paint::Linear {
        from: Color::hex(0x4D8DFF),
        to: Color::hex(0x8B5CF6),
        angle: 45.0,
    };
    let base = Shape {
        rect: Rect::new(60.0, 290.0, 260.0, 150.0),
        radius: 28.0,
        fill: blue,
        ..Default::default()
    };
    l.push(Draw::Shape(Shape {
        shadow: soft(26.0, 18.0, 0.35),
        ..base.clone()
    }));
    let glow = Shadow {
        offset: Vec2::ZERO,
        blur: 24.0,
        spread: 6.0,
        color: Color::hex(0x8B5CF6),
    };
    let r = Rect::new(370.0, 290.0, 260.0, 150.0);
    l.push(Draw::Shape(Shape {
        rect: r,
        shadow: Some(glow),
        stroke: Some((4.0, Color::WHITE)),
        ..base.clone()
    }));
    let r = Rect::new(680.0, 290.0, 150.0, 150.0);
    l.push(Draw::Shape(Shape {
        rect: r,
        ellipse: true,
        shadow: soft(20.0, 14.0, 0.35),
        ..base.clone()
    }));
    let r = Rect::new(870.0, 310.0, 340.0, 110.0);
    l.push(Draw::Shape(Shape {
        rect: r,
        ellipse: true,
        stroke: Some((10.0, INK)),
        ..base.clone()
    }));
    let r = Rect::new(80.0, 520.0, 220.0, 120.0);
    l.push(Draw::Shape(Shape {
        rect: r,
        rotation: -12.0,
        shadow: soft(16.0, 16.0, 0.4),
        ..base.clone()
    }));
    for (i, w) in [1.0, 2.0, 6.0, 20.0].into_iter().enumerate() {
        let rect = Rect::new(370.0 + i as f32 * 130.0, 520.0, 100.0, 120.0);
        let fill = Paint::Solid(Color::CLEAR);
        l.push(Draw::Shape(Shape {
            rect,
            stroke: Some((w, INK)),
            fill,
            ..base.clone()
        }));
    }
    let glass = Paint::Solid(Color::WHITE.alpha(0.45));
    let r = Rect::new(920.0, 510.0, 280.0, 150.0);
    l.push(Draw::Shape(Shape {
        rect: r,
        fill: glass,
        shadow: soft(20.0, 14.0, 0.4),
        ..base
    }));
    l
}

fn mesh() -> Vec<Draw> {
    let sets: [&[u32]; 4] = [
        &[0x5B4BFF, 0xFF6FA5, 0xFFB36B, 0x2BC5F4],
        &[0x0F172A, 0x7C3AED, 0x0EA5E9],
        &[0xF97316, 0x3B82F6],
        &[0x052E2B, 0x10B981, 0xFDE68A],
    ];
    let mut l = vec![];
    for (i, set) in sets.into_iter().enumerate() {
        let colors = set.iter().map(|&c| Color::hex(c)).collect();
        let at = Rect::new((i % 2) as f32 * 640.0, (i / 2) as f32 * 360.0, 640.0, 360.0);
        let offset = Vec2::new(at.center().x - 640.0, at.center().y - 360.0);
        let layers = vec![Draw::Mesh(Mesh {
            colors,
            phase: 4.0 + i as f32 * 5.0,
            opacity: 1.0,
        })];
        l.push(Draw::Group(Group {
            layers,
            scale: 0.5,
            offset,
            ..Default::default()
        }));
    }
    l
}

fn texts() -> Vec<Draw> {
    let mut l = vec![fill(Color::hex(0xF7F8FB))];
    for (i, font) in [FontFamily::Inter, FontFamily::Sora, FontFamily::JetbrainsMono]
        .into_iter()
        .enumerate()
    {
        let mut spans = vec![];
        for w in [100, 300, 400, 600, 800, 900] {
            spans.push(TextSpan::new(format!("Ação {w}  "), INK, w));
        }
        let rect = Rect::new(60.0, 40.0 + i as f32 * 58.0, 1160.0, 50.0);
        l.push(Draw::Text(TextBlock {
            rect,
            spans,
            font,
            size: 32.0,
            align: Align::Left,
            ..Default::default()
        }));
    }
    let p = "O texto se ajusta à largura do retângulo e quebra entre palavras, como qualquer pessoa espera. \
        Também sabe quebrar anticonstitucionalissimamente, se for preciso.";
    for (i, align) in [Align::Left, Align::Center, Align::Right].into_iter().enumerate() {
        let rect = Rect::new(60.0 + i as f32 * 400.0, 240.0, 360.0, 190.0);
        l.push(boxed(rect, 0.0, Color::hex(0xE9ECF5)));
        let b = write(p, rect, 20.0, 400, INK);
        l.push(Draw::Text(TextBlock {
            align,
            valign: VAlign::Top,
            line_height: 1.4,
            ..b
        }));
    }
    let r = Rect::new(60.0, 450.0, 1160.0, 60.0);
    let b = write(
        "Привет · Γειά σου · שלום · مرحبا · 🚀🎬✨❤️ · → ✓ ⌘K",
        r,
        32.0,
        500,
        INK,
    );
    l.push(Draw::Text(TextBlock {
        align: Align::Left,
        ..b
    }));
    for (i, size) in [9.0, 11.0, 13.0, 16.0, 20.0, 26.0].into_iter().enumerate() {
        let r = Rect::new(60.0, 520.0 + [0.0, 16.0, 34.0, 55.0, 81.0, 113.0][i], 700.0, 30.0);
        let b = write(
            "Rápida raposa marrom pula sobre o cão preguiçoso 0123456789",
            r,
            size,
            400,
            INK,
        );
        l.push(Draw::Text(TextBlock {
            align: Align::Left,
            valign: VAlign::Top,
            ..b
        }));
    }
    let b = write(
        "Girado",
        Rect::new(1000.0, 540.0, 200.0, 80.0),
        44.0,
        700,
        Color::hex(0x4D5BFF),
    );
    l.push(Draw::Text(TextBlock { rotation: -14.0, ..b }));
    l
}

fn captions() -> Vec<Draw> {
    let mut l = vec![Draw::Image(Image {
        path: "photo.png".into(),
        rect: Rect::new(0.0, 0.0, W, H),
        radius: 0.0,
        cover: true,
        blur: 0.0,
        rotation: 0.0,
        opacity: 1.0,
    })];
    let words = |hot: usize| -> Vec<TextSpan> {
        ["Edite", " sozinho", " em", " minutos"]
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let c = if i == hot {
                    Color::hex(0xFFD84D)
                } else {
                    Color::WHITE
                };
                TextSpan::new(*w, c, 800)
            })
            .collect()
    };
    let line = |y: f32| Rect::new(140.0, y, 1000.0, 90.0);
    let shadow = Some(Shadow {
        offset: Vec2::new(0.0, 4.0),
        blur: 10.0,
        spread: 0.0,
        color: INK.alpha(0.8),
    });
    let base = TextBlock {
        size: 58.0,
        shadow,
        ..Default::default()
    };
    l.push(Draw::Text(TextBlock {
        rect: line(40.0),
        spans: words(1),
        ..base.clone()
    }));
    let outline = Some((6.0, INK));
    l.push(Draw::Text(TextBlock {
        rect: line(150.0),
        spans: words(2),
        outline,
        ..base.clone()
    }));
    let mut spans = words(9);
    spans[1] = TextSpan::new(" ", Color::WHITE, 800);
    let pill = Some((Color::hex(0x4D5BFF), 10.0, 16.0));
    spans.insert(
        2,
        TextSpan {
            pill,
            ..TextSpan::new("sozinho", Color::WHITE, 800)
        },
    );
    l.push(Draw::Text(TextBlock {
        rect: line(260.0),
        spans,
        ..base.clone()
    }));
    let background = Some(TextBox {
        color: INK.alpha(0.82),
        pad: Vec2::new(26.0, 12.0),
        radius: 20.0,
    });
    let rect = Rect::new(240.0, 370.0, 800.0, 130.0);
    let s = "A caixa abraça o texto, mesmo quando a legenda ocupa duas linhas inteiras";
    let b = write(s, rect, 36.0, 600, Color::WHITE);
    l.push(Draw::Text(TextBlock {
        background,
        shadow,
        ..b
    }));
    let mut spans = words(9);
    for (i, s) in spans.iter_mut().enumerate() {
        s.offset = Vec2::new(0.0, [0.0, 0.0, 8.0, 26.0][i]);
        s.opacity = [1.0, 1.0, 0.7, 0.25][i];
        s.scale = [1.0, 1.15, 1.0, 0.9][i];
    }
    l.push(Draw::Text(TextBlock {
        rect: line(530.0),
        spans,
        ..base
    }));
    let mut b = write("Metade da opacidade", line(630.0), 40.0, 800, Color::WHITE);
    (b.outline, b.opacity) = (Some((5.0, INK)), 0.5);
    l.push(Draw::Text(b));
    l
}

fn lines() -> Vec<Draw> {
    let mut l = vec![fill(Color::hex(0xF7F8FB))];
    let red = Color::hex(0xFF3B5C);
    let curve = |x: f32, y: f32, k: f32| -> Vec<Vec2> {
        (0..=40)
            .map(|i| {
                let t = i as f32 / 40.0;
                Vec2::new(x + 320.0 * t, y - (t * std::f32::consts::PI).sin() * 110.0 * k)
            })
            .collect()
    };
    let base = Line {
        points: vec![],
        width: 10.0,
        color: red,
        arrow: true,
        draw: 1.0,
        shadow: soft(8.0, 6.0, 0.35),
        opacity: 1.0,
    };
    for (i, draw) in [0.1, 0.4, 0.75, 1.0].into_iter().enumerate() {
        let x = 60.0 + (i % 3) as f32 * 400.0;
        let y = 190.0 + (i / 3) as f32 * 220.0;
        l.push(Draw::Line(Line {
            points: curve(x, y, 1.0),
            draw,
            ..base.clone()
        }));
        l.push(label(&format!("desenhada {:.0} %", draw * 100.0), x, y + 24.0));
    }
    for (i, width) in [1.0, 2.0, 4.0, 8.0, 16.0].into_iter().enumerate() {
        let y = 330.0 + i as f32 * 34.0;
        let points = vec![Vec2::new(480.0, y), Vec2::new(760.0, y + 10.0)];
        l.push(Draw::Line(Line {
            points,
            width,
            arrow: i > 1,
            color: INK,
            shadow: None,
            ..base.clone()
        }));
    }
    let zig = vec![
        (860.0, 480.0),
        (930.0, 340.0),
        (1000.0, 480.0),
        (1070.0, 340.0),
        (1190.0, 420.0),
    ];
    let points = zig.into_iter().map(|p| Vec2::new(p.0, p.1)).collect();
    let color = Color::hex(0x4D5BFF).alpha(0.5);
    l.push(Draw::Line(Line {
        points,
        width: 28.0,
        arrow: false,
        color,
        shadow: None,
        ..base.clone()
    }));
    let points = vec![Vec2::new(90.0, 640.0), Vec2::new(300.0, 560.0)];
    l.push(Draw::Line(Line {
        points,
        width: 18.0,
        ..base.clone()
    }));
    let points = vec![Vec2::new(700.0, 640.0), Vec2::new(420.0, 640.0)];
    l.push(Draw::Line(Line {
        points,
        width: 12.0,
        color: Color::hex(0x10B981),
        ..base
    }));
    l
}

fn cursors() -> Vec<Draw> {
    use CursorShape::*;
    let shapes = [
        Arrow, Hand, Text, Grab, Crosshair, ResizeH, ResizeV, ResizeDiag, NotAllowed,
    ];
    let mut l = vec![
        fill(Color::hex(0xDDE2EC)),
        boxed(Rect::new(0.0, 230.0, W, 230.0), 0.0, Color::hex(0x2A3042)),
    ];
    for (row, skin) in [CursorSkin::Dark, CursorSkin::Light].into_iter().enumerate() {
        for (i, shape) in shapes.into_iter().enumerate() {
            let at = Vec2::new(
                80.0 + i as f32 * 138.0,
                60.0 + row as f32 * 230.0 + if i < 2 { 0.0 } else { 55.0 },
            );
            let c = Cursor {
                shape,
                skin,
                at,
                size: 110.0,
                rotation: 0.0,
                velocity: Vec2::ZERO,
                opacity: 1.0,
            };
            l.push(Draw::Cursor(c));
            l.push(Draw::Cursor(Cursor {
                at: at + Vec2::new(44.0, 110.0 - if i < 2 { 0.0 } else { 55.0 }),
                size: 28.0,
                ..c
            }));
        }
    }
    let c = Cursor {
        shape: Arrow,
        skin: CursorSkin::Dark,
        at: Vec2::new(80.0, 520.0),
        size: 98.0,
        rotation: 0.0,
        velocity: Vec2::ZERO,
        opacity: 1.0,
    };
    l.push(Draw::Cursor(Cursor {
        skin: CursorSkin::Dot,
        at: Vec2::new(100.0, 580.0),
        ..c
    }));
    for (i, v) in [10.0, 40.0, 120.0].into_iter().enumerate() {
        let at = Vec2::new(300.0 + i as f32 * 210.0, 540.0);
        l.push(Draw::Cursor(Cursor {
            at,
            velocity: Vec2::new(v, v * 0.35),
            ..c
        }));
    }
    l.push(Draw::Cursor(Cursor {
        at: Vec2::new(960.0, 540.0),
        rotation: -18.0,
        ..c
    }));
    l.push(Draw::Cursor(Cursor {
        at: Vec2::new(1120.0, 540.0),
        opacity: 0.4,
        ..c
    }));
    l
}

fn screen(rect: Rect) -> Video {
    Video {
        radius: 18.0,
        shadow: Some(Shadow {
            offset: Vec2::new(0.0, 22.0),
            blur: 30.0,
            spread: 0.0,
            color: INK.alpha(0.5),
        }),
        ..Video::new(
            VideoRef {
                path: "screen".into(),
                t: 0,
            },
            rect,
        )
    }
}
fn video() -> Vec<Draw> {
    let mut l = vec![
        wallpaper(),
        Draw::Video(screen(Rect::new(96.0, 54.0, 1088.0, 612.0))),
    ];
    let cam = Video {
        uv: Rect::new(0.3, 0.1, 0.45, 0.8),
        radius: 90.0,
        stroke: Some((5.0, Color::WHITE)),
        shadow: soft(18.0, 10.0, 0.45),
        ..screen(Rect::new(1050.0, 490.0, 180.0, 180.0))
    };
    l.push(Draw::Video(cam));
    l
}
fn images() -> Vec<Draw> {
    let base = Image {
        path: "photo.png".into(),
        rect: Rect::new(0.0, 0.0, W, H),
        radius: 0.0,
        cover: true,
        blur: 40.0,
        rotation: 0.0,
        opacity: 1.0,
    };
    let mut l = vec![Draw::Image(base.clone())];
    let sharp = Image {
        blur: 0.0,
        radius: 24.0,
        ..base
    };
    l.push(Draw::Image(Image {
        rect: Rect::new(60.0, 60.0, 560.0, 315.0),
        ..sharp.clone()
    }));
    l.push(Draw::Image(Image {
        rect: Rect::new(680.0, 60.0, 240.0, 315.0),
        ..sharp.clone()
    }));
    let r = Rect::new(980.0, 60.0, 240.0, 315.0);
    l.push(boxed(r, 24.0, Color::BLACK.alpha(0.3)));
    l.push(Draw::Image(Image {
        rect: r,
        cover: false,
        ..sharp.clone()
    }));
    l.push(Draw::Image(Image {
        rect: Rect::new(120.0, 440.0, 320.0, 200.0),
        rotation: -8.0,
        ..sharp.clone()
    }));
    for (i, w) in [160.0, 80.0, 40.0].into_iter().enumerate() {
        let rect = Rect::new(560.0 + i as f32 * 200.0, 460.0, w, w * 0.5625);
        l.push(Draw::Image(Image {
            rect,
            radius: 6.0,
            ..sharp.clone()
        }));
    }
    l.push(Draw::Image(Image {
        path: "missing.png".into(),
        ..sharp
    }));
    l
}

fn backdrop() -> Vec<Draw> {
    let mut l = video();
    let area = |x: f32, y: f32, w: f32, h: f32, radius, mode| {
        Draw::Backdrop(Backdrop {
            rect: Rect::new(x, y, w, h),
            radius,
            mode,
            opacity: 1.0,
        })
    };
    l.push(area(330.0, 85.0, 420.0, 50.0, 10.0, BackdropMode::Blur(14.0)));
    l.push(area(
        330.0,
        170.0,
        262.0,
        100.0,
        12.0,
        BackdropMode::Pixelate(14.0),
    ));
    l.push(area(420.0, 420.0, 440.0, 150.0, 28.0, BackdropMode::Blur(24.0)));
    let rect = Rect::new(420.0, 420.0, 440.0, 150.0);
    l.push(Draw::Shape(Shape {
        rect,
        radius: 28.0,
        fill: Paint::Solid(Color::WHITE.alpha(0.35)),
        stroke: Some((1.5, Color::WHITE.alpha(0.7))),
        shadow: soft(24.0, 14.0, 0.35),
        ..Default::default()
    }));
    l.push(Draw::Text(write("Cartão de vidro", rect, 40.0, 700, INK)));
    l
}
fn spotlight() -> Vec<Draw> {
    let mut l = video();
    let rect = Rect::new(600.0, 165.0, 270.0, 110.0);
    l.push(Draw::Spotlight(Spotlight {
        rect,
        radius: 16.0,
        dim: 0.62,
        feather: 14.0,
    }));
    l
}
fn groups() -> Vec<Draw> {
    let mut l = vec![wallpaper()];
    let card = |x: f32| {
        let rect = Rect::new(x, 220.0, 320.0, 280.0);
        vec![
            Draw::Shape(Shape {
                rect,
                radius: 30.0,
                shadow: soft(30.0, 18.0, 0.4),
                ..Default::default()
            }),
            Draw::Text(write("Grupo", rect, 60.0, 800, INK)),
        ]
    };
    l.push(Draw::Group(Group {
        layers: card(60.0),
        opacity: 0.5,
        ..Default::default()
    }));
    let clip = Some((Rect::new(520.0, 250.0, 240.0, 220.0), 60.0));
    l.push(Draw::Group(Group {
        layers: card(480.0),
        clip,
        ..Default::default()
    }));
    let offset = Vec2::new(520.0, 0.0);
    l.push(Draw::Group(Group {
        layers: card(480.0),
        scale: 0.6,
        offset,
        ..Default::default()
    }));
    l
}
fn tilt() -> Vec<Draw> {
    let layers = vec![Draw::Video(screen(Rect::new(130.0, 72.0, 1020.0, 574.0)))];
    vec![
        wallpaper(),
        Draw::Group(Group {
            layers,
            tilt: Vec2::new(-22.0, 9.0),
            ..Default::default()
        }),
    ]
}
fn motion() -> Vec<Draw> {
    let half = |x: f32, blur| {
        let clip = Some((Rect::new(x, 0.0, 632.0, H), 0.0));
        Draw::Group(Group {
            layers: video(),
            clip,
            blur,
            ..Default::default()
        })
    };
    let zoom = MotionBlur {
        zoom: 0.10,
        center: Vec2::new(960.0, 360.0),
        pan: Vec2::ZERO,
    };
    vec![
        half(
            0.0,
            MotionBlur {
                pan: Vec2::new(26.0, 0.0),
                ..Default::default()
            },
        ),
        half(648.0, zoom),
    ]
}
/// The usual picture of an edited recording: zoomed in, with a caption and a pointer.
fn zoom() -> Vec<Draw> {
    let mut inner = vec![Draw::Video(screen(Rect::new(96.0, 54.0, 1088.0, 612.0)))];
    inner.push(Draw::Cursor(Cursor {
        shape: CursorShape::Hand,
        skin: CursorSkin::Dark,
        at: Vec2::new(420.0, 236.0),
        size: 40.0,
        rotation: 0.0,
        velocity: Vec2::ZERO,
        opacity: 1.0,
    }));
    let zoomed = Group {
        layers: inner,
        scale: 2.0,
        offset: Vec2::new(330.0, 210.0),
        ..Default::default()
    };
    let mut b = write(
        "Clique no cartão de receita",
        Rect::new(140.0, 600.0, 1000.0, 80.0),
        40.0,
        700,
        Color::WHITE,
    );
    b.background = Some(TextBox {
        color: INK.alpha(0.85),
        pad: Vec2::new(24.0, 12.0),
        radius: 18.0,
    });
    let m = measure(&b);
    let bar = Rect::new(m.x, m.bottom() + 16.0, m.w * 0.6, 4.0);
    vec![
        wallpaper(),
        Draw::Group(zoomed),
        Draw::Text(b),
        boxed(bar, 2.0, Color::hex(0xFFD84D)),
    ]
}
