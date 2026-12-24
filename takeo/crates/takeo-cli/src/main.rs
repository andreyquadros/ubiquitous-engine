//! `takeo`: the recorder and the editor without a window. For scripts, for tests and for checking a machine.

mod args;
mod commands;
mod doctor;
mod screen;

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

/// Raised by Ctrl+C. The first time stops tidily; the second, at once.
pub static STOP: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    // Transcribing runs in another copy of this program.
    if let Some(code) = takeo_speech::worker_main(std::env::args_os()) {
        std::process::exit(code);
    }
    let filter = tracing_subscriber::EnvFilter::try_from_env("TAKEO_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("error"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
    if let Err(e) = ctrlc::set_handler(|| {
        if STOP.swap(true, Ordering::Relaxed) {
            std::process::exit(130);
        }
    }) {
        eprintln!("aviso: Ctrl+C não vai encerrar de forma limpa ({e})");
    }
    let command = match args::parse(std::env::args_os().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("erro: {e}\nVeja “takeo --help”.");
            return ExitCode::from(2);
        }
    };
    match commands::run(command) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            screen::end_line();
            if e.downcast_ref() == Some(&takeo_engine::Error::Cancelled) {
                eprintln!("Cancelado.");
                return ExitCode::from(130);
            }
            eprintln!("erro: {e:#}");
            ExitCode::FAILURE
        }
    }
}
