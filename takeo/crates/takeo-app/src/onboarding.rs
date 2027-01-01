//! The first time: a few short steps, each one with something to do.

use crate::app::Shell;
use crate::icons::regular as ic;
use crate::platform::Platform;
use crate::settings::SpeechMode;
use crate::theme::{display, Tokens};
use crate::voice::{Model, Voice};
use crate::widgets::{button, hairline, message, row, sized_button, Kind, Tone};
use egui::{pos2, vec2, Rect, RichText, ScrollArea, Stroke, Ui};
use std::sync::Arc;
use std::time::{Duration, Instant};
use takeo_capture::{Permission, PermissionState};

crate::messages! {
    Welcome: "Grave a tela.\nO Takeo edita.", "Record your screen.\nTakeo edits it.";
    WelcomeHelp: "Você grava do seu jeito, com erros e pausas. No final, o vídeo já vem com cortes, zoom e legendas.", "Record it your way, slips and pauses included. When you stop, the video already has cuts, zoom and captions.";
    Language: "Idioma do programa", "App language";
    Permissions: "O macOS precisa da sua permissão", "macOS needs your permission";
    PermissionsHelp: "O Takeo só usa a tela, a câmera e o microfone com o gravador aberto.", "Takeo only uses the screen, the camera and the microphone while the recorder is open.";
    Screen: "Gravar a tela", "Record the screen";
    ScreenHelp: "Obrigatória. O macOS pode pedir para reabrir o Takeo.", "Required. macOS may ask you to reopen Takeo.";
    Mic: "Usar o microfone", "Use the microphone";
    MicHelp: "Para gravar a sua voz e fazer as legendas.", "To record your voice and make the captions.";
    Camera: "Usar a câmera", "Use the camera";
    CameraHelp: "Só se você quiser aparecer no vídeo.", "Only if you want to be in the video.";
    Input: "Perceber cliques e atalhos", "Notice clicks and shortcuts";
    InputHelp: "Para saber onde dar zoom. O que você digita não é guardado.", "To know where to zoom. What you type is not stored.";
    Allow: "Permitir", "Allow";
    Settings: "Abrir ajustes", "Open settings";
    Granted: "Permitido", "Allowed";
    Voice: "Legendas sem internet", "Captions without the internet";
    VoiceHelp: "Baixe um modelo para transformar a sua voz em texto neste computador. O download continua enquanto você usa o Takeo.", "Download a model to turn your voice into text on this computer. It keeps downloading while you use Takeo.";
    NoCaptions: "Não quero legendas", "I don't want captions";
    Without: "Sem legendas, sem destaques animados e sem corte por palavras.", "No captions, no animated highlights and no cutting by words.";
    Later: "Você pode baixar depois, em Configurações.", "You can download it later, in Settings.";
    Done: "Pronto para gravar", "Ready to record";
    DoneHelp: "Antes de gravar, você escolhe e testa a câmera e o microfone. Durante a gravação, o tempo e os botões ficam na tela, e não aparecem no vídeo.", "Before recording, you choose and test the camera and the microphone. While you record, the time and the buttons stay on the screen, and do not show in the video.";
    Draw: "Desenhe na tela ou abra o quadro branco", "Draw on the screen or open the whiteboard";
    Zoom: "Marque um zoom no momento certo", "Mark a zoom at the right moment";
    RecordStop: "Comece e termine de qualquer programa", "Start and finish from any app";
    AiHint: "Quer títulos, capítulos e edição por conversa? Coloque uma chave de inteligência artificial em Configurações.", "Want titles, chapters and editing by chat? Add an artificial intelligence key in Settings.";
    Continue: "Continuar", "Continue";
    Back: "Voltar", "Back";
    Start: "Começar", "Get started";
    Step: "Passo {n} de {total}", "Step {n} of {total}";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Welcome,
    Permissions,
    Voice,
    Done,
}
pub struct Onboarding {
    page: Page,
    states: Vec<(Permission, PermissionState)>,
    checked: Option<Instant>,
}
impl Default for Onboarding {
    fn default() -> Self {
        Self {
            page: Page::Welcome,
            states: vec![],
            checked: None,
        }
    }
}

const WANTED: [(Permission, K, K); 4] = [
    (Permission::Screen, K::Screen, K::ScreenHelp),
    (Permission::Microphone, K::Mic, K::MicHelp),
    (Permission::Camera, K::Camera, K::CameraHelp),
    (Permission::Input, K::Input, K::InputHelp),
];

impl Onboarding {
    fn pages(platform: &dyn Platform) -> Vec<Page> {
        let mut v = vec![Page::Welcome, Page::Permissions, Page::Voice, Page::Done];
        if !platform.asks_permission() {
            v.retain(|p| *p != Page::Permissions);
        }
        v
    }
    pub fn go(&mut self, p: Page) {
        self.page = p;
    }
    /// True when it ends.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        shell: &mut Shell,
        platform: &Arc<dyn Platform>,
        voice: &mut Voice,
    ) -> bool {
        let pages = Self::pages(&**platform);
        let at = pages.iter().position(|p| *p == self.page).unwrap_or(0);
        let mut done = false;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0, Tokens::BG0);
        // Like the first frame of a video: the art on one side, the words on the other.
        let art = Rect::from_min_max(full.min, pos2(full.left() + full.width() * 0.36, full.bottom()));
        ui.painter().rect_filled(art, 0, Tokens::BG1);
        let size = (art.width() * 0.52).min(230.0);
        crate::brand::mark(
            ui.painter(),
            art.center() - vec2(size / 2.0, size / 2.0),
            size,
            Tokens::TEXT,
        );
        let side = Rect::from_min_max(pos2(art.right(), full.top()), full.max);
        let w = (side.width() - 96.0).min(560.0);
        let foot = 96.0;
        let body = Rect::from_min_max(
            pos2(side.left() + 48.0, side.top() + 40.0),
            pos2(side.left() + 48.0 + w, side.bottom() - foot),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("body"));
        ScrollArea::vertical()
            .id_salt(at)
            .auto_shrink(false)
            .show(&mut child, |ui| match self.page {
                Page::Welcome => {
                    ui.add_space((body.height() - 320.0).max(0.0) / 2.0);
                    self.welcome(ui, shell);
                }
                Page::Permissions => self.permissions(ui, &**platform),
                Page::Voice => captions(ui, shell, voice),
                Page::Done => ready(ui, shell),
            });
        let bar = Rect::from_min_max(
            pos2(body.left(), side.bottom() - foot),
            pos2(body.right(), side.bottom() - 32.0),
        );
        ui.painter()
            .hline(bar.x_range(), bar.top(), Stroke::new(1.0, Tokens::LINE));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(bar).id_salt("foot"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
            let last = at + 1 == pages.len();
            let screen = self
                .states
                .iter()
                .any(|(p, s)| *p == Permission::Screen && *s != PermissionState::Granted);
            let can = self.page != Page::Permissions || !screen;
            let text = t(if last { K::Start } else { K::Continue });
            let kind = if can { Kind::Primary } else { Kind::Secondary };
            if sized_button(ui, kind, "", text, vec2(128.0, 42.0)).clicked() {
                match pages.get(at + 1) {
                    Some(p) => self.page = *p,
                    None => done = true,
                }
            }
            if at > 0 && sized_button(ui, Kind::Ghost, "", t(K::Back), vec2(90.0, 42.0)).clicked() {
                self.page = pages.get(at - 1).copied().unwrap_or(Page::Welcome);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Max), |ui| {
                let step = tf(K::Step, &[("n", &(at + 1)), ("total", &pages.len())]);
                ui.allocate_ui_with_layout(
                    vec2(160.0, 42.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| ui.label(RichText::new(step).size(12.5).color(Tokens::TEXT3)),
                );
            });
        });
        done
    }

    fn welcome(&mut self, ui: &mut Ui, shell: &mut Shell) {
        ui.label(
            RichText::new(t(K::Welcome))
                .font(display(38.0))
                .color(Tokens::TEXT)
                .line_height(Some(46.0)),
        );
        ui.add_space(12.0);
        text(ui, t(K::WelcomeHelp));
        ui.add_space(34.0);
        ui.label(RichText::new(t(K::Language)).size(13.0).color(Tokens::TEXT2));
        ui.add_space(2.0);
        crate::prefs::language(ui, &mut shell.settings.lang);
    }

    fn permissions(&mut self, ui: &mut Ui, platform: &dyn Platform) {
        if self.checked.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.checked = Some(Instant::now());
            self.states = WANTED.iter().map(|w| (w.0, platform.permission(w.0))).collect();
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        title(ui, t(K::Permissions));
        text(ui, t(K::PermissionsHelp));
        ui.add_space(14.0);
        hairline(ui);
        for ((p, name, help), (_, state)) in WANTED.into_iter().zip(&self.states) {
            row(ui, t(name), t(help), |ui| match state {
                PermissionState::Granted => {
                    ui.label(RichText::new(t(K::Granted)).size(13.0).color(Tokens::OK));
                    ui.label(RichText::new(ic::CHECK).size(15.0).color(Tokens::OK));
                }
                s => {
                    // Refused once, only the settings of the system can change it.
                    let k = if *s == PermissionState::Denied {
                        K::Settings
                    } else {
                        K::Allow
                    };
                    if button(ui, Kind::Secondary, "", t(k)).clicked() {
                        platform.request_permission(p);
                    }
                }
            });
        }
    }
}

fn title(ui: &mut Ui, s: &str) {
    ui.add(egui::Label::new(RichText::new(s).font(display(26.0)).color(Tokens::TEXT)).wrap());
    ui.add_space(4.0);
}
fn text(ui: &mut Ui, s: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(s)
                .size(15.0)
                .color(Tokens::TEXT2)
                .line_height(Some(23.0)),
        )
        .wrap(),
    );
}

fn captions(ui: &mut Ui, shell: &mut Shell, voice: &mut Voice) {
    title(ui, t(K::Voice));
    text(ui, t(K::VoiceHelp));
    ui.add_space(14.0);
    hairline(ui);
    let s = &mut shell.settings.speech;
    crate::prefs::models(ui, &mut s.model, voice);
    ui.add_space(10.0);
    let any = voice
        .models()
        .iter()
        .any(|m| !matches!(voice.state(m.id), Model::Absent | Model::Failed(_)));
    if !any {
        message(ui, Tone::Info, t(K::Later));
        let mut off = s.mode == SpeechMode::Off;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            crate::widgets::switch(ui, &mut off, t(K::NoCaptions));
            ui.label(RichText::new(t(K::NoCaptions)).size(13.0).color(Tokens::TEXT2));
        });
        if off {
            ui.add_space(2.0);
            ui.label(RichText::new(t(K::Without)).size(13.0).color(Tokens::TEXT3));
        }
        s.mode = match (off, s.mode) {
            (true, _) => SpeechMode::Off,
            (false, SpeechMode::Off) => SpeechMode::Local,
            (false, m) => m,
        };
    }
}

fn ready(ui: &mut Ui, shell: &Shell) {
    use crate::recorder::hotkeys::Action;
    title(ui, t(K::Done));
    text(ui, t(K::DoneHelp));
    ui.add_space(14.0);
    hairline(ui);
    for (a, k) in [
        (Action::Record, K::RecordStop),
        (Action::Pen, K::Draw),
        (Action::Mark, K::Zoom),
    ] {
        row(ui, t(k), "", |ui| {
            let keys = shell.settings.shortcuts.keys(a);
            crate::widgets::keycaps(ui, &keys);
        });
    }
    ui.add_space(18.0);
    ui.add(egui::Label::new(RichText::new(t(K::AiHint)).size(13.0).color(Tokens::TEXT3)).wrap());
}
