//! Compile-time translations: a message without one of the languages does not compile. Every part of the interface
//! declares its own messages next to where they are used:
//!
//! ```ignore
//! crate::messages! {
//!     Record: "Gravar", "Record";
//!     Files: "{n} arquivos", "{n} files";
//! }
//! ui.label(t(K::Record)); ui.label(tf(K::Files, &[("n", &3)]));
//! ```

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Lang {
    #[serde(rename = "pt-BR")]
    PtBr = 0,
    #[serde(rename = "en")]
    En = 1,
}
static LANG: AtomicU8 = AtomicU8::new(0);

/// Once at startup, or from the settings. It is global: tests that change it race with each other.
pub fn set(l: Lang) {
    LANG.store(l as u8, Relaxed)
}
pub fn lang() -> Lang {
    if LANG.load(Relaxed) == 0 {
        Lang::PtBr
    } else {
        Lang::En
    }
}
pub fn from_system() -> Lang {
    let l = sys_locale::get_locale().unwrap_or_default().to_ascii_lowercase();
    if l.starts_with("pt") {
        Lang::PtBr
    } else {
        Lang::En
    }
}
pub fn fill(text: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    args.iter().fold(text.to_owned(), |s, (name, v)| {
        s.replace(&format!("{{{name}}}"), &v.to_string())
    })
}
/// The names between braces, sorted.
pub fn placeholders(s: &str) -> Vec<&str> {
    let mut v: Vec<_> = s.split('{').skip(1).filter_map(|p| p.split('}').next()).collect();
    v.sort_unstable();
    v
}

/// Declares `K`, `t` and `tf` in the current module, and a test that the placeholders match.
#[macro_export]
macro_rules! messages {
    ($($key:ident: $pt:literal, $en:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub(crate) enum K { $($key),* }
        pub(crate) fn t(k: K) -> &'static str {
            let both = match k { $(K::$key => [$pt, $en]),* };
            both[$crate::i18n::lang() as usize]
        }
        #[allow(dead_code)]
        pub(crate) fn tf(k: K, args: &[(&str, &dyn std::fmt::Display)]) -> String {
            $crate::i18n::fill(t(k), args)
        }
        #[test]
        fn messages_have_the_same_placeholders() {
            $(assert_eq!(
                $crate::i18n::placeholders($pt),
                $crate::i18n::placeholders($en),
                stringify!($key)
            );)*
        }
    };
}
