//! API keys live in the OS store (macOS Keychain, Windows Credential Manager, Secret Service on Linux dev).
//!
//! In the Keychain an entry belongs to the program that saved it, and only that one reads it in silence. Without an
//! identity of Apple each version of Takeo is another program, so the entries have to change hands: see [`Own`].
use keyring::{Entry, Error};
use std::collections::BTreeMap;
use takeo_ai::Provider;
const SERVICE: &str = "app.ubiqx.takeo";
const MAC: bool = cfg!(target_os = "macos");

/// Of the entry in the store. It must never change: the key would seem to be gone.
fn name(p: Provider) -> &'static str {
    match p {
        Provider::Anthropic => "anthropic",
        Provider::OpenAi => "openai",
        Provider::Gemini => "gemini",
        Provider::Groq => "groq",
        Provider::Compatible => "compatible",
    }
}
const ALL: [Provider; 5] = [
    Provider::Anthropic,
    Provider::OpenAi,
    Provider::Gemini,
    Provider::Groq,
    Provider::Compatible,
];

/// An empty key removes the entry.
pub fn save(p: Provider, key: &str) -> Result<(), String> {
    write(name(p), key).map_err(|e| e.to_string())
}
/// In the Mac it may show a request for the password of the person.
pub fn load(p: Provider) -> Result<Option<String>, String> {
    if let Some(Ok(k)) = quietly(|| read(name(p))) {
        return Ok(k);
    }
    let key = read(name(p)).map_err(|e| e.to_string())?;
    // It belongs to a version from before the entries changed hands. The person has just agreed, and once is enough.
    if let (true, Some(k)) = (MAC, &key) {
        if let Err(e) = write(name(p), k) {
            tracing::warn!("key not kept again: {e}");
        }
    }
    Ok(key)
}

fn read(name: &str) -> keyring::Result<Option<String>> {
    match Entry::new(SERVICE, name)?.get_password() {
        Ok(k) => Ok(Some(k)),
        Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    }
}
fn write(name: &str, key: &str) -> keyring::Result<()> {
    let e = Entry::new(SERVICE, name)?;
    // Written over, it would still belong to who saved it first.
    if MAC || key.is_empty() {
        match e.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => {}
            Err(e) => return Err(e),
        }
    }
    match key.is_empty() {
        true => Ok(()),
        false => e.set_password(key),
    }
}

/// `None` where the system never asks the person anything. On the Mac what it would ask for fails instead.
fn quietly<T>(work: impl FnOnce() -> T) -> Option<T> {
    #[cfg(target_os = "macos")]
    {
        use security_framework::os::macos::keychain::SecKeychain;
        // It is of the whole program, and the end of one would let the other ask.
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _quiet = SecKeychain::disable_user_interaction().ok()?;
        Some(work())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = work;
        None
    }
}

/// The entries that belong to this build, for the one that takes its place. As JSON, each key by its name.
pub struct Own;
impl takeo_update::Keeper for Own {
    fn read(&self) -> Vec<u8> {
        let all = || {
            let one = |p| Some((name(p), read(name(p)).ok()??));
            ALL.into_iter().filter_map(one).collect::<BTreeMap<_, _>>()
        };
        match quietly(all) {
            Some(keys) if !keys.is_empty() => serde_json::to_vec(&keys).unwrap_or_default(),
            _ => vec![],
        }
    }
    fn keep(&self, own: &[u8]) -> bool {
        let Ok(keys) = serde_json::from_slice::<BTreeMap<String, String>>(own) else {
            return false;
        };
        let one = |(name, key): (&String, &String)| {
            write(name, key).is_ok() && read(name).is_ok_and(|k| k.as_ref() == Some(key))
        };
        // All of them, also when one fails.
        quietly(|| keys.iter().filter(|k| one(*k)).count() == keys.len()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_store_is_an_error_not_a_panic() {
        println!("{:?}", super::load(takeo_ai::Provider::OpenAi));
    }
}
