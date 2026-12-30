//! The settings. Every change is in force at once: there is no "save".

use crate::app::Shell;
use crate::i18n::Lang;
use crate::icons::regular as ic;
use crate::platform::Platform;
use crate::recorder::hotkeys::{from_press, Action, ACTIONS};
use crate::said::{said, sentence};
use crate::settings::SpeechMode;
use crate::theme::{display, semibold, Tokens};
use crate::update::{self, Update};
use crate::voice::{Model, Voice};
use crate::widgets::{
    button, color_button, focus_ring, hairline, keycaps, link, message, progress, row, segmented, select,
    switch, text_field, Kind, Tone,
};
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Frame, Margin, Panel, Rect, RichText, Role, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, WidgetInfo,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use takeo_ai::{AiConfig, AiError, Provider};
use takeo_core::geom::Color;
use takeo_core::model::FontFamily;
use takeo_core::time::{MS, SEC};

crate::messages! {
    Back: "Voltar", "Back";
    General: "Geral", "General";
    Recording: "Gravação", "Recording";
    Auto: "Edição automática", "Automatic edit";
    Brand: "Marca", "Brand";
    Voice: "Legendas e voz", "Captions and voice";
    Ai: "Inteligência artificial", "Artificial intelligence";
    Keys: "Atalhos", "Shortcuts";
    About: "Sobre o Takeo", "About Takeo";

    Language: "Idioma", "Language";
    LanguageHelp: "Do programa. O idioma da sua voz fica em Legendas e voz.", "Of the app. The language you speak is under Captions and voice.";
    System: "Do sistema", "System";
    Folder: "Pasta dos projetos", "Projects folder";
    Change: "Mudar", "Change";

    Fps: "Fluidez da gravação", "Recording smoothness";
    FpsHelp: "60 quadros por segundo deixam a rolagem e o mouse mais suaves. 30 pesa menos no computador.", "60 frames per second make scrolling and the mouse smoother. 30 is lighter on the computer.";
    FpsN: "{n} quadros/s", "{n} frames/s";
    Countdown: "Contagem antes de gravar", "Countdown before recording";
    None: "Sem contagem", "None";
    Seconds: "{n} segundos", "{n} seconds";
    Resolution: "Resolução do vídeo final", "Final video resolution";
    ResolutionHelp: "Vale para projetos novos. A tela é sempre gravada na resolução real dela.", "For new projects. The screen is always recorded at its real resolution.";

    AutoIntro: "O que o Takeo faz sozinho quando você para de gravar. Tudo pode ser mudado depois.", "What Takeo does by itself when you stop recording. Everything can be changed later.";
    Cuts: "Cortes", "Cuts";
    Silences: "Cortar pausas", "Cut pauses";
    SilencesHelp: "Encurta os silêncios entre as frases.", "Shortens the silence between sentences.";
    Pause: "Pausa mínima", "Shortest pause to cut";
    PauseS: "{n} s", "{n} s";
    Fillers: "Cortar vícios de fala", "Cut filler words";
    FillersHelp: "“É…”, “hum…”. Precisa da sua voz em texto: ligue em Legendas e voz.", "“Um…”, “uh…”. Needs your speech turned into text, under Captions and voice.";
    Retakes: "Cortar repetições", "Cut retakes";
    RetakesHelp: "Quando você erra e começa a frase de novo, fica só a última.", "When you slip and start the sentence again, only the last one stays.";
    Idle: "Acelerar esperas", "Speed up waiting";
    IdleHelp: "Momentos sem fala e com pouco movimento na tela.", "Moments with no speech and little happening on the screen.";
    Off: "Não", "Off";
    Movement: "Movimento", "Movement";
    Zooms: "Zoom automático", "Automatic zoom";
    ZoomsHelp: "Aproxima onde você clica e escreve, e acompanha o mouse.", "Moves in where you click and type, and follows the mouse.";
    Strength: "Força do zoom", "Zoom strength";
    Gentle: "Leve", "Gentle";
    Medium: "Média", "Medium";
    Strong: "Forte", "Strong";
    Full: "Tela cheia ao apresentar", "Full-screen presentations";
    FullHelp: "Slides e vídeos em tela cheia ocupam o quadro inteiro.", "Slides and full screen videos fill the whole frame.";
    Layouts: "Mover a câmera", "Move the camera";
    LayoutsHelp: "Você em destaque quando explica, no canto quando mostra a tela.", "You take the frame when you explain, and a corner when you show the screen.";
    Talk: "Câmera em tela cheia quando eu só falo", "Full-screen camera when I just talk";
    TalkHelp: "Enquanto o mouse fica parado, o seu rosto ocupa o vídeo todo.", "While the mouse is still, your face takes the whole video.";
    MouseStill: "Mouse parado por", "Mouse still for";
    Finish: "Acabamento", "Finish";
    Captions: "Legendas", "Captions";
    CaptionsHelp: "Feitas a partir da sua voz.", "Made from your voice.";
    Highlights: "Destaques animados", "Animated highlights";
    HighlightsHelp: "Animações nos pontos principais: frases, números, listas e comparações que entram junto com a sua voz. Precisa da sua voz em texto: ligue em Legendas e voz. Em português, inglês e espanhol; com a sua chave de IA, em qualquer idioma.", "Motion graphics at the main points: sentences, numbers, lists and comparisons that come in with your voice. Needs your speech turned into text, under Captions and voice. In Portuguese, English and Spanish; with your AI key, in any language.";
    Opening: "Abertura com o título", "Opening with the title";
    Closing: "Encerramento com a sua marca", "Closing with your brand";
    Music: "Música de fundo", "Background music";
    MusicHelp: "Baixa sozinha quando você fala.", "It gets quieter when you speak.";

    BrandIntro: "Usada nas aberturas, legendas e elementos dos projetos novos.", "Used in the openings, captions and elements of new projects.";
    BrandName: "Nome", "Name";
    BrandNameHint: "Seu nome ou o da empresa", "Your name or your company's";
    Logo: "Logotipo", "Logo";
    LogoHelp: "PNG com fundo transparente fica melhor.", "A PNG with a transparent background works best.";
    Choose: "Escolher", "Choose";
    Remove: "Remover", "Remove";
    Primary: "Cor principal", "Main colour";
    Secondary: "Cor de fundo", "Background colour";
    TextColor: "Cor do texto", "Text colour";
    Font: "Letra", "Font";
    Preview: "Como fica", "Preview";
    PreviewTitle: "Título do vídeo", "Video title";
    LogoLost: "O arquivo do logotipo não abre mais.", "The logo file no longer opens.";
    HardToRead: "O texto fica difícil de ler sobre este fundo.", "The text is hard to read on this background.";

    How: "Como transformar a voz em texto", "How to turn speech into text";
    Here: "Neste computador", "On this computer";
    Cloud: "Na internet", "Online";
    NoVoice: "Desligado", "Off";
    HereHelp: "A sua voz não sai do computador. Funciona sem internet depois de baixar um modelo.", "Your voice never leaves the computer. It works offline after you download a model.";
    CloudHelp: "O som da sua voz é enviado para {name} a cada vídeo.", "The sound of your voice is sent to {name} for every video.";
    CloudNeeds: "Só OpenAI e Groq fazem isso. Escolha um deles em Inteligência artificial e salve a sua chave.", "Only OpenAI and Groq do this. Pick one under Artificial intelligence and save your key.";
    OffHelp: "Sem legendas, sem destaques animados e sem corte por palavras.", "No captions, no animated highlights and no cutting by words.";
    Models: "Modelos", "Models";
    Recommended: "Recomendado", "Recommended";
    Download: "Baixar", "Download";
    Cancel: "Cancelar", "Cancel";
    InUse: "Em uso", "In use";
    Use: "Usar", "Use";
    DownloadFailed: "O download parou. {why}", "The download stopped. {why}";
    RemoveModel: "Remover modelo: {name}", "Remove model: {name}";
    RemoveFailed: "Não foi possível remover o modelo. {why}", "Could not remove the model. {why}";
    Speech: "Idioma da sua voz", "Language you speak";
    Detect: "Detectar sozinho", "Detect it";

    AiIntro: "Com uma chave sua, o Takeo escreve títulos, capítulos e textos, e você pode pedir mudanças conversando. Sem ela, todo o resto funciona; os destaques animados, só em português, inglês e espanhol.", "With a key of your own, Takeo writes titles, chapters and texts, and you can ask for changes by chatting. Without it, everything else works; animated highlights only in Portuguese, English and Spanish.";
    UseAi: "Usar inteligência artificial", "Use artificial intelligence";
    Provider: "Serviço", "Service";
    Other: "Outro, compatível com OpenAI", "Other, OpenAI compatible";
    Key: "Chave de API", "API key";
    KeySaved: "Chave guardada", "Key saved";
    KeyHint: "Cole a sua chave", "Paste your key";
    GetKey: "Criar uma chave", "Get a key";
    Test: "Testar", "Test";
    SaveTest: "Salvar e testar", "Save and test";
    Testing: "Testando…", "Testing…";
    Works: "Funcionando com {model}.", "Working with {model}.";
    KeyHelp: "Fica guardada no cofre de senhas do sistema, nunca no projeto.", "Kept in the system's password store, never in the project.";
    NotKept: "O sistema não deixou guardar a chave. Ela vale até você fechar o Takeo.", "The system did not let Takeo keep the key. It works until you close the app.";
    OtherServer: "A chave guardada é de {server} e não é enviada para este endereço. Se ele pede uma, cole aqui.", "The saved key belongs to {server} and is not sent to this address. If it needs one, paste it here.";
    Address: "Endereço", "Address";
    Model: "Modelo", "Model";
    ModelHelp: "O padrão já é uma boa escolha.", "The default is already a good choice.";
    ModelHint: "Nome do modelo", "Model name";
    Default: "Padrão", "Default";
    Sent: "O que é enviado", "What is sent";
    SentHelp: "As palavras que você falou, os pontos onde você clicou, a estrutura da edição e o que você escreve na conversa. A imagem da tela, a câmera e o som não são enviados. A cobrança do uso é direto entre você e o serviço.", "The words you said, the points where you clicked, the structure of the edit and what you write in the chat. The picture of the screen, the camera and the sound are not sent. The service bills you directly for the use.";
    SentVoiceHelp: "As palavras que você falou, os pontos onde você clicou, a estrutura da edição e o que você escreve na conversa. O som da sua voz também, porque em Legendas e voz você escolheu transcrever na internet. A imagem da tela e a câmera não são enviadas. A cobrança do uso é direto entre você e o serviço.", "The words you said, the points where you clicked, the structure of the edit and what you write in the chat. The sound of your voice too, because under Captions and voice you chose to transcribe online. The picture of the screen and the camera are not sent. The service bills you directly for the use.";
    NoKey: "Cole uma chave para testar.", "Paste a key to test.";
    BadKey: "A chave foi recusada. Confira se ela foi copiada inteira e ainda está ativa.", "The key was refused. Check that you copied all of it and that it is still active.";
    Quota: "Sem saldo ou acima do limite neste serviço. {why}", "Out of credit or over the limit on this service. {why}";
    Network: "Sem conexão com o serviço. Confira a internet e tente de novo.", "Could not reach the service. Check your internet and try again.";
    Refused: "O modelo recusou o pedido. Tente outro modelo.", "The model refused the request. Try another model.";
    BadAnswer: "O serviço respondeu de um jeito inesperado. Confira o modelo e o endereço. {why}", "The service gave an unexpected answer. Check the model and the address. {why}";

    KeysIntro: "Funcionam em qualquer programa enquanto o gravador está aberto.", "They work in any app while the recorder is open.";
    KeyRecord: "Gravar e parar", "Record and stop";
    KeyPause: "Pausar e continuar", "Pause and resume";
    KeyRestart: "Reiniciar", "Restart";
    KeyMark: "Zoom aqui", "Zoom here";
    KeyPen: "Caneta", "Pen";
    KeyBoard: "Quadro branco", "Whiteboard";
    KeyClear: "Limpar o desenho", "Clear the drawing";
    Press: "Aperte a combinação", "Press the keys";
    ChangeKey: "Mudar atalho: {name}", "Change shortcut: {name}";
    NoKeys: "Sem atalho", "Not set";
    Taken: "Outro programa já usa esta combinação. Escolha outra.", "Another app already uses this combination. Pick another one.";
    Repeated: "Esta combinação já é de “{name}”.", "“{name}” already uses this combination.";
    Reset: "Voltar aos atalhos originais", "Restore the original shortcuts";
}

/// Names of the services; the last one is a description, so it is translated.
fn provider_name(p: Provider) -> &'static str {
    match p {
        Provider::Compatible => t(K::Other),
        p => takeo_ai::label(p),
    }
}
/// What a person can do about it.
pub fn explain(e: &AiError) -> String {
    match e {
        AiError::NoKey => t(K::NoKey).into(),
        AiError::BadKey => t(K::BadKey).into(),
        AiError::Quota(w) => tf(K::Quota, &[("why", &said(w))]),
        AiError::Network(_) => t(K::Network).into(),
        AiError::Refused => t(K::Refused).into(),
        AiError::BadAnswer(w) => tf(K::BadAnswer, &[("why", &said(w))]),
        e => sentence(e),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    General,
    Recording,
    Auto,
    Brand,
    Voice,
    Ai,
    Keys,
    About,
}
pub const TABS: [Tab; 8] = [
    Tab::General,
    Tab::Recording,
    Tab::Auto,
    Tab::Brand,
    Tab::Voice,
    Tab::Ai,
    Tab::Keys,
    Tab::About,
];
impl Tab {
    fn of(self) -> (&'static str, &'static str) {
        match self {
            Tab::General => (ic::GEAR, t(K::General)),
            Tab::Recording => (ic::MONITOR, t(K::Recording)),
            Tab::Auto => (ic::MAGIC_WAND, t(K::Auto)),
            Tab::Brand => (ic::PALETTE, t(K::Brand)),
            Tab::Voice => (ic::CLOSED_CAPTIONING, t(K::Voice)),
            Tab::Ai => (ic::SPARKLE, t(K::Ai)),
            Tab::Keys => (ic::KEYBOARD, t(K::Keys)),
            Tab::About => (ic::INFO, t(K::About)),
        }
    }
}

pub enum Ask {
    Back,
    PickFolder,
    PickLogo,
    /// In the new version.
    Restart,
}
/// What the settings use besides the settings.
pub struct Tools<'a> {
    pub platform: &'a Arc<dyn Platform>,
    pub voice: &'a mut Voice,
    pub update: &'a mut Update,
    /// Shortcuts that another program holds.
    pub taken: &'a [Action],
}

struct Check {
    provider: Provider,
    /// The key could not be kept by the system.
    kept: bool,
    answer: Result<String, AiError>,
    models: Vec<String>,
}
enum Test {
    None,
    Running(Receiver<Check>),
    Done(Check),
}

pub struct Prefs {
    pub tab: Tab,
    /// The shortcut waiting for its new keys.
    pub listening: Option<Action>,
    repeated: Option<(Action, Action)>,
    key: String,
    test: Test,
    /// Models that each service said it has.
    models: HashMap<Provider, Vec<String>>,
    /// File and picture, or `None` when it does not open.
    logo: Option<(PathBuf, Option<egui::TextureHandle>)>,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            tab: Tab::General,
            listening: None,
            repeated: None,
            key: String::new(),
            test: Test::None,
            models: HashMap::new(),
            logo: None,
        }
    }
}

impl Prefs {
    pub fn ui(&mut self, ui: &mut Ui, shell: &mut Shell, tools: &mut Tools) -> Option<Ask> {
        let mut ask = None;
        self.poll();
        Panel::left("prefs")
            .exact_size(264.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(Tokens::BG1)
                    .inner_margin(Margin::symmetric(16, 20)),
            )
            .show(ui, |ui| {
                if button(ui, Kind::Ghost, ic::ARROW_LEFT, t(K::Back)).clicked() {
                    ask = Some(Ask::Back);
                }
                ui.add_space(14.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                for tab in TABS {
                    let (icon, text) = tab.of();
                    if side_item(ui, icon, text, self.tab == tab).clicked() {
                        self.tab = tab;
                        self.listening = None;
                    }
                }
            });
        if self.listening.is_none()
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
            && ui.memory(|m| m.focused().is_none())
        {
            ask = Some(Ask::Back);
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(Tokens::BG0))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt(self.tab as u8)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        Frame::new()
                            .inner_margin(Margin::symmetric(40, 28))
                            .show(ui, |ui| {
                                // Long lines are hard to follow from the name to its control.
                                ui.set_max_width(ui.available_width().min(720.0));
                                ui.label(
                                    RichText::new(self.tab.of().1)
                                        .font(display(22.0))
                                        .color(Tokens::TEXT),
                                );
                                ui.add_space(6.0);
                                match self.tab {
                                    Tab::General => general(ui, shell, &mut ask),
                                    Tab::Recording => recording(ui, shell),
                                    Tab::Auto => auto(ui, shell),
                                    Tab::Brand => self.brand(ui, shell, &mut ask),
                                    Tab::Voice => voice(ui, shell, tools),
                                    Tab::Ai => self.ai(ui, shell, tools),
                                    Tab::Keys => self.keys(ui, shell, tools),
                                    Tab::About => {
                                        if update::about(ui, tools.update, &mut shell.settings.auto_update) {
                                            ask = Some(Ask::Restart);
                                        }
                                    }
                                }
                            });
                    });
            });
        ask
    }

    fn poll(&mut self) {
        if let Test::Running(rx) = &self.test {
            if let Ok(c) = rx.try_recv() {
                if !c.models.is_empty() {
                    self.models.insert(c.provider, c.models.clone());
                }
                self.test = Test::Done(c);
            }
        }
    }

    // ------------------------------------------------------------------------------------------ brand

    fn brand(&mut self, ui: &mut Ui, shell: &mut Shell, ask: &mut Option<Ask>) {
        intro(ui, t(K::BrandIntro));
        let b = &mut shell.settings.brand;
        if b.logo.as_ref().map(Path::new) != self.logo.as_ref().map(|l| l.0.as_path()) {
            self.logo = b
                .logo
                .as_ref()
                .map(|p| (p.into(), picture(ui.ctx(), Path::new(p))));
        }
        ui.add_space(6.0);
        let logo = self.logo.as_ref().and_then(|l| l.1.as_ref());
        preview(ui, b, logo);
        ui.add_space(8.0);
        row(ui, t(K::BrandName), "", |ui| {
            text_field(
                ui,
                &mut b.name,
                t(K::BrandName),
                t(K::BrandNameHint),
                280.0,
                false,
            );
        });
        row(ui, t(K::Logo), t(K::LogoHelp), |ui| {
            if button(ui, Kind::Secondary, "", t(K::Choose)).clicked() {
                *ask = Some(Ask::PickLogo);
            }
            if b.logo.is_some() && button(ui, Kind::Ghost, "", t(K::Remove)).clicked() {
                b.logo = None;
            }
        });
        if matches!(self.logo, Some((_, None))) {
            ui.add_space(8.0);
            message(ui, Tone::Warn, t(K::LogoLost));
        }
        for (k, c) in [
            (K::Primary, &mut b.primary),
            (K::Secondary, &mut b.secondary),
            (K::TextColor, &mut b.text),
        ] {
            row(ui, t(k), "", |ui| color(ui, t(k), c));
        }
        if contrast(b.text, b.secondary) < 3.0 {
            ui.add_space(8.0);
            message(ui, Tone::Warn, t(K::HardToRead));
        }
        row(ui, t(K::Font), "", |ui| {
            segmented(
                ui,
                t(K::Font),
                &mut b.font,
                &[
                    (FontFamily::Sora, "Sora"),
                    (FontFamily::Inter, "Inter"),
                    (FontFamily::JetbrainsMono, "JetBrains Mono"),
                ],
            );
        });
    }

    // --------------------------------------------------------------------------------------------- ai

    fn ai(&mut self, ui: &mut Ui, shell: &mut Shell, tools: &mut Tools) {
        intro(ui, t(K::AiIntro));
        row(ui, t(K::UseAi), "", |ui| {
            switch(ui, &mut shell.settings.ai.enabled, t(K::UseAi))
        });
        if !shell.settings.ai.enabled {
            return;
        }
        let a = &mut shell.settings.ai;
        row(ui, t(K::Provider), "", |ui| {
            select(ui, t(K::Provider), provider_name(a.provider), 250.0, |ui| {
                for p in takeo_ai::PROVIDERS {
                    if ui.selectable_label(a.provider == p, provider_name(p)).clicked() && a.provider != p {
                        a.provider = p;
                        // The models of one service do not exist in another.
                        a.model.clear();
                        self.key.clear();
                        self.test = Test::None;
                    }
                }
            });
        });
        let provider = a.provider;
        let compatible = provider == Provider::Compatible;
        let reachable = !compatible || takeo_ai::server(&a.base_url).is_some();
        if compatible {
            row(ui, t(K::Address), "", |ui| {
                text_field(
                    ui,
                    &mut a.base_url,
                    t(K::Address),
                    "http://localhost:11434/v1",
                    340.0,
                    false,
                );
            });
            if !a.base_url.trim().is_empty() {
                if let Err(e) = takeo_ai::check_base_url(&a.base_url) {
                    ui.add_space(8.0);
                    message(ui, Tone::Warn, &explain(&e));
                }
            }
        }
        let saved = !shell.key().is_empty();
        let stored = shell.keys.get(&provider).is_some_and(|k| !k.is_empty());
        let running = matches!(self.test, Test::Running(..));
        let mut go = false;
        row(ui, t(K::Key), t(K::KeyHelp), |ui| {
            let typed = !self.key.trim().is_empty();
            let text = t(if running {
                K::Testing
            } else if typed {
                K::SaveTest
            } else {
                K::Test
            });
            let can = !running && reachable && (typed || saved || compatible);
            ui.add_enabled_ui(can, |ui| go = button(ui, Kind::Secondary, "", text).clicked());
            let hint = t(if saved { K::KeySaved } else { K::KeyHint });
            let r = text_field(ui, &mut self.key, t(K::Key), hint, 230.0, true);
            go |= can && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        let of = &shell.settings.ai.key_server;
        if stored && !saved && reachable && !of.is_empty() {
            ui.add_space(10.0);
            message(ui, Tone::Warn, &tf(K::OtherServer, &[("server", of)]));
        }
        if let Test::Done(c) = &self.test {
            if c.provider == provider {
                ui.add_space(10.0);
                match &c.answer {
                    Ok(m) => message(ui, Tone::Good, &tf(K::Works, &[("model", m)])),
                    Err(e) => message(ui, Tone::Bad, &explain(e)),
                }
                if !c.kept {
                    message(ui, Tone::Warn, t(K::NotKept));
                }
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let url = takeo_ai::key_url(provider);
            if !url.is_empty() && link(ui, t(K::GetKey)).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
            if stored {
                ui.add_space(12.0);
                if link(ui, t(K::Remove)).clicked() {
                    shell.keys.remove(&provider);
                    self.key.clear();
                    self.test = Test::None;
                    let p = tools.platform.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = p.save_key(provider, "") {
                            tracing::warn!("key not removed: {e}");
                        }
                    });
                }
            }
        });
        if go {
            self.start_test(ui.ctx(), shell, tools.platform);
        }
        let a = &mut shell.settings.ai;
        row(ui, t(K::Model), t(K::ModelHelp), |ui| {
            if compatible {
                text_field(ui, &mut a.model, t(K::Model), t(K::ModelHint), 250.0, false);
                return;
            }
            let default = format!("{}: {}", t(K::Default), takeo_ai::default_model(provider));
            let now = if a.model.is_empty() { &default } else { &a.model };
            let now = now.clone();
            select(ui, t(K::Model), &now, 250.0, |ui| {
                if ui.selectable_label(a.model.is_empty(), &default).clicked() {
                    a.model.clear();
                }
                let known = self.models.get(&provider);
                let all: Vec<&str> = match known {
                    Some(v) => v.iter().map(String::as_str).collect(),
                    None => takeo_ai::suggested_models(provider).to_vec(),
                };
                for m in all {
                    if ui.selectable_label(a.model == m, m).clicked() {
                        a.model = m.into();
                    }
                }
            });
        });
        ui.add_space(20.0);
        heading(ui, t(K::Sent));
        let voice =
            shell.settings.speech.mode == SpeechMode::Cloud && takeo_ai::supports_transcription(provider);
        let sent = t(if voice { K::SentVoiceHelp } else { K::SentHelp });
        ui.add(egui::Label::new(RichText::new(sent).size(13.0).color(Tokens::TEXT2)).wrap());
        ui.add_space(20.0);
    }

    fn start_test(&mut self, ctx: &egui::Context, shell: &mut Shell, platform: &Arc<dyn Platform>) {
        let provider = shell.settings.ai.provider;
        let typed = std::mem::take(&mut self.key).trim().to_owned();
        let new = !typed.is_empty();
        if new {
            shell.keys.insert(provider, typed);
            if provider == Provider::Compatible {
                let ai = &mut shell.settings.ai;
                ai.key_server = takeo_ai::server(&ai.base_url).unwrap_or_default();
            }
        }
        let cfg = AiConfig {
            provider,
            model: shell.settings.ai.model.clone(),
            base_url: shell.settings.ai.base_url.clone(),
            key: shell.key(),
        };
        let (tx, rx) = channel();
        let (p, ctx) = (platform.clone(), ctx.clone());
        std::thread::spawn(move || {
            // The store of the system may ask the person something: it cannot hold the window.
            let kept = !new
                || p.save_key(provider, &cfg.key)
                    .inspect_err(|e| tracing::warn!("key not kept: {e}"))
                    .is_ok();
            let answer = p.test_ai(cfg.clone());
            let models = if answer.is_ok() {
                p.ai_models(cfg).unwrap_or_default()
            } else {
                vec![]
            };
            let _ = tx.send(Check {
                provider,
                kept,
                answer,
                models,
            });
            ctx.request_repaint();
        });
        self.test = Test::Running(rx);
    }

    // ------------------------------------------------------------------------------------------- keys

    fn keys(&mut self, ui: &mut Ui, shell: &mut Shell, tools: &Tools) {
        intro(ui, t(K::KeysIntro));
        let s = &mut shell.settings.shortcuts;
        if let Some(a) = self.listening {
            let pressed = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers)),
                    _ => None,
                })
            });
            match pressed {
                Some((egui::Key::Escape, _)) => self.listening = None,
                Some((egui::Key::Backspace | egui::Key::Delete, m)) if m.is_none() => {
                    s.set(a, String::new());
                    self.listening = None;
                }
                Some((key, m)) => {
                    if let Some(new) = from_press(m, key) {
                        let owner = ACTIONS
                            .into_iter()
                            .find(|o| *o != a && s.keys(*o) == keys_of(&new));
                        self.repeated = owner.map(|o| (a, o));
                        if owner.is_none() {
                            s.set(a, new);
                            self.listening = None;
                        }
                    }
                }
                None => {}
            }
        }
        for a in ACTIONS {
            let name = action_name(a);
            let warning = match self.repeated {
                Some((on, owner)) if on == a && self.listening == Some(a) => {
                    tf(K::Repeated, &[("name", &action_name(owner))])
                }
                _ if tools.taken.contains(&a) && self.listening.is_none() => t(K::Taken).into(),
                _ => String::new(),
            };
            row(ui, name, "", |ui| {
                let on = self.listening == Some(a);
                let r = combo(ui, &tf(K::ChangeKey, &[("name", &name)]), &s.keys(a), on);
                if r.clicked() {
                    self.listening = (!on).then_some(a);
                    self.repeated = None;
                }
            });
            if !warning.is_empty() {
                ui.add_space(8.0);
                message(ui, Tone::Warn, &warning);
            }
        }
        ui.add_space(12.0);
        if *s != Default::default() && link(ui, t(K::Reset)).clicked() {
            *s = Default::default();
            self.listening = None;
        }
    }
}

fn keys_of(s: &str) -> Vec<String> {
    let mut one = crate::settings::Shortcuts::default();
    one.set(Action::Record, s.into());
    one.keys(Action::Record)
}
/// Also on the card. Whoever learned it from a button finds its word here.
pub fn action_name(a: Action) -> &'static str {
    t(match a {
        Action::Record => K::KeyRecord,
        Action::Pause => K::KeyPause,
        Action::Restart => K::KeyRestart,
        Action::Mark => K::KeyMark,
        Action::Pen => K::KeyPen,
        Action::Board => K::KeyBoard,
        Action::Clear | Action::Leave => K::KeyClear,
    })
}

fn side_item(ui: &mut Ui, icon: &str, text: &str, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, text));
    let fill = match (on, resp.hovered()) {
        (true, _) => Tokens::BG3,
        (_, true) => Tokens::BG2,
        _ => Color32::TRANSPARENT,
    };
    let ink = if on { Tokens::TEXT } else { Tokens::TEXT2 };
    let p = ui.painter();
    p.rect_filled(r, 9, fill);
    p.text(
        pos2(r.left() + 22.0, r.center().y),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(18.0),
        if on { Tokens::FOCUS } else { Tokens::TEXT3 },
    );
    p.text(
        pos2(r.left() + 42.0, r.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(14.0),
        ink,
    );
    focus_ring(ui, &resp, r.shrink(1.0), 8);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
fn intro(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(13.5).color(Tokens::TEXT2)).wrap());
    ui.add_space(8.0);
}
fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(semibold(14.0)).color(Tokens::TEXT));
    ui.add_space(4.0);
}

fn combo(ui: &mut Ui, name: &str, keys: &[String], on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(210.0, 36.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{name}, {}", keys.join(" "))));
    let line = if on {
        Tokens::FOCUS
    } else if resp.hovered() {
        Tokens::BG4
    } else {
        Tokens::LINE
    };
    ui.painter()
        .rect(r, 8, Tokens::BG1, Stroke::new(1.0, line), StrokeKind::Inside);
    if on || keys.is_empty() {
        let k = if on { K::Press } else { K::NoKeys };
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            t(k),
            FontId::proportional(13.0),
            if on { Tokens::FOCUS } else { Tokens::TEXT3 },
        );
    } else {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(10.0, 0.0))));
        ui.horizontal_centered(|ui| keycaps(ui, keys));
    }
    focus_ring(ui, &resp, r, 8);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

// ------------------------------------------------------------------------------------------- general

/// Also in the first steps.
pub fn language(ui: &mut Ui, lang: &mut Option<Lang>) {
    let changed = segmented(
        ui,
        t(K::Language),
        lang,
        &[
            (None, t(K::System)),
            (Some(Lang::PtBr), "Português"),
            (Some(Lang::En), "English"),
        ],
    );
    if changed {
        crate::i18n::set(lang.unwrap_or_else(crate::i18n::from_system));
        ui.ctx().request_repaint();
    }
}
fn general(ui: &mut Ui, shell: &mut Shell, ask: &mut Option<Ask>) {
    let s = &mut shell.settings;
    row(ui, t(K::Language), t(K::LanguageHelp), |ui| {
        language(ui, &mut s.lang)
    });
    row(ui, t(K::Folder), &s.projects.to_string_lossy(), |ui| {
        if button(ui, Kind::Secondary, "", t(K::Change)).clicked() {
            *ask = Some(Ask::PickFolder);
        }
    });
}

fn recording(ui: &mut Ui, shell: &mut Shell) {
    let s = &mut shell.settings;
    row(ui, t(K::Fps), t(K::FpsHelp), |ui| {
        let n = [30, 60].map(|n| tf(K::FpsN, &[("n", &n)]));
        segmented(ui, t(K::Fps), &mut s.record.fps, &[(30, &n[0]), (60, &n[1])]);
    });
    row(ui, t(K::Countdown), "", |ui| {
        let n = [3, 5].map(|n| tf(K::Seconds, &[("n", &n)]));
        segmented(
            ui,
            t(K::Countdown),
            &mut s.record.countdown,
            &[(0, t(K::None)), (3, &n[0]), (5, &n[1])],
        );
    });
    crate::recorder::remind_me(ui, &mut s.record.remind);
    row(ui, t(K::Resolution), t(K::ResolutionHelp), |ui| {
        segmented(
            ui,
            t(K::Resolution),
            &mut s.export.resolution,
            &[(1080, "1080p"), (1440, "1440p"), (2160, "4K")],
        );
    });
}

fn auto(ui: &mut Ui, shell: &mut Shell) {
    let a = &mut shell.settings.auto;
    let toggle = |ui: &mut Ui, on: &mut bool, k: K, help: Option<K>| {
        row(ui, t(k), help.map_or("", t), |ui| switch(ui, on, t(k)));
    };
    intro(ui, t(K::AutoIntro));
    ui.add_space(10.0);
    heading(ui, t(K::Movement));
    toggle(ui, &mut a.zooms, K::Zooms, Some(K::ZoomsHelp));
    if a.zooms {
        row(ui, t(K::Strength), "", |ui| {
            let near = |v: f32| {
                [1.4, 1.8, 2.4]
                    .into_iter()
                    .min_by(|a: &f32, b| (a - v).abs().total_cmp(&(b - v).abs()))
                    .unwrap_or(1.8)
            };
            let mut v = near(a.zoom_scale);
            let all = [(1.4, t(K::Gentle)), (1.8, t(K::Medium)), (2.4, t(K::Strong))];
            if segmented(ui, t(K::Strength), &mut v, &all) {
                a.zoom_scale = v;
            }
        });
    }
    toggle(ui, &mut a.full_screen, K::Full, Some(K::FullHelp));
    toggle(ui, &mut a.camera_layouts, K::Layouts, Some(K::LayoutsHelp));
    if a.camera_layouts {
        toggle(ui, &mut a.talk_full, K::Talk, Some(K::TalkHelp));
    }
    if a.camera_layouts && a.talk_full {
        row(ui, t(K::MouseStill), "", |ui| {
            let all = [5, 8, 15, 30].map(|n| (n * SEC, tf(K::PauseS, &[("n", &n)])));
            let all = all.each_ref().map(|(v, name)| (*v, name.as_str()));
            segmented(ui, t(K::MouseStill), &mut a.talk_after, &all);
        });
    }
    ui.add_space(26.0);
    heading(ui, t(K::Cuts));
    toggle(ui, &mut a.cut_silences, K::Silences, Some(K::SilencesHelp));
    if a.cut_silences {
        row(ui, t(K::Pause), "", |ui| {
            let n = ["0,5", "0,7", "1,2"].map(|n| {
                let n = if crate::i18n::lang() == Lang::En {
                    n.replace(',', ".")
                } else {
                    n.into()
                };
                tf(K::PauseS, &[("n", &n)])
            });
            segmented(
                ui,
                t(K::Pause),
                &mut a.min_silence,
                &[(500 * MS, &n[0]), (700 * MS, &n[1]), (1200 * MS, &n[2])],
            );
        });
    }
    toggle(ui, &mut a.remove_fillers, K::Fillers, Some(K::FillersHelp));
    toggle(ui, &mut a.remove_retakes, K::Retakes, Some(K::RetakesHelp));
    row(ui, t(K::Idle), t(K::IdleHelp), |ui| {
        segmented(
            ui,
            t(K::Idle),
            &mut a.idle_speed,
            &[(1.0, t(K::Off)), (2.0, "2×"), (4.0, "4×"), (8.0, "8×")],
        );
    });
    ui.add_space(26.0);
    heading(ui, t(K::Finish));
    toggle(ui, &mut a.captions, K::Captions, Some(K::CaptionsHelp));
    toggle(ui, &mut a.highlights, K::Highlights, Some(K::HighlightsHelp));
    toggle(ui, &mut a.opening_card, K::Opening, None);
    toggle(ui, &mut a.closing_card, K::Closing, None);
    toggle(ui, &mut a.music, K::Music, Some(K::MusicHelp));
    ui.add_space(20.0);
}

// --------------------------------------------------------------------------------------------- brand

pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.luminance() + 0.05, b.luminance() + 0.05);
    a.max(b) / a.min(b)
}
fn color(ui: &mut Ui, name: &str, c: &mut Color) {
    color_button(ui, c).widget_info(|| WidgetInfo::labeled(Role::ColorWell, true, name));
    ui.label(
        RichText::new(c.to_hex())
            .font(crate::theme::mono(12.0))
            .color(Tokens::TEXT3),
    );
}
fn picture(ctx: &egui::Context, file: &Path) -> Option<egui::TextureHandle> {
    let i = image::open(file)
        .inspect_err(|e| tracing::debug!("logo: {e}"))
        .ok()?
        .thumbnail(512, 512)
        .into_rgba8();
    let size = [i.width() as usize, i.height() as usize];
    let img = egui::ColorImage::from_rgba_unmultiplied(size, i.as_raw());
    Some(ctx.load_texture("logo", img, egui::TextureOptions::LINEAR))
}
/// An opening card in small, with the colours and the letter chosen.
fn preview(ui: &mut Ui, b: &takeo_core::model::BrandKit, logo: Option<&egui::TextureHandle>) {
    use crate::recorder::ink::color32;
    let w = ui.available_width().min(420.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, w * 9.0 / 16.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, t(K::Preview)));
    let p = ui.painter();
    p.rect_filled(r, 12, color32(b.secondary));
    let ink = color32(b.text);
    let left = r.left() + w * 0.09;
    let mid = r.center().y;
    let font = |size: f32| match b.font {
        FontFamily::Sora => display(size),
        FontFamily::Inter => semibold(size),
        FontFamily::JetbrainsMono => crate::theme::mono(size),
    };
    let name = if b.name.trim().is_empty() {
        t(K::BrandNameHint)
    } else {
        b.name.trim()
    };
    let title = Rect::from_min_size(pos2(left, mid - 16.0), vec2(w * 0.82, 34.0));
    crate::widgets::elided(p, title, Align2::LEFT_CENTER, t(K::PreviewTitle), font(27.0), ink);
    p.rect_filled(
        Rect::from_min_size(pos2(left, mid + 28.0), vec2(54.0, 5.0)),
        2,
        color32(b.primary),
    );
    let under = Rect::from_min_size(pos2(left, mid + 46.0), vec2(w * 0.82, 20.0));
    crate::widgets::elided(
        p,
        under,
        Align2::LEFT_CENTER,
        name,
        font(13.0),
        ink.gamma_multiply(0.8),
    );
    if let Some(tex) = logo {
        let s = tex.resolution_vec2();
        let k = (w * 0.3 / s.x.max(1.0)).min(38.0 / s.y.max(1.0));
        let at = Rect::from_min_size(pos2(left, r.top() + w * 0.08), s * k);
        p.image(
            tex.id(),
            at,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

// --------------------------------------------------------------------------------------------- voice

const LANGS: [(&str, &str); 12] = [
    ("pt", "Português"),
    ("en", "English"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("tr", "Türkçe"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("id", "Bahasa Indonesia"),
];

fn voice(ui: &mut Ui, shell: &mut Shell, tools: &mut Tools) {
    ui.add_space(8.0);
    heading(ui, t(K::How));
    ui.add_space(2.0);
    segmented(
        ui,
        t(K::How),
        &mut shell.settings.speech.mode,
        &[
            (SpeechMode::Local, t(K::Here)),
            (SpeechMode::Cloud, t(K::Cloud)),
            (SpeechMode::Off, t(K::NoVoice)),
        ],
    );
    ui.add_space(8.0);
    let provider = shell.settings.ai.provider;
    let cloud = shell.ai().is_some() && takeo_ai::supports_transcription(provider);
    match shell.settings.speech.mode {
        SpeechMode::Local => intro(ui, t(K::HereHelp)),
        SpeechMode::Cloud if cloud => {
            intro(ui, &tf(K::CloudHelp, &[("name", &provider_name(provider))]));
        }
        SpeechMode::Cloud => message(ui, Tone::Warn, t(K::CloudNeeds)),
        SpeechMode::Off => {
            intro(ui, t(K::OffHelp));
            return;
        }
    }
    if shell.settings.speech.mode == SpeechMode::Local {
        ui.add_space(16.0);
        heading(ui, t(K::Models));
        hairline(ui);
        models(ui, &mut shell.settings.speech.model, tools.voice);
    }
    row(ui, t(K::Speech), "", |ui| {
        let lang = &mut shell.settings.speech.lang;
        let now = lang
            .as_deref()
            .map_or(t(K::Detect), |l| {
                LANGS.iter().find(|x| x.0 == l).map_or(l, |x| x.1)
            })
            .to_owned();
        select(ui, t(K::Speech), &now, 200.0, |ui| {
            if ui.selectable_label(lang.is_none(), t(K::Detect)).clicked() {
                *lang = None;
            }
            for (code, name) in LANGS {
                if ui.selectable_label(lang.as_deref() == Some(code), name).clicked() {
                    *lang = Some(code.into());
                }
            }
        });
    });
}

/// Also in the first steps.
pub fn models(ui: &mut Ui, chosen: &mut Option<String>, voice: &mut Voice) {
    let now = voice.chosen(chosen.as_deref()).map(|m| m.id);
    let all: Vec<_> = voice.models().to_vec();
    for m in all {
        let mut help = size(m.bytes);
        if m.recommended {
            help = format!("{help}   {}", t(K::Recommended));
        }
        let state = voice.state(m.id);
        let label = model_label(m.label);
        row(ui, &label, &help, |ui| match &state {
            Model::Downloading(k) => {
                if button(ui, Kind::Ghost, "", t(K::Cancel)).clicked() {
                    voice.cancel(m.id);
                }
                progress(ui, *k, 130.0, &label);
                ui.label(
                    RichText::new(format!("{:.0}%", k * 100.0))
                        .size(12.5)
                        .color(Tokens::TEXT2),
                );
            }
            Model::Installed if now == Some(m.id) => {
                remove(ui, voice, m.id, &label);
                ui.label(RichText::new(t(K::InUse)).size(13.0).color(Tokens::OK));
                ui.label(RichText::new(ic::CHECK).size(15.0).color(Tokens::OK));
            }
            Model::Installed => {
                remove(ui, voice, m.id, &label);
                if button(ui, Kind::Secondary, "", t(K::Use)).clicked() {
                    *chosen = Some(m.id.into());
                }
            }
            Model::Absent | Model::Failed(_) => {
                if button(ui, Kind::Secondary, ic::DOWNLOAD_SIMPLE, t(K::Download)).clicked() {
                    // The one being downloaded is the one wanted.
                    *chosen = Some(m.id.into());
                    voice.download(ui.ctx(), m.id);
                }
            }
        });
        if let Some((_, why)) = voice.stuck.as_ref().filter(|s| s.0 == m.id) {
            ui.add_space(8.0);
            message(ui, Tone::Bad, tf(K::RemoveFailed, &[("why", why)]).trim());
        }
        if let Model::Failed(why) = &state {
            ui.add_space(8.0);
            message(ui, Tone::Bad, tf(K::DownloadFailed, &[("why", why)]).trim());
        }
    }
}
/// Also the way out of a file that was damaged after the download.
fn remove(ui: &mut Ui, voice: &mut Voice, id: &str, name: &str) {
    let r = crate::widgets::icon_button(ui, ic::TRASH, &tf(K::RemoveModel, &[("name", &name)]));
    if r.clicked() {
        voice.remove(id);
    }
}
fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb < 1000.0 {
        return format!("{mb:.0} MB");
    }
    let gb = format!("{:.1} GB", mb / 1000.0);
    if crate::i18n::lang() == Lang::PtBr {
        gb.replace('.', ",")
    } else {
        gb
    }
}
/// The crate names its models in Portuguese.
fn model_label(label: &str) -> String {
    let en = match label {
        "Rápido" => "Fast",
        "Equilibrado" => "Balanced",
        "Mais preciso, mais lento" => "Most accurate, slowest",
        other => other,
    };
    if crate::i18n::lang() == Lang::En {
        en
    } else {
        label
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contrast_follows_wcag() {
        assert!((contrast(Color::WHITE, Color::BLACK) - 21.0).abs() < 0.01);
        assert!((contrast(Color::BLACK, Color::BLACK) - 1.0).abs() < 1e-6);
        assert!(contrast(Color::hex(0x777777), Color::WHITE) < 4.5);
    }
    #[test]
    fn every_voice_model_has_a_name_in_english() {
        let _turn = crate::fake::speak(Lang::En);
        for m in takeo_speech::models() {
            assert_ne!(model_label(m.label), m.label);
        }
    }
    #[test]
    fn a_failure_says_what_to_do_and_never_shows_the_key() {
        for e in [
            AiError::NoKey,
            AiError::BadKey,
            AiError::Network("connection reset by sk-123".into()),
        ] {
            let s = explain(&e);
            assert!(!s.contains("sk-") && s.len() > 15, "{s}");
        }
    }
}
