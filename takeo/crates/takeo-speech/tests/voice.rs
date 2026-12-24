//! Real speech through the real worker. This program is its own worker, hence the `main` of its own.
//!
//! Needs a model. `TAKEO_SPEECH_MODELS` names a folder with `ggml-base-q5_1.bin` (60 MB); with
//! `TAKEO_SPEECH_DOWNLOAD=1` it is downloaded there first, which also tests the real address. Without the variable
//! the test is skipped, and says so.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_core::model::Transcript;
use takeo_speech::{download, installed, transcribe, SpeechError};

const MODEL: &str = "base-q5_1";
const RATE: usize = 16_000;

fn main() {
    if let Some(code) = takeo_speech::worker_main(std::env::args_os()) {
        std::process::exit(code);
    }
    // `cargo test -- --list` and filters of other test programs.
    if std::env::args().skip(1).any(|a| a == "--list") {
        return;
    }
    let Some(dir) = std::env::var_os("TAKEO_SPEECH_MODELS").map(PathBuf::from) else {
        println!("voice: SKIPPED, TAKEO_SPEECH_MODELS is not set");
        return;
    };
    if std::env::var_os("TAKEO_SPEECH_DOWNLOAD").is_some_and(|v| v == "1") {
        let t = Instant::now();
        download(&dir, MODEL, &mut |_, _| {}, &AtomicBool::new(false)).expect("download of the model");
        println!("download: {:.1?}", t.elapsed());
    }
    let model = installed(&dir, MODEL).expect("ggml-base-q5_1.bin in TAKEO_SPEECH_MODELS");
    let voice = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/pt.wav"));

    let tests: [(&str, &dyn Fn()); 5] = [
        ("portuguese", &|| portuguese(&model, &voice)),
        ("silence_has_no_words", &|| silence_has_no_words(&model)),
        ("long_recordings_do_not_drift", &|| {
            long_recordings_do_not_drift(&model, &voice)
        }),
        ("cancel", &|| cancel(&model, &voice)),
        ("synthetic_voice", &|| synthetic_voice(&model)),
    ];
    for (name, test) in tests {
        let t = Instant::now();
        test();
        println!("voice::{name}: ok ({:.1?})", t.elapsed());
    }
}

fn read(path: &Path) -> Vec<f32> {
    let mut r = hound::WavReader::open(path).unwrap();
    assert_eq!((r.spec().sample_rate, r.spec().channels), (RATE as u32, 1));
    r.samples::<i16>()
        .map(|v| f32::from(v.unwrap()) / 32768.0)
        .collect()
}
fn run(model: &Path, samples: &[f32], lang: Option<&str>) -> Transcript {
    let mut seen = vec![];
    let t = transcribe(
        model,
        samples,
        lang,
        &mut |p| seen.push(p),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(seen.windows(2).all(|w| w[0] < w[1]) && seen.iter().all(|p| (0.0..=1.0).contains(p)));
    let end = samples.len() as i64 * 1_000_000 / RATE as i64;
    for w in &t.words {
        assert!(0 <= w.start && w.start < w.end && w.end <= end, "{w:?}");
        assert!(!w.text.is_empty() && w.text.trim() == w.text, "{w:?}");
    }
    assert!(t.words.windows(2).all(|w| w[0].end <= w[1].start));
    t
}
fn plain(t: &Transcript) -> Vec<String> {
    t.words
        .iter()
        .map(|w| {
            w.text
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
                .to_lowercase()
        })
        .collect()
}

fn portuguese(model: &Path, voice: &[f32]) {
    let start = Instant::now();
    let t = run(model, voice, None);
    // A build without optimisation or with too many threads takes minutes. On macOS the time may include the wait
    // for a virtual graphics card that does not answer.
    if !cfg!(target_os = "macos") {
        assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
    }
    assert_eq!(t.lang, "pt");
    let expected = [
        "uma", "raposa", "velha", "não", "consegue", "aprender", "nenhum", "ofício",
    ];
    assert_eq!(plain(&t), expected, "{t:?}");
    // As timed by another recogniser, in milliseconds.
    let other = [480, 700, 1180, 1630, 1820, 2340, 2820, 3170];
    for (w, o) in t.words.iter().zip(other) {
        assert!((w.start / 1000 - o).abs() < 250, "{w:?}, expected at {o} ms");
    }
    assert!(t.words[7].ends_segment && !t.words[3].ends_segment);
}

fn silence_has_no_words(model: &Path) {
    let mut seed = 1u32;
    let mut noise = |level: f32| -> Vec<f32> {
        (0..40 * RATE)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed as f32 / u32::MAX as f32 - 0.5) * level
            })
            .collect()
    };
    for samples in [
        vec![],
        vec![0.0; 10],
        vec![0.0; 40 * RATE],
        noise(0.005),
        noise(0.3),
        vec![f32::NAN; RATE],
    ] {
        assert_eq!(run(model, &samples, Some("pt-BR")).words, []);
        assert_eq!(run(model, &samples, None).words, []);
    }
}

/// The same sentence at known places of five minutes with long pauses.
fn long_recordings_do_not_drift(model: &Path, voice: &[f32]) {
    let places: Vec<usize> = (0..12).map(|i| i * 25 * RATE + (i * i * 977)).collect();
    let mut samples = vec![0.0; 300 * RATE];
    for p in &places {
        samples[*p..p + voice.len()].copy_from_slice(voice);
    }
    let t = run(model, &samples, Some("pt"));
    let alone = run(model, voice, Some("pt"));
    let text = plain(&t);
    // The same sentence so many times confuses Whisper about its middle and its end, not about its beginning.
    for (word, before) in [("uma", 40_000), ("raposa", 250_000)] {
        let find = |t: &Transcript, text: &[String]| -> Vec<i64> {
            let at = text.iter().zip(&t.words).filter(|(x, _)| *x == word);
            at.map(|(_, w)| w.start).collect()
        };
        let (found, first) = (find(&t, &text), find(&alone, &plain(&alone))[0]);
        assert_eq!(found.len(), places.len(), "{text:?}");
        for (f, p) in found.iter().zip(&places) {
            let expected = first + *p as i64 * 1_000_000 / RATE as i64;
            assert!((f - expected).abs() < before, "{word} at {f}, not at {expected}");
        }
    }
    let ends = t.words.iter().filter(|w| w.ends_segment).count();
    assert_eq!(ends, places.len(), "{text:?}");
}

fn cancel(model: &Path, voice: &[f32]) {
    let samples = voice.repeat(60);
    let flag = Arc::new(AtomicBool::new(false));
    let f = flag.clone();
    let asked = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(2500));
        f.store(true, Ordering::Relaxed);
        Instant::now()
    });
    let r = transcribe(model, &samples, Some("pt"), &mut |_| {}, &flag);
    assert!(matches!(r, Err(SpeechError::Cancelled)), "{r:?}");
    assert!(asked.join().unwrap().elapsed() < Duration::from_secs(1));
}

/// Another language, with the hesitation that only the prompt of `engine.rs` brings back.
fn synthetic_voice(model: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("v.wav");
    let text = "So, um, welcome to this short tutorial. First, open the settings page. \
                Then choose the output folder. Finally, um, press the export button and wait for the video.";
    let made = Command::new("flite")
        .args(["-voice", "slt", "-t", text, "-o"])
        .arg(&wav)
        .status();
    if !made.is_ok_and(|s| s.success()) {
        println!("voice::synthetic_voice: SKIPPED, flite is not installed");
        return;
    }
    let t = run(model, &read(&wav), None);
    assert_eq!(t.lang, "en");
    let heard = plain(&t);
    let expected: Vec<String> = text
        .split_whitespace()
        .map(|w| w.trim_matches(['.', ',']).to_lowercase())
        .collect();
    let right = expected.iter().filter(|w| heard.contains(w)).count();
    assert!(right * 10 >= expected.len() * 9, "{heard:?}");
    assert!(heard.contains(&"um".to_string()), "{heard:?}");
}
