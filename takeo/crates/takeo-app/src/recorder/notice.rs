//! What is said near the controls while recording: a line that passes, or what is being left out of the video, with the
//! button that solves it. It makes no sound, leaves the keyboard with the program being presented and is not in the
//! video.

use super::bar::{self, protect, window, SURFACE};
use super::remind::Reminder;
use super::signs::Part;
use super::{camera, notice_id, place, Phase, Shared, State};
use crate::icons::regular as ic;
use crate::theme::{semibold, Tokens};
use crate::widgets::{elided, focus_ring, sized_button, Kind, Tone};
use egui::{
    pos2, vec2, Align2, CursorIcon, FontId, Galley, Id, Rect, Response, Role, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo,
};
use std::sync::Arc;
use takeo_capture::{DeviceInfo, Extra, Missing};
use takeo_core::geom;

crate::messages! {
    Voiceless: "Gravando sem a sua voz.", "Recording without your voice.";
    Imageless: "Gravando sem a sua imagem.", "Recording without your image.";
    Neither: "Gravando sem a sua voz e sem a sua imagem.", "Recording without your voice and without your image.";
    NoMic: "Gravando sem a sua voz: nenhum microfone está conectado.", "Recording without your voice: no microphone is connected.";
    Muted: "O microfone não está captando nada. Ele pode estar mudo.", "The microphone is not picking anything up. It may be muted.";
    Unmute: "Procure um botão de mudo nele ou no teclado, e veja o volume de entrada nas configurações de som do computador.", "Look for a mute button on it or on the keyboard, and check the input volume in the sound settings of the computer.";
    NoVoice: "Não estou ouvindo a sua voz neste microfone.", "I am not hearing your voice on this microphone.";
    Closer: "Fale mais perto dele, ou aumente o volume de entrada nas configurações de som do computador.", "Speak closer to it, or turn up the input volume in the sound settings of the computer.";
    Playing: "O computador está tocando som, e ele não está sendo gravado.", "The computer is playing sound, and it is not being recorded.";
    Dark: "A câmera está sem imagem. Ela pode estar tampada.", "The camera has no picture. It may be covered.";
    InUse: "Em uso: {name}", "In use: {name}";
    Which: "Qual microfone?", "Which microphone?";
    Change: "Trocar de microfone", "Change microphone";
    Back: "Voltar", "Back";
    Fine: "Tudo bem assim", "That is fine";
    Leave: "Deixar assim", "Leave it out";
    GotIt: "Entendi", "Got it";
}

/// In words, what the sign of it says in amber.
pub fn lost(m: Missing) -> &'static str {
    t(match m {
        Missing::Muted => K::Muted,
        Missing::NoVoice => K::NoVoice,
        Missing::Playing => K::Playing,
        Missing::Dark => K::Dark,
    })
}

#[derive(Clone)]
enum Act {
    Turn(Part),
    /// Shows the other microphones, or goes back.
    Choose(bool),
    Use(String),
    Fine,
}
/// What is on show now.
pub struct Notice {
    tone: Tone,
    text: String,
    /// In smaller letters: which device it is, or what to do.
    more: String,
    /// To be chosen from.
    mics: Vec<DeviceInfo>,
    acts: Vec<(Act, &'static str)>,
    about: Option<Reminder>,
}
impl Notice {
    /// What has just happened comes first, because it passes.
    pub fn now(s: &State) -> Option<Self> {
        let mut n = Self {
            tone: Tone::Warn,
            text: String::new(),
            more: String::new(),
            mics: vec![],
            acts: vec![],
            about: None,
        };
        if let Some((tone, text)) = s.current_notice() {
            (n.tone, n.text) = (tone, text.into());
            return Some(n);
        }
        let r = s.reminder()?;
        n.about = Some(r);
        let turn = |p: Part| (Act::Turn(p), p.turn_on());
        // Of a microphone that is not there, nothing can be turned on nor looked at.
        let none = s.listed && s.mics.is_empty();
        match r {
            Reminder::Without { voice, image } => {
                n.text = t(match (voice, image) {
                    (true, true) => K::Neither,
                    (true, _) if none => K::NoMic,
                    (true, _) => K::Voiceless,
                    _ => K::Imageless,
                })
                .into();
                n.acts.extend((voice && !none).then(|| turn(Part::Mic)));
                n.acts.extend(image.then(|| turn(Part::Camera)));
                n.acts.push((Act::Fine, t(K::Fine)));
            }
            Reminder::Lost(m @ (Missing::Muted | Missing::NoVoice)) => {
                let (this, others): (Vec<_>, Vec<_>) =
                    s.mics.iter().partition(|d| Some(&d.id) == s.devices.mic.as_ref());
                n.text = lost(m).into();
                if none {
                    n.text = t(K::NoMic).into();
                } else if others.is_empty() {
                    n.more = t(if m == Missing::Muted { K::Unmute } else { K::Closer }).into();
                } else {
                    if let Some(d) = this.first() {
                        n.more = tf(K::InUse, &[("name", &d.name)]);
                    }
                    if s.reminders.choosing {
                        n.text = t(K::Which).into();
                        n.mics = others.into_iter().cloned().collect();
                        n.acts.push((Act::Choose(false), t(K::Back)));
                        return Some(n);
                    }
                    n.acts.push((Act::Choose(true), t(K::Change)));
                }
                n.acts.push((Act::Fine, t(K::Fine)));
            }
            Reminder::Lost(m @ Missing::Playing) => {
                n.text = lost(m).into();
                n.acts = vec![turn(Part::System), (Act::Fine, t(K::Leave))];
            }
            Reminder::Lost(m @ Missing::Dark) => {
                n.text = lost(m).into();
                n.acts = vec![(Act::Fine, t(K::GotIt))];
            }
        }
        Some(n)
    }

    /// The words, broken where they do not fit.
    fn words(&self, ctx: &egui::Context) -> [Arc<Galley>; 2] {
        let wide = WIDEST - WORDS - EDGE.x;
        [
            (&self.text, 13.5, Tokens::TEXT),
            (&self.more, 12.5, Tokens::TEXT2),
        ]
        .map(|(text, size, ink)| {
            ctx.fonts_mut(|f| f.layout(text.clone(), FontId::proportional(size), ink, wide))
        })
    }
    /// Where each button begins, after the sign, and how wide it is.
    fn buttons(&self, ctx: &egui::Context) -> Vec<(f32, f32)> {
        let mut x = 0.0;
        let one = |(_, name): &(Act, &str)| {
            let at = (x, long(ctx, name, semibold(13.0)) + 28.0);
            x += at.1 + GAP;
            at
        };
        self.acts.iter().map(one).collect()
    }
    pub fn size(&self, ctx: &egui::Context) -> Vec2 {
        let [text, more] = self.words(ctx).map(|g| g.size());
        let mut size = vec2(text.x, text.y);
        if !self.more.is_empty() {
            size = vec2(size.x.max(more.x), size.y + 3.0 + more.y);
        }
        if !self.mics.is_empty() {
            let names = self.mics.iter().map(|d| long(ctx, &d.name, NAME) + NAME_EDGES);
            let widest = names.fold(300.0, f32::max).min(WIDEST - WORDS - EDGE.x);
            let rows = self.mics.len().min(ROWS) as f32;
            size = vec2(size.x.max(widest), size.y + 12.0 + rows * (BUTTON + GAP) - GAP);
        }
        if let Some((x, w)) = self.buttons(ctx).last() {
            size = vec2(size.x.max(x + w), size.y + 12.0 + BUTTON);
        }
        size + vec2(WORDS + EDGE.x, 2.0 * EDGE.y)
    }
}
fn long(ctx: &egui::Context, text: &str, font: FontId) -> f32 {
    let g = ctx.fonts_mut(|f| f.layout_no_wrap(text.into(), font, Tokens::TEXT));
    g.size().x
}
/// The menu bar of macOS, with a notch, stays in front of our windows.
pub const MENU: f32 = if cfg!(target_os = "macos") { 38.0 } else { 0.0 };
const WIDEST: f32 = 484.0;
/// Where the words begin, after the sign.
const WORDS: f32 = 44.0;
const EDGE: Vec2 = vec2(16.0, 13.0);
const BUTTON: f32 = 34.0;
const GAP: f32 = 6.0;
/// Microphones that are seen without scrolling.
const ROWS: usize = 4;
const NAME: FontId = FontId::proportional(13.0);
/// On the two sides of a name, with its icon.
const NAME_EDGES: f32 = 46.0;

/// Above the controls, or the first place near them where it is over nothing of ours. `tools` are those of the drawing.
pub fn position(s: &State, size: Vec2, k: f32, tools: Option<geom::Rect>) -> geom::Rect {
    let (w, h, gap) = (size.x * k, size.y * k, 10.0 * k);
    let bar = s.bar.at;
    // The overlay has only the display that is being recorded.
    let near = place::display_at(&s.displays, bar).filter(|_| tools.is_none());
    let screen = near.map_or(s.on_display, |d| d.bounds);
    let screen = geom::Rect::new(screen.x, screen.y + MENU * k, screen.w, screen.h - MENU * k);
    let face = camera::shown(s).then_some(s.face.at);
    let ours: Vec<_> = [Some(bar), tools, face].into_iter().flatten().collect();
    let beside = ours.iter().flat_map(|o| [o.x - w - gap, o.right() + gap]);
    let column = |x: f32| {
        let rows = ours.iter().flat_map(|o| [o.y - h - gap, o.bottom() + gap]);
        rows.map(move |y| place::inside(screen, geom::Rect::new(x, y, w, h)))
    };
    std::iter::once(bar.center().x - w / 2.0)
        .chain(beside)
        .flat_map(column)
        // What a small display has no room for goes over the image, and over the controls last.
        .min_by_key(|r| ours.iter().map(|o| place::overlaps(*r, *o)).collect::<Vec<_>>())
        .unwrap_or(bar)
}

/// There is something to say, and a window of its own to say it: while drawing, the overlay does.
pub fn wanted(s: &State) -> bool {
    let any = s.current_notice().is_some() || s.reminder().is_some();
    any && s.phase == Phase::Recording && !bar::embedded(s)
}
/// What is said now, where its window goes, and the units of that display.
fn placed(ctx: &egui::Context, s: &State) -> Option<(Notice, geom::Rect, f32)> {
    let n = Notice::now(s)?;
    let k = place::units_of(place::display_at(&s.displays, s.bar.at).map_or(s.scale, |d| d.scale));
    let at = position(s, n.size(ctx), k, None);
    Some((n, at, k))
}
/// Where one with buttons is, on the desktop.
pub fn asking_at(ctx: &egui::Context, s: &State) -> Option<geom::Rect> {
    let (n, at, _) = placed(ctx, s).filter(|_| wanted(s))?;
    (!n.acts.is_empty()).then_some(at)
}
/// And the button that only closes it: for a hand that comes from outside, in the rehearsal.
pub fn fine_at(ctx: &egui::Context, s: &State) -> Option<geom::Vec2> {
    let (n, at, k) = placed(ctx, s).filter(|_| wanted(s))?;
    let which = n.acts.iter().position(|a| matches!(a.0, Act::Fine))?;
    let (x, w) = n.buttons(ctx)[which];
    let (x, up) = (WORDS + x + w / 2.0, EDGE.y + BUTTON / 2.0);
    Some(geom::Vec2::new(at.x + x * k, at.bottom() - up * k))
}
pub fn show(ctx: &egui::Context, sh: &Arc<Shared>) -> Option<egui::ViewportId> {
    let builder = {
        let s = sh.state();
        let (n, at, k) = placed(ctx, &s)?;
        window("notice", vec2(at.w / k, at.h / k))
            .with_position(pos2(at.x / k, at.y / k))
            // A line that passes is not in the way of the program below. Buttons have to be pressed.
            .with_mouse_passthrough(n.acts.is_empty())
            .with_active(false)
    };
    let sh = sh.clone();
    ctx.show_viewport_deferred(notice_id(), builder, move |ui, class| {
        if !protect(ui.ctx()) {
            return forget(ui);
        }
        if class != egui::ViewportClass::EmbeddedWindow {
            let s = sh.state();
            let k = place::Map::of(ui.ctx(), s.bar.at).k;
            let want = position(&s, ui.ctx().content_rect().size(), k, None);
            drop(s);
            place::hold(ui.ctx(), want);
        }
        contents(ui, &sh);
    });
    Some(notice_id())
}
pub fn contents(ui: &mut Ui, sh: &Shared) {
    let n = Notice::now(&sh.state());
    if let Some(n) = n {
        paint(ui, sh, &n, ui.max_rect());
    }
}
/// In the overlay, which has every click while the person draws.
pub fn inside(ui: &mut Ui, sh: &Shared, map: place::Map, tools: Rect) {
    let found = {
        let s = sh.state();
        Notice::now(&s).map(|n| {
            let at = position(&s, n.size(ui.ctx()), map.k, Some(map.global_rect(tools)));
            (n, map.local_rect(at))
        })
    };
    match found {
        Some((n, at)) => paint(ui, sh, &n, at),
        None => forget(ui),
    }
}

/// What it is about and when it came, by the clock of the window.
type Came = ((Option<Reminder>, bool), f64);
fn came() -> Id {
    Id::unique("notice-came")
}
/// The next one is new, even if it says the same.
fn forget(ui: &Ui) {
    ui.data_mut(|d| d.remove::<Came>(came()));
}
/// It comes where the hand may be: what is pressed at once was meant for what was there before.
fn was_read(ui: &Ui, n: &Notice) -> bool {
    let what = (n.about, n.mics.is_empty());
    let now = ui.input(|i| i.time);
    let since = ui.data_mut(|d| {
        let last = d.get_temp_mut_or::<Came>(came(), (what, now));
        if last.0 != what {
            *last = (what, now);
        }
        last.1
    });
    now - since > 0.4
}

fn paint(ui: &mut Ui, sh: &Shared, n: &Notice, full: Rect) {
    let live = !n.acts.is_empty();
    let read = was_read(ui, n);
    // Nothing is drawn under the buttons; under a line that passes the hand goes on.
    let sense = if live { SURFACE } else { Sense::hover() };
    let bg = ui.interact(full, ui.unique_id().with("notice"), sense);
    let all = format!("{} {}", n.text, n.more);
    bg.widget_info(|| WidgetInfo::labeled(Role::Alert, true, all.trim()));
    if live {
        sh.touched(ui, full);
    }
    let [text, more] = n.words(ui.ctx());
    let p = ui.painter();
    let line = Stroke::new(1.0, n.tone.color().gamma_multiply(0.55));
    p.rect(full.shrink(0.5), 14, Tokens::BG1, line, StrokeKind::Inside);
    let at = full.min + vec2(WORDS, EDGE.y);
    let first = text.rows.first().map_or(0.0, |r| r.height());
    let font = FontId::proportional(18.0);
    let sign = pos2(full.left() + 25.0, at.y + first / 2.0);
    p.text(sign, Align2::CENTER_CENTER, n.tone.icon(), font, n.tone.color());
    let mut y = at.y + text.size().y;
    p.galley(at, text, Tokens::TEXT);
    if !n.more.is_empty() {
        let at = pos2(at.x, y + 3.0);
        y = at.y + more.size().y;
        p.galley(at, more, Tokens::TEXT2);
    }
    let room = Rect::from_min_max(pos2(at.x, y + 12.0), full.max - EDGE);
    let mut pressed = None;
    if !n.mics.is_empty() {
        let list = room.with_max_y(room.bottom() - BUTTON - 12.0);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(list).id_salt("microphones"));
        ScrollArea::vertical().show(&mut ui, |ui| {
            ui.spacing_mut().item_spacing.y = GAP;
            for d in &n.mics {
                if choice(ui, &d.name).clicked() {
                    pressed = Some(Act::Use(d.id.clone()));
                }
            }
        });
    }
    let row = room.with_min_y(room.bottom() - BUTTON);
    let mut ui = ui.new_child(UiBuilder::new().max_rect(row).id_salt("answers"));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for (act, name) in &n.acts {
            let kind = match act {
                Act::Fine if n.acts.len() > 1 => Kind::Ghost,
                _ => Kind::Secondary,
            };
            if sized_button(ui, kind, "", name, vec2(0.0, BUTTON)).clicked() {
                pressed = Some(act.clone());
            }
        }
    });
    match pressed.filter(|_| read) {
        Some(Act::Turn(p)) => sh.turn_on(p),
        Some(Act::Use(id)) => sh.ask_for(Extra::Mic(id)),
        Some(Act::Fine) => n.about.into_iter().for_each(|r| sh.is_fine(r)),
        Some(Act::Choose(on)) => {
            sh.state().reminders.choosing = on;
            sh.wake();
        }
        None => {}
    }
}
/// A microphone by its name, however long.
fn choice(ui: &mut Ui, name: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), BUTTON), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let back = if resp.hovered() { Tokens::BG3 } else { Tokens::BG2 };
    let p = ui.painter();
    p.rect(r, 8, back, Stroke::new(1.0, Tokens::BG4), StrokeKind::Inside);
    let icon = pos2(r.left() + 18.0, r.center().y);
    let font = FontId::proportional(16.0);
    p.text(icon, Align2::CENTER_CENTER, ic::MICROPHONE, font, Tokens::TEXT2);
    let words = Rect::from_min_size(r.min + vec2(34.0, 0.0), r.size() - vec2(NAME_EDGES, 0.0));
    elided(p, words, Align2::LEFT_CENTER, name, NAME, Tokens::TEXT);
    focus_ring(ui, &resp, r, 8);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
