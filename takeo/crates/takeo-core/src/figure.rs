//! A number inside a text, as people write it: `R$ 1.234,5`, `38%`, `3x`, `10 mil`.

#[derive(Debug, Clone, PartialEq)]
pub struct Figure<'a> {
    /// What comes right before it, spaces included: a currency, a sign.
    pub before: &'a str,
    pub digits: &'a str,
    /// What is a part of it: `%`, `x`, and the word in "10 mil".
    pub after: &'a str,
    /// The rest: "minutos por dia".
    pub unit: &'a str,
    pub value: f64,
    decimals: usize,
    /// Between the thousands, and before the decimals.
    group: Option<char>,
    point: char,
}

/// By how much a word multiplies the number before it: "10 mil".
pub(crate) fn power(word: &str) -> Option<f64> {
    let w = word.to_lowercase();
    if matches!(w.as_str(), "mil" | "k") {
        return Some(1e3);
    }
    // A mark may be right after it. And "milho", "milhas", "bilhete" and "millionaire" are none.
    match w.trim_end_matches(|c: char| !c.is_alphanumeric()) {
        "thousand" | "thousands" => Some(1e3),
        "milhão" | "milhao" | "milhões" | "milhoes" | "milion" | "million" | "millions" => Some(1e6),
        "millón" | "millon" | "millones" => Some(1e6),
        "bilhão" | "bilhao" | "bilhões" | "bilhoes" | "billion" | "billions" | "billón" => Some(1e9),
        _ => None,
    }
}
pub(crate) fn is_power(word: &str) -> bool {
    power(word).is_some()
}

/// A whole number, with something between the thousands.
pub(crate) fn plain(value: f64, decimal_comma: bool) -> String {
    let digits = format!("{:.0}", value.abs());
    let mut s = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            s.push(if decimal_comma { '.' } else { ',' });
        }
        s.push(c);
    }
    s
}

impl<'a> Figure<'a> {
    /// The first number of `text`. `decimal_comma` when `1.234` is more than a thousand.
    pub fn of(text: &'a str, decimal_comma: bool) -> Option<Self> {
        let text = text.trim();
        let from = text.find(|c: char| c.is_ascii_digit())?;
        let rest = &text[from..];
        let more = |c: char| c.is_ascii_digit() || c == '.' || c == ',';
        let digits = rest[..rest.find(|c| !more(c)).unwrap_or(rest.len())].trim_end_matches(['.', ',']);
        if digits.len() > 15 {
            return None;
        }
        // The last separator is of decimals, unless it is repeated or has three digits after it, as the
        // thousands.
        let separator = |i: usize| digits[i..].chars().next().unwrap_or('.');
        let other = |c: char| if c == ',' { '.' } else { ',' };
        let decimal = digits.rfind(['.', ',']).filter(|i| {
            let c = separator(*i);
            let thousands =
                digits.len() - i == 4 && (c == ',') != decimal_comma && !digits.contains(other(c));
            digits.matches(c).count() == 1 && !thousands
        });
        let (whole, fraction) = match decimal {
            Some(i) => (&digits[..i], &digits[i + 1..]),
            None => (digits, "0"),
        };
        let whole_digits: String = whole.chars().filter(char::is_ascii_digit).collect();
        let tail = &rest[digits.len()..];
        let glued = tail.find(char::is_whitespace).unwrap_or(tail.len());
        let next = tail[glued..].trim_start();
        let word = next.split_whitespace().next().unwrap_or("");
        let after = if glued == 0 && is_power(word) {
            tail.len() - next.len() + word.len()
        } else {
            glued
        };
        Some(Self {
            before: &text[..from],
            digits,
            after: &tail[..after],
            unit: tail[after..].trim(),
            value: format!("{whole_digits}.{fraction}").parse().ok()?,
            decimals: decimal.map_or(0, |i| digits.len() - i - 1),
            group: whole.chars().find(|c| !c.is_ascii_digit()),
            point: decimal.map_or(if decimal_comma { ',' } else { '.' }, separator),
        })
    }
    /// The number with what is a part of it.
    pub fn big(&self) -> String {
        format!("{}{}{}", self.before, self.digits, self.after)
    }
    /// Where a count that comes from `other` begins: nothing on the way is written with more digits than this
    /// one.
    pub fn from(&self, other: f64) -> f64 {
        let digits = self.digits.bytes().filter(u8::is_ascii_digit).count();
        let whole = 10f64.powi((digits - self.decimals) as i32);
        other.min(whole - 10f64.powi(-(self.decimals as i32)))
    }
    /// Another value, written as this one is.
    pub fn write(&self, value: f64) -> String {
        let plain = format!("{:.*}", self.decimals, value.max(0.0));
        let (whole, fraction) = plain.split_once('.').unwrap_or((&plain, ""));
        let mut s = String::new();
        for (i, c) in whole.chars().enumerate() {
            s.extend(self.group.filter(|_| i > 0 && (whole.len() - i) % 3 == 0));
            s.push(c);
        }
        if !fraction.is_empty() {
            s.push(self.point);
            s += fraction;
        }
        s
    }
    /// A percentage that is a part of a whole, 0..1: "-5%" is a part of nothing.
    pub fn share(&self) -> Option<f32> {
        let signed = self.before.trim_end().ends_with(['-', '−', '+']);
        let part = self.after.starts_with('%') && self.value <= 100.0 && !signed;
        part.then_some((self.value / 100.0) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_as_people_write_them() {
        let read = |s: &'static str, comma: bool| {
            let f = Figure::of(s, comma).unwrap();
            (f.value, f.before, f.after, f.unit)
        };
        assert_eq!(read("38%", true), (38.0, "", "%", ""));
        assert_eq!(read("R$ 1.234,50", true), (1234.5, "R$ ", "", ""));
        assert_eq!(read("$1,234.50", false), (1234.5, "$", "", ""));
        assert_eq!(read("1.200", true).0, 1200.0);
        assert_eq!(read("1.200", false).0, 1.2);
        assert_eq!(read("1,200", false).0, 1200.0);
        assert_eq!(read("4.5 estrelas", true), (4.5, "", "", "estrelas"));
        assert_eq!(read("1.234.567", false).0, 1234567.0);
        assert_eq!(read("10 mil reais", true), (10.0, "", " mil", "reais"));
        assert_eq!(read("2,5 milhões", true), (2.5, "", " milhões", ""));
        assert_eq!(read("3x mais rápido", true), (3.0, "", "x", "mais rápido"));
        assert_eq!(read("-5% ao mês", true), (5.0, "-", "%", "ao mês"));
        assert_eq!(read("custa 20.", true), (20.0, "custa ", ".", ""));
        assert!(Figure::of("nenhum", true).is_none() && Figure::of("", true).is_none());
        assert!(Figure::of("12345678901234567890", true).is_none());
    }

    #[test]
    fn another_value_is_written_in_the_same_way() {
        let f = |s, comma| Figure::of(s, comma).unwrap();
        assert_eq!(f("R$ 1.234,50", true).write(987.654), "987,65");
        assert_eq!(f("R$ 1.234,50", true).write(12345.6), "12.345,60");
        assert_eq!(f("12000", true).write(1500.4), "1500");
        assert_eq!(f("4.5", true).write(2.0), "2.0");
        for s in ["1.234.567", "38", "0,5", "12,75", "1.000"] {
            let f = f(s, true);
            assert_eq!(f.write(f.value), s);
        }
        assert_eq!(f("38%", true).share(), Some(0.38));
        // From 1.200 to 15, or from 30 to 2: it begins where both have as many digits.
        assert_eq!((f("15", true).from(1200.0), f("2", true).from(30.0)), (99.0, 9.0));
        assert_eq!((f("0", true).from(30.0), f("9,5", true).from(12.0)), (9.0, 9.9));
        assert_eq!(
            (f("1.200", true).from(15.0), f("150", true).from(410.0)),
            (15.0, 410.0)
        );
        assert_eq!((f("150%", true).share(), f("38", true).share()), (None, None));
        assert_eq!((f("-5%", true).share(), f("+38%", true).share()), (None, None));
        assert_eq!(power("millón"), Some(1e6));
    }
}
