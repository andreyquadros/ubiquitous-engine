//! Small helpers around JSON: schemas in the subset every provider's strict mode accepts, and reading answers.

use serde_json::{json, Map, Value};

/// A closed object with every property required. Optional means an empty string in the descriptions: unions with
/// `null` are limited or refused by some providers.
pub(crate) fn object(fields: &[(&str, Value)]) -> Value {
    let props: Map<String, Value> = fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    let required: Vec<&str> = fields.iter().map(|f| f.0).collect();
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}
pub(crate) fn string(description: &str) -> Value {
    json!({"type": "string", "description": description})
}
pub(crate) fn number(description: &str) -> Value {
    json!({"type": "number", "description": description})
}
pub(crate) fn integer(description: &str) -> Value {
    json!({"type": "integer", "description": description})
}
pub(crate) fn one_of(values: &[&str], description: &str) -> Value {
    json!({"type": "string", "enum": values, "description": description})
}
pub(crate) fn list(items: Value) -> Value {
    json!({"type": "array", "items": items})
}

/// The JSON object of an answer. Servers without a strict mode wrap it in prose or fences, so the outermost
/// braces are taken.
pub(crate) fn find_object(text: &str) -> Option<Value> {
    let (a, b) = (text.find('{')?, text.rfind('}')?);
    let v: Value = serde_json::from_str(text.get(a..=b)?).ok()?;
    v.is_object().then_some(v)
}

/// Text that will be drawn or shown: one line, bounded, without control or direction-override characters.
pub(crate) fn clean(s: &str, max: usize) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !invisible(*c))
        .collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= max {
        return t;
    }
    let cut: String = t.chars().take(max.saturating_sub(1)).collect();
    let cut = cut
        .rsplit_once(' ')
        .map_or(cut.as_str(), |x| x.0)
        .trim_end_matches([',', ';', ':', '-', ' ']);
    format!("{cut}…")
}
/// Like `clean`, keeping line breaks.
pub(crate) fn clean_lines(s: &str, max: usize) -> String {
    let t: String = s
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| *c == '\n' || !invisible(*c))
        .collect();
    let t = t.trim();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        t.chars()
            .take(max.saturating_sub(1))
            .chain(std::iter::once('…'))
            .collect()
    }
}
fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{200E}' | '\u{200F}')
}

/// Letters and digits in lower case, for comparing words whatever their punctuation.
pub(crate) fn token(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
pub(crate) fn tokens(s: &str) -> Vec<String> {
    s.split_whitespace()
        .map(token)
        .filter(|t| !t.is_empty())
        .collect()
}

/// Seconds with one decimal: what a model needs, without paying for microseconds.
pub(crate) fn r1(t: takeo_core::time::Us) -> f64 {
    (takeo_core::time::to_secs(t) * 10.0).round() / 10.0
}
pub(crate) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_the_object_in_prose() {
        let v = find_object("Claro!\n```json\n{\"a\": {\"b\": 1}}\n```\nPronto.").unwrap();
        assert_eq!(v["a"]["b"], 1);
        for bad in ["", "sem json", "} {", "{\"a\": ", "[1, 2]"] {
            assert!(find_object(bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn drawn_text_is_harmless() {
        assert_eq!(clean("a\u{202E}b\n\t c\u{0}", 50), "ab c");
        assert_eq!(clean("uma frase bem comprida", 12), "uma frase…");
        assert_eq!(clean_lines("a\r\nb\u{7}\n", 50), "a\nb");
    }
}
