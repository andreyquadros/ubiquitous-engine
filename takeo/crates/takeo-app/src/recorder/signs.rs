//! The camera, the microphone and the sound of the computer at a glance. On the card and under the countdown, what the
//! video is going to have; on the controls, what it has now, and the way to turn on what was forgotten.

use super::camera::Look;
use super::{notice, Phase, Shared, State};
use crate::icons::regular as ic;
use crate::theme::Tokens;
use crate::widgets::{elided, focus_ring, meter};
use egui::{
    pos2, vec2, Align2, CursorIcon, FontId, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo,
};
use takeo_capture::{DeviceInfo, Extra, Missing, Parts, Permission};

crate::messages! {
    Camera: "câmera", "camera";
    Mic: "microfone", "microphone";
    System: "som do computador", "computer sound";
    Goes: "Vai para o vídeo: {what}.", "Goes into the video: {what}.";
    Broken: "Com problema: {what}.", "Problem with: {what}.";
    StaysOut: "Fica de fora: {what}.", "Stays out: {what}.";
    TurnCamera: "Ligar a câmera", "Turn on the camera";
    TurnMic: "Ligar o microfone", "Turn on the mic";
    TurnSystem: "Gravar o som", "Record the sound";
    Turning: "Ligando…", "Starting…";
    NoMic: "Sem microfone", "No microphone";
    Muted: "Microfone mudo", "Mic is muted";
    NoVoice: "Sem voz", "No voice";
    Help: "O que fazer?", "What to do?";
}

/// What a recording may have besides the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Camera,
    Mic,
    System,
}
impl Part {
    /// Always in this order.
    pub const ALL: [Part; 3] = [Part::Camera, Part::Mic, Part::System];

    /// Where something is missing.
    pub fn of(m: Missing) -> Self {
        match m {
            Missing::Muted | Missing::NoVoice => Part::Mic,
            Missing::Playing => Part::System,
            Missing::Dark => Part::Camera,
        }
    }
    pub fn within(self, p: Parts) -> bool {
        match self {
            Part::Camera => p.camera,
            Part::Mic => p.mic,
            Part::System => p.system,
        }
    }
    pub fn permission(self) -> Permission {
        match self {
            Part::Camera => Permission::Camera,
            Part::Mic => Permission::Microphone,
            Part::System => Permission::Screen,
        }
    }
    pub fn icon(self, on: bool) -> &'static str {
        match (self, on) {
            (Part::Camera, true) => ic::WEBCAM,
            (Part::Camera, false) => ic::WEBCAM_SLASH,
            (Part::Mic, true) => ic::MICROPHONE,
            (Part::Mic, false) => ic::MICROPHONE_SLASH,
            (Part::System, true) => ic::SPEAKER_HIGH,
            (Part::System, false) => ic::SPEAKER_SLASH,
        }
    }
    fn name(self) -> &'static str {
        t(match self {
            Part::Camera => K::Camera,
            Part::Mic => K::Mic,
            Part::System => K::System,
        })
    }
    /// How the capture begins to say that it did not turn on.
    pub fn did_not(self) -> &'static str {
        match self {
            Part::Camera => "a câmera não ligou: ",
            Part::Mic => "o microfone não ligou: ",
            Part::System => "o som do computador não ligou: ",
        }
    }
    /// The words of the button that does it.
    pub fn turn_on(self) -> &'static str {
        t(match self {
            Part::Camera => K::TurnCamera,
            Part::Mic => K::TurnMic,
            Part::System => K::TurnSystem,
        })
    }
}
impl From<&Extra> for Part {
    fn from(e: &Extra) -> Self {
        match e {
            Extra::Camera(_) => Part::Camera,
            Extra::Mic(_) => Part::Mic,
            Extra::System => Part::System,
        }
    }
}

impl State {
    /// What the choices of the card give to the video. The switches are believed until the devices are known.
    pub fn chosen_parts(&self) -> Parts {
        let there = |on: bool, all: &[DeviceInfo], p: Part| {
            on && !(self.listed && all.is_empty()) && !self.missing.contains(&p.permission())
        };
        Parts {
            camera: there(self.prefs.camera_on, &self.cameras, Part::Camera),
            mic: there(self.prefs.mic_on, &self.mics, Part::Mic),
            system: self.prefs.system_audio,
        }
    }
    /// What is wrong with a part that is on, or with the sound of the computer while it is left out.
    pub fn lost(&self, p: Part) -> Option<Missing> {
        self.status.missing.iter().copied().find(|m| Part::of(*m) == p)
    }
}

/// Side by side: what stays out of the video is crossed, and amber while there is something to turn on. What is on and
/// does not work has a warning beside it.
pub fn glance(ui: &mut Ui, sh: &Shared, r: Rect) -> Response {
    let all = {
        let s = sh.state();
        let choosing = s.phase == Phase::Setup;
        let parts = if choosing { s.chosen_parts() } else { s.parts };
        Part::ALL.map(|p| {
            let on = p.within(parts);
            let failed = match p {
                Part::Camera => s.look == Look::Failed,
                Part::Mic => false,
                Part::System => s.deaf,
            };
            let wrong = on && (failed || s.lost(p).is_some());
            // The computer has none, and nobody asked for it.
            let none = match p {
                Part::Camera => !s.prefs.camera_on && s.cameras.is_empty(),
                Part::Mic => !s.prefs.mic_on && s.mics.is_empty(),
                Part::System => false,
            };
            let ink = match on {
                true if !wrong => Tokens::TEXT,
                false if none => Tokens::TEXT3,
                _ => Tokens::WARN,
            };
            (p, on, wrong, ink)
        })
    };
    let h = r.height();
    for (i, (p, on, wrong, ink)) in all.into_iter().enumerate() {
        let at = pos2(r.left() + r.width() * (i as f32 + 0.5) / 3.0, r.center().y);
        let sign = |at, icon, size| {
            ui.painter()
                .text(at, Align2::CENTER_CENTER, icon, FontId::proportional(size), ink);
        };
        sign(at, p.icon(on), h);
        if wrong {
            sign(at + vec2(0.6, -0.3) * h, ic::WARNING_CIRCLE, h * 0.6);
        }
    }
    let said: Vec<_> = [
        (K::Goes, true, false),
        (K::Broken, true, true),
        (K::StaysOut, false, false),
    ]
    .into_iter()
    .filter_map(|(k, on, wrong)| {
        let these = all.iter().filter(|a| (a.1, a.2) == (on, wrong));
        let what: Vec<_> = these.map(|a| a.0.name()).collect();
        (!what.is_empty()).then(|| tf(k, &[("what", &what.join(", "))]))
    })
    .collect();
    let said = said.join(" ");
    let resp = ui.interact(r, ui.unique_id().with("glance"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    resp.on_hover_text(said)
}

pub fn starting() -> &'static str {
    t(K::Turning)
}
/// Something is on its way. It goes round at the pace of the window: a spinner would ask for sixty pictures a second.
pub fn turning(ui: &Ui, at: Pos2, radius: f32) {
    let from = (ui.input(|i| i.time) * 5.0 % std::f64::consts::TAU) as f32;
    let arc = (0..=16).map(|i| at + radius * Vec2::angled(from + i as f32 * 0.27));
    let line = Stroke::new(2.0, Tokens::TEXT2);
    ui.painter().add(egui::Shape::line(arc.collect(), line));
}

/// On the controls, the microphone or the computer: what is heard of it, or the button that turns it on. When something is
/// wrong it is one too, and says what.
pub fn source(ui: &mut Ui, sh: &Shared, r: Rect, part: Part, level: f32) {
    let (on, wrong, coming, none) = {
        let s = sh.state();
        let none = part == Part::Mic && s.mics.is_empty();
        (
            part.within(s.parts),
            s.lost(part),
            s.reminders.turning(part),
            none,
        )
    };
    let (words, name) = match wrong {
        _ if coming => (t(K::Turning), format!("{}: {}", part.name(), t(K::Turning))),
        _ if !on && none => (t(K::NoMic), t(K::NoMic).into()),
        _ if !on => (part.turn_on(), part.turn_on().into()),
        Some(m) => {
            let short = if m == Missing::NoVoice {
                K::NoVoice
            } else {
                K::Muted
            };
            (t(short), notice::lost(m).to_owned())
        }
        None => ("", part.name().into()),
    };
    let act = !coming && if on { wrong.is_some() } else { !none };
    let sense = if act { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(r, ui.unique_id().with(part.icon(true)), sense);
    resp.widget_info(|| {
        let role = match (act, words) {
            (true, _) => Role::Button,
            (_, "") => Role::Meter,
            _ => Role::Label,
        };
        let mut i = WidgetInfo::labeled(role, true, &name);
        i.value = (role == Role::Meter).then_some(level.into());
        i
    });
    // What pressing a wrong one does is for the hand that comes to press it.
    let words = if on && act && resp.hovered() {
        t(K::Help)
    } else {
        words
    };
    let p = ui.painter();
    if act {
        let (back, line) = if resp.hovered() {
            (Tokens::BG3, Tokens::BG4)
        } else {
            (Tokens::BG2, Tokens::LINE)
        };
        p.rect(r, 8, back, Stroke::new(1.0, line), StrokeKind::Inside);
    }
    let at = pos2(r.left() + 13.0, r.center().y);
    if coming {
        turning(ui, at, 6.0);
    } else {
        let ink = if wrong.is_some() {
            Tokens::WARN
        } else {
            Tokens::TEXT2
        };
        let font = FontId::proportional(15.0);
        p.text(at, Align2::CENTER_CENTER, part.icon(on), font, ink);
    }
    let rest = r.with_min_x(r.left() + 27.0).with_max_x(r.right() - 6.0);
    if words.is_empty() {
        meter(
            p,
            Rect::from_center_size(rest.center(), vec2(rest.width(), 12.0)),
            level,
        );
    } else {
        let ink = if act { Tokens::TEXT } else { Tokens::TEXT2 };
        elided(
            p,
            rest,
            Align2::LEFT_CENTER,
            words,
            FontId::proportional(12.0),
            ink,
        );
    }
    if !act {
        return;
    }
    focus_ring(ui, &resp, r.shrink(1.0), 7);
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        match wrong.filter(|_| on) {
            Some(m) => sh.say_again(m),
            None => sh.turn_on(part),
        }
    }
}
