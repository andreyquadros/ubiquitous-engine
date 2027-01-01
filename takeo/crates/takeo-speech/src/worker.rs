//! The process that runs Whisper: a line of JSON with the job on its standard input, lines of JSON with events on
//! its standard output. The input stays open while the parent lives.

use crate::engine::{run, Job};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::{BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use takeo_core::model::Transcript;

pub(crate) const ARGUMENT: &str = "--speech-worker";
/// This program knows how to be a worker. Starting a copy of one that does not would open the app again.
pub(crate) static READY: AtomicBool = AtomicBool::new(false);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Event {
    Progress(f32),
    Done(Transcript),
    Failed(String),
}

/// Hidden mode of the programs that transcribe. To be called first thing in `main`, before any window or log:
///
/// ```no_run
/// if let Some(code) = takeo_speech::worker_main(std::env::args_os()) {
///     std::process::exit(code);
/// }
/// ```
///
/// `None` in a normal run.
pub fn worker_main(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
    READY.store(true, Ordering::Relaxed);
    if args.into_iter().nth(1)? != ARGUMENT {
        return None;
    }
    die_quietly();
    let mut line = String::new();
    let job: Job = match std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| e.to_string())
        .and_then(|_| serde_json::from_str(&line).map_err(|e| e.to_string()))
    {
        Ok(j) => j,
        Err(e) => {
            eprintln!("{ARGUMENT}: {e}");
            return Some(2);
        }
    };
    follow_parent(&job);
    let event = match run(&job, &mut |p| emit(&Event::Progress(p))) {
        Ok(t) => Event::Done(t),
        Err(e) => Event::Failed(e),
    };
    emit(&event);
    Some(0)
}

fn emit(e: &Event) {
    let mut line = match serde_json::to_string(e) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    line.push('\n');
    let mut out = std::io::stdout().lock();
    if out.write_all(line.as_bytes()).and_then(|_| out.flush()).is_err() {
        // Nobody is listening any more.
        quit(0);
    }
}

/// If the app closes or crashes, the input ends: nobody wants the rest, and nobody else will delete the recording's
/// sound from the temporary folder.
fn follow_parent(job: &Job) {
    let folder = job.samples.parent().map(|p| p.to_path_buf());
    let files = [job.samples.clone(), job.vad.clone()];
    let watch = move || {
        let mut buf = [0; 256];
        while matches!(std::io::stdin().read(&mut buf), Ok(n) if n > 0) {}
        // They may be gone already: this also happens when the app is stopping this process.
        files.iter().for_each(|f| drop(std::fs::remove_file(f)));
        folder.iter().for_each(|f| drop(std::fs::remove_dir(f)));
        quit(0);
    };
    if let Err(e) = std::thread::Builder::new().name("parent".into()).spawn(watch) {
        eprintln!("{e}");
    }
}

/// Without the destructors of ggml, which may still be computing on other threads.
fn quit(code: i32) -> ! {
    // SAFETY: `_exit` has no preconditions.
    unsafe { libc::_exit(code) }
}

/// A crash here is expected and handled by the parent: the system must not announce to the person that the app
/// broke. The editor should also stay responsive while this process works.
fn die_quietly() {
    extern "C" fn die(signal: libc::c_int) {
        // As shells report it. `_exit` is safe inside a signal handler.
        quit(128 + signal)
    }
    #[cfg(unix)]
    const FATAL: [libc::c_int; 5] = [
        libc::SIGABRT,
        libc::SIGSEGV,
        libc::SIGBUS,
        libc::SIGILL,
        libc::SIGFPE,
    ];
    #[cfg(not(unix))]
    const FATAL: [libc::c_int; 4] = [libc::SIGABRT, libc::SIGSEGV, libc::SIGILL, libc::SIGFPE];
    for s in FATAL {
        // SAFETY: the handler only calls `_exit`, and nothing else in this process installs handlers.
        unsafe { libc::signal(s, die as extern "C" fn(libc::c_int) as libc::sighandler_t) };
    }
    #[cfg(unix)]
    // SAFETY: plain system call about this very process. If it fails the priority stays normal.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 5);
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Diagnostics::Debug::*;
        // SAFETY: only changes a flag of this process.
        unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    }
}
