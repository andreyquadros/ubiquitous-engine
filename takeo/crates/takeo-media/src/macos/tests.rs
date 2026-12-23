//! Real encodes and decodes. They need a Mac but no permission. They call the native backend directly: through
//! the public functions, a broken backend would hide behind the ffmpeg fallback.

use super::apple::{LiveWriter, Tags, VideoSpec, NS};
use super::*;
use std::f32::consts::TAU;
use takeo_core::time::{frame_to_us, MS, SEC};

const W: u32 = 640;
const H: u32 = 360;

/// Smooth gradients (no codec blurs them) and a flat square, in luma and chroma, that says which frame it is.
fn picture(n: u32, pts: Us, w: u32, h: u32, pad: u32) -> Nv12Frame {
    let (ys, cs) = (w + pad, w + pad * 2);
    let mut y = vec![0xAA; (ys * h) as usize];
    let mut uv = vec![0x55; (cs * h / 2) as usize];
    for r in 0..h {
        for c in 0..w {
            let square = (w / 4..w / 2).contains(&c) && (h / 4..h / 2).contains(&r);
            y[(r * ys + c) as usize] = if square {
                level(n)
            } else {
                (30 + c * 90 / w + r * 90 / h) as u8
            };
        }
    }
    for r in 0..h / 2 {
        for c in 0..w / 2 {
            let i = (r * cs + c * 2) as usize;
            uv[i] = (80 + c * 160 / w) as u8;
            uv[i + 1] = (170 - r * 120 / h) as u8;
        }
    }
    Nv12Frame {
        width: w,
        height: h,
        pts,
        y,
        y_stride: ys,
        uv,
        uv_stride: cs,
        color: ColorSpace::default(),
    }
}
/// Consecutive frames differ by more than the error of the codec, for every `n`.
fn level(n: u32) -> u8 {
    (20 + (n * 37) % 200) as u8
}
fn square(f: &Nv12Frame) -> u8 {
    f.y[(f.height * 3 / 8 * f.y_stride + f.width * 3 / 8) as usize]
}
fn is_frame(f: &Nv12Frame, n: u32) -> bool {
    square(f).abs_diff(level(n)) <= 4
}
/// Mean absolute difference of (luma, chroma).
fn error(a: &Nv12Frame, b: &Nv12Frame) -> (f64, f64) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    // An NV12 row has as many bytes of chroma as of luma.
    let plane = |x: &[u8], sx: u32, y: &[u8], sy: u32, rows: u32| {
        let row = |p: &[u8], s: u32, r: u32| p[(r * s) as usize..(r * s + a.width) as usize].to_vec();
        (0..rows)
            .flat_map(|r| row(x, sx, r).into_iter().zip(row(y, sy, r)))
            .map(|(p, q)| p.abs_diff(q) as u64)
            .sum::<u64>() as f64
    };
    let n = (a.width * a.height) as f64;
    (
        plane(&a.y, a.y_stride, &b.y, b.y_stride, a.height) / n,
        plane(&a.uv, a.uv_stride, &b.uv, b.uv_stride, a.height / 2) / (n / 2.0),
    )
}

/// Left: a 440 Hz tone during the odd half seconds. Right: 880 Hz always, quieter.
fn sound(from: usize, frames: usize) -> Vec<f32> {
    (from..from + frames)
        .flat_map(|i| {
            let t = i as f32 / 48_000.0;
            let on = (i / 24_000) % 2 == 1;
            [
                if on { (t * 440.0 * TAU).sin() * 0.5 } else { 0.0 },
                (t * 880.0 * TAU).sin() * 0.1,
            ]
        })
        .collect()
}
fn rms(pcm: &[f32], ch: usize, from: usize, to: usize) -> f32 {
    let s: f32 = pcm[from * 2..to * 2]
        .iter()
        .skip(ch)
        .step_by(2)
        .map(|v| v * v)
        .sum();
    (s / (to - from) as f32).sqrt()
}

fn config(path: &Path, codec: VideoCodec, audio: bool) -> EncoderConfig {
    EncoderConfig {
        path: path.into(),
        width: W,
        height: H,
        fps: 30,
        codec,
        bitrate: 6_000_000,
        audio,
    }
}
/// Encodes one frame per time given, with the sound that goes along each, and closes the file.
fn encode(path: &Path, codec: VideoCodec, times: &[Us], audio: bool) {
    let mut e = create_encoder(&config(path, codec, audio)).unwrap();
    let mut at = 0;
    for (n, t) in times.iter().enumerate() {
        if audio {
            let to = ((t + 33_334) * 48 / 1000) as usize;
            e.push_audio(&sound(at, to - at)).unwrap();
            at = to;
        }
        e.push_video(&picture(n as u32, *t, W, H, 13)).unwrap();
    }
    e.finish().unwrap();
}
fn all_frames(path: &Path) -> Vec<Arc<Nv12Frame>> {
    let mut d = open_video(path, DecodeOptions::default()).unwrap();
    let mut v = vec![];
    while let Some(f) = d.next_frame().unwrap() {
        v.push(f);
    }
    assert!(d.next_frame().unwrap().is_none(), "the end must be sticky");
    v
}

fn round_trip(codec: VideoCodec, name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("vídeo com espaço.mp4");
    let times: Vec<Us> = (0..75).map(|n| frame_to_us(n, 30)).collect();
    std::fs::write(&p, b"an older file, to be replaced").unwrap();
    let e = create_encoder(&config(&p, codec, true)).unwrap();
    assert!(e.name().contains(name), "{}", e.name());
    drop(e);
    encode(&p, codec, &times, true);

    let i = probe(&p).unwrap();
    assert_eq!((i.width, i.height, i.has_audio), (W, H, true));
    assert!((i.duration - 2_500_000).abs() < 30 * MS, "{}", i.duration);
    assert!((i.fps - 30.0).abs() < 0.5, "{}", i.fps);
    // The index at the front, so that a player on the web starts before downloading everything.
    let bytes = std::fs::read(&p).unwrap();
    let find = |tag: &[u8]| bytes.windows(4).position(|w| w == tag).unwrap();
    assert!(find(b"moov") < find(b"mdat"));

    let frames = all_frames(&p);
    assert_eq!(frames.len(), times.len());
    for (n, f) in frames.iter().enumerate() {
        assert!(
            (f.pts - times[n]).abs() <= 1,
            "frame {n}: {} != {}",
            f.pts,
            times[n]
        );
        assert_eq!(f.color, ColorSpace::default());
        assert!(is_frame(f, n as u32), "frame {n} shows {}", square(f));
    }
    for n in [0, 40, 74] {
        let (y, uv) = error(&picture(n, 0, W, H, 0), &frames[n as usize]);
        assert!(y < 2.0 && uv < 2.0, "frame {n}: mean error {y:.2} / {uv:.2}");
    }
}
#[test]
fn h264_and_aac_come_back() {
    round_trip(VideoCodec::H264, "H.264");
}
#[test]
fn hevc_and_aac_come_back() {
    round_trip(VideoCodec::Hevc, "HEVC");
}

#[test]
fn seeking_lands_on_the_frame_on_screen() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    // Irregular on purpose: a burst, a picture held for 3 s, another burst.
    let times: Vec<Us> = (0..40)
        .map(|n| n * 21 * MS + if n >= 20 { 3 * SEC } else { 0 })
        .collect();
    encode(&p, VideoCodec::H264, &times, false);
    assert!(!probe(&p).unwrap().has_audio);
    let frames = all_frames(&p);
    assert_eq!(frames.len(), 40);
    for (f, t) in frames.iter().zip(&times) {
        assert!((f.pts - t).abs() <= 17, "{} != {t}", f.pts); // one tick of the track clock
    }
    let mut d = open_video(&p, DecodeOptions::default()).unwrap();
    let last = *times.last().unwrap();
    let shown = |t: Us| times.iter().rposition(|s| *s <= t).unwrap_or(0) as u32;
    // Inside the held picture, backwards, forwards, the exact start of a frame, just before it, the ends.
    for t in [
        2 * SEC,
        100 * MS,
        3 * SEC,
        3_300 * MS,
        times[20] + MS,
        times[20] - MS,
        times[10] + 100,
        0,
        -5 * SEC,
        last,
        60 * SEC,
        times[5] + 100,
        i64::MAX,
        i64::MIN,
        times[5] + 100,
    ] {
        d.seek(t).unwrap();
        let f = d.next_frame().unwrap().expect("a frame");
        assert!(is_frame(&f, shown(t)), "seek {t}: got {} ({})", square(&f), f.pts);
        // Asking again for the same instant repeats the frame, and playing goes on from there.
        d.seek(t).unwrap();
        assert_eq!(d.next_frame().unwrap().unwrap().pts, f.pts);
        match d.next_frame().unwrap() {
            Some(n) => assert!(is_frame(&n, shown(t) + 1), "after {t}: {}", n.pts),
            None => assert_eq!(shown(t), 39),
        }
    }
    // The time a frame reports finds that same frame.
    for f in &frames {
        d.seek(f.pts).unwrap();
        assert_eq!(d.next_frame().unwrap().unwrap().pts, f.pts);
    }
}

#[test]
fn sound_comes_back_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    let times: Vec<Us> = (0..60).map(|n| frame_to_us(n, 30)).collect();
    encode(&p, VideoCodec::H264, &times, true);
    let pcm = decode_audio(&p).unwrap();
    assert_eq!(pcm.len() % 2, 0);
    assert!((pcm.len() as i64 / 2 - 96_000).abs() < 2400, "{}", pcm.len() / 2);
    // Silence, tone, silence, tone; 25 ms of margin around each change.
    let m = 1200;
    for (half, on) in [(0, false), (1, true), (2, false), (3, true)] {
        let r = rms(&pcm, 0, half * 24_000 + m, (half + 1) * 24_000 - m);
        assert!((r > 0.3) == on && (r < 0.02) != on, "half {half}: {r}");
    }
    assert!((rms(&pcm, 1, m, 90_000) - 0.0707).abs() < 0.02);
    // The start of the tone, to a few milliseconds: more would show between lips and voice.
    let start = pcm.iter().step_by(2).position(|v| v.abs() > 0.15).unwrap() as i64;
    assert!((start - 24_000).abs() < 300, "{start}");
}

/// 16-bit PCM.
fn wav(rate: u32, ch: u16, samples: &[i16]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut b = b"RIFF".to_vec();
    b.extend((data + 36).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    b.extend(ch.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend((rate * ch as u32 * 2).to_le_bytes());
    b.extend((ch * 2).to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    b.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    b
}
#[test]
fn a_mono_file_at_another_rate_is_heard_on_both_sides() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.wav");
    let tone: Vec<i16> = (0..44_100)
        .map(|i| ((i as f32 / 44_100.0 * 440.0 * TAU).sin() * 16_000.0) as i16)
        .collect();
    std::fs::write(&p, wav(44_100, 1, &tone)).unwrap();
    let i = probe(&p).unwrap();
    assert_eq!((i.width, i.height, i.has_audio), (0, 0, true));
    assert!((i.duration - SEC).abs() < 5 * MS);
    let pcm = decode_audio(&p).unwrap();
    assert!((pcm.len() as i64 / 2 - 48_000).abs() < 200, "{}", pcm.len() / 2);
    let (l, r) = (rms(&pcm, 0, 4_800, 43_200), rms(&pcm, 1, 4_800, 43_200));
    assert!((l - 0.345).abs() < 0.02 && (l - r).abs() < 1e-4, "{l} {r}");
    let turns = pcm[9_600..86_400]
        .chunks(2)
        .zip(pcm[9_602..].chunks(2))
        .filter(|(a, b)| a[0] < 0.0 && b[0] >= 0.0)
        .count();
    assert!(
        (turns as i64 - 352).abs() <= 1,
        "{turns} periods in 0.8 s of 440 Hz"
    );
    assert!(open_video(&p, DecodeOptions::default()).is_err());
}

#[test]
fn a_smaller_decode_keeps_the_picture() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    let times: Vec<Us> = (0..10).map(|n| frame_to_us(n, 30)).collect();
    encode(&p, VideoCodec::H264, &times, false);
    let mut d = open_video(&p, DecodeOptions { max_size: Some(320) }).unwrap();
    assert_eq!((d.info().width, d.info().height), (W, H));
    for n in 0..10 {
        let f = d.next_frame().unwrap().unwrap();
        assert_eq!((f.width, f.height), (320, 180));
        assert!(is_frame(&f, n), "{n}: {}", square(&f));
        assert_eq!(f.color, ColorSpace::default());
    }
    assert!(d.next_frame().unwrap().is_none());
}

#[test]
fn a_phone_video_comes_out_upright() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    encode(&p, VideoCodec::H264, &[0, 33_333], false);
    // The rotation a phone writes: a quarter turn clockwise, in the matrix of the track header.
    let mut b = std::fs::read(&p).unwrap();
    let at = b.windows(4).position(|w| w == b"tkhd").unwrap() + 4;
    let matrix = at + if b[at] == 1 { 52 } else { 40 };
    let one = 1i32 << 16;
    for (i, v) in [0, one, 0, -one, 0, 0, (H as i32) << 16, 0, 1 << 30]
        .into_iter()
        .enumerate()
    {
        b[matrix + i * 4..matrix + i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    std::fs::write(&p, b).unwrap();
    let i = probe(&p).unwrap();
    assert_eq!((i.width, i.height), (H, W));
    let f = open_video(&p, DecodeOptions::default())
        .unwrap()
        .next_frame()
        .unwrap()
        .unwrap();
    assert_eq!((f.width, f.height), (H, W));
    let at = |x: u32, y: u32| f.y[(y * f.y_stride + x) as usize] as i32;
    // Darkest corner of the gradient: top left before the turn, top right after it.
    assert!(
        at(H - 4, 3) < 45 && at(3, W - 4) > 195,
        "{} {}",
        at(H - 4, 3),
        at(3, W - 4)
    );
}

#[test]
fn any_order_of_delivery_inside_a_chunk_works() {
    for video_first in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.mp4");
        let mut e = create_encoder(&config(&p, VideoCodec::H264, true)).unwrap();
        for s in 0..5usize {
            let video = |e: &mut Box<dyn Encoder>| {
                for n in s * 30..(s + 1) * 30 {
                    e.push_video(&picture(n as u32, frame_to_us(n as u64, 30), W, H, 0))
                        .unwrap();
                }
            };
            if video_first {
                video(&mut e);
            }
            e.push_audio(&sound(s * 48_000, 48_000)).unwrap();
            if !video_first {
                video(&mut e);
            }
        }
        e.finish().unwrap();
        assert_eq!(all_frames(&p).len(), 150);
        assert!((decode_audio(&p).unwrap().len() as i64 / 2 - 240_000).abs() < 2400);
    }
}

/// What the export relies on: with the sound far enough ahead the writer never refuses both tracks for good. How
/// far that is, is undocumented; the measures go to the log of CI.
#[test]
fn the_writer_moves_on_when_the_sound_is_ahead() {
    use super::apple::NS;
    use super::writer::{Core, Tags, VideoSpec, RATE};
    use std::io::Write;
    use std::time::{Duration, Instant};
    let run = |lead_ms: i64| {
        let dir = tempfile::tempdir().unwrap();
        let spec = VideoSpec {
            path: dir.path().join("a.mp4"),
            width: W,
            height: H,
            fps: 30,
            codec: VideoCodec::H264,
            bitrate: 6_000_000,
            tags: Tags::Bt709,
        };
        let mut core = Core::create(spec, false, true).unwrap();
        let (mut sent, mut n) = (0i64, 0i64);
        let (start, mut last) = (Instant::now(), Instant::now());
        while n < 180 && last.elapsed() < Duration::from_millis(1500) {
            let at = n * NS / 30;
            let mut step = false;
            if sent * NS / RATE < at + lead_ms * 1_000_000 && core.audio_ready() {
                core.append_audio(&sound(sent as usize, 1024), sent).unwrap();
                sent += 1024;
                step = true;
            }
            if core.video_ready() {
                let b = core.buffer().unwrap();
                super::pixels::fill(&b, &picture(n as u32, at / 1000, W, H, 0)).unwrap();
                core.append_video(&b, at).unwrap();
                n += 1;
                step = true;
            }
            if step {
                last = Instant::now();
            } else {
                std::thread::sleep(Duration::from_micros(300));
            }
        }
        // Not `println`: a test that passes would keep it to itself.
        let _ = writeln!(
            std::io::stderr(),
            "writer: sound {lead_ms} ms ahead: {n} frames and {} ms of sound in {:?}, ready: video {} audio {}",
            sent * 1000 / RATE,
            start.elapsed(),
            core.video_ready(),
            core.audio_ready(),
        );
        core.cancel();
        n
    };
    let reached: Vec<i64> = [50, 250, 500, 1000, 2000, 4000].into_iter().map(run).collect();
    assert_eq!(reached[4..], [180, 180], "{reached:?}");
}

#[test]
fn missing_sound_is_silence_until_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    let mut e = create_encoder(&config(&p, VideoCodec::H264, true)).unwrap();
    e.push_audio(&[f32::NAN, f32::INFINITY]).unwrap();
    for n in 0..15 {
        e.push_video(&picture(n, frame_to_us(n as u64, 30), W, H, 0))
            .unwrap();
    }
    e.finish().unwrap();
    let pcm = decode_audio(&p).unwrap();
    assert!((pcm.len() as i64 / 2 - 24_000).abs() < 1200, "{}", pcm.len() / 2);
    assert!(pcm.iter().all(|v| v.abs() < 1e-3));
}

#[test]
fn bad_input_is_an_error_and_leaves_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    let cfg = config(&p, VideoCodec::H264, false);
    for (width, height, fps) in [
        (641, 360, 30),
        (640, 0, 30),
        (640, 360, 0),
        (200_000, 200_000, 30),
    ] {
        let bad = EncoderConfig {
            width,
            height,
            fps,
            ..cfg.clone()
        };
        assert!(create_encoder(&bad).is_err(), "{width}x{height}@{fps}");
    }
    let nowhere = EncoderConfig {
        path: dir.path().join("missing/a.mp4"),
        ..cfg.clone()
    };
    assert!(create_encoder(&nowhere).is_err());

    let mut e = create_encoder(&cfg).unwrap();
    let good = picture(0, 100, W, H, 0);
    let mut short = good.clone();
    short.y.truncate(1000);
    assert!(e.push_video(&short).is_err());
    let mut narrow = good.clone();
    narrow.uv_stride = 100;
    assert!(e.push_video(&narrow).is_err());
    assert!(e.push_video(&picture(0, 0, W / 2, H, 0)).is_err());
    assert!(e.push_video(&picture(0, -1, W, H, 0)).is_err());
    assert!(e.push_video(&picture(0, i64::MAX, W, H, 0)).is_err());
    let mut full = good.clone();
    full.color.full_range = true;
    assert!(e.push_video(&full).is_err());
    assert!(e.push_audio(&[0.0, 0.0]).is_err());
    // None of that spoiled the file.
    e.push_video(&good).unwrap();
    assert!(e.push_video(&good).is_err(), "time stood still");
    assert!(e.push_video(&picture(1, 50, W, H, 0)).is_err(), "time went back");
    e.push_video(&picture(1, 40_000, W, H, 0)).unwrap();
    e.finish().unwrap();
    assert_eq!(all_frames(&p).len(), 2);

    assert!(create_encoder(&cfg).unwrap().finish().is_err());
    assert!(!p.exists(), "a file without frames");
    let mut e = create_encoder(&config(&p, VideoCodec::H264, true)).unwrap();
    e.push_video(&good).unwrap();
    assert!(e.push_audio(&[0.0; 3]).is_err());
    drop(e);
    assert!(!p.exists(), "an abandoned export");
}

#[test]
fn unreadable_files_are_typed_errors() {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("gone.mp4");
    assert!(matches!(probe(&gone), Err(MediaError::NotFound(_))));
    assert!(matches!(decode_audio(&gone), Err(MediaError::NotFound(_))));
    assert!(matches!(
        open_video(dir.path(), DecodeOptions::default()),
        Err(MediaError::NotFound(_))
    ));
    let junk = dir.path().join("junk.mp4");
    std::fs::write(&junk, vec![0x5A; 100_000]).unwrap();
    assert!(probe(&junk).is_err());
    assert!(open_video(&junk, DecodeOptions::default()).is_err());
    let empty = dir.path().join("empty.mp4");
    std::fs::write(&empty, b"").unwrap();
    assert!(probe(&empty).is_err());
    // An export cut in half: the index survives, the pictures do not.
    let p = dir.path().join("a.mp4");
    let times: Vec<Us> = (0..60).map(|n| frame_to_us(n, 30)).collect();
    encode(&p, VideoCodec::H264, &times, true);
    let b = std::fs::read(&p).unwrap();
    std::fs::write(&p, &b[..b.len() / 2]).unwrap();
    if let Ok(mut d) = open_video(&p, DecodeOptions::default()) {
        let mut n = 0;
        while let Ok(Some(_)) = d.next_frame() {
            n += 1;
            assert!(n <= 60);
        }
        let _ = d.seek(SEC);
    }
    assert!(decode_audio(&p).is_err() || decode_audio(&p).unwrap().len() < 97_000 * 2);
}

#[test]
fn a_recording_survives_a_crash_and_holds_its_last_picture() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    let mut w = LiveWriter::create(VideoSpec {
        path: p.clone(),
        width: W,
        height: H,
        fps: 30,
        codec: VideoCodec::H264,
        bitrate: 6_000_000,
        tags: Tags::Bt709,
    })
    .unwrap();
    let pool = apple::new_pool(W, H).unwrap();
    let push = |w: &mut LiveWriter, n: u32, ns: i64| {
        let b = apple::new_buffer(&pool).unwrap();
        pixels::fill(&b, &picture(n, 0, W, H, 0)).unwrap();
        // Live, a busy encoder drops the frame; here every one of them is wanted.
        let from = std::time::Instant::now();
        while !w.push(&b, ns).unwrap() {
            assert!(from.elapsed().as_secs() < 20, "frame {n} never accepted");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    for n in 0..120u32 {
        push(&mut w, n, n as i64 * NS / 30);
    }
    // What a crash now would leave behind.
    let copy = dir.path().join("crash.mp4");
    let from = std::time::Instant::now();
    loop {
        std::fs::copy(&p, &copy).unwrap();
        if probe(&copy).is_ok_and(|i| i.duration > SEC) {
            break;
        }
        assert!(
            from.elapsed().as_secs() < 20,
            "nothing readable on disk while recording"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let f = open_video(&copy, DecodeOptions::default())
        .unwrap()
        .next_frame()
        .unwrap()
        .unwrap();
    assert!(is_frame(&f, 0));

    let b = apple::new_buffer(&pool).unwrap();
    pixels::fill(&b, &picture(0, 0, W, H, 0)).unwrap();
    assert!(!w.push(&b, NS).unwrap(), "a frame from the past must be refused");
    // The way the recorder closes a still screen: the last picture again, one frame before the end.
    push(&mut w, 119, 9 * NS - NS / 30);
    w.finish(9 * NS).unwrap();
    let i = probe(&p).unwrap();
    assert!((i.duration - 9 * SEC).abs() < 40 * MS, "{}", i.duration);
    let mut d = open_video(&p, DecodeOptions::default()).unwrap();
    d.seek(7 * SEC).unwrap();
    assert!(is_frame(&d.next_frame().unwrap().unwrap(), 119));
}

#[test]
fn displays_beyond_the_reach_of_h264_get_hevc() {
    let spec = |width, height| VideoSpec {
        path: "x".into(),
        width,
        height,
        fps: 60,
        codec: VideoCodec::H264,
        bitrate: 1,
        tags: Tags::Bt709,
    };
    assert_eq!(spec(4096, 2304).effective_codec(), VideoCodec::H264);
    assert_eq!(spec(2304, 4096).effective_codec(), VideoCodec::H264);
    assert_eq!(spec(5120, 2880).effective_codec(), VideoCodec::Hevc);
    assert_eq!(spec(3024, 2400).effective_codec(), VideoCodec::Hevc);
}
