//! The person's own image: on the card before the recording and, during it, in a round window that is not in the video,
//! because the camera has a file of its own and the editor decides where it goes.
//!
//! Opening a camera takes seconds, and so may closing it, so a thread of its own does both. The pictures arrive in one
//! [`CameraView`](takeo_capture::CameraView), from here before the recording and from the recording during it, and go to
//! one texture.

use super::bar::{self, protect, window, SURFACE};
use super::{card_id, chosen, face_id, overlay_id, place, Phase, Shared, Spot, State};
use crate::icons::regular as ic;
use crate::theme::Tokens;
use crate::widgets::focus_ring;
use crossbeam_channel::{bounded, Receiver, RecvTimeoutError, Sender};
use egui::epaint::{RectShape, Shadow};
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Painter, Pos2, Rect, Response,
    Role, Sense, Stroke, StrokeKind, TextureOptions, Ui, Vec2, ViewportCommand, WidgetInfo,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;
use takeo_capture::Permission;
use takeo_core::geom;

crate::messages! {
    Mine: "Minha imagem na câmera", "My camera image";
    Size: "Mudar o tamanho", "Change the size";
    Hide: "Esconder minha imagem", "Hide my image";
}

/// What is known of the camera before the recording takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    #[default]
    Off,
    Opening,
    Live,
    Failed,
}
pub enum Order {
    /// The choices or the phase changed.
    Look,
    /// Opens again the one that failed.
    Again,
    /// Answers when the camera is free: Windows gives it to one at a time.
    Release(Sender<()>),
    End,
}

/// The camera that should be open. During the countdown it is the one that already is: there is no time to open one.
fn wanted(s: &State) -> Option<String> {
    let choosing = matches!(s.phase, Phase::Setup | Phase::Choosing);
    let on = choosing && s.prefs.camera_on && !s.missing.contains(&Permission::Camera);
    on.then(|| chosen(&s.prefs.camera, &s.cameras).map(|d| d.id.clone()))
        .flatten()
}

pub fn run(sh: &Arc<Shared>, rx: &Receiver<Order>) {
    // Of a recorder that was closed a moment ago, the camera may still be closing.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock();
    let mut open: Option<(String, Box<dyn Send>)> = None;
    let mut failed: Option<String> = None;
    let mut last = String::new();
    let mut seen = 0;
    let mut gave_way = 0;
    loop {
        // The view does not call anybody when a picture arrives. Often enough to follow a camera, and only while
        // somebody is looking at it.
        let shown = on_show(&sh.state());
        let wait = Duration::from_millis(if shown.is_none() { 400 } else { 16 });
        let first = match rx.recv_timeout(wait) {
            Ok(o) => Some(o),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut free = vec![];
        for o in first.into_iter().chain(rx.try_iter()) {
            match o {
                Order::Look => {}
                Order::Again => failed = None,
                Order::Release(done) => free.push(done),
                Order::End => return,
            }
        }
        let number = sh.view.latest().map_or(0, |p| p.number);
        // Windows draws first the window that is on top. On a slow computer the round one would always have a new
        // picture before the turn of the controls, and their clock would stand still. It does not wait for ever: they
        // may have another reason not to be drawn.
        let slow = cfg!(windows) && shown == Some(face_id()) && sh.controls_wait.load(Relaxed);
        let waits = slow && gave_way < 8;
        gave_way = if waits { gave_way + 1 } else { 0 };
        if number != seen && !waits {
            seen = number;
            if let Some(id) = shown {
                sh.repaint(id);
            }
        }
        let (want, counting) = {
            let s = sh.state();
            (wanted(&s), matches!(s.phase, Phase::Countdown { .. }))
        };
        if counting && free.is_empty() {
            continue;
        }
        let right = open.as_ref().map(|o| &o.0) == want.as_ref();
        if !right {
            // The old one first, or the same camera under another name would be taken.
            open = None;
        }
        for done in free {
            let _ = done.send(());
        }
        let Some(id) = want else {
            // Turned off, or unplugged: when it comes back it deserves another try.
            failed = None;
            look(sh, Look::Off);
            continue;
        };
        if right || failed.as_ref() == Some(&id) {
            continue;
        }
        if last != id {
            // The picture of one camera must not pass for the one of another.
            sh.view.clear();
            last.clone_from(&id);
        }
        look(sh, Look::Opening);
        match sh.platform.preview_camera(&id, sh.view.clone()) {
            Ok(o) => {
                open = Some((id, o));
                failed = None;
                look(sh, Look::Live);
            }
            Err(e) => {
                tracing::warn!("camera: {e}");
                failed = Some(id);
                look(sh, Look::Failed);
            }
        }
    }
}
fn look(sh: &Shared, l: Look) {
    let mut s = sh.state();
    if s.look != l {
        s.look = l;
        drop(s);
        sh.wake();
    }
}
/// The window where the image is now.
fn on_show(s: &State) -> Option<egui::ViewportId> {
    match s.phase {
        Phase::Setup if s.prefs.camera_on && s.page.is_none() => Some(card_id()),
        _ if !shown(s) => None,
        _ if embedded(s) => Some(overlay_id()),
        _ => Some(face_id()),
    }
}
/// The round window exists.
pub fn shown(s: &State) -> bool {
    let time = !matches!(s.phase, Phase::Setup | Phase::Choosing | Phase::Saving);
    time && s.parts.camera && !s.face_hidden
}
/// While drawing, every click belongs to the overlay: the image is drawn there, like the bar.
pub fn embedded(s: &State) -> bool {
    shown(s) && s.pen.drawing && place::overlaps(s.face.at, s.on_display)
}

impl Shared {
    /// After changing the camera, or whether there is one.
    pub fn look_again(&self) {
        self.order(Order::Look);
        self.wake();
    }
    pub fn retry_camera(&self) {
        self.order(Order::Again);
    }
    /// Blocks until the recording can have the camera. The last picture stays in the view.
    pub fn free_camera(&self) {
        let (tx, rx) = bounded(1);
        self.order(Order::Release(tx));
        // If it takes longer than this, the recording says what is wrong.
        let _ = rx.recv_timeout(Duration::from_secs(8));
    }
}

/// The newest picture, always in the same texture: a camera sends dozens of them a second.
fn texture(sh: &Shared) -> Option<egui::TextureHandle> {
    let p = sh.view.latest()?;
    let size = [p.width as usize, p.height as usize];
    // They are opaque, so there is nothing to multiply.
    let image = || ColorImage::from_rgba_premultiplied(size, &p.rgba);
    let mut now = sh.texture.lock();
    match &mut *now {
        Some((number, t)) if t.resolution() == size => {
            if *number != p.number {
                *number = p.number;
                t.set_partial([0, 0], image(), TextureOptions::LINEAR);
            }
        }
        other => {
            let t = sh.ctx.load_texture("camera", image(), TextureOptions::LINEAR);
            *other = Some((p.number, t));
        }
    }
    now.as_ref().map(|n| n.1.clone())
}

/// The part of a picture that fills a square, mirrored as everybody sees themselves.
fn mirrored(size: Vec2) -> Rect {
    let short = size.x.min(size.y).max(1.0);
    let half = vec2(short / size.x.max(1.0), short / size.y.max(1.0)) / 2.0;
    Rect::from_min_max(pos2(0.5 + half.x, 0.5 - half.y), pos2(0.5 - half.x, 0.5 + half.y))
}
/// The round image. `live` is false while the camera changes hands and the last picture stays.
pub fn portrait(p: &Painter, sh: &Shared, at: Pos2, radius: f32, live: bool) {
    let r = Rect::from_center_size(at, Vec2::splat(radius * 2.0));
    let round = CornerRadius::same(radius.round().min(255.0) as u8);
    let shadow = Shadow {
        offset: [0, 3],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(130),
    };
    p.add(shadow.as_shape(r, round));
    p.rect_filled(r, round, Tokens::BG2);
    match texture(sh) {
        Some(t) => {
            let tint = if live {
                Color32::WHITE
            } else {
                Color32::from_gray(150)
            };
            p.add(RectShape::filled(r, round, tint).with_texture(t.id(), mirrored(t.resolution_vec2())));
        }
        None => {
            p.text(
                at,
                Align2::CENTER_CENTER,
                ic::WEBCAM,
                FontId::proportional((radius * 0.5).max(16.0)),
                Tokens::TEXT3,
            );
        }
    }
    let line = Stroke::new((radius * 0.035).clamp(2.0, 4.0), Color32::from_white_alpha(225));
    p.rect_stroke(r, round, line, StrokeKind::Inside);
}

// ---------------------------------------------------------------------------------- the window

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaceSize {
    Small,
    #[default]
    Medium,
    Large,
}
impl FaceSize {
    fn next(self) -> Self {
        match self {
            FaceSize::Small => FaceSize::Medium,
            FaceSize::Medium => FaceSize::Large,
            FaceSize::Large => FaceSize::Small,
        }
    }
    /// Of the window, with room around the circle for its shadow.
    pub fn points(self) -> f32 {
        EDGE * 2.0
            + match self {
                FaceSize::Small => 140.0,
                FaceSize::Medium => 200.0,
                FaceSize::Large => 280.0,
            }
    }
}
const EDGE: f32 = 12.0;

pub fn show(ctx: &egui::Context, sh: &Arc<Shared>) -> egui::ViewportId {
    let builder = {
        let s = sh.state();
        window("camera", s.face.born.size())
            .with_position(s.face.born.min)
            // It must not take the keyboard from the program that is being presented.
            .with_active(false)
            .with_visible(!embedded(&s))
    };
    let sh = sh.clone();
    ctx.show_viewport_deferred(face_id(), builder, move |ui, class| {
        let ctx = ui.ctx().clone();
        if !protect(&ctx) {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            sh.show_face(false);
        }
        if class != egui::ViewportClass::EmbeddedWindow {
            let mut s = sh.state();
            if !embedded(&s) && s.face.follow(&ctx) {
                s.keep_face();
            }
        }
        if contents(ui, &sh).drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
    });
    face_id()
}
impl State {
    /// The controls are always in sight, whatever happens to the image.
    pub fn beside_bar(&self, r: geom::Rect) -> geom::Rect {
        place::display_at(&self.displays, r)
            .map_or(r, |d| clear(r, self.bar.at, d.bounds, place::units_of(d.scale)))
    }
    /// Where the image is, for the next recordings.
    pub fn keep_face(&mut self) {
        self.prefs.face_at = Spot::of(&self.displays, self.on_display, self.face.at).or(self.prefs.face_at);
    }
}
impl Shared {
    pub fn show_face(&self, on: bool) {
        {
            let mut s = self.state();
            let s = &mut *s;
            s.face_hidden = !on;
            // The controls may have been moved to where it was.
            s.face.at = s.beside_bar(s.face.at);
            s.face.again(&s.displays);
        }
        self.look_again();
    }
    /// Grows and shrinks around its centre, and stays whole on the display.
    fn resize_face(&self) {
        let mut s = self.state();
        let size = s.prefs.face_size.next();
        let side = s.face.at.w * size.points() / s.prefs.face_size.points();
        s.prefs.face_size = size;
        let r = geom::Rect::from_center(s.face.at.center(), side, side);
        let r = place::display_at(&s.displays, r).map_or(r, |d| place::inside(d.bounds, r));
        let r = s.beside_bar(r);
        s.face.go(r);
        s.keep_face();
        drop(s);
        self.wake();
    }
}

/// Also drawn inside the overlay. Returns the image, which is what moves it.
pub fn contents(ui: &mut Ui, sh: &Shared) -> Response {
    let full = ui.max_rect();
    let (at, radius) = (full.center(), full.width().min(full.height()) / 2.0 - EDGE);
    let bg = ui.interact(full, ui.unique_id().with("face"), SURFACE);
    if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(full) {
        sh.job(super::Job::Press);
    }
    let bg = bg.on_hover_cursor(CursorIcon::Grab);
    bg.widget_info(|| WidgetInfo::labeled(Role::Image, true, t(K::Mine)));
    let live = {
        let s = sh.state();
        s.phase == Phase::Recording || s.look == Look::Live
    };
    portrait(ui.painter(), sh, at, radius, live);

    // The buttons are there for the keyboard and for screen readers even when they are not seen.
    let y = at.y + radius * 0.66;
    let largest = sh.state().prefs.face_size == FaceSize::Large;
    let size = if largest { ic::ARROWS_IN } else { ic::ARROWS_OUT };
    let buttons = [(size, K::Size, -19.0), (ic::EYE_SLASH, K::Hide, 19.0)].map(|(icon, name, x)| {
        let r = Rect::from_center_size(pos2(at.x + x, y), Vec2::splat(32.0));
        let resp = ui.interact(r, ui.unique_id().with(icon), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, t(name)));
        (icon, r, resp)
    });
    let near = ui.rect_contains_pointer(full) || buttons.iter().any(|b| b.2.has_focus());
    let k = ui.ctx().animate_bool(ui.unique_id().with("near"), near);
    for (icon, r, resp) in &buttons {
        let p = ui.painter().with_clip_rect(full);
        let fill = if resp.hovered() { Tokens::BG4 } else { Tokens::BG1 };
        p.circle(
            r.center(),
            16.0,
            fill.gamma_multiply(0.92 * k),
            Stroke::new(1.0, Tokens::BG4.gamma_multiply(k)),
        );
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            icon,
            FontId::proportional(17.0),
            Tokens::TEXT.gamma_multiply(k),
        );
        focus_ring(ui, resp, *r, 16);
    }
    let [(.., size), (.., hide)] = buttons;
    if size
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(t(K::Size))
        .clicked()
    {
        sh.resize_face();
    }
    if hide
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(t(K::Hide))
        .clicked()
    {
        sh.show_face(false);
    }
    bg
}

/// Where the image goes the first time: the right corner at the bottom.
pub fn home(bounds: geom::Rect, side: f32, k: f32) -> geom::Rect {
    let x = bounds.right() - side - 16.0 * k;
    let y = bounds.bottom() - side - bar::BELOW * k;
    place::inside(bounds, geom::Rect::new(x, y, side, side))
}
/// Above the controls when it would be over them, or on the first side of them where it fits on the display.
fn clear(r: geom::Rect, bar: geom::Rect, on: geom::Rect, k: f32) -> geom::Rect {
    let gap = 10.0 * k;
    let at = |x, y| place::inside(on, geom::Rect { x, y, ..r });
    [
        r,
        at(r.x, bar.y - r.h - gap),
        at(r.x, bar.bottom() + gap),
        at(bar.x - r.w - gap, r.y),
        at(bar.right() + gap, r.y),
    ]
    .into_iter()
    .find(|r| !place::overlaps(*r, bar))
    .unwrap_or(r)
}
/// What screen readers say of the image.
pub fn mine() -> &'static str {
    t(K::Mine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_fills_the_circle_and_is_a_mirror() {
        let wide = mirrored(vec2(1280.0, 720.0));
        // Right comes first: what is on the left of the picture appears on the right.
        assert!(wide.min.x > wide.max.x);
        assert_eq!((wide.min.y, wide.max.y), (0.0, 1.0));
        assert!((wide.min.x - wide.max.x - 720.0 / 1280.0).abs() < 1e-6);
        let tall = mirrored(vec2(480.0, 640.0));
        assert_eq!((tall.min.x, tall.max.x), (1.0, 0.0));
        assert!((tall.max.y - tall.min.y - 0.75).abs() < 1e-6);
    }
    #[test]
    fn the_image_is_born_whole_and_never_under_the_controls() {
        // The last one is the smallest that a laptop with Windows at 150 % has.
        for (w, h, k) in [(1440.0, 900.0, 1.0), (960.0, 540.0, 2.0), (853.0, 533.0, 1.5)] {
            let bounds = geom::Rect::new(-w * k, 40.0, w * k, h * k);
            for size in [FaceSize::Small, FaceSize::Medium, FaceSize::Large] {
                let bar = bar::home(bounds, k);
                let side = size.points() * k;
                let whole = |r: geom::Rect| place::inside(bounds, r) == r;
                let r = clear(home(bounds, side, k), bar, bounds, k);
                assert!(!place::overlaps(r, bar) && whole(r), "{r:?} {bar:?}");
                // And when it was left over the controls, in any corner of the display.
                let (x, y) = (bounds.right() - bar.w, bounds.bottom() - bar.h);
                for (x, y) in [(bounds.x, bounds.y), (x, bounds.y), (bounds.x, y), (x, y)] {
                    let bar = geom::Rect { x, y, ..bar };
                    let over = place::inside(bounds, geom::Rect::from_center(bar.center(), side, side));
                    let r = clear(over, bar, bounds, k);
                    assert!(!place::overlaps(r, bar) && whole(r), "{r:?} {bar:?}");
                }
            }
        }
    }
}
