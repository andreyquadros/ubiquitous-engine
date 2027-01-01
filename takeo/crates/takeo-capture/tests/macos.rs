//! On a real Mac. Everything but the last tests runs without any permission.
#![cfg(target_os = "macos")]

mod common;

use common::{assert_recorded, tone, wait, Player};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use takeo_capture::*;
use takeo_core::geom::Rect;

fn config(dir: &Path, source: Source) -> RecordConfig {
    RecordConfig {
        source,
        fps: 30,
        camera: None,
        mic: None,
        system_audio: true,
        mind_system: true,
        dir: dir.into(),
        prefix: "take-1".into(),
        view: None,
    }
}

#[test]
fn displays_have_names_and_sizes() {
    let all = displays().unwrap();
    assert_eq!(all.iter().filter(|d| d.primary).count(), 1, "{all:?}");
    for d in &all {
        assert!(!d.name.is_empty() && d.width >= 640 && d.height >= 480, "{d:?}");
        assert!((d.bounds.w * d.scale - d.width as f32).abs() < 2.0, "{d:?}");
    }
    let main = all.iter().find(|d| d.primary).unwrap();
    assert_eq!((main.bounds.x, main.bounds.y), (0.0, 0.0));
}

#[test]
fn devices_and_permissions_can_be_asked_at_any_time() {
    for list in [cameras().unwrap(), microphones().unwrap()] {
        assert!(list.iter().filter(|d| d.default).count() <= 1);
        assert!(list.iter().all(|d| !d.id.is_empty()));
    }
    for p in [
        Permission::Screen,
        Permission::Camera,
        Permission::Microphone,
        Permission::Input,
    ] {
        assert_eq!(permission(p), permission(p));
    }
    match windows() {
        Ok(w) => assert!(w.iter().all(|w| !w.title.trim().is_empty() && w.bounds.w > 0.0)),
        Err(e) => assert!(matches!(e, CaptureError::Permission(Permission::Screen)), "{e}"),
    }
}

#[test]
fn sources_that_do_not_exist_are_errors_and_leave_no_files() {
    let dir = tempfile::tempdir().unwrap();
    for s in [
        Source::Display(987_654_321),
        Source::Display(u64::MAX),
        Source::Window(u64::MAX),
        Source::Region {
            display: 987_654_321,
            rect: Rect::UNIT,
        },
    ] {
        let expected = |e: &CaptureError| {
            matches!(
                e,
                CaptureError::SourceGone | CaptureError::Permission(Permission::Screen)
            )
        };
        let e = thumbnail(&s, 200).unwrap_err();
        assert!(expected(&e), "{s:?}: {e}");
        let e = start(config(dir.path(), s.clone())).err().unwrap();
        assert!(expected(&e), "{s:?}: {e}");
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_camera_that_does_not_exist_is_an_error_and_shows_nothing() {
    let view = CameraView::default();
    view.show(1, 1, vec![9; 4]);
    let e = preview_camera("nada", view.clone()).err().unwrap();
    let expected = matches!(
        e,
        CaptureError::Device(_) | CaptureError::Permission(Permission::Camera)
    );
    assert!(expected, "{e}");
    assert!(view.latest().is_none(), "nobody films that face any more");
}

/// Twice, because a recording opens the camera right after its preview.
#[test]
fn a_camera_is_seen_while_it_is_open() {
    let camera = cameras().unwrap().into_iter().next();
    let Some(camera) = camera.filter(|_| permission(Permission::Camera) == PermissionState::Granted) else {
        eprintln!("SKIPPED: no camera, or no permission to use it");
        return;
    };
    for _ in 0..2 {
        let view = CameraView::default();
        let from = Instant::now();
        let preview = preview_camera(&camera.id, view.clone()).unwrap();
        let first = view.latest().unwrap();
        println!(
            "{camera:?}: {}x{} after {:?}",
            first.width,
            first.height,
            from.elapsed()
        );
        assert!(first.width.max(first.height) <= 640);
        std::thread::sleep(Duration::from_secs(1));
        assert!(view.latest().unwrap().number > first.number);
        let from = Instant::now();
        drop(preview);
        println!("closed in {:?}", from.elapsed());
        let last = view.latest().unwrap().number;
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(view.latest().unwrap().number, last);
    }
}

#[test]
fn the_sound_of_the_computer_has_a_level() {
    match listen_system() {
        Ok(l) => {
            std::thread::sleep(Duration::from_millis(500));
            assert!((0.0..=1.0).contains(&l.level()));
        }
        // The machines of CI may have no sound at all.
        Err(e) => eprintln!("SKIPPED: {e}"),
    }
}

/// There is one computer to hear.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|p| p.into_inner())
}

#[test]
#[ignore = "needs screen recording permission and plays a sound"]
fn a_sound_moves_the_level() {
    let _one = alone();
    let system = listen_system().unwrap();
    let mut sound = std::process::Command::new("afplay")
        .arg("/System/Library/Sounds/Ping.aiff")
        .spawn()
        .unwrap();
    let mut peak = 0f32;
    while sound.try_wait().unwrap().is_none() {
        peak = peak.max(system.level());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(peak > 0.01, "{peak}");
    std::thread::sleep(Duration::from_secs(2));
    assert!(system.level() < 0.01, "{}", system.level());
}

#[test]
#[ignore = "needs screen recording permission and plays a sound"]
fn what_plays_is_noticed_and_recorded_from_the_moment_it_is_turned_on() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let main = displays().unwrap().into_iter().find(|d| d.primary).unwrap();
    let mut r = start(RecordConfig {
        system_audio: false,
        ..config(dir.path(), Source::Display(main.id))
    })
    .unwrap();
    // A camera that is not there changes nothing.
    match r.add(Extra::Camera("nada".into())) {
        Ok(()) => drop(wait(&*r, "no camera", |s| {
            s.warnings.iter().any(|w| w.starts_with("a câmera não ligou"))
        })),
        Err(e) => assert!(matches!(e, CaptureError::Permission(Permission::Camera)), "{e}"),
    }
    assert_eq!(r.status().parts, Parts::default());

    let file = dir.path().join("tone.wav");
    std::fs::write(&file, tone(60)).unwrap();
    let play = std::process::Command::new("afplay").arg(&file).spawn();
    let _playing = Player(play.unwrap());
    wait(&*r, "it plays", |s| s.missing == [Missing::Playing]);
    r.add(Extra::System).unwrap();
    let on = wait(&*r, "it is recorded", |s| s.parts.system);
    std::thread::sleep(Duration::from_secs(2));
    let s = r.status();
    assert!(s.missing.is_empty() && s.failure.is_none(), "{s:?}");
    let take = r.stop().unwrap();
    assert_recorded(dir.path(), &take, on);
}

#[test]
#[ignore = "needs screen recording permission"]
fn records_the_screen_for_two_seconds() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let main = displays().unwrap().into_iter().find(|d| d.primary).unwrap();
    let (w, h, px) = thumbnail(&Source::Display(main.id), 320).unwrap();
    assert!(w.max(h) == 320 && px.len() == (w * h * 4) as usize);
    assert!(px.chunks(4).all(|p| p[3] == 255));

    let mut r = start(config(dir.path(), Source::Display(main.id))).unwrap();
    let from = Instant::now();
    std::thread::sleep(Duration::from_secs(1));
    r.mark();
    r.pause().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    r.resume().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let s = r.status();
    assert_eq!(s.failure, None);
    assert!(s.frames > 0, "{s:?}");
    // Before stopping, which waits for the files to be finished.
    let real = from.elapsed().as_micros() as i64 - 500_000;
    let take = r.stop().unwrap();
    assert!((take.duration - real).abs() < 400_000, "{} {real}", take.duration);

    let i = takeo_media::probe(&dir.path().join(&take.screen.path)).unwrap();
    assert_eq!((i.width, i.height), (take.width, take.height));
    assert!((i.duration - take.duration).abs() < 50_000, "{}", i.duration);
    assert!(i.width >= 640 && !i.has_audio);
    let json = std::fs::read(dir.path().join(take.telemetry.unwrap())).unwrap();
    let t: takeo_core::telemetry::Telemetry = serde_json::from_slice(&json).unwrap();
    assert!(!t.cursor.is_empty() && t.marks.len() == 1);

    // A quarter of the screen, twice in a row: everything was released the first time.
    let rect = Rect::new(0.25, 0.25, 0.5, 0.5);
    let r = start(config(
        dir.path(),
        Source::Region {
            display: main.id,
            rect,
        },
    ))
    .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let half = r.stop().unwrap();
    assert!(half.width.abs_diff(take.width / 2) <= 2 && half.height.abs_diff(take.height / 2) <= 2);
}
