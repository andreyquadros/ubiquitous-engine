//! Progress on one line of the terminal, or now and then when the output goes to a file.

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

static OPEN: AtomicBool = AtomicBool::new(false);
static TENTH: AtomicI32 = AtomicI32::new(-1);

pub fn progress(what: &str, k: f32, extra: &str) {
    let k = if k.is_finite() { k.clamp(0.0, 1.0) } else { 0.0 };
    let percent = (k * 100.0).floor() as i32;
    let mut err = std::io::stderr().lock();
    // A closed terminal is no reason to stop working.
    let _ = if err.is_terminal() {
        OPEN.store(true, Ordering::Relaxed);
        write!(err, "\r\x1b[2K{what}: {percent}% {extra}").and_then(|_| err.flush())
    } else if TENTH.swap(percent / 10, Ordering::Relaxed) != percent / 10 {
        writeln!(err, "{what}: {percent}% {extra}")
    } else {
        Ok(())
    };
}
/// Leaves the last progress on the screen and starts a new line.
pub fn end_line() {
    TENTH.store(-1, Ordering::Relaxed);
    if OPEN.swap(false, Ordering::Relaxed) {
        eprintln!();
    }
}
pub fn clock(us: i64) -> String {
    let s = us.max(0) / 1_000_000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock() {
        assert_eq!(super::clock(61_900_000), "1:01");
        assert_eq!(super::clock(3_725_000_000), "1:02:05");
        assert_eq!(super::clock(-5), "0:00");
    }
}
