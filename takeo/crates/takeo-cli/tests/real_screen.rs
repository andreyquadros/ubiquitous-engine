//! The whole product on the screen of this computer: it is recorded, edited and exported, and what comes out is looked
//! at. For the machines that build the installers, where a pointer that moves alone disturbs nobody.
//!
//! `TAKEO_TEST_KEEP=<folder>` leaves pictures of it there.
#![cfg(any(target_os = "macos", target_os = "windows"))]

use std::path::Path;
use std::process::Command;
use takeo_core::telemetry::Telemetry;
use takeo_core::time::{Us, MS, SEC};
use takeo_engine::ProjectDir;
use takeo_media::{convert::nv12_to_rgba, open_video, DecodeOptions};

/// The helper that clicks takes some seconds to start, and nothing comes closer at the very end of a video.
const LENGTH: Us = 14 * SEC;
type Picture = (u32, u32, Vec<u8>);

fn run(args: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_takeo"))
        .args(args)
        .output()
        .unwrap();
    println!("takeo {}", args.join(" "));
    for s in [out.stdout, out.stderr] {
        // The progress is drawn over itself: only its last state is worth reading.
        for l in String::from_utf8_lossy(&s).lines() {
            println!("  {}", l.rsplit('\r').next().unwrap_or_default());
        }
    }
    assert!(out.status.success(), "{:?}", out.status);
}

/// What a person would do meanwhile: goes to a place, clicks there twice and hears something.
#[cfg(target_os = "macos")]
fn hand() -> Command {
    const MOVES: &str = "
        ObjC.import('CoreGraphics');
        const post = (kind, x, y) => $.CGEventPost($.kCGHIDEventTap,
            $.CGEventCreateMouseEvent($(), kind, $.CGPointMake(x, y), $.kCGMouseButtonLeft));
        delay(3);
        for (let i = 0; i <= 40; i++) { post($.kCGEventMouseMoved, 200 + i * 5, 200 + i * 4); delay(0.02); }
        for (let i = 0; i < 2; i++) {
            post($.kCGEventLeftMouseDown, 400, 360); delay(0.06);
            post($.kCGEventLeftMouseUp, 400, 360); delay(0.7);
        }";
    let mut c = Command::new("sh");
    c.args([
        "-c",
        "(sleep 3; afplay /System/Library/Sounds/Submarine.aiff) & osascript -l JavaScript -e \"$0\"; wait",
        MOVES,
    ]);
    c
}
#[cfg(target_os = "windows")]
fn hand() -> Command {
    const MOVES: &str = "
        Add-Type -Namespace T -Name U -MemberDefinition '
            [DllImport(\"user32.dll\")] public static extern bool SetCursorPos(int x, int y);
            [DllImport(\"user32.dll\")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);'
        Start-Sleep 2
        0..40 | % { [void][T.U]::SetCursorPos(200 + $_ * 5, 200 + $_ * 4); Start-Sleep -Milliseconds 20 }
        0..1 | % {
            [T.U]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60
            [T.U]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 700
        }";
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-Command", MOVES]);
    c
}

/// The picture at `t`, 960 pixels wide at most.
fn look(file: &Path, t: Us) -> Picture {
    let mut v = open_video(file, DecodeOptions { max_size: Some(960) }).unwrap();
    v.seek(t).unwrap();
    let f = v.next_frame().unwrap().expect("a picture there");
    (f.width, f.height, nv12_to_rgba(&f).unwrap())
}
fn keep(name: &str, (w, h, px): &Picture) {
    if let Some(to) = std::env::var_os("TAKEO_TEST_KEEP") {
        std::fs::create_dir_all(&to).unwrap();
        let rgb: Vec<u8> = px.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let to = Path::new(&to).join(name);
        image::save_buffer(to, &rgb, *w, *h, image::ColorType::Rgb8).unwrap();
    }
}
/// How bright each of the 256 parts of the picture is, whatever its size.
fn parts((w, h, px): &Picture) -> Vec<f32> {
    let mut sum = vec![(0.0, 0.0f32); 256];
    for (i, p) in px.chunks(4).enumerate() {
        let (x, y) = (i % *w as usize, i / *w as usize);
        let s = &mut sum[y * 16 / *h as usize * 16 + x * 16 / *w as usize];
        s.0 += p[0] as f32 * 0.3 + p[1] as f32 * 0.59 + p[2] as f32 * 0.11;
        s.1 += 1.0;
    }
    sum.iter().map(|(a, n)| a / n).collect()
}

#[test]
#[ignore = "records the screen of this computer and moves its pointer"]
fn this_screen_becomes_an_edited_video() {
    let tmp = tempfile::tempdir().unwrap();
    let all = takeo_capture::displays().unwrap();
    let main = all.iter().find(|d| d.primary).unwrap();
    let real = takeo_capture::thumbnail(&takeo_capture::Source::Display(main.id), 960).unwrap();
    keep("1-screen.jpg", &real);

    let mut hand = hand().spawn().unwrap();
    let seconds = (LENGTH / SEC).to_string();
    let mut args = vec!["record", "--duration", &seconds, "--fps", "30", "--system-audio"];
    args.extend(["--name", "Ensaio", "--out", tmp.path().to_str().unwrap()]);
    if takeo_capture::microphones().is_ok_and(|m| !m.is_empty()) {
        args.extend(["--mic", "default"]);
    }
    run(&args);
    hand.wait().unwrap();

    let (dir, p) = ProjectDir::open(&tmp.path().join("Ensaio.takeo")).unwrap();
    let take = &p.takes[0];
    println!("{take:?}");
    assert!((take.duration - LENGTH).abs() < 700 * MS, "{}", take.duration);
    let seen = look(&dir.resolve(&take.screen.path), take.duration / 4);
    keep("2-recorded.jpg", &seen);
    let other = parts(&real)
        .iter()
        .zip(parts(&seen))
        .filter(|(a, b)| (*a - b).abs() > 25.0)
        .count();
    assert!(
        other < 32,
        "{other} of the 256 parts are not what the screen shows"
    );
    let json = std::fs::read(dir.resolve(take.telemetry.as_ref().unwrap())).unwrap();
    let t: Telemetry = serde_json::from_slice(&json).unwrap();
    println!("{} places of the pointer, {:?}", t.cursor.len(), t.clicks);
    assert!(t.cursor.len() > 20 && t.clicks.len() == 2);
    #[cfg(target_os = "macos")]
    {
        let sound = &take.system.as_ref().expect("the sound of the computer").path;
        let sound = takeo_media::decode_audio(&dir.resolve(sound)).unwrap();
        let peak = sound.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        assert!(peak > 0.02, "what was played is not there: {peak}");
    }

    let project = dir.dir.to_str().unwrap();
    let video = tmp.path().join("pronto.mp4");
    run(&["edit", project, "--transcribe", "off"]);
    let mut args = vec!["export", project, "--resolution", "1080", "--fps", "30"];
    args.extend(["--out", video.to_str().unwrap()]);
    run(&args);
    let (_, p) = ProjectDir::open(&dir.dir).unwrap();
    assert!(!p.zooms.is_empty(), "nothing comes closer to the clicks");
    let info = takeo_media::probe(&video).unwrap();
    println!("{info:?}");
    // A machine without a sound device records none, and the video has no empty track because of it.
    let heard = take.mic.is_some() || take.system.is_some();
    assert_eq!((info.width.min(info.height), info.has_audio), (1080, heard));
    let length = takeo_core::timeline::TimelineMap::new(&p).duration;
    assert!(
        (info.duration - length).abs() < 50 * MS,
        "{} {length}",
        info.duration
    );
    for i in 1..4 {
        let f = look(&video, length * i / 4);
        keep(&format!("3-ready-{i}.jpg"), &f);
        let all = parts(&f);
        let (low, high) = all
            .iter()
            .fold((255.0f32, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(high - low > 20.0, "picture {i} is empty");
    }
}
