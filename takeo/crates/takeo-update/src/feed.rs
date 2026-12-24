//! The list of the newest files, as `packaging/publish.mjs` writes it.

use crate::{Error, Result, Version, SYSTEM};
use serde::Deserialize;
use std::collections::HashMap;

/// Goes up when a program that only knows the present form could no longer update itself with the list.
const SCHEMA: u32 = 1;
/// The program with everything in it has less than a tenth of this.
const MOST: u64 = 1 << 30;

/// A version that this computer can have.
#[derive(Debug, Clone)]
pub struct Offer {
    pub version: Version,
    pub notes: Notes,
    pub file: File,
}
/// What changed, in the two languages of the interface. Lines, some of them starting with `- `.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub pt: String,
    pub en: String,
}
#[derive(Debug, Clone, Deserialize)]
pub struct File {
    pub bytes: u64,
    pub sha256: String,
    /// The text of a minisign signature.
    pub signature: String,
}

/// The part that never changes, whatever comes next.
#[derive(Deserialize)]
struct Head {
    schema: u32,
    product: String,
}
#[derive(Deserialize)]
struct List {
    version: Version,
    #[serde(default)]
    notes: Notes,
    /// The other systems are not our business, not even their form.
    files: HashMap<String, serde_json::Value>,
}

pub(crate) fn read(text: &str) -> Result<Offer> {
    let head: Head = serde_json::from_str(text).map_err(|_| Error::List)?;
    if head.product != "takeo" {
        return Err(Error::List);
    }
    if head.schema > SCHEMA {
        return Err(Error::TooOld);
    }
    let mut list: List = serde_json::from_str(text).map_err(|_| Error::List)?;
    let file: File = list
        .files
        .remove(SYSTEM)
        .and_then(|f| serde_json::from_value(f).ok())
        .filter(|f: &File| f.bytes <= MOST)
        .ok_or(Error::List)?;
    Ok(Offer {
        version: list.version,
        notes: list.notes,
        file,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn list() -> Value {
        json!({
            "schema": 1,
            "product": "takeo",
            "version": "0.1.45",
            "commit": "47446ca",
            "date": "2026-12-24",
            "notes": { "pt": "- Atualização automática", "en": "- Automatic updates" },
            "files": {
                "macos-arm64": { "bytes": 10, "sha256": "ab", "signature": "mac" },
                "windows-x64": { "bytes": 10, "sha256": "ab", "signature": "windows" },
            },
        })
    }
    fn with(change: impl Fn(&mut Value)) -> Result<Offer> {
        let mut l = list();
        change(&mut l);
        read(&l.to_string())
    }

    #[test]
    fn the_file_of_this_system_is_offered() {
        let o = with(|_| {}).unwrap();
        assert_eq!(o.version.to_string(), "0.1.45");
        assert_eq!(o.notes.pt, "- Atualização automática");
        let mine = if cfg!(windows) { "windows" } else { "mac" };
        assert_eq!((o.file.bytes, &*o.file.signature), (10, mine));
        // What this version does not know and what is not needed changes nothing.
        let o = with(|l| {
            l["minimum"] = json!({ "macos": "27" });
            l["files"]["linux-riscv"] = json!([1, 2]);
            l["files"][SYSTEM]["delta"] = json!("x");
            l.as_object_mut().unwrap().remove("notes");
        });
        assert_eq!(o.unwrap().notes, Notes::default());
    }

    #[test]
    fn a_list_of_the_future_says_so() {
        // Even when everything else has another shape.
        let r = read(r#"{"schema": 2, "product": "takeo", "version": {"major": 1}}"#);
        assert!(matches!(r, Err(Error::TooOld)), "{r:?}");
    }

    #[test]
    fn other_lists_are_refused() {
        for text in [
            "",
            "null",
            "[]",
            "<html>",
            "{}",
            r#"{"schema": 1}"#,
            r#"{"schema": -1, "product": "takeo"}"#,
        ] {
            assert!(matches!(read(text), Err(Error::List)), "{text}");
        }
        let changes: [(&str, Value); 8] = [
            ("product", json!("ubiqx-shield")),
            ("version", json!("0.1.45/../../x")),
            ("version", json!("0.1.045")),
            ("version", json!(45)),
            ("files", json!({})),
            (
                "files",
                json!({ SYSTEM: { "bytes": MOST + 1, "sha256": "ab", "signature": "x" } }),
            ),
            (
                "files",
                json!({ SYSTEM: { "bytes": -1, "sha256": "ab", "signature": "x" } }),
            ),
            ("files", json!({ SYSTEM: { "bytes": 10, "sha256": "ab" } })),
        ];
        for (key, value) in changes {
            let r = with(|l| l[key] = value.clone());
            assert!(matches!(r, Err(Error::List)), "{key} {value}: {r:?}");
        }
    }

    #[test]
    fn versions_are_compared_by_number() {
        let v = |s: &str| s.parse::<Version>();
        let mut all = ["0.1.9", "0.1.10", "0.2.0", "1.0.0", "0.1.2"].map(|s| v(s).unwrap());
        all.sort();
        assert_eq!(
            all.map(|v| v.to_string()),
            ["0.1.2", "0.1.9", "0.1.10", "0.2.0", "1.0.0"]
        );
        for bad in [
            "",
            "1",
            "0.1",
            "0.1.2.3",
            "0.1.+2",
            "0.1.02",
            "0.1.-2",
            "0.1.2-beta",
            " 0.1.2",
            "0.1.4294967296",
            "v0.1.2",
        ] {
            assert!(v(bad).is_err(), "{bad}");
        }
    }
}
