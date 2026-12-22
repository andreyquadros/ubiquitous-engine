//! Which proxy to use. `HTTPS_PROXY` and friends come first, then what the person configured in the system
//! settings: a desktop app is not started from a shell, so on a company network the variables are usually
//! missing. Automatic configuration scripts (PAC) are not evaluated.

use std::net::IpAddr;
use ureq::Proxy;

/// The proxy for `host`, or `None` to connect directly.
pub(crate) fn for_host(host: &str) -> Option<Proxy> {
    // A model server on this machine or on the local network is never behind the company's proxy.
    if is_local(host) {
        return None;
    }
    if let Some(p) = Proxy::try_from_env() {
        return Some(p);
    }
    let (address, bypass) = system()?;
    if bypass.iter().any(|b| bypassed(b, host)) {
        return None;
    }
    Proxy::new(&address).ok()
}

/// This machine or a private network, where plain HTTP is acceptable.
pub(crate) fn is_local(host: &str) -> bool {
    let h = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    match h.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => a.is_loopback() || a.is_private() || a.is_link_local(),
        Ok(IpAddr::V6(a)) => match a.to_ipv4_mapped() {
            Some(a) => a.is_loopback() || a.is_private() || a.is_link_local(),
            None => {
                a.is_loopback()
                    || (a.segments()[0] & 0xfe00) == 0xfc00
                    || (a.segments()[0] & 0xffc0) == 0xfe80
            }
        },
        Err(_) => h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local"),
    }
}

/// `*.corp.com`, `.corp.com`, `corp.com` and `10.*`, as written in the settings of both systems.
fn bypassed(pattern: &str, host: &str) -> bool {
    let (p, h) = (pattern.trim().to_ascii_lowercase(), host.to_ascii_lowercase());
    if p.is_empty() {
        return false;
    }
    if p == "<local>" {
        return !h.contains('.');
    }
    if let Some(suffix) = p.strip_prefix('*') {
        return h.ends_with(suffix);
    }
    if let Some(prefix) = p.strip_suffix('*') {
        return h.starts_with(prefix);
    }
    h == p.trim_start_matches('.') || h.ends_with(&format!(".{}", p.trim_start_matches('.')))
}

/// Windows stores either `host:port` for everything or `http=a:1;https=b:2;socks=c:3`.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_windows_server(s: &str) -> Option<String> {
    let with_scheme = |a: &str, scheme: &str| {
        let a = a.trim();
        (!a.is_empty()).then(|| {
            if a.contains("://") {
                a.to_string()
            } else {
                format!("{scheme}://{a}")
            }
        })
    };
    if !s.contains('=') {
        return with_scheme(s, "http");
    }
    let find = |key: &str| {
        s.split(';')
            .filter_map(|e| e.split_once('='))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    };
    find("https")
        .and_then(|v| with_scheme(v, "http"))
        .or_else(|| find("socks").and_then(|v| with_scheme(v, "socks5")))
}

#[cfg(windows)]
fn system() -> Option<(String, Vec<String>)> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    let key = winreg::RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(
            r"Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            KEY_READ,
        )
        .ok()?;
    if key.get_value::<u32, _>("ProxyEnable").ok()? != 1 {
        return None;
    }
    let server = parse_windows_server(&key.get_value::<String, _>("ProxyServer").ok()?)?;
    let bypass = key.get_value::<String, _>("ProxyOverride").unwrap_or_default();
    Some((server, bypass.split(';').map(str::to_string).collect()))
}

#[cfg(target_os = "macos")]
fn system() -> Option<(String, Vec<String>)> {
    use system_configuration::core_foundation::{
        array::CFArray,
        base::{CFType, TCFType},
        dictionary::CFDictionary,
        number::CFNumber,
        string::CFString,
    };
    use system_configuration::dynamic_store::SCDynamicStoreBuilder;

    let d: CFDictionary<CFString, CFType> = SCDynamicStoreBuilder::new("takeo").build()?.get_proxies()?;
    let number = |k: &str| {
        d.find(CFString::new(k))
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|n| n.to_i32())
    };
    let string = |k: &str| {
        d.find(CFString::new(k))
            .and_then(|v| v.downcast::<CFString>())
            .map(|s| s.to_string())
    };
    let address = [("HTTPS", "http"), ("SOCKS", "socks5")]
        .iter()
        .find_map(|(k, scheme)| {
            if number(&format!("{k}Enable")) != Some(1) {
                return None;
            }
            let host = string(&format!("{k}Proxy")).filter(|h| !h.is_empty())?;
            Some(match number(&format!("{k}Port")) {
                Some(port) => format!("{scheme}://{host}:{port}"),
                None => format!("{scheme}://{host}"),
            })
        })?;
    let bypass = d
        .find(CFString::new("ExceptionsList"))
        .and_then(|v| v.downcast::<CFArray>())
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    // SAFETY: the array belongs to `d`, which outlives this call, and its items are CF objects;
                    // the get rule retains the item before it is inspected.
                    let v = unsafe { CFType::wrap_under_get_rule(*p) };
                    v.downcast::<CFString>().map(|s| s.to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    Some((address, bypass))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system() -> Option<(String, Vec<String>)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_private_addresses_are_local() {
        for h in [
            "localhost",
            "127.0.0.1",
            "[::1]",
            "192.168.0.10",
            "10.1.2.3",
            "172.20.0.1",
            "NAS.local",
            "[fd00::1]",
        ] {
            assert!(is_local(h), "{h}");
        }
        for h in [
            "api.openai.com",
            "8.8.8.8",
            "172.32.0.1",
            "localhost.evil.com",
            "192.168.0.1.evil.com",
            "[2001:db8::1]",
            "",
        ] {
            assert!(!is_local(h), "{h}");
        }
    }
    #[test]
    fn windows_proxy_strings() {
        assert_eq!(
            parse_windows_server("proxy:8080").as_deref(),
            Some("http://proxy:8080")
        );
        assert_eq!(
            parse_windows_server("http=a:1;https=b:2").as_deref(),
            Some("http://b:2")
        );
        assert_eq!(parse_windows_server("socks=c:3").as_deref(), Some("socks5://c:3"));
        assert_eq!(parse_windows_server("http=a:1"), None);
        assert_eq!(parse_windows_server(""), None);
    }
    #[test]
    fn bypass_lists() {
        assert!(bypassed("*.openai.com", "api.openai.com"));
        assert!(bypassed("openai.com", "api.openai.com"));
        assert!(!bypassed("openai.com", "notopenai.com"));
        assert!(bypassed("<local>", "intranet"));
        assert!(!bypassed("<local>", "api.groq.com"));
        assert!(!bypassed("", "api.groq.com"));
    }
}
