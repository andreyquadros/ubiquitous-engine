//! The numbers that are said, in figures or in words, and which of them open something or are of somebody.

use super::known::{describes, is, is_small, is_thing, is_verb, languages, UNITS};
use super::lists::*;
use super::{Near, Number, Of, Said, LONG};
use crate::autoedit::peaks::words::Tok;

/// "BLACK50": how the codes look that everybody may use, and not "X7K2".
pub(super) fn is_a_coupon(key: &str) -> bool {
    let stem = key.trim_end_matches(|c: char| c.is_ascii_digit());
    stem.chars().count() > 2 && stem.chars().all(char::is_alphabetic)
}
/// "B3", "AB12": where something is in a sheet.
pub(super) fn is_a_cell(key: &str) -> bool {
    let digits = key.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let few = (1..=2).contains(&(key.len() - digits.len())) && (1..=3).contains(&digits.len());
    few && digits.bytes().all(|b| b.is_ascii_digit())
}
/// "14h30", "10x15", "1080p60", "128kbps", "OAuth2", but not "4K7"
fn is_a_measure(key: &str) -> bool {
    let digit = |c: char| c.is_ascii_digit();
    let (stem, unit) = (key.trim_end_matches(digit), key.trim_start_matches(digit));
    let two = unit.split_at_checked(1).is_some_and(|(sign, last)| match sign {
        "h" => last.len() == 2 && last.chars().all(digit),
        "x" => !last.is_empty() && last.chars().all(digit),
        "p" | "k" => is(last, "24|25|30|48|50|60|90|120|144|240"),
        _ => false,
    });
    let first = unit.len() < key.len();
    first && (two || is(unit, MEASURES)) || !first && is(stem, PROGRAMS)
}
/// Letters and digits in one word that is no amount: "tigre7", "B4", "7vidas", but not "10min", "covid19" nor
/// "mp3".
pub(super) fn is_mixed(key: &str) -> bool {
    let digit = |c: char| c.is_ascii_digit();
    let (stem, unit) = (key.trim_end_matches(digit), key.trim_start_matches(digit));
    if unit.len() == key.len() {
        let named = || [MODELS, NUMBERED, TECH].iter().any(|l| is(stem, l)) || is(key, BOTH);
        return key.contains(digit) && key.contains(char::is_alphabetic) && !named();
    }
    let units = [UNITS, GLUED].iter().any(|l| is(unit, l));
    unit.contains(char::is_alphabetic) && !units && !is(key, BOTH)
}

impl Said<'_> {
    /// Whether word `i` is letters and digits that are no amount. "Digita 14h30" says when, but "a senha |
    /// 14h30" does not.
    pub(super) fn is_a_word(&self, i: usize) -> bool {
        let key = self.key(i);
        is_mixed(key) && (self.opens || !is_a_measure(key))
    }
    pub(super) fn find_numbers(&self) -> Vec<Number> {
        let mut v: Vec<Number> = vec![];
        let mut i = 0;
        while i < self.len() {
            // "Dez por cento"
            let percent = self.is(i, "cento|ciento|cent") && self.before(i, 1, "por|per");
            let told = self.figures(i).or_else(|| self.in_words(i));
            let Some((n, digits, of, grouped)) = told.filter(|_| !percent) else {
                i += 1;
                continue;
            };
            let at = i..i + n;
            let plain = self.w[i]
                .text
                .chars()
                .all(|c| c.is_ascii_digit() || ".,-/:".contains(c))
                && !(i > 0 && self.w[i - 1].text.ends_with(['$', '€', '£']));
            i += n;
            v.push(Number {
                at,
                digits,
                of,
                grouped,
                plain,
            });
        }
        let beside = |x: &Number| {
            let joined = |i: usize| !self.w[i].stop.ends();
            let near = |y: &Number| {
                y.at.end == x.at.start && joined(y.at.end - 1)
                    || x.at.end == y.at.start && joined(x.at.end - 1)
            };
            v.iter().any(near)
        };
        // "112 dos 140 representantes"
        let of = |x: &Number| {
            let next = v.iter().find(|y| y.at.start == x.at.end);
            self.is(x.at.start, "dos|das") && next.is_some_and(|y| y.digits.len() > 1)
        };
        // "Luego el dos y al final el uno"
        let named = |x: &Number| self.before(x.at.start, 1, "el") && self.is(x.at.start, "uno|dos");
        let kept: Vec<bool> = v
            .iter()
            .map(|x| !self.is(x.at.start, ALONE) || x.at.len() > 1 || beside(x) && !of(x) || named(x))
            .collect();
        let mut v: Vec<Number> = v.into_iter().zip(kept).filter(|x| x.1).map(|x| x.0).collect();
        for i in (0..v.len()).rev() {
            if v[i].of == Of::Nothing {
                v[i].of = self.counted(&v, v[i].at.end);
            }
        }
        // "De 9000 líneas a 1200"
        for i in 1..v.len() {
            let (a, b) = (v[i - 1].at.end, v[i].at.start);
            let to = b > a + 1 && self.is(b - 1, "a|to|para|pra") && !(a - 1..b).any(|j| self.stops(j));
            if to && v[i].of == Of::Nothing && v[i - 1].of == Of::Things {
                v[i].of = Of::Things;
            }
        }
        v
    }
    fn figures(&self, i: usize) -> Option<(usize, String, Of, bool)> {
        let text = &self.w[i].text;
        let digits: String = text.chars().filter(char::is_ascii_digit).collect();
        if digits.is_empty() {
            return None;
        }
        if self.is_a_word(i) {
            return None;
        }
        let only = |more: &str| text.chars().all(|c| c.is_ascii_digit() || more.contains(c));
        let money = i > 0 && self.w[i - 1].text.ends_with(['$', '€', '£']);
        // "99999-1234", "482-190"
        let parts: Vec<&str> = text.split('-').collect();
        let dashed = only("-+") && parts.len() > 1 && digits.len() > 5 && parts.iter().all(|p| p.len() > 1);
        let years = parts
            .iter()
            .all(|p| p.len() == 4 && (p.starts_with("19") || p.starts_with("20")));
        let of = match () {
            _ if money => Of::Amount,
            _ if only("#+") || dashed && !years => Of::Nothing,
            _ => Of::Amount,
        };
        let grouped = !money && only(".-/") && digits.len() >= 7;
        Some((1, digits, of, grouped))
    }
    fn in_words(&self, i: usize) -> Option<(usize, String, Of, bool)> {
        let said = |i: usize| {
            let w: Vec<&Tok> = self.w[i..].iter().take(6).copied().collect();
            languages().filter_map(|l| l.in_words(&w)).max_by_key(|x| x.1)
        };
        let digit = || DIGITS.iter().find(|d| self.is(i, d.0)).map(|d| d.1);
        let (digits, mut end) = match said(i) {
            Some((v, n)) => ((v as u64).to_string(), i + n),
            None => (digit()?.to_string(), i + 1),
        };
        let mut of = Of::Nothing;
        while !self.stops(end - 1) && self.is(end, BIG) {
            of = Of::Amount;
            end += 1;
            while end < self.len() && !self.stops(end - 1) {
                let and = usize::from(self.is(end, AND) && end + 1 < self.len());
                match said(end + and) {
                    Some((_, more)) => end += and + more,
                    None => break,
                }
            }
        }
        Some((end - i, digits, of, of == Of::Amount && end - i > 2))
    }
    /// What the number that ends before word `end` counts: "4821 seguidores", "1200 pra 4000 clientes".
    pub(super) fn counted(&self, all: &[Number], end: usize) -> Of {
        if end >= self.len() || self.stops(end - 1) {
            return Of::Nothing;
        }
        let key = self.key(end);
        let next = |i: usize| all.iter().find(|n| n.at.start == i);
        let time = |i: usize| self.is(i, UNITS) || self.is(i, "pessoa|persona|person|ciento|cento|cent");
        if is(key, RATE) && !self.stops(end) && time(end + 1) {
            return Of::Things;
        }
        if let Some(n) = next(end + 1).filter(|_| is(key, TO) && !self.stops(end)) {
            // "De 40 em 40 minutos", "10 por 15 centímetros", but "segura o 2580 por 3 segundos".
            const LASTS: &str =
                "segundos|minutos|horas|dias|días|semanas|meses|anos|años|seconds|minutes|hours|days|weeks|\
                 months|years";
            let last = all.iter().find(|n| n.at.end == end);
            let other = last.is_some_and(|x| x.digits != n.digits);
            let apart = is(key, "em|en|in") && other
                || is(key, "by|por|x")
                    && (self.is(n.at.end, LASTS) || last.map_or(0, |n| n.digits.len()) > 3);
            return if apart { Of::Nothing } else { n.of };
        }
        // "4582 dígito 7", "Buster plus 87 plus an exclamation mark"
        if is(key, "dígito|digit|traço|hífen|dash|guion|guión|plus|mais|más") {
            return Of::Nothing;
        }
        // "Em 5 longos anos"
        if is(key, UNITS) || time(end + 1) && describes(key) {
            return Of::Things;
        }
        let symbol = [SYMBOLS, TURNS, IS, AND].iter().any(|l| is(key, l));
        // "7391 4C21" is one code.
        if symbol || is_small(key) || next(end).is_some() || self.is_a_word(end) {
            return Of::Nothing;
        }
        match () {
            _ if is_thing(key) => Of::Things,
            _ if is_verb(key) || describes(key) => Of::Nothing,
            _ if key.ends_with('s') => Of::Things,
            _ => Of::Unknown,
        }
    }
    /// Whether one of the numbers opens something or is of somebody.
    pub(super) fn has_a_code(&self, near: Near) -> bool {
        let mut i = 0;
        // "Mi DNI es 12345678 por mes la cambio una vez", "o código do portão é 4821 dias depois eu troco": the
        // full stop after it was not written.
        const CODE: &str = "código|codigo|code|clave";
        const CARD: &str = "cartão|card|tarjeta|conta|account|cuenta";
        let glued = |n: &Number| {
            let at = n.at.start;
            let has = |list: &str| self.has(at.saturating_sub(6)..at, list);
            let long = n.of == Of::Things && n.digits.len() > 5 && has(DOCUMENTS);
            let said = n.digits.len() > 2 && !n.value().is_multiple_of(100);
            let is = self.before(at, 1, IS) && (has(PASSWORD) || has(CODE));
            let ends = self.before(at, 1, "em|en|in") && self.before(at, 2, ENDS) && has(CARD);
            long || said && (is || ends)
        };
        let single = |n: &Number| n.of == Of::Nothing || n.of == Of::Unknown || glued(n);
        // "It's just four zeros", "at the end, two fives", "the door code is four times one"
        let same = |n: &Number| {
            let zeros = self.is(n.at.end, "zeros|ceros") && (n.value() == 4 || near.digits);
            let times = near.digits
                && self.is(n.at.end, "vezes|veces|times")
                && self.numbers.iter().any(|m| m.at.start == n.at.end + 1);
            n.digits.len() == 1 && (zeros || times || self.is(n.at.end, MANY))
        };
        // "Remember: the card ends in 317B"
        let ends = |i: usize| {
            let digit = self.key(i).starts_with(|c: char| c.is_ascii_digit());
            let named = near.digits || digit && self.has(i.saturating_sub(8)..i, CARD);
            let last = self.before(i, 1, "em|en|in|com|con|with") && self.before(i, 2, ENDS);
            last && named && self.number(i).is_none() && self.is_a_word(i)
        };
        if self.numbers.iter().any(same) || (0..self.len()).any(ends) {
            return true;
        }
        while i < self.numbers.len() {
            let from = i;
            i += 1;
            if !single(&self.numbers[from]) {
                continue;
            }
            // The ones that are said one after the other.
            while i < self.numbers.len() && single(&self.numbers[i]) {
                let (a, b) = (self.numbers[i - 1].at.end, self.numbers[i].at.start);
                let joint = b == a + 1 && self.is(a, JOINS) && !self.stops(a);
                if self.w[a - 1].stop.ends() || a != b && !joint {
                    break;
                }
                i += 1;
            }
            if self.is_code(&self.numbers[from..i], near) {
                return true;
            }
        }
        self.turns_a_dial() || self.is_written_like_an_amount()
    }
    fn is_code(&self, row: &[Number], near: Near) -> bool {
        let (start, last) = (row[0].at.start, &row[row.len() - 1]);
        let end = last.at.end;
        let digits: usize = row.iter().map(|n| n.digits.len()).sum();
        let values: Vec<u64> = row.iter().map(Number::value).collect();
        let around = |list: &str| self.has(start.saturating_sub(8)..start, list);
        let round = values.iter().all(|v| v % 100 == 0);
        if digits < 2 {
            return false;
        }
        // As long as a phone, whatever is said of it.
        let years = row.iter().all(Number::is_year);
        if row
            .iter()
            .any(|n| n.digits.len() >= LONG && n.value() % 1000 != 0)
            || digits >= 7 && self.has(start.saturating_sub(6)..start, CALLS)
        {
            return true;
        }
        // "123", "0000", "123456": what nobody has changed yet.
        let easy = |n: &Number| {
            let d: Vec<u8> = n.digits.bytes().collect();
            let by = |step: i16| d.windows(2).all(|p| i16::from(p[1]) - i16::from(p[0]) == step);
            d.len() > 2 && (by(1) || by(-1) || by(0))
        };
        let here = start > 0 && !self.stops(start - 1);
        let priced = digits < LONG
            && (self.before(start, 1, COSTS)
                || here && self.before(start, 2, COSTS) && !self.before(start, 1, IS));
        let numbered = here
            && digits < 6
            && (self.before(start, 1, NUMBERED)
                || self.before(start, 1, MODELS)
                || self.before(start, 2, NUMBERED) && self.before(start, 1, "é|o|a|the|de|do|da|del|número"));
        let dated = row.len() == 1 && years && self.before(start, 1, DATES);
        // "O final do cartão é 4821", "my ID ends in 09"
        let shown = self.has(start.saturating_sub(3)..start, ENDS);
        // "O final do cartão é 4821", "o número da conta é 350", "os três dígitos são 317"
        let is_it = self.has(start.saturating_sub(3)..start, IS) || shown || row.len() > 1;
        let numbered_so =
            around("número|number|números|numbers") && around("conta|account|cuenta|série|serie|serial");
        let named = (around(NAMES) || numbered_so) && is_it
            || start > 0 && self.is(start - 1, NAMES) && !self.is(start - 1, "whatsapp|zap")
            || around("números|numbers") && row.len() * 2 >= digits
            || around("dígitos|digits");

        let owned = self.has(start.saturating_sub(10)..start, DOCUMENTS)
            || self.is(end, IS) && self.has(end..(end + 6).min(self.len()), DOCUMENTS);
        let typed = self.before(start, 1, TYPES)
            || self.before(start, 2, TYPES) && self.before(start, 1, "aí|o|a|el|in|the|ahí|aqui|no|na")
            || self.before(start, 2, "put|puts|punch|key") && self.before(start, 1, "in");
        // "Digita 1500 no campo do valor", "type 900 in the width"
        const AMOUNT: &str =
            "valor|preço|quantidade|quantia|largura|altura|peso|tamanho|comprimento|value|price|amount|\
             quantity|width|height|weight|size|precio|cantidad|ancho|alto|importe|monto";
        let typed = typed && !self.has(end..(end + 6).min(self.end(start)), AMOUNT);
        // "A mala abre com 314", "o número de trás é 317", "ends in 2187"
        let opens = self.before(start, 1, WITH) && self.has(start.saturating_sub(4)..start, OPENED)
            || digits == 3 && self.has(start.saturating_sub(6)..start, "atrás|trás|back|verso")
            || shown && !years && self.before(start, 1, "em|in|en|com|com|with|con|é|es|is");
        // "Todas mis contraseñas terminan en 42"
        let ends = shown && near.words && self.before(start, 1, "em|en|in|com|con|with");
        if opens && digits > 2 || ends {
            return true;
        }
        if last.of == Of::Unknown && !(near.digits || owned || named || typed) {
            return false;
        }
        if owned || named && !priced {
            return digits > 2 || self.is(start.saturating_sub(1), "final") || shown && digits > 1;
        }
        if (near.digits || typed) && digits > 2 && !priced && !dated {
            return !(numbered
                && self.is(start - 1, NUMBERED)
                && !self.has(start - 1..start, "em|in|en|número|number"));
        }
        // "RTX 4090", "ISO 9001"
        let shouted = |t: &Tok| t.text.chars().count() > 1 && t.text.chars().all(char::is_uppercase);
        let model = row.len() == 1 && start > 0 && shouted(self.w[start - 1]);
        if priced || numbered || model || dated {
            return false;
        }
        // "Na conta 4582 dígito 7"
        if digits > 3 && self.has(start..end, "dígito|digit|traço|hífen|dash|guion|guión") {
            return true;
        }
        let commas = (start..end - 1).any(|i| self.stops(i));
        let and = row.windows(2).any(|p| p[0].at.end != p[1].at.start);
        let even = values
            .windows(3)
            .all(|v| v[1].wrapping_sub(v[0]) == v[2].wrapping_sub(v[1]));
        let zero = row
            .iter()
            .any(|n| n.digits.len() > 1 && n.digits.starts_with('0'));
        // "Write this down: 32, 17, 8."
        let kept = self.has(0..start, KEEP);
        let ones = row.iter().all(|n| n.digits.len() == 1);
        match row.len() {
            _ if zero && digits > 3 || row.iter().any(easy) => true,
            1 => digits > 3 && !round && !years,
            2 => {
                let twice = values[0].saturating_mul(2);
                let guess = values[0] < values[1] && values[1] <= twice && values[0].is_multiple_of(10);
                let shares = values[0] == values[1] || values[0].saturating_add(values[1]) == 100;
                // "Às dez e trinta", "10 30"
                let hour = values[0] <= 24 && [15, 20, 30, 45].contains(&values[1]);
                let least = if (commas || and) && !kept { 6 } else { 4 };
                digits >= least && !guess && !shares && !round && !hour && !years
            }
            // "It's just one two three four"
            n if ones && n > 3 && !commas => true,
            _ if even || years || values.iter().all(|v| v % 10 == 0) => false,
            n if ones => n > if commas { 3 } else { 2 },
            _ => digits >= if commas && !kept { 6 } else { 4 },
        }
    }
    /// "Gira até o 32, volta até o 17 e vai até o 8", "one turn right to 32": and nothing is counted.
    fn turns_a_dial(&self) -> bool {
        let bare: Vec<&Number> = self.numbers.iter().filter(|n| n.of == Of::Nothing).collect();
        let turned = (0..self.len()).filter(|i| self.is(*i, TURNS)).count();
        if turned > 1 && bare.len() > 1 {
            return true;
        }
        let between = |a: usize, b: usize| {
            (a..b).all(|i| {
                (is_small(self.key(i)) || self.is(i, DIALS)) && !self.is(i, IS) && !self.is(i, "a|to|às|as")
            })
        };
        let small = |n: &Number| n.digits.len() < 3;
        let row = |p: &[&Number]| {
            let v: Vec<u64> = p.iter().map(|n| n.value()).collect();
            let even = v[1].wrapping_sub(v[0]) == v[2].wrapping_sub(v[1]);
            let near = p
                .windows(2)
                .all(|n| between(n[0].at.end, n[1].at.start) && n[0].at.end < n[1].at.start);
            near && !even && p.iter().all(|n| small(n)) && !v.iter().all(|v| v % 10 == 0)
        };
        // "Gira hasta el 35"
        let until = |n: &&&Number| {
            let at = n.at.start;
            small(n)
                && self.has(
                    at.saturating_sub(8)..at,
                    "gira|gire|giras|girar|spin|rotate|vuelta|turn",
                )
                && self.has(at.saturating_sub(2)..at, "até|hasta|to|until")
                && !self.before(at, 1, NUMBERED)
        };
        // "Primeiro número 32", "the last digit isn't 5, it's 6"
        let in_order = |n: &&&Number| {
            let from = n.at.start.saturating_sub(5);
            (from + 1..n.at.start)
                .any(|i| self.is(i, "número|number|dígito|digit") && self.before(i, 1, ORDER))
        };
        bare.windows(3).any(row) || bare.iter().any(|n| until(&n) || in_order(&n))
    }
    /// "Mi DNI es treinta y dos millones ciento cuarenta mil…", "o RG é 12.345.678"
    fn is_written_like_an_amount(&self) -> bool {
        let named = |i: usize| {
            let r = i.saturating_sub(6)..i;
            self.has(r.clone(), DOCUMENTS) || self.has(r.clone(), NAMES) && self.has(r, IS)
        };
        let nothing = |n: &Number| self.counted(&self.numbers, n.at.end) == Of::Nothing;
        // "123 milhões 456 mil 789"
        let split = self.numbers.windows(3).any(|n| {
            let joined = n[1].at.start <= n[0].at.end + 1 && n[2].at.start <= n[1].at.end + 1;
            joined && self.has(n[0].at.start..n[2].at.end, BIG) && named(n[0].at.start)
        });
        split
            || self
                .numbers
                .iter()
                .any(|n| n.grouped && (nothing(n) || n.digits.len() >= LONG) && named(n.at.start))
    }
}
