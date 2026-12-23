//! The ffmpeg backend against real files, judged by ffprobe and by decoding what was written.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use takeo_core::time::{frame_to_us, Us, MS, SEC};
use takeo_media::audio;
use takeo_media::*;

static GO: AtomicBool = AtomicBool::new(false);

/// The CI machines without ffmpeg only skip these.
fn ready() -> bool {
    if !ffmpeg::available() {
        eprintln!("ffmpeg not installed: skipped");
        return false;
    }
    true
}
fn run(args: &[&str], out: &Path) {
    let r = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(args)
        .arg(out)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
}
fn ffprobe(args: &[&str], file: &Path) -> String {
    let r = Command::new("ffprobe")
        .args(["-v", "error"])
        .args(args)
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8_lossy(&r.stdout).trim().to_string()
}
/// A frame whose number can be read back after compression: 12 blocks, black or white.
fn numbered(n: u32, w: u32, h: u32, pts: Us) -> Nv12Frame {
    let bw = w as usize / 12;
    let y = (0..(w * h) as usize)
        .map(|i| {
            let bit = (i % w as usize / bw).min(11);
            if n >> bit & 1 == 1 {
                225
            } else {
                30
            }
        })
        .collect();
    Nv12Frame {
        width: w,
        height: h,
        pts,
        y,
        y_stride: w,
        uv: vec![128; (w * h / 2) as usize],
        uv_stride: w,
        color: ColorSpace::default(),
    }
}
fn number(f: &Nv12Frame) -> u32 {
    let (w, h) = (f.width as usize, f.height as usize);
    let bw = w / 12;
    (0..12)
        .map(|b| ((f.y[h / 2 * f.y_stride as usize + b * bw + bw / 2] > 128) as u32) << b)
        .sum()
}
fn config(path: PathBuf, w: u32, h: u32, fps: u32, audio: bool) -> EncoderConfig {
    EncoderConfig {
        path,
        width: w,
        height: h,
        fps,
        codec: VideoCodec::H264,
        bitrate: 2_000_000,
        audio,
    }
}
fn all(d: &mut dyn VideoDecoder) -> Vec<Arc<Nv12Frame>> {
    std::iter::from_fn(|| d.next_frame().unwrap()).collect()
}
fn files(d: &Path) -> usize {
    std::fs::read_dir(d).unwrap().count()
}

/// A white flash and a beep at the same instants must come back at the same instants.
#[test]
fn sound_and_picture_stay_together() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a b'ç.mp4");
    // Replacing a file must work, and only when the new one is complete.
    std::fs::write(&p, b"old").unwrap();
    let (w, h, fps, secs) = (320, 180, 30u32, 8);
    let mut e = create_encoder(&config(p.clone(), w, h, fps, true)).unwrap();
    println!("{}", e.name());
    let flash = |t: f64| t.fract() < 0.1 && t >= 0.5;
    for s in 0..secs {
        for i in 0..fps {
            let n = s * fps + i;
            let pts = frame_to_us(n as u64, fps);
            let mut f = numbered(0, w, h, pts);
            f.y.fill(if flash(n as f64 / fps as f64) { 235 } else { 16 });
            e.push_video(&f).unwrap();
        }
        let pcm: Vec<f32> = (0..48_000)
            .flat_map(|i| {
                let t = s as f64 + i as f64 / 48_000.0;
                [if flash(t) {
                    (t * 6283.2).sin() as f32 * 0.5
                } else {
                    0.0
                }; 2]
            })
            .collect();
        e.push_audio(&pcm).unwrap();
    }
    assert_eq!(std::fs::read(&p).unwrap(), b"old");
    e.finish().unwrap();
    assert_eq!(files(dir.path()), 1);

    let i = probe(&p).unwrap();
    assert_eq!((i.width, i.height, i.has_audio), (w, h, true));
    assert!(
        (i.fps - 30.0).abs() < 0.01 && (i.duration - 8 * SEC).abs() < 2 * MS,
        "{i:?}"
    );
    let tags = ffprobe(
        &[
            "-select_streams",
            "v",
            "-show_entries",
            "stream=codec_name,color_range,color_space,color_transfer,color_primaries,nb_frames",
            "-of",
            "csv=p=0",
        ],
        &p,
    );
    assert_eq!(tags, "h264,tv,bt709,bt709,bt709,240");
    // The index comes before the data: the file starts playing before it is downloaded.
    let bytes = std::fs::read(&p).unwrap();
    let find = |k: &[u8]| bytes.windows(4).position(|w| w == k).unwrap();
    assert!(find(b"moov") < find(b"mdat"));

    let mut d = open_video(&p, DecodeOptions::default()).unwrap();
    let frames = all(&mut *d);
    assert_eq!(frames.len(), 240);
    let ons: Vec<Us> = frames
        .windows(2)
        .filter(|w| w[0].y[0] < 100 && w[1].y[0] > 150)
        .map(|w| w[1].pts)
        .collect();
    assert_eq!(ons, (1..8).map(|s| s * SEC).collect::<Vec<_>>());
    // By every path that sound can take.
    let whole = decode_audio(&p).unwrap();
    let mut src = audio::open(&p, None, &GO).unwrap();
    let mut streamed = vec![0f32; whole.len()];
    src.read(0, &mut streamed).unwrap();
    for pcm in [whole, streamed] {
        assert!((pcm.len() as i64 / 2 - 8 * 48_000).abs() < 1100, "{}", pcm.len());
        for on in &ons {
            let at = (*on * 48 / 1000) as usize;
            let first = (at - 4000..at + 4000).find(|i| pcm[i * 2].abs() > 0.1).unwrap();
            let off = (first as i64 - at as i64) as f64 / 48.0;
            assert!(off.abs() < 3.0, "{off} ms");
        }
    }
}

/// The pure Rust reader must agree with ffmpeg about when an MP4's sound starts, encoder delay included.
#[test]
fn compressed_audio_starts_on_time_without_ffmpeg() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("in.wav");
    let x: Vec<f32> = (0..48_000 * 3)
        .flat_map(|i| {
            let t = i as f32 / 48_000.0;
            [if (1.0..1.5).contains(&t) {
                (t * 6283.2).sin() * 0.5
            } else {
                0.0
            }; 2]
        })
        .collect();
    audio::write_wav(&wav, &x).unwrap();
    for (name, codec) in [
        ("a.m4a", "aac"),
        ("a.mp3", "libmp3lame"),
        ("a.flac", "flac"),
        ("a.ogg", "libvorbis"),
        ("a.mkv", "flac"),
    ] {
        let p = dir.path().join(name);
        run(&["-i", wav.to_str().unwrap(), "-c:a", codec], &p);
        let mut got = vec![];
        audio::decode_symphonia(&p, &GO, &mut |s| {
            got.extend_from_slice(s);
            Ok(())
        })
        .unwrap();
        let on = got.chunks(2).position(|f| f[0].abs() > 0.1).unwrap() as f32 / 48.0;
        assert!((on - 1000.0).abs() < 4.0, "{name}: {on} ms");
        assert!(
            (got.len() as f32 / 96.0 - 3000.0).abs() < 60.0,
            "{name}: {}",
            got.len()
        );
        // And through the front door.
        let s = audio::open(&p, None, &GO).unwrap();
        assert!(
            (s.frames() as f32 / 48.0 - 3000.0).abs() < 60.0,
            "{name}: {}",
            s.frames()
        );
        assert!((probe(&p).unwrap().duration - 3 * SEC).abs() < 60 * MS, "{name}");
    }
}

/// Screen recordings have as many frames as the screen had changes.
fn variable(dir: &Path) -> (PathBuf, Vec<Us>) {
    // Bursts at 60 fps, still stretches of up to seven seconds, and a start that is not zero.
    let mut pts: Vec<Us> = vec![0];
    let mut t = 0;
    for (n, step) in [
        (40, 16_667),
        (1, 7 * SEC),
        (30, 33_333),
        (3, 2_300_000),
        (90, 16_667),
        (1, 4 * SEC),
    ] {
        for _ in 0..n {
            t += step;
            pts.push(t);
        }
    }
    let cfr = dir.join("cfr.mp4");
    let mut e = create_encoder(&config(cfr.clone(), 240, 136, 60, false)).unwrap();
    for i in 0..pts.len() {
        e.push_video(&numbered(i as u32, 240, 136, frame_to_us(i as u64, 60)))
            .unwrap();
    }
    e.finish().unwrap();
    // Same frames, with the times rewritten.
    let list: String = pts
        .iter()
        .enumerate()
        .map(|(i, t)| format!("eq(N,{i})*{t}+"))
        .collect();
    let script = dir.join("times.txt");
    std::fs::write(&script, format!("settb=1/1000000,setpts='{}0'", list)).unwrap();
    let out = dir.join("vfr.mp4");
    run(
        &[
            "-i",
            cfr.to_str().unwrap(),
            "-filter_script:v",
            script.to_str().unwrap(),
            "-fps_mode",
            "passthrough",
            "-enc_time_base",
            "1/1000000",
            "-video_track_timescale",
            "90000",
            "-g",
            "50",
            "-bf",
            "3",
        ],
        &out,
    );
    (out, pts)
}
#[test]
fn variable_frame_rate_keeps_every_timestamp() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (p, pts) = variable(dir.path());
    let mut d = open_video(&p, DecodeOptions::default()).unwrap();
    let got = all(&mut *d);
    assert_eq!(got.len(), pts.len());
    for (i, (f, t)) in got.iter().zip(&pts).enumerate() {
        assert_eq!(number(f), i as u32);
        assert!((f.pts - t).abs() <= 20, "frame {i}: {} instead of {t}", f.pts);
    }
    assert!(d.next_frame().unwrap().is_none());
    // Exactly as the file has them: its clock is coarser than a microsecond.
    let pts: Vec<Us> = got.iter().map(|f| f.pts).collect();

    // Any order: far, back, one frame ahead, inside a still stretch, past the end.
    let end = *pts.last().unwrap();
    let mut x = 77u64;
    let mut times: Vec<Us> = (0..14)
        .map(|_| {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (x >> 16) as i64 % (end + SEC)
        })
        .collect();
    times.extend([
        0,
        300 * MS,
        7 * SEC,
        7 * SEC,
        7_100 * MS,
        -SEC,
        end + 100 * SEC,
        SEC,
    ]);
    for t in times {
        d.seek(t).unwrap();
        let want = pts.iter().rposition(|p| *p <= t).unwrap_or(0);
        let f = d.next_frame().unwrap().unwrap();
        assert_eq!(number(&f), want as u32, "seek to {t}");
        // It goes on from there.
        let next = d.next_frame().unwrap().map(|f| number(&f));
        assert_eq!(
            next,
            (want + 1 < pts.len()).then_some(want as u32 + 1),
            "after {t}"
        );
    }
}
#[test]
fn timestamps_stay_exact_in_long_files() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("long.mp4");
    // Two hours in few frames, at a rate that is not a whole number.
    run(
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=gray:s=64x64:r=24000/1001:d=7200",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "240",
        ],
        &p,
    );
    let mut d = open_video(&p, DecodeOptions::default()).unwrap();
    for n in [150_000i64, 100_001] {
        let want = (n as f64 * 1001.0 / 24000.0 * 1e6).round() as Us;
        d.seek(want + 10 * MS).unwrap();
        let f = d.next_frame().unwrap().unwrap();
        assert!((f.pts - want).abs() < 2, "{} {want}", f.pts);
    }
}
#[test]
fn colours_survive_the_round_trip() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("c.mp4");
    let colors: [[u8; 3]; 8] = [
        [255, 90, 54],
        [27, 31, 75],
        [91, 63, 214],
        [255, 255, 255],
        [0, 0, 0],
        [33, 181, 115],
        [255, 195, 107],
        [128, 128, 128],
    ];
    let (w, h) = (640u32, 160u32);
    let px: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let c = colors[(i % w / 80) as usize];
            [c[0], c[1], c[2], 255]
        })
        .collect();
    let mut e = create_encoder(&config(p.clone(), w, h, 30, false)).unwrap();
    for i in 0..30 {
        e.push_video(&convert::rgba_to_nv12(&px, w, h, frame_to_us(i, 30)).unwrap())
            .unwrap();
    }
    e.finish().unwrap();
    let see = |p: &Path, tolerance: i32| {
        let mut d = open_video(p, DecodeOptions::default()).unwrap();
        d.seek(500 * MS).unwrap();
        let f = d.next_frame().unwrap().unwrap();
        let back = convert::nv12_to_rgba(&f).unwrap();
        for (i, c) in colors.iter().enumerate() {
            let at = (80 * w as usize + i * 80 + 40) * 4;
            for k in 0..3 {
                let off = back[at + k] as i32 - c[k] as i32;
                assert!(
                    off.abs() <= tolerance,
                    "{p:?} colour {i}: {:?} instead of {c:?}",
                    &back[at..at + 3]
                );
            }
        }
        f.color
    };
    assert_eq!(see(&p, 3), ColorSpace::default());
    // The other kinds of file that people import: matrix and range must be reported, or respected.
    let input = p.to_str().unwrap();
    let full = dir.path().join("full.mp4");
    run(
        &[
            "-i",
            input,
            "-vf",
            "scale=in_range=tv:out_range=pc:out_color_matrix=smpte170m",
            "-color_range",
            "pc",
            "-colorspace",
            "smpte170m",
            "-c:v",
            "libx264",
        ],
        &full,
    );
    assert_eq!(
        see(&full, 4),
        ColorSpace {
            matrix: Matrix::Bt601,
            full_range: true
        }
    );
    let rgb = dir.path().join("rgb.mkv");
    run(
        &[
            "-i",
            input,
            "-vf",
            "scale=in_color_matrix=bt709:in_range=tv,format=gbrp",
            "-c:v",
            "ffv1",
        ],
        &rgb,
    );
    assert_eq!(see(&rgb, 4), ColorSpace::default());
    let ten = dir.path().join("ten.mkv");
    run(
        &[
            "-i",
            input,
            "-c:v",
            "ffv1",
            "-pix_fmt",
            "yuv420p10le",
            "-colorspace",
            "bt709",
            "-color_range",
            "tv",
        ],
        &ten,
    );
    assert_eq!(see(&ten, 4), ColorSpace::default());
}
#[test]
fn small_rotated_odd_and_shifted_files() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base.mp4");
    run(
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=640x360:r=25:d=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ],
        &base,
    );
    let mut d = open_video(&base, DecodeOptions { max_size: Some(200) }).unwrap();
    assert_eq!((d.info().width, d.info().height), (640, 360));
    let f = d.next_frame().unwrap().unwrap();
    assert_eq!(
        (f.width, f.height, f.y.len(), f.uv.len()),
        (200, 112, 200 * 112, 200 * 56)
    );

    // A phone video: stored lying down, with a note to turn it.
    let turned = dir.path().join("turned.mp4");
    run(
        &[
            "-display_rotation",
            "90",
            "-i",
            base.to_str().unwrap(),
            "-c",
            "copy",
        ],
        &turned,
    );
    let mut d = open_video(&turned, DecodeOptions::default()).unwrap();
    assert_eq!((d.info().width, d.info().height), (360, 640));
    let f = d.next_frame().unwrap().unwrap();
    assert_eq!((f.width, f.height), (360, 640));

    let odd = dir.path().join("odd.mkv");
    run(
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=321x181:r=25:d=1,format=yuv444p",
            "-c:v",
            "libx264",
        ],
        &odd,
    );
    let mut d = open_video(&odd, DecodeOptions::default()).unwrap();
    assert_eq!((d.info().width, d.info().height), (320, 180));
    assert_eq!(all(&mut *d).len(), 25);

    // Broadcast files start at an arbitrary time.
    let ts = dir.path().join("a.ts");
    run(
        &[
            "-i",
            base.to_str().unwrap(),
            "-c",
            "copy",
            "-output_ts_offset",
            "500",
            "-bsf:v",
            "h264_mp4toannexb",
        ],
        &ts,
    );
    let mut d = open_video(&ts, DecodeOptions::default()).unwrap();
    assert_eq!(d.next_frame().unwrap().unwrap().pts, 0);
    d.seek(1_010 * MS).unwrap();
    assert_eq!(d.next_frame().unwrap().unwrap().pts, SEC);
}
#[test]
fn frames_with_padding_gaps_and_wrong_shapes() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    let mut e = create_encoder(&config(p.clone(), 240, 136, 30, false)).unwrap();
    // As hardware gives them: rows longer than the picture.
    let padded = |n: u32, pts: Us| {
        let mut f = numbered(n, 240, 136, pts);
        f.y = f.y.chunks(240).flat_map(|r| [r, &[77; 16]].concat()).collect();
        f.uv = f.uv.chunks(240).flat_map(|r| [r, &[1; 80]].concat()).collect();
        (f.y_stride, f.uv_stride) = (256, 320);
        f
    };
    e.push_video(&padded(1, 0)).unwrap();
    e.push_video(&padded(2, 5 * SEC / 30)).unwrap();
    e.push_video(&padded(3, 5 * SEC / 30)).unwrap();
    assert!(e.push_video(&numbered(1, 120, 136, SEC)).is_err());
    let mut cut = padded(4, SEC);
    cut.uv.truncate(100);
    assert!(e.push_video(&cut).is_err());
    let mut full = padded(4, SEC);
    full.color.full_range = true;
    assert!(e.push_video(&full).is_err());
    assert!(e.push_audio(&[0.0; 2]).is_err());
    assert!(e.push_video(&padded(4, i64::MAX / 2)).is_err());
    e.push_video(&padded(5, 6 * SEC / 30)).unwrap();
    e.finish().unwrap();
    let mut d = open_video(&p, DecodeOptions::default()).unwrap();
    let got: Vec<u32> = all(&mut *d).iter().map(|f| number(f)).collect();
    assert_eq!(got, [1, 1, 1, 1, 1, 2, 5]);
}
#[test]
fn giving_up_leaves_nothing_behind() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path().join("a.mp4"), 1280, 720, 30, true);
    let mut e = create_encoder(&cfg).unwrap();
    for i in 0..20 {
        e.push_video(&numbered(i, 1280, 720, frame_to_us(i as u64, 30)))
            .unwrap();
    }
    e.push_audio(&vec![0.1; 96_000]).unwrap();
    assert!(files(dir.path()) > 0);
    let t = std::time::Instant::now();
    drop(e);
    assert!(t.elapsed().as_secs_f32() < 2.0);
    assert_eq!(files(dir.path()), 0);
    // Nothing recorded is an error, not an empty video.
    assert!(create_encoder(&cfg).unwrap().finish().is_err());
    assert_eq!(files(dir.path()), 0);
    // The folder disappears in the middle: an error that says something, never a hang.
    let gone = dir.path().join("sub");
    std::fs::create_dir(&gone).unwrap();
    let mut e = create_encoder(&config(gone.join("a.mp4"), 1280, 720, 30, true)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    std::fs::remove_dir_all(&gone).unwrap();
    let r = (0..40)
        .try_for_each(|i| e.push_video(&numbered(i, 1280, 720, frame_to_us(i as u64, 30))))
        .and_then(|_| e.finish());
    let text = r.unwrap_err().to_string();
    assert!(text.len() > 20, "{text}");
}
#[test]
fn hostile_files_are_errors() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    let good = dir.path().join("good.mp4");
    run(
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=25:d=2",
            "-c:v",
            "libx264",
            "-movflags",
            "+faststart",
        ],
        &good,
    );
    let bytes = std::fs::read(&good).unwrap();
    for b in [&b""[..], b"not a video at all", &bytes[..200]] {
        std::fs::write(&p, b).unwrap();
        assert!(probe(&p).is_err());
        assert!(open_video(&p, DecodeOptions::default()).is_err());
        assert!(decode_audio(&p).is_err());
    }
    // Cut in half: what is there plays, then it ends.
    std::fs::write(&p, &bytes[..bytes.len() / 2]).unwrap();
    if let Ok(mut d) = open_video(&p, DecodeOptions::default()) {
        assert!(!all(&mut *d).is_empty());
        d.seek(1_900 * MS).unwrap();
        d.next_frame().unwrap();
    }
    // A video without sound, a sound without video.
    assert!(matches!(decode_audio(&good), Err(MediaError::Unsupported(_))));
    assert!(audio::open(&good, None, &GO).is_err());
    let wav = dir.path().join("a.wav");
    audio::write_wav(&wav, &vec![0.0; 96_000]).unwrap();
    assert!(matches!(
        open_video(&wav, DecodeOptions::default()),
        Err(MediaError::Unsupported(_))
    ));
    assert_eq!(probe(&wav).unwrap().duration, SEC);
}
/// Dropping a decoder in the middle, or abandoning it, must not wait for the rest of the file.
#[test]
fn decoders_stop_at_once() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    run(
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=1280x720:r=30:d=20",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
        ],
        &p,
    );
    for n in 0..4 {
        let mut d = open_video(&p, DecodeOptions::default()).unwrap();
        for _ in 0..n * 3 {
            d.next_frame().unwrap();
        }
        let t = std::time::Instant::now();
        drop(d);
        assert!(t.elapsed().as_millis() < 500);
    }
    let stop = AtomicBool::new(true);
    assert!(matches!(audio::open(&p, None, &stop), Err(MediaError::Cancelled)));
}
/// The take of the "try it" button, small so that it is quick.
#[test]
fn the_demonstration_take_is_a_valid_recording() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let o = synth::DemoOptions {
        width: 640,
        height: 360,
        fps: 15,
    };
    let mut last = 0.0;
    let take = synth::demo_take_with(dir.path(), o, &mut |p| last = p, &GO).unwrap();
    assert_eq!(last, 1.0);
    let i = probe(&dir.path().join(&take.screen.path)).unwrap();
    assert_eq!((i.width, i.height), (640, 360));
    assert!((i.duration - take.duration).abs() < 70 * MS);
    for m in [&take.mic, &take.system] {
        let i = probe(&dir.path().join(&m.as_ref().unwrap().path)).unwrap();
        assert_eq!(i.duration, take.duration);
    }
    let t = std::fs::read(dir.path().join(take.telemetry.as_ref().unwrap())).unwrap();
    let t: takeo_core::telemetry::Telemetry = serde_json::from_slice(&t).unwrap();
    assert_eq!(t.clicks.len(), 5);
    // And it goes through the mixer like any other.
    let mut p = takeo_core::model::Project::from_take("demo", take);
    p.cursor.click_sound = 0.5;
    let map = takeo_core::timeline::TimelineMap::new(&p);
    let mut m = mixer::Mixer::new(
        &mixer::AudioPool::default(),
        &p,
        &map,
        &|s| dir.path().join(s),
        &GO,
    )
    .unwrap();
    assert!(m.warnings().is_empty());
    let l = m.prepare(&mut |_| {}, &GO).unwrap();
    assert!(l.lufs.unwrap() > -45.0, "{l:?}");
    let stop = AtomicBool::new(true);
    assert!(matches!(
        synth::demo_take_with(dir.path(), o, &mut |_| {}, &stop),
        Err(MediaError::Cancelled)
    ));
}

#[cfg(target_os = "linux")]
fn memory_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let l = s.lines().find(|l| l.starts_with("VmHWM")).unwrap();
    l.split_whitespace().nth(1).unwrap().parse::<f64>().unwrap() / 1024.0
}
/// A minute and a half of video and three hours of sound, with the memory of a few frames. In its own process: the peak
/// belongs to the whole process, and the other tests run at the same time.
#[cfg(target_os = "linux")]
#[test]
fn long_files_do_not_fill_the_memory() {
    if !ready() {
        return;
    }
    if std::env::var_os("TAKEO_MEMORY_TEST").is_none() {
        let r = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "long_files_do_not_fill_the_memory", "--nocapture"])
            .env("TAKEO_MEMORY_TEST", "1")
            .output()
            .unwrap();
        println!("{}", String::from_utf8_lossy(&r.stdout));
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.mp4");
    let (w, h, n) = (480, 270, 2700u32);
    let sound = vec![0.1f32; 3200];
    let before = memory_mb();
    let mut e = create_encoder(&config(p.clone(), w, h, 30, true)).unwrap();
    for i in 0..n {
        e.push_video(&numbered(i % 4096, w, h, frame_to_us(i as u64, 30)))
            .unwrap();
        e.push_audio(&sound).unwrap();
    }
    e.finish().unwrap();
    let mut d = open_video(&p, DecodeOptions::default()).unwrap();
    let mut seen = 0;
    while d.next_frame().unwrap().is_some() {
        seen += 1;
    }
    assert_eq!(seen, n);
    // The file is mostly a hole on the disk.
    let wav = dir.path().join("long.wav");
    audio::write_wav(&wav, &[0.0; 96]).unwrap();
    let hours = 3 * 3600 * 48_000u64;
    let f = std::fs::OpenOptions::new().write(true).open(&wav).unwrap();
    f.set_len(44 + hours * 4).unwrap();
    // The header still says a few samples, as after a crash.
    std::os::unix::fs::FileExt::write_all_at(&f, &u32::MAX.to_le_bytes(), 40).unwrap();
    let mut s = audio::open(&wav, None, &GO).unwrap();
    assert_eq!(s.frames(), hours);
    let mut out = vec![1.0f32; 9600];
    s.read(hours as i64 - 4800, &mut out).unwrap();
    assert!(out.iter().all(|v| *v == 0.0));
    let grew = memory_mb() - before;
    println!("grew {grew:.0} MB");
    // Half a gigabyte went through.
    assert!(grew < 40.0, "{grew} MB");
}

#[test]
fn hevc_plays_everywhere() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path().join("a.mp4"), 640, 360, 30, false);
    cfg.codec = VideoCodec::Hevc;
    let mut e = match create_encoder(&cfg) {
        Ok(e) => e,
        // Many builds of ffmpeg have no HEVC encoder that opens; it must say so before the export starts.
        Err(MediaError::Unsupported(_)) => return,
        Err(e) => panic!("{e}"),
    };
    for i in 0..45 {
        e.push_video(&numbered(i, 640, 360, frame_to_us(i as u64, 30)))
            .unwrap();
    }
    e.finish().unwrap();
    // QuickTime does not open the other tag, `hev1`.
    let tag = ffprobe(
        &[
            "-show_entries",
            "stream=codec_name,codec_tag_string",
            "-of",
            "csv=p=0",
        ],
        &cfg.path,
    );
    assert_eq!(tag, "hevc,hvc1");
    let mut d = open_video(&cfg.path, DecodeOptions::default()).unwrap();
    assert!(all(&mut *d).iter().map(|f| number(f)).eq(0..45));
}
#[test]
fn decoding_sound_stops_when_asked() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.m4a");
    run(&["-f", "lavfi", "-i", "sine=r=48000:d=600", "-c:a", "aac"], &p);
    let stop = AtomicBool::new(false);
    let mut blocks = 0;
    for method in [ffmpeg::decode_audio_to, audio::decode_symphonia] {
        stop.store(false, std::sync::atomic::Ordering::Relaxed);
        let before = blocks;
        let r = method(&p, &stop, &mut |_| {
            blocks += 1;
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        });
        assert!(matches!(r, Err(MediaError::Cancelled)), "{r:?}");
        assert!(blocks - before <= 2, "{blocks}");
    }
}
