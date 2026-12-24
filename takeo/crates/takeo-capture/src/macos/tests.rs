//! The whole path from a sample to the files, fed by hand: what a real stream would deliver, on machines without
//! a camera and without permission to see the screen.

use super::*;
use objc2_core_audio_types::*;
use objc2_core_foundation::{CFRetained, CGPoint, CGSize};
use objc2_core_media::*;
use objc2_core_video::*;
use parking_lot::Mutex;
use std::f32::consts::TAU;
use std::ptr::{null, null_mut, NonNull};
use takeo_media::apple::{cm, hold, new_buffer, new_pool, NS};
use takeo_media::{open_video, probe, DecodeOptions};

const W: u32 = 640;
const H: u32 = 360;

fn flat(w: u32, h: u32, luma: u8) -> CFRetained<CVPixelBuffer> {
    let b = new_buffer(&new_pool(w, h).unwrap()).unwrap();
    // SAFETY: the planes are written only while locked, inside the sizes the buffer itself reports.
    unsafe {
        assert_eq!(CVPixelBufferLockBaseAddress(&b, CVPixelBufferLockFlags(0)), 0);
        for (plane, v) in [(0, luma), (1, 128)] {
            let p = CVPixelBufferGetBaseAddressOfPlane(&b, plane).cast::<u8>();
            let n = CVPixelBufferGetBytesPerRowOfPlane(&b, plane) * CVPixelBufferGetHeightOfPlane(&b, plane);
            assert!(!p.is_null());
            p.write_bytes(v, n);
        }
        assert_eq!(CVPixelBufferUnlockBaseAddress(&b, CVPixelBufferLockFlags(0)), 0);
    }
    b
}

fn config(dir: &std::path::Path) -> RecordConfig {
    RecordConfig {
        source: Source::Display(0),
        fps: 30,
        camera: Some("camera".into()),
        mic: Some("mic".into()),
        system_audio: true,
        mind_system: true,
        dir: dir.into(),
        prefix: "take-1".into(),
        view: None,
    }
}
/// A session with every part but the devices.
fn session(cfg: RecordConfig) -> (Session, Arc<Sink>) {
    let shared = Session::shared(&cfg, Rect::new(100.0, 50.0, 320.0, 180.0), 2.0);
    let files = Files::new(&cfg);
    let writer = LiveWriter::create(VideoSpec {
        path: files.screen.clone(),
        width: W,
        height: H,
        fps: cfg.fps,
        codec: VideoCodec::H264,
        bitrate: 4_000_000,
        tags: Tags::Bt709,
    })
    .unwrap();
    let sink = Arc::new(Sink::new(&shared, writer, files.camera.clone()));
    let extras = Arc::new(Extras {
        shared: shared.clone(),
        sink: sink.clone(),
        view: CameraView::default(),
        mic: Slot::default(),
        camera: Slot::default(),
        sound: Slot::default(),
    });
    let mac = Mac {
        sink: sink.clone(),
        size: (W, H),
        files: (files.screen, files.camera),
        extras: extras.clone(),
        streams: None,
        input: None,
        ticker: Some(Ticker::start(sink.clone(), None).unwrap()),
        _awake: Awake::new(),
        done: false,
    };
    (Session::new(cfg, shared, Box::new(mac), extras), sink)
}
/// Sends `n` frames in real time, 30 a second.
fn play(sink: &Sink, track: Track, luma: u8, n: u32) {
    let b = if track == Track::Camera {
        flat(320, 240, luma)
    } else {
        flat(W, H, luma)
    };
    for _ in 0..n {
        sink.video(track, &b, host_now_ns());
        std::thread::sleep(Duration::from_millis(33));
    }
}
fn luma_at(path: &std::path::Path, t: Us) -> i32 {
    let mut d = open_video(path, DecodeOptions::default()).unwrap();
    d.seek(t).unwrap();
    let f = d.next_frame().unwrap().unwrap();
    f.y[(f.y_stride * f.height / 2 + f.width / 2) as usize] as i32
}

#[test]
fn a_recording_with_a_pause_and_a_still_screen() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let (mut s, sink) = session(cfg.clone());
    // The camera wakes up first: those frames are not part of the take.
    play(&sink, Track::Camera, 200, 3);
    assert_eq!(sink.camera(), Some(true));
    play(&sink, Track::Screen, 60, 10);
    // Measured and not assumed: opening the encoder takes a second on a virtual machine.
    let camera_from = s.status().elapsed;
    play(&sink, Track::Camera, 180, 5);
    let camera_until = s.status().elapsed;
    // Nothing moves for 1.5 s. The ticker must write a picture by itself.
    std::thread::sleep(Duration::from_millis(1500));
    s.pause().unwrap();
    let paused = s.status().elapsed;
    play(&sink, Track::Screen, 140, 10); // changes during the pause...
    assert_eq!(s.status().elapsed, paused);
    s.resume().unwrap(); // ...and is still afterwards
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(s.status().failure, None);
    assert_eq!(s.status().warnings, Vec::<String>::new());
    let take = Box::new(s).stop().unwrap();
    // The camera sent nothing more: the pictures of the ticker are not its own.
    let gone = take.camera_gaps.last().unwrap();
    assert!(
        gone.end == take.duration && (camera_from..=camera_until).contains(&gone.start),
        "{gone:?} {camera_from} {camera_until}"
    );

    let screen = dir.path().join(&take.screen.path);
    let i = probe(&screen).unwrap();
    assert_eq!((i.width, i.height, i.has_audio), (W, H, false));
    assert!(
        (i.duration - take.duration).abs() < 50_000,
        "{} {}",
        i.duration,
        take.duration
    );
    assert!(
        (take.duration - paused - 600_000).abs() < 300_000,
        "{} {paused}",
        take.duration
    );
    assert!((luma_at(&screen, 0) - 60).abs() <= 3);
    assert!((luma_at(&screen, paused - 50_000) - 60).abs() <= 3);
    assert!(
        (luma_at(&screen, paused + 200_000) - 140).abs() <= 3,
        "the picture after the pause"
    );
    assert!((luma_at(&screen, take.duration - 1000) - 140).abs() <= 3);

    let camera = take.camera.unwrap();
    let i = probe(&dir.path().join(&camera.path)).unwrap();
    assert_eq!((i.width, i.height), (320, 240));
    assert!(camera_from >= 300_000, "{camera_from}");
    assert!(
        (camera.offset - camera_from).abs() < 50_000,
        "{} {camera_from}",
        camera.offset
    );
    assert!((camera.offset + i.duration - take.duration).abs() < 100_000);
    // Tracks that never got a sample leave no file behind.
    assert!(take.mic.is_none() && take.system.is_none());
    assert!(!dir.path().join("take-1-mic.wav").exists());
}

/// One picture a second, and late: what the ticker repeats is ahead of it in the file.
#[test]
fn a_slow_camera_is_not_one_without_its_cable() {
    let dir = tempfile::tempdir().unwrap();
    let (mut s, sink) = session(config(dir.path()));
    play(&sink, Track::Camera, 180, 1);
    play(&sink, Track::Screen, 60, 1);
    let picture = flat(320, 240, 180);
    let from = host_now_ns();
    for n in 0..5 {
        let at = from + n * 900_000_000;
        while host_now_ns() < at + 400_000_000 {
            std::thread::sleep(Duration::from_millis(5));
        }
        sink.video(Track::Camera, &picture, at);
    }
    let end = s.status().elapsed;
    s.pause().unwrap();
    let take = Box::new(s).stop().unwrap();
    let gone = &take.camera_gaps;
    assert!(gone.iter().all(|g| g.start > 3_500_000), "{gone:?} {end}");
}

#[test]
fn a_dead_source_ends_the_take_where_it_died() {
    let dir = tempfile::tempdir().unwrap();
    let (mut s, sink) = session(config(dir.path()));
    play(&sink, Track::Screen, 90, 20);
    sink.die("a janela gravada foi fechada");
    let end = s.status().elapsed;
    std::thread::sleep(Duration::from_millis(300));
    s.resume().unwrap(); // must not bring it back
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        s.status().failure.as_deref(),
        Some("a janela gravada foi fechada")
    );
    assert!(s.status().elapsed - end < 50_000);
    let take = Box::new(s).stop().unwrap();
    let i = probe(&dir.path().join(&take.screen.path)).unwrap();
    assert!((i.duration - end).abs() < 100_000 && take.camera.is_none());
}

struct Nothing;
impl Backend for Nothing {
    fn now_ns(&self) -> i64 {
        0
    }
    fn stop(&mut self, _: Us) -> Result<BackendFiles> {
        Ok(BackendFiles::default())
    }
}
#[test]
fn a_start_that_fails_leaves_no_files() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let files = Files::new(&cfg);
    let (mut s, sink) = session(cfg);
    play(&sink, Track::Camera, 100, 2);
    Ear::mic(&s.shared).feed.works("mic").unwrap();
    assert!(files.screen.exists() && files.sound[0].exists());
    // `run` gives up before there is a session: the backend is dropped without `stop`.
    let mac = std::mem::replace(&mut s.backend, Box::new(Nothing));
    drop(mac);
    files.remove();
    std::thread::sleep(Duration::from_millis(200));
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Bytes of one colour in the memory of a picture, plane by plane. Each repeats all along a row.
fn painted(format: u32, planes: &[&[u8]], (w, h): (usize, usize)) -> CFRetained<CVPixelBuffer> {
    let mut out = null_mut();
    // SAFETY: "Create" functions hand over one reference; the planes are written only while locked, inside the sizes
    // the buffer itself reports; the key and the value are constants of CoreVideo.
    unsafe {
        assert_eq!(
            CVPixelBufferCreate(None, w, h, format, None, NonNull::from(&mut out)),
            0
        );
        let b = CFRetained::from_raw(NonNull::new(out).unwrap());
        assert_eq!(CVPixelBufferLockBaseAddress(&b, CVPixelBufferLockFlags(0)), 0);
        assert_eq!(CVPixelBufferIsPlanar(&b), planes.len() > 1);
        for (i, bytes) in planes.iter().enumerate() {
            let (p, n) = if planes.len() > 1 {
                let rows = CVPixelBufferGetHeightOfPlane(&b, i);
                (
                    CVPixelBufferGetBaseAddressOfPlane(&b, i),
                    CVPixelBufferGetBytesPerRowOfPlane(&b, i) * rows,
                )
            } else {
                (
                    CVPixelBufferGetBaseAddress(&b),
                    CVPixelBufferGetBytesPerRow(&b) * h,
                )
            };
            assert!(!p.is_null());
            for k in 0..n {
                p.cast::<u8>().add(k).write(bytes[k % bytes.len()]);
            }
        }
        assert_eq!(CVPixelBufferUnlockBaseAddress(&b, CVPixelBufferLockFlags(0)), 0);
        b.set_attachment(
            kCVImageBufferYCbCrMatrixKey,
            kCVImageBufferYCbCrMatrix_ITU_R_601_4,
            CVAttachmentMode::ShouldPropagate,
        );
        b
    }
}
#[test]
fn a_camera_of_any_format_is_seen_in_its_colours() {
    // Red, as BT.601 writes it. The strides are multiples of four.
    for (format, planes) in [
        (
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            &[&[81][..], &[90, 240]][..],
        ),
        (
            kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
            &[&[76], &[85, 255]],
        ),
        (kCVPixelFormatType_422YpCbCr8, &[&[90, 81, 240, 81]]),
        (kCVPixelFormatType_422YpCbCr8_yuvs, &[&[81, 90, 81, 240]]),
        (kCVPixelFormatType_32BGRA, &[&[0, 0, 255, 0]]),
    ] {
        let (w, h, rgba) = view::small(hold(&painted(format, planes, (1280, 720)))).unwrap();
        assert_eq!((w, h), (640, 360));
        let red = |p: &[u8]| p[0] > 250 && p[1] < 5 && p[2] < 5 && p[3] == 255;
        assert!(rgba.chunks(4).all(red), "{format:#x}: {:?}", &rgba[..4]);
    }
    let unknown = painted(kCVPixelFormatType_422YpCbCr10, &[&[0; 4]], (48, 16));
    assert_eq!(view::small(hold(&unknown)), None);
}

#[test]
fn the_camera_is_seen_all_the_time_and_recorded_only_in_the_take() {
    let dir = tempfile::tempdir().unwrap();
    let (mut s, sink) = session(config(dir.path()));
    let seen = CameraView::default();
    let (viewer, pictures) = Viewer::start(seen.clone(), view::small).unwrap();
    let to = To {
        sink: Some(sink.clone()),
        view: Some(pictures),
        ear: None,
    };
    // Sends pictures of one brightness until that is what the person sees.
    let look = |luma: u8| {
        let b = flat(320, 240, luma);
        let grey = ((luma as f32 - 16.0) * 255.0 / 219.0).round() as u8;
        assert!(until(5, || {
            to.picture(&b, host_now_ns());
            std::thread::sleep(Duration::from_millis(30));
            seen.latest()
                .is_some_and(|p| (p.width, p.height) == (320, 240) && p.rgba[0].abs_diff(grey) <= 1)
        }));
    };
    look(200); // before the start
    play(&sink, Track::Screen, 60, 3);
    look(120);
    s.pause().unwrap();
    look(40);
    s.resume().unwrap();
    look(120);
    std::thread::sleep(Duration::from_millis(100));
    let take = Box::new(s).stop().unwrap();
    let camera = dir.path().join(take.camera.unwrap().path);
    let before = std::fs::read(&camera).unwrap();
    let mut d = open_video(&camera, DecodeOptions::default()).unwrap();
    while let Some(f) = d.next_frame().unwrap() {
        assert!(f.y[0].abs_diff(120) <= 3, "{} at {}", f.y[0], f.pts);
    }
    // A driver that hung during the stop and wakes up now: the file is ready, and stays as it is.
    to.picture(&flat(320, 240, 200), host_now_ns());
    std::thread::sleep(Duration::from_millis(100));
    assert!(before == std::fs::read(&camera).unwrap());
    drop(viewer);
    assert!(
        seen.latest().is_some(),
        "the last picture is for whoever takes the camera next"
    );
}

#[test]
fn a_camera_turned_on_in_the_middle_begins_with_a_picture_of_then() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = RecordConfig {
        camera: None,
        ..config(dir.path())
    };
    let (s, sink) = session(cfg);
    play(&sink, Track::Screen, 60, 15);
    // The encoder opens with this one, which is old when it is ready.
    play(&sink, Track::Camera, 200, 1);
    let from = s.status().elapsed;
    play(&sink, Track::Camera, 120, 15);
    let take = Box::new(s).stop().unwrap();
    let camera = take.camera.unwrap();
    assert!((camera.offset - from).abs() < 200_000, "{} {from}", camera.offset);
    let file = dir.path().join(&camera.path);
    let length = probe(&file).unwrap().duration;
    assert!(
        (camera.offset + length - take.duration).abs() < 100_000,
        "{length}"
    );
    let mut d = open_video(&file, DecodeOptions::default()).unwrap();
    while let Some(f) = d.next_frame().unwrap() {
        assert!(f.y[0].abs_diff(120) <= 3, "{} at {}", f.y[0], f.pts);
    }
}

#[test]
fn a_camera_that_did_not_turn_on_leaves_nothing_and_can_be_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = RecordConfig {
        camera: None,
        ..config(dir.path())
    };
    let file = Files::new(&cfg).camera;
    let (s, sink) = session(cfg);
    play(&sink, Track::Screen, 60, 3);
    assert_eq!(sink.camera(), None);
    // Its first pictures come when nobody waits for it any more. The last one would be in the video until the end.
    play(&sink, Track::Camera, 200, 10);
    assert!(s.shared.health.camera_at.lock().is_some());
    sink.forget_camera();
    std::thread::sleep(Duration::from_millis(1300));
    assert!(sink.camera().is_none() && !file.exists());
    assert_eq!(*s.shared.health.camera_at.lock(), None);
    // Its file cannot be opened.
    std::fs::create_dir(&file).unwrap();
    play(&sink, Track::Camera, 200, 2);
    assert_eq!(sink.camera(), Some(false));
    sink.forget_camera();
    std::fs::remove_dir(&file).unwrap();
    // And now it can.
    let from = s.status().elapsed;
    play(&sink, Track::Camera, 120, 15);
    assert_eq!(sink.camera(), Some(true));
    let take = Box::new(s).stop().unwrap();
    assert!(take.camera.unwrap().offset > from);
    assert!((luma_at(&file, 0) - 120).abs() <= 3);
}

#[test]
fn a_device_that_is_not_there_is_an_error() {
    for kind in [Kind::Camera, Kind::Microphone] {
        let e = Keeper::start(kind, "nada", To::default()).err().unwrap();
        assert!(e.to_string().contains("não está conectado"), "{e}");
    }
    // Neither is it one in the middle of a recording, which goes on without it.
    let dir = tempfile::tempdir().unwrap();
    let (s, sink) = session(config(dir.path()));
    play(&sink, Track::Screen, 60, 3);
    for what in [Extra::Camera("nada".into()), Extra::Mic("nada".into())] {
        let e = s.devices.turn_on(what).err().unwrap();
        assert!(e.to_string().contains("não está conectado"), "{e}");
    }
    assert_eq!(s.status().parts, Parts::default());
    let take = Box::new(s).stop().unwrap();
    assert!(take.camera.is_none() && take.mic.is_none());
    assert!(!dir.path().join("take-1-mic.wav").exists());
}

/// What a device or ScreenCaptureKit would hand over.
fn sample(
    rate: f64,
    ch: u32,
    planar: bool,
    planes: &[Vec<u8>],
    frames: usize,
    at: i64,
) -> CFRetained<CMSampleBuffer> {
    let bytes = (planes[0].len() / frames) as u32;
    let bits = if planar { bytes * 8 } else { bytes * 8 / ch };
    let mut asbd = AudioStreamBasicDescription {
        mSampleRate: rate,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsPacked
            | if bits == 32 {
                kAudioFormatFlagIsFloat
            } else {
                kAudioFormatFlagIsSignedInteger
            }
            | if planar {
                kAudioFormatFlagIsNonInterleaved
            } else {
                0
            },
        mBytesPerPacket: bytes,
        mFramesPerPacket: 1,
        mBytesPerFrame: bytes,
        mChannelsPerFrame: ch,
        mBitsPerChannel: bits,
        mReserved: 0,
    };
    // A list of up to two buffers: the header takes 8 bytes and each entry 16.
    let mut list = [0u64; 5];
    let head = list.as_mut_ptr().cast::<AudioBufferList>();
    assert!(planes.len() <= 2);
    // SAFETY: the list has room for two entries, CoreMedia copies the planes, which outlive the call, and
    // "Create" functions hand over one reference.
    unsafe {
        (*head).mNumberBuffers = planes.len() as u32;
        let first = (&raw mut (*head).mBuffers).cast::<AudioBuffer>();
        for (i, p) in planes.iter().enumerate() {
            first.add(i).write(AudioBuffer {
                mNumberChannels: if planar { 1 } else { ch },
                mDataByteSize: p.len() as u32,
                mData: p.as_ptr().cast_mut().cast(),
            });
        }
        let mut fmt = null();
        let r = CMAudioFormatDescriptionCreate(
            None,
            NonNull::from(&mut asbd),
            0,
            null(),
            0,
            null(),
            None,
            NonNull::from(&mut fmt),
        );
        assert_eq!(r, 0);
        let fmt = CFRetained::from_raw(NonNull::new(fmt.cast_mut()).unwrap());
        let mut out = null_mut();
        let r = CMAudioSampleBufferCreateWithPacketDescriptions(
            None,
            None,
            false,
            None,
            null_mut(),
            &fmt,
            frames as isize,
            cm(at, NS as i32),
            null(),
            NonNull::from(&mut out),
        );
        assert_eq!(r, 0);
        let out = CFRetained::from_raw(NonNull::new(out).unwrap());
        let r = out.set_data_buffer_from_audio_buffer_list(None, None, 0, NonNull::new(head).unwrap());
        assert_eq!(r, 0);
        assert_eq!(out.set_data_ready(), 0);
        out
    }
}
fn wav(path: &std::path::Path) -> Vec<[i16; 2]> {
    let b = std::fs::read(path).unwrap();
    b[44..]
        .chunks_exact(4)
        .map(|c| [i16::from_le_bytes([c[0], c[1]]), i16::from_le_bytes([c[2], c[3]])])
        .collect()
}

#[test]
fn both_layouts_of_sound_reach_their_files() {
    let dir = tempfile::tempdir().unwrap();
    let (s, sink) = session(config(dir.path()));
    let (mic, system) = (Ear::mic(&s.shared), Ear::system(&s.shared));
    for ear in [&mic, &system] {
        ear.feed.works("device").unwrap();
    }
    let t0 = host_now_ns();
    sink.video(Track::Screen, &flat(W, H, 50), t0);
    let f32s =
        |f: &dyn Fn(usize) -> f32, n: usize| -> Vec<u8> { (0..n).flat_map(|i| f(i).to_ne_bytes()).collect() };
    let (mut last, mut loudest) = (t0, (0f32, 0f32));
    for c in 0..50usize {
        let at = t0 + c as i64 * NS / 50;
        // The system: one buffer per channel, 48 kHz.
        let tone = |i: usize| ((c * 960 + i) as f32 / 48_000.0 * 440.0 * TAU).sin() * 0.5;
        let planes = [f32s(&tone, 960), f32s(&|_| 0.25, 960)];
        system.hear(&sample(48_000.0, 2, true, &planes, 960, at), at);
        // A microphone that insists on 16-bit mono at 44.1 kHz.
        let mono: Vec<u8> = (0..882).flat_map(|_| 8192i16.to_ne_bytes()).collect();
        mic.hear(&sample(44_100.0, 1, false, &[mono], 882, at), at);
        last = at;
        let now = s.status();
        loudest = (loudest.0.max(now.mic_level), loudest.1.max(now.system_level));
    }
    while host_now_ns() < last + NS / 10 {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(s.status().warnings, Vec::<String>::new());
    assert!(loudest.0 > 0.2 && loudest.1 > 0.4, "{loudest:?}");
    let take = Box::new(s).stop().unwrap();
    let system = wav(&dir.path().join(take.system.unwrap().path));
    assert_eq!(system.len(), 48_000);
    for (i, f) in system.iter().enumerate() {
        let want = (i as f32 / 48_000.0 * 440.0 * TAU).sin() * 0.5 * 32_767.0;
        assert!(
            (f[0] as f32 - want).abs() < 2.0 && f[1] == 8192,
            "{i}: {f:?} {want}"
        );
    }
    let mic = wav(&dir.path().join(take.mic.unwrap().path));
    assert!((mic.len() as i64 - 48_000).abs() < 100, "{}", mic.len());
    assert!(mic.iter().all(|f| f[0] == f[1] && (f[0] - 8192).abs() <= 1));
}

#[test]
fn the_level_of_the_computer_follows_its_sound() {
    let peak = crate::common::Peak::default();
    let convert = Mutex::default();
    let level = || (peak.clone(), ()).level();
    let hear = |v: f32| {
        // Only one side plays, and what it plays goes down.
        let sound: Vec<u8> = (0..960)
            .flat_map(|i| (-v * (i % 2) as f32).to_ne_bytes())
            .collect();
        let s = sample(48_000.0, 2, true, &[vec![0; 960 * 4], sound], 960, host_now_ns());
        stream::measure(&s, &convert, &peak);
    };
    hear(0.0);
    assert_eq!(level(), 0.0);
    hear(0.8);
    assert!((0.2..=0.8).contains(&level()), "{}", level());
    std::thread::sleep(Duration::from_millis(300));
    assert!(level() < 0.05, "it falls also when nothing more comes");
}

#[test]
fn the_cursor_follows_a_window_that_moves_and_grows() {
    let dir = tempfile::tempdir().unwrap();
    let (s, sink) = session(config(dir.path()));
    sink.video(Track::Screen, &flat(W, H, 50), host_now_ns());
    let r = |x, y, width, height| CGRect {
        origin: CGPoint { x, y },
        size: CGSize { width, height },
    };
    let centre = |b: Rect| {
        sink.source_at(b);
        let c = takeo_core::geom::Vec2::new(b.x + b.w / 2.0, b.y + b.h / 2.0);
        sink.telemetry
            .push(host_now_ns(), crate::common::InputEvent::Move(c));
        std::thread::sleep(Duration::from_millis(120));
    };
    sink.content_rect(r(0.0, 0.0, 320.0, 180.0));
    centre(Rect::new(700.0, 400.0, 320.0, 180.0));
    // Twice as tall: ScreenCaptureKit draws it at half the size, against the left side.
    sink.content_rect(r(0.0, 0.0, 160.0, 180.0));
    centre(Rect::new(700.0, 400.0, 320.0, 360.0));
    let take = Box::new(s).stop().unwrap();
    let json = std::fs::read(dir.path().join(take.telemetry.unwrap())).unwrap();
    let t: takeo_core::telemetry::Telemetry = serde_json::from_slice(&json).unwrap();
    let at: Vec<_> = t.cursor.iter().map(|c| (c.x, c.y)).collect();
    assert_eq!(at, [(0.5, 0.5), (0.25, 0.5)]);
}

#[test]
fn the_tap_and_the_polling_start_and_stop() {
    let clock = Arc::new(crate::common::SessionClock::default());
    let area = Rect::new(0.0, 0.0, 1000.0, 1000.0);
    clock.anchor(host_now_ns());
    let tel = Arc::new(crate::common::TelemetryBuilder::new(clock, area, 1.0));
    for _ in 0..3 {
        let i = Input::start(tel.clone(), Some(objc2_core_graphics::CGMainDisplayID())).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        drop(i);
    }
    assert!(!tel.finish().cursor.is_empty());
}
