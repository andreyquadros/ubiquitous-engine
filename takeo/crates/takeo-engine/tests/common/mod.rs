//! A recording made up for the tests, in which every instant can be recognised afterwards.
#![allow(dead_code)]

pub mod person;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use takeo_core::ink::{BoardSpan, BoardStyle, InkPoint, InkStroke, InkTool};
use takeo_core::model::*;
use takeo_core::telemetry::{Button, Click, CursorSample, FullscreenChange, Telemetry};
use takeo_core::time::{frame_to_us, secs, Us, MS, SEC};
use takeo_engine::{finish_recording, ExportJob, NewProject, ProjectDir};
use takeo_media::audio::{self, RATE};
use takeo_media::{create_encoder, open_video, DecodeOptions, EncoderConfig, Nv12Frame, VideoCodec};

pub const FPS: u32 = 30;
/// Moments with a white flash of 100 ms and, in the system sound, a beep that starts together.
pub const FLASHES: [Us; 3] = [2 * SEC, 9 * SEC, 13 * SEC + 500 * MS];
/// Nobody speaks and the screen is blue.
pub const PAUSE: (Us, Us) = (4 * SEC, 8 * SEC);
pub const CLICKS: [Us; 3] = [10 * SEC, 10 * SEC + 700 * MS, 11 * SEC + 400 * MS];
pub const TARGET: (f32, f32) = (0.3, 0.35);
/// Half of the side of the green square under the clicks, in heights of the recording.
pub const TARGET_HALF: f32 = 0.05;
pub const PEN: (Us, Us) = (12 * SEC, 13 * SEC);
pub const SLIDES: (Us, Us) = (14 * SEC + 500 * MS, 17 * SEC);
pub const BOARD: (Us, Us) = (17 * SEC + 500 * MS, 19 * SEC + 500 * MS);
pub const LENGTH: Us = 20 * SEC;

pub struct Yuv(pub u8, pub u8, pub u8);
pub const GREY: Yuv = Yuv(110, 128, 128);
pub const BLUE: Yuv = Yuv(32, 240, 118);
pub const GREEN: Yuv = Yuv(173, 42, 26);
pub const WHITE: Yuv = Yuv(235, 128, 128);
pub const MAGENTA: Yuv = Yuv(78, 214, 230);
pub const YELLOW: Yuv = Yuv(219, 16, 138);

pub fn blank(w: u32, h: u32, c: &Yuv) -> Nv12Frame {
    let n = w as usize * h as usize;
    Nv12Frame {
        width: w,
        height: h,
        pts: 0,
        y: vec![c.0; n],
        y_stride: w,
        uv: [c.1, c.2].repeat(n / 4),
        uv_stride: w,
        color: Default::default(),
    }
}
pub fn fill(f: &mut Nv12Frame, x: std::ops::Range<u32>, y: std::ops::Range<u32>, c: &Yuv) {
    let x = x.start / 2 * 2..(x.end / 2 * 2).min(f.width);
    for row in y.start / 2 * 2..(y.end / 2 * 2).min(f.height) {
        let at = (row * f.y_stride) as usize;
        f.y[at + x.start as usize..at + x.end as usize].fill(c.0);
        if row % 2 == 0 {
            let at = (row / 2 * f.uv_stride) as usize;
            for p in f.uv[at + x.start as usize..at + x.end as usize].chunks_exact_mut(2) {
                p.copy_from_slice(&[c.1, c.2]);
            }
        }
    }
}
fn speaking(t: Us) -> bool {
    (600 * MS..PAUSE.0).contains(&t) || (PAUSE.1..19 * SEC).contains(&t)
}

/// Syllables on a voice of 130 Hz, and room noise.
pub fn voice(length: Us, speaking: impl Fn(Us) -> bool) -> Vec<f32> {
    let frames = (length * RATE as i64 / SEC) as usize;
    let mut mic = Vec::with_capacity(frames * 2);
    let mut noise = 1u32;
    for i in 0..frames {
        let s = i as f32 / RATE as f32;
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mut v = (noise >> 16) as f32 / 65_536.0 * 0.002;
        if speaking((s * 1e6) as Us) {
            let syllable = (s * std::f32::consts::TAU * 4.0).sin().max(-0.6) * 0.5 + 0.5;
            v += (1..18)
                .map(|k| (s * 130.0 * k as f32 * std::f32::consts::TAU).sin() / k as f32)
                .sum::<f32>()
                * 0.12
                * syllable;
        }
        mic.extend([v, v]);
    }
    mic
}

/// A file with the picture that `frame` gives for each moment.
pub fn film(path: &std::path::Path, size: (u32, u32), length: Us, mut frame: impl FnMut(Us) -> Nv12Frame) {
    let mut enc = create_encoder(&EncoderConfig {
        path: path.into(),
        width: size.0,
        height: size.1,
        fps: FPS,
        codec: VideoCodec::H264,
        bitrate: 8_000_000,
        audio: false,
    })
    .unwrap();
    for n in 0.. {
        let t = frame_to_us(n, FPS);
        if t >= length {
            break;
        }
        enc.push_video(&Nv12Frame { pts: t, ..frame(t) }).unwrap();
    }
    enc.finish().unwrap();
}

/// Creates a project with one recording of `w`x`h`, as the recorder would leave it.
pub fn recording(parent: &std::path::Path, w: u32, h: u32, length: Us) -> (ProjectDir, Project) {
    let dir = ProjectDir::create(parent, "Ensaio").unwrap();
    let mut grey = blank(w, h, &GREY);
    let (half, cx, cy) = (
        (TARGET_HALF * h as f32) as u32,
        (TARGET.0 * w as f32) as u32,
        (TARGET.1 * h as f32) as u32,
    );
    fill(&mut grey, cx - half..cx + half, cy - half..cy + half, &GREEN);
    let (blue, white) = (blank(w, h, &BLUE), blank(w, h, &WHITE));
    film(&dir.resolve("take-1-screen.mp4"), (w, h), length, |t| {
        if FLASHES.iter().any(|f| (*f..*f + 100 * MS).contains(&(t + 1))) {
            white.clone()
        } else if (PAUSE.0..PAUSE.1).contains(&(t + 1)) {
            blue.clone()
        } else {
            grey.clone()
        }
    });

    let mic = voice(length, speaking);
    let mut system = vec![0f32; mic.len()];
    for f in FLASHES {
        let from = audio::us_to_frames(f) as usize;
        for i in 0..RATE as usize / 10 {
            if let Some(x) = system.get_mut((from + i) * 2..(from + i) * 2 + 2) {
                x.fill(0.5 * (i as f32 * 3000.0 * std::f32::consts::TAU / RATE as f32).sin());
            }
        }
    }
    audio::write_wav(&dir.resolve("take-1-mic.wav"), &mic).unwrap();
    audio::write_wav(&dir.resolve("take-1-system.wav"), &system).unwrap();

    let telemetry = Telemetry {
        cursor: (0..length / (16 * MS))
            .map(|i| {
                let t = i * 16 * MS;
                // Reaches the target at 9.5 s, by a curve.
                let k = ((t - 8 * SEC) as f32 / 1.5e6).clamp(0.0, 1.0);
                let k = k * k * (3.0 - 2.0 * k);
                CursorSample {
                    t,
                    x: 0.75 + (TARGET.0 - 0.75) * k,
                    y: 0.7 + (TARGET.1 - 0.7) * k,
                }
            })
            .collect(),
        clicks: CLICKS
            .iter()
            .map(|t| Click {
                t: *t,
                x: TARGET.0,
                y: TARGET.1,
                button: Button::Left,
                up: t + 90 * MS,
            })
            .collect(),
        ink: vec![InkStroke {
            tool: InkTool::Pen,
            width: 0.02,
            points: (0..=20)
                .map(|i| InkPoint {
                    t: PEN.0 + (PEN.1 - PEN.0) * i / 20,
                    x: 0.25 + 0.2 * i as f32 / 20.0,
                    y: 0.55 + 0.03 * (i as f32).sin(),
                })
                .collect(),
            ..Default::default()
        }],
        boards: vec![BoardSpan {
            start: BOARD.0,
            end: BOARD.1,
            style: BoardStyle::default(),
        }],
        fullscreen: vec![
            FullscreenChange {
                t: SLIDES.0,
                on: true,
            },
            FullscreenChange {
                t: SLIDES.1,
                on: false,
            },
        ],
        scale: 1.0,
        ..Default::default()
    };
    std::fs::write(
        dir.resolve("take-1-telemetry.json"),
        serde_json::to_vec(&telemetry).unwrap(),
    )
    .unwrap();

    let word = |text: &str, a: f64, b: f64| Word::new(text, secs(a), secs(b));
    let take = Take {
        id: "t1".into(),
        screen: MediaRef::new("take-1-screen.mp4"),
        mic: Some(MediaRef::new("take-1-mic.wav")),
        system: Some(MediaRef::new("take-1-system.wav")),
        duration: length,
        width: w,
        height: h,
        fps: FPS,
        telemetry: Some("take-1-telemetry.json".into()),
        transcript: Some(Transcript {
            lang: "pt".into(),
            words: vec![
                word("Primeiro", 0.6, 1.4),
                word("exemplo", 1.5, 2.6),
                word("falado.", 2.7, 3.9),
                word("Depois", 8.0, 8.9),
                word("eu", 9.1, 9.5),
                word("clico", 9.6, 10.6),
                word("aqui.", 10.8, 12.5),
            ]
            .into_iter()
            .filter(|w| w.end < length)
            .collect(),
        }),
        ..Default::default()
    };
    let p = finish_recording(&dir, None, take, &NewProject::default()).unwrap();
    (dir, p)
}

pub fn export(dir: &ProjectDir, p: &Project, s: &ExportSettings, out: &str) -> std::path::PathBuf {
    let out = dir.dir.join(out);
    let job = ExportJob::start(dir, Arc::new(p.clone()), s, &out).unwrap();
    while job.progress().done.is_none() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let last = job.progress();
    println!(
        "{}: {} frames at {:.1}/s with {}",
        out.display(),
        last.frames,
        last.speed,
        last.encoder
    );
    let out = job.wait().unwrap();
    assert_eq!(last.frames, last.total);
    out
}
pub fn pictures(path: &std::path::Path) -> Vec<Arc<Nv12Frame>> {
    let mut d = open_video(path, DecodeOptions::default()).unwrap();
    std::iter::from_fn(|| d.next_frame().unwrap()).collect()
}
pub fn at(f: &Nv12Frame, x: f32, y: f32) -> (u8, u8, u8) {
    let (px, py) = (
        ((x * f.width as f32) as u32).min(f.width - 1),
        ((y * f.height as f32) as u32).min(f.height - 1),
    );
    let c = (py / 2 * f.uv_stride + px / 2 * 2) as usize;
    (f.y[(py * f.y_stride + px) as usize], f.uv[c], f.uv[c + 1])
}
/// Share of the picture with the colour of the pen (0xFF5A36).
pub fn inked(f: &Nv12Frame) -> f32 {
    let n = f.uv.chunks_exact(2).filter(|p| p[0] < 106 && p[1] > 185).count();
    n as f32 / (f.uv.len() / 2) as f32
}
/// Share of the picture that is green like the target.
pub fn green(f: &Nv12Frame) -> f32 {
    let n = f.uv.chunks_exact(2).filter(|p| p[0] < 75 && p[1] < 60).count();
    n as f32 / (f.uv.len() / 2) as f32
}
/// Share of the picture with this colour, dark or light. Each system's encoder moves it a little.
pub fn share(f: &Nv12Frame, c: &Yuv) -> f32 {
    let near = |p: &&[u8]| p[0].abs_diff(c.1) < 32 && p[1].abs_diff(c.2) < 32;
    f.uv.chunks_exact(2).filter(near).count() as f32 / (f.uv.len() / 2) as f32
}
/// When the beeps start: energy at 3 kHz in windows of 2 ms.
pub fn beeps(path: &std::path::Path) -> Vec<Us> {
    let mut s = audio::open(path, None, &AtomicBool::new(false)).unwrap();
    let mut x = vec![0f32; s.frames() as usize * 2];
    s.read(0, &mut x).unwrap();
    const N: usize = 96;
    let level: Vec<f32> = x
        .chunks_exact(N * 2)
        .map(|w| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, f) in w.chunks_exact(2).enumerate() {
                let a = i as f32 * 3000.0 * std::f32::consts::TAU / RATE as f32;
                re += f[0] * a.cos();
                im += f[0] * a.sin();
            }
            (re * re + im * im).sqrt() / N as f32
        })
        .collect();
    let top = level.iter().copied().fold(0.0, f32::max);
    let mut out = vec![];
    let mut quiet = usize::MAX;
    for (i, l) in level.iter().enumerate() {
        if *l > top * 0.4 {
            // A new one after 100 ms without any.
            if quiet > 50 {
                out.push(audio::frames_to_us((i * N) as i64));
            }
            quiet = 0;
        } else {
            quiet = quiet.saturating_add(1);
        }
    }
    out
}
