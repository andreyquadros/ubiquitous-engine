//! The AI side of the editor. The person pastes their own key; nothing is sent anywhere without one, and what
//! is sent is text (transcript and a description of the edit), never the video. The only exception is cloud
//! transcription, which sends the voice track and has to be chosen explicitly.

mod assistant;
mod client;
mod director;
mod http;
mod json;
mod motion;
mod provider;
pub mod proxy;
mod snapshot;
mod speech;
#[cfg(test)]
mod tests;
mod texts;

pub use director::{Apply, Direction};
pub use provider::{
    check_base_url, default_model, key_url, label, server, suggested_models, supports_transcription,
    PROVIDERS,
};

use client::{Ask, Client, Effort, Turn};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use takeo_core::autoedit::AutoEditReport;
use takeo_core::model::{Metadata, Project, TextCue, Transcript};
use takeo_core::motion::MotionScene;
use takeo_core::ops::{self, EditOp};
use takeo_core::telemetry::Telemetry;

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
    /// Motion graphics at the main points.
    pub highlights: bool,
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
            highlights: true,
            zooms: true,
            instructions: String::new(),
        }
    }
}

/// Blocking client: callers run it on a worker thread. Keep one for as long as the settings do not change: it
/// remembers what the server does not support.
pub struct Ai {
    /// The settings may be incomplete while the person types them; the error appears when something is asked.
    client: Result<Client>,
}
impl Ai {
    pub fn new(cfg: AiConfig) -> Self {
        Self {
            client: Client::new(&cfg, None),
        }
    }
    fn client(&self) -> Result<&Client> {
        self.client.as_ref().map_err(Clone::clone)
    }

    /// Cheapest call that proves key and model work. Returns the model that answered.
    pub fn test(&self) -> Result<String> {
        let c = self.client()?;
        let turns = [Turn::User("Reply with the word OK.".into())];
        let ask = Ask {
            system: "You answer with one word.",
            turns: &turns,
            tools: &[],
            may_call: false,
            schema: None,
            effort: Effort::Low,
            max_tokens: 512,
        };
        // Any complete answer will do, even one that was cut short.
        let a = c.ask(&ask, &AtomicBool::new(false))?;
        Ok(if a.model.is_empty() {
            c.model.clone()
        } else {
            a.model
        })
    }

    /// Models of this account that can edit, the newest first when the provider says their age.
    pub fn models(&self) -> Result<Vec<String>> {
        let c = self.client()?;
        let path = match c.provider {
            Provider::Anthropic => "/models?limit=1000",
            _ => "/models",
        };
        let v = c
            .http
            .run(&c.request(path, None), &AtomicBool::new(false), |r| {
                serde_json::from_slice::<serde_json::Value>(&r.body)
                    .map_err(|e| http::Fail::fatal(AiError::BadAnswer(c.http.redact(&e.to_string()))))
            })
            .map_err(|f| f.error)?;
        let Some(list) = v.get("data").and_then(|d| d.as_array()) else {
            return Err(AiError::BadAnswer(
                "a lista de modelos veio em outro formato".into(),
            ));
        };
        let mut models: Vec<(i64, String)> = list
            .iter()
            .filter_map(|m| {
                let id = m.get("id")?.as_str()?;
                let id = id.strip_prefix("models/").unwrap_or(id);
                let age = m.get("created").and_then(|c| c.as_i64()).unwrap_or(0);
                (!id.is_empty() && provider::is_chat_model(c.provider, id))
                    .then(|| (age, json::clean(id, 200)))
            })
            .collect();
        models.sort_by_key(|m| std::cmp::Reverse(m.0));
        Ok(models.into_iter().map(|m| m.1).collect())
    }

    /// Reads the transcript and the local edit and returns improvements (cuts of rambling, opening title,
    /// chapters, lower thirds, callouts, zooms, metadata). Every op applies cleanly to `project` in order,
    /// with `takeo_core::ops::apply_ai`: that is what marks the cuts and speeds as the model's.
    pub fn direct(
        &self,
        p: &Project,
        r: &AutoEditReport,
        o: &DirectorOptions,
        c: &AtomicBool,
    ) -> Result<Vec<EditOp>> {
        Ok(self
            .direct_with(p, r, &HashMap::new(), o, &mut ops::apply_ai, c)?
            .ops)
    }
    /// `direct` with what a project does not hold: the telemetry of each take, by id, which lets the model point
    /// at clicks (only their times and positions are sent). `apply` proves each edit on a copy; it is
    /// `takeo_core::ops::apply_ai` unless a test says otherwise.
    ///
    /// Running it again replaces the zooms, texts and chapters it had made (`Origin::Ai`), rewrites the opening
    /// card unless the person changed it, and does not repeat its cuts, nor cut again what the person brought
    /// back.
    pub fn direct_with(
        &self,
        p: &Project,
        r: &AutoEditReport,
        telemetry: &HashMap<String, Telemetry>,
        o: &DirectorOptions,
        apply: Apply,
        c: &AtomicBool,
    ) -> Result<Direction> {
        director::direct(self.client()?, p, r, telemetry, o, apply, c)
    }

    /// Conversational editing. `history` ends with the person's new message; `playhead` gives a meaning to
    /// "aqui". The ops apply in order, with `takeo_core::ops::apply`: the person asked for them.
    pub fn chat(
        &self,
        p: &Project,
        history: &[ChatMessage],
        playhead: i64,
        c: &AtomicBool,
    ) -> Result<AssistantReply> {
        self.chat_with(p, history, playhead, &mut ops::apply, c)
    }
    /// `chat` with another way of proving the edits, like `direct_with`.
    pub fn chat_with(
        &self,
        p: &Project,
        history: &[ChatMessage],
        playhead: i64,
        apply: Apply,
        c: &AtomicBool,
    ) -> Result<AssistantReply> {
        assistant::chat(self.client()?, p, history, playhead, apply, c)
    }

    pub fn metadata(&self, p: &Project, c: &AtomicBool) -> Result<Metadata> {
        texts::metadata(self.client()?, p, c)
    }
    /// Keeps the number of cues and their times.
    pub fn translate(&self, cues: &[TextCue], to: &str, c: &AtomicBool) -> Result<Vec<TextCue>> {
        texts::translate(self.client()?, cues, to, c)
    }
    /// Fixes names, punctuation and spelling, word by word, without changing times.
    pub fn polish_transcript(&self, t: &Transcript, glossary: &str, c: &AtomicBool) -> Result<Transcript> {
        texts::polish(self.client()?, t, glossary, c)
    }
    /// A motion graphic from a description.
    pub fn motion(&self, prompt: &str, aspect: f32, c: &AtomicBool) -> Result<MotionScene> {
        motion::motion(self.client()?, prompt, aspect, c)
    }
    /// Cloud transcription with word times (OpenAI and Groq). `samples`: 16 kHz mono.
    pub fn transcribe(&self, samples: &[f32], lang: Option<&str>, c: &AtomicBool) -> Result<Transcript> {
        speech::transcribe(self.client()?, samples, lang, c)
    }
}
