//! A sound that plays while the screen is recorded without it.

use std::path::Path;
use std::process::Child;
use std::time::{Duration, Instant};
use takeo_capture::{RecordStatus, Recording};
use takeo_core::model::Take;
use takeo_core::time::{to_secs, Us};

const RATE: u32 = 48_000;

/// So many seconds of 440 Hz, as a WAV file.
pub fn tone(secs: u32) -> Vec<u8> {
    let size = secs * RATE * 2;
    let mut w = b"RIFF".to_vec();
    w.extend((36 + size).to_le_bytes());
    w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    w.extend([RATE, RATE * 2].iter().flat_map(|v| v.to_le_bytes()));
    w.extend(b"\x02\0\x10\0data");
    w.extend(size.to_le_bytes());
    w.extend((0..secs * RATE).flat_map(|i| {
        let v = (i as f32 * 440.0 / RATE as f32 * std::f32::consts::TAU).sin();
        ((v * 16_000.0) as i16).to_le_bytes()
    }));
    w
}

/// Another program that plays. It ends with the test, also with one that fails.
pub struct Player(pub Child);
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Looks as an interface does, until it is so. Returns the time of the take.
pub fn wait(r: &dyn Recording, what: &str, so: impl Fn(&RecordStatus) -> bool) -> Us {
    let from = Instant::now();
    loop {
        let s = r.status();
        if so(&s) {
            println!("{what}: after {:?}, {s:?}", from.elapsed());
            return s.elapsed;
        }
        assert!(from.elapsed() < Duration::from_secs(20), "{what}: never, {s:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The tone fills the file of the system, which begins at `on` and goes to the end of the take.
pub fn assert_recorded(dir: &Path, t: &Take, on: Us) {
    let m = t.system.as_ref().expect("a file with the sound of the computer");
    let wav = std::fs::read(dir.join(&m.path)).unwrap();
    let left: Vec<_> = wav[44..]
        .chunks_exact(4)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    let secs = left.len() as f64 / RATE as f64;
    let peak = left.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    let hz = left.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count() as f64 / secs;
    let (begins, ends) = (to_secs(m.offset), to_secs(t.duration));
    println!(
        "on at {:.2} s; {begins:.2} s + {secs:.2} s of {ends:.2} s, peak {peak}, {hz:.0} Hz",
        to_secs(on)
    );
    assert!((begins - to_secs(on)).abs() < 1.0 && (begins + secs - ends).abs() < 0.4);
    assert!(peak > 300 && (hz - 440.0).abs() < 15.0);
}
