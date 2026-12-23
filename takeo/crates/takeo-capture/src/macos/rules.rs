//! Decisions of the macOS recorder that need no Apple framework, so they are tested on every system.

use crate::DeviceInfo;
use std::time::Duration;
use takeo_core::geom::Rect;
use takeo_core::telemetry::CursorShape;

// ---------------------------------------------------------------------------------------------- picture

/// Even size with one factor for both axes: limiting each on its own would add black bars.
/// The rule of openscreen's `captureOutputSize` (MIT).
pub fn output_size(w: f64, h: f64, max: (f64, f64)) -> (u32, u32) {
    let k = (max.0 / w).min(max.1 / h).min(1.0);
    let even = |v: f64| ((v * k).round() as u32 & !1).max(2);
    (even(w), even(h))
}

/// 0.1 bit per pixel for H.264 and 0.07 for HEVC, the rule of openscreen (MIT): text stays sharp and an hour of
/// 1080p at 60 fps takes about 5 GB at worst.
pub fn bitrate(w: u32, h: u32, fps: u32, hevc: bool) -> u32 {
    let bits = w as f64 * h as f64 * fps as f64 * if hevc { 0.07 } else { 0.1 };
    bits.clamp(2e6, 60e6) as u32
}

/// Part of a display in points relative to it, on whole pixels. `None` when almost nothing is left.
pub fn crop(display: (f64, f64), part: Rect, scale: f64) -> Option<(f64, f64, f64, f64)> {
    let snap = |v: f64| (v * scale).round() / scale;
    let side = |from: f32, len: f32, full: f64| {
        let a = snap((from as f64 * full).clamp(0.0, full));
        (a, snap(((from + len) as f64 * full).clamp(0.0, full)) - a)
    };
    let (x, w) = side(part.x, part.w, display.0);
    let (y, h) = side(part.y, part.h, display.1);
    (w >= 16.0 && h >= 16.0).then_some((x, y, w, h))
}

/// What is recorded of a display that is at `display` now: all of it, or a part in points relative to it, which
/// keeps its size when the resolution changes.
pub fn display_area(display: Rect, part: Option<Rect>) -> Rect {
    part.map_or(display, |p| Rect::new(display.x + p.x, display.y + p.y, p.w, p.h))
}

/// Global rectangle that the whole picture stands for, once the recorded window has changed size: the picture
/// keeps its size, so the window fills only the part `content` (0..1) of it.
pub fn window_area(window: Rect, content: Rect) -> Rect {
    let ok = |v: f32| (0.02..=1.02).contains(&v);
    if !ok(content.w) || !ok(content.h) || !content.x.is_finite() || !content.y.is_finite() {
        return window;
    }
    let (w, h) = (window.w / content.w, window.h / content.h);
    Rect::new(window.x - content.x * w, window.y - content.y * h, w, h)
}

// ----------------------------------------------------------------------------------------- presentation

/// A window of another program, as the window server lists them (front to back).
#[derive(Debug, Clone, Copy)]
pub struct Front {
    pub pid: u32,
    pub layer: i32,
    pub alpha: f32,
    pub rect: Rect,
}
/// The menu bar's window layer; panels, the Dock and status items are at this one or below.
const MENU_BAR: i32 = 24;
const SYSTEM: std::ops::RangeInclusive<i32> = 1..=MENU_BAR + 1;

/// Whether what is in front fills the display: slides, a video or a program in full screen.
pub fn presenting(display: Rect, windows: &[Front]) -> bool {
    let near = |a: f32, b: f32, by: f32| (a - b).abs() <= by;
    let end = |r: &Rect| (r.x + r.w, r.y + r.h);
    let menu_bar = windows
        .iter()
        .any(|w| w.layer == MENU_BAR && near(w.rect.x, display.x, 2.0) && near(w.rect.w, display.w, 2.0));
    // Below a notch a program in full screen starts lower, but so does a maximised one under the menu bar.
    let top = if menu_bar { 2.0 } else { 40.0 };
    let covers = |r: &Rect| {
        near(r.x, display.x, 2.0)
            && near(end(r).0, end(&display).0, 2.0)
            && near(end(r).1, end(&display).1, 2.0)
            && near(r.y, display.y, top)
    };
    let on_display = |r: &Rect| {
        let w = end(r).0.min(end(&display).0) - r.x.max(display.x);
        let h = end(r).1.min(end(&display).1) - r.y.max(display.y);
        w > 0.0 && h > 0.0 && w * h > 0.5 * r.w * r.h
    };
    let seen = || windows.iter().filter(|w| w.alpha >= 0.5 && on_display(&w.rect));
    let first = seen().find(|w| w.layer == 0 && w.rect.w >= 80.0 && w.rect.h >= 60.0);
    if first.is_some_and(|w| covers(&w.rect)) {
        return true;
    }
    // Slide shows may play far above ordinary windows, and so do the invisible sheets of drawing and dimming
    // tools. Only the program that is also in front below them is presenting.
    seen()
        .filter(|w| w.layer > 0 && !SYSTEM.contains(&w.layer) && covers(&w.rect))
        .any(|w| first.is_none_or(|f| f.pid == w.pid))
}

// ---------------------------------------------------------------------------------------------- devices

/// Which of the connected devices to try, in order, for one that has been `gone` for this long: its own, and with
/// `any` the system's when it does not come back soon.
pub fn stand_ins<'a>(own: &str, all: &'a [DeviceInfo], gone: Duration, any: bool) -> Vec<&'a str> {
    let mine = all.iter().find(|d| d.id == own);
    let other = all.iter().find(|d| d.default && d.id != own);
    let other = other.filter(|_| any && gone > Duration::from_secs(3));
    mine.into_iter().chain(other).map(|d| d.id.as_str()).collect()
}

// ------------------------------------------------------------------------------------------------ sound

/// Any rate and number of channels to 48 kHz stereo. Linear interpolation: both sources are asked for 48 kHz,
/// this is for the device that delivers something else anyway.
#[derive(Default)]
pub struct ToStereo {
    pos: f64,
    prev: Option<[f32; 2]>,
}
impl ToStereo {
    /// `get(frame, channel)` reads the source, whatever its layout.
    pub fn convert(&mut self, rate: f64, ch: usize, n: usize, get: impl Fn(usize, usize) -> f32) -> Vec<f32> {
        if n == 0 || ch == 0 || !(1_000.0..=1_000_000.0).contains(&rate) {
            return vec![];
        }
        let frame = |i: usize| match ch {
            1 => [get(i, 0); 2],
            _ => [get(i, 0), get(i, 1)],
        };
        if (rate - 48_000.0).abs() < 0.5 {
            return (0..n).flat_map(frame).collect();
        }
        // Index 0 is the last frame of the previous chunk, 1..=n are the ones of this chunk.
        let prev = self.prev.unwrap_or(frame(0));
        let at = |i: usize| if i == 0 { prev } else { frame(i - 1) };
        let step = rate / 48_000.0;
        let mut out = Vec::with_capacity((n as f64 / step) as usize * 2 + 4);
        while self.pos < n as f64 {
            let i = self.pos as usize;
            let k = (self.pos - i as f64) as f32;
            let (a, b) = (at(i), at(i + 1));
            out.extend([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]);
            self.pos += step;
        }
        self.pos -= n as f64;
        self.prev = Some(frame(n - 1));
        out
    }
}

// --------------------------------------------------------------------------------------------- keyboard

#[derive(Debug, Clone, Copy, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pressed {
    /// Ready to show.
    Keys(Vec<String>),
    /// Something was written. The character stops here.
    Text,
}

/// `text` is what the key types in the current layout. Alt alone does not make a shortcut on a Mac: it types
/// accents and symbols, and those may belong to a password.
pub fn pressed(code: i64, text: Option<char>, m: Modifiers) -> Pressed {
    let shortcut = m.cmd || m.ctrl;
    let label = match named(code) {
        // Alone they are part of writing: showing them would reveal the length of each word.
        Some(k) if matches!(code, 49 | 51 | 117) && !shortcut && !m.alt => {
            debug_assert!(!k.is_empty());
            return Pressed::Text;
        }
        Some(k) => k.to_string(),
        None if !shortcut => return Pressed::Text,
        None => match letter(code, text, m) {
            Some(c) => c.to_uppercase().collect(),
            None => return Pressed::Text,
        },
    };
    // The order of Apple's own menus.
    let mods = [(m.ctrl, "⌃"), (m.alt, "⌥"), (m.shift, "⇧"), (m.cmd, "⌘")];
    let mut keys: Vec<String> = mods.iter().filter(|k| k.0).map(|k| k.1.into()).collect();
    keys.push(label);
    Pressed::Keys(keys)
}
fn letter(code: i64, text: Option<char>, m: Modifiers) -> Option<char> {
    let text = match text {
        // Control turns letters into control codes.
        Some(c @ '\u{1}'..='\u{1a}') if m.ctrl => Some((c as u8 + b'@') as char),
        t => t,
    };
    match text {
        Some(c) if c.is_ascii_alphanumeric() => Some(c),
        // Shift and Alt change the character (⇧4 types $), and people read shortcuts by the key.
        Some(c) if !c.is_control() && !m.shift && !m.alt => Some(c),
        t => ansi(code).or(t.filter(|c| !c.is_control() && !c.is_whitespace())),
    }
}
fn named(code: i64) -> Option<&'static str> {
    Some(match code {
        36 | 76 => "Enter",
        48 => "Tab",
        49 => "Espaço",
        51 => "⌫",
        53 => "Esc",
        117 => "⌦",
        115 => "Home",
        119 => "End",
        116 => "Page Up",
        121 => "Page Down",
        123 => "←",
        124 => "→",
        125 => "↓",
        126 => "↑",
        122 => "F1",
        120 => "F2",
        99 => "F3",
        118 => "F4",
        96 => "F5",
        97 => "F6",
        98 => "F7",
        100 => "F8",
        101 => "F9",
        109 => "F10",
        103 => "F11",
        111 => "F12",
        _ => return None,
    })
}
/// The key as printed on a US keyboard.
fn ansi(code: i64) -> Option<char> {
    const KEYS: &[u8; 51] = b"ASDFHGZXCV\0BQWERYT123465=97-80]OU[IP\0LJ'K;\\,/NM.\0\0`";
    let c = *KEYS.get(usize::try_from(code).ok()?)?;
    (c != 0).then_some(c as char)
}

// ----------------------------------------------------------------------------------------------- cursor

pub const SIDE: usize = 16;
/// A cursor squeezed into `SIDE`x`SIDE` premultiplied RGBA, and its hot spot in 0..1. The system hands out the
/// same cursor at several resolutions, so comparing exact pixels would miss.
#[derive(Clone)]
pub struct Look {
    pub pixels: Vec<u8>,
    pub hot: (f32, f32),
}
impl Look {
    fn distance(&self, o: &Look) -> f32 {
        if self.pixels.len() != o.pixels.len() || self.pixels.is_empty() {
            return f32::INFINITY;
        }
        let sum: u32 = self
            .pixels
            .iter()
            .zip(&o.pixels)
            .map(|(a, b)| a.abs_diff(*b) as u32)
            .sum();
        let hot = (self.hot.0 - o.hot.0).abs() + (self.hot.1 - o.hot.1).abs();
        sum as f32 / (self.pixels.len() as f32 * 255.0) + hot * 0.25
    }
}
/// The stock cursor that looks like `c`. An application's own cursor is shown as the arrow.
pub fn recognise(c: &Look, known: &[(Look, CursorShape)]) -> CursorShape {
    known
        .iter()
        .map(|(l, s)| (l.distance(c), *s))
        .filter(|(d, _)| *d < 0.06)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(CursorShape::Arrow, |k| k.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_rates() {
        assert_eq!(output_size(3024.0, 1964.0, (6016.0, 3384.0)), (3024, 1964));
        assert_eq!(output_size(1281.0, 721.0, (6016.0, 3384.0)), (1280, 720));
        assert_eq!(output_size(12032.0, 3384.0, (6016.0, 3384.0)), (6016, 1692));
        assert_eq!(output_size(0.4, 0.4, (6016.0, 3384.0)), (2, 2));
        assert_eq!(bitrate(1920, 1080, 60, false), 12_441_600);
        assert_eq!(bitrate(320, 200, 30, false), 2_000_000);
        assert_eq!(bitrate(6016, 3384, 60, true), 60_000_000);
    }

    #[test]
    fn a_display_that_changes_keeps_the_pointer_in_its_place() {
        // It was 1920x1080 to the right of the main one; now it is 1440x1080 on the left, between bars.
        let now = Rect::new(-1440.0, 0.0, 1440.0, 1080.0);
        let part = Rect::new(100.0, 50.0, 640.0, 360.0);
        assert_eq!(
            display_area(now, Some(part)),
            Rect::new(-1340.0, 50.0, 640.0, 360.0)
        );
        let area = window_area(display_area(now, None), Rect::new(0.125, 0.0, 0.75, 1.0));
        assert_eq!(area, Rect::new(-1680.0, 0.0, 1920.0, 1080.0));
    }

    #[test]
    fn a_region_lands_on_whole_pixels_inside_the_display() {
        let c = crop((1512.0, 982.0), Rect::new(0.1, 0.1, 0.333, 0.5), 2.0).unwrap();
        for v in [c.0, c.1, c.2, c.3] {
            assert_eq!((v * 2.0).fract(), 0.0, "{c:?}");
        }
        assert!((c.0 - 151.2).abs() < 0.5 && (c.2 - 503.5).abs() < 1.0, "{c:?}");
        let c = crop((1512.0, 982.0), Rect::new(-1.0, 0.5, 9.0, 9.0), 2.0).unwrap();
        assert_eq!(c, (0.0, 491.0, 1512.0, 491.0));
        assert!(crop((1512.0, 982.0), Rect::new(0.5, 0.5, 0.001, 0.5), 2.0).is_none());
        assert!(crop((1512.0, 982.0), Rect::new(2.0, 0.0, 1.0, 1.0), 2.0).is_none());
        assert!(crop((1512.0, 982.0), Rect::new(f32::NAN, 0.0, 1.0, 1.0), 2.0).is_none());
    }

    #[test]
    fn the_cursor_still_maps_after_the_window_changed_size() {
        let win = Rect::new(100.0, 200.0, 400.0, 600.0);
        assert_eq!(window_area(win, Rect::UNIT), win);
        // Now taller than the picture: it fills the full height and half the width, in the middle.
        let a = window_area(win, Rect::new(0.25, 0.0, 0.5, 1.0));
        assert_eq!(a, Rect::new(-100.0, 200.0, 800.0, 600.0));
        // The centre of the window is the centre of the picture.
        assert_eq!((300.0 - a.x) / a.w, 0.5);
        assert_eq!(window_area(win, Rect::new(0.0, 0.0, 0.0, 1.0)), win);
        assert_eq!(window_area(win, Rect::new(f32::NAN, 0.0, 1.0, 1.0)), win);
    }

    #[test]
    fn a_presentation_is_told_from_ordinary_windows() {
        let display = Rect::new(1440.0, 0.0, 1512.0, 982.0);
        let w = |pid, layer, x: f32, y, w, h| Front {
            pid,
            layer,
            alpha: 1.0,
            rect: Rect::new(1440.0 + x, y, w, h),
        };
        let menu = w(1, 24, 0.0, 0.0, 1512.0, 38.0);
        let dock = w(2, 20, 0.0, 0.0, 1512.0, 982.0);
        let full = w(9, 0, 0.0, 0.0, 1512.0, 982.0);
        let below_notch = w(9, 0, 0.0, 38.0, 1512.0, 944.0);
        let small = w(9, 0, 100.0, 100.0, 800.0, 600.0);
        let slides = w(9, 1000, 0.0, 0.0, 1512.0, 982.0);
        let elsewhere = w(9, 0, -1440.0, 0.0, 1440.0, 900.0);
        let bubble = w(5, 3, 20.0, 700.0, 200.0, 200.0);
        for (windows, expected) in [
            (vec![], false),
            (vec![menu, dock, small], false),
            (vec![menu, dock, small, full], false),
            (vec![dock, full], true),
            (vec![bubble, full, small], true),
            // Maximised under the menu bar, against full screen on a display with a notch.
            (vec![menu, below_notch], false),
            (vec![below_notch], true),
            // Slides above everything; the presenter's window on another display does not matter.
            (vec![slides, menu, small], true),
            (vec![slides, menu, elsewhere], true),
            (vec![elsewhere, menu, small], false),
            // The sheet of a drawing tool over someone else's window.
            (vec![Front { pid: 5, ..slides }, menu, small], false),
            (vec![Front { alpha: 0.0, ..full }, menu, small], false),
        ] {
            assert_eq!(presenting(display, &windows), expected, "{windows:?}");
        }
    }
    #[test]
    fn resampling_has_no_seams_between_chunks() {
        let mut r = ToStereo::default();
        let tone = |i: usize| (i as f32 / 44_100.0 * 440.0 * std::f32::consts::TAU).sin();
        let out: Vec<f32> = (0..100)
            .flat_map(|c| r.convert(44_100.0, 1, 441, |i, _| tone(c * 441 + i)))
            .collect();
        assert!((out.len() as i64 / 2 - 48_000).abs() <= 1, "{}", out.len());
        for (n, f) in out.chunks(2).enumerate().skip(1) {
            let want = ((n as f32 / 48_000.0 - 1.0 / 44_100.0) * 440.0 * std::f32::consts::TAU).sin();
            assert!((f[0] - want).abs() < 0.01 && f[0] == f[1], "{n}: {} {want}", f[0]);
        }
        let six = ToStereo::default().convert(48_000.0, 6, 2, |i, c| (i * 10 + c) as f32);
        assert_eq!(six, [0.0, 1.0, 10.0, 11.0]);
        assert!(ToStereo::default().convert(0.0, 2, 4, |_, _| 0.0).is_empty());
        assert!(ToStereo::default().convert(f64::NAN, 2, 4, |_, _| 0.0).is_empty());
    }

    fn keys(code: i64, text: char, mods: &str) -> Option<String> {
        let m = Modifiers {
            ctrl: mods.contains('c'),
            alt: mods.contains('a'),
            shift: mods.contains('s'),
            cmd: mods.contains('m'),
        };
        match pressed(code, Some(text), m) {
            Pressed::Keys(k) => Some(k.join("")),
            Pressed::Text => None,
        }
    }
    #[test]
    fn shortcuts_are_shown_the_way_menus_write_them() {
        assert_eq!(keys(40, 'k', "m").unwrap(), "⌘K");
        assert_eq!(keys(21, '$', "sm").unwrap(), "⇧⌘4");
        assert_eq!(keys(34, 'ˆ', "am").unwrap(), "⌥⌘I");
        assert_eq!(keys(8, '\u{3}', "c").unwrap(), "⌃C");
        assert_eq!(keys(33, '\u{1b}', "c").unwrap(), "⌃[");
        assert_eq!(keys(41, 'ç', "m").unwrap(), "⌘Ç"); // ABNT2
        assert_eq!(keys(6, 'w', "m").unwrap(), "⌘W"); // another layout decides, not the position
        assert_eq!(keys(36, '\r', "").unwrap(), "Enter");
        assert_eq!(keys(48, '\t', "s").unwrap(), "⇧Tab");
        assert_eq!(keys(49, ' ', "m").unwrap(), "⌘Espaço");
        assert_eq!(keys(51, '\u{8}', "a").unwrap(), "⌥⌫");
        assert_eq!(keys(50, '`', "m").unwrap(), "⌘`");
    }
    #[test]
    fn nothing_that_is_typed_is_ever_described() {
        for code in -1..200 {
            for c in ['a', 'Z', '7', 'ç', 'é', '$', 'ø', ' ', '😀'] {
                for m in ["", "s", "a", "as"] {
                    let Some(k) = keys(code, c, m) else { continue };
                    let bare = k.trim_start_matches(['⌥', '⇧']);
                    assert_eq!(Some(bare), named(code), "{code} {c} {m}: {k}");
                }
            }
        }
        for (code, c) in [(49, ' '), (51, '\u{8}'), (117, '\u{7f}')] {
            assert_eq!(keys(code, c, ""), None);
        }
        assert_eq!(keys(500, '\u{0}', "m"), None);
    }
    #[test]
    fn the_key_table_is_aligned() {
        let at = |c| ansi(c);
        assert_eq!(
            [0, 12, 18, 29, 35, 46, 50].map(at),
            ['A', 'Q', '1', '0', 'P', 'M', '`'].map(Some)
        );
        assert_eq!([10, 36, 48, 49, 51, -1].map(at), [None; 6]);
    }

    #[test]
    fn cursors_are_recognised_by_their_looks() {
        let look = |f: &dyn Fn(usize, usize) -> bool, hot| Look {
            pixels: (0..SIDE * SIDE)
                .flat_map(|i| [if f(i % SIDE, i / SIDE) { 255 } else { 0 }; 4])
                .collect(),
            hot,
        };
        let arrow = look(&|x, y| x <= y, (0.1, 0.1));
        let beam = look(&|x, _| (7..9).contains(&x), (0.5, 0.5));
        let known = [(arrow, CursorShape::Arrow), (beam.clone(), CursorShape::Text)];
        let mut other = beam.clone();
        other.pixels.iter_mut().for_each(|p| *p = p.saturating_sub(9)); // another resolution
        assert_eq!(recognise(&other, &known), CursorShape::Text);
        assert_eq!(
            recognise(&look(&|_, y| y < 8, (0.5, 0.5)), &known),
            CursorShape::Arrow
        );
        assert_eq!(
            recognise(
                &Look {
                    pixels: vec![],
                    hot: (0.5, 0.5)
                },
                &known
            ),
            CursorShape::Arrow
        );
    }

    #[test]
    fn a_microphone_that_disappears_is_waited_for_and_then_replaced() {
        let d = |id: &str, default| DeviceInfo {
            id: id.into(),
            name: id.into(),
            default,
        };
        let (soon, late) = (Duration::from_secs(1), Duration::from_secs(4));
        let left = [d("mac", true), d("cam", false)];
        assert!(stand_ins("usb", &left, soon, true).is_empty());
        assert_eq!(stand_ins("usb", &left, late, true), ["mac"]);
        assert!(
            stand_ins("usb", &left, late, false).is_empty(),
            "another camera is another picture"
        );
        let back = [d("mac", true), d("usb", false)];
        assert_eq!(stand_ins("usb", &back, soon, true), ["usb"]);
        // It is there but does not start: the other one after it.
        assert_eq!(stand_ins("usb", &back, late, true), ["usb", "mac"]);
        assert_eq!(stand_ins("mac", &back, late, true), ["mac"]);
    }
}
