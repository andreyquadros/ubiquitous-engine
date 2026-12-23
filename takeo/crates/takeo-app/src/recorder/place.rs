//! Between the desktop and our windows.
//!
//! The capture speaks in *global units*: physical pixels on Windows, points on macOS. egui speaks in points of one
//! window, whose size depends on the display it is on. Everything that crosses from one to the other passes here.

use egui::{pos2, Pos2, ViewportCommand};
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

/// Puts the window of `ctx` where it belongs and insists a few times: with displays of different scales, the first
/// request is understood with the scale of the display where the window was born. True once it is there; from then
/// on the person may move it.
pub fn hold(ctx: &egui::Context, want: Rect) -> bool {
    const TRIES: u8 = 8;
    let Some(now) = ctx.input(|i| i.viewport().inner_rect) else {
        return true;
    };
    let id = egui::Id::unique(("place", ctx.viewport_id()));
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
