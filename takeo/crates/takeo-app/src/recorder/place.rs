//! Between the desktop and our windows.
//!
//! The capture speaks in *global units*: physical pixels on Windows, points on macOS. egui speaks in points of one
//! window, whose size depends on the display it is on. Everything that crosses from one to the other passes here.

use egui::{pos2, Pos2, ViewportCommand};
use serde::{Deserialize, Serialize};
use takeo_capture::DisplayInfo;
use takeo_core::geom::{Rect, Vec2};

/// Global units per egui point in this window.
fn units(ctx: &egui::Context) -> f32 {
    if cfg!(target_os = "macos") {
        ctx.zoom_factor()
    } else {
        ctx.pixels_per_point()
    }
}
/// The same before the window exists, from the scale of its display.
pub fn units_of(display_scale: f32) -> f32 {
    if cfg!(target_os = "macos") {
        1.0
    } else {
        display_scale.max(0.25)
    }
}

/// From a window to the desktop and back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Map {
    /// Global position of the window's top left corner.
    pub origin: Vec2,
    pub k: f32,
}
impl Map {
    /// Of the window being drawn. `covers` is where it should be: used while the system does not say where it is.
    pub fn of(ctx: &egui::Context, covers: Rect) -> Self {
        let k = units(ctx);
        match ctx.input(|i| i.viewport().inner_rect) {
            Some(r) if r.is_finite() => Self {
                origin: Vec2::new(r.min.x * k, r.min.y * k),
                k,
            },
            _ => {
                let w = ctx.content_rect().width().max(1.0);
                Self {
                    origin: Vec2::new(covers.x, covers.y),
                    k: covers.w / w,
                }
            }
        }
    }
    pub fn global(&self, p: Pos2) -> Vec2 {
        Vec2::new(self.origin.x + p.x * self.k, self.origin.y + p.y * self.k)
    }
    pub fn local(&self, p: Vec2) -> Pos2 {
        pos2((p.x - self.origin.x) / self.k, (p.y - self.origin.y) / self.k)
    }
    pub fn local_rect(&self, r: Rect) -> egui::Rect {
        egui::Rect::from_min_max(
            self.local(Vec2::new(r.x, r.y)),
            self.local(Vec2::new(r.right(), r.bottom())),
        )
    }
    pub fn global_rect(&self, r: egui::Rect) -> Rect {
        let a = self.global(r.min);
        Rect::new(a.x, a.y, r.width() * self.k, r.height() * self.k)
    }
}

/// What `hold` knows of the window of `ctx`.
fn note(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique(("place", ctx.viewport_id()))
}
/// For a new window: that the one before it was in its place says nothing of this one.
pub fn forget(ctx: &egui::Context) {
    let id = note(ctx);
    ctx.data_mut(|d| d.remove::<(Rect, u8)>(id));
}
/// Puts the window of `ctx` where it belongs and insists a few times: with displays of different scales, the first
/// request is understood with the scale of the display where the window was born. True once it is there; from then
/// on the person may move it.
pub fn hold(ctx: &egui::Context, want: Rect) -> bool {
    const TRIES: u8 = 8;
    let Some(now) = ctx.input(|i| i.viewport().inner_rect) else {
        return true;
    };
    let id = note(ctx);
    let (last, left) = ctx
        .data(|d| d.get_temp::<(Rect, u8)>(id))
        .unwrap_or((want, TRIES));
    let left = if last == want { left } else { TRIES };
    let k = units(ctx);
    let far = |a: f32, b: f32| (a - b).abs() > 1.5;
    let moved = far(now.min.x * k, want.x) || far(now.min.y * k, want.y);
    let sized = far(now.width() * k, want.w) || far(now.height() * k, want.h);
    if left == 0 || (!moved && !sized) {
        ctx.data_mut(|d| d.insert_temp(id, (want, 0u8)));
        return true;
    }
    ctx.data_mut(|d| d.insert_temp(id, (want, left - 1)));
    if moved {
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(want.x / k, want.y / k)));
    }
    if sized {
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(want.w / k, want.h / k)));
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(60));
    false
}

/// A small window that the person can move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Floating {
    /// Where it is, in global units.
    pub at: Rect,
    /// Where it was told to go, until it gets there.
    to: Option<Rect>,
    /// Where it was created, in points. The description of a window must not change while it exists, or the system would
    /// bring it back there.
    pub born: egui::Rect,
}
impl Floating {
    /// Before the first window: it has no place yet.
    pub const NOWHERE: Self = Self {
        at: Rect::new(0.0, 0.0, 0.0, 0.0),
        to: None,
        born: egui::Rect::ZERO,
    };
    /// Of a window that is going to be created. `k` are the global units of a point on its display.
    pub fn new(r: Rect, k: f32) -> Self {
        let size = egui::vec2(r.w, r.h) / k;
        Self {
            at: r,
            to: Some(r),
            born: egui::Rect::from_min_size(pos2(r.x / k, r.y / k), size),
        }
    }
    /// The window was closed, and another one will take its place.
    pub fn again(&mut self, all: &[DisplayInfo]) {
        let k = display_at(all, self.at).map_or(self.at.w / self.born.width(), |d| units_of(d.scale));
        *self = Self::new(self.at, k);
    }
    pub fn go(&mut self, r: Rect) {
        (self.at, self.to) = (r, Some(r));
    }
    /// Brings the window where it belongs, and then goes after it. True when somebody moved it.
    pub fn follow(&mut self, ctx: &egui::Context) -> bool {
        let now = Map::of(ctx, self.at).global_rect(ctx.content_rect());
        if let Some(to) = self.to {
            if hold(ctx, to) {
                // Where the system left it, which may be a little to the side: nobody moved it.
                (self.at, self.to) = (now, None);
            }
            return false;
        }
        let moved = (now.x, now.y) != (self.at.x, self.at.y);
        self.at = now;
        moved
    }
}

/// Where somebody left a window, as the part of the free room of the display that is on its left and above it, 0..1: a
/// corner stays a corner on a display of another size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// `None` is the one being recorded, whichever it is.
    pub display: Option<u64>,
    pub x: f32,
    pub y: f32,
}
impl Spot {
    pub fn of(all: &[DisplayInfo], recorded: Rect, r: Rect) -> Option<Self> {
        let d = display_at(all, r)?;
        let part = |free: f32, before: f32| (before / free.max(1.0)).clamp(0.0, 1.0);
        Some(Self {
            display: (d.bounds != recorded).then_some(d.id),
            x: part(d.bounds.w - r.w, r.x - d.bounds.x),
            y: part(d.bounds.h - r.h, r.y - d.bounds.y),
        })
    }
    /// The same place for a window of `size`, in points. `None` when its display is no longer there.
    pub fn on(self, all: &[DisplayInfo], recorded: &DisplayInfo, size: egui::Vec2) -> Option<Rect> {
        let d = match self.display {
            Some(id) => all.iter().find(|d| d.id == id)?,
            None => recorded,
        };
        let (k, b) = (units_of(d.scale), d.bounds);
        let (w, h) = (size.x * k, size.y * k);
        let x = b.x + (b.w - w).max(0.0) * self.x;
        let y = b.y + (b.h - h).max(0.0) * self.y;
        Some(Rect::new(x, y, w, h))
    }
}

/// The display where the middle of something is.
pub fn display_at(all: &[DisplayInfo], r: Rect) -> Option<&DisplayInfo> {
    all.iter().find(|d| d.bounds.contains(r.center()))
}
/// Keeps a window of `size` inside `screen`, moving it as little as possible.
pub fn inside(screen: Rect, r: Rect) -> Rect {
    let x = r.x.min(screen.right() - r.w).max(screen.x);
    let y = r.y.min(screen.bottom() - r.h).max(screen.y);
    Rect::new(x, y, r.w, r.h)
}
pub fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_go_to_the_desktop_and_back() {
        // Second display of a Windows desktop at 150 %, to the left of the first one.
        let m = Map {
            origin: Vec2::new(-2560.0, 300.0),
            k: 1.5,
        };
        assert_eq!(m.global(pos2(100.0, 10.0)), Vec2::new(-2410.0, 315.0));
        assert_eq!(m.local(Vec2::new(-2410.0, 315.0)), pos2(100.0, 10.0));
        let r = Rect::new(-2000.0, 400.0, 300.0, 150.0);
        let back = m.global_rect(m.local_rect(r));
        assert!((back.w - r.w).abs() < 0.01 && (back.x - r.x).abs() < 0.01);
        assert!((back.h - r.h).abs() < 0.01 && (back.y - r.y).abs() < 0.01);
    }
    #[test]
    fn a_corner_is_a_corner_on_every_display() {
        let display = |id, bounds, scale| crate::fake::display(id, "", bounds, scale);
        let small = display(1, Rect::new(0.0, 0.0, 1440.0, 900.0), 1.0);
        let large = display(2, Rect::new(1440.0, -200.0, 3840.0, 2160.0), 2.0);
        let all = [small.clone(), large.clone()];
        let size = egui::vec2(300.0, 200.0);
        let corner = Rect::new(1140.0, 700.0, 300.0, 200.0);
        let s = Spot::of(&all, small.bounds, corner).unwrap();
        assert_eq!((s.display, s.x, s.y), (None, 1.0, 1.0));
        assert_eq!(s.on(&all, &small, size), Some(corner));
        // The other display is recorded now: the corner is one of its own.
        let there = s.on(&all, &large, size).unwrap();
        let end = (large.bounds.right(), large.bounds.bottom());
        assert_eq!((there.right(), there.bottom()), end);
        assert_eq!(there.w, 300.0 * units_of(2.0));
        // Left on purpose where nothing is recorded: it goes back there while that display is connected.
        let s = Spot::of(&all, large.bounds, corner).unwrap();
        assert_eq!(s.display, Some(1));
        assert_eq!(s.on(&all, &large, size), Some(corner));
        assert_eq!(s.on(&all[1..], &large, size), None);
        // Half out of the display, and out of all of them.
        let out = Rect::new(-100.0, 850.0, 300.0, 90.0);
        let out = Spot::of(&all, small.bounds, out).unwrap();
        assert_eq!((out.x, out.y), (0.0, 1.0));
        let gone = Rect::new(-900.0, 0.0, 300.0, 90.0);
        assert_eq!(Spot::of(&all, small.bounds, gone), None);
    }
    #[test]
    fn a_window_goes_where_it_was_told_and_then_follows_the_hand() {
        let ctx = egui::Context::default();
        // One pass while the system has the window at `at`: whether somebody moved it, and where it was told to go.
        let pass = |f: &mut Floating, at: (f32, f32)| {
            let r = egui::Rect::from_min_size(pos2(at.0, at.1), egui::vec2(300.0, 100.0));
            let root = egui::ViewportId::ROOT;
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, r.size())),
                ..Default::default()
            };
            input.viewports.entry(root).or_default().inner_rect = Some(r);
            let mut moved = false;
            let mut out = ctx.run_ui(input, |ui| moved = f.follow(ui.ctx()));
            out.textures_delta.clear();
            let told = out.viewport_output[&root].commands.iter().find_map(|c| match c {
                ViewportCommand::OuterPosition(p) => Some((p.x, p.y)),
                _ => None,
            });
            (moved, told)
        };
        let at = |x, y| Rect::new(x, y, 300.0, 100.0);
        let mut f = Floating::new(at(50.0, 60.0), 1.0);
        // The system put it somewhere else, which is not where somebody left it.
        assert_eq!(pass(&mut f, (0.0, 25.0)), (false, Some((50.0, 60.0))));
        assert_eq!(f.at, at(50.0, 60.0));
        assert_eq!(pass(&mut f, (50.0, 60.0)), (false, None));
        assert_eq!(pass(&mut f, (50.0, 60.0)), (false, None));
        // From here on it belongs to the hand.
        assert_eq!(pass(&mut f, (400.0, 10.0)), (true, None));
        assert_eq!(f.at, at(400.0, 10.0));
        assert_eq!(pass(&mut f, (400.0, 10.0)), (false, None));
        f.go(at(7.0, 8.0));
        assert_eq!(pass(&mut f, (400.0, 10.0)), (false, Some((7.0, 8.0))));
        // Rounded to a whole pixel, or not allowed there at all: nobody moved it.
        for (told, is) in [((50.4, 60.3), (50.0, 60.0)), ((50.0, 0.0), (50.0, 25.0))] {
            let mut f = Floating::new(at(told.0, told.1), 1.0);
            assert!((0..12).all(|_| !pass(&mut f, is).0), "{told:?}");
            assert!(pass(&mut f, (80.0, 90.0)).0);
        }
    }
    /// The controls of one recording and those of the next have the same name, but for the system they are another
    /// window. With displays of different scales, it is born in the wrong place every time.
    #[test]
    fn a_window_that_opens_again_is_brought_to_its_place_again() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let id = egui::ViewportId::from_hash_of("small");
        let main = |open: bool| {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                if open {
                    ui.ctx().show_viewport_deferred(id, Default::default(), |_, _| {});
                }
            });
            out.textures_delta.clear();
        };
        // One pass of it while the system has it at `x`: whether it was told to go somewhere else.
        let told = |x: f32| {
            let r = egui::Rect::from_min_size(pos2(x, 60.0), egui::vec2(300.0, 100.0));
            let mut input = egui::RawInput {
                viewport_id: id,
                ..Default::default()
            };
            input.viewports.entry(id).or_default().inner_rect = Some(r);
            let mut out = ctx.run_ui(input, |ui| {
                if super::super::bar::protect(ui.ctx()) {
                    hold(ui.ctx(), Rect::new(50.0, 60.0, 300.0, 100.0));
                }
            });
            out.textures_delta.clear();
            let all = &out.viewport_output[&id].commands;
            all.iter().any(|c| matches!(c, ViewportCommand::OuterPosition(_)))
        };
        for time in 1..=3 {
            main(true);
            // In its first pass it only asks to be left out of the recording.
            assert_eq!([told(900.0), told(900.0)], [false, true], "{time}");
            // Once it was there, the person may take it elsewhere.
            assert_eq!([told(50.0), told(400.0)], [false, false], "{time}");
            main(false);
        }
    }
    #[test]
    fn a_window_is_brought_back_into_the_display() {
        let s = Rect::new(0.0, 0.0, 1000.0, 800.0);
        assert_eq!(
            inside(s, Rect::new(900.0, -20.0, 300.0, 60.0)),
            Rect::new(700.0, 0.0, 300.0, 60.0)
        );
        // Larger than the display: the start is what matters.
        assert_eq!(inside(s, Rect::new(5.0, 5.0, 1200.0, 60.0)).x, 0.0);
    }
}
