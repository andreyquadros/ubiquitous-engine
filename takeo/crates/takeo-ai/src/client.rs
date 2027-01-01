//! One question, one answer, whoever the provider is. Anthropic speaks its Messages API; the others speak
//! OpenAI's Chat Completions.

use crate::http::{Fail, Http, Request, Response, ServerError};
use crate::json::{find_object, text};
use crate::provider::{self, Protocol};
use crate::{AiConfig, AiError, Provider, Result};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// How hard the model should think, where the provider lets us say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effort {
    Low,
    Medium,
}
#[derive(Debug, Clone)]
pub(crate) struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}
#[derive(Debug, Clone)]
pub(crate) enum Turn {
    User(String),
    Assistant(String),
    /// An answer of this conversation, sent back exactly as it came: it carries signatures the server checks.
    Echo(Value),
    Results(Vec<ToolResult>),
}
#[derive(Debug, Clone)]
pub(crate) struct ToolResult {
    pub id: String,
    pub text: String,
    pub failed: bool,
}
pub(crate) struct Ask<'a> {
    pub system: &'a str,
    pub turns: &'a [Turn],
    pub tools: &'a [Tool],
    /// With tools: `false` asks for a final answer in words.
    pub may_call: bool,
    /// Name and JSON schema of the answer.
    pub schema: Option<(&'a str, &'a Value)>,
    pub effort: Effort,
    pub max_tokens: u32,
}
impl<'a> Ask<'a> {
    pub fn json(system: &'a str, turns: &'a [Turn], name: &'a str, schema: &'a Value) -> Self {
        Self {
            system,
            turns,
            tools: &[],
            may_call: false,
            schema: Some((name, schema)),
            effort: Effort::Low,
            max_tokens: 32_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Stop {
    End,
    Tools,
    /// Out of tokens: whatever came is incomplete even when it parses.
    Length,
    Refused,
    /// The server could not make the answer fit the schema.
    Schema,
}
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Call {
    pub id: String,
    pub name: String,
    /// `Err` holds what came instead of a JSON object.
    pub input: Result<Value, String>,
}
#[derive(Debug, Clone)]
pub(crate) struct Answer {
    pub stop: Stop,
    pub text: String,
    pub calls: Vec<Call>,
    pub echo: Value,
    pub model: String,
}

/// Requests go from everything we would like to the bare minimum: not every model or server knows structured
/// output, and a server that does not says so with a 400.
const FULL: u8 = 0;
const PLAIN: u8 = 1;
const JSON_MODE: u8 = 2;
const PROMPT_ONLY: u8 = 3;

pub(crate) struct Client {
    pub provider: Provider,
    pub model: String,
    key: String,
    base: String,
    pub http: Http,
    level: AtomicU8,
}
impl Client {
    pub fn new(cfg: &AiConfig, base: Option<&str>) -> Result<Self> {
        let key = cfg.key.trim();
        if key.is_empty() && cfg.provider != Provider::Compatible {
            return Err(AiError::NoKey);
        }
        // Anything else cannot travel in a header, and the error of the HTTP library would quote it.
        if !key.chars().all(|c| c.is_ascii_graphic()) {
            return Err(AiError::BadKey);
        }
        let base = match (base, provider::base_url(cfg.provider)) {
            (Some(b), _) => b.to_string(),
            (None, Some(b)) => b.to_string(),
            (None, None) => provider::check_base_url(&cfg.base_url)?,
        };
        let host = base
            .parse::<ureq::http::Uri>()
            .ok()
            .and_then(|u| u.host().map(str::to_string))
            .unwrap_or_default();
        let model = match cfg.model.trim() {
            "" => provider::default_model(cfg.provider),
            m => m,
        };
        Ok(Self {
            provider: cfg.provider,
            model: model.to_string(),
            key: key.to_string(),
            base,
            http: Http::new(&host, key),
            level: AtomicU8::new(FULL),
        })
    }
    fn anthropic(&self) -> bool {
        provider::protocol(self.provider) == Protocol::Anthropic
    }

    pub fn request(&self, path: &str, body: Option<(String, Vec<u8>)>) -> Request {
        let mut headers = vec![("accept", "application/json".to_string())];
        if self.anthropic() {
            headers.push(("x-api-key", self.key.clone()));
            headers.push(("anthropic-version", "2026-10-21".into()));
        } else if !self.key.is_empty() {
            headers.push(("authorization", format!("Bearer {}", self.key)));
        }
        Request {
            url: format!("{}{path}", self.base),
            headers,
            body: body.map(|(k, b)| (k, Arc::new(b))),
            // Anthropic streams and sends pings; the others stay silent until the whole answer is ready, and a
            // model on the person's own machine can take many minutes.
            patience: Duration::from_secs(if self.anthropic() { 180 } else { 900 }),
        }
    }

    pub fn ask(&self, ask: &Ask, cancel: &AtomicBool) -> Result<Answer> {
        if self.model.is_empty() {
            return Err(AiError::BadAnswer("escolha um modelo nas configurações".into()));
        }
        let mut level = self.level.load(Ordering::Relaxed);
        loop {
            let body = self.body(ask, level);
            let mut req = self.request(
                if self.anthropic() {
                    "/messages"
                } else {
                    "/chat/completions"
                },
                Some(("application/json".into(), body.to_string().into_bytes())),
            );
            if body.get("fallbacks").is_some() {
                req.headers
                    .push(("anthropic-beta", "server-side-fallback-2026-07-01".into()));
            }
            let read = |r: &Response| {
                if self.anthropic() {
                    self.read_anthropic(&r.body)
                } else {
                    self.read_chat(&r.body)
                }
            };
            match self.http.run(&req, cancel, read) {
                Ok(a) => {
                    self.level.store(level, Ordering::Relaxed);
                    return Ok(a);
                }
                Err(f) if matches!(f.status, 400 | 422) && f.error != AiError::BadKey => {
                    // The next request that would actually be different.
                    match (level + 1..=PROMPT_ONLY).find(|l| self.body(ask, *l) != body) {
                        Some(next) => level = next,
                        None => return Err(f.error),
                    }
                    tracing::debug!(level, "AI request refused as invalid; trying a simpler one");
                }
                Err(f) => return Err(f.error),
            }
        }
    }

    /// A question whose answer is a JSON object. An unusable answer is asked for once more.
    pub fn ask_json(&self, ask: &Ask, cancel: &AtomicBool) -> Result<(Value, Answer)> {
        let mut why = String::new();
        for _ in 0..2 {
            let a = self.ask(ask, cancel)?;
            match a.stop {
                Stop::Refused => return Err(AiError::Refused),
                // A truncated answer can still be valid JSON with half of the items missing.
                Stop::Length => why = "a resposta foi cortada no limite de tamanho".into(),
                Stop::Schema => why = "a resposta não seguiu o formato pedido".into(),
                Stop::End | Stop::Tools => match find_object(&a.text) {
                    Some(v) => return Ok((v, a)),
                    None => why = "a resposta não contém JSON válido".into(),
                },
            }
            tracing::debug!(why, "unusable AI answer");
        }
        Err(AiError::BadAnswer(why))
    }

    fn body(&self, ask: &Ask, level: u8) -> Value {
        let mut system = ask.system.to_string();
        if let (Some((_, schema)), true) = (ask.schema, level >= JSON_MODE) {
            system.push_str(
                "\n\nAnswer with one JSON object and nothing else. It must be valid against this JSON schema:\n",
            );
            system.push_str(&schema.to_string());
        }
        if self.anthropic() {
            self.anthropic_body(ask, level, &system)
        } else {
            self.chat_body(ask, level, &system)
        }
    }

    // ------------------------------------------------------------------------------ Anthropic Messages

    fn anthropic_body(&self, ask: &Ask, level: u8, system: &str) -> Value {
        let messages: Vec<Value> = ask
            .turns
            .iter()
            .map(|t| match t {
                Turn::User(s) => json!({"role": "user", "content": s}),
                Turn::Assistant(s) => json!({"role": "assistant", "content": s}),
                Turn::Echo(v) => v.clone(),
                Turn::Results(r) => json!({"role": "user", "content": r.iter().map(|r| json!({
                    "type": "tool_result", "tool_use_id": r.id, "content": r.text, "is_error": r.failed,
                })).collect::<Vec<_>>()}),
            })
            .collect();
        let mut b = json!({
            "model": self.model,
            "max_tokens": ask.max_tokens,
            "stream": true,
            "system": system,
            "messages": messages,
        });
        let mut output = json!({});
        if level < PLAIN {
            if provider::takes_effort(&self.model) {
                output["effort"] = match ask.effort {
                    Effort::Low => "low",
                    Effort::Medium => "medium",
                }
                .into();
            }
            if provider::takes_fallbacks(&self.model) {
                b["fallbacks"] = "default".into();
            }
        }
        if let (Some((_, schema)), true) = (ask.schema, level < JSON_MODE) {
            output["format"] = json!({"type": "json_schema", "schema": schema});
        }
        if output.as_object().is_some_and(|o| !o.is_empty()) {
            b["output_config"] = output;
        }
        if !ask.tools.is_empty() {
            b["tools"] = ask
                .tools
                .iter()
                .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}))
                .collect();
            b["tool_choice"] = json!({"type": if ask.may_call { "auto" } else { "none" }});
            // Each round of the loop repeats everything before it.
            b["cache_control"] = json!({"type": "ephemeral"});
        }
        b
    }

    fn read_anthropic(&self, body: &[u8]) -> Result<Answer, Fail> {
        let message = if body.trim_ascii_start().starts_with(b"{") {
            // A gateway that ignores `stream`.
            serde_json::from_slice(body).map_err(|e| self.garbage(&e.to_string()))?
        } else {
            self.join_stream(&String::from_utf8_lossy(body))?
        };
        let blocks = message
            .get("content")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let kind = |b: &Value| text(b, "type").to_string();
        // When the first model declines midway another one continues: what the first thought and the tools it
        // was about to call no longer count, and the server refuses them if they are sent back.
        let switch = blocks.iter().rposition(|b| kind(b) == "fallback");
        let content: Vec<Value> = blocks
            .into_iter()
            .enumerate()
            .filter(|(i, b)| switch.is_none_or(|s| *i >= s) || kind(b) == "text")
            .map(|(_, b)| b)
            .collect();
        let after = content
            .iter()
            .rposition(|b| kind(b) == "fallback")
            .map_or(0, |i| i + 1);
        let current = content.get(after..).unwrap_or_default();
        let calls: Vec<Call> = current
            .iter()
            .filter(|b| kind(b) == "tool_use")
            .map(|b| Call {
                id: text(b, "id").into(),
                name: text(b, "name").into(),
                input: match b.get("input") {
                    Some(v @ Value::Object(_)) => match v.get(BROKEN).and_then(Value::as_str) {
                        Some(raw) => Err(raw.to_string()),
                        None => Ok(v.clone()),
                    },
                    other => Err(other.map(Value::to_string).unwrap_or_default()),
                },
            })
            .collect();
        let stop = match text(&message, "stop_reason") {
            "end_turn" | "stop_sequence" => Stop::End,
            "tool_use" => Stop::Tools,
            "max_tokens" | "model_context_window_exceeded" => Stop::Length,
            "refusal" => Stop::Refused,
            "schema_enforcement_failed" => Stop::Schema,
            other => return Err(self.garbage(&format!("fim desconhecido: {other}"))),
        };
        let texts: Vec<&str> = current
            .iter()
            .filter(|b| kind(b) == "text")
            .map(|b| text(b, "text"))
            .collect();
        Ok(Answer {
            stop,
            text: texts.join("\n").trim().to_string(),
            calls,
            echo: json!({"role": "assistant", "content": content}),
            model: text(&message, "model").to_string(),
        })
    }

    /// Rebuilds the message from its server-sent events.
    fn join_stream(&self, stream: &str) -> Result<Value, Fail> {
        let mut message = json!({});
        let mut blocks: Vec<Value> = vec![];
        let mut inputs: Vec<String> = vec![];
        let mut done = false;
        for line in stream.lines() {
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let e: Value =
                serde_json::from_str(data.trim_start()).map_err(|e| self.garbage(&e.to_string()))?;
            let index = e.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            match text(&e, "type") {
                "message_start" => message = self.object(e.get("message"))?,
                "content_block_start" => {
                    if index != blocks.len() {
                        return Err(self.garbage("blocos fora de ordem"));
                    }
                    blocks.push(self.object(e.get("content_block"))?);
                    inputs.push(String::new());
                }
                "content_block_delta" => {
                    let (Some(block), Some(input), Some(delta)) =
                        (blocks.get_mut(index), inputs.get_mut(index), e.get("delta"))
                    else {
                        return Err(self.garbage("trecho sem bloco"));
                    };
                    match text(delta, "type") {
                        "input_json_delta" => input.push_str(text(delta, "partial_json")),
                        "text_delta" => append(block, "text", text(delta, "text")),
                        "thinking_delta" => append(block, "thinking", text(delta, "thinking")),
                        "signature_delta" => append(block, "signature", text(delta, "signature")),
                        _ => {}
                    }
                }
                "message_delta" => {
                    if let Some(d) = e.get("delta").and_then(Value::as_object) {
                        for (k, v) in d {
                            message[k.as_str()] = v.clone();
                        }
                    }
                }
                "message_stop" => done = true,
                "error" => {
                    let s = ServerError::from_value(&e);
                    let busy = s.codes.iter().any(|c| {
                        matches!(
                            c.as_str(),
                            "overloaded_error" | "api_error" | "rate_limit_error" | "timeout_error"
                        )
                    });
                    let error = AiError::BadAnswer(format!(
                        "o serviço interrompeu a resposta: {}",
                        self.http.redact(&s.message)
                    ));
                    return Err(Fail {
                        retry: busy,
                        ..Fail::fatal(error)
                    });
                }
                _ => {}
            }
        }
        if !done {
            return Err(Fail::transient(AiError::Network(
                "a resposta foi interrompida".into(),
            )));
        }
        for (b, input) in blocks.iter_mut().zip(inputs) {
            if text(b, "type") == "tool_use" && !input.is_empty() {
                b["input"] = match serde_json::from_str::<Value>(&input) {
                    Ok(v @ Value::Object(_)) => v,
                    _ => json!({ BROKEN: input }),
                };
            }
        }
        message["content"] = blocks.into();
        Ok(message)
    }

    // --------------------------------------------------------------------------- OpenAI Chat Completions

    fn chat_body(&self, ask: &Ask, level: u8, system: &str) -> Value {
        let mut messages = vec![json!({"role": "system", "content": system})];
        for t in ask.turns {
            match t {
                Turn::User(s) => messages.push(json!({"role": "user", "content": s})),
                Turn::Assistant(s) => messages.push(json!({"role": "assistant", "content": s})),
                Turn::Echo(v) => messages.push(v.clone()),
                Turn::Results(r) => messages.extend(
                    r.iter()
                        .map(|r| json!({"role": "tool", "tool_call_id": r.id, "content": r.text})),
                ),
            }
        }
        // No token limit: names and maximums differ per model, and Groq counts the limit against the quota.
        let mut b = json!({"model": self.model, "stream": false, "messages": messages});
        if let Some((name, schema)) = ask.schema {
            match level {
                FULL | PLAIN => {
                    b["response_format"] = json!({
                        "type": "json_schema",
                        "json_schema": {"name": name, "strict": level == FULL, "schema": schema},
                    })
                }
                JSON_MODE => b["response_format"] = json!({"type": "json_object"}),
                _ => {}
            }
        }
        if !ask.tools.is_empty() {
            b["tools"] = ask
                .tools
                .iter()
                .map(|t| {
                    json!({"type": "function", "function": {
                        "name": t.name, "description": t.description, "parameters": t.schema,
                    }})
                })
                .collect();
            b["tool_choice"] = if ask.may_call { "auto" } else { "none" }.into();
        }
        b
    }

    fn read_chat(&self, body: &[u8]) -> Result<Answer, Fail> {
        let v: Value = serde_json::from_slice(body).map_err(|e| self.garbage(&e.to_string()))?;
        let Some(choice) = v.get("choices").and_then(|c| c.get(0)) else {
            // Some gateways answer 200 with an error inside.
            let e = ServerError::from_value(&v);
            return Err(self.garbage(&self.http.redact(&e.message)));
        };
        let empty = json!({});
        let m = choice.get("message").unwrap_or(&empty);
        let content = match m.get("content") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(parts)) => parts.iter().map(|p| text(p, "text")).collect(),
            _ => String::new(),
        };
        let mut raw_calls = m
            .get("tool_calls")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut calls = vec![];
        for (i, c) in raw_calls.iter_mut().enumerate() {
            *c = self.object(Some(c))?;
            if text(c, "id").is_empty() {
                c["id"] = format!("call_{i}").into();
            }
            let f = c.get("function").cloned().unwrap_or_default();
            calls.push(Call {
                id: text(c, "id").into(),
                name: text(&f, "name").into(),
                input: match f.get("arguments") {
                    Some(Value::String(s)) if s.trim().is_empty() => Ok(json!({})),
                    Some(Value::String(s)) => serde_json::from_str::<Value>(s)
                        .ok()
                        .filter(Value::is_object)
                        .ok_or_else(|| s.clone()),
                    Some(o @ Value::Object(_)) => Ok(o.clone()),
                    None | Some(Value::Null) => Ok(json!({})),
                    Some(o) => Err(o.to_string()),
                },
            });
        }
        let stop = match choice.get("finish_reason").and_then(Value::as_str) {
            _ if !text(m, "refusal").is_empty() => Stop::Refused,
            Some("content_filter") => Stop::Refused,
            Some("length") => Stop::Length,
            _ if !calls.is_empty() => Stop::Tools,
            _ => Stop::End,
        };
        // Only the fields every server takes back; the calls stay whole because Gemini signs them.
        let mut echo = json!({"role": "assistant", "content": content});
        if !raw_calls.is_empty() {
            echo["tool_calls"] = raw_calls.into();
        }
        Ok(Answer {
            stop,
            text: without_thoughts(&content).trim().to_string(),
            calls,
            echo,
            model: text(&v, "model").to_string(),
        })
    }

    /// Writing a field into anything else would panic.
    fn object(&self, v: Option<&Value>) -> Result<Value, Fail> {
        v.filter(|v| v.is_object())
            .cloned()
            .ok_or_else(|| self.garbage("formato inesperado"))
    }
    fn garbage(&self, why: &str) -> Fail {
        Fail::fatal(AiError::BadAnswer(self.http.redact(why)))
    }
}

/// Marks a tool input that is not JSON; it goes back to the model as an error, never to a tool.
const BROKEN: &str = "INVALID_JSON";

fn append(block: &mut Value, key: &str, more: &str) {
    let s = format!("{}{more}", text(block, key));
    if let Some(o) = block.as_object_mut() {
        o.insert(key.into(), s.into());
    }
}

/// Open models served locally write their reasoning in the answer.
fn without_thoughts(s: &str) -> &str {
    match s.trim_start().strip_prefix("<think>") {
        Some(rest) => rest.split_once("</think>").map_or("", |x| x.1),
        None => s,
    }
}
