//! While the person only talks, the camera takes the whole picture with the face in the middle: from the files of a
//! recording to the finished video, in which the face is looked for again.
//!
//! `TAKEO_TEST_KEEP=<folder>` leaves the video there, to look at it.

mod common;

use common::*;
use std::sync::atomic::{AtomicBool, Ordering};
use takeo_core::autoedit::AutoEditOptions;
use takeo_core::model::*;
use takeo_core::telemetry::{Button, Click, CursorSample, Telemetry};
use takeo_core::time::{secs, TimeRange, Us, MS, SEC};
use takeo_core::timeline::TimelineMap;
use takeo_engine::{
    auto_edit, camera_moments, find_faces, finish_recording, AutoOutcome, AutoRequest, Error, NewProject,
    ProjectDir, Stage, Transcriber,
};
use takeo_media::{audio, open_video, DecodeOptions, Nv12Frame};

const LESSON: Us = 26 * SEC;
/// Nobody touches anything between these two.
const TALK: TimeRange = TimeRange {
    start: 7 * SEC,
    end: 19 * SEC,
};
/// The middle of the face in the camera's picture, and its height.
const FACE: (f32, f32) = (0.34, 0.56);
const HEIGHT: f32 = 0.3;
const WALL: Yuv = Yuv(168, 116, 136);

fn words() -> Vec<Word> {
    let mut out = vec![];
    for (text, from, to) in [
        (
            "Vamos começar pela lista de turmas. Eu clico em adicionar e escolho um nome.",
            0.4,
            6.6,
        ),
        (
            "Antes de continuar, quero contar uma coisa. Quando comecei a dar aulas, eu tinha medo da câmera. \
             Hoje eu sei que se aprende mais quando se vê quem está falando. Por isso vale a pena aparecer.",
            7.2,
            18.8,
        ),
        (
            "Agora voltamos para a lista. Clico em salvar e pronto, a turma foi criada.",
            19.2,
            25.6,
        ),
    ] {
        let each = (to - from) / text.split(' ').count() as f64;
        out.extend(text.split(' ').enumerate().map(|(i, w)| {
            let start = from + each * i as f64;
            Word::new(w, secs(start), secs(start + each * 0.9))
        }));
    }
    out
}

/// A teacher away from the middle of the camera. The pointer works, rests during `TALK` and works again. `play` is
/// when a video plays on the screen.
fn lesson(parent: &std::path::Path, size: (u32, u32), play: TimeRange) -> (ProjectDir, Project) {
    let dir = ProjectDir::create(parent, "Aula").unwrap();
    let (w, h) = size;
    let part = |f: &mut Nv12Frame, [l, t, r, b]: [f32; 4], c: &Yuv| {
        let at = |v: f32, n: u32| (v * n as f32) as u32;
        fill(f, at(l, w)..at(r, w), at(t, h)..at(b, h), c);
    };
    // A page with a menu, a button and a list.
    let mut page = blank(w, h, &WHITE);
    part(&mut page, [0.0, 0.0, 1.0, 0.09], &Yuv(46, 146, 118));
    part(&mut page, [0.0, 0.09, 0.2, 1.0], &Yuv(216, 131, 127));
    part(&mut page, [0.25, 0.15, 0.37, 0.21], &Yuv(105, 180, 90));
    for y in (0..6).map(|i| 0.17 + 0.11 * i as f32) {
        part(&mut page, [0.03, y, 0.14, y + 0.022], &Yuv(160, 130, 126));
        part(
            &mut page,
            [0.25, y + 0.12, 0.45 + 0.2 * y, y + 0.145],
            &Yuv(110, 130, 126),
        );
        part(&mut page, [0.82, y + 0.11, 0.92, y + 0.155], &Yuv(205, 120, 118));
    }
    film(&dir.resolve("take-1-screen.mp4"), size, LESSON, |t| {
        let mut f = page.clone();
        if play.contains(t) {
            let k = (t / (200 * MS) % 5) as f32 * 0.1;
            part(&mut f, [0.4, 0.2, 0.9, 0.8], &BLUE);
            part(&mut f, [0.4 + k, 0.3, 0.5 + k, 0.7], &GREY);
        }
        f
    });

    // A head is never quite still.
    let mut room = blank(w, h, &WALL);
    part(&mut room, [0.72, 0.08, 0.95, 0.52], &Yuv(228, 136, 122));
    part(&mut room, [0.06, 0.3, 0.2, 0.32], &Yuv(80, 112, 146));
    part(&mut room, [0.08, 0.2, 0.1, 0.3], &Yuv(96, 150, 108));
    part(&mut room, [0.105, 0.18, 0.125, 0.3], &Yuv(120, 110, 170));
    let poses = [-0.005, 0.0, 0.005].map(|x| {
        let mut f = room.clone();
        person::draw(&mut f, (FACE.0 + x, FACE.1), HEIGHT);
        person::grain(&mut f, 1);
        f
    });
    film(&dir.resolve("take-1-camera.mp4"), size, LESSON, |t| {
        poses[[0, 1, 2, 1][(t / (700 * MS)) as usize % 4]].clone()
    });

    let words = words();
    let said = |t| words.iter().any(|w| (w.start..w.end).contains(&t));
    audio::write_wav(&dir.resolve("take-1-mic.wav"), &voice(LESSON, said)).unwrap();
    let telemetry = Telemetry {
        cursor: (0..LESSON / (16 * MS))
            .map(|i| {
                let t = i * 16 * MS;
                // How long the hand has been moving: it stops during the talk.
                let k = (t.min(TALK.start) + (t - TALK.end).max(0)) as f32 / 1e6;
                CursorSample {
                    t,
                    x: 0.45 + 0.15 * (k * 0.9).sin(),
                    y: 0.4 + 0.2 * (k * 1.3).cos(),
                }
            })
            .collect(),
        clicks: [3 * SEC, 5 * SEC, 22 * SEC]
            .map(|t| Click {
                t,
                x: 0.31,
                y: 0.18,
                button: Button::Left,
                up: t + 90 * MS,
            })
            .into(),
        scale: 1.0,
        ..Default::default()
    };
    let json = serde_json::to_vec(&telemetry).unwrap();
    std::fs::write(dir.resolve("take-1-telemetry.json"), json).unwrap();
    let take = Take {
        id: "t1".into(),
        screen: MediaRef::new("take-1-screen.mp4"),
        camera: Some(MediaRef::new("take-1-camera.mp4")),
        mic: Some(MediaRef::new("take-1-mic.wav")),
        duration: LESSON,
        fps: FPS,
        telemetry: Some("take-1-telemetry.json".into()),
        transcript: Some(Transcript {
            lang: "pt".into(),
            words,
        }),
        ..Default::default()
    };
    let p = finish_recording(&dir, None, take, &NewProject::default()).unwrap();
    (dir, p)
}

const NEVER: TimeRange = TimeRange { start: 0, end: 0 };
fn edit(dir: &ProjectDir, p: &Project, req: &AutoRequest) -> AutoOutcome {
    auto_edit(dir, p, req, &mut |_, _| {}, &AtomicBool::new(false)).unwrap()
}
/// When the camera fills the picture, in take time.
fn full(spans: &[CameraSpan]) -> Vec<TimeRange> {
    let full = spans.iter().filter(|s| s.layout == CameraLayout::Full);
    full.map(|s| s.span.range()).collect()
}

#[test]
fn the_face_fills_the_video_while_the_person_only_talks() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, p) = lesson(tmp.path(), (1280, 720), NEVER);
    let done = edit(&dir, &p, &AutoRequest::default());
    assert_eq!(done.warnings, [""; 0]);
    assert_eq!(done.report.camera, 1);
    let p = done.project;
    let faces = p.takes[0].faces.clone().unwrap();
    println!("{faces:?}\n{:?}", p.camera_spans);
    assert_eq!(faces.len(), 1);
    let c = faces[0].at.center();
    assert!((c.x - FACE.0).abs() < 0.03 && (c.y - FACE.1).abs() < 0.03);
    // From one sentence to another.
    let alone = full(&p.camera_spans)[0];
    assert!(alone.start < TALK.start + 3 * SEC && alone.end > TALK.end - 3 * SEC);

    let s = ExportSettings {
        resolution: 720,
        fps: 10,
        ..Default::default()
    };
    let video = export(&dir, &p, &s, "aula.mp4");
    if let Some(to) = std::env::var_os("TAKEO_TEST_KEEP") {
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(&video, std::path::Path::new(&to).join("aula.mp4")).unwrap();
    }
    let map = TimelineMap::new(&p);
    let place = |t: Us| map.source_to_timeline("t1", t)[0];
    let look = |t: Us| {
        let mut d = open_video(&video, DecodeOptions::default()).unwrap();
        d.seek(place(t)).unwrap();
        d.next_frame().unwrap().unwrap()
    };
    let page = |f: &Nv12Frame| f.y.iter().filter(|y| **y > 225).count() as f32 / f.y.len() as f32;
    let corners = |f: &Nv12Frame| [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| at(f, x, y));
    let of_the_camera =
        |(y, u, v): (u8, u8, u8)| y.abs_diff(WALL.0) < 14 && u.abs_diff(WALL.1) < 8 && v.abs_diff(WALL.2) < 8;

    // Before, and by the time the hand moves again, the whole screen is there with its background around it.
    for t in [2 * SEC, TALK.start, TALK.end - 400 * MS, TALK.end, 23 * SEC] {
        let f = look(t);
        assert!(page(&f) > 0.3, "{t}: {}", page(&f));
        assert!(
            !corners(&f).into_iter().any(of_the_camera),
            "{t}: {:?}",
            corners(&f)
        );
    }
    for t in [alone.start + SEC, 13 * SEC, alone.end - SEC] {
        let f = look(t);
        // Only the letters of the caption are as white as the page.
        assert!(page(&f) < 0.03, "{t}: {}", page(&f));
        assert!(
            corners(&f).into_iter().all(of_the_camera),
            "{t}: {:?}",
            corners(&f)
        );
        // The finished video, as if it were a camera.
        let part = Take {
            camera: Some(MediaRef {
                offset: -place(t),
                ..MediaRef::new("aula.mp4")
            }),
            duration: SEC,
            ..Default::default()
        };
        let seen = find_faces(&dir, &part, &mut |_| {}, &AtomicBool::new(false)).unwrap();
        println!("{t}: {seen:?}");
        assert_eq!(seen.len(), 1);
        let (c, height) = (seen[0].at.center(), seen[0].at.h);
        assert!((c.x - 0.5).abs() < 0.025, "{c:?}");
        assert!((0.36..0.5).contains(&c.y) && height > 0.36, "{c:?} {height}");
    }
}

#[test]
fn the_button_puts_the_camera_where_the_automatic_edit_would() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, mut p) = lesson(tmp.path(), (640, 360), NEVER);
    let never = AtomicBool::new(false);
    let moments = |p: &Project, o: &AutoEditOptions| {
        let mut told = vec![];
        let m = camera_moments(&dir, p, o, &mut |k| told.push(k), &never).unwrap();
        assert!(told.is_sorted() && told.last() == Some(&1.0), "{told:?}");
        assert!(m.spans.iter().all(|s| s.origin == Origin::Auto));
        m
    };
    let options = AutoEditOptions::default();
    let m = moments(&p, &options);
    let edited = edit(&dir, &p, &AutoRequest::default()).project;
    assert_eq!(full(&m.spans), full(&edited.camera_spans));
    assert_eq!(full(&m.spans).len(), 1);
    assert_eq!(m.faces.get("t1"), edited.takes[0].faces.as_ref());
    // What was found once is not looked for again, and what is there may be cut and zoomed.
    let again = moments(&edited, &options);
    assert!(again.faces.is_empty());
    assert_eq!(full(&again.spans), full(&m.spans));

    // Nobody wrote down what is said: the microphone tells when somebody talks.
    p.takes[0].transcript = None;
    let heard = full(&moments(&p, &options).spans);
    assert_eq!(heard.len(), 1);
    let r = heard[0];
    assert!((TALK.start..TALK.start + 3 * SEC).contains(&r.start), "{r:?}");
    assert!((TALK.end - 4 * SEC..TALK.end).contains(&r.end), "{r:?}");
    // The person wants it only after a longer silence of the hands, or not at all.
    for o in [
        AutoEditOptions {
            talk_after: 14 * SEC,
            ..options.clone()
        },
        AutoEditOptions {
            talk_full: false,
            ..options.clone()
        },
    ] {
        assert_eq!(full(&moments(&p, &o).spans), []);
    }
    let e = camera_moments(&dir, &p, &options, &mut |_| {}, &AtomicBool::new(true)).unwrap_err();
    assert_eq!(e.downcast_ref(), Some(&Error::Cancelled));
}

#[test]
fn what_plays_on_the_screen_is_not_hidden() {
    let tmp = tempfile::tempdir().unwrap();
    let play = TimeRange::new(11 * SEC, 15 * SEC);
    let (dir, p) = lesson(tmp.path(), (640, 360), play);
    let done = edit(&dir, &p, &AutoRequest::default());
    assert_eq!(
        (done.report.camera, full(&done.project.camera_spans)),
        (0, vec![])
    );
}

/// The lens was closed, or the camera stopped and its last picture stays until the end: a slide that is being explained
/// is worth more than that.
#[test]
fn a_camera_with_nobody_to_show_does_not_take_the_place_of_the_screen() {
    let tmp = tempfile::tempdir().unwrap();
    let size = (640, 360);
    let (dir, mut p) = lesson(tmp.path(), size, NEVER);
    // Whether there is a face or not is another question, that takes longer.
    p.camera.center_face = false;
    let never = AtomicBool::new(false);
    // In the dark a camera sees only its own noise.
    let covered = |t: Us| {
        let mut f = blank(size.0, size.1, &Yuv(18, 128, 128));
        person::grain(&mut f, (t / MS) as u32);
        f
    };
    let poses = [0.0, 0.01, 0.02, 0.03, 0.04].map(|x| {
        let mut f = blank(size.0, size.1, &WALL);
        person::draw(&mut f, (FACE.0 + x, FACE.1), HEIGHT);
        f
    });
    let stopped = |t: Us| poses[(t.min(9 * SEC) / (300 * MS)) as usize % 5].clone();
    let films: [(&str, &dyn Fn(Us) -> Nv12Frame); 2] = [("covered", &covered), ("stopped", &stopped)];
    for (what, picture) in films {
        film(&dir.resolve("take-1-camera.mp4"), size, LESSON, picture);
        let done = edit(&dir, &p, &AutoRequest::default());
        assert_eq!(full(&done.project.camera_spans), [], "{what}");
        assert!(!done.project.zooms.is_empty(), "the rest of the edit is the same");
    }
    let options = AutoEditOptions::default();
    let m = camera_moments(&dir, &p, &options, &mut |_| {}, &never).unwrap();
    assert_eq!(full(&m.spans), [], "asked for alone");
}

#[test]
fn a_camera_that_cannot_be_read_stops_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, mut p) = lesson(tmp.path(), (640, 360), NEVER);
    // The faces are looked for while the words are written down.
    p.takes[0].transcript = None;
    let req = AutoRequest {
        transcriber: Transcriber::Local("nenhum".into()),
        models_dir: tmp.path().join("nada"),
        ..Default::default()
    };
    let mut told: Vec<(Stage, f32)> = vec![];
    let done = auto_edit(
        &dir,
        &p,
        &req,
        &mut |s, k| told.push((s, k)),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(done.project.takes[0].faces.as_ref().map(Vec::len), Some(1));
    assert_eq!(done.warnings.len(), 1, "{:?}", done.warnings);
    for stage in [Stage::Analyzing, Stage::Transcribing] {
        let k: Vec<f32> = told.iter().filter(|x| x.0 == stage).map(|x| x.1).collect();
        assert!(
            !k.is_empty() && k.is_sorted() && *k.last().unwrap() <= 1.0,
            "{stage:?} {k:?}"
        );
    }

    // Stopped while it looks.
    let cancel = AtomicBool::new(false);
    let stop = &mut |s, k: f32| {
        if s == Stage::Analyzing && k > 0.3 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let e = auto_edit(&dir, &p, &AutoRequest::default(), stop, &cancel).unwrap_err();
    assert_eq!(e.downcast_ref(), Some(&Error::Cancelled));

    std::fs::write(dir.resolve("take-1-camera.mp4"), "nada").unwrap();
    let done = edit(&dir, &p, &AutoRequest::default());
    assert_eq!(done.project.takes[0].faces, None);
    assert_eq!(done.warnings.len(), 1, "{:?}", done.warnings);
    assert!(done.warnings[0].starts_with("A câmera de “Gravação 1” não pôde ser centralizada no rosto: "));
    assert!(!done.project.zooms.is_empty());
    // It takes minutes, and nobody waits for what will not be used.
    let unused: [fn(&mut CameraStyle); 2] = [|c| c.enabled = false, |c| c.center_face = false];
    for change in unused {
        let mut p = p.clone();
        change(&mut p.camera);
        assert_eq!(edit(&dir, &p, &AutoRequest::default()).warnings, [""; 0]);
    }
}
