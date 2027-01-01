//! The Windows backend against the real system codecs. Runs on the Windows machine of CI, which has no graphics
//! card: what only a card can do says that it was skipped.
#![cfg(target_os = "windows")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};
use takeo_media::os::d3d::{Converter, D3d, Input, TexUse};
use takeo_media::os::decoder::Decoder;
use takeo_media::os::pixels::{bgra_to_nv12, PxRect};
use takeo_media::os::sys::HNS;
use takeo_media::os::writer::{encoders, Mp4Writer, WriterConfig};
use takeo_media::os::{self, mp4};
use takeo_media::*;

const W: u32 = 640;
const H: u32 = 360;
const N: u32 = 90;

/// What the tests are doing now. Media Foundation may stop answering, and then the log would only say which test did
/// not end: when something takes two minutes, this says what it was and ends the program.
static NOW: Mutex<Vec<(u32, String, &str, Instant)>> = Mutex::new(vec![]);
/// Over when it is dropped.
struct Doing(u32);
fn doing(what: &'static str) -> Doing {
    static WATCH: Once = Once::new();
    static NEXT: AtomicU32 = AtomicU32::new(0);
    WATCH.call_once(|| {
        std::thread::spawn(|| loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = NOW.lock().unwrap();
            if let Some((_, test, what, _)) = now.iter().find(|d| d.3.elapsed() > Duration::from_secs(120)) {
                // Not `eprintln!`: the test would keep it to itself.
                let _ = writeln!(std::io::stderr(), "{test} stopped while {what}");
                std::process::exit(101);
            }
        });
    });
    let test = std::thread::current().name().unwrap_or("a thread").to_owned();
    let n = NEXT.fetch_add(1, Relaxed);
    NOW.lock().unwrap().push((n, test, what, Instant::now()));
    Doing(n)
}
impl Drop for Doing {
    fn drop(&mut self) {
        NOW.lock().unwrap().retain(|d| d.0 != self.0);
    }
}

/// Variable frame rate on purpose: after every tenth picture nothing happens for four frames.
fn stamp(i: u32) -> i64 {
    (i + i / 10 * 4) as i64 * 1_000_000 / 30
}
/// A picture that says its own number in eight blocks of the upper half, with colours that also depend on it. The
/// rows are padded with garbage.
fn picture(i: u32) -> Nv12Frame {
    let (w, h) = (W as usize, H as usize);
    let (ys, uvs) = (w + 24, w + 40);
    let mut y = vec![255u8; ys * h];
    let mut uv = vec![255u8; uvs * h / 2];
    for r in 0..h {
        for x in 0..w {
            y[r * ys + x] = if r < h / 2 {
                [16, 235][(i >> (x * 8 / w) & 1) as usize]
            } else {
                60 + (x * 100 / w) as u8
            };
        }
    }
    for r in 0..h / 2 {
        for x in 0..w / 2 {
            uv[r * uvs + x * 2] = 90 + (i % 60) as u8;
            uv[r * uvs + x * 2 + 1] = 180 - (i % 60) as u8;
        }
    }
    Nv12Frame {
        width: W,
        height: H,
        pts: stamp(i),
        y,
        y_stride: ys as u32,
        uv,
        uv_stride: uvs as u32,
        color: ColorSpace::default(),
    }
}
fn number(f: &Nv12Frame) -> u32 {
    let row = f.height as usize / 4 * f.y_stride as usize;
    (0..8)
        .map(|b| ((f.y[row + (b * 2 + 1) * f.width as usize / 16] > 120) as u32) << b)
        .sum()
}
/// Mean difference of luma and of colours.
fn difference(a: &Nv12Frame, b: &Nv12Frame) -> (f64, f64) {
    let plane = |a: &[u8], sa: u32, b: &[u8], sb: u32, rows: u32| {
        let mut sum = 0u64;
        for r in 0..rows as usize {
            let (a, b) = (
                &a[r * sa as usize..][..W as usize],
                &b[r * sb as usize..][..W as usize],
            );
            sum += a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>();
        }
        sum as f64 / (rows * W) as f64
    };
    (
        plane(&a.y, a.y_stride, &b.y, b.y_stride, H),
        plane(&a.uv, a.uv_stride, &b.uv, b.uv_stride, H / 2),
    )
}
/// Silence, and from half a second on a 440 Hz tone.
fn sound(from: usize, to: usize) -> Vec<f32> {
    (from..to)
        .flat_map(|n| {
            let v = (n as f64 * 440.0 * std::f64::consts::TAU / 48_000.0).sin() as f32 * 0.5;
            [if n < 24_000 { 0.0 } else { v }; 2]
        })
        .collect()
}
/// Kinds of the boxes of the file, for the log.
fn boxes(path: &Path) -> String {
    let (b, mut at, mut s) = (std::fs::read(path).unwrap(), 0, String::new());
    while at + 16 <= b.len() {
        let n = |at: usize, len: usize| b[at..at + len].iter().fold(0usize, |v, b| v << 8 | *b as usize);
        let size = if n(at, 4) == 1 { n(at + 8, 8) } else { n(at, 4) };
        s += &format!("{} {size}, ", String::from_utf8_lossy(&b[at + 4..at + 8]));
        if size < 8 {
            break;
        }
        at += size;
    }
    s
}
/// Times as Media Foundation gives them, before anything is corrected.
fn raw_times(path: &Path) -> String {
    use windows::Win32::Media::MediaFoundation::*;
    let _rt = os::sys::Runtime::new().unwrap();
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain([0])
        .collect();
    let mut s = String::new();
    for stream in [
        MF_SOURCE_READER_FIRST_VIDEO_STREAM,
        MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    ] {
        // SAFETY: `wide` ends in zero, and the out parameters outlive the calls.
        unsafe {
            let r = MFCreateSourceReaderFromURL(windows::core::PCWSTR(wide.as_ptr()), None).unwrap();
            for _ in 0..6 {
                let (mut flags, mut t, mut p) = (0, 0, None);
                if r.ReadSample(
                    stream.0 as u32,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut t),
                    Some(&mut p),
                )
                .is_ok()
                {
                    s += &format!("{t}{} ", if p.is_some() { "" } else { "(empty)" });
                }
            }
        }
        s += "| ";
    }
    s
}
fn config(path: PathBuf, codec: VideoCodec, audio: bool) -> EncoderConfig {
    EncoderConfig {
        path,
        width: W,
        height: H,
        fps: 30,
        codec,
        bitrate: 6_000_000,
        audio,
    }
}
/// Second by second, first the pictures and then the sound, as the export does.
fn encode(cfg: &EncoderConfig) -> Result<String> {
    let opening = doing("opening the encoder");
    let mut e = os::create_encoder(cfg)?;
    drop(opening);
    let writing = doing("writing pictures and sound");
    let name = e.name();
    let (mut i, mut heard) = (0, 0);
    while i < N {
        let until = stamp(i) + 1_000_000;
        while i < N && stamp(i) < until {
            e.push_video(&picture(i))?;
            i += 1;
        }
        if cfg.audio {
            let to = (stamp(i) * 48 / 1000) as usize;
            e.push_audio(&sound(heard, to))?;
            heard = to;
        }
    }
    drop(writing);
    let _d = doing("closing the file");
    e.finish()?;
    Ok(name)
}

/// Every picture right, at its time, and then seeking all over the file.
fn check(path: &Path, opts: DecodeOptions) {
    let opening = doing("opening the decoder");
    let mut d = os::open_video(path, opts).unwrap();
    drop(opening);
    let reading = doing("reading the pictures");
    assert_eq!((d.info().width, d.info().height), (W, H));
    for i in 0..N {
        let f = d
            .next_frame()
            .unwrap()
            .unwrap_or_else(|| panic!("only {i} pictures"));
        assert_eq!(number(&f), i, "at {}", f.pts);
        assert!(
            (f.pts - stamp(i)).abs() <= 1000,
            "{i}: {} instead of {}",
            f.pts,
            stamp(i)
        );
        assert_eq!(f.color, ColorSpace::default());
        if (f.width, f.height) == (W, H) {
            let (y, uv) = difference(&f, &picture(i));
            assert!(y < 4.0 && uv < 4.0, "picture {i}: luma {y:.2}, colours {uv:.2}");
        }
    }
    assert!(d.next_frame().unwrap().is_none());
    assert!(d.next_frame().unwrap().is_none());
    drop(reading);

    let _d = doing("seeking");
    let mut at = |t: i64, want: u32| {
        d.seek(t).unwrap();
        for k in want..(want + 3).min(N) {
            let f = d.next_frame().unwrap().unwrap();
            assert_eq!(number(&f), k, "seek to {t}");
        }
    };
    for i in [70, 3, 89, 0, 41, 42, 40, 9, 10, 61, 61] {
        at(stamp(i) + 2000, i);
    }
    // In the middle of a long still stretch the picture before it is on screen.
    at(stamp(10) - 5000, 9);
    at(-1_000_000, 0);
    at(stamp(N) + 60_000_000, N - 1);
}

fn round_trip(codec: VideoCodec) {
    let dir = tempfile::tempdir().unwrap();
    // Accents, spaces and what a URL would not take: folders of real people.
    let path = dir.path().join("Gravação nº 1 #100% ok.mp4");
    let name = match encode(&config(path.clone(), codec, true)) {
        Err(MediaError::Unsupported(e)) if codec == VideoCodec::Hevc => {
            eprintln!("skipped: {e}");
            return;
        }
        r => r.unwrap(),
    };
    println!(
        "{codec:?}: {name}; hardware encoders: {:?}",
        encoders(codec, true)
    );
    let looking = doing("looking at the file");
    let info = os::probe(&path).unwrap();
    drop(looking);
    println!("{info:?}");
    assert_eq!((info.width, info.height, info.has_audio), (W, H, true));
    println!("{:?} {}", mp4::scan(&path), boxes(&path));
    // The sound goes on during the still stretch after the last picture.
    let len = stamp(N);
    assert!(
        (info.duration - len).abs() < 60_000,
        "{} for {len}",
        info.duration
    );
    if codec == VideoCodec::Hevc {
        if let Err(e) = os::open_video(&path, Default::default()) {
            eprintln!("skipped: HEVC cannot be decoded here: {e}");
            return;
        }
    }
    check(&path, DecodeOptions::default());
    check(&path, DecodeOptions { max_size: Some(320) });

    let _d = doing("reading the sound");
    let pcm = os::decode_audio(&path).unwrap();
    let frames = pcm.len() as i64 / 2;
    assert!((frames - stamp(N) * 48 / 1000).abs() < 4800, "{frames} samples");
    let onset = pcm.chunks(2).position(|s| s[0].abs() > 0.1).unwrap() as i64;
    println!("the tone starts {} samples late", onset - 24_000);
    assert!(
        (onset - 24_000).abs() < 2880,
        "sound {} samples off",
        onset - 24_000
    );
    let part = &pcm[48_000 * 2..48_000 * 4];
    let rms = (part.iter().map(|v| (v * v) as f64).sum::<f64>() / part.len() as f64).sqrt();
    assert!((rms - 0.5 / 2f64.sqrt()).abs() < 0.03, "level {rms}");
    let left: Vec<f32> = part.chunks(2).map(|s| s[0]).collect();
    let ups = left.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    assert!((438..=442).contains(&ups), "{ups} Hz");
}

#[test]
fn h264_round_trip() {
    round_trip(VideoCodec::H264);
}
#[test]
fn hevc_round_trip() {
    round_trip(VideoCodec::Hevc);
}

/// A file made by x264, with B-frames, an edit list and missing pictures: what people import.
#[test]
fn imported_file_with_b_frames() {
    let _d = doing("reading the file");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bframes.mp4");
    let kept: Vec<u32> = (0..60).filter(|n| !matches!(n % 10, 5 | 6)).collect();
    let time = |n: u32| n as i64 * 1_000_000 / 30;
    println!("{:?} {}", mp4::scan(&path), boxes(&path));
    println!("compressed, as they come: {}", raw_times(&path));
    // The verbatim form (two backslashes and a question mark), which many programs give.
    let path = path.canonicalize().unwrap();
    let mut d = os::open_video(&path, Default::default()).unwrap();
    println!("{} {:?}", path.display(), d.info());
    for &n in &kept {
        let f = d.next_frame().unwrap().unwrap();
        assert_eq!(number(&f), n, "at {}", f.pts);
        assert!((f.pts - time(n)).abs() <= 1500, "{n}: {}", f.pts);
        let c = (f.uv[f.uv.len() / 2], f.uv[f.uv.len() / 2 + 1]);
        assert!(
            c.0.abs_diff(100 + n as u8) < 4 && c.1.abs_diff(200 - n as u8) < 4,
            "{n}: {c:?}"
        );
    }
    assert!(d.next_frame().unwrap().is_none());
    for n in [44, 2, 59, 0, 27, 28, 13] {
        d.seek(time(n) + 3000).unwrap();
        assert_eq!(number(&d.next_frame().unwrap().unwrap()), n);
    }
    // 5 and 6 do not exist: 4 stays on screen.
    d.seek(time(6)).unwrap();
    assert_eq!(number(&d.next_frame().unwrap().unwrap()), 4);
}

/// What a crash leaves is readable, and finishing a recording gives an ordinary file.
#[test]
fn fragmented_recording() {
    let _d = doing("recording");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("take-1-screen.mp4");
    let cfg = WriterConfig {
        path: path.clone(),
        width: W,
        height: H,
        fps: 30,
        bitrate: 6_000_000,
        codec: VideoCodec::H264,
        audio: false,
        fragmented: true,
        live: true,
    };
    let mut w = Mp4Writer::create(&cfg, None).unwrap();
    println!("{} fragmented: {}", w.name(), w.config().fragmented);
    assert!(w.config().fragmented, "the crash-safe container was refused");
    for i in 0..N {
        let f = picture(i);
        let mut packed = vec![0; w.frame_len()];
        assert!(os::pixels::pack_nv12(
            (&f.y, f.y_stride as usize),
            (&f.uv, f.uv_stride as usize),
            (W as usize, H as usize),
            &mut packed,
        ));
        w.write_nv12(&packed, stamp(i) * 10).unwrap();
    }
    // The encoder works in the background.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while w.backlog() > 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(500));

    // The power goes out: what is on disk now is all there is.
    let crashed = dir.path().join("crashed.mp4");
    std::fs::copy(&path, &crashed).unwrap();
    println!("on disk at the crash: {:?}", mp4::scan(&crashed));
    assert!(mp4::index_fragments(&crashed).unwrap());
    let mut d = os::open_video(&crashed, Default::default()).unwrap();
    let mut n = 0;
    while let Some(f) = d.next_frame().unwrap() {
        assert_eq!(number(&f), n);
        n += 1;
    }
    println!("{n} of {N} pictures survived");
    assert!(n >= N / 3, "only {n} pictures survived");

    // The last picture stays two seconds on screen.
    let end = stamp(N - 1) + 2_000_000;
    w.finish(end * 10, Duration::from_secs(10)).unwrap();
    // Before the index: still a file that opens and shows everything.
    println!(
        "fragmented: {:?} {:?}",
        os::probe(&path).unwrap(),
        mp4::scan(&path)
    );
    let mut d = os::open_video(&path, Default::default()).unwrap();
    let mut n = 0;
    while d.next_frame().unwrap().is_some() {
        n += 1;
    }
    assert_eq!(n, N);
    drop(d);
    assert!(mp4::index_fragments(&path).unwrap());
    let info = os::probe(&path).unwrap();
    println!("indexed: {info:?}");
    assert!(
        (info.duration - end).abs() < 50_000,
        "{} for {end}",
        info.duration
    );
    check(&path, DecodeOptions::default());
}

/// A decoder holds back several pictures until it is told that there are no more.
#[test]
fn short_videos_show_every_picture() {
    let _d = doing("writing and reading");
    let dir = tempfile::tempdir().unwrap();
    for n in [1, 2, 5, 9, 20] {
        let path = dir.path().join(format!("{n}.mp4"));
        let mut e = os::create_encoder(&config(path.clone(), VideoCodec::H264, false)).unwrap();
        for i in 0..n {
            e.push_video(&picture(i)).unwrap();
        }
        e.finish().unwrap();
        let mut d = os::open_video(&path, Default::default()).unwrap_or_else(|e| panic!("{n} pictures: {e}"));
        let mut seen = vec![];
        while let Some(f) = d.next_frame().unwrap() {
            seen.push(number(&f));
        }
        assert_eq!(seen, (0..n).collect::<Vec<_>>());
    }
}

/// A phone held upright: the file says "turn a quarter clockwise".
#[test]
fn rotation_is_applied() {
    let _d = doing("writing and reading");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    let mut e = os::create_encoder(&config(path.clone(), VideoCodec::H264, false)).unwrap();
    // White top left corner, on black.
    let mut f = picture(0);
    for r in 0..H as usize {
        for x in 0..W as usize {
            f.y[r * f.y_stride as usize + x] = if r < 90 && x < 160 { 235 } else { 16 };
        }
    }
    for i in 0..5 {
        f.pts = i * 33_333;
        e.push_video(&f).unwrap();
    }
    e.finish().unwrap();
    let mut b = std::fs::read(&path).unwrap();
    let at = b.windows(4).position(|w| w == b"tkhd").unwrap() + 4;
    let matrix = at + if b[at] == 1 { 52 } else { 40 };
    let m = [0, 0x10000, 0, -0x10000, 0, 0, (H as i32) << 16, 0, 0x4000_0000];
    let m: Vec<u8> = m.iter().flat_map(|v: &i32| v.to_be_bytes()).collect();
    assert_eq!(b[matrix..matrix + 4], 0x10000u32.to_be_bytes(), "not the matrix");
    b[matrix..matrix + 36].copy_from_slice(&m);
    std::fs::write(&path, b).unwrap();

    let info = os::probe(&path).unwrap();
    assert_eq!((info.width, info.height), (H, W));
    let mut d = os::open_video(&path, Default::default()).unwrap();
    assert_eq!((d.info().width, d.info().height), (H, W));
    let f = d.next_frame().unwrap().unwrap();
    assert_eq!((f.width, f.height), (H, W));
    let px = |x: u32, y: u32| f.y[(y * f.y_stride + x) as usize];
    let corners = [px(20, 20), px(H - 20, 20), px(20, W - 20), px(H - 20, W - 20)];
    assert!(
        corners[1] > 200 && corners[0] < 40 && corners[2] < 40 && corners[3] < 40,
        "the corner went to the wrong place: {corners:?}"
    );
}

#[test]
fn hostile_files() {
    let _d = doing("reading broken files");
    let dir = tempfile::tempdir().unwrap();
    let p = |n: &str| dir.path().join(n);
    assert!(matches!(os::probe(&p("none.mp4")), Err(MediaError::NotFound(_))));
    let good =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bframes.mp4")).unwrap();
    let mut noise = 1u32;
    let mut noise = |n: usize| -> Vec<u8> {
        (0..n)
            .map(|_| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (noise >> 24) as u8
            })
            .collect()
    };
    let mut damaged = good.clone();
    let half = good.len() / 2;
    let garbage = noise(4000);
    damaged[half..half + 4000].copy_from_slice(&garbage);
    for (name, bytes) in [
        ("empty.mp4", vec![]),
        ("text.mp4", b"isto nao e um video".repeat(100)),
        ("noise.mp4", noise(100_000)),
        ("cut.mp4", good[..half].to_vec()),
        ("damaged.mp4", damaged),
    ] {
        let path = p(name);
        std::fs::write(&path, bytes).unwrap();
        // An error or some pictures; never a crash and never for ever.
        let probed = os::probe(&path).is_ok();
        let mut n = 0;
        if let Ok(mut d) = os::open_video(&path, Default::default()) {
            while let Ok(Some(_)) = d.next_frame() {
                n += 1;
                assert!(n <= N);
            }
            let _ = d.seek(1_000_000);
        }
        println!(
            "{name}: probe {probed}, {n} pictures, audio {}",
            os::decode_audio(&path).is_ok()
        );
        if !matches!(name, "cut.mp4" | "damaged.mp4") {
            assert!(!probed && n == 0);
        }
    }
}

#[test]
fn sound_without_video() {
    let _d = doing("reading the sound");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.wav");
    // Mono at 22,050 Hz: it has to be converted.
    let pcm: Vec<u8> = (0..22_050)
        .flat_map(|n| (((n as f64 * 0.1).sin() * 16_000.0) as i16).to_le_bytes())
        .collect();
    let mut b = b"RIFF".to_vec();
    b.extend((36 + pcm.len() as u32).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend(22_050u32.to_le_bytes());
    b.extend(44_100u32.to_le_bytes());
    b.extend(b"\x02\0\x10\0data");
    b.extend((pcm.len() as u32).to_le_bytes());
    b.extend(pcm);
    std::fs::write(&path, b).unwrap();
    let info = os::probe(&path).unwrap();
    assert_eq!((info.width, info.height, info.has_audio), (0, 0, true));
    assert!((info.duration - 1_000_000).abs() < 20_000, "{info:?}");
    let pcm = os::decode_audio(&path).unwrap();
    assert!((pcm.len() as i64 / 2 - 48_000).abs() < 1500, "{}", pcm.len());
    assert!(pcm.chunks(2).all(|s| (s[0] - s[1]).abs() < 1e-3));
    assert!(os::open_video(&path, Default::default()).is_err());
}

#[test]
fn hostile_frames_and_abandoned_files() {
    let _d = doing("writing");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    let cfg = config(path.clone(), VideoCodec::H264, false);
    for (w, h, fps, bitrate) in [
        (641, 360, 30, 1),
        (0, 0, 30, 1),
        (640, 360, 0, 1),
        (640, 360, 30, 0),
    ] {
        let c = EncoderConfig {
            width: w,
            height: h,
            fps,
            bitrate,
            ..cfg.clone()
        };
        assert!(matches!(os::create_encoder(&c), Err(MediaError::Unsupported(_))));
    }
    let nowhere = config(dir.path().join("no/folder/a.mp4"), VideoCodec::H264, false);
    assert!(os::create_encoder(&nowhere).is_err());

    let mut e = os::create_encoder(&cfg).unwrap();
    let good = picture(0);
    let with = |f: fn(&mut Nv12Frame)| {
        let mut p = good.clone();
        f(&mut p);
        p
    };
    for bad in [
        with(|f| f.width -= 2),
        with(|f| f.y.truncate(1000)),
        with(|f| f.uv.clear()),
        with(|f| f.uv_stride = 0),
        with(|f| f.y_stride = W - 1),
        with(|f| f.color.full_range = true),
    ] {
        assert!(e.push_video(&bad).is_err());
    }
    assert!(e.push_audio(&[0.0; 64]).is_err(), "there is no audio track");
    e.push_video(&good).unwrap();
    assert!(e.push_video(&good).is_err(), "time stood still");
    e.push_video(&picture(1)).unwrap();
    assert!(path.exists());
    drop(e);
    assert!(!path.exists(), "an abandoned file must disappear");

    let e = os::create_encoder(&cfg).unwrap();
    assert!(e.finish().is_err(), "a video without pictures");
    assert!(!path.exists());
}

/// A decoder made on one thread and used on another, and on a thread of the interface (single-threaded COM).
#[test]
fn threads() {
    let _d = doing("reading");
    use windows::Win32::System::Com::*;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bframes.mp4");
    let mut d = os::open_video(&path, Default::default()).unwrap();
    std::thread::spawn(move || {
        for _ in 0..10 {
            assert!(d.next_frame().unwrap().is_some());
        }
    })
    .join()
    .unwrap();
    std::thread::spawn(move || {
        // SAFETY: balanced on the same thread, after everything created on it is gone.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
        let mut d = os::open_video(&path, Default::default()).unwrap();
        d.seek(1_000_000).unwrap();
        assert!(d.next_frame().unwrap().is_some());
        drop(d);
        // SAFETY: as above.
        unsafe { CoUninitialize() };
    })
    .join()
    .unwrap();
}

/// The conversion of the card against the reference one: catches BT.601, full range and swapped planes.
#[test]
fn colours_of_the_card() {
    let _d = doing("converting");
    use windows::Win32::Graphics::Dxgi::Common::*;
    let d = D3d::new(None).unwrap();
    println!("{:?} video: {}", d.adapter(), d.video);
    if !d.video {
        eprintln!("skipped: no video processor on this machine");
        return;
    }
    let (w, h) = (320, 240);
    let whole = PxRect::new(0, 0, w, h);
    let src = d
        .texture(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, TexUse::Render)
        .unwrap();
    let out = d.texture(w, h, DXGI_FORMAT_NV12, TexUse::Render).unwrap();
    let staging = d.texture(w, h, DXGI_FORMAT_NV12, TexUse::Readback).unwrap();
    let mut c = Converter::new(&d, Input::Bgra, (w, h), (w, h)).unwrap();
    for rgb in [
        [255u8, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [255; 3],
        [128; 3],
        [0; 3],
    ] {
        // SAFETY: the view belongs to `src` and everything outlives the calls.
        unsafe {
            let mut v = None;
            d.device.CreateRenderTargetView(&src, None, Some(&mut v)).unwrap();
            let [r, g, b] = rgb.map(|v| v as f32 / 255.0);
            d.ctx.ClearRenderTargetView(&v.unwrap(), &[r, g, b, 1.0]);
        }
        c.convert((&src, 0), whole, (&out, 0), whole).unwrap();
        let card = d
            .read_back(&out, 0, &staging, |b, pitch| {
                let (y, uv) = (pitch * 100 + 100, pitch * (h as usize + 50) + 100);
                [b[y], b[uv], b[uv + 1]]
            })
            .unwrap();
        let mut o = vec![];
        let px = [rgb[2], rgb[1], rgb[0], 255].repeat(4);
        assert!(bgra_to_nv12(
            &px,
            8,
            (2, 2),
            (2, 2),
            PxRect::new(0, 0, 2, 2),
            &mut o
        ));
        let want = [o[0], o[4], o[5]];
        println!("{rgb:?}: card {card:?}, reference {want:?}");
        assert!(card.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 3));
    }
}

/// Textures straight into the encoder of the card, the way the screen is recorded.
#[test]
fn encoder_of_the_card() {
    let _d = doing("trying the encoder");
    let d = D3d::new(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cfg = WriterConfig {
        path: dir.path().join("a.mp4"),
        width: 1280,
        height: 720,
        fps: 60,
        bitrate: 8_000_000,
        codec: VideoCodec::H264,
        audio: false,
        fragmented: true,
        live: true,
    };
    let w = Mp4Writer::create(&cfg, Some(&d)).unwrap();
    println!("{:?} -> {:?} {}", d.adapter(), w.mode(), w.name());
    if w.pool().is_none() {
        eprintln!("skipped: this machine records through memory");
    }
    // Nothing was written, so finishing may fail; it must not hang.
    let _ = w.finish(HNS, Duration::from_secs(5));
    assert!(Decoder::open_memory(Path::new("does not exist.mp4")).is_err());
}
