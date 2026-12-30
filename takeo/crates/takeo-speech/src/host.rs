//! The side of the app: starts the worker, listens to it, stops it and survives it.

use crate::engine::Job;
use crate::worker::{Event, ARGUMENT, READY};
use crate::{Result, SpeechError};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use takeo_core::model::Transcript;

/// MIT, Silero Team; as converted by whisper.cpp. See `assets/README.md`.
const VAD: &[u8] = include_bytes!("../assets/ggml-silero-v6.2.0.bin");
const GPU: bool = cfg!(target_os = "macos");
/// A graphics card that says nothing for this long is stuck. The first use compiles its programs, which is slow.
const STUCK: Duration = Duration::from_secs(240);

/// `samples`: 16 kHz mono. `lang` `None` detects the language. Word times are in the time of `samples`.
/// `progress` goes from 0 to 1.
///
/// Blocks for as long as it takes. Silence gives a transcript without words, not an error.
pub fn transcribe(
    model: &Path,
    samples: &[f32],
    lang: Option<&str>,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Transcript> {
    if !READY.load(Ordering::Relaxed) {
        return Err(SpeechError::Engine(
            "este programa não chamou takeo_speech::worker_main ao iniciar".into(),
        ));
    }
    if !model.is_file() {
        let name = model.file_name().unwrap_or(model.as_os_str());
        return Err(SpeechError::ModelMissing(name.to_string_lossy().into_owned()));
    }
    if !cpu_ok() {
        return Err(SpeechError::Engine(
            "o processador deste computador não tem as instruções AVX2 que a transcrição local exige; \
             use a transcrição por serviço de IA"
                .into(),
        ));
    }
    let dir = tempfile::Builder::new().prefix("takeo-speech-").tempdir()?;
    let mut job = Job {
        model: model.to_path_buf(),
        vad: dir.path().join("vad.bin"),
        samples: dir.path().join("samples.f32"),
        lang: lang.map(str::to_string),
        gpu: GPU,
        // ggml's threads wait by spinning: when they are as many as the cores and anything else runs, each step waits
        // for a thread that was taken off its core, and the whole thing gets ten times slower.
        threads: (num_cpus::get_physical() / 2).clamp(1, 8),
    };
    std::fs::write(&job.vad, VAD)?;
    save(&job.samples, samples, cancel)?;
    let program = std::env::current_exe()?;
    let start = || {
        let mut c = Command::new(&program);
        c.arg(ARGUMENT);
        c
    };

    let mut best = 0.0;
    // The second attempt starts from nothing, but the bar does not go back.
    let mut forward = |p: f32| {
        if p > best {
            best = p.min(1.0);
            progress(best);
        }
    };
    if job.gpu {
        match supervise(start(), &job, STUCK, &mut forward, cancel) {
            Err(SpeechError::Engine(e)) => {
                tracing::warn!(error = e, "transcription on the GPU failed; trying the processor");
                job.gpu = false;
            }
            done => return done,
        }
    }
    supervise(start(), &job, Duration::MAX, &mut forward, cancel)
}

/// Every processor since 2013-2015, except some cheap Celeron, Pentium and Atom. Keep in step with `whisper.cmake`.
fn cpu_ok() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        is_x86_feature_detected!("avx2")
            && is_x86_feature_detected!("fma")
            && is_x86_feature_detected!("f16c")
            && is_x86_feature_detected!("bmi2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    true
}

fn save(path: &Path, samples: &[f32], cancel: &AtomicBool) -> Result<()> {
    let mut f = BufWriter::with_capacity(1 << 20, File::create(path)?);
    for part in samples.chunks(1 << 20) {
        if cancel.load(Ordering::Relaxed) {
            return Err(SpeechError::Cancelled);
        }
        for v in part {
            // One NaN would spread to the whole window.
            let v = if v.is_finite() { *v } else { 0.0 };
            f.write_all(&v.to_le_bytes())?;
        }
    }
    f.into_inner().map_err(|e| e.into_error())?;
    Ok(())
}

/// Whatever happens here, the process does not outlive the call.
struct Reaped(Child);
impl Drop for Reaped {
    fn drop(&mut self) {
        // It may have ended by itself; both calls only fail then.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn supervise(
    mut program: Command,
    job: &Job,
    stuck: Duration,
    progress: &mut dyn FnMut(f32),
    cancel: &AtomicBool,
) -> Result<Transcript> {
    if cancel.load(Ordering::Relaxed) {
        return Err(SpeechError::Cancelled);
    }
    let mut line = serde_json::to_string(job)
        .map_err(|_| SpeechError::Engine("o caminho do modelo de voz tem caracteres inválidos".into()))?;
    line.push('\n');
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        program.creation_flags(BELOW_NORMAL_PRIORITY_CLASS | CREATE_NO_WINDOW);
    }
    let mut child = Reaped(
        program
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    );
    let pipes = (child.0.stdin.take(), child.0.stdout.take(), child.0.stderr.take());
    let (Some(mut stdin), Some(stdout), Some(stderr)) = pipes else {
        return Err(SpeechError::Engine(
            "o processo de transcrição não respondeu".into(),
        ));
    };
    std::thread::Builder::new()
        .name("takeo-speech-log".into())
        .spawn(move || {
            each_line(stderr, |l| {
                tracing::debug!(target: "takeo_speech::worker", "{}", String::from_utf8_lossy(l).trim_end());
                true
            })
        })?;
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("takeo-speech-events".into())
        .spawn(move || {
            each_line(stdout, |l| match serde_json::from_slice::<Event>(l) {
                Ok(e) => tx.send(e).is_ok(),
                // A library that prints is not a reason to fail.
                Err(_) => true,
            })
        })?;
    // If it already died, the end of its output tells.
    let _ = stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush());

    let mut heard = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(SpeechError::Cancelled);
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(Event::Progress(p)) => {
                heard = Instant::now();
                progress(p);
            }
            Ok(Event::Done(t)) => return Ok(t),
            Ok(Event::Failed(e)) => return Err(SpeechError::Engine(e)),
            Err(mpsc::RecvTimeoutError::Timeout) if heard.elapsed() > stuck => {
                return Err(SpeechError::Engine("a transcrição parou de responder".into()));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                // Its output ended, so it is ending too; `kill` covers a process that only closed the output.
                std::thread::sleep(Duration::from_millis(50));
                let _ = child.0.kill();
                let status = child.0.wait()?;
                return Err(SpeechError::Engine(format!(
                    "a transcrição foi interrompida por uma falha interna ({status})"
                )));
            }
        }
    }
}

/// Until the end of the stream or until `f` has had enough.
fn each_line(r: impl std::io::Read, mut f: impl FnMut(&[u8]) -> bool) {
    let (mut r, mut line) = (BufReader::new(r), vec![]);
    while matches!(r.read_until(b'\n', &mut line), Ok(n) if n > 0) {
        if !f(&line) {
            break;
        }
        line.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use takeo_core::model::Word;

    /// Not a test: what the tests below start in the place of the worker.
    #[test]
    fn pretend_worker() {
        let Ok(kind) = std::env::var("TAKEO_PRETEND") else {
            return;
        };
        let say = |t: &str| {
            let mut o = std::io::stdout().lock();
            o.write_all(format!("\n{t}\n").as_bytes()).unwrap();
            o.flush().unwrap();
        };
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        let job: Job = serde_json::from_str(&line).unwrap();
        say("ggml: loading...");
        say(r#"{"progress":0.25}"#);
        match kind.as_str() {
            "works" => {
                let t = Transcript {
                    lang: job.lang.unwrap(),
                    words: vec![Word::new("maçã", 0, 1)],
                };
                say(&serde_json::to_string(&Event::Done(t)).unwrap());
                // ggml aborting while it cleans up is no longer a problem.
                std::process::abort();
            }
            "aborts" => std::process::abort(),
            "fails" => say(r#"{"failed":"sem memória"}"#),
            _ => {}
        }
        std::thread::sleep(Duration::from_secs(60));
    }

    fn pretend(kind: &str, stuck: Duration, cancel: &AtomicBool) -> (Result<Transcript>, Vec<f32>) {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["host::tests::pretend_worker", "--exact", "--nocapture"])
            .env("TAKEO_PRETEND", kind);
        let job = Job {
            model: PathBuf::from("C:\\Users\\João\\m.bin"),
            vad: PathBuf::new(),
            samples: PathBuf::new(),
            lang: Some("pt".into()),
            gpu: false,
            threads: 1,
        };
        let mut seen = vec![];
        let r = supervise(c, &job, stuck, &mut |p| seen.push(p), cancel);
        (r, seen)
    }

    #[test]
    fn the_result_arrives_in_spite_of_noise_and_of_a_crash_at_the_end() {
        let (r, seen) = pretend("works", Duration::MAX, &AtomicBool::new(false));
        let t = r.unwrap();
        assert_eq!((t.lang.as_str(), t.words[0].text.as_str()), ("pt", "maçã"));
        assert_eq!(seen, [0.25]);
    }

    #[test]
    fn a_crash_is_an_error_and_not_the_end_of_the_app() {
        let (r, _) = pretend("aborts", Duration::MAX, &AtomicBool::new(false));
        assert!(
            matches!(&r, Err(SpeechError::Engine(e)) if e.contains("falha interna")),
            "{r:?}"
        );
        let (r, _) = pretend("fails", Duration::MAX, &AtomicBool::new(false));
        assert!(
            matches!(&r, Err(SpeechError::Engine(e)) if e == "sem memória"),
            "{r:?}"
        );
    }

    #[test]
    fn a_stuck_worker_is_left() {
        let t = Instant::now();
        let (r, _) = pretend("sleeps", Duration::from_secs(2), &AtomicBool::new(false));
        assert!(
            matches!(&r, Err(SpeechError::Engine(e)) if e.contains("responder")),
            "{r:?}"
        );
        assert!(t.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_cancel_is_immediate() {
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let when = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            c.store(true, Ordering::Relaxed);
            Instant::now()
        });
        let (r, _) = pretend("sleeps", Duration::MAX, &cancel);
        assert!(matches!(r, Err(SpeechError::Cancelled)), "{r:?}");
        assert!(when.join().unwrap().elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn samples_are_saved_without_poison() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s");
        save(&p, &[0.5, f32::NAN, f32::INFINITY, -1.5], &AtomicBool::new(false)).unwrap();
        let b = std::fs::read(&p).unwrap();
        let v: Vec<_> = b
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        assert_eq!(v, [0.5, 0.0, 0.0, -1.5]);
    }

    #[test]
    fn a_program_without_the_worker_mode_is_not_started_again() {
        // No test here calls `worker_main`.
        let r = transcribe(Path::new("x"), &[], None, &mut |_| {}, &AtomicBool::new(false));
        assert!(
            matches!(&r, Err(SpeechError::Engine(e)) if e.contains("worker_main")),
            "{r:?}"
        );
    }
}
