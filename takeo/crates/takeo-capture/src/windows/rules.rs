//! Decisions of the Windows backend that call no system function: geometry, pacing, audio drift, key labels, choice
//! of the camera format. Tested on every system.

use takeo_core::geom::Rect;

/// 100 ns units, as in the rest of the backend.
const HNS: i64 = 10_000_000;

// -------------------------------------------------------------------------------------------- geometry

/// Global rectangle that the whole video covers when `source` is drawn at `drawn` inside a picture of `out` pixels.
/// It includes the black bars, so telemetry normalised with it lands on the right pixel even after the window
/// changed its shape.
pub fn covered_area(source: Rect, drawn: Rect, out: (u32, u32)) -> Rect {
    let (kx, ky) = (source.w / drawn.w.max(1.0), source.h / drawn.h.max(1.0));
    Rect::new(
        source.x - drawn.x * kx,
        source.y - drawn.y * ky,
        out.0 as f32 * kx,
        out.1 as f32 * ky,
    )
}

/// A region given in 0..1 as whole pixels `(x, y, w, h)` of a picture, with even sides. `None` when nothing is left.
pub fn region_px(r: Rect, (w, h): (u32, u32)) -> Option<(i32, i32, u32, u32)> {
    let axis = |at: f32, len: f32, size: u32| {
        let (a, b) = (at as f64, at as f64 + len as f64);
        if !a.is_finite() || !b.is_finite() {
            return None;
        }
        let px = |v: f64| (v.clamp(0.0, 1.0) * size as f64).round() as u32;
        let (a, b) = (px(a), px(b));
        let len = b.checked_sub(a)? & !1;
        (len >= 2).then_some((a as i32, len))
    };
    let (x, w) = axis(r.x, r.w, w)?;
    let (y, h) = axis(r.y, r.h, h)?;
    Some((x, y, w, h))
}

/// Identity of a monitor that survives reconnecting it: handles do not. FNV-1a, fixed so that a saved choice still
/// matches after an update of the program.
pub fn stable_id(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

/// A window of another program that can be seen, as the system lists them (front to back).
#[derive(Debug, Clone, Copy)]
pub struct Front {
    pub rect: Rect,
    /// Stays above ordinary windows.
    pub topmost: bool,
    /// Maximised, with its title bar: it covers the monitor when the taskbar hides itself.
    pub maximised: bool,
}
/// Whether what is in front fills the monitor: slides, a video or a program in full screen.
pub fn presenting(monitor: Rect, windows: &[Front]) -> bool {
    let end = |r: &Rect| (r.x + r.w, r.y + r.h);
    let (right, bottom) = end(&monitor);
    let covers = |r: &Rect| {
        r.x <= monitor.x + 1.0
            && r.y <= monitor.y + 1.0
            && end(r).0 >= right - 1.0
            && end(r).1 >= bottom - 1.0
    };
    let on_monitor = |r: &Rect| {
        let w = end(r).0.min(right) - r.x.max(monitor.x);
        let h = end(r).1.min(bottom) - r.y.max(monitor.y);
        w > 0.0 && h > 0.0 && w * h > 0.5 * r.w * r.h
    };
    windows
        .iter()
        .filter(|w| w.rect.w >= 64.0 && w.rect.h >= 64.0 && on_monitor(&w.rect))
        // The taskbar, volume panels and floating cameras say nothing about what is under them.
        .find(|w| !w.topmost || covers(&w.rect))
        .is_some_and(|w| covers(&w.rect) && !w.maximised)
}

// ---------------------------------------------------------------------------------------------- pacing

/// Limits the pictures to `fps` without accumulating delay, whatever the refresh rate of the monitor.
pub struct FrameGate {
    fps: i64,
    slot: i64,
    last: i64,
}
impl FrameGate {
    pub fn new(fps: u32) -> Self {
        Self {
            fps: fps.max(1) as i64,
            slot: 0,
            last: -1,
        }
    }
    pub fn next_due(&self) -> i64 {
        self.slot * HNS / self.fps
    }
    pub fn last(&self) -> i64 {
        self.last
    }
    /// `now` is the take time and `stamp` the one of the picture. Returns the time to write: strictly increasing,
    /// and zero for the first picture.
    pub fn emit(&mut self, now: i64, stamp: i64) -> i64 {
        // `now + 1`: `next_due` rounds down, and the slot would otherwise be used twice.
        self.slot = (self.slot + 1).max((now + 1) * self.fps / HNS + 1);
        self.last = if self.last < 0 {
            0
        } else {
            stamp.max(self.last + 1)
        };
        self.last
    }
}

// ----------------------------------------------------------------------------------------------- audio

/// The clock of a sound card is not the clock of the computer: they part by milliseconds in minutes. One sample
/// repeated or dropped now and then keeps them together inaudibly, instead of a hole when the difference gets large.
#[derive(Default)]
pub struct Drift {
    /// Time of an origin and samples delivered since it.
    line: Option<(i64, i64)>,
    /// Latest that packets were against the line, in the previous and in the current stretch, and the length of
    /// this one. Drivers may give all the packets of a delivery the same time, so a single early one says nothing.
    before: Option<i64>,
    latest: Option<i64>,
    seen: usize,
}
const RATE: i64 = 48_000;
impl Drift {
    /// Past this it is not drift: nothing was playing, or the line began at a wrong time.
    const JUMP: i64 = 20_000_000;
    const SLACK: i64 = 5_000_000;
    /// A quarter of a second.
    const STRETCH: usize = RATE as usize / 4;

    /// When the next sample is expected (ns), after the first packet.
    pub fn next(&self) -> Option<i64> {
        self.line
            .map(|(t0, n)| t0 + (n as i128 * 1_000_000_000 / RATE as i128) as i64)
    }
    /// Samples made up while the device said nothing.
    pub fn fill(&mut self, frames: usize) {
        if let Some((_, n)) = &mut self.line {
            *n += frames as i64;
        }
    }
    fn restart(&mut self, t: i64, frames: usize) -> (i64, i32) {
        *self = Self {
            line: Some((t, frames as i64)),
            ..Default::default()
        };
        (t, 0)
    }
    /// For a packet of `frames` captured at `t`: the time to give it, and one sample to repeat (1) or drop (-1).
    pub fn place(&mut self, t: i64, frames: usize) -> (i64, i32) {
        let Some(expected) = self.next() else {
            return self.restart(t, frames);
        };
        let d = t - expected;
        if d > Self::JUMP {
            return self.restart(t, frames);
        }
        self.latest = Some(self.latest.map_or(d, |l| l.max(d)));
        self.seen += frames;
        let nudge = match self.before.zip(self.latest).map(|(a, b)| a.max(b)) {
            Some(late) if late < -Self::JUMP => return self.restart(expected + late, frames),
            Some(late) if late > Self::SLACK => 1,
            Some(late) if late < -Self::SLACK && frames > 1 => -1,
            _ => 0,
        };
        if self.seen >= Self::STRETCH {
            (self.before, self.latest, self.seen) = (self.latest, None, 0);
        }
        self.fill(frames);
        if let Some((_, n)) = &mut self.line {
            *n += nudge as i64;
        }
        (expected, nudge)
    }
}

// ------------------------------------------------------------------------------------------------ keys

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// The right Alt, which types characters on most layouts and arrives as Ctrl+Alt.
    pub altgr: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pressed {
    /// Ready to show.
    Keys(Vec<String>),
    /// Something was written. What, stops here.
    Text,
    /// A modifier alone, volume keys and the like.
    Nothing,
}
/// `vk` is the virtual key and `ch` the character printed on it, which only matters for punctuation.
pub fn pressed(vk: u16, ch: Option<char>, m: Modifiers) -> Pressed {
    let shortcut = m.win || (m.ctrl || m.alt) && !m.altgr;
    // Alt with the numeric pad types characters by their code.
    let alt_code = m.alt && !m.ctrl && !m.win && (0x60..=0x69).contains(&vk);
    let label = match vk {
        // Alone they are part of writing: showing them would tell the length of each word.
        0x08 | 0x20 | 0x2E if !shortcut => return Pressed::Text,
        0x08 => "⌫".to_string(),
        0x20 => "Espaço".into(),
        0x2E => "⌦".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x13 => "Pause".into(),
        0x1B => "Esc".into(),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "←".into(),
        0x26 => "↑".into(),
        0x27 => "→".into(),
        0x28 => "↓".into(),
        0x2C => "Print Screen".into(),
        0x2D => "Insert".into(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        // Letters, digits, numeric pad, punctuation; input methods and injected characters.
        0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE7 => {
            if !shortcut || alt_code || vk >= 0xE3 {
                return Pressed::Text;
            }
            let c = match vk {
                0x30..=0x5A => char::from_u32(vk as u32),
                0x60..=0x69 => char::from_u32(vk as u32 - 0x30),
                _ => ch.filter(|c| !c.is_control() && !c.is_whitespace()),
            };
            match c {
                Some(c) => c.to_uppercase().collect(),
                None => return Pressed::Text,
            }
        }
        _ => return Pressed::Nothing,
    };
    let mods = [
        (m.win, "Win"),
        (m.ctrl, "Ctrl"),
        (m.alt, "Alt"),
        (m.shift, "Shift"),
    ];
    let mut keys: Vec<String> = mods.iter().filter(|k| k.0).map(|k| k.1.into()).collect();
    keys.push(label);
    Pressed::Keys(keys)
}

// ---------------------------------------------------------------------------------------------- camera

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CamFormat {
    pub index: u32,
    pub w: u32,
    pub h: u32,
    pub fps: f32,
    pub compressed: bool,
}
/// Drivers start in 640x480 unless told otherwise. The rate comes first, up to the wanted one, then the pixels, then
/// what costs no decoding. A compressed mode above 1080p30 is out unless there is nothing else. The rules follow
/// openscreen (MIT).
pub fn choose_cam_format(all: &[CamFormat], (tw, th): (u32, u32), fps: f32) -> Option<CamFormat> {
    let pixels = |f: &CamFormat| (f.w as i64).saturating_mul(f.h as i64);
    let rate = |f: &CamFormat| (f.fps.min(fps) * 2.0).round() as i64;
    let mut pool: Vec<CamFormat> = all
        .iter()
        .filter(|f| !f.compressed || pixels(f) as f32 * f.fps <= 1920.0 * 1080.0 * 31.0)
        .copied()
        .collect();
    if pool.is_empty() {
        pool = all.to_vec();
    }
    let fits: Vec<CamFormat> = pool.iter().filter(|f| f.w <= tw && f.h <= th).copied().collect();
    if fits.is_empty() {
        return pool.into_iter().max_by_key(|f| (rate(f), -pixels(f)));
    }
    fits.into_iter()
        .max_by_key(|f| (rate(f), pixels(f), !f.compressed, -(f.fps as i64)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use takeo_core::geom::Vec2;

    #[test]
    fn telemetry_follows_a_window_with_bars() {
        // Recorded at 800x600 and then widened to 1600x600 at (100, 50): drawn in 800x300, bars of 150.
        let a = covered_area(
            Rect::new(100.0, 50.0, 1600.0, 600.0),
            Rect::new(0.0, 150.0, 800.0, 300.0),
            (800, 600),
        );
        let norm = |p: Vec2| ((p.x - a.x) / a.w, (p.y - a.y) / a.h);
        assert_eq!(norm(Vec2::new(100.0, 50.0)), (0.0, 0.25));
        assert_eq!(norm(Vec2::new(1700.0, 650.0)), (1.0, 0.75));
        // Untouched: exactly the window.
        let r = Rect::new(-5.0, 7.0, 800.0, 600.0);
        assert_eq!(covered_area(r, Rect::new(0.0, 0.0, 800.0, 600.0), (800, 600)), r);
    }

    #[test]
    fn a_presentation_is_told_from_ordinary_windows() {
        let monitor = Rect::new(-1920.0, 0.0, 1920.0, 1080.0);
        let w = |x: f32, y, w, h, topmost, maximised| Front {
            rect: Rect::new(x - 1920.0, y, w, h),
            topmost,
            maximised,
        };
        let taskbar = w(0.0, 1040.0, 1920.0, 40.0, true, false);
        let slides = w(0.0, 0.0, 1920.0, 1080.0, false, false);
        let above = w(0.0, 0.0, 1920.0, 1080.0, true, false);
        let normal = w(100.0, 100.0, 900.0, 700.0, false, false);
        let maximised = w(0.0, 0.0, 1920.0, 1040.0, false, true);
        // With a taskbar that hides itself.
        let whole = w(0.0, 0.0, 1920.0, 1080.0, false, true);
        let camera = w(1600.0, 800.0, 240.0, 240.0, true, false);
        let elsewhere = w(1920.0, 0.0, 2560.0, 1440.0, false, false);
        for (windows, expected) in [
            (vec![], false),
            (vec![taskbar, normal, slides], false),
            (vec![slides, taskbar, normal], true),
            (vec![camera, elsewhere, above, normal], true),
            (vec![taskbar, maximised, slides], false),
            (vec![taskbar, whole], false),
            (vec![elsewhere, taskbar, normal], false),
        ] {
            assert_eq!(presenting(monitor, &windows), expected, "{windows:?}");
        }
    }

    #[test]
    fn regions_are_whole_pixels_inside_the_picture() {
        let hd = (1920, 1080);
        assert_eq!(region_px(Rect::UNIT, hd), Some((0, 0, 1920, 1080)));
        assert_eq!(
            region_px(Rect::new(0.25, 0.5, 0.5, 0.25), hd),
            Some((480, 540, 960, 270))
        );
        assert_eq!(
            region_px(Rect::new(0.9, -1.0, 5.0, 1.1), hd),
            Some((1728, 0, 192, 108))
        );
        for bad in [
            Rect::new(0.5, 0.5, 0.0, 0.5),
            Rect::new(0.5, 0.5, -0.2, 0.5),
            Rect::new(2.0, 0.0, 1.0, 1.0),
            Rect::new(f32::NAN, 0.0, 1.0, 1.0),
            Rect::new(0.0, 0.0, f32::INFINITY, 1.0),
        ] {
            assert_eq!(region_px(bad, hd), None, "{bad:?}");
        }
    }

    #[test]
    fn ids_never_change() {
        assert_eq!(stable_id(r"\\.\DISPLAY1"), stable_id(r"\\.\DISPLAY1"));
        assert_ne!(stable_id(r"\\.\DISPLAY1"), stable_id(r"\\.\DISPLAY2"));
        assert_eq!(stable_id("a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn a_fast_monitor_is_recorded_at_the_chosen_rate() {
        let (mut g, mut n, mut last) = (FrameGate::new(60), 0, -1);
        for i in 0..1440 {
            let t = i * HNS / 144;
            if t >= g.next_due() {
                let s = g.emit(t, t);
                assert!(s > last);
                last = s;
                n += 1;
            }
        }
        assert!((595..=601).contains(&n), "{n}");
        // What was missed is not repaid in a burst, and an old stamp never goes back.
        let mut g = FrameGate::new(60);
        assert_eq!(g.emit(5, 5), 0);
        assert_eq!(g.emit(HNS, HNS), HNS);
        assert!(g.next_due() > HNS && g.next_due() <= HNS + HNS / 60 + 1);
        assert_eq!(g.emit(HNS * 2, 3), HNS + 1);
    }

    /// Some drivers hand over several packets at once, all with the time of the delivery.
    #[test]
    fn packets_in_bursts_lose_nothing() {
        let mut d = Drift::default();
        let mut end = 0;
        for burst in 0..500i64 {
            for _ in 0..4 {
                let (at, nudge) = d.place(burst * 40_000_000, 480);
                assert_eq!(nudge, 0);
                assert!((at - end).abs() < 1000, "{at} after {end}");
                end = at + 10_000_000;
            }
        }
        // A backlog from before the first look: the line starts too far ahead and has to come back.
        let mut d = Drift::default();
        for _ in 0..30 {
            d.place(0, 480);
        }
        let mut worst = 0;
        for i in 0..200i64 {
            let t = 1_000_000 + i * 10_000_000;
            let (at, _) = d.place(t, 480);
            if i > 100 {
                worst = worst.max((at - t).abs());
            }
        }
        assert!(worst < 6_000_000, "{worst} ns away");
    }

    #[test]
    fn drift_is_absorbed_and_jumps_are_not() {
        // A card 200 parts in a million too slow, or too fast, for ten minutes: 120 ms.
        for step in [10_002_000, 9_998_000] {
            let mut d = Drift::default();
            let (mut worst, mut out, mut end) = (0, 0i64, 0);
            for i in 0..60_000i64 {
                let t = 7_000 + i * step;
                let (at, nudge) = d.place(t, 480);
                worst = worst.max((at - t).abs());
                assert!(i == 0 || at >= end, "time went back");
                end = at;
                out += 480 + nudge as i64;
            }
            assert!(worst < 6_000_000, "{worst} ns away");
            let want = 60_000i64 * (step / 1000) * 48 / 1000;
            assert!((out - want).abs() < 480, "{out} for {want}");
        }

        let mut d = Drift::default();
        assert_eq!(d.place(1_000, 480), (1_000, 0));
        assert_eq!(d.next(), Some(10_001_000));
        // Jitter below the limit changes nothing.
        assert_eq!(d.place(12_000_000, 480), (10_001_000, 0));
        // The music stopped for a second.
        assert_eq!(d.place(1_000_000_000, 480), (1_000_000_000, 0));
        assert_eq!(d.next(), Some(1_010_000_000));
    }

    #[test]
    fn what_is_written_never_leaves() {
        let none = Modifiers::default();
        let shift = Modifiers { shift: true, ..none };
        let altgr = Modifiers {
            ctrl: true,
            alt: true,
            altgr: true,
            ..none
        };
        let alt = Modifiers { alt: true, ..none };
        for m in [none, shift, altgr] {
            for vk in (0x30..=0x5A)
                .chain(0x60..=0x6F)
                .chain(0xBA..=0xE7)
                .chain([0x20, 0x08, 0x2E])
            {
                let p = pressed(vk, Some('x'), m);
                assert_eq!(p, Pressed::Text, "{vk:#x} {m:?}");
            }
        }
        assert_eq!(
            pressed(0x61, None, alt),
            Pressed::Text,
            "Alt+numeric pad types by code"
        );
        for m in [none, shift, altgr, alt] {
            for vk in [
                0x10, 0x11, 0x12, 0x14, 0x5B, 0x90, 0xA0, 0xA5, 0xAD, 0xB3, 0xFF, 0x07,
            ] {
                assert_eq!(pressed(vk, None, m), Pressed::Nothing, "{vk:#x}");
            }
        }
    }

    #[test]
    fn shortcuts_are_readable() {
        let keys = |vk, ch, m| match pressed(vk, ch, m) {
            Pressed::Keys(k) => k.join("+"),
            p => format!("{p:?}"),
        };
        let none = Modifiers::default();
        let ctrl = Modifiers { ctrl: true, ..none };
        let all = Modifiers {
            ctrl: true,
            alt: true,
            shift: true,
            win: true,
            altgr: false,
        };
        assert_eq!(
            keys(0x50, None, Modifiers { shift: true, ..ctrl }),
            "Ctrl+Shift+P"
        );
        assert_eq!(
            keys(
                0x53,
                None,
                Modifiers {
                    shift: true,
                    win: true,
                    ..none
                }
            ),
            "Win+Shift+S"
        );
        assert_eq!(keys(0x73, None, all), "Win+Ctrl+Alt+Shift+F4");
        assert_eq!(keys(0xBA, Some('ç'), ctrl), "Ctrl+Ç");
        assert_eq!(keys(0xBB, Some('='), ctrl), "Ctrl+=");
        assert_eq!(keys(0x60, None, ctrl), "Ctrl+0");
        assert_eq!(keys(0x08, None, ctrl), "Ctrl+⌫");
        assert_eq!(keys(0x0D, None, none), "Enter");
        assert_eq!(keys(0x87, None, none), "F24");
        assert_eq!(keys(0x26, None, none), "↑");
    }

    #[test]
    fn cameras_open_in_their_best_mode() {
        let f = |index, w, h, fps, compressed| CamFormat {
            index,
            w,
            h,
            fps,
            compressed,
        };
        let modes = [
            f(0, 640, 480, 30.0, false),
            f(1, 1920, 1080, 5.0, false),
            f(2, 2304, 1536, 2.0, false),
            f(3, 1920, 1080, 30.0, true),
            f(4, 1280, 720, 30.0, true),
        ];
        let pick = |m: &[CamFormat], size| choose_cam_format(m, size, 30.0).map(|f| f.index);
        assert_eq!(pick(&modes, (1920, 1080)), Some(3));
        assert_eq!(pick(&modes[..2], (1920, 1080)), Some(0));
        assert_eq!(pick(&[f(9, 3840, 2160, 30.0, true)], (1280, 720)), Some(9));
        assert_eq!(
            pick(&[f(1, u32::MAX, u32::MAX, f32::NAN, false)], (1280, 720)),
            Some(1)
        );
        assert_eq!(pick(&[], (1280, 720)), None);
    }
}
