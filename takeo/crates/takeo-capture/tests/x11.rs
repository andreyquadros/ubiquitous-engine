//! Records a real X11 screen. Needs `Xvfb` and `ffmpeg`; run by CI, skipped where they are missing.
#![cfg(target_os = "linux")]
use std::process::Command;
use std::time::{Duration, Instant};
use takeo_capture::*;

#[test]
fn records_pauses_and_returns_a_take() {
    let Ok(mut x) = Command::new("Xvfb")
        .args([":97", "-screen", "0", "640x360x24", "-noreset"])
        .spawn()
    else {
        eprintln!("skipped: no Xvfb");
        return;
    };
    std::thread::sleep(Duration::from_millis(800));
    std::env::set_var("DISPLAY", ":97");
    let dir = tempfile::tempdir().unwrap();
    let r = std::panic::catch_unwind(|| {
        assert_eq!(displays().unwrap()[0].width, 640);
        assert_eq!(
            thumbnail(&Source::Display(0), 320).unwrap().2.len(),
            320 * 180 * 4
        );
        let view = CameraView::default();
        let camera = cameras().unwrap()[0].id.clone();
        let number = || view.latest().unwrap().number;
        let preview = preview_camera(&camera, view.clone()).unwrap();
        let first = view.latest().unwrap();
        assert_eq!((first.width, first.height), (640, 360));
        // The corner of the test card is red.
        let (at, red) = (640 * 300 * 4, [255, 0, 0, 255]);
        assert!(first.rgba[at..at + 4]
            .iter()
            .zip(red)
            .all(|(a, b)| a.abs_diff(b) < 9));
        drop(preview);
        let last = number();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(
            number(),
            last,
            "the last picture stays while the camera changes hands"
        );
        let mut rec = start(RecordConfig {
            source: Source::Display(0),
            fps: 30,
            camera: Some(camera),
            mic: None,
            system_audio: false,
            dir: dir.path().into(),
            prefix: "take-1".into(),
            view: Some(view.clone()),
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(1000));
        rec.pause().unwrap();
        let paused = number();
        std::thread::sleep(Duration::from_millis(800));
        // Longer on a computer that is busy with other things.
        let from = Instant::now();
        while number() <= paused + 5 {
            assert!(
                from.elapsed().as_secs() < 5,
                "people see themselves also in a pause"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        rec.resume().unwrap();
        rec.mark();
        std::thread::sleep(Duration::from_millis(500));
        rec.stop().unwrap()
    });
    let _ = x.kill();
    let _ = x.wait();
    let take = r.unwrap();
    assert!(
        (1_300_000..2_100_000).contains(&take.duration),
        "{}",
        take.duration
    );
    assert!(dir.path().join(&take.screen.path).exists());
    let tel: takeo_core::telemetry::Telemetry =
        serde_json::from_slice(&std::fs::read(dir.path().join(take.telemetry.unwrap())).unwrap()).unwrap();
    assert_eq!(tel.marks.len(), 1);
    assert!(!tel.cursor.is_empty());
}
