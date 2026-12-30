//! From a recording to a finished file, and back: what comes out is decoded and checked.
//!
//! `TAKEO_TEST_KEEP=<folder>` leaves the videos there, to look at them.

mod common;

use common::*;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_core::model::*;
use takeo_core::time::{frame_count, frame_to_us, TimeRange, Us, MS, SEC};
use takeo_core::timeline::TimelineMap;
use takeo_engine::{
    auto_edit, finish_recording, thumbnail, AutoRequest, Error, ExportJob, NewProject, Player, ProjectDir,
    Stage,
};
use takeo_media::{audio, create_encoder, probe, EncoderConfig, Nv12Frame, VideoCodec};

fn keep(path: &Path) {
    if let Some(to) = std::env::var_os("TAKEO_TEST_KEEP") {
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(path, Path::new(&to).join(path.file_name().unwrap())).unwrap();
    }
}
fn frame_at(all: &[Arc<Nv12Frame>], t: Us, fps: u32) -> &Nv12Frame {
    &all[((t as f64 * fps as f64 / 1e6).round() as usize).min(all.len() - 1)]
}
/// First frame of each run of white pictures.
fn flashes(all: &[Arc<Nv12Frame>], fps: u32, from: Us, to: Us) -> Vec<Us> {
    let white = |f: &Nv12Frame| {
        [(0.4, 0.5), (0.5, 0.4), (0.6, 0.6)]
            .iter()
            .all(|(x, y)| at(f, *x, *y).0 > 215)
    };
    let t = |i: usize| frame_to_us(i as u64, fps);
    (1..all.len())
        .filter(|i| t(*i) >= from && t(*i) < to && white(&all[*i]) && !white(&all[i - 1]))
        .map(t)
        .collect()
}

#[test]
fn one_click_edit_and_export_in_1080p() {
    const EXPORT: u32 = 30;
    let tmp = tempfile::tempdir().unwrap();
    let (dir, p) = recording(tmp.path(), 1280, 720, LENGTH);

    let mut told: Vec<(Stage, f32)> = vec![];
    let done = auto_edit(
        &dir,
        &p,
        &AutoRequest::default(),
        &mut |s, k| told.push((s, k)),
        &AtomicBool::new(false),
    )
    .unwrap();
    let (heard, edited) = told.split_at(told.partition_point(|x| x.0 == Stage::Analyzing));
    assert!(
        !edited.is_empty() && edited.iter().all(|x| x.0 == Stage::Editing),
        "{edited:?}"
    );
    // An hour of voice takes a while: it is seen to go on.
    let heard: Vec<f32> = heard.iter().map(|x| x.1).collect();
    let on_the_way = heard.iter().filter(|k| (0.1..0.9).contains(*k)).count();
    assert!(
        on_the_way > 5 && heard.is_sorted() && heard.last() == Some(&1.0),
        "{heard:?}"
    );
    assert_eq!(done.warnings, [""; 0]);
    let r = &done.report;
    assert!(r.silences_cut >= 1 && r.zooms >= 1, "{r:?}");
    assert!(r.original == LENGTH && r.edited < LENGTH - 2 * SEC, "{r:?}");
    dir.save(&done.project).unwrap();
    let (dir, p) = ProjectDir::open(&dir.dir).unwrap();
    assert_eq!(p.zooms, done.project.zooms);

    let s = ExportSettings {
        resolution: 1080,
        fps: EXPORT,
        ..Default::default()
    };
    let out = export(&dir, &p, &s, "pronto.mp4");
    keep(&out);
    let map = TimelineMap::new(&p);
    let place = |t: Us| {
        let all = map.source_to_timeline("t1", t);
        assert_eq!(all.len(), 1, "{t} should be in the video once");
        all[0]
    };
    let info = probe(&out).unwrap();
    assert_eq!((info.width, info.height, info.has_audio), (1920, 1080, true));
    assert!(
        (info.duration - map.duration).abs() < 50 * MS,
        "{} {}",
        info.duration,
        map.duration
    );
    let all = pictures(&out);
    assert_eq!(all.len() as u64, frame_count(map.duration, EXPORT));
    for (i, f) in all.iter().enumerate() {
        assert!(
            (f.pts - frame_to_us(i as u64, EXPORT)).abs() < 2 * MS,
            "frame {i} at {}",
            f.pts
        );
    }

    // A flash and its beep stay together, in the place that the edit gave them.
    let expected = FLASHES.map(place);
    let seen = flashes(&all, EXPORT, place(SEC), place(14 * SEC));
    let heard = beeps(&out);
    println!("expected {expected:?}\nseen     {seen:?}\nheard    {heard:?}");
    assert_eq!((seen.len(), heard.len()), (3, 3));
    let frame = SEC / EXPORT as i64;
    for i in 0..3 {
        // A picture can only change at the next one of the grid.
        assert!((-MS..=frame + MS).contains(&(seen[i] - expected[i])), "flash {i}");
        assert!((heard[i] - expected[i]).abs() <= 5 * MS, "beep {i}");
        assert!((seen[i] - heard[i]).abs() <= frame + 5 * MS, "sync {i}");
    }

    // The pause is gone but for a breath.
    let blue = all.iter().filter(|f| at(f, 0.5, 0.5).1 > 200).count() as i64 * frame;
    let left: Us = map
        .pieces("t1", takeo_core::time::TimeRange::new(PAUSE.0, PAUSE.1))
        .iter()
        .map(|(out, _)| out.len())
        .sum();
    assert!(
        (blue - left).abs() <= 2 * frame && blue < 1500 * MS,
        "{blue} {left}"
    );

    // It comes closer to where the mouse clicks.
    let look = |t: Us| frame_at(&all, place(t), EXPORT);
    let (wide, close) = (green(look(8 * SEC + 200 * MS)), green(look(11 * SEC)));
    assert!(wide > 0.001 && close > wide * 1.5, "{wide} {close}");
    // The drawing appears with the hand.
    let (before, drawn) = (inked(look(11 * SEC + 900 * MS)), inked(look(13 * SEC + 200 * MS)));
    assert!(drawn > before + 0.002, "{before} {drawn}");
    // The slides fill the video up to its corners; the rest has the background around it.
    let corner = |t: Us| at(look(t), 0.01, 0.02);
    let slides = corner(15 * SEC + 800 * MS);
    assert!(
        slides.0.abs_diff(110) < 12 && slides.1.abs_diff(128) < 8,
        "{slides:?}"
    );
    let around = corner(3 * SEC);
    assert!(
        around.0.abs_diff(110) > 20 || around.1.abs_diff(128) > 15,
        "{around:?}"
    );
    // The whiteboard hides the screen.
    let board = look(18 * SEC + 500 * MS);
    assert!(at(board, 0.5, 0.3).0 > 225 && green(board) < 0.0002);
}

#[test]
fn four_k_at_sixty() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, mut p) = recording(tmp.path(), 3840, 2160, SEC);
    p.canvas.padding = 0.0;
    p.captions.enabled = false;
    let s = ExportSettings {
        resolution: 2160,
        fps: 60,
        ..Default::default()
    };
    let out = export(&dir, &p, &s, "quatro-k.mp4");
    keep(&out);
    let info = probe(&out).unwrap();
    assert_eq!((info.width, info.height), (3840, 2160));
    let all = pictures(&out);
    assert_eq!(all.len(), 60);
    // As sharp as the recording: the edge of the square is where it was, to the pixel.
    let f = &all[30];
    let edge = ((TARGET.0 * 3840.0) as u32 - (TARGET_HALF * 2160.0) as u32) as f32;
    let y = TARGET.1;
    let left = at(f, (edge - 6.0) / 3840.0, y);
    let right = at(f, (edge + 6.0) / 3840.0, y);
    assert!(left.1.abs_diff(128) < 10 && right.1 < 75, "{left:?} {right:?}");
}

fn small() -> ExportSettings {
    ExportSettings {
        resolution: 240,
        fps: 30,
        ..Default::default()
    }
}
fn leftovers(dir: &ProjectDir) -> Vec<String> {
    std::fs::read_dir(&dir.dir)
        .unwrap()
        .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with('.') || n.contains("takeo-"))
        .collect()
}

#[test]
fn cancelling_keeps_the_file_that_was_there() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, p) = recording(tmp.path(), 640, 360, 6 * SEC);
    let out = dir.dir.join("video.mp4");
    std::fs::write(&out, "antigo").unwrap();
    let job = ExportJob::start(&dir, Arc::new(p), &small(), &out).unwrap();
    while job.progress().frames < 5 {
        assert!(job.progress().done.is_none(), "{:?}", job.progress());
        std::thread::sleep(Duration::from_millis(5));
    }
    let t = Instant::now();
    job.cancel();
    let e = job.wait().unwrap_err();
    assert_eq!(e.downcast_ref(), Some(&Error::Cancelled), "{e:#}");
    // At once, and not at the end of the video: on the CI the frames under way take seconds, beside a 4K export
    // without a graphics card.
    assert!(t.elapsed() < Duration::from_secs(12), "{:?}", t.elapsed());
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "antigo");
    assert_eq!(leftovers(&dir), [""; 0]);
}

#[test]
fn problems_are_told_before_starting() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, p) = recording(tmp.path(), 320, 180, SEC);
    let p = Arc::new(p);
    let start =
        |p: &Arc<Project>, out: &Path| ExportJob::start(&dir, p.clone(), &small(), out).err().unwrap();
    // Exporting over the recording would destroy it.
    let e = start(&p, &dir.dir.join("take-1-screen.mp4"));
    assert!(e.to_string().contains("take-1-screen.mp4"), "{e}");
    assert!(start(&Arc::new(Project::default()), &tmp.path().join("a.mp4"))
        .to_string()
        .contains("vazio"));
    std::fs::remove_file(dir.resolve("take-1-mic.wav")).unwrap();
    let e = start(&p, &tmp.path().join("a.mp4"));
    assert_eq!(
        e.downcast_ref(),
        Some(&Error::MissingFiles(vec!["take-1-mic.wav".into()]))
    );
}

#[test]
fn a_file_that_breaks_in_the_middle_is_an_error_and_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, p) = recording(tmp.path(), 320, 180, SEC);
    std::fs::write(dir.resolve("take-1-screen.mp4"), b"isto nao e um video").unwrap();
    let job = ExportJob::start(&dir, Arc::new(p), &small(), &tmp.path().join("a.mp4")).unwrap();
    let e = format!("{:#}", job.wait().unwrap_err());
    assert!(e.contains("take-1-screen.mp4"), "{e}");
    let left: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn gif_and_captions_beside_the_video() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, mut p) = recording(tmp.path(), 640, 360, 3 * SEC);
    p.captions.enabled = true;
    let gif = ExportSettings {
        format: ExportFormat::Gif,
        fps: 10,
        ..small()
    };
    let out = export(&dir, &p, &gif, "curto.gif");
    keep(&out);
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"GIF89a"));
    let d = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(&bytes)).unwrap();
    let total: Duration = image::AnimationDecoder::into_frames(d)
        .map(|f| Duration::from(f.unwrap().delay()))
        .sum();
    assert!(
        total.abs_diff(Duration::from_secs(3)) < Duration::from_millis(60),
        "{total:?}"
    );

    let s = ExportSettings {
        burn_captions: false,
        ..small()
    };
    let out = export(&dir, &p, &s, "sem.mp4");
    let srt = std::fs::read_to_string(out.with_extension("srt")).unwrap();
    assert!(srt.contains("Primeiro exemplo") && srt.contains("-->"), "{srt}");
    assert!(std::fs::read_to_string(out.with_extension("vtt"))
        .unwrap()
        .starts_with("WEBVTT"));
}

#[test]
fn automatic_edit_goes_on_without_what_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, mut p) = recording(tmp.path(), 320, 180, 9 * SEC);
    p.takes[0].transcript = None;
    let ai = takeo_ai::AiConfig {
        provider: takeo_ai::Provider::Anthropic,
        model: String::new(),
        base_url: String::new(),
        key: String::new(),
    };
    let req = AutoRequest {
        transcriber: takeo_engine::Transcriber::Local("small-q5_1".into()),
        ai: Some((ai, Default::default())),
        models_dir: tmp.path().join("nenhum"),
        ..Default::default()
    };
    let done = auto_edit(&dir, &p, &req, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
    assert!(done.report.silences_cut >= 1);
    assert!(
        done.warnings.iter().any(|w| w.contains("modelo de voz")),
        "{:?}",
        done.warnings
    );
    assert!(
        done.warnings.iter().any(|w| w.contains("A IA não participou")),
        "{:?}",
        done.warnings
    );

    let e = auto_edit(&dir, &p, &req, &mut |_, _| {}, &AtomicBool::new(true)).unwrap_err();
    assert_eq!(e.downcast_ref(), Some(&Error::Cancelled));

    // One more recording: only it is edited, and nobody is asked for opinions about the rest.
    let mut take = p.takes[0].clone();
    take.id = "added".into();
    p.clips.push(Clip::take(&take.id, 0, take.duration));
    p.takes.push(take);
    let only = AutoRequest {
        only: Some("added".into()),
        ..req
    };
    let done = auto_edit(&dir, &p, &only, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
    assert_eq!(done.project.clips[0], p.clips[0]);
    assert!(!done.project.clips[1].cuts.is_empty());
    assert_eq!(done.warnings.len(), 1, "{:?}", done.warnings);
}

#[test]
fn a_cancelled_demonstration_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let mut stop_soon = |k: f32| {
        if k > 0.0 {
            stop.store(true, std::sync::atomic::Ordering::Relaxed)
        }
    };
    let e = takeo_engine::demo_project(tmp.path(), &Default::default(), &mut stop_soon, &stop).unwrap_err();
    assert_eq!(e.downcast_ref(), Some(&Error::Cancelled), "{e:#}");
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn a_cover_of_the_project() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, p) = recording(tmp.path(), 640, 360, 5 * SEC);
    let blue = |t: Us| {
        let (w, h, px) = thumbnail(&dir, &p, t, 320).unwrap();
        assert_eq!((w, h, px.len()), (320, 180, 320 * 180 * 4));
        let c = &px[(90 * 320 + 160) * 4..][..4];
        c[2] > 200 && c[0] < 60 && c[1] < 60
    };
    assert!(!blue(SEC) && blue(4500 * MS));
}

/// Colour in the middle of the recording that the player is showing.
fn shown(pl: &mut Player) -> Option<(u8, u8, u8)> {
    let (f, src) = pl.frame();
    let v = f.videos().into_iter().next()?;
    src.frame(&v).map(|f| at(&f, 0.5, 0.5))
}
fn wait(pl: &mut Player, what: &str, mut ok: impl FnMut(&mut Player) -> bool) {
    let t = Instant::now();
    while !ok(pl) {
        assert!(t.elapsed() < Duration::from_secs(20), "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_player_shows_the_exact_picture_and_never_waits() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, p) = recording(tmp.path(), 640, 360, 10 * SEC);
    let mut pl = Player::new(dir, Arc::new(p.clone())).unwrap();
    pl.set_preview_size(960, 540);
    assert_eq!(pl.duration(), 10 * SEC);

    // Paused: the exact frame, whatever the jump, and it says when it arrives.
    for (t, what) in [
        (5 * SEC, "blue"),
        (3 * SEC, "grey"),
        (9 * SEC + 50 * MS, "white"),
        (8 * SEC + 990 * MS, "grey"),
        (0, "grey"),
        (2 * SEC + 90 * MS, "white"),
    ] {
        pl.seek(t);
        assert_eq!(pl.position(), t);
        assert!(pl.needs_repaint());
        let right = |c: (u8, u8, u8)| match what {
            "blue" => c.1 > 220,
            "white" => c.0 > 225,
            _ => c.0.abs_diff(110) < 6 && c.1.abs_diff(128) < 6,
        };
        shown(&mut pl);
        wait(&mut pl, &format!("the exact picture at {t}"), |pl| {
            pl.needs_repaint() && shown(pl).is_some_and(right) || {
                let (f, src) = pl.frame();
                f.videos()
                    .iter()
                    .any(|v| src.frame(v).is_some_and(|f| right(at(&f, 0.5, 0.5))))
            }
        });
    }

    // Playing: in real time, always forward, and every call returns at once.
    // The tests beside this one export in 4K, and a machine without a free processor starves the sound device: a
    // clock that is wrong is wrong every time.
    let measure = |pl: &mut Player| {
        pl.seek(3 * SEC);
        pl.play();
        wait(pl, "starts", |pl| pl.position() > 3 * SEC);
        let (t0, p0) = (Instant::now(), pl.position());
        let (mut last, mut slowest) = (p0, Duration::ZERO);
        let mut late = 0;
        while t0.elapsed() < Duration::from_millis(2500) {
            let t = Instant::now();
            let c = shown(pl);
            slowest = slowest.max(t.elapsed());
            let at = pl.position();
            assert!(at >= last);
            last = at;
            let blue = c.is_some_and(|c| c.1 > 200);
            // 100 ms of tolerance around the change, which happens at 4 s.
            if (at - 4 * SEC).abs() > 100 * MS && blue != (at > 4 * SEC) {
                late += 1;
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        let pace = (last - p0) as f64 / t0.elapsed().as_micros() as f64;
        let said = format!("pace {pace:.3}, slowest call {slowest:?}, late pictures {late}");
        println!("{said}");
        let good = (0.93..1.07).contains(&pace) && slowest < Duration::from_millis(60) && late <= 3;
        (good, said)
    };
    let mut tries = vec![];
    while tries.last().is_none_or(|t: &(bool, String)| !t.0) {
        assert!(tries.len() < 3, "{tries:?}");
        tries.push(measure(&mut pl));
    }

    // An edit while it plays neither stops it nor moves it.
    let mut cut = p.clone();
    cut.canvas.padding = 0.2;
    let before = pl.position();
    pl.set_project(Arc::new(cut));
    assert!(pl.playing() && (pl.position() - before).abs() < 100 * MS);

    // Stops at the end, and starts again from the beginning.
    pl.seek(10 * SEC - 200 * MS);
    wait(&mut pl, "the end", |pl| !pl.playing());
    let _ = pl.frame();
    assert_eq!(pl.position(), 10 * SEC);
    pl.play();
    assert!(pl.playing() && pl.position() < SEC);
    pl.pause();
    let at = pl.position();
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(pl.position(), at);
    assert_eq!(pl.warnings(), [""; 0]);
}

#[test]
fn what_the_computer_played_in_a_pause_is_heard_in_the_video() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, p) = recording(tmp.path(), 320, 180, LENGTH);
    let lost = || {
        let quiet = AtomicBool::new(false);
        let done = auto_edit(&dir, &p, &AutoRequest::default(), &mut |_, _| {}, &quiet).unwrap();
        let map = TimelineMap::new(&done.project);
        let pause = takeo_core::time::TimeRange::new(PAUSE.0 + 500 * MS, PAUSE.1 - 500 * MS);
        let heard: Us = map
            .segments
            .iter()
            .filter(|s| s.take.is_some() && s.speed == 1.0)
            .filter_map(|s| s.src.intersect(&pause))
            .map(|r| r.len())
            .sum();
        pause.len() - heard
    };
    assert!(lost() > SEC, "silence is cut");
    let tone: Vec<f32> = (0..LENGTH * 48 / 1000)
        .flat_map(|i| {
            let on = (PAUSE.0..PAUSE.1).contains(&(i * 1000 / 48));
            [if on { 0.2 * (i as f32 * 0.06).sin() } else { 0.0 }; 2]
        })
        .collect();
    takeo_media::audio::write_wav(&dir.resolve("take-1-system.wav"), &tone).unwrap();
    assert_eq!(lost(), 0);
}

/// Somebody who forgot the microphone and the camera, and turned them on with the recording already going.
#[test]
fn a_camera_and_a_voice_turned_on_late_come_in_where_they_began() {
    const MIC: Us = 6 * SEC;
    const CAMERA: Us = 8 * SEC;
    /// Magenta until here, yellow afterwards.
    const CHANGES: Us = 12 * SEC;
    /// The cable comes out, and the file goes on with the last picture.
    const GONE: Us = 16 * SEC;
    let go = AtomicBool::new(false);
    let tmp = tempfile::tempdir().unwrap();
    let (dir, p) = recording(tmp.path(), 1280, 720, LENGTH);
    let late = |offset: Us, path: &str| {
        Some(MediaRef {
            offset,
            ..MediaRef::new(path)
        })
    };
    let mut take = p.takes[0].clone();
    take.camera = late(CAMERA, "take-1-camera.mp4");
    take.camera_gaps = vec![TimeRange::new(GONE, LENGTH)];
    take.mic = late(MIC, "take-1-late.wav");
    let words = &mut take.transcript.as_mut().unwrap().words;
    words.retain(|w| w.start >= MIC);
    let speaks = words[0].start;

    let mut enc = create_encoder(&EncoderConfig {
        path: dir.resolve("take-1-camera.mp4"),
        width: 640,
        height: 480,
        fps: FPS,
        codec: VideoCodec::H264,
        bitrate: 2_000_000,
        audio: false,
    })
    .unwrap();
    for n in 0..frame_count(LENGTH - CAMERA, FPS) {
        let pts = frame_to_us(n, FPS);
        let colour = if pts < CHANGES - CAMERA { &MAGENTA } else { &YELLOW };
        let mut f = blank(640, 480, colour);
        f.pts = pts;
        enc.push_video(&f).unwrap();
    }
    enc.finish().unwrap();
    let mut whole = audio::open(&dir.resolve("take-1-mic.wav"), None, &go).unwrap();
    let from = audio::us_to_frames(MIC);
    let mut voice = vec![0f32; (whole.frames() as i64 - from) as usize * 2];
    whole.read(from, &mut voice).unwrap();
    audio::write_wav(&dir.resolve("take-1-late.wav"), &voice).unwrap();

    let p = finish_recording(&dir, None, take, &NewProject::default()).unwrap();
    let done = auto_edit(&dir, &p, &AutoRequest::default(), &mut |_, _| {}, &go).unwrap();
    assert_eq!(done.warnings, [""; 0]);
    let p = done.project;
    let cuts = &p.clips[0].cuts;
    assert!(
        !cuts.is_empty() && cuts.iter().all(|c| c.range.start >= MIC),
        "{cuts:?}"
    );
    let spans = &p.camera_spans;
    assert!(spans.iter().all(|s| s.span.start >= CAMERA), "{spans:?}");

    let s = ExportSettings {
        resolution: 360,
        ..small()
    };
    let out = export(&dir, &p, &s, "tarde.mp4");
    keep(&out);
    let map = TimelineMap::new(&p);
    let place = |t: Us| map.source_to_timeline("t1", t)[0];
    let all = pictures(&out);
    let camera = |t: Us| {
        let f = frame_at(&all, place(t), 30);
        (share(f, &MAGENTA) > 0.01, share(f, &YELLOW) > 0.01)
    };
    let before = all.iter().take_while(|f| f.pts < place(CAMERA));
    assert!(before.clone().count() > 60);
    for f in before {
        assert_eq!((share(f, &MAGENTA), share(f, &YELLOW)), (0.0, 0.0), "{}", f.pts);
    }
    assert_eq!(camera(4 * SEC), (false, false));
    assert_eq!(camera(CAMERA + SEC), (true, false));
    assert_eq!(camera(CHANGES - 100 * MS), (true, false));
    assert_eq!(camera(CHANGES + 100 * MS), (false, true));
    for f in all.iter().filter(|f| f.pts >= place(GONE)) {
        assert_eq!((share(f, &MAGENTA), share(f, &YELLOW)), (0.0, 0.0), "{}", f.pts);
    }

    // The voice where it was heard, by its level, and what the computer played where it was from the start.
    let mut sound = audio::open(&out, None, &go).unwrap();
    let heard = audio::levels_track(&mut *sound, false, &mut |_| {}, &go).unwrap();
    let step = |t: Us| (t / heard.hop) as usize;
    let nobody = &heard.db[..step(place(FLASHES[0]) - 50 * MS)];
    assert!(nobody.iter().all(|d| *d < -80.0), "{nobody:?}");
    let begins = heard.db[step(place(MIC))..].iter().position(|d| *d > -35.0);
    let begins = place(MIC) + begins.unwrap() as Us * heard.hop;
    println!("the voice begins at {begins}, expected at {}", place(speaks));
    assert!((begins - place(speaks)).abs() <= 40 * MS);
    let beeps = beeps(&out);
    assert_eq!(beeps.len(), 3, "{beeps:?}");
    for (b, f) in beeps.iter().zip(FLASHES) {
        assert!((b - place(f)).abs() <= 5 * MS, "{b} {f}");
    }
}

#[test]
fn a_microphone_that_heard_nobody_is_told_and_tracks_after_the_end_do_no_harm() {
    let go = AtomicBool::new(false);
    let tmp = tempfile::tempdir().unwrap();
    let (dir, mut p) = recording(tmp.path(), 320, 180, 5 * SEC);
    let spoken = p.takes[0].transcript.take();
    let mut noise = 1u32;
    let room: Vec<f32> = (0..5 * audio::RATE)
        .flat_map(|_| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            [(noise >> 16) as f32 / 65_536.0 * 0.004; 2]
        })
        .collect();
    audio::write_wav(&dir.resolve("muted.wav"), &vec![0.0; room.len()]).unwrap();
    audio::write_wav(&dir.resolve("noise.wav"), &room).unwrap();
    let told = |p: &Project| {
        let done = auto_edit(&dir, p, &AutoRequest::default(), &mut |_, _| {}, &go).unwrap();
        done.warnings
    };
    p.takes[0].mic = Some(MediaRef::new("muted.wav"));
    assert_eq!(
        told(&p),
        ["O microfone não captou nenhum som: ele podia estar mudo."]
    );
    p.takes[0].mic = Some(MediaRef::new("noise.wav"));
    assert_eq!(
        told(&p),
        ["O microfone só captou ruído, nenhuma voz: talvez não fosse o microfone certo."]
    );
    // Another recording, which the recorder leaves without a name.
    let second = Take {
        name: String::new(),
        mic: Some(MediaRef::new("muted.wav")),
        ..p.takes[0].clone()
    };
    let two = finish_recording(&dir, Some(p.clone()), second, &NewProject::default()).unwrap();
    assert_eq!(
        told(&two),
        [
            "O microfone só captou ruído em “Gravação 1”, nenhuma voz: talvez não fosse o microfone certo.",
            "O microfone não captou nenhum som em “Gravação 2”: ele podia estar mudo."
        ]
    );

    let after = |path: &str| {
        Some(MediaRef {
            offset: 60 * SEC,
            ..MediaRef::new(path)
        })
    };
    let t = &mut p.takes[0];
    (t.mic, t.system, t.transcript) = (after("muted.wav"), after("take-1-system.wav"), spoken);
    t.camera = after("take-1-screen.mp4");
    assert_eq!(told(&p), [""; 0]);
    let out = export(&dir, &p, &small(), "depois.mp4");
    assert_eq!(pictures(&out).len() as u64, frame_count(5 * SEC, 30));
}

#[test]
fn what_a_killed_export_left_is_cleaned_by_the_next() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, p) = recording(tmp.path(), 320, 180, SEC);
    let left_by = |id: &str| {
        let d = dir.dir.join(format!(".takeo-{id}"));
        std::fs::create_dir(&d).unwrap();
        std::fs::write(d.join(".takeo-0123456789.video.mp4"), "meio").unwrap();
        let lock = std::fs::File::create(d.join("lock")).unwrap();
        (d, lock)
    };
    let (dead, lock) = left_by("00000000aa");
    drop(lock);
    // Another export, still running, and a folder that only looks like one.
    let (alive, lock) = left_by("00000000bb");
    lock.lock().unwrap();
    let theirs = dir.dir.join(".takeo-minhas-notas");
    std::fs::create_dir(&theirs).unwrap();
    std::fs::write(theirs.join("lock"), "").unwrap();
    let out = export(&dir, &p, &small(), "video.mp4");
    assert!(probe(&out).is_ok());
    assert!(!dead.exists());
    assert!(alive.join(".takeo-0123456789.video.mp4").exists() && theirs.exists());
    assert_eq!(leftovers(&dir).len(), 2, "{:?}", leftovers(&dir));
}

#[test]
fn subtitles_corrected_by_hand_are_not_lost() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, mut p) = recording(tmp.path(), 320, 180, 3 * SEC);
    p.captions.enabled = true;
    let s = ExportSettings {
        burn_captions: false,
        ..small()
    };
    let subtitles = || {
        let mut v: Vec<String> = std::fs::read_dir(&dir.dir)
            .unwrap()
            .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".srt"))
            .collect();
        v.sort();
        v
    };
    let read = |n: &str| std::fs::read_to_string(dir.dir.join(n)).unwrap();
    std::fs::write(dir.dir.join("aula.srt"), "corrigida").unwrap();
    let out = dir.dir.join("aula.mp4");
    let warnings = || {
        let job = ExportJob::start(&dir, Arc::new(p.clone()), &s, &out).unwrap();
        while job.progress().done.is_none() {
            std::thread::sleep(Duration::from_millis(20));
        }
        let w = job.progress().warnings;
        job.wait().unwrap();
        w.into_iter().filter(|w| w.contains("aula")).collect::<Vec<_>>()
    };
    let w = warnings();
    assert!(w.len() == 1 && w[0].contains("aula (anterior).srt"), "{w:?}");
    assert_eq!(subtitles(), ["aula (anterior).srt", "aula.srt"]);
    assert_eq!(read("aula (anterior).srt"), "corrigida");
    assert!(read("aula.srt").contains("-->"));
    // The same text again: nothing to keep.
    assert_eq!(warnings(), [""; 0]);
    assert_eq!(subtitles().len(), 2);
    std::fs::write(dir.dir.join("aula.srt"), "outra").unwrap();
    warnings();
    assert_eq!(read("aula (anterior).srt"), "corrigida");
    assert_eq!(read("aula (anterior 2).srt"), "outra");
}
