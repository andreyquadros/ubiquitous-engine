//! The AI side of the editor. The person pastes their own key; nothing is sent anywhere without one, and what
//! is sent is text (transcript and a description of the edit), never the video. The only exception is cloud
//! transcription, which sends the voice track and has to be chosen explicitly.

use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;
use takeo_core::autoedit::AutoEditReport;
use takeo_core::model::{Metadata, Project, TextCue, Transcript};
use takeo_core::motion::MotionScene;
use takeo_core::ops::EditOp;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AiError {
    #[error("chave de API ausente")]
    NoKey,
    #[error("chave de API recusada")]
    BadKey,
    #[error("sem saldo ou limite atingido: {0}")]
    Quota(String),
    #[error("sem conexão: {0}")]
    Network(String),
    #[error("o modelo recusou o pedido")]
    Refused,
    #[error("resposta inesperada: {0}")]
    BadAnswer(String),
    #[error("{0} não oferece este recurso")]
    Unsupported(&'static str),
    #[error("cancelado")]
    Cancelled,
}
pub type Result<T, E = AiError> = std::result::Result<T, E>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    #[default]
    Anthropic,
    OpenAi,
    Gemini,
    Groq,
    /// Any server that speaks OpenAI's Chat Completions: OpenRouter, xAI, Ollama, LM Studio...
    Compatible,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub provider: Provider,
    pub model: String,
    /// Only for `Compatible`.
    pub base_url: String,
    /// Never serialised: it lives in the system keychain.
    #[serde(skip)]
    pub key: String,
}
impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: Provider::Anthropic,
            model: String::new(),
            base_url: String::new(),
            key: String::new(),
        }
    }
}
/// The key must not reach a log through `{:?}`.
impl std::fmt::Debug for AiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiConfig")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field(
                "key",
                &if self.key.is_empty() {
                    "(vazia)"
                } else {
                    "(definida)"
                },
            )
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub from_user: bool,
    pub text: String,
}
/// What the assistant answered: words for the person and edits already checked against the project.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AssistantReply {
    pub text: String,
    pub ops: Vec<EditOp>,
}
/// What the automatic director may do on top of the local edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectorOptions {
    pub titles: bool,
    pub chapters: bool,
    pub tighten: bool,
    pub overlays: bool,
    pub zooms: bool,
    /// Free text: "deixe mais dinâmico, público iniciante".
    pub instructions: String,
}
impl Default for DirectorOptions {
    fn default() -> Self {
        Self {
            titles: true,
            chapters: true,
            tighten: true,
            overlays: true,
            zooms: true,
            instructions: String::new(),
        }
    }
}

/// Blocking client: callers run it on a worker thread.
pub struct Ai {
    _cfg: AiConfig,
}
impl Ai {
    pub fn new(cfg: AiConfig) -> Self {
        Self { _cfg: cfg }
    }
    /// Cheapest call that proves key and model work.
    pub fn test(&self) -> Result<String> {
        todo!()
    }
    pub fn models(&self) -> Result<Vec<String>> {
        todo!()
    }
    /// Reads the transcript and the local edit and returns improvements (cuts of rambling, opening title,
    /// chapters, lower thirds, callouts, zooms, metadata). Every op applies cleanly to `project` in order.
    pub fn direct(
        &self,
        _p: &Project,
        _r: &AutoEditReport,
        _o: &DirectorOptions,
        _c: &AtomicBool,
    ) -> Result<Vec<EditOp>> {
        todo!()
    }
    /// Conversational editing. `playhead` gives a meaning to "aqui".
    pub fn chat(
        &self,
        _p: &Project,
        _history: &[ChatMessage],
        _playhead: i64,
        _c: &AtomicBool,
    ) -> Result<AssistantReply> {
        todo!()
    }
    pub fn metadata(&self, _p: &Project, _c: &AtomicBool) -> Result<Metadata> {
        todo!()
    }
    /// Keeps the number of cues and their times.
    pub fn translate(&self, _cues: &[TextCue], _to: &str, _c: &AtomicBool) -> Result<Vec<TextCue>> {
        todo!()
    }
    /// Fixes names, punctuation and spelling, word by word, without changing times.
    pub fn polish_transcript(&self, _t: &Transcript, _glossary: &str, _c: &AtomicBool) -> Result<Transcript> {
        todo!()
    }
    /// A motion graphic from a description.
    pub fn motion(&self, _prompt: &str, _aspect: f32, _c: &AtomicBool) -> Result<MotionScene> {
        todo!()
    }
    /// Cloud transcription with word times (OpenAI and Groq). `samples`: 16 kHz mono.
    pub fn transcribe(&self, _samples: &[f32], _lang: Option<&str>, _c: &AtomicBool) -> Result<Transcript> {
        todo!()
    }
}
