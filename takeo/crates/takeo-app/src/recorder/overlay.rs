//! What covers a display: the countdown, the drawing and the whiteboard, and the choice of an area.
//!
//! Without a tool the clicks go through to the programs below. With one, the whole display belongs to the drawing,
//! including the places where the controls and the image of the person are, so they are drawn here too.

use super::bar::{self, protect, tile, window, SURFACE};
use super::ink::{self, color32, COLORS, WIDTHS};
use super::{camera, chooser_id, notice, overlay_id, place, signs, Phase, Shared, State};
use crate::icons::regular as ic;
use crate::theme::{display, mono, Tokens};
use crate::widgets::{focus_ring, sized_button, Kind};
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Event, FontId, Key, PointerButton, Rect, Response, Role, Sense,
    Stroke, StrokeKind, Ui, WidgetInfo,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::DisplayInfo;
use takeo_core::geom;
use takeo_core::ink::{BoardStyle, InkTool};

crate::messages! {
    Pen: "Caneta", "Pen";
    Marker: "Marca-texto", "Highlighter";
    Line: "Linha", "Line";
    Arrow: "Seta", "Arrow";
    Rect: "Retângulo", "Rectangle";
    Ellipse: "Círculo", "Circle";
    Color: "Cor {n}", "Colour {n}";
    Coral: "coral", "coral";
    Yellow: "amarelo", "yellow";
    Green: "verde", "green";
    Blue: "azul", "blue";
    White: "branco", "white";
    Dark: "escuro", "dark";
    Thin: "Traço fino", "Thin line";
    Medium: "Traço médio", "Medium line";
    Thick: "Traço grosso", "Thick line";
    Undo: "Desfazer", "Undo";
    Clear: "Limpar", "Clear";
    BoardWhite: "Quadro branco", "White board";
    BoardGrid: "Quadro quadriculado", "Grid board";
    BoardBlack: "Quadro preto", "Black board";
    CloseBoard: "Fechar quadro", "Close board";
    Done: "Sair", "Done";
    Escape: "Esc cancela", "Esc cancels";
    DragArea: "Arraste para marcar a área que vai ser gravada", "Drag to mark the area to record";
    UseArea: "Usar esta área", "Use this area";
    Cancel: "Cancelar", "Cancel";
    AreaName: "Área da gravação", "Recording area";
}
pub fn clear_name() -> &'static str {
    t(K::Clear)
}

fn cover(id: &str, bounds: geom::Rect, scale: f32) -> egui::ViewportBuilder {
    let k = place::units_of(scale);
    window(id, vec2(bounds.w / k, bounds.h / k)).with_position(pos2(bounds.x / k, bounds.y / k))
}

pub fn show(ctx: &egui::Context, sh: &Arc<Shared>) -> egui::ViewportId {
    let builder = {
        let s = sh.state();
        let counting = matches!(s.phase, Phase::Countdown { .. });
        let part = s.area != s.on_display && s.prefs.mode != super::Mode::Window;
        cover("overlay", s.on_display, s.scale)
            // Showing it must not take the keyboard from the program that is being presented.
            .with_active(false)
            .with_mouse_passthrough(!s.pen.drawing)
            .with_visible(counting || part || s.pen.drawing || s.pen.visible())
    };
    let sh = sh.clone();
    ctx.show_viewport_deferred(overlay_id(), builder, move |ui, class| {
        if !protect(ui.ctx()) {
            return;
        }
        if class != egui::ViewportClass::EmbeddedWindow {
            let on = sh.state().on_display;
            place::hold(ui.ctx(), on);
        }
        contents(ui, &sh);
    });
    overlay_id()
}

/// Whether the pointer pressed something or is drawing, with every position it went through since the last pass:
/// a fast hand moves a lot between two of them.
#[derive(Default)]
struct Hand {
    down: Option<egui::Pos2>,
    path: Vec<egui::Pos2>,
    up: Option<egui::Pos2>,
}
fn hand(ui: &Ui) -> Hand {
    let mut h = Hand::default();
    ui.input(|i| {
        for e in &i.events {
            match e {
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    ..
                } => {
                    if *pressed {
                        h = Hand {
                            down: Some(*pos),
                            ..Default::default()
                        };
                    } else {
                        h.up = Some(*pos);
                    }
                }
                Event::PointerMoved(p) if h.up.is_none() => h.path.push(*p),
                _ => {}
            }
        }
    });
    h
}

pub fn contents(ui: &mut Ui, sh: &Shared) {
    let full = ui.max_rect();
    let (phase, area, on, drawing) = {
        let s = sh.state();
        (s.phase, s.area, s.on_display, s.pen.drawing)
    };
    let map = place::Map::of(ui.ctx(), on);
    let canvas = map.local_rect(area);
    if let Phase::Countdown { until } = phase {
        countdown(ui, sh, canvas, until);
        return;
    }
    if drawing {
        let r = ui.interact(full, ui.unique_id().with("canvas"), SURFACE);
        let r = r.on_hover_cursor(CursorIcon::Crosshair);
        let held = r.is_pointer_button_down_on();
        let (h, shift) = (hand(ui), ui.input(|i| i.modifiers.shift));
        sh.pen_quiet(|p, send| {
            if let (Some(at), true) = (h.down, held || r.clicked()) {
                p.begin(map.global(at), area, send);
            }
            for q in &h.path {
                p.extend(map.global(*q), area, shift, send);
            }
            if let Some(at) = h.up {
                p.finish(map.global(at), area, shift, send);
            }
        });
        keyboard(ui, sh);
    }
    {
        let s = sh.state();
        if on != area {
            outline(ui, canvas, s.pen.drawing);
        }
        ink::paint(ui.painter(), canvas, s.pen.board, s.pen.strokes());
    }
    if drawing {
        tools(ui, sh, full, map);
    }
}

/// The edge of what is being recorded, outside of it.
fn outline(ui: &Ui, canvas: Rect, strong: bool) {
    let c = if strong { Tokens::FOCUS } else { Tokens::TEXT3 };
    ui.painter()
        .rect_stroke(canvas.expand(2.0), 3, Stroke::new(2.0, c), StrokeKind::Outside);
}

fn countdown(ui: &mut Ui, sh: &Shared, canvas: Rect, until: Instant) {
    let left = until.saturating_duration_since(Instant::now()).as_secs_f32();
    let n = left.ceil().max(1.0);
    let c = canvas.center();
    let p = ui.painter();
    p.circle_filled(c, 104.0, Tokens::BG0.gamma_multiply(0.88));
    // The ring empties during each second.
    let k = (left - (n - 1.0)).clamp(0.0, 1.0);
    let arc: Vec<_> = (0..=64)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * k * i as f32 / 64.0;
            c + vec2(a.cos(), a.sin()) * 90.0
        })
        .collect();
    p.circle_stroke(c, 90.0, Stroke::new(4.0, Tokens::BG3));
    p.add(egui::Shape::line(arc, Stroke::new(4.0, Tokens::ACCENT)));
    p.text(
        c - vec2(0.0, 18.0),
        Align2::CENTER_CENTER,
        format!("{n}"),
        display(84.0),
        Tokens::TEXT,
    );
    p.text(
        c + vec2(0.0, 70.0),
        Align2::CENTER_CENTER,
        t(K::Escape),
        FontId::proportional(12.0),
        Tokens::TEXT2,
    );
    // There is still time to notice what was left out.
    let at = Rect::from_center_size(c + vec2(0.0, 44.0), vec2(108.0, 24.0));
    signs::glance(ui, sh, at);
    ui.ctx().request_repaint_after(Duration::from_millis(16));
}

const TOOLS: [(InkTool, &str, K); 6] = [
    (InkTool::Pen, ic::PENCIL_SIMPLE, K::Pen),
    (InkTool::Highlighter, ic::HIGHLIGHTER, K::Marker),
    (InkTool::Line, ic::LINE_SEGMENT, K::Line),
    (InkTool::Arrow, ic::ARROW_UP_RIGHT, K::Arrow),
    (InkTool::Rect, ic::RECTANGLE, K::Rect),
    (InkTool::Ellipse, ic::CIRCLE, K::Ellipse),
];
const BOARDS: [(BoardStyle, &str, K); 3] = [
    (BoardStyle::White, ic::SQUARE, K::BoardWhite),
    (BoardStyle::Grid, ic::GRID_FOUR, K::BoardGrid),
    (BoardStyle::Black, ic::MOON, K::BoardBlack),
];

fn keyboard(ui: &Ui, sh: &Shared) {
    // The keyboard is ours now: what it does here is not a shortcut to teach.
    let any = |e: &Event| {
        matches!(
            e,
            Event::Key { pressed: true, .. } | Event::Copy | Event::Cut | Event::Paste(_)
        )
    };
    if ui.input(|i| i.events.iter().any(any)) {
        sh.job(super::Job::Press);
    }
    let (escape, undo, clear, tool) = ui.input(|i| {
        let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6];
        (
            i.key_pressed(Key::Escape),
            i.modifiers.command && i.key_pressed(Key::Z),
            i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
            digits.iter().position(|k| i.key_pressed(*k)),
        )
    });
    if escape {
        sh.leave();
    } else if undo {
        sh.pen(|p, s| p.undo(s));
    } else if clear {
        sh.pen(|p, s| p.clear(s));
    } else if let Some((tool, ..)) = tool.and_then(|i| TOOLS.get(i)) {
        sh.pen(|p, _| p.tool = *tool);
    }
}

pub const PALETTE: egui::Vec2 = vec2(872.0, 68.0);

fn tools(ui: &mut Ui, sh: &Shared, full: Rect, map: place::Map) {
    let (bar, face) = {
        let s = sh.state();
        (
            bar::embedded(&s).then(|| map.local_rect(s.bar.at)),
            camera::embedded(&s),
        )
    };
    if face {
        guest(
            ui,
            sh,
            map,
            "face",
            camera::contents,
            |s| &mut s.face,
            State::keep_face,
        );
    }
    let tools = tools_at(bar, full);
    palette(ui, sh, tools);
    if bar.is_some() {
        guest(ui, sh, map, "bar", bar::contents, |s| &mut s.bar, State::keep_bar);
        notice::inside(ui, sh, map, tools);
    }
}
/// Above the controls when they are here; otherwise at the bottom.
pub fn tools_at(bar: Option<Rect>, full: Rect) -> Rect {
    let at = match bar {
        Some(bar) => {
            let y = bar.top() - PALETTE.y - 10.0;
            let y = if y < full.top() { bar.bottom() + 10.0 } else { y };
            pos2(bar.center().x - PALETTE.x / 2.0, y)
        }
        None => pos2(
            full.center().x - PALETTE.x / 2.0,
            full.bottom() - PALETTE.y - 72.0,
        ),
    };
    let edge = ((full.width() - PALETTE.x) / 2.0).clamp(0.0, 16.0);
    let x = at.x.min(full.right() - PALETTE.x - edge).max(full.left() + edge);
    Rect::from_min_size(pos2(x, at.y), PALETTE)
}
/// One of the small windows, which is a drawing here: moving it moves where the real one comes back.
fn guest(
    ui: &mut Ui,
    sh: &Shared,
    map: place::Map,
    name: &str,
    contents: fn(&mut Ui, &Shared) -> Response,
    which: fn(&mut State) -> &mut place::Floating,
    keep: fn(&mut State),
) {
    let r = map.local_rect(which(&mut sh.state()).at);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(name));
    let bg = contents(&mut child, sh);
    if bg.dragged() {
        let d = bg.drag_delta() * map.k;
        let mut s = sh.state();
        let on = s.on_display;
        let f = which(&mut s);
        let to = geom::Rect::new(f.at.x + d.x, f.at.y + d.y, f.at.w, f.at.h);
        f.go(place::inside(on, to));
        keep(&mut s);
    }
}

fn palette(ui: &mut Ui, sh: &Shared, rect: Rect) {
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("palette"));
    // Nothing is drawn under the tools.
    let bg = ui.interact(rect, ui.unique_id().with("bg"), SURFACE);
    bg.on_hover_cursor(CursorIcon::Default);
    if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(rect) {
        sh.job(super::Job::Press);
    }
    let (tool, color, width, board, any) = {
        let s = sh.state();
        (
            s.pen.tool,
            s.pen.color,
            s.pen.width,
            s.pen.board,
            !s.pen.strokes().is_empty(),
        )
    };
    bar::shell(&mut ui, rect, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (tl, icon, k) in TOOLS {
            if mark(ui, icon, t(k), tool == tl).clicked() {
                sh.pen(|p, _| p.tool = tl);
            }
        }
        gap(ui);
        let names = [K::Coral, K::Yellow, K::Green, K::Blue, K::White, K::Dark];
        for (c, k) in COLORS.into_iter().zip(names) {
            if swatch(ui, c, &tf(K::Color, &[("n", &t(k))]), color == c).clicked() {
                sh.pen(|p, _| p.color = c);
            }
        }
        gap(ui);
        for ((w, r), k) in WIDTHS
            .into_iter()
            .zip([2.0, 3.8, 6.0])
            .zip([K::Thin, K::Medium, K::Thick])
        {
            if dot(ui, r, t(k), width == w).clicked() {
                sh.pen(|p, _| p.width = w);
            }
        }
        gap(ui);
        for (b, icon, k) in BOARDS {
            let on = board == Some(b);
            if mark(ui, icon, t(if on { K::CloseBoard } else { k }), on).clicked() {
                sh.pen(|p, s| p.set_board((!on).then_some(b), s));
            }
        }
        gap(ui);
        ui.add_enabled_ui(any, |ui| {
            if tile(ui, ic::ARROW_U_UP_LEFT, t(K::Undo), false, Tokens::TEXT2).clicked() {
                sh.pen(|p, s| p.undo(s));
            }
            if tile(ui, ic::ERASER, t(K::Clear), false, Tokens::TEXT2).clicked() {
                sh.pen(|p, s| p.clear(s));
            }
        });
        if tile(ui, ic::X, t(K::Done), false, Tokens::TEXT2).clicked() {
            sh.pen(|p, s| p.leave(s));
        }
    });
}
fn gap(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(15.0, 30.0), Sense::hover());
    ui.painter()
        .vline(r.center().x, r.y_range(), Stroke::new(1.0, Tokens::LINE));
}
/// Square choice of the palette. The whole display is the window here, so a tooltip has room.
fn square(ui: &mut Ui, w: f32, name: &str, on: bool) -> (Rect, Response) {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
    if on || resp.hovered() {
        ui.painter()
            .rect_filled(r, 10, if on { Tokens::BG4 } else { Tokens::BG2 });
    }
    focus_ring(ui, &resp, r.shrink(1.0), 9);
    (
        r,
        resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(name),
    )
}
fn mark(ui: &mut Ui, icon: &str, name: &str, on: bool) -> Response {
    let (r, resp) = square(ui, 36.0, name, on);
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(20.0),
        if on { Tokens::TEXT } else { Tokens::TEXT2 },
    );
    resp
}
fn swatch(ui: &mut Ui, c: geom::Color, name: &str, on: bool) -> Response {
    let (r, resp) = square(ui, 28.0, name, false);
    let p = ui.painter();
    p.circle(r.center(), 8.5, color32(c), Stroke::new(1.0, Tokens::BG4));
    if on {
        p.circle_stroke(r.center(), 12.0, Stroke::new(2.0, Tokens::TEXT));
    }
    resp
}
fn dot(ui: &mut Ui, radius: f32, name: &str, on: bool) -> Response {
    let (r, resp) = square(ui, 28.0, name, on);
    ui.painter()
        .circle_filled(r.center(), radius, if on { Tokens::TEXT } else { Tokens::TEXT2 });
    resp
}

// ------------------------------------------------------------------------------------ choice of area

pub fn show_chooser(ctx: &egui::Context, sh: &Arc<Shared>, d: DisplayInfo) -> egui::ViewportId {
    let builder = cover("area", d.bounds, d.scale);
    let (sh, id) = (sh.clone(), chooser_id(d.id));
    ctx.show_viewport_deferred(id, builder, move |ui, class| {
        if !protect(ui.ctx()) {
            return;
        }
        if class != egui::ViewportClass::EmbeddedWindow {
            place::hold(ui.ctx(), d.bounds);
        }
        chooser(ui, &sh, &d);
    });
    id
}

/// Below this it is a click that slipped, not an area.
const SMALLEST: f32 = 48.0;

pub fn chooser(ui: &mut Ui, sh: &Shared, d: &DisplayInfo) {
    let full = ui.max_rect();
    let unit = |r: Rect| {
        geom::Rect::new(
            (r.left() - full.left()) / full.width(),
            (r.top() - full.top()) / full.height(),
            r.width() / full.width(),
            r.height() / full.height(),
        )
    };
    let real = |r: geom::Rect| {
        Rect::from_min_size(
            full.min + vec2(r.x * full.width(), r.y * full.height()),
            vec2(r.w * full.width(), r.h * full.height()),
        )
    };
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        sh.set_phase(Phase::Setup);
    }
    let mut now = sh.state().prefs.region.filter(|r| r.0 == d.id).map(|r| real(r.1));
    let bg = ui.interact(full, ui.unique_id().with("area"), SURFACE);
    let bg = bg.on_hover_cursor(CursorIcon::Crosshair);
    bg.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, t(K::AreaName)));
    let dragging = bg.dragged();
    if dragging {
        // egui only calls it a drag after a few points: the corner is where the button went down.
        let from = ui.input(|i| i.pointer.press_origin());
        if let (Some(a), Some(b)) = (from, bg.interact_pointer_pos()) {
            now = Some(Rect::from_two_pos(a, b).intersect(full));
        }
    }
    let p = ui.painter();
    let shade = Color32::from_black_alpha(130);
    let Some(mut r) = now else {
        p.rect_filled(full, 0, shade);
        let g = p.layout_no_wrap(t(K::DragArea).into(), FontId::proportional(16.0), Tokens::TEXT);
        let pill = Rect::from_center_size(full.center(), g.size() + vec2(48.0, 32.0));
        p.rect_filled(pill, 14, Tokens::BG1);
        p.galley(pill.center() - g.size() / 2.0, g, Tokens::TEXT);
        return;
    };
    // Darkens everything but the area.
    for side in [
        Rect::from_min_max(full.min, pos2(full.right(), r.top())),
        Rect::from_min_max(pos2(full.left(), r.bottom()), full.max),
        Rect::from_min_max(pos2(full.left(), r.top()), pos2(r.left(), r.bottom())),
        Rect::from_min_max(pos2(r.right(), r.top()), pos2(full.right(), r.bottom())),
    ] {
        p.rect_filled(side, 0, shade);
    }
    p.rect_stroke(r, 0, Stroke::new(2.0, Tokens::FOCUS), StrokeKind::Outside);
    if !dragging {
        handles(ui, full, &mut r);
    }
    let size = format!(
        "{} × {}",
        (r.width() / full.width() * d.width as f32).round(),
        (r.height() / full.height() * d.height as f32).round()
    );
    let p = ui.painter();
    let g = p.layout_no_wrap(size, mono(12.0), Tokens::TEXT);
    let tag = Rect::from_min_size(
        pos2(r.left(), (r.top() - 30.0).max(full.top() + 4.0)),
        g.size() + vec2(16.0, 8.0),
    );
    p.rect_filled(tag, 6, Tokens::BG1);
    p.galley(tag.min + vec2(8.0, 4.0), g, Tokens::TEXT);

    let small = r.width() < SMALLEST || r.height() < SMALLEST;
    if bg.drag_stopped() && small {
        sh.state().prefs.region = None;
        return;
    }
    sh.state().prefs.region = Some((d.id, unit(r)));
    if dragging || small {
        return;
    }
    let y = if r.bottom() + 62.0 < full.bottom() {
        r.bottom() + 14.0
    } else {
        r.bottom() - 56.0
    };
    let x = r.center().x.clamp(full.left() + 150.0, full.right() - 150.0);
    let at = Rect::from_center_size(pos2(x, y + 21.0), vec2(268.0, 42.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt("answer"));
    ui.horizontal_centered(|ui| {
        if sized_button(ui, Kind::Primary, ic::CHECK, t(K::UseArea), vec2(160.0, 42.0)).clicked() {
            sh.set_phase(Phase::Setup);
        }
        if sized_button(ui, Kind::Secondary, "", t(K::Cancel), vec2(100.0, 42.0)).clicked() {
            let mut s = sh.state();
            s.prefs.region = None;
            s.prefs.mode = super::Mode::Display;
            drop(s);
            sh.set_phase(Phase::Setup);
        }
    });
}

/// Corners, sides and the middle, to correct an area without starting over.
fn handles(ui: &Ui, full: Rect, r: &mut Rect) {
    let id = ui.unique_id();
    let inside = ui.interact(r.shrink(10.0), id.with("move"), Sense::DRAG);
    let inside = inside.on_hover_cursor(CursorIcon::Move);
    if inside.dragged() {
        let d = inside.drag_delta();
        let x = d.x.clamp(full.left() - r.left(), full.right() - r.right());
        let y = d.y.clamp(full.top() - r.top(), full.bottom() - r.bottom());
        *r = r.translate(vec2(x, y));
    }
    for (i, (h, v)) in [
        (-1, -1),
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
    ]
    .into_iter()
    .enumerate()
    {
        let at = r.center() + vec2(h as f32 * r.width() / 2.0, v as f32 * r.height() / 2.0);
        let g = ui.interact(
            Rect::from_center_size(at, vec2(20.0, 20.0)),
            id.with(("corner", i)),
            Sense::DRAG,
        );
        let g = g.on_hover_cursor(match (h, v) {
            (0, _) => CursorIcon::ResizeVertical,
            (_, 0) => CursorIcon::ResizeHorizontal,
            (a, b) if a == b => CursorIcon::ResizeNwSe,
            _ => CursorIcon::ResizeNeSw,
        });
        if g.dragged() {
            let d = g.drag_delta();
            let least = SMALLEST;
            match h {
                -1 => r.min.x = (r.min.x + d.x).clamp(full.left(), r.max.x - least),
                1 => r.max.x = (r.max.x + d.x).clamp(r.min.x + least, full.right()),
                _ => {}
            }
            match v {
                -1 => r.min.y = (r.min.y + d.y).clamp(full.top(), r.max.y - least),
                1 => r.max.y = (r.max.y + d.y).clamp(r.min.y + least, full.bottom()),
                _ => {}
            }
        }
        ui.painter()
            .circle(at, 5.0, Tokens::TEXT, Stroke::new(2.0, Tokens::SELECT));
    }
}
