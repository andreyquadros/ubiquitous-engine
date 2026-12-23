//! Sounds and pictures made in code: the click effect and a whole demonstration take, for the "try it" button and
//! for tests. Nothing here needs the network, a microphone or a permission.

mod paint;
mod speech;
mod ui;

use crate::audio::RATE;
use crate::dsp::Biquad;
use crate::wav::WavWriter;
use crate::*;
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;
use takeo_core::geom::Vec2;
use takeo_core::model::{MediaRef, Take, Transcript, Word};
use takeo_core::telemetry::{
    Button, Click, CursorSample, CursorShape, KeyPress, Scroll, ShapeChange, Telemetry,
};
use takeo_core::time::{frame_count, frame_to_us, secs, MS, SEC};

/// White noise, the same in every run.
pub(crate) struct Noise(pub u32);
impl Noise {
    /// -1..1
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as i32 as f32 / i32::MAX as f32
    }
}

/// A soft mouse click, mono at 48 kHz: the button going down, or coming back up.
pub fn click_sound(down: bool) -> Arc<Vec<f32>> {
    static S: OnceLock<[Arc<Vec<f32>>; 2]> = OnceLock::new();
    let s = S.get_or_init(|| [true, false].map(|d| Arc::new(make_click(d))));
    s[if down { 0 } else { 1 }].clone()
}
fn make_click(down: bool) -> Vec<f32> {
    let sr = RATE as f32;
    let (body, tick, decay) = if down {
        (1150.0, 3100.0, 0.0045)
    } else {
        (1650.0, 4200.0, 0.003)
    };
    let soft = Biquad::low_pass(6500.0, 0.7);
    let mut st = [0f32; 2];
    let mut noise = Noise(0x51AB);
    (0..(0.03 * sr) as usize)
        .map(|i| {
            let t = i as f32 / sr;
            let x = (TAU * body * t).sin() * (-t / decay).exp() * 0.55
                + (TAU * tick * t).sin() * (-t / (decay * 0.4)).exp() * 0.25
                + noise.next() * (-t / 0.0012).exp() * 0.35;
            // In and out without an edge of its own.
            let edge = (t / 0.0004).min(1.0) * ((0.03 - t) / 0.006).clamp(0.0, 1.0);
            soft.run(x, &mut st) * edge * 0.5
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
pub struct DemoOptions {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}
impl Default for DemoOptions {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            fps: 30,
        }
    }
}
pub const DEMO_LENGTH: Us = 24 * SEC;

/// Writes a finished recording to `dir` (which must exist): someone shows how to create a report in a web
/// application, with the hesitation, the repeated phrase and the pauses that the automatic edit removes. The
/// paths of the returned take are file names inside `dir`.
pub fn demo_take(dir: &Path) -> Result<Take> {
    demo_take_with(dir, DemoOptions::default(), &mut |_| {}, &AtomicBool::new(false))
}
pub fn demo_take_with(
    dir: &Path,
    o: DemoOptions,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Take> {
    if !dir.is_dir() {
        return Err(MediaError::NotFound(dir.into()));
    }
    let words = script();
    write_mono(&dir.join("demo-mic.wav"), &speech::speak(&words, DEMO_LENGTH))?;
    write_mono(&dir.join("demo-system.wav"), &chimes())?;
    check(cancel)?;

    let telemetry = telemetry();
    let json = serde_json::to_vec(&telemetry).map_err(|e| MediaError::Backend(e.to_string()))?;
    std::fs::write(dir.join("demo-telemetry.json"), json)?;

    let mut enc = create_encoder(&EncoderConfig {
        path: dir.join("demo-screen.mp4"),
        width: o.width,
        height: o.height,
        fps: o.fps,
        codec: VideoCodec::H264,
        bitrate: (o.width as u64 * o.height as u64 * 4).clamp(1_000_000, 20_000_000) as u32,
        audio: false,
    })?;
    let total = frame_count(DEMO_LENGTH, o.fps);
    let states: Vec<ui::State> = (0..total)
        .map(|i| ui::State::at(frame_to_us(i, o.fps) as f32 / SEC as f32))
        .collect();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8);
    let mut i = 0;
    while i < states.len() {
        check(cancel)?;
        // The next few different pictures, each with how many frames it stays: most of the time nothing moves,
        // as on any screen.
        let runs: Vec<&[ui::State]> = states[i..].chunk_by(|a, b| a == b).take(threads).collect();
        let drawn: Vec<Result<Nv12Frame>> = std::thread::scope(|s| {
            let jobs: Vec<_> = runs
                .iter()
                .map(|r| {
                    s.spawn(|| {
                        let px = ui::draw(&r[0], o.width as usize, o.height as usize);
                        convert::rgba_to_nv12(&px, o.width, o.height, 0)
                    })
                })
                .collect();
            jobs.into_iter()
                .map(|j| {
                    j.join()
                        .unwrap_or_else(|_| Err(MediaError::Backend("falha ao desenhar".into())))
                })
                .collect()
        });
        for (run, frame) in runs.iter().zip(drawn) {
            let mut frame = frame?;
            for _ in *run {
                check(cancel)?;
                frame.pts = frame_to_us(i as u64, o.fps);
                enc.push_video(&frame)?;
                i += 1;
                progress(i as f32 / total as f32);
            }
        }
    }
    enc.finish()?;
    Ok(Take {
        name: "Demonstração".into(),
        screen: MediaRef::new("demo-screen.mp4"),
        mic: Some(MediaRef::new("demo-mic.wav")),
        system: Some(MediaRef::new("demo-system.wav")),
        duration: DEMO_LENGTH,
        width: o.width,
        height: o.height,
        fps: o.fps,
        telemetry: Some("demo-telemetry.json".into()),
        transcript: Some(Transcript {
            lang: "pt".into(),
            words,
        }),
        ..Default::default()
    })
}
fn write_mono(path: &Path, x: &[f32]) -> Result<()> {
    let mut w = WavWriter::create(path, None)?;
    let mut two = Vec::with_capacity(1 << 16);
    for c in x.chunks(1 << 15) {
        two.clear();
        two.extend(c.iter().flat_map(|v| [*v, *v]));
        w.write(&two)?;
    }
    w.finish()
}

/// What is said, with the time each sentence starts.
fn script() -> Vec<Word> {
    let lines = [
        (
            0.5,
            "Oi! Nesse vídeo eu mostro como criar um relatório em segundos.",
        ),
        (5.2, "Abro a área de relatórios e, hum, clico em novo."),
        (9.0, "Aqui eu digito, aqui eu digito o nome."),
        (12.7, "Ligo o envio automático e pronto: é só criar."),
        (16.7, "Ele já aparece na lista."),
        (18.9, "E com um atalho acho qualquer coisa."),
        (22.0, "Simples assim!"),
    ];
    let mut out = vec![];
    for (start, text) in lines {
        let mut t = secs(start);
        for w in text.split(' ') {
            let letters = w.chars().filter(|c| c.is_alphabetic()).count() as i64;
            let d = 95 * MS + letters * 46 * MS;
            let mut word = Word::new(w, t, t + d);
            word.confidence = 0.96;
            word.ends_segment = w.ends_with(['.', '!', '?']);
            out.push(word);
            // A comma is a short breath.
            t += d + if w.ends_with([',', ':']) {
                230 * MS
            } else {
                28 * MS
            };
        }
    }
    out
}

/// Small sounds of the application itself: the notice that the report was created, the search opening.
fn chimes() -> Vec<f32> {
    let sr = RATE as f32;
    let mut x = vec![0f32; (DEMO_LENGTH / 1000 * RATE as i64 / 1000) as usize];
    let notes = [
        (ui::CREATED + 0.15, 880.0, 0.22),
        (ui::CREATED + 0.29, 1318.5, 0.2),
        (ui::SEARCH, 740.0, 0.08),
        (ui::ENTER, 987.8, 0.1),
    ];
    for (t, hz, amp) in notes {
        let at = (t * sr) as usize;
        for (i, o) in x.iter_mut().skip(at).take((0.9 * sr) as usize).enumerate() {
            let t = i as f32 / sr;
            let env = (t / 0.004).min(1.0) * (-t * 7.0).exp() * ((0.9 - t) / 0.05).min(1.0);
            *o += ((TAU * hz * t).sin() + 0.25 * (TAU * hz * 2.0 * t).sin()) * env * amp;
        }
    }
    x
}

/// Minimum-jerk: how a hand goes from one point to another.
fn reach(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0);
    k * k * k * (10.0 - 15.0 * k + 6.0 * k * k)
}

fn telemetry() -> Telemetry {
    use CursorShape::{Arrow, Hand, Text};
    // Start and end of each movement, and where to.
    let c = ui::targets();
    let moves: [(f32, f32, Vec2); 12] = [
        (1.1, 1.9, Vec2::new(0.42, 0.36)),
        (2.6, 3.4, Vec2::new(0.63, 0.44)),
        (3.9, ui::REPORTS - 0.12, c.reports),
        (5.6, 6.3, Vec2::new(0.45, 0.42)),
        (7.0, ui::NEW - 0.15, c.new),
        (8.7, ui::FIELD - 0.1, c.field),
        (11.6, 12.2, Vec2::new(0.56, 0.60)),
        (12.9, ui::TOGGLE - 0.12, c.toggle),
        (14.3, ui::CREATED - 0.15, c.create),
        (16.4, 17.2, c.row),
        (17.8, 18.4, Vec2::new(0.60, 0.55)),
        (21.4, 22.3, Vec2::new(0.52, 0.66)),
    ];
    let mut cursor = vec![];
    let mut from = Vec2::new(0.55, 0.62);
    let mut push = |t: f32, p: Vec2| {
        cursor.push(CursorSample {
            t: secs(t as f64),
            x: p.x,
            y: p.y,
        })
    };
    let mut at = 0f32;
    for (i, (a, b, to)) in moves.iter().enumerate() {
        while at < *a - 0.01 {
            push(at, from);
            at += 0.1;
        }
        let n = ((b - a) * 60.0) as usize;
        let d = *to - from;
        for k in 0..n {
            let k = k as f32 / n as f32;
            let s = reach(k);
            // The wrist draws an arc, now to one side and now to the other.
            let bow = (PI * s).sin() * 0.07 * if i % 2 == 0 { 1.0 } else { -1.0 };
            push(
                a + k * (b - a),
                Vec2::new(from.x + d.x * s - d.y * bow, from.y + d.y * s + d.x * bow),
            );
        }
        push(*b, *to);
        from = *to;
        at = b + 0.1;
    }
    while at < DEMO_LENGTH as f32 / SEC as f32 {
        push(at, from);
        at += 0.1;
    }
    let click = |t: f32, p: Vec2| Click {
        t: secs(t as f64),
        x: p.x,
        y: p.y,
        button: Button::Left,
        up: secs(t as f64) + 95 * MS,
    };
    let command = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };
    let key = |t: f32, keys: &[&str]| KeyPress {
        t: secs(t as f64),
        keys: keys.iter().map(|k| k.to_string()).collect(),
    };
    let shape = |t: f32, shape| ShapeChange {
        t: secs(t as f64),
        shape,
    };
    Telemetry {
        cursor,
        clicks: vec![
            click(ui::REPORTS, c.reports),
            click(ui::NEW, c.new),
            click(ui::FIELD, c.field),
            click(ui::TOGGLE, c.toggle),
            click(ui::CREATED, c.create),
        ],
        scrolls: (0..8)
            .map(|i| Scroll {
                t: secs(17.25 + i as f64 * 0.06),
                dy: -3.0,
            })
            .collect(),
        keys: vec![key(ui::SEARCH, &[command, "K"]), key(ui::ENTER, &["Enter"])],
        shapes: vec![
            shape(0.0, Arrow),
            shape(ui::REPORTS - 0.3, Hand),
            shape(5.7, Arrow),
            shape(ui::NEW - 0.3, Hand),
            shape(ui::NEW + 0.4, Arrow),
            shape(ui::FIELD - 0.3, Text),
            shape(11.8, Arrow),
            shape(ui::TOGGLE - 0.3, Hand),
            shape(ui::CREATED + 0.3, Arrow),
        ],
        marks: vec![],
        typing: (0..ui::TYPED.chars().count())
            .step_by(3)
            .map(|i| secs((ui::TYPING + i as f32 * ui::KEYSTROKE) as f64))
            .collect(),
        scale: 1.0,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_story_is_consistent() {
        let w = script();
        assert!(w
            .windows(2)
            .all(|p| p[0].end <= p[1].start && p[0].start < p[0].end));
        assert!(w.last().unwrap().end < DEMO_LENGTH);
        let t = telemetry();
        assert!(t.cursor.windows(2).all(|p| p[0].t < p[1].t));
        assert!(t
            .cursor
            .iter()
            .all(|c| (0.0..1.0).contains(&c.x) && (0.0..1.0).contains(&c.y)));
        for c in &t.clicks {
            // The hand is where it clicks, and has arrived.
            assert!(t.cursor_at(c.t).unwrap().dist(Vec2::new(c.x, c.y)) < 1e-3);
        }
        // Pauses for the automatic edit to cut.
        assert!(w.windows(2).filter(|p| p[1].start - p[0].end > 700 * MS).count() >= 4);
    }
    #[test]
    fn the_click_is_short_soft_and_closed() {
        for d in [true, false] {
            let c = click_sound(d);
            let peak = c.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!((0.05..0.6).contains(&peak), "{peak}");
            assert!(c[0].abs() < 1e-3 && c[c.len() - 1].abs() < 1e-3);
        }
    }
    #[test]
    fn the_picture_changes_with_the_story() {
        let at = |t: f32| ui::draw(&ui::State::at(t), 480, 270);
        let shots: Vec<Vec<u8>> = [1.0, 6.0, 9.0, 11.3, 14.5, 17.0, 19.8, 23.0].map(at).to_vec();
        for p in shots.windows(2) {
            let moved = p[0]
                .iter()
                .zip(&p[1])
                .filter(|(a, b)| a.abs_diff(**b) > 24)
                .count();
            assert!(moved > 500, "{moved}");
        }
        // Not a flat picture.
        let mut c: Vec<[u8; 3]> = shots[0].chunks(4).map(|p| [p[0], p[1], p[2]]).collect();
        c.sort_unstable();
        c.dedup();
        assert!(c.len() > 200, "{}", c.len());
        assert!(ui::State::at(1.0) == ui::State::at(1.5));
    }
}
