//! API keys live in the OS store (macOS Keychain, Windows Credential Manager, Secret Service on Linux dev).
use keyring::{Entry, Error};
const SERVICE: &str = "app.ubiqx.takeo";

pub fn save(provider: &str, key: &str) -> Result<(), String> {
    let e = Entry::new(SERVICE, provider).map_err(|e| e.to_string())?;
    if key.is_empty() {
        return match e.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        };
    }
    e.set_password(key).map_err(|e| e.to_string())
}
pub fn load(provider: &str) -> Result<Option<String>, String> {
    match Entry::new(SERVICE, provider).and_then(|e| e.get_password()) {
        Ok(k) => Ok(Some(k)),
        Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_store_is_an_error_not_a_panic() {
        println!("{:?}", super::load("openai"));
    }
}
