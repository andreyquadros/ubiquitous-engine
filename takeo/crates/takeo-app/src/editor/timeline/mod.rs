//! The timeline. One painted widget: what happens on it is collected while the lanes are drawn and applied at the
//! end, always as edits of the document.

mod lanes;
mod paint;
mod peaks;

use lanes::Lanes;
pub use lanes::{layout_label, music_label, overlay_icon, overlay_label, Kind};
use peaks::Waves;

use super::desk::{place, Desk, Sel, Side, Tab};
use super::doc::{clock, length};
use super::engine::Engine;
use super::kit;
use super::text::*;
use crate::icons::regular as ic;
use crate::theme::{mono, semibold, Tokens};
use crate::widgets::icon_button;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Id as UiId, Key, Layout, Modifiers,
    Rangef, Rect, Response, RichText, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo,
};
use std::sync::Arc;
use takeo_core::model::*;
use takeo_core::ops::EditOp;
use takeo_core::time::{to_secs, TimeRange, Us, MS, SEC};

const RULER: f32 = 28.0;
const GAP: f32 = 4.0;
const HANDLE: f32 = 7.0;
const SNAP: f64 = 8.0;
/// Nothing can be made shorter than this with the mouse.
const MIN: Us = 200 * MS;

#[derive(Debug, Clone)]
enum Drag {
    Scrub,
    Range {
        from: Us,
    },
    /// An element, held at `grab` after its start.
    Item {
        sel: Sel,
        was: TimeRange,
        room: TimeRange,
        part: Part,
        grab: Us,
        moved: bool,
    },
    /// A clip of the main track changing places.
    Clip {
        id: Id,
        index: usize,
        grab: f32,
    },
    /// An edge of a clip. Applied when released: while the hand moves, nothing after it must run around.
    Edge {
        id: Id,
        index: usize,
        left: bool,
        delta: Us,
    },
}
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Body,
    Start,
    End,
}

pub struct Timeline {
    lanes: Lanes,
    waves: Waves,
    /// Points per second.
    pps: f64,
    /// Seconds at the left edge.
    scroll: f64,
    fitted: bool,
    width: f32,
    drag: Option<Drag>,
    guide: Option<Us>,
    /// The person moved the view by hand while it plays: stop following the needle.
    free: bool,
}
impl Default for Timeline {
    fn default() -> Self {
        Self {
            lanes: Lanes::default(),
            waves: Waves::default(),
            pps: 20.0,
            scroll: 0.0,
            fitted: false,
            width: 0.0,
            drag: None,
            guide: None,
            free: false,
        }
    }
}

/// Seconds to points and back. In f64: f32 loses whole frames on a long timeline at high zoom.
#[derive(Clone, Copy)]
struct Scale {
    left: f32,
    scroll: f64,
    pps: f64,
}
impl Scale {
    fn x(&self, t: Us) -> f32 {
        self.left + ((to_secs(t) - self.scroll) * self.pps) as f32
    }
    fn t(&self, x: f32) -> Us {
        takeo_core::time::secs(self.scroll + (x - self.left) as f64 / self.pps)
    }
    fn len(&self, px: f32) -> Us {
        takeo_core::time::secs(px as f64 / self.pps)
    }
}

impl Timeline {
    fn min_pps(&self, end: Us) -> f64 {
        (self.width as f64 / (to_secs(end) * 1.3).max(1.0)).clamp(0.02, 40.0)
    }
    pub fn fit(&mut self, end: Us) {
        let w = (self.width - 40.0).max(50.0) as f64;
        self.pps = (w / to_secs(end).max(1.0)).clamp(0.02, 200.0);
        self.scroll = 0.0;
    }
    /// `anchor` in points from the left edge stays where it is.
    pub fn zoom(&mut self, factor: f64, anchor: f32, end: Us) {
        let at = self.scroll + anchor as f64 / self.pps;
        self.pps = (self.pps * factor).clamp(self.min_pps(end), 1500.0);
        self.scroll = (at - anchor as f64 / self.pps).max(0.0);
        self.fitted = true;
    }
    /// Zooms around the needle when it is in sight.
    pub fn zoom_key(&mut self, factor: f64, d: &Desk) {
        let x = ((to_secs(d.playhead) - self.scroll) * self.pps) as f32;
        let x = if (0.0..self.width).contains(&x) {
            x
        } else {
            self.width / 2.0
        };
        self.zoom(factor, x, d.doc.duration());
    }
    #[cfg(test)]
    pub fn lanes_of(&mut self, d: &Desk) -> Vec<(Kind, usize)> {
        self.refresh(d);
        self.lanes.lanes.iter().map(|l| (l.kind, l.items.len())).collect()
    }
    fn refresh(&mut self, d: &Desk) {
        if self.lanes.rev != d.doc.rev() {
            self.lanes = Lanes::new(&d.doc);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, d: &mut Desk, engine: &Arc<dyn Engine>) {
        self.refresh(d);
        self.waves.poll();
        ui.spacing_mut().item_spacing.y = 0.0;
        self.toolbar(ui, d);
        if d.p().clips.is_empty() {
            self.nothing(ui, d);
            return;
        }
        let head = if ui.available_width() < 1040.0 {
            44.0
        } else {
            124.0
        };
        let area = ui.available_rect_before_wrap();
        self.width = area.width() - head;
        if !self.fitted && self.width > 50.0 {
            self.fit(d.doc.duration());
            self.fitted = true;
        }
        ui.painter().rect_filled(area, 0.0, Tokens::BG0);
        self.navigate(ui, area, head, d);

        let scale = Scale {
            left: area.left() + head,
            scroll: self.scroll,
            pps: self.pps,
        };
        let ruler = Rect::from_min_max(
            pos2(scale.left, area.top()),
            pos2(area.right(), area.top() + RULER),
        );
        let below = Rect::from_min_max(pos2(area.left(), area.top() + RULER), area.max);
        let height: f32 = self
            .lanes
            .lanes
            .iter()
            .map(|l| l.kind.height() + GAP)
            .sum::<f32>()
            + 10.0;
        let mut inner = ui.new_child(UiBuilder::new().max_rect(below));
        egui::ScrollArea::vertical()
            .id_salt("lanes")
            .auto_shrink(false)
            .show(&mut inner, |ui| {
                let size = vec2(below.width(), height.max(below.height()));
                let (rect, bg) = ui.allocate_exact_size(size, Sense::click_and_drag());
                self.tracks(ui, d, engine, rect, bg, scale, head);
            });
        // Above everything that scrolls vertically.
        self.ruler(ui, d, ruler, scale);
        self.finish_drag(ui, d, scale);
        let line = Stroke::new(1.0, Tokens::LINE);
        ui.painter().vline(scale.left, area.y_range(), line);
        ui.painter().hline(area.x_range(), ruler.bottom(), line);
        self.needle(ui, d, ruler, area, scale);
        ui.advance_cursor_after_rect(area);
    }

    fn nothing(&self, ui: &mut Ui, d: &mut Desk) {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 2.0 - 60.0).max(8.0));
            ui.label(
                RichText::new(t(K::EmptyTrack))
                    .font(semibold(14.0))
                    .color(Tokens::TEXT),
            );
            kit::note(ui, t(K::EmptyTrackHint));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() / 2.0 - 130.0).max(0.0));
                if kit::strong(ui, t(K::RecordNow)).clicked() {
                    d.ask = Some(super::desk::Ask::Record);
                }
                if ui.button(t(K::ImportVideo)).clicked() {
                    d.ask = Some(super::desk::Ask::PickVideo);
                }
            });
        });
    }

    // ------------------------------------------------------------------------------------- toolbar

    fn toolbar(&mut self, ui: &mut Ui, d: &mut Desk) {
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(10, 5))
            .show(ui, |ui| {
                kit::line(ui, 30.0, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    super::add::menu(ui, d);
                    ui.add_space(6.0);
                    if icon_button(ui, ic::SPLIT_HORIZONTAL, t(K::SplitHere)).clicked() {
                        d.split();
                    }
                    let can = d.range.is_some() || d.sel.id().is_some();
                    if ui
                        .add_enabled_ui(can, |ui| icon_button(ui, ic::TRASH, t(K::Delete)))
                        .inner
                        .clicked()
                    {
                        d.delete();
                    }
                    if let Some(r) = d.range {
                        self.range_actions(ui, d, r);
                    } else if let Sel::Cut { take, range } = d.sel.clone() {
                        ui.add_space(8.0);
                        let text = tf(K::RestoreN, &[("n", &length(range.len()))]);
                        if ui.button(text).clicked() {
                            d.restore(&take, range);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, ic::ARROWS_IN, t(K::FitAll)).clicked() {
                            self.fit(d.doc.duration());
                        }
                        if icon_button(ui, ic::MAGNIFYING_GLASS_PLUS, t(K::Closer)).clicked() {
                            self.zoom_key(1.5, d);
                        }
                        if icon_button(ui, ic::MAGNIFYING_GLASS_MINUS, t(K::Farther)).clicked() {
                            self.zoom_key(1.0 / 1.5, d);
                        }
                    });
                });
            });
    }
    fn range_actions(&mut self, ui: &mut Ui, d: &mut Desk, r: TimeRange) {
        ui.add_space(8.0);
        ui.label(
            RichText::new(length(r.len()))
                .font(mono(12.0))
                .color(Tokens::FOCUS),
        );
        ui.add_space(4.0);
        if ui
            .button(format!("{}  {}", ic::SCISSORS, t(K::CutRange)))
            .clicked()
        {
            d.delete();
            return;
        }
        ui.menu_button(format!("{}  {}", ic::GAUGE, t(K::Speed)), |ui| {
            for v in [0.5, 1.0, 1.5, 2.0, 4.0, 8.0] {
                if ui.button(format!("{}×", super::doc::number(v, 2))).clicked() {
                    d.doc.op(EditOp::SpeedRange {
                        start: r.start,
                        end: r.end,
                        speed: v,
                    });
                    d.range = None;
                    ui.close();
                }
            }
        });
        if ui
            .button(format!("{}  {}", ic::MAGNIFYING_GLASS_PLUS, t(K::ElZoom)))
            .clicked()
        {
            d.add_zoom();
        }
        if ui
            .button(format!("{}  {}", ic::CORNERS_OUT, t(K::LaneFull)))
            .clicked()
        {
            d.add_full();
        }
        if icon_button(ui, ic::X, t(K::ClearSelection)).clicked() {
            d.range = None;
        }
    }

    // ------------------------------------------------------------------------------- moving the view

    fn navigate(&mut self, ui: &Ui, area: Rect, head: f32, d: &Desk) {
        let end = d.doc.duration();
        let most = |s: &Self| (to_secs(end) - s.width as f64 / s.pps * 0.5).max(0.0);
        if let Some(pos) = ui
            .ctx()
            .pointer_hover_pos()
            .filter(|p| area.contains(*p) && ui.rect_contains_pointer(area))
        {
            // Pinch and Ctrl/Cmd + wheel zoom; the wheel runs along time, and with Shift or two fingers too.
            let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta()));
            if zoom != 1.0 {
                self.zoom(zoom as f64, (pos.x - area.left() - head).max(0.0), end);
                self.free = true;
            }
            let dx = if scroll.x.abs() > scroll.y.abs() {
                scroll.x
            } else if self.overflows(area.height() - RULER) {
                0.0
            } else {
                scroll.y
            };
            if dx != 0.0 {
                self.scroll -= dx as f64 / self.pps;
                self.free = true;
            }
        }
        if self.drag.is_some() && !matches!(self.drag, Some(Drag::Edge { .. })) {
            // Near an edge the view runs along with the hand.
            if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                let left = area.left() + head;
                let push = if p.x > area.right() - 24.0 {
                    p.x - (area.right() - 24.0)
                } else if p.x < left + 16.0 && self.scroll > 0.0 {
                    p.x - (left + 16.0)
                } else {
                    0.0
                };
                if push != 0.0 {
                    self.scroll += (push.clamp(-40.0, 40.0) * 0.35) as f64 / self.pps;
                    ui.ctx().request_repaint();
                }
            }
        } else if d.playing && !self.free {
            let x = (to_secs(d.playhead) - self.scroll) * self.pps;
            if x > self.width as f64 * 0.92 || x < 0.0 {
                self.scroll = to_secs(d.playhead) - self.width as f64 * 0.12 / self.pps;
            }
        }
        if !d.playing {
            self.free = false;
        }
        self.scroll = self.scroll.clamp(0.0, most(self));
    }
    fn overflows(&self, room: f32) -> bool {
        self.lanes
            .lanes
            .iter()
            .map(|l| l.kind.height() + GAP)
            .sum::<f32>()
            + 10.0
            > room
    }
    /// Brings a moment into view (the transcript or a key moved the needle).
    pub fn show_time(&mut self, t: Us) {
        if self.drag.is_some() {
            return;
        }
        let x = (to_secs(t) - self.scroll) * self.pps;
        if x < 0.0 || x > self.width as f64 - 20.0 {
            self.scroll = (to_secs(t) - self.width as f64 * 0.3 / self.pps).max(0.0);
        }
    }

    // --------------------------------------------------------------------------------------- lanes

    #[allow(clippy::too_many_arguments)]
    fn tracks(
        &mut self,
        ui: &mut Ui,
        d: &mut Desk,
        engine: &Arc<dyn Engine>,
        rect: Rect,
        bg: Response,
        s: Scale,
        head: f32,
    ) {
        let field = Rect::from_min_max(pos2(s.left, rect.top()), rect.max);
        let seen = field.intersect(ui.clip_rect());
        let end = d.doc.duration();
        let mut hand: Option<Drag> = None;
        let mut clicked: Option<Sel> = None;

        let mut lane_ui = ui.new_child(UiBuilder::new().max_rect(field));
        lane_ui.set_clip_rect(seen);
        let p = lane_ui.painter().clone();
        let mut y = rect.top() + 6.0;
        let mut main_lane = None;
        let mut named = None;
        for lane in &self.lanes.lanes {
            let h = lane.kind.height();
            let row = Rect::from_min_size(pos2(s.left, y), vec2(field.width(), h));
            y += h + GAP;
            if lane.kind != Kind::Caption {
                p.rect_filled(row, 0.0, Tokens::BG1.gamma_multiply(0.7));
            }
            // Rows of the same kind share one name.
            if named != Some(lane.kind) {
                named = Some(lane.kind);
                self.name(ui, rect, row, lane.kind, head);
            }
            if lane.kind == Kind::Main {
                main_lane = Some(row);
            }
            if lane.items.is_empty() {
                p.text(
                    pos2(s.left + 10.0, row.center().y),
                    Align2::LEFT_CENTER,
                    t(K::ZoomLaneHint),
                    FontId::proportional(11.5),
                    Tokens::TEXT3.gamma_multiply(0.8),
                );
            }
            let (from, to) = (s.t(seen.left()), s.t(seen.right()));
            let first = lane.items.partition_point(|i| i.range.end < from);
            for (n, item) in lane.items.iter().enumerate().skip(first) {
                if item.range.start > to {
                    break;
                }
                let r = Rect::from_min_max(
                    pos2(s.x(item.range.start), row.top()),
                    pos2(s.x(item.range.end).max(s.x(item.range.start) + 2.0), row.bottom()),
                )
                .shrink2(vec2(0.5, 0.0));
                let id = UiId::unique(("item", lane.kind, &item.sel.id(), n));
                let resp = lane_ui.interact(r, id, Sense::click_and_drag());
                let on = item.sel != Sel::None && item.sel == d.sel;
                resp.widget_info(|| {
                    WidgetInfo::selected(
                        Role::ListItem,
                        true,
                        on,
                        format!(
                            "{}: {}, {}",
                            lane.kind.label(),
                            item.label,
                            clock(item.range.start, false)
                        ),
                    )
                });
                let press = |ui: &Ui, r: &Response| {
                    // `drag_started` only fires after a few points, and the item would jump by them.
                    ui.input(|i| i.pointer.press_origin())
                        .or(r.interact_pointer_pos())
                        .map_or(0.0, |p| p.x)
                };
                let mut hot = resp.hovered() || resp.has_focus() || on;
                if lane.kind == Kind::Caption {
                    if resp.clicked() {
                        d.go(item.range.start + 1);
                        d.side = Some(Side::Transcript);
                        d.reveal = Some(item.range.start);
                    }
                    paint::caption(&p, r, seen, item, hot);
                    continue;
                }
                if r.width() > 3.0 * HANDLE {
                    for (salt, part) in [("start", Part::Start), ("end", Part::End)] {
                        let hr = match part {
                            Part::Start => Rect::from_min_max(r.min, pos2(r.left() + HANDLE, r.bottom())),
                            _ => Rect::from_min_max(pos2(r.right() - HANDLE, r.top()), r.max),
                        };
                        let h = lane_ui
                            .interact(hr, id.with(salt), Sense::click_and_drag())
                            .on_hover_cursor(CursorIcon::ResizeHorizontal);
                        hot |= h.hovered();
                        if h.clicked() {
                            clicked = Some(item.sel.clone());
                        }
                        if h.drag_started() {
                            hand = Some(match (&item.sel, lane.kind) {
                                (Sel::Clip(id), _) => Drag::Edge {
                                    id: id.clone(),
                                    index: n,
                                    left: part == Part::Start,
                                    delta: 0,
                                },
                                _ => Drag::Item {
                                    sel: item.sel.clone(),
                                    was: item.range,
                                    room: self.lanes.room(&item.sel, item.range, end),
                                    part,
                                    grab: 0,
                                    moved: false,
                                },
                            });
                            clicked = Some(item.sel.clone());
                        }
                    }
                }
                if resp.drag_started() && hand.is_none() {
                    let x = press(ui, &resp);
                    hand = Some(match &item.sel {
                        Sel::Clip(id) => Drag::Clip {
                            id: id.clone(),
                            index: n,
                            grab: x - r.left(),
                        },
                        _ => Drag::Item {
                            sel: item.sel.clone(),
                            was: item.range,
                            room: self.lanes.room(&item.sel, item.range, end),
                            part: Part::Body,
                            grab: s.t(x) - item.range.start,
                            moved: false,
                        },
                    });
                    clicked = Some(item.sel.clone());
                }
                if resp.clicked() {
                    clicked = Some(item.sel.clone());
                    if let (Kind::Main, Some(q)) = (lane.kind, resp.interact_pointer_pos()) {
                        d.go(s.t(q.x));
                    } else if d.playhead < item.range.start || d.playhead >= item.range.end {
                        // Selecting something shows it.
                        let mid = item.range.start + item.range.len().min(1600 * MS) / 2;
                        d.go(mid);
                    }
                }
                if lane.kind == Kind::Main {
                    let ctx = lane_ui.ctx().clone();
                    let waves = &mut self.waves;
                    let mut wave = |path: &str| waves.get(&ctx, engine, &d.doc.dir, path);
                    paint::clip(&p, r, seen, d, n, item, hot, on, s, &mut wave);
                } else {
                    let tip = resp.on_hover_text(format!("{}  {}", item.label, length(item.range.len())));
                    paint::item(&p, r, seen, lane.kind.color(), item, hot || tip.hovered(), on);
                }
            }
        }
        if let Some(row) = main_lane {
            if let Some(sel) = self.seams(&lane_ui, d, row, s, seen) {
                clicked = Some(sel);
                hand = None;
            }
        }

        // The empty part: a click moves the needle, a drag chooses a stretch.
        if hand.is_none() && clicked.is_none() {
            if let Some(q) = bg.interact_pointer_pos().filter(|q| q.x >= s.left) {
                if bg.clicked() {
                    d.select(Sel::None);
                    d.go(s.t(q.x));
                } else if bg.drag_started() {
                    let x = ui.input(|i| i.pointer.press_origin()).map_or(q.x, |p| p.x);
                    let from = s.t(x).clamp(0, end);
                    d.select(Sel::None);
                    hand = Some(Drag::Range {
                        from: self.snapped(from, s, None).0,
                    });
                }
                if bg.double_clicked() {
                    let zoom_row = self.row_of(rect, Kind::Zoom);
                    if zoom_row.is_some_and(|r| r.contains(q.y)) {
                        d.go(s.t(q.x));
                        d.add_zoom();
                    }
                }
            }
        }
        if let Some(sel) = clicked {
            if d.sel != sel {
                d.select(sel);
            } else {
                d.range = None;
            }
            if let Some(tab) = tab_of(&d.sel) {
                d.tab = tab;
            }
        }
        if hand.is_some() {
            self.drag = hand;
        }

        if let Some(r) = d.range {
            let x = Rangef::new(s.x(r.start), s.x(r.end));
            let r = Rect::from_x_y_ranges(x, seen.y_range());
            p.rect_filled(r, 0.0, Tokens::FOCUS.gamma_multiply(0.16));
            let line = Stroke::new(1.0, Tokens::FOCUS);
            p.vline(x.min, seen.y_range(), line);
            p.vline(x.max, seen.y_range(), line);
        }
        if let Some(row) = main_lane {
            self.ghosts(ui, &p, d, row, s);
        }
        if let Some(t) = self.guide {
            p.vline(s.x(t), seen.y_range(), Stroke::new(1.0, Tokens::WARN));
        }
    }

    fn row_of(&self, rect: Rect, kind: Kind) -> Option<Rangef> {
        let mut y = rect.top() + 6.0;
        for l in &self.lanes.lanes {
            if l.kind == kind {
                return Some(Rangef::new(y, y + kind.height()));
            }
            y += l.kind.height() + GAP;
        }
        None
    }

    fn name(&self, ui: &Ui, rect: Rect, row: Rect, kind: Kind, head: f32) {
        let p = ui.painter();
        let y = row.center().y;
        let small = head < 60.0;
        let at = pos2(rect.left() + if small { head / 2.0 } else { 24.0 }, y);
        p.text(
            at,
            Align2::CENTER_CENTER,
            kind.icon(),
            FontId::proportional(15.0),
            kind.color().lerp_to_gamma(Color32::WHITE, 0.35),
        );
        if !small {
            kit::elided(
                p,
                (pos2(rect.left() + 40.0, y), Align2::LEFT_CENTER),
                kind.label(),
                FontId::proportional(12.0),
                Tokens::TEXT2,
                head - 46.0,
            );
        }
        let r = Rect::from_min_max(
            pos2(rect.left(), row.top()),
            pos2(rect.left() + head, row.bottom()),
        );
        let resp = ui.interact(r, UiId::unique(("lane", kind)), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, kind.label()));
        if small {
            resp.on_hover_text(kind.label());
        }
    }

    /// Notches where something was cut out. Returns the one that was clicked.
    fn seams(&self, ui: &Ui, d: &mut Desk, row: Rect, s: Scale, seen: Rect) -> Option<Sel> {
        let mut out = None;
        let mut last = f32::NEG_INFINITY;
        let from = s.t(seen.left() - 8.0);
        let first = self.lanes.gaps.partition_point(|g| g.at < from);
        for (n, g) in self.lanes.gaps.iter().enumerate().skip(first) {
            let x = s.x(g.at);
            if x > seen.right() + 8.0 {
                break;
            }
            let on = d.sel
                == Sel::Cut {
                    take: g.take.clone(),
                    range: g.src,
                };
            let tight = x - last < 9.0;
            if tight && !on {
                // Too close together to aim at: from here they are only a texture.
                ui.painter().vline(
                    x,
                    Rangef::new(row.bottom() - 5.0, row.bottom()),
                    Stroke::new(1.0, Tokens::BG0),
                );
                continue;
            }
            last = x;
            let hit = Rect::from_center_size(pos2(x, row.bottom() - 9.0), vec2(14.0, 18.0));
            let resp = ui.interact(hit, UiId::unique(("seam", n)), Sense::click());
            let what = t(match g.reason {
                CutReason::Silence => K::CutSilence,
                CutReason::Filler => K::CutFiller,
                CutReason::Retake => K::CutRetake,
                CutReason::Ai => K::CutAi,
                CutReason::Manual => K::CutManual,
            });
            let label = format!("{what}, {}", length(g.src.len()));
            resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, label.clone()));
            paint::seam(
                ui.painter(),
                x,
                row,
                resp.hovered() || resp.has_focus(),
                on,
                g.reason,
            );
            let resp = resp.on_hover_ui(|ui| {
                ui.label(RichText::new(&label).color(Tokens::TEXT));
                ui.label(RichText::new(t(K::SeamHint)).size(11.5).color(Tokens::TEXT3));
            });
            if resp.double_clicked() {
                d.restore(&g.take, g.src);
                return None;
            }
            if resp.clicked() {
                d.go(g.at);
                out = Some(Sel::Cut {
                    take: g.take.clone(),
                    range: g.src,
                });
            }
        }
        out
    }

    /// What a drag of the main track would do, before it is done.
    fn ghosts(&self, ui: &Ui, p: &egui::Painter, d: &Desk, row: Rect, s: Scale) {
        let map = d.doc.map();
        match &self.drag {
            Some(Drag::Clip { index, grab, .. }) => {
                let (Some(q), Some(r)) = (ui.input(|i| i.pointer.interact_pos()), map.clip_range(*index))
                else {
                    return;
                };
                let w = ((s.x(r.end) - s.x(r.start)).min(260.0)).max(20.0);
                let left = q.x - grab.min(w - 10.0);
                let ghost = Rect::from_min_size(pos2(left, row.top() - 4.0), vec2(w, row.height()));
                p.rect_filled(ghost, 7, Tokens::VIDEO.gamma_multiply(0.75));
                p.rect_stroke(ghost, 7, Stroke::new(1.5, Tokens::FOCUS), StrokeKind::Inside);
                let to = self.drop_at(d, *index, s.t(q.x));
                if to != *index {
                    let at = if to > *index {
                        map.clip_range(to).map(|r| r.end)
                    } else {
                        map.clip_range(to).map(|r| r.start)
                    };
                    if let Some(at) = at {
                        p.vline(
                            s.x(at),
                            row.expand(4.0).y_range(),
                            Stroke::new(3.0, Tokens::FOCUS),
                        );
                    }
                }
            }
            Some(Drag::Edge {
                index, left, delta, ..
            }) => {
                let Some(r) = map.clip_range(*index) else { return };
                let edge = if *left { r.start } else { r.end };
                let (a, b) = (s.x(edge), s.x(edge + delta));
                let inward = if *left { *delta > 0 } else { *delta < 0 };
                let area = Rect::from_x_y_ranges(Rangef::new(a.min(b), a.max(b)), row.y_range());
                let fill = if inward {
                    Tokens::BG0.gamma_multiply(0.72)
                } else {
                    Tokens::VIDEO.gamma_multiply(0.45)
                };
                p.rect_filled(area, 0.0, fill);
                p.vline(b, row.y_range(), Stroke::new(3.0, Tokens::FOCUS));
                let text = format!("{}{}", if inward { "−" } else { "+" }, length(delta.abs()));
                let g = p.layout_no_wrap(text, mono(11.0), Tokens::TEXT);
                let at = pos2(
                    b - g.size().x / 2.0,
                    row.top() + (row.height() - g.size().y) / 2.0,
                );
                let tag = Rect::from_min_size(at, g.size()).expand2(vec2(6.0, 3.0));
                p.rect_filled(tag, 5, Tokens::BG4);
                p.galley(at, g, Tokens::TEXT);
            }
            _ => {}
        }
    }
    fn drop_at(&self, d: &Desk, from: usize, t: Us) -> usize {
        let map = d.doc.map();
        let n = d.p().clips.len();
        // Past the middle of a neighbour it takes its place.
        let mut to = from;
        for i in 0..n {
            let Some(r) = map.clip_range(i) else { continue };
            let mid = (r.start + r.end) / 2;
            if i < from && t < mid {
                return i;
            }
            if i > from && t > mid {
                to = i;
            }
        }
        to
    }

    // --------------------------------------------------------------------------------------- drags

    fn snapped(&self, t: Us, s: Scale, not: Option<TimeRange>) -> (Us, Option<Us>) {
        let tol = s.len(SNAP as f32);
        let near = |t: Us, extra: &[Us]| {
            let e = &self.lanes.edges;
            let i = e.partition_point(|e| *e < t);
            e[i.saturating_sub(2)..(i + 2).min(e.len())]
                .iter()
                .chain(extra)
                .copied()
                .filter(|e| not.is_none_or(|r| *e != r.start && *e != r.end))
                .filter(|e| (e - t).abs() < tol)
                .min_by_key(|e| (e - t).abs())
        };
        match near(t, &[]) {
            Some(e) => (e, Some(e)),
            None => (t, None),
        }
    }

    fn finish_drag(&mut self, ui: &Ui, d: &mut Desk, s: Scale) {
        self.guide = None;
        let Some(mut drag) = self.drag.take() else { return };
        let (pos, down, free) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_down(),
                i.modifiers.alt,
            )
        });
        let Some(pos) = pos else { return };
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            if let Drag::Item { moved: true, .. } = drag {
                d.undo();
            }
            return;
        }
        let end = d.doc.duration();
        let now = s.t(pos.x).clamp(0, end);
        let snap = |t: Us, not: Option<TimeRange>| {
            if free {
                (t, None)
            } else {
                let (v, g) = self.snapped(t, s, not);
                // The needle attracts too, and it is not an edge.
                if g.is_none() && (d.playhead - t).abs() < s.len(SNAP as f32) {
                    (d.playhead, Some(d.playhead))
                } else {
                    (v, g)
                }
            }
        };
        let mut guide = None;
        let mut cursor = CursorIcon::ResizeHorizontal;
        match &mut drag {
            Drag::Scrub => {
                cursor = CursorIcon::Default;
                if now != d.playhead {
                    d.go(now);
                }
            }
            Drag::Range { from } => {
                let (t, g) = snap(now, None);
                guide = g;
                let r = TimeRange::new((*from).min(t), (*from).max(t));
                d.range = (r.len() > s.len(3.0)).then_some(r);
            }
            Drag::Item {
                sel,
                was,
                room,
                part,
                grab,
                moved,
            } => {
                let r = match part {
                    Part::Body => {
                        cursor = CursorIcon::Grabbing;
                        let len = was.len();
                        let start = s.t(pos.x) - *grab;
                        let (a, ga) = snap(start, Some(*was));
                        let (b, gb) = snap(start + len, Some(*was));
                        // The edge that is nearer wins.
                        let start = match (ga, gb) {
                            (Some(_), Some(_)) if (b - start - len).abs() < (a - start).abs() => {
                                guide = gb;
                                b - len
                            }
                            (Some(_), _) => {
                                guide = ga;
                                a
                            }
                            (None, Some(_)) => {
                                guide = gb;
                                b - len
                            }
                            _ => start,
                        };
                        let start = start.clamp(room.start, (room.end - len).max(room.start));
                        TimeRange::new(start, start + len)
                    }
                    Part::Start => {
                        let (t, g) = snap(now, Some(*was));
                        guide = g;
                        TimeRange::new(t.clamp(room.start, (was.end - MIN).max(room.start)), was.end)
                    }
                    Part::End => {
                        let (t, g) = snap(now, Some(*was));
                        guide = g;
                        TimeRange::new(was.start, t.clamp((was.start + MIN).min(room.end), room.end))
                    }
                };
                if r != *was {
                    let op = place(d.p(), d.doc.map(), sel, r);
                    if let Some(op) = op {
                        *moved |= d.doc.edit(&[op], Some("timeline"));
                        // Later movements start from the place it has now, or rounding would add up; but a grab
                        // is measured from where the hand is, so the body keeps `was` only for its length.
                        *was = r;
                    }
                }
            }
            Drag::Clip { .. } => cursor = CursorIcon::Grabbing,
            Drag::Edge {
                index, left, delta, ..
            } => {
                let map = d.doc.map();
                if let (Some(r), Some(c)) = (map.clip_range(*index), d.p().clips.get(*index)) {
                    let edge = if *left { r.start } else { r.end };
                    let (t, g) = if free {
                        (s.t(pos.x), None)
                    } else {
                        // Only the needle: every other edge moves with this one.
                        let t = s.t(pos.x);
                        if (d.playhead - t).abs() < s.len(SNAP as f32) {
                            (d.playhead, Some(d.playhead))
                        } else {
                            (t, None)
                        }
                    };
                    guide = g;
                    let (grow_l, grow_r) = room_to_grow(d.p(), c);
                    *delta = if *left {
                        (t - edge).clamp(-grow_l, (r.len() - MIN).max(0))
                    } else {
                        (t - edge).clamp(-(r.len() - MIN).max(0), grow_r)
                    };
                    let frame = if *left {
                        edge + (*delta).max(0)
                    } else {
                        edge + (*delta).min(0) - 1
                    };
                    if !d.playing && frame != d.playhead && *delta != 0 {
                        d.go(frame);
                    }
                }
            }
        }
        self.guide = guide;
        if down {
            ui.ctx().set_cursor_icon(cursor);
            self.drag = Some(drag);
            return;
        }
        self.guide = None;
        match drag {
            Drag::Clip { id, index, .. } => {
                let to = self.drop_at(d, index, now);
                if to != index {
                    d.doc.op(EditOp::MoveClip { id, to });
                }
            }
            Drag::Edge {
                id,
                index,
                left,
                delta,
            } if delta != 0 => {
                if let Some(r) = trimmed(d, index, left, delta) {
                    if d.doc.op(EditOp::TrimClip {
                        id,
                        start: r.start,
                        end: r.end,
                    }) && left
                    {
                        if let Some(r) = d.doc.map().clip_range(index) {
                            d.go(r.start);
                        }
                    }
                }
            }
            _ => {}
        }
        d.doc.seal();
    }

    // -------------------------------------------------------------------------------- ruler, needle

    fn ruler(&mut self, ui: &mut Ui, d: &mut Desk, r: Rect, s: Scale) {
        let resp = ui.interact(r, UiId::unique("ruler"), Sense::click_and_drag());
        resp.widget_info(|| {
            WidgetInfo::slider(true, to_secs(d.playhead), t(K::Position)).tap(|i| {
                i.current_text_value = Some(clock(d.playhead, true));
            })
        });
        ui.painter().rect_filled(r, 0.0, Tokens::BG0);
        paint::ticks(&ui.painter_at(r), r, s);
        let shift = ui.input(|i| i.modifiers.shift);
        if self.drag.is_none() {
            if let Some(p) = resp.interact_pointer_pos() {
                if resp.drag_started() && shift {
                    d.select(Sel::None);
                    self.drag = Some(Drag::Range {
                        from: s.t(p.x).clamp(0, d.doc.duration()),
                    });
                } else if resp.is_pointer_button_down_on() || resp.clicked() {
                    d.range = None;
                    d.go(s.t(p.x));
                    if resp.drag_started() {
                        self.drag = Some(Drag::Scrub);
                    }
                }
            }
        }
        // Chapters.
        let end = d.doc.duration();
        let mut chosen = None;
        for (i, (at, title, id)) in self.lanes.flags.iter().enumerate() {
            let x = s.x(*at);
            let next = self.lanes.flags.get(i + 1).map_or(end, |f| f.0);
            let room = (s.x(next) - x - 4.0).clamp(14.0, 170.0);
            if x > r.right() || x + room < r.left() {
                continue;
            }
            let on = d.sel == Sel::Chapter(id.clone());
            let tag = Rect::from_min_size(pos2(x, r.top() + 1.0), vec2(room.min(140.0), 15.0));
            let resp = ui.interact(
                tag.intersect(r),
                UiId::unique(("chapter", id)),
                Sense::click_and_drag(),
            );
            resp.widget_info(|| {
                WidgetInfo::selected(
                    Role::ListItem,
                    true,
                    on,
                    format!("{}: {title}, {}", t(K::Chapter), clock(*at, false)),
                )
            });
            paint::flag(&ui.painter_at(r), x, r, tag, title, on || resp.hovered());
            if resp.clicked() || resp.drag_started() {
                chosen = Some((Sel::Chapter(id.clone()), *at, resp.drag_started()));
            }
            resp.on_hover_text(title);
        }
        if let Some((sel, at, dragged)) = chosen {
            d.select(sel.clone());
            d.tab = Tab::Publish;
            if dragged {
                let x = ui.input(|i| i.pointer.press_origin()).map_or(0.0, |p| p.x);
                self.drag = Some(Drag::Item {
                    sel,
                    was: TimeRange::new(at, at),
                    room: TimeRange::new(0, end),
                    part: Part::Body,
                    grab: s.t(x) - at,
                    moved: false,
                });
            } else {
                d.go(at);
            }
        }
    }

    fn needle(&self, ui: &Ui, d: &Desk, ruler: Rect, area: Rect, s: Scale) {
        let x = ui.painter().round_to_pixel_center(s.x(d.playhead));
        if x < ruler.left() - 1.0 || x > area.right() {
            return;
        }
        let p = ui.painter_at(Rect::from_min_max(pos2(ruler.left() - 7.0, area.top()), area.max));
        p.vline(
            x,
            Rangef::new(ruler.bottom() - 10.0, area.bottom()),
            Stroke::new(1.5, Color32::WHITE),
        );
        p.rect_filled(
            Rect::from_center_size(pos2(x, ruler.bottom() - 6.0), vec2(11.0, 12.0)),
            CornerRadius {
                nw: 3,
                ne: 3,
                sw: 5,
                se: 5,
            },
            Color32::WHITE,
        );
    }

    /// Keys that act on the timeline, when nobody is typing.
    pub fn keys(&mut self, ui: &Ui, d: &mut Desk) {
        let none = Modifiers::NONE;
        if kit::pressed(ui, none, Key::Plus) || kit::pressed(ui, none, Key::Equals) {
            self.zoom_key(1.5, d);
        }
        if kit::pressed(ui, none, Key::Minus) {
            self.zoom_key(1.0 / 1.5, d);
        }
        if kit::pressed(ui, none, Key::Num0) {
            self.fit(d.doc.duration());
        }
        for (key, start) in [(Key::I, true), (Key::O, false)] {
            if kit::pressed(ui, none, key) {
                let end = d.doc.duration();
                let r = d.range.unwrap_or(TimeRange::new(0, end));
                let r = if start {
                    TimeRange::new(d.playhead, r.end.max(d.playhead))
                } else {
                    TimeRange::new(r.start.min(d.playhead), d.playhead)
                };
                d.sel = Sel::None;
                d.range = (r.len() > 0).then_some(r);
            }
        }
    }
}

trait Tap: Sized {
    fn tap(mut self, f: impl FnOnce(&mut Self)) -> Self {
        f(&mut self);
        self
    }
}
impl Tap for WidgetInfo {}

pub fn tab_of(s: &Sel) -> Option<Tab> {
    Some(match s {
        Sel::Zoom(_) | Sel::Full(_) => Tab::Zoom,
        Sel::Camera(_) => Tab::Camera,
        Sel::Overlay(_) => Tab::Elements,
        Sel::Music(_) => Tab::Sound,
        Sel::Chapter(_) => Tab::Publish,
        Sel::None | Sel::Clip(_) | Sel::Cut { .. } => return None,
    })
}

/// How much longer a clip can become on each side, in timeline time.
fn room_to_grow(p: &Project, c: &Clip) -> (Us, Us) {
    match &c.source {
        ClipSource::Take { take } => {
            let d = p.take(take).map_or(c.range.end, |t| t.duration);
            (c.range.start.max(0), (d - c.range.end).max(0))
        }
        ClipSource::Card { .. } => (30 * SEC, 30 * SEC),
    }
}
/// The range of the source once an edge has moved by `delta` of finished video.
fn trimmed(d: &Desk, index: usize, left: bool, delta: Us) -> Option<TimeRange> {
    let map = d.doc.map();
    let c = d.p().clips.get(index)?;
    let out = map.clip_range(index)?;
    if matches!(c.source, ClipSource::Card { .. }) {
        let len = c.range.len() + if left { -delta } else { delta };
        return Some(TimeRange::new(c.range.start, c.range.start + len.max(MIN)));
    }
    let mut r = c.range;
    match (left, delta > 0) {
        (true, true) => r.start = map.at(out.start + delta)?.to_source(out.start + delta),
        (true, false) => r.start += delta,
        (false, true) => r.end += delta,
        (false, false) => r.end = map.at(out.end + delta)?.to_source(out.end + delta),
    }
    (!r.is_empty()).then_some(r)
}

/// Lets the painter see what it needs without the rest.
type Wave<'a> = &'a mut dyn FnMut(&str) -> Option<Arc<peaks::Peaks>>;
