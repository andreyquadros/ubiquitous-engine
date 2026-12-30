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
            mind_system: true,
            dir: dir.path().into(),
            prefix: "take-1".into(),
            view: Some(view.clone()),
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(1000));
        rec.pause().unwrap();
        let paused = number();
        std::thread::sleep(Duration::from_millis(800));
        // A computer that is compiling shows a few in a second.
        let from = Instant::now();
        while number() <= paused + 5 {
            assert!(
                from.elapsed() < Duration::from_secs(10),
                "people see themselves also in a pause"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        rec.resume().unwrap();
        rec.mark();
        assert!(rec.status().parts.camera && !rec.status().parts.mic);
        rec.add(Extra::Mic("voice".into())).unwrap();
        while !rec.status().parts.mic {
            std::thread::sleep(Duration::from_millis(5));
        }
        let turned_on = rec.status().elapsed;
        std::thread::sleep(Duration::from_millis(500));
        assert!(rec.status().mic_level > 0.0);
        (rec.stop().unwrap(), turned_on)
    });
    let _ = x.kill();
    let _ = x.wait();
    let (take, turned_on) = r.unwrap();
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
    // Forgotten at the start: its file begins when it was turned on.
    let mic = take.mic.unwrap();
    assert!(
        (mic.offset - turned_on).abs() < 250_000,
        "{} {turned_on}",
        mic.offset
    );
    let sound = std::fs::metadata(dir.path().join(&mic.path)).unwrap().len() as i64 - 44;
    let ends = mic.offset + sound * 1_000_000 / (48_000 * 4);
    assert!((ends - take.duration).abs() < 250_000, "{ends} {}", take.duration);
}
