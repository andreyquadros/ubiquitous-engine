//! What differs between providers, in one table.

use crate::{AiError, Provider, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    Anthropic,
    Chat,
}
struct Info {
    label: &'static str,
    protocol: Protocol,
    base: Option<&'static str>,
    key_url: &'static str,
    /// The first is the default. Only suggestions: `Ai::models` asks the provider.
    models: &'static [&'static str],
    /// Model that transcribes with word times.
    speech: Option<&'static str>,
}
fn info(p: Provider) -> &'static Info {
    match p {
        Provider::Anthropic => &Info {
            label: "Claude (Anthropic)",
            protocol: Protocol::Anthropic,
            base: Some("https://api.anthropic.com/v1"),
            key_url: "https://platform.claude.com/settings/keys",
            models: &["claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5"],
            speech: None,
        },
        Provider::OpenAi => &Info {
            label: "OpenAI",
            protocol: Protocol::Chat,
            base: Some("https://api.openai.com/v1"),
            key_url: "https://platform.openai.com/api-keys",
            models: &["gpt-5.2", "gpt-5-mini", "gpt-4.1"],
            // The newer transcription models do not return word times.
            speech: Some("whisper-1"),
        },
        Provider::Gemini => &Info {
            label: "Gemini (Google)",
            protocol: Protocol::Chat,
            base: Some("https://generativelanguage.googleapis.com/v1beta/openai"),
            key_url: "https://aistudio.google.com/apikey",
            // Aliases: Google retires numbered versions within a year.
            models: &["gemini-flash-latest", "gemini-flash-lite-latest"],
            speech: None,
        },
        Provider::Groq => &Info {
            label: "Groq",
            protocol: Protocol::Chat,
            base: Some("https://api.groq.com/openai/v1"),
            key_url: "https://console.groq.com/keys",
            models: &["openai/gpt-oss-120b", "openai/gpt-oss-20b"],
            speech: Some("whisper-large-v3-turbo"),
        },
        Provider::Compatible => &Info {
            label: "Servidor compatível com OpenAI",
            protocol: Protocol::Chat,
            base: None,
            key_url: "",
            models: &[],
            speech: None,
        },
    }
}

/// Every provider, in the order to show them.
pub const PROVIDERS: [Provider; 5] = [
    Provider::Anthropic,
    Provider::OpenAi,
    Provider::Gemini,
    Provider::Groq,
    Provider::Compatible,
];
pub fn label(p: Provider) -> &'static str {
    info(p).label
}
/// Used when `AiConfig::model` is empty. Empty for `Compatible`, where the person has to choose.
pub fn default_model(p: Provider) -> &'static str {
    info(p).models.first().copied().unwrap_or("")
}
pub fn suggested_models(p: Provider) -> &'static [&'static str] {
    info(p).models
}
/// Page where a key is created; empty for `Compatible`.
pub fn key_url(p: Provider) -> &'static str {
    info(p).key_url
}
pub fn supports_transcription(p: Provider) -> bool {
    info(p).speech.is_some()
}
pub(crate) fn speech_model(p: Provider) -> Option<&'static str> {
    info(p).speech
}
pub(crate) fn protocol(p: Provider) -> Protocol {
    info(p).protocol
}
pub(crate) fn base_url(p: Provider) -> Option<&'static str> {
    info(p).base
}

/// Models from before the effort setting answer 400 to it.
pub(crate) fn takes_effort(model: &str) -> bool {
    ![
        "claude-3",
        "haiku-4-5",
        "sonnet-4-5",
        "sonnet-4-0",
        "sonnet-4-2025",
        "opus-4-0",
        "opus-4-1",
        "opus-4-2025",
    ]
    .iter()
    .any(|m| model.contains(m))
}
/// Models with a safety filter that may decline by mistake, where the server can continue with another one.
pub(crate) fn takes_fallbacks(model: &str) -> bool {
    [
        "claude-fable-5-1",
        "claude-fable-5-2",
        "claude-opus-5",
        "claude-opus-5-5",
        "claude-opus-5-6",
        "claude-sonnet-5-5",
        "claude-sonnet-5-6",
    ]
    .contains(&model)
}

/// The address of a compatible server, ready to have a path appended. Plain HTTP would show the key and the
/// transcript to the whole network, so it is only accepted on this machine or on a private one.
pub fn check_base_url(url: &str) -> Result<String> {
    let bad = |why: &str| {
        Err(AiError::BadAnswer(format!(
            "endereço do servidor inválido: {why}"
        )))
    };
    let u = url.trim().trim_end_matches('/');
    let u = u.strip_suffix("/chat/completions").unwrap_or(u);
    if u.is_empty() {
        return bad("está vazio");
    }
    let Ok(uri) = u.parse::<ureq::http::Uri>() else {
        return bad("não é um endereço");
    };
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
        return bad("comece com https://");
    };
    if authority.as_str().contains('@') {
        return bad("não coloque usuário ou senha nele");
    }
    if uri.query().is_some() {
        return bad("retire tudo a partir de \"?\"");
    }
    match scheme {
        "https" => Ok(u.to_string()),
        "http" if crate::proxy::is_local(authority.host()) => Ok(u.to_string()),
        "http" => bad("use https:// (http só vale para este computador ou a rede local)"),
        _ => bad("comece com https://"),
    }
}

/// Who answers at an address (`https://openrouter.ai`): a key belongs to one server and no other may see it.
/// `None` while the address is not usable.
pub fn server(url: &str) -> Option<String> {
    let uri = check_base_url(url).ok()?.parse::<ureq::http::Uri>().ok()?;
    Some(format!("{}://{}", uri.scheme_str()?, uri.authority()?).to_ascii_lowercase())
}

/// Lists of models include many that cannot hold a conversation.
pub(crate) fn is_chat_model(p: Provider, id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    if p == Provider::Compatible {
        return true;
    }
    ![
        "embed",
        "whisper",
        "tts",
        "audio",
        "realtime",
        "image",
        "dall-e",
        "sora",
        "moderation",
        "transcribe",
        "babbage",
        "davinci",
        "guard",
        "imagen",
        "veo",
        "aqa",
        "live",
        "orpheus",
        "instruct-0914",
        "safeguard",
        "robotics",
        "lyria",
    ]
    .iter()
    .any(|w| id.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plain_http_only_at_home() {
        assert_eq!(
            check_base_url(" http://localhost:11434/v1/ ").unwrap(),
            "http://localhost:11434/v1"
        );
        assert_eq!(
            check_base_url("https://openrouter.ai/api/v1/chat/completions").unwrap(),
            "https://openrouter.ai/api/v1"
        );
        assert!(check_base_url("http://192.168.1.5:1234/v1").is_ok());
        for u in [
            "",
            "openrouter.ai/api",
            "http://openrouter.ai/api/v1",
            "http://localhost@evil.com/v1",
            "https://user:pw@host/v1",
            "http://127.0.0.1.evil.com",
            "ftp://localhost/",
            "file:///etc/passwd",
            "https://a b",
        ] {
            assert!(check_base_url(u).is_err(), "{u}");
        }
    }
    #[test]
    fn a_server_is_the_same_whatever_the_path() {
        let s = server("https://OpenRouter.ai/api/v1/").unwrap();
        assert_eq!(s, "https://openrouter.ai");
        assert_eq!(server("https://openrouter.ai").unwrap(), s);
        for other in [
            "https://openrouter.ai.evil.com/api/v1",
            "https://openrouter.ai:8443/api/v1",
            "http://localhost/api/v1",
        ] {
            assert!(server(other).is_some_and(|o| o != s), "{other}");
        }
        assert_eq!(server("openrouter.ai"), None);
    }
    #[test]
    fn every_provider_but_compatible_is_ready_to_use() {
        for p in PROVIDERS {
            assert_eq!(default_model(p).is_empty(), p == Provider::Compatible);
            assert_eq!(key_url(p).starts_with("https://"), p != Provider::Compatible);
        }
        assert!(supports_transcription(Provider::Groq) && !supports_transcription(Provider::Anthropic));
    }
}
