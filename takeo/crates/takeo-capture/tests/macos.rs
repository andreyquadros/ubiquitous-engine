//! On a real Mac. Everything but the last test runs without any permission.
#![cfg(target_os = "macos")]

use std::path::Path;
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
#[ignore = "needs screen recording permission"]
fn records_the_screen_for_two_seconds() {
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
