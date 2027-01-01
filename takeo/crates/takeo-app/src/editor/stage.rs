//! The picture, what can be grabbed on it, and the controls below.

use super::desk::{Ask, Desk, Sel, Tab};
use super::doc::clock;
use super::geometry::{self as geo, Grip, Places, Shape};
use super::kit;
use super::pen::{Pen, PenEnd};
use super::preview::{Now, Preview, Status};
use super::text::*;
use crate::icons::{fill, regular as ic};
use crate::said::sentence;
use crate::theme::{mono, Tokens};
use crate::widgets::icon_button;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Id as UiId, Key, Layout, Modifiers,
    Pos2, Rect, RichText, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo,
};
use takeo_core::geom;
use takeo_core::model::*;
use takeo_core::ops::EditOp;

const TRANSPORT: f32 = 46.0;
/// How far from a grip the pointer still takes it.
const REACH: f32 = 9.0;

#[derive(Debug, Clone, PartialEq)]
enum Target {
    Overlay(Id),
    Camera,
    /// The point a fixed zoom looks at.
    Focus(Id),
}
#[derive(Debug, Clone)]
struct Hand {
    what: Target,
    grip: Grip,
    from: Pos2,
    /// Space of the element, in points, as it was when the hand closed: a zoom that moves under the hand must not
    /// change what a centimetre means.
    space: Rect,
    shape: Shape,
    /// Side of the camera and its size in the document at that moment.
    size: (f32, f32),
}

#[derive(Default)]
pub struct Stage {
    hand: Option<Hand>,
    guides: (Option<f32>, Option<f32>),
    pub pen: Option<Pen>,
    /// Only the picture, as large as the window.
    pub theater: bool,
}

/// From pixels of the drawn frame to points of the window.
#[derive(Clone, Copy)]
struct View {
    rect: Rect,
    k: f32,
}
impl View {
    fn rect(&self, r: geom::Rect) -> Rect {
        Rect::from_min_size(self.rect.min + vec2(r.x, r.y) * self.k, vec2(r.w, r.h) * self.k)
    }
}
fn inside(space: Rect, r: geom::Rect) -> Rect {
    Rect::from_min_size(
        space.min + vec2(r.x * space.width(), r.y * space.height()),
        vec2(r.w * space.width(), r.h * space.height()),
    )
}
fn at(space: Rect, p: geom::Vec2) -> Pos2 {
    space.min + vec2(p.x * space.width(), p.y * space.height())
}
/// Where the text of the selected element is edited, so that a double click on the picture can jump there.
pub fn text_field() -> UiId {
    UiId::unique("element-text")
}

impl Stage {
    pub fn ui(&mut self, ui: &mut Ui, d: &mut Desk, preview: &mut Preview, now: &Now) {
        let area = ui.available_rect_before_wrap();
        let margin = if self.theater { 0.0 } else { 16.0 };
        let video = Rect::from_min_max(
            area.min + vec2(margin, margin),
            pos2(area.right() - margin, area.bottom() - TRANSPORT),
        );
        let (w, h) = d.p().output_size(1080);
        let ratio = w as f32 / h.max(1) as f32;
        let width = video.width().min(video.height() * ratio).max(2.0);
        let r = Rect::from_center_size(video.center(), vec2(width, width / ratio));
        // On whole pixels and drawn at exactly that size, the picture is never resampled.
        let ppp = ui.pixels_per_point();
        let r = egui::emath::GuiRounding::round_to_pixels(r, ppp);
        preview.resize([
            (r.width() * ppp).round() as u32,
            (r.height() * ppp).round() as u32,
        ]);
        self.picture(ui, d, preview, now, r);
        let bar = Rect::from_min_max(pos2(area.left(), area.bottom() - TRANSPORT), area.max);
        self.transport(ui, d, bar);
        ui.advance_cursor_after_rect(area);
    }

    pub fn take_pen(&mut self, d: &mut Desk) {
        d.play = Some(false);
        d.sel = Sel::None;
        d.range = None;
        self.pen = Some(Pen::new(d));
        d.drawing = true;
    }

    fn nothing(&self, ui: &mut Ui, d: &mut Desk, r: Rect, round: CornerRadius) {
        ui.painter().rect_filled(r, round, Tokens::BG1);
        let mut c = ui.new_child(
            UiBuilder::new()
                .max_rect(r)
                .layout(Layout::top_down(Align::Center)),
        );
        c.add_space((r.height() / 2.0 - 90.0).max(0.0));
        kit::empty(&mut c, ic::MONITOR, t(K::EmptyTrack), t(K::EmptyTrackHint));
        if kit::strong(&mut c, t(K::RecordNow)).clicked() {
            d.ask = Some(Ask::Record);
        }
        c.add_space(2.0);
        if kit::quiet(&mut c, t(K::ImportVideo)).clicked() {
            d.ask = Some(Ask::PickVideo);
        }
    }

    fn picture(&mut self, ui: &mut Ui, d: &mut Desk, preview: &mut Preview, now: &Now, r: Rect) {
        let round = CornerRadius::same(if self.theater { 0 } else { 8 });
        if d.p().clips.is_empty() {
            self.nothing(ui, d, r, round);
            return;
        }
        let resp = ui.interact(r, UiId::unique("picture"), Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, t(K::Preview)));
        match (&now.status, preview.texture()) {
            (_, Some(id)) => {
                let shape = egui::epaint::RectShape::filled(r, round, Color32::WHITE)
                    .with_texture(id, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
                ui.painter().add(shape);
            }
            _ => {
                ui.painter().rect_filled(r, round, Tokens::BG1);
            }
        }
        match &now.status {
            Status::Loading => {
                ui.put(
                    Rect::from_center_size(r.center() - vec2(0.0, 14.0), Vec2::splat(22.0)),
                    egui::Spinner::new().size(22.0).color(Tokens::TEXT3),
                );
                ui.painter().text(
                    r.center() + vec2(0.0, 18.0),
                    Align2::CENTER_CENTER,
                    t(K::Opening),
                    FontId::proportional(13.0),
                    Tokens::TEXT2,
                );
                return;
            }
            Status::Failed(e) => {
                ui.painter()
                    .rect_filled(r, round, Tokens::BG0.gamma_multiply(0.9));
                let mut c = ui.new_child(
                    UiBuilder::new()
                        .max_rect(r.shrink2(vec2(r.width() * 0.15, 0.0)))
                        .layout(Layout::top_down(Align::Center)),
                );
                c.add_space((r.height() / 2.0 - 60.0).max(0.0));
                c.label(RichText::new(ic::WARNING_CIRCLE).size(26.0).color(Tokens::WARN));
                c.label(
                    RichText::new(t(K::PreviewFailed))
                        .font(crate::theme::semibold(14.0))
                        .color(Tokens::TEXT),
                );
                kit::note(&mut c, &sentence(e));
                return;
            }
            Status::Ready => {}
        }
        let Some(frame) = &now.frame else { return };
        let take = d.doc.map().at(d.playhead).and_then(|s| s.take.clone());
        let p = d.p().clone();
        let places = Places::of(frame, take.and_then(|t| p.take(&t)));
        let view = View {
            rect: r,
            k: r.width() / (frame.width.max(1) as f32),
        };
        if self.pen.is_some() {
            self.draw(ui, d, &resp, &places, view);
            return;
        }
        if d.playing || self.theater {
            if resp.clicked() {
                d.play = Some(!d.playing);
            }
            return;
        }
        self.touch(ui, d, &resp, &places, view);
    }

    fn draw(&mut self, ui: &mut Ui, d: &mut Desk, resp: &egui::Response, places: &Places, view: View) {
        let Some(pen) = &mut self.pen else { return };
        let area = places.space(pen.space);
        let mut child = ui.new_child(UiBuilder::new().max_rect(view.rect));
        child.set_clip_rect(view.rect.intersect(ui.clip_rect()));
        pen.draw(&child, resp, view.rect(area.unwrap_or(places.canvas)));
        // Not before the first stroke: a whiteboard that has just come is not in this picture yet.
        if area.is_none() && !pen.strokes.is_empty() {
            pen.space = Space::Canvas;
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        ui.painter().rect_stroke(
            view.rect.expand(2.0),
            9,
            Stroke::new(2.0, Tokens::FOCUS),
            StrokeKind::Outside,
        );
        let mut end = PenEnd::Going;
        egui::Area::new(UiId::unique("pen-tools"))
            .order(egui::Order::Middle)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(pos2(view.rect.center().x, view.rect.top() + 10.0))
            .show(ui.ctx(), |ui| end = pen.toolbar(ui));
        if kit::pressed(ui, Modifiers::NONE, Key::Escape) {
            end = PenEnd::Cancel;
        }
        if kit::pressed(ui, Modifiers::NONE, Key::Enter) {
            end = PenEnd::Done;
        }
        match end {
            PenEnd::Going => {}
            PenEnd::Cancel => self.pen = None,
            PenEnd::Done => {
                if let Some(pen) = self.pen.take() {
                    pen.commit(d);
                }
            }
        }
        d.drawing = self.pen.is_some();
    }

    /// Selecting, moving and resizing on the picture.
    fn touch(&mut self, ui: &Ui, d: &mut Desk, resp: &egui::Response, places: &Places, view: View) {
        let map = d.doc.map().clone();
        let painter = ui.painter_at(view.rect.expand(8.0));
        let space_of = |o: &Overlay| places.space(geo::space_of(o)).map(|r| view.rect(r));
        let on_screen: Vec<Overlay> = d
            .p()
            .overlays
            .iter()
            .filter(|o| map.shown(o).iter().any(|r| r.contains(d.playhead)))
            .cloned()
            .collect();
        // Where the person takes the whole picture there is nothing to move, and a click is a click on the picture.
        let whole = view.rect.size() * 0.95;
        let camera = places.camera.map(|r| view.rect(r));
        let camera = camera.filter(|c| c.width() < whole.x || c.height() < whole.y);
        // A quick hand is already elsewhere when a drag is noticed: what counts is where it went down.
        let pointer = ui
            .input(|i| i.pointer.press_origin().or(i.pointer.hover_pos()))
            .filter(|p| resp.contains_pointer() && view.rect.expand(8.0).contains(*p));

        // Grips of what is selected come first, then the topmost thing under the pointer.
        let mut under: Option<(Target, Grip, CursorIcon)> = None;
        if let Some(p) = pointer.filter(|_| self.hand.is_none()) {
            if let Some((o, space)) = on_screen
                .iter()
                .find(|o| d.sel == Sel::Overlay(o.id.clone()))
                .and_then(|o| Some((o, space_of(o)?)))
            {
                if let Some((g, c)) = grip_at(&places.shape(o), space, p) {
                    under = Some((Target::Overlay(o.id.clone()), g, c));
                }
            }
            if let (Some((id, f)), None) = (self.focus(d, places, view), &under) {
                if f.distance(p) < 14.0 {
                    under = Some((Target::Focus(id), Grip::Body, CursorIcon::Grab));
                }
            }
            if under.is_none() && d.tab == Tab::Camera {
                if let Some(c) = camera {
                    for (ex, ey) in geo::CORNERS {
                        if edge(c, ex, ey).distance(p) < REACH {
                            under = Some((Target::Camera, Grip::Edge(ex, ey), resize_icon(ex, ey)));
                        }
                    }
                }
            }
            if under.is_none() {
                under = on_screen
                    .iter()
                    .rev()
                    .filter(|o| !matches!(o.kind, OverlayKind::Board { .. }))
                    .find(|o| space_of(o).is_some_and(|s| hit(&places.shape(o), s, p)))
                    .map(|o| (Target::Overlay(o.id.clone()), Grip::Body, CursorIcon::Grab));
            }
            if under.is_none() && camera.is_some_and(|c| c.contains(p)) {
                under = Some((Target::Camera, Grip::Body, CursorIcon::Grab));
            }
        }

        if let Some((what, _, icon)) = &under {
            ui.ctx().set_cursor_icon(*icon);
            let shown = match what {
                Target::Overlay(id) if d.sel != Sel::Overlay(id.clone()) => on_screen
                    .iter()
                    .find(|o| o.id == *id)
                    .and_then(|o| Some(bounds(&places.shape(o), space_of(o)?))),
                Target::Camera if d.tab != Tab::Camera => {
                    resp.clone().on_hover_text_at_pointer(t(K::DressCamera));
                    camera
                }
                _ => None,
            };
            if let Some(b) = shown {
                // The colour of what is selected: white would not be seen over a white page.
                let line = Stroke::new(1.5, Tokens::FOCUS);
                painter.rect_stroke(b.expand(3.0), 5, line, StrokeKind::Outside);
            }
        }

        if resp.drag_started() {
            kit::leave_field(ui);
        }
        if resp.clicked() || resp.drag_started() {
            match &under {
                Some((Target::Overlay(id), ..)) => {
                    d.select(Sel::Overlay(id.clone()));
                    d.tab = Tab::Elements;
                }
                Some((Target::Camera, ..)) => {
                    d.select(Sel::None);
                    d.tab = Tab::Camera;
                }
                Some((Target::Focus(_), ..)) => {}
                None if resp.clicked() => {
                    if d.sel == Sel::None && d.range.is_none() {
                        d.play = Some(true);
                    }
                    d.select(Sel::None);
                }
                None => {}
            }
        }
        if resp.double_clicked() {
            if let Some((Target::Overlay(_), ..)) = &under {
                ui.memory_mut(|m| m.request_focus(text_field()));
            }
        }
        if let (true, Some((what, grip, _)), Some(from)) =
            (resp.drag_started(), under, ui.input(|i| i.pointer.press_origin()))
        {
            self.hand = self.grab(d, &what, grip, from, places, view, &on_screen, camera);
        }
        self.pull(ui, d, view, camera);
        self.nudge(ui, d, places, view);

        // What is selected, with its grips.
        let guide = Stroke::new(1.0, Tokens::FOCUS);
        if let Some(x) = self.guides.0 {
            painter.vline(x, view.rect.y_range(), guide);
        }
        if let Some(y) = self.guides.1 {
            painter.hline(view.rect.x_range(), y, guide);
        }
        if let Sel::Overlay(id) = &d.sel {
            // The document may just have changed under the hand.
            if let Some(o) = d.p().overlays.iter().find(|o| o.id == *id) {
                if on_screen.iter().any(|s| s.id == *id) {
                    if let Some(s) = space_of(o) {
                        outline(&painter, &places.shape(o), s);
                    }
                }
            }
        }
        if d.tab == Tab::Camera && matches!(d.sel, Sel::None | Sel::Camera(_)) {
            if let Some(c) = camera.filter(|c| c.width() < view.rect.width() * 0.95) {
                box_with_grips(&painter, c, &geo::CORNERS);
            }
        }
        if let Some((_, f)) = self.focus(d, places, view) {
            painter.circle(
                f,
                11.0,
                Color32::from_black_alpha(90),
                Stroke::new(2.0, Color32::WHITE),
            );
            painter.circle_filled(f, 3.0, Color32::WHITE);
        }
    }

    /// Centre of the selected zoom on the picture, when it is a fixed point.
    fn focus(&self, d: &Desk, places: &Places, view: View) -> Option<(Id, Pos2)> {
        let Sel::Zoom(id) = &d.sel else { return None };
        let z = d.p().zooms.iter().find(|z| z.id == *id)?;
        let ZoomFocus::Fixed { at: f } = z.focus else {
            return None;
        };
        let here = d
            .doc
            .map()
            .resolve(&z.span)
            .iter()
            .any(|r| r.contains(d.playhead));
        let screen = places.screen.filter(|_| here)?;
        Some((id.clone(), at(view.rect(screen), f)))
    }

    #[allow(clippy::too_many_arguments)]
    fn grab(
        &self,
        d: &Desk,
        what: &Target,
        grip: Grip,
        from: Pos2,
        places: &Places,
        view: View,
        on_screen: &[Overlay],
        camera: Option<Rect>,
    ) -> Option<Hand> {
        let (space, shape, size) = match what {
            Target::Overlay(id) => {
                let o = on_screen.iter().find(|o| o.id == *id)?;
                let space = view.rect(places.space(geo::space_of(o))?);
                (space, places.shape(o), (0.0, 0.0))
            }
            Target::Focus(_) => {
                let f = self.focus(d, places, view)?.1;
                let space = view.rect(places.screen?);
                let p = (f - space.min) / space.size();
                (space, Shape::Point(geom::Vec2::new(p.x, p.y)), (0.0, 0.0))
            }
            Target::Camera => {
                let c = camera?;
                let p = (c.center() - view.rect.min) / view.rect.size();
                (
                    view.rect,
                    Shape::Point(geom::Vec2::new(p.x, p.y)),
                    (c.height(), d.p().camera.size),
                )
            }
        };
        Some(Hand {
            what: what.clone(),
            grip,
            from,
            space,
            shape,
            size,
        })
    }

    fn pull(&mut self, ui: &Ui, d: &mut Desk, view: View, camera: Option<Rect>) {
        self.guides = (None, None);
        let Some(hand) = self.hand.clone() else { return };
        let (pos, down, free) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_down(),
                i.modifiers.alt,
            )
        });
        let Some(pos) = pos.filter(|_| down) else {
            self.hand = None;
            return;
        };
        let v = (pos - hand.from) / hand.space.size();
        let mut delta = geom::Vec2::new(v.x, v.y);
        match &hand.what {
            Target::Overlay(id) => {
                ui.ctx().set_cursor_icon(match hand.grip {
                    Grip::Edge(x, y) => resize_icon(x, y),
                    _ => CursorIcon::Grabbing,
                });
                let mut new = geo::moved(&hand.shape, hand.grip, delta);
                if let (Some((r, _)), Grip::Body, false) = (new.sides(), hand.grip, free) {
                    let tol = geom::Vec2::new(7.0 / hand.space.width(), 7.0 / hand.space.height());
                    let (by, gx, gy) = geo::snap(r, tol);
                    delta = delta + by;
                    new = geo::moved(&hand.shape, hand.grip, delta);
                    self.guides = (
                        gx.map(|x| hand.space.left() + x * hand.space.width()),
                        gy.map(|y| hand.space.top() + y * hand.space.height()),
                    );
                }
                let Some(mut o) = d.p().overlays.iter().find(|o| o.id == *id).cloned() else {
                    self.hand = None;
                    return;
                };
                let was = o.clone();
                geo::set_shape(&mut o.kind, &new);
                if o != was {
                    d.doc
                        .edit(&[EditOp::PutOverlay { overlay: Box::new(o) }], Some("stage"));
                }
            }
            Target::Focus(id) => {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                let Shape::Point(p) = geo::moved(&hand.shape, Grip::Body, delta) else {
                    return;
                };
                if let Some(mut zoom) = d.p().zooms.iter().find(|z| z.id == *id).cloned() {
                    zoom.focus = ZoomFocus::Fixed { at: p };
                    d.doc.edit(&[EditOp::PutZoom { zoom }], Some("stage"));
                }
            }
            Target::Camera => match hand.grip {
                Grip::Edge(ex, ey) => {
                    ui.ctx().set_cursor_icon(resize_icon(ex, ey));
                    // The larger of the two movements, measured outwards.
                    let out = ((pos.x - hand.from.x) * ex as f32).max((pos.y - hand.from.y) * ey as f32);
                    let k = ((hand.size.0 + out) / hand.size.0.max(1.0)).max(0.1);
                    let mut c = d.p().camera.clone();
                    c.size = (hand.size.1 * k).clamp(0.08, 0.7);
                    if c != d.p().camera {
                        d.doc.edit(&[EditOp::SetCamera { camera: c }], Some("stage"));
                    }
                }
                _ => {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    let Shape::Point(p) = geo::moved(&hand.shape, Grip::Body, delta) else {
                        return;
                    };
                    let size = camera.map_or(Vec2::ZERO, |c| c.size() / view.rect.size());
                    let short = view.rect.width().min(view.rect.height());
                    let margin = Vec2::splat(d.p().camera.margin * short) / view.rect.size();
                    let layout = geo::camera_drop(
                        p,
                        geom::Vec2::new(size.x, size.y),
                        geom::Vec2::new(margin.x, margin.y),
                    );
                    set_layout(d, layout, Some("stage"));
                }
            },
        }
    }

    /// Alt + arrows move what is selected without the mouse.
    fn nudge(&mut self, ui: &Ui, d: &mut Desk, places: &Places, view: View) {
        let Sel::Overlay(id) = &d.sel else { return };
        if !kit::keys_free(ui) {
            return;
        }
        let mut v = Vec2::ZERO;
        for (k, dir) in [
            (Key::ArrowLeft, vec2(-1.0, 0.0)),
            (Key::ArrowRight, vec2(1.0, 0.0)),
            (Key::ArrowUp, vec2(0.0, -1.0)),
            (Key::ArrowDown, vec2(0.0, 1.0)),
        ] {
            if kit::pressed(ui, Modifiers::ALT, k) {
                v += dir;
            }
        }
        if v == Vec2::ZERO {
            return;
        }
        let Some(mut o) = d.p().overlays.iter().find(|o| o.id == *id).cloned() else {
            return;
        };
        let Some(space) = places.space(geo::space_of(&o)) else {
            return;
        };
        let space = view.rect(space);
        let by = geom::Vec2::new(v.x * 4.0 / space.width(), v.y * 4.0 / space.height());
        let s = geo::moved(&places.shape(&o), Grip::Body, by);
        geo::set_shape(&mut o.kind, &s);
        d.doc
            .edit(&[EditOp::PutOverlay { overlay: Box::new(o) }], Some("nudge"));
    }

    // ------------------------------------------------------------------------------------ transport

    fn transport(&mut self, ui: &mut Ui, d: &mut Desk, r: Rect) {
        let mid = r.center().x;
        let build = |r: Rect, l: Layout| UiBuilder::new().max_rect(r.shrink2(vec2(12.0, 0.0))).layout(l);
        ui.scope_builder(build(r, Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if !self.theater && r.width() > 430.0 {
                let on = self.pen.is_some();
                let can = !d.p().clips.is_empty();
                ui.add_enabled_ui(can, |ui| {
                    if kit::icon_toggle(ui, ic::PEN_NIB, t(K::DrawHere), on).clicked() {
                        d.ask = Some(Ask::Pen);
                    }
                    if kit::icon_toggle(ui, ic::CHALKBOARD, t(K::AddBoard), false).clicked() {
                        super::add::board(d);
                    }
                });
            }
        });
        let w = 250.0;
        let c = Rect::from_center_size(pos2(mid, r.center().y), vec2(w, r.height()));
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(c)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let time = |ui: &mut Ui, text: String, c, a: Align2| {
                    let (r, _) = ui.allocate_exact_size(vec2(72.0, 30.0), Sense::hover());
                    let at = if a == Align2::RIGHT_CENTER {
                        r.right_center() - vec2(6.0, 0.0)
                    } else {
                        r.left_center() + vec2(6.0, 0.0)
                    };
                    ui.painter().text(at, a, text, mono(13.0), c);
                };
                time(ui, clock(d.playhead, true), Tokens::TEXT, Align2::RIGHT_CENTER);
                if icon_button(ui, fill::SKIP_BACK, t(K::ToStart)).clicked() {
                    d.go(0);
                }
                let (icon, k) = if d.playing {
                    (fill::PAUSE, K::Pause)
                } else {
                    (fill::PLAY, K::Play)
                };
                let (pr, play) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
                play.widget_info(|| WidgetInfo::labeled(Role::Button, true, t(k)));
                ui.painter().circle_filled(
                    pr.center(),
                    18.0,
                    if play.hovered() {
                        Color32::WHITE
                    } else {
                        Tokens::TEXT
                    },
                );
                ui.painter().text(
                    pr.center() + vec2(if d.playing { 0.0 } else { 1.0 }, 0.0),
                    Align2::CENTER_CENTER,
                    icon,
                    FontId::proportional(16.0),
                    Tokens::BG0,
                );
                kit::focus_ring(ui, pr, &play);
                if play.on_hover_text(t(k)).clicked() {
                    toggle(d);
                }
                if icon_button(ui, fill::SKIP_FORWARD, t(K::ToEnd)).clicked() {
                    d.go(d.doc.duration());
                }
                time(
                    ui,
                    clock(d.doc.duration(), true),
                    Tokens::TEXT3,
                    Align2::LEFT_CENTER,
                );
            },
        );
        ui.scope_builder(build(r, Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (icon, k) = if self.theater {
                (ic::ARROWS_IN, K::LeaveTheater)
            } else {
                (ic::ARROWS_OUT, K::Theater)
            };
            if icon_button(ui, icon, t(k)).clicked() {
                self.theater = !self.theater;
            }
            if !self.theater && r.width() > 430.0 {
                self.aspect(ui, d);
            }
        });
    }
    fn aspect(&self, ui: &mut Ui, d: &mut Desk) {
        let now = d.p().canvas.aspect;
        let name = |a: Aspect| {
            super::inspector::ASPECTS
                .iter()
                .find(|x| x.0 == a)
                .map_or("", |x| x.1)
        };
        let text = if now == Aspect::Source {
            t(K::AspectSource)
        } else {
            name(now)
        };
        ui.menu_button(
            RichText::new(format!("{text} {}", ic::CARET_DOWN)).color(Tokens::TEXT2),
            |ui| {
                for (a, n) in super::inspector::ASPECTS {
                    let n = if a == Aspect::Source {
                        t(K::AspectSource)
                    } else {
                        n
                    };
                    if ui.selectable_label(now == a, n).clicked() {
                        super::inspector::set_aspect(d, a);
                        ui.close();
                    }
                }
            },
        )
        .response
        .on_hover_text(t(K::Format));
    }
}

pub fn toggle(d: &mut Desk) {
    let on = !d.playing;
    if on && d.playhead + 60_000 >= d.doc.duration() {
        d.go(0);
    }
    d.play = Some(on);
}

/// Changes the arrangement in force at the needle: that of the moment, or the one of the whole video.
pub fn set_layout(d: &mut Desk, layout: CameraLayout, key: Option<&str>) {
    let span = geo::active(d.doc.map(), &d.p().camera_spans, |s| &s.span, d.playhead).cloned();
    match span {
        Some(s) if s.layout == layout => {}
        Some(mut span) => {
            span.layout = layout;
            d.doc.edit(&[EditOp::PutCameraSpan { span }], key);
        }
        None => {
            let p = d.p();
            // What the automatic edit had planned for another arrangement goes with it: in a video without the camera
            // nobody appears, and one that hides nothing has no reason to step aside.
            let outdated = |s: &&CameraSpan| match layout {
                CameraLayout::Hidden => true,
                CameraLayout::Full | CameraLayout::Split { .. } => s.layout != CameraLayout::Full,
                CameraLayout::Corner { .. } | CameraLayout::Free { .. } => false,
            };
            let planned = p.camera_spans.iter().filter(|s| s.origin != Origin::Manual);
            let mut ops: Vec<EditOp> = planned
                .filter(outdated)
                .map(|s| EditOp::Remove { id: s.id.clone() })
                .collect();
            let left = layout == CameraLayout::Hidden && !ops.is_empty();
            if p.camera.layout != layout {
                let mut camera = p.camera.clone();
                camera.layout = layout;
                ops.push(EditOp::SetCamera { camera });
            }
            if d.doc.edit(&ops, key) && left {
                d.say(t(K::CameraLeft), true);
            }
        }
    }
}

fn edge(r: Rect, x: i8, y: i8) -> Pos2 {
    r.center() + vec2(x as f32 * r.width() / 2.0, y as f32 * r.height() / 2.0)
}
fn resize_icon(x: i8, y: i8) -> CursorIcon {
    match (x, y) {
        (0, _) => CursorIcon::ResizeVertical,
        (_, 0) => CursorIcon::ResizeHorizontal,
        (a, b) if a == b => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}
fn grip_at(s: &Shape, space: Rect, p: Pos2) -> Option<(Grip, CursorIcon)> {
    if let Some((r, grips)) = s.sides() {
        let b = inside(space, r).expand(3.0);
        let near = |g: &&(i8, i8)| edge(b, g.0, g.1).distance(p) < REACH;
        let found = grips.iter().find(near);
        return found.map(|(x, y)| (Grip::Edge(*x, *y), resize_icon(*x, *y)));
    }
    match s {
        Shape::Pair(a, b) => {
            if at(space, *b).distance(p) < 12.0 {
                Some((Grip::Second, CursorIcon::Grab))
            } else if at(space, *a).distance(p) < 12.0 {
                Some((Grip::First, CursorIcon::Grab))
            } else {
                None
            }
        }
        _ => None,
    }
}
fn hit(s: &Shape, space: Rect, p: Pos2) -> bool {
    match s {
        Shape::Box(rect) | Shape::Panel { rect, .. } => inside(space, *rect).expand(3.0).contains(p),
        Shape::Pair(a, b) => {
            let (a, b) = (at(space, *a), at(space, *b));
            let d = b - a;
            let k = ((p - a).dot(d) / d.length_sq().max(1.0)).clamp(0.0, 1.0);
            (a + d * k).distance(p) < 12.0
        }
        Shape::Point(q) => at(space, *q).distance(p) < 24.0,
        Shape::Fixed => false,
    }
}
fn bounds(s: &Shape, space: Rect) -> Rect {
    match s {
        Shape::Box(rect) | Shape::Panel { rect, .. } => inside(space, *rect),
        Shape::Pair(a, b) => Rect::from_two_pos(at(space, *a), at(space, *b)),
        Shape::Point(q) => Rect::from_center_size(at(space, *q), Vec2::splat(44.0)),
        Shape::Fixed => Rect::NOTHING,
    }
}
fn knob(p: &egui::Painter, c: Pos2) {
    p.rect(
        Rect::from_center_size(c, Vec2::splat(9.0)),
        2,
        Color32::WHITE,
        Stroke::new(1.5, Tokens::FOCUS),
        StrokeKind::Outside,
    );
}
fn box_with_grips(p: &egui::Painter, r: Rect, grips: &[(i8, i8)]) {
    let r = r.expand(3.0);
    p.rect_stroke(r, 0, Stroke::new(1.5, Tokens::FOCUS), StrokeKind::Middle);
    for (x, y) in grips {
        knob(p, edge(r, *x, *y));
    }
}
fn outline(p: &egui::Painter, s: &Shape, space: Rect) {
    if let Some((r, grips)) = s.sides() {
        let b = inside(space, r);
        // Without room between them, the middle ones only get in the way.
        let small = b.width() < 60.0 || b.height() < 60.0;
        box_with_grips(p, b, if small { &geo::CORNERS } else { grips });
    }
    match s {
        Shape::Pair(a, b) => {
            let (a, b) = (at(space, *a), at(space, *b));
            p.line_segment([a, b], Stroke::new(1.0, Tokens::FOCUS));
            knob(p, a);
            knob(p, b);
        }
        Shape::Point(q) => {
            p.circle_stroke(at(space, *q), 24.0, Stroke::new(1.5, Tokens::FOCUS));
        }
        Shape::Box(_) | Shape::Panel { .. } | Shape::Fixed => {}
    }
}
