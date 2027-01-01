//! Numbers inside what is said: which words they take, what they count and how they go on the screen.
//!
//! A number may take several words ("dois mil e quinhentos"), and a part of it is another number. So it is
//! read whole or not at all.

use super::lexicon::{takes, Lang};
use super::words::{Stop, Tok};
use crate::figure::{plain, power, Figure};
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Percent,
    Money,
    /// "3 vezes"
    Times,
    /// A duration.
    Time,
    /// "612 commits"
    Thing,
    /// Nothing after it says what it is.
    Bare,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Quantity {
    /// The words it takes, those of the unit too.
    pub words: Range<usize>,
    pub kind: Kind,
    pub value: f64,
    /// "R$ ", or a sign.
    pub before: String,
    /// "23 mil", "2.500"
    pub figure: String,
    /// By how much the word said after the figure multiplies it: 1000 in "23 mil".
    pub power: f64,
    /// "%", " commits"
    pub after: String,
}

impl Quantity {
    /// "R$ 23 mil"
    pub fn text(&self) -> String {
        format!("{}{}{}", self.before, self.figure, self.after)
    }
    /// What it counts: "commits".
    pub fn unit(&self) -> &str {
        self.after.trim_start().trim_start_matches("de ")
    }
    /// Whether what it counts is one thing, that can go under both sides of a comparison: not "horas e meia".
    pub fn plain(&self) -> bool {
        let kind = |w: &str| OF_A_KIND.split('|').any(|k| k == w);
        self.unit().split(' ').skip(1).all(kind)
    }
    /// Whether both are written with the same unit, or with another of the same measure: 2 horas and 20 minutos.
    pub fn alike(&self, other: &Self) -> bool {
        let measured = |q: &Self| measure(q.unit());
        self.unit() == other.unit() || measured(self).is_some() && measured(self) == measured(other)
    }
    /// Whether `other`, a number alone, may be of what this one is of: after "2 horas" 40 are minutos, and
    /// after "1 litro" 900 are ml.
    pub fn lends(&self, other: &Self) -> bool {
        let times = match self.kind {
            Kind::Time => 5.0,
            _ if measure(self.unit()).is_some() => 50.0,
            _ => return true,
        };
        other.kind != Kind::Bare || other.value < times * self.value
    }
    /// The same of a number that is said after this one, and was before it: "it takes 1 day, it used to take
    /// 15", "são 5 anos, antes eram 30". But in "agora o vídeo tem 1 hora, antes tinha 40" these are minutos.
    pub fn lent(&self, other: &Self) -> bool {
        let is = |units: &[&str]| units.iter().any(|u| self.unit().starts_with(u));
        let least = if self.value < 2.0 { 10.0 } else { 20.0 };
        let round = other.value >= least && other.value % 5.0 == 0.0;
        let long = self.value <= 2.0 && is(&["sem", "week", "mes", "mês", "month"]);
        self.lends(other) || self.kind == Kind::Time && !(round && (long || is(&["h"])))
    }
    /// How much each of two is, in the same unit. `None` when that is not known.
    pub fn sizes(&self, other: &Self) -> Option<(f64, f64)> {
        let time = |q: &Self| seconds(q.unit().split(' ').next().unwrap_or("")).map(|s| q.value * s);
        match (self.kind, other.kind) {
            (Kind::Time, Kind::Time) => time(self).zip(time(other)),
            (Kind::Thing, Kind::Thing) if self.unit() != other.unit() => None,
            _ => Some((self.value, other.value)),
        }
    }
}
/// What is measured in the same way, in any of the languages.
const MEASURES: [&str; 4] = [
    "giga|gigas|gb|gigabyte|gigabytes|mega|megas|mb|megabyte|megabytes|tera|teras|tb|terabyte|terabytes|kb|\
     kilobytes",
    "km|quilômetro|quilômetros|kilómetro|kilómetros|kilometer|kilometers|metro|metros|meter|meters|\
     centímetro|centímetros|centimeters|cm|milímetros|millimeters|mm|mile|miles|milla|millas|foot|feet|inch|\
     inches",
    "kg|quilo|quilos|kilo|kilos|grama|gramas|gramo|gramos|gram|grams|tonelada|toneladas|ton|tons|pound|\
     ounces",
    "litro|litros|liter|liters|ml|mililitros|milliliters",
];
/// What is said right after a unit and is a part of it: "3 dias úteis", "48 metros quadrados".
const OF_A_KIND: &str =
    "úteis|corridos|corridas|seguidos|seguidas|letivos|hábiles|naturales|quadrados|cuadrados|cúbicos";
fn measure(unit: &str) -> Option<usize> {
    // "72 quilos e meio"
    let halves = [" e meio", " e meia", " y medio", " y media", " and a half"];
    let unit = halves.iter().find_map(|h| unit.strip_suffix(h)).unwrap_or(unit);
    MEASURES.iter().position(|m| m.split('|').any(|w| w == unit))
}

/// All the numbers of a sentence, and how many more there are that are the name of something: a version, a
/// date, the hour, a line of code. A year only says when.
pub fn quantities(s: &[&Tok], lang: &Lang) -> (Vec<Quantity>, usize) {
    let (mut found, mut names) = (vec![], 0);
    let (mut i, mut known, mut named) = (0, 0, 0);
    while i < s.len() {
        let paid = found.iter().any(|q: &Quantity| q.kind == Kind::Money);
        let part = is_a_part(s, i, known, lang);
        match read(s, i, paid, lang) {
            Read::Quantity(q) => {
                // "Às oito e 50% de vocês", "level three and 90 percent": what is said before it is a name, and
                // no part of it. But "uns dois, três | mil reais", "às oito e 15", "a few thousand and ninety
                // dollars".
                let big =
                    |t: &Tok| power(&t.key).is_some() || lang.is(&t.key, "cem|cento|cien|ciento|hundred");
                let apart = named > known && named + 1 >= i && q.kind != Kind::Bare;
                let part = part && !(apart && ![i, i - 1, named - 1].iter().any(|i| big(s[*i])));
                i = q.words.end;
                if part {
                    names += 1;
                } else {
                    found.push(q);
                }
            }
            Read::Name(n) => {
                names += 1;
                i += n;
                named = i;
                continue;
            }
            Read::Year(n) => i += n,
            Read::Word => {
                i += 1;
                continue;
            }
        }
        known = i;
    }
    let mut i = 0;
    while i + 1 < found.len() {
        let (a, b) = (&found[i], &found[i + 1]);
        let between = &s[a.words.end..b.words.start];
        let joined = s[a.words.end - 1..b.words.start].iter().all(|t| t.stop.is_none());
        let only = |list: &str| between.iter().all(|t| lang.is(&t.key, list));
        let measured = a.kind == Kind::Thing && b.kind == Kind::Thing && a.alike(b);
        if joined && measured && between.len() <= 1 && only(lang.and) && a.unit() != b.unit() {
            // "5 feet 10 inches"
            let and = between.first().map_or(String::new(), |t| format!(" {}", t.text));
            let after = format!("{}{and} {}", a.after, b.text());
            let b = found.remove(i + 1);
            (found[i].after, found[i].words.end) = (after, b.words.end);
        } else if joined
            && between.len() == 1
            && only("em|en|by|por")
            && a.value == b.value
            && (a.kind == Kind::Bare || a.kind == b.kind)
        {
            // "De 10 em 10 minutos" is neither 10 nor 10 minutes, and "10 por 10" is a size. But not "20
            // reais por 20 fotos".
            found.drain(i..i + 2);
            names += 1;
        } else {
            i += 1;
        }
    }
    (found, names)
}

/// Whether what is said right before word `i` is a part of the same number, and was not read: "ten and |
/// fifteen thousand", "one point | two", "mil | doscientos millones". What comes before word `known` was.
fn is_a_part(s: &[&Tok], i: usize, known: usize, lang: &Lang) -> bool {
    /// "One and three quarter cups"
    const PARTS: &str = "quarter|quarters|third|thirds|fifth|fifths|eighth|eighths|tenths";
    let word = |n: usize| {
        let at = i.checked_sub(n).filter(|at| *at >= known)?;
        s[at..i]
            .iter()
            .all(|t| t.stop.is_none())
            .then_some(s[at].key.as_str())
    };
    let counts = |k: &str| lang.counts(k) || power(k).is_some();
    // "Uns 2 3 | mil reais"
    let rough = |k: &str| k.ends_with(|c: char| c.is_ascii_digit()) && power(&s[i].key).is_some();
    match (word(1), word(2)) {
        (Some(k), _) if counts(k) || rough(k) => true,
        // "Between one and two percent", but not "this is the big one and 90% get it wrong".
        (Some(k), Some("one")) if lang.is(k, lang.and) => {
            let part = s.get(i + 1).is_some_and(|t| lang.is(&t.key, PARTS));
            part || word(3).is_some_and(|k| lang.is(k, "between|from"))
        }
        // "One to three percent", but not "set this one to 5 percent" nor "we grew from one to 40 employees".
        (Some("to"), Some("one")) => {
            const IS: &str =
                "is|are|was|be|were|its|costs|cost|takes|take|took|gives|gets|about|around|only|just|usually|\
                 maybe|anywhere|ranges|roughly|charge|charges|pay|pays|by|in|every|another|probably|\
                 typically|approximately|nearly|almost|within|for|of|with|have|has|need|needs|it|you|them";
            let before = word(3).filter(|k| *k != "from").or_else(|| word(4));
            let few = amount(&s[i..], lang)
                .and_then(Result::ok)
                .is_some_and(|a| a.value <= 10.0);
            few && before.is_none_or(|k| lang.is(k, IS))
        }
        (Some(k), Some(before)) if lang.is(k, lang.point) => counts(before) || before == "one",
        (Some(k), Some(before)) => lang.is(k, lang.and) && counts(before),
        _ => false,
    }
}
/// Whether the words `s` end with a number, or with a part of one: "the rent is one thousand | two hundred
/// dollars". How much it is, when that is known.
pub fn ends_counting(s: &[&Tok], lang: &Lang) -> Option<f64> {
    let last = s.last()?;
    if lang.is(&last.key, lang.and) {
        return ends_counting(&s[..s.len() - 1], lang);
    }
    let figures = number(&last.text, lang).map(|f| f.value);
    let year = |v: &f64| last.text.len() == 4 && (1900.0..2100.0).contains(v);
    figures
        .filter(|v| !year(v))
        .or_else(|| power(&last.key))
        .or_else(|| lang.in_words(&s[s.len() - 1..]).map(|n| n.0))
}

enum Read {
    Quantity(Quantity),
    /// With how many words it takes.
    Name(usize),
    Year(usize),
    Word,
}

/// A number in figures, whatever is beside it.
pub fn in_figures(t: &Tok, at: usize, lang: &Lang) -> Option<Quantity> {
    let f = number(&t.text, lang).filter(|f| f.before.is_empty() && f.after.is_empty())?;
    Some(Quantity {
        words: at..at + 1,
        kind: Kind::Bare,
        value: f.value,
        before: String::new(),
        figure: f.digits.into(),
        power: 1.0,
        after: String::new(),
    })
}

/// "8 deles": of the ones that were said before.
pub const OF_THEM: &str = "delas|deles / of them / de ellas|ellos";
/// Before or after a price.
const SIGNS: [&str; 5] = ["R$", "US$", "$", "€", "£"];
const DEGREES: &str = "graus|grau|grados|grado|degrees|degree|celsius";

/// `paid` when there was a price before it.
fn read(s: &[&Tok], from: usize, paid: bool, lang: &Lang) -> Read {
    let word = |i: usize| s.get(i).filter(|_| i == from || s[i - 1].stop.is_none()).copied();
    let is = |i: usize, list: &str| word(i).is_some_and(|t| lang.is(&t.key, list));
    // "Menos 5 graus", but "menos 5 minutos" is another thing.
    if is(from, lang.minus) && word(from + 1).is_some() && !is(from + 1, lang.minus) {
        return match read(s, from + 1, paid, lang) {
            Read::Quantity(q)
                if q.value > 0.0
                    && q.before.is_empty()
                    && (lang.is(q.unit(), DEGREES) || lang.code == "en") =>
            {
                Read::Quantity(Quantity {
                    words: from..q.words.end,
                    value: -q.value,
                    before: "-".into(),
                    ..q
                })
            }
            _ => Read::Word,
        };
    }
    // "A few hundred dollars", "a quarter of a million", "a couple of thousand"
    if lang.code == "en" && is(from, "few|couple|several|quarter|quarters|third|thirds") {
        let at = from + 1 + usize::from(is(from + 1, "of"));
        let at = at + usize::from(is(at, "a"));
        if is(at, "hundred|thousand|million|billion") {
            return Read::Name(at + 1 + usize::from(is(at + 1, lang.money)) - from);
        }
    }
    // "The fee is point five percent", but not "at this point five percent of them leave"
    const BEFORE_POINT: &str =
        "is|was|to|by|of|about|only|just|than|under|over|below|above|around|up|down|nearly|\
                                almost|or|and|from|charge|charges|pay|pays|costs|cost";
    if from > 0 && lang.code == "en" && is(from, lang.point) && lang.is(&s[from - 1].key, BEFORE_POINT) {
        let rest = decimals(s.get(from + 1..).unwrap_or_default(), lang).filter(|_| s[from].stop.is_none());
        if let Some((digits, n)) = rest {
            let (end, figure) = (from + 1 + n, format!("0.{digits}"));
            return match figure.parse().ok().filter(|_| is(end, "percent")) {
                Some(value) => Read::Quantity(Quantity {
                    words: from..end + 1,
                    kind: Kind::Percent,
                    value,
                    before: String::new(),
                    figure,
                    power: 1.0,
                    after: "%".into(),
                }),
                None => Read::Name(end - from),
            };
        }
    }
    let mut i = from;
    let mut q = Quantity {
        words: from..from,
        kind: Kind::Bare,
        value: 0.0,
        before: String::new(),
        figure: String::new(),
        power: 1.0,
        after: String::new(),
    };
    // "R$ 50" and "US$ 50", but "$50".
    let sign = |c: &str| {
        if c.starts_with(char::is_alphabetic) {
            format!("{c} ")
        } else {
            c.to_string()
        }
    };
    // "-R$ 300"
    let currency = s[i].text.trim_start_matches(['+', '-', '−']);
    if SIGNS.contains(&currency) {
        let plus_or_minus = &s[i].text[..s[i].text.len() - currency.len()];
        q.before = format!("{plus_or_minus}{}", sign(currency));
        q.kind = Kind::Money;
        i += 1;
    }
    let Some(t) = word(i) else { return Read::Word };
    if let Some((value, n)) = in_two(&s[i..], lang) {
        /// "As comissões são | de 20 e 5 por cento", "a maquininha | cobra 50 e 5 por cento de taxa"
        const TWO: &str =
            "de|são|son|eram|eran|cobra|cobram|cobro|cobran|custa|custam|cuesta|cuestan|paga|pago|pagam|\
             pagan|pagamos|ganho|ganha|gano|gana|recebo|recebe|recibo|recibe";
        let end = i + n;
        let sign = s[end - 1].text.ends_with('%');
        let share = match () {
            _ if sign => Some(end),
            _ if is(end, "por") && is(end + 1, "cento|ciento") => Some(end + 2),
            _ => is(end, "porcento").then_some(end + 1),
        };
        // Of a share there are no two, or somebody says so.
        let two = from > 0 && s[from - 1].stop.is_none() && lang.is(&s[from - 1].key, TWO);
        if let Some(end) = share.filter(|_| value < 100.0 && q.kind == Kind::Bare && !two) {
            return Read::Quantity(Quantity {
                words: from..end,
                kind: Kind::Percent,
                value,
                figure: decimal(value, lang),
                after: "%".into(),
                ..q
            });
        }
        // "20 e 5 | mil reais"
        let end = end + usize::from(word(end).is_some_and(|t| power(&t.key).is_some()));
        let end = end + usize::from(is(end, "de") && is(end + 1, lang.money));
        let end = end + usize::from(is(end, lang.money));
        return Read::Name(share.unwrap_or(end) - from);
    }
    if t.is_number() {
        let Some(f) = number(&t.text, lang) else {
            return Read::Name(i + 1 - from);
        };
        // "A hundred and | 20 dollars"
        let hundred = |j: usize| lang.is(&s[j].key, "hundred|thousand") && s[j].stop.is_none();
        if from > 1 && f.value < 1000.0 && s[from - 1].key == "and" && hundred(from - 2) {
            return Read::Name(i + 1 + usize::from(is(i + 1, lang.money) || is(i + 1, "percent")) - from);
        }
        match f.before {
            "" => {}
            "+" | "-" | "−" => q.before = f.before.into(),
            c if SIGNS.contains(&c) => (q.before, q.kind) = (sign(c), Kind::Money),
            _ => return Read::Name(i + 1 - from),
        }
        let glued = match f.after {
            "%" => Some(Kind::Percent),
            "x" | "X" => Some(Kind::Times),
            c if SIGNS.contains(&c) => Some(Kind::Money),
            "" | "k" | "K" => None,
            "M" | "B" if lang.code == "en" => None,
            _ => return Read::Name(i + 1 - from),
        };
        if let Some(kind) = glued {
            return Read::Quantity(Quantity {
                words: from..i + 1,
                kind,
                value: if below(f.before) { -f.value } else { f.value },
                figure: f.digits.into(),
                after: f.after.to_lowercase(),
                ..q
            });
        }
    }
    // "4 em cada 10"
    let of_every = |i: usize| {
        let k: Vec<&str> = (i..i + 4).map_while(word).map(|t| t.key.as_str()).collect();
        takes(lang.out_of, &k).is_some()
    };
    let one = || {
        // "Uma hora e meia" and "uma em cada três", but "uma hora" may be any.
        let more = is(i, lang.one) && is(i + 1, lang.time) && s[i + 1].stop.is_none();
        let time = || more && rest_of_time(&s[i + 2..], &s[i + 1].key, lang).is_some();
        (is(i, lang.one) && of_every(i + 1) || time()).then(|| Ok(Amount::one()))
    };
    let a = match amount(&s[i..], lang).or_else(one) {
        Some(Ok(a)) => a,
        Some(Err(n)) => return Read::Name(i + n - from),
        None => return Read::Word,
    };
    // The first word after the number.
    let mut end = i + a.n;
    q.value = if below(&q.before) { -a.value } else { a.value };
    // "Medio millón de personas" are "500 mil personas".
    let many = |t: &Tok| t.key.ends_with('s') && lang.is_thing(&t.key) && !lang.is_weak(&t.key);
    if is(i, lang.half) && is(end, "de") && !is(end + 1, lang.money) && word(end + 1).is_some_and(many) {
        end += 1;
    }
    (q.figure, q.power) = (a.figure, a.power);
    // "Não custa 3 e 42": what comes after that verb is a price, and so is what is compared with one.
    let costs = from
        .checked_sub(1)
        .is_some_and(|i| s[i].stop.is_none() && lang.is(&s[i].key, lang.costs));
    let priced = q.kind == Kind::Money || costs || paid;
    if priced && a.digits && a.value.fract() == 0.0 && a.value < 1000.0 && !lang.currency.is_empty() {
        // "3 e 42", but not "de 39 e 52 reais" nor "90 e 10 pessoas já compraram"
        let people = |t: &&Tok| t.key.ends_with('s') && !t.key.ends_with("ais") && !lang.is_weak(&t.key);
        let cents = word(end + 1)
            .filter(|t| is(end, lang.and) && t.key.len() == 2)
            .filter(|t| t.stop.is_some() || word(end + 2).is_none_or(|t| !people(&t)))
            .and_then(|t| t.key.parse::<u8>().ok());
        if let Some(c) = cents.filter(|c| *c >= 10 && !is(end + 2, lang.money) && !is(end + 2, lang.time)) {
            return Read::Quantity(Quantity {
                words: from..end + 2,
                kind: Kind::Money,
                value: a.value + c as f64 / 100.0,
                before: sign(lang.currency),
                figure: format!("{}{}{c}", q.figure, lang.comma()),
                ..q
            });
        }
    }
    // "Custa vinte e nove e noventa"
    if priced
        && !a.digits
        && a.power == 1.0
        && a.value < 1000.0
        && !lang.currency.is_empty()
        && is(end, lang.and)
    {
        let cents = word(end + 1)
            .and_then(|_| lang.in_words(&s[end + 1..]))
            .filter(|c| c.0 >= 10.0 && c.0 < 100.0);
        if let Some((c, n)) = cents {
            let last = end + n;
            // "… por mês", but not "custa vinte e nove e trinta minutos".
            let goes_on = |t: &&Tok| lang.is_weak(&t.key) || lang.is(&t.key, lang.money);
            if s[last].stop.is_some() || s.get(last + 1).is_none_or(goes_on) {
                return Read::Quantity(Quantity {
                    words: from..last + 1,
                    kind: Kind::Money,
                    value: a.value + c / 100.0,
                    before: sign(lang.currency),
                    figure: format!("{}{}{c:02}", q.figure, lang.comma()),
                    ..q
                });
            }
        }
    }
    let done = |q: Quantity, end: usize| {
        Read::Quantity(Quantity {
            words: from..end,
            ..q
        })
    };
    // "Cuarenta y nueve con noventa euros"
    if lang.code == "es" && is(end, "con") && a.power == 1.0 && a.value.fract() == 0.0 {
        let c = word(end + 1)
            .and_then(|_| amount(&s[end + 1..], lang))
            .and_then(Result::ok);
        if let Some(c) = c.filter(|c| c.value >= 10.0 && c.value < 100.0 && c.value.fract() == 0.0) {
            let last = end + c.n;
            let money = s[last].stop.is_none() && is(last + 1, lang.money);
            if money || s[last].stop.is_some() || last + 1 == s.len() {
                q.value += c.value / 100.0;
                q.figure = format!("{}{}{:02}", q.figure, lang.comma(), c.value);
                q.kind = if money { Kind::Money } else { q.kind };
                q.after = if money {
                    format!(" {}", s[last + 1].text)
                } else {
                    String::new()
                };
                return done(q, last + 1 + usize::from(money));
            }
        }
    }
    // "Mil coisas"
    if a.loose && !priced && !is(end, lang.money) {
        return Read::Word;
    }
    // "2 milhões de reais"
    if a.power > 1.0 && is(end, "de") && is(end + 1, lang.money) {
        end += 1;
    }
    if q.kind == Kind::Money {
        let end = end + usize::from(is(end, lang.money));
        return done(q, end);
    }
    // "Em torno de 600 reais mil": nobody says it so.
    if a.power == 1.0 && is(end, lang.money) && is(end + 1, "mil|milhão|milhões|thousand|million|millones")
    {
        return Read::Name(end + 2 - from);
    }
    if is(end, lang.money) {
        let unit = word(end).map_or("", |t| t.key.as_str());
        q.kind = Kind::Money;
        match unit {
            "reais" | "real" => q.before += "R$ ",
            "dollars" | "dollar" | "bucks" => q.before += "$",
            // "2 milhões de dólares"
            _ if a.power >= 1e6 && lang.code != "en" => q.after = format!(" de {unit}"),
            _ => q.after = format!(" {unit}"),
        }
        if lang.is(unit, lang.cents) {
            q.value /= 100.0;
        } else if s[end].stop.is_none() && a.value.fract() == 0.0 {
            // "5 reais e 50 centavos"
            match cents(&s[end + 1..], a.value, lang) {
                Some(Ok((c, n))) => {
                    q.value += c / 100.0;
                    q.figure = format!("{}{}{c:02}", plain(a.value, lang.decimal_comma), lang.comma());
                    q.power = 1.0;
                    end += n;
                    // "1 euro 20" are "1.20 euros".
                    if lang.code != "pt" && matches!(unit, "euro" | "pound" | "peso") && q.value > 1.0 {
                        q.after.push('s');
                    }
                }
                Some(Err(n)) => return Read::Name(end + 1 + n - from),
                None => {}
            }
        }
        return done(q, end + 1);
    }
    // "Un trinta y ocho por ciento": what was before the "y" was heard wrong, and nobody knows how much it is.
    let rest = !a.digits && a.value < 10.0 && lang.code != "en";
    let and = |i: usize| s[i].stop.is_none() && lang.is(&s[i].key, lang.and);
    let and = and(from) || from > 0 && and(from - 1);
    if rest && and && is(end, "por") && is(end + 1, "cento|ciento") {
        return Read::Name(end + 2 - from);
    }
    // "Eu ganho 2 mil e 5 por cento de comissão" is an amount and a share.
    let percent = is(end, "por|per") && is(end + 1, "cento|ciento|cent") || is(end, "percent|porcento");
    if percent && a.parts > 1 && a.value >= 1000.0 && a.value % 100.0 != 0.0 {
        return Read::Name(end + 1 + usize::from(is(end, "por|per")) - from);
    }
    if is(end, "por|per") && is(end + 1, "cento|ciento|cent") {
        (q.kind, q.after) = (Kind::Percent, "%".into());
        return done(q, end + 2);
    }
    if is(end, "percent|porcento") {
        (q.kind, q.after) = (Kind::Percent, "%".into());
        return done(q, end + 1);
    }
    let unit = word(end);
    // "3 vezes e meia", "72 quilos e meio"
    let and_half = |q: Quantity, end: usize| match half(&s[end..], lang).filter(|_| s[end - 1].stop.is_none())
    {
        Some(n) => {
            let words: Vec<&str> = s[end..end + n].iter().map(|t| t.text.as_str()).collect();
            let (value, after) = (q.value + 0.5, format!("{} {}", q.after, words.join(" ")));
            done(Quantity { value, after, ..q }, end + n)
        }
        None => done(q, end),
    };
    if is(end, lang.times) {
        (q.kind, q.after) = (Kind::Times, format!(" {}", s[end].text));
        return and_half(q, end + 1);
    }
    // "Já falei um milhão de vezes"
    if !a.digits && is(end, "de") && is(end + 1, "vezes|veces|coisas|cosas") {
        return Read::Word;
    }
    // "às 7", "dia 5", "versão 2", "Excel 2013". The first word has a capital letter whatever it is.
    let after: Vec<&str> = (end..end + 2).map_while(word).map(|t| t.key.as_str()).collect();
    let of_them = takes(OF_THEM, &after).is_some();
    let named = from
        .checked_sub(1)
        .filter(|i| s[*i].stop.is_none() && !of_them)
        .is_some_and(|i| {
            lang.is(&s[i].key, lang.numbered) || i > 0 && s[i].text.starts_with(char::is_uppercase)
        });
    let thing = unit.filter(|t| {
        // "7 falham", "15 andar": what is counted is said in the plural.
        let one = a.value.fract() != 0.0 || a.value < 2.0;
        let many = lang.code == "en" || t.key.ends_with('s') || one;
        let named = t.key.chars().count() >= 3 && many || measure(&t.key).is_some();
        // "Everyone between 18 and 25 pays", "we sold 40 yesterday"
        let does = lang.is(&t.key, DOES) || lang.is(&t.key, WHEN);
        // "Only 12 answered", but not "40 armed guards".
        let noun = word(end + 1).is_some_and(|n| goes_before(t, n, one, lang));
        let does = does || lang.code == "en" && t.key.ends_with("ed") && !noun;
        named
            && !does
            && !t.is_number()
            && !lang.is_weak(&t.key)
            && lang.is_thing(&t.key)
            && !lang.counts(&t.key)
    });
    let plainly = a.power == 1.0 && !q.figure.contains(['.', ',']) || a.parts > 1 && !a.digits;
    if plainly && a.value.fract() == 0.0 && (1900.0..2100.0).contains(&a.value) {
        // "2000 clientes"
        let round = thing.is_some() && a.value % 100.0 == 0.0 && !named;
        if !round {
            return Read::Year(end - from);
        }
    }
    // "Em novembro de 30"
    let of_month = from >= 2
        && s[from - 1].stop.is_none()
        && lang.is(&s[from - 1].key, "de")
        && lang.is(&s[from - 2].key, lang.months);
    if of_month && a.power == 1.0 && a.value < 100.0 && thing.is_none() && !is(end, lang.time) {
        return Read::Year(end - from);
    }
    // One after the other they are a phone, a code, or somebody who counts.
    if word(end).is_some_and(|t| t.is_number() || lang.counts(&t.key)) {
        while word(end).is_some_and(|t| t.is_number() || lang.counts(&t.key)) {
            end += 1;
        }
        return Read::Name(end - from);
    }
    // "7 da manhã"
    let part = "manhã|tarde|noite|madrugada|mañana|noche|morning|afternoon|evening";
    let of_day = |i: usize| is(i, "da|de|in") && (is(i + 1, part) || is(i + 1, "la|the") && is(i + 2, part));
    // "Até 11 e 59 da noite"
    if is(end, "e|y") && of_day(end + 2) {
        return Read::Name(end + 2 - from);
    }
    let hour = of_day(end) || is(end, "am|pm|oclock");
    let of_a_month = is(end, "de|of") && is(end + 1, lang.months);
    if of_a_month || hour || is(end, lang.months) || named && !is(end, lang.time) {
        return Read::Name(end - from);
    }
    if is(end, lang.time) {
        (q.kind, q.after) = (Kind::Time, format!(" {}", s[end].text));
        end += 1;
        // "10 dias úteis", "6 years old"
        if is(end, OF_A_KIND) || lang.code == "en" && is(end, "old") {
            q.after = format!("{} {}", q.after, s[end].text);
            end += 1;
        }
        // "2 horas e meia", "1 hora e 30 minutos"
        let unit = &s[end - 1].key;
        let more = rest_of_time(&s[end..], unit, lang).filter(|_| s[end - 1].stop.is_none());
        if let Some((more, n)) = more {
            q.value += more;
            for t in &s[end..end + n] {
                q.after = format!("{} {}", q.after, t.text);
            }
            end += n;
        }
        return done(q, end);
    }
    match thing {
        Some(t) => {
            (q.kind, q.after) = (Kind::Thing, format!(" {}", t.text));
            if measure(&t.key).is_some() {
                if is(end + 1, OF_A_KIND) {
                    q.after = format!("{} {}", q.after, s[end + 1].text);
                    return done(q, end + 2);
                }
                return and_half(q, end + 1);
            }
            // "50 push ups"
            if lang.code == "en" && is(end + 1, "ups|ins|outs|offs|downs") {
                q.after = format!("{} {}", q.after, s[end + 1].text);
                return done(q, end + 2);
            }
            // "10 maiores bancos", "40 happy customers"
            let one = a.value.fract() == 0.0 && a.value < 2.0;
            let noun = word(end + 1).filter(|n| goes_before(t, n, one, lang));
            if let Some(n) = noun {
                q.after = format!("{} {}", q.after, n.text);
            }
            done(q, end + 1 + usize::from(noun.is_some()))
        }
        None if costs => {
            (q.kind, q.before) = (Kind::Money, sign(lang.currency));
            done(q, end)
        }
        // In words only what is said to be something: "cinco" alone is as often a figure of speech. But
        // "entre diez y quince mil" are two amounts.
        None if a.digits || a.parts > 1 || a.power > 1.0 || a.value.fract() != 0.0 || of_every(end) => {
            done(q, end)
        }
        None if from > 0
            && s[from - 1].stop.is_none()
            && lang.is(&s[from - 1].key, "entre|between")
            && is(end, lang.and)
            && word(end + 1).is_some()
            && amount(&s[end + 1..], lang).is_some() =>
        {
            done(q, end)
        }
        None => Read::Word,
    }
}
const WHEN: &str = "yesterday|today|tomorrow|tonight|twice|once|again|altogether|ontem|amanhã|ayer|mañana";
/// After a number, these are not what is counted.
const DOES: &str =
    "pays|costs|gets|needs|takes|makes|goes|comes|means|lets|gives|says|has|does|wants|saves|came|went|got|\
     had|made|paid|said|took|told|won|lost|sold|bought|did|were|knew|saw|gave|ran|chose|broke|became|began|\
     delas|deles";
/// Whether `t` only says how the things `n` are: "maiores" in "10 maiores bancos". `one`: there is only one.
fn goes_before(t: &Tok, n: &Tok, one: bool, lang: &Lang) -> bool {
    const HOW: &str =
        "maiores|melhores|piores|principais|primeiros|primeiras|últimos|últimas|novos|novas|grandes|\
         pequenos|pequenas|outros|outras|biggest|largest|best|worst|main|first|last|next|new|big|small|\
         other|mejores|mayores|peores|principales|primeros|primeras|nuevos|nuevas|pequeños|pequeñas|otros|\
         otras";
    let thing =
        n.key.chars().count() >= 4 && !n.is_number() && !lang.is_weak(&n.key) && lang.is_thing(&n.key);
    let plural = |k: &str| k.ends_with('s') && !k.ends_with("ss");
    // In English every one of them goes before, and only the thing itself is in the plural. "Square feet" are
    // measured.
    let many = plural(&n.key) || measure(&n.key).is_some();
    let english = lang.code == "en" && !plural(&t.key) && many && measure(&t.key).is_none();
    // "1 car gets stolen", and "14 hidden costs"
    thing && (lang.is(&t.key, HOW) || english && !(one && lang.is(&n.key, DOES)))
}
fn below(sign: &str) -> bool {
    sign.starts_with(['-', '−'])
}

/// "E 50 centavos", "e 50" at the end of a clause, "2 reais e 50 o quilo", "1 euro 20 a liter", after
/// `price`: how many, and how many words they take. `Err`, with these words, when they may be the price of
/// something else: "15 reais e 10 a barba".
fn cents(s: &[&Tok], price: f64, lang: &Lang) -> Option<Result<(f64, usize), usize>> {
    const EACH: &str = "o|os|as|cada|el|la|al|a|per|each";
    const SOLD: &str = "quilo|kilo|kg|grama|gramo|litro|metro|km|quilômetro|kilómetro|unidade|unidad|hora|\
                        minuto|dia|día|semana|mês|mes|dúzia|docena|pacote|paquete|caixa|caja|par|peça|pieza|\
                        copo|vaso|lata|saco|pedaço|pedazo|fatia|porção|porción|cento|folha|hoja|página|\
                        pessoa|persona";
    /// "A taça custa 15 reais e 60 a garrafa", but "3 reais e 29 a garrafa".
    const BOXED: &str = "garrafa|garrafinha|barra|bandeja|caixinha|pote|frasco|rolo|tubo|xícara|cafezinho|\
                         latinha|sachê|botella|cajita|bote|rollo|taza|bolsa";
    /// "Meia hora custa 50 reais e 90 a hora", but "69 reais e 90 o quilo".
    const WEIGHED: &str = "quilo|kilo|kg|grama|gramo|litro|metro|dúzia|docena|cento";
    let first = s.first()?;
    let joins = |k: &str| first.stop.is_none() && first.key == k;
    let con = lang.code == "es" && joins("con");
    let and = usize::from(con || lang.and.split('|').any(joins));
    let a = amount(s.get(and..)?, lang)?.ok()?;
    let n = and + a.n;
    let last = s[n - 1].stop.is_some() || s.len() == n;
    let named = !last && lang.is(&s[n].key, lang.cents);
    let each = !last && lang.is(&s[n].key, EACH);
    let fine = a.value.fract() == 0.0 && a.value < 100.0;
    // But "10 dollars and 20 a month", "50 reais e 20 a entrega" and "18 reais e 12 a entrega" are two prices.
    let thing = |list: &str| s.get(n + 1).is_some_and(|t| lang.is(&t.key, list));
    let unit = each && (lang.is(&s[n].key, "cada") || thing(SOLD));
    // How a shop ends a price: "69 reais e 90 o quilo".
    let nine = a.value % 10.0 == 9.0;
    let ends = nine || a.value >= 90.0;
    let boxed = nine && price < 10.0 && a.value > 9.0 * price && thing(BOXED);
    let sold = unit && price < 20.0 || each && (ends && thing(WEIGHED) || boxed);
    // "A matrícula custa 100 reais e 90 a hora": no shop ends a price like that.
    let apart = price >= 20.0 && price % 10.0 == 0.0;
    let said = match (and, lang.code) {
        (0, "pt") => false,
        (0, _) => a.power == 1.0 && (last || each),
        (_, "en") => last,
        _ => last || each && con || sold,
    };
    if !fine || !named && a.value < 10.0 {
        return None;
    }
    if named || said {
        return Some(Ok((a.value, n + usize::from(named))));
    }
    let doubt = price < 20.0 || !apart && (unit || ends);
    (and == 1 && lang.code != "en" && each && doubt).then_some(Err(n))
}
/// "E meia", "e 30 minutos" after "2 horas": how much of that unit, and how many words.
fn rest_of_time(s: &[&Tok], unit: &str, lang: &Lang) -> Option<(f64, usize)> {
    if let Some(n) = half(s, lang) {
        return Some((0.5, n));
    }
    let and = usize::from(lang.is(&s.first().filter(|t| t.stop.is_none())?.key, lang.and));
    let a = amount(&s[and..], lang)?.ok()?;
    let n = and + a.n;
    let of = s
        .get(n)
        .filter(|t| s[n - 1].stop.is_none() && lang.is(&t.key, lang.time))?;
    let part = seconds(&of.key)? / seconds(unit)?;
    (part < 1.0 && a.value * part < 1.0).then_some((a.value * part, n + 1))
}
/// How long a unit of time is.
fn seconds(unit: &str) -> Option<f64> {
    const LONG: [(&str, f64); 8] = [
        ("mil|ms", 0.001),
        ("seg|sec", 1.0),
        ("min", 60.0),
        ("hor|hou", 3600.0),
        ("dia|día|day|noi|noc|nig", 86400.0),
        ("sem|wee", 604_800.0),
        ("mes|mês|mon", 2_629_746.0),
        ("ano|año|yea", 31_556_952.0),
    ];
    let begins = |list: &str| list.split('|').any(|w| unit.starts_with(w));
    LONG.iter().find(|(list, _)| begins(list)).map(|x| x.1)
}
/// "E meia", "and a half".
fn half(s: &[&Tok], lang: &Lang) -> Option<usize> {
    let is = |i: usize, list: &str| {
        s.get(i).is_some_and(|t| lang.is(&t.key, list)) && (i == 0 || s[i - 1].stop.is_none())
    };
    let at = 1 + usize::from(is(0, lang.and) && is(1, "a"));
    // "40 seconds, and half of that was me talking"
    let another = at == 1 && is(2, "of");
    (is(0, lang.and) && is(at, lang.half) && !another).then_some(at + 1)
}

/// A number of one word or of several: "2.500", "23 mil", "dois mil e quinhentos", "2 milhões e meio".
struct Amount {
    value: f64,
    /// In figures, with the word of its power when that is how it was said and it reads well.
    figure: String,
    power: f64,
    /// How many words it takes, and of how many parts it is the sum.
    n: usize,
    parts: usize,
    /// It was written in figures.
    digits: bool,
    /// Only "mil", which is also a way of speaking: "mil coisas".
    loose: bool,
}
impl Amount {
    fn one() -> Self {
        Self {
            value: 1.0,
            figure: "1".into(),
            power: 1.0,
            n: 1,
            parts: 1,
            digits: false,
            loose: false,
        }
    }
}
/// What is said before a word like "mil".
struct Group {
    value: f64,
    figure: String,
    n: usize,
    digits: bool,
    /// "10k"
    power: f64,
}

/// The number with which `s` begins. `Err`, with how many words it takes, when it cannot be written down, so
/// that nobody takes a part of it for the whole: "vinte e poucos".
fn amount(s: &[&Tok], lang: &Lang) -> Option<Result<Amount, usize>> {
    let word = |i: usize| s.get(i).filter(|_| i == 0 || s[i - 1].stop.is_none()).copied();
    let is = |i: usize, list: &str| word(i).is_some_and(|t| lang.is(&t.key, list));
    let power_at = |i: usize| word(i).and_then(|t| Some((t.text.as_str(), power(&t.key)?)));
    let half_at = |i: usize| word(i).and_then(|_| half(&s[i..], lang));
    // "Meio milhão", "half a million"
    let at = 1 + usize::from(is(1, "a"));
    if let Some((_, size)) = power_at(at).filter(|p| is(0, lang.half) && p.1 == 1e6) {
        let value = size / 2.0;
        let (figure, power) = if lang.code == "en" {
            (plain(value, lang.decimal_comma), 1.0)
        } else {
            ("500 mil".into(), 1e3)
        };
        return Some(Ok(Amount {
            value,
            figure,
            power,
            n: at + 1,
            ..Amount::one()
        }));
    }
    let (mut value, mut n, mut parts, mut digits) = (0.0, 0, 0, false);
    // The next part has to be smaller than this.
    let mut least = f64::INFINITY;
    let mut first: Option<(Group, Option<(&str, f64)>)> = None;
    let mut from = 0;
    while let Some(mut g) = word(from).and_then(|_| group(&s[from..], parts == 0, lang)) {
        let mut at = from + g.n;
        if parts == 0 && g.power == 1.0 && g.n > 0 {
            if is(at, lang.point) {
                if let Some((tail, m)) = decimals(&s[at + 1..], lang).filter(|_| word(at + 1).is_some()) {
                    // "Três ponto doze" is a version, and so is what has two of them.
                    let dotted = is(at, "ponto") || is(at + 1 + m, lang.point);
                    at += 1 + m;
                    if dotted {
                        while is(at, lang.point) && word(at + 1).is_some() {
                            at += 1 + decimals(&s[at + 1..], lang).map_or(1, |d| d.1);
                        }
                        return Some(Err(at));
                    }
                    g.value = format!("{}.{tail}", g.value).parse().ok()?;
                    g.figure = format!("{}{}{tail}", g.figure, lang.comma());
                }
            } else if let Some(m) = half_at(at).filter(|_| g.value.fract() == 0.0) {
                // "Two and a half million", "2 e meio por cento"
                at += m;
                g.value += 0.5;
                g.figure = format!("{}{}5", g.figure, lang.comma());
            }
        }
        let by = power_at(at).filter(|_| g.power == 1.0);
        let size = by.map_or(1.0, |b| b.1);
        if g.value * size >= least {
            break;
        }
        value += g.value * size;
        digits |= g.digits;
        parts += 1;
        n = at + usize::from(by.is_some());
        least = size;
        first.get_or_insert((g, by));
        if size == 1.0 {
            break;
        }
        // "2 milhões e meio"
        if let Some(m) = half_at(n) {
            value += size / 2.0;
            parts += 1;
            n += m;
            least = 1.0;
            break;
        }
        from = n + usize::from(is(n, lang.and));
    }
    let (g, by) = first?;
    // "20 e poucos", "20 something", and "2 mil e um" may be 2001 or one more thing.
    let and = usize::from(is(n, lang.and));
    let some = is(n + and, lang.some) && (and == 1 || lang.code == "en");
    let another = || is(n + 1, lang.one) && !is(n + 1, "a|an");
    if some || and == 1 && least > 1.0 && another() {
        return Some(Err(n + and + 1));
    }
    let loose = g.n == 0 && parts == 1;
    let (figure, power) = match by {
        // "10 thousand" is always "10,000".
        Some((_, by)) if parts == 1 && g.n > 0 && lang.code == "en" && by < 1e6 => {
            (plain(value, lang.decimal_comma), by)
        }
        Some((w, by)) if parts == 1 && g.n > 0 => (format!("{} {w}", g.figure), by),
        Some(_) => written(value, by, lang),
        None => (g.figure, g.power),
    };
    Some(Ok(Amount {
        value,
        figure,
        power,
        n,
        parts,
        digits,
        loose,
    }))
}
/// "38", "38,5"
fn decimal(value: f64, lang: &Lang) -> String {
    let s = format!("{value:.2}");
    s.trim_end_matches('0')
        .trim_end_matches('.')
        .replace('.', lang.comma())
}
/// "30 e 8", "trinta e 8", "100 e 50": what a recogniser sometimes makes of one number, though it may also be two
/// ("notas de 20 e 5 reais"). The sum, and how many words it takes.
fn in_two(s: &[&Tok], lang: &Lang) -> Option<(f64, usize)> {
    if lang.code == "en" {
        return None;
    }
    // How many words, and whether it is in figures.
    let part = |s: &[&Tok]| -> Option<(f64, usize, bool)> {
        let t = s.first()?;
        let figures = t.text.strip_suffix('%').unwrap_or(&t.text);
        if figures.len() <= 5 && !figures.is_empty() && figures.bytes().all(|b| b.is_ascii_digit()) {
            return Some((figures.parse().ok()?, 1, true));
        }
        let (value, n) = lang
            .in_words(s)
            .or_else(|| lang.is(&t.key, lang.one).then_some((1.0, 1)))?;
        Some((value, n, false))
    };
    // "30 e 8,5%"
    let tenths = |s: &[&Tok]| {
        let f = number(&s.first()?.text, lang)?;
        (f.before.is_empty() && f.value < 10.0 && f.value.fract() != 0.0).then_some((f.value, 1, true))
    };
    let (a, n, written) = part(s)?;
    let and = s.get(n).filter(|t| lang.is(&t.key, lang.and))?;
    let goes_on = s[n - 1].stop.is_none() && !s[n - 1].text.ends_with('%') && and.stop.is_none();
    let rest = s.get(n + 1..).filter(|_| goes_on)?;
    let (b, m, too) = part(rest).or_else(|| tenths(rest))?;
    let fits = |ten: f64| a % ten == 0.0 && b >= 1.0 && b < ten;
    let one = match a {
        20.0..100.0 => fits(10.0),
        100.0..1000.0 => fits(100.0),
        _ => a >= 1000.0 && fits(1000.0),
    };
    (one && (written || too)).then_some((a + b, n + 1 + m))
}
/// `first`: a sign or a currency may come before it.
fn group(s: &[&Tok], first: bool, lang: &Lang) -> Option<Group> {
    let t = s.first()?;
    if t.is_number() {
        let f = number(&t.text, lang).filter(|f| first || f.before.is_empty())?;
        let power = match f.after {
            "" => 1.0,
            "k" | "K" => 1e3,
            "M" if lang.code == "en" => 1e6,
            "B" if lang.code == "en" => 1e9,
            _ => return None,
        };
        return Some(Group {
            value: f.value * power,
            figure: format!("{}{}", f.digits, f.after),
            n: 1,
            digits: true,
            power,
        });
    }
    let said = |value: f64, n: usize| {
        Some(Group {
            value,
            figure: plain(value, lang.decimal_comma),
            n,
            digits: false,
            power: 1.0,
        })
    };
    if let Some((value, n)) = lang.in_words(s) {
        return said(value, n);
    }
    let next = |list: &str| t.stop.is_none() && s.get(1).is_some_and(|t| lang.is(&t.key, list));
    if t.key == "mil" {
        // Nobody says "um mil e duzentos".
        said(1.0, 0)
    } else if lang.is(&t.key, lang.zero) && next(lang.point) {
        said(0.0, 1)
    } else {
        let power = lang.is(&t.key, lang.one) && s.get(1).is_some_and(|t| power(&t.key).is_some());
        let more = t.key == "one" && first && is_more_than_one(&s[1..], lang);
        (t.stop.is_none() && (power || more))
            .then(|| said(1.0, 1))
            .flatten()
    }
}
/// "And a half million", "point two million", "point five percent" after "one". But not "at one point five
/// people left".
fn is_more_than_one(s: &[&Tok], lang: &Lang) -> bool {
    let point = s
        .first()
        .is_some_and(|t| lang.is(&t.key, lang.point) && t.stop.is_none());
    let end = if point {
        decimals(&s[1..], lang).map(|d| 1 + d.1)
    } else {
        half(s, lang)
    };
    let big = |t: &&Tok| power(&t.key).is_some() || t.key == "percent";
    end.is_some_and(|n| s[n - 1].stop.is_none() && s.get(n).is_some_and(big))
}
/// "Vinte e cinco", "zero five", "one four": the digits after the point, and how many words they take.
fn decimals(s: &[&Tok], lang: &Lang) -> Option<(String, usize)> {
    let (mut digits, mut n) = (String::new(), 0);
    while let Some(t) = s.get(n).filter(|_| n == 0 || s[n - 1].stop.is_none()) {
        if t.is_number() {
            let whole = t.text.chars().all(|c| c.is_ascii_digit()) && digits.is_empty() && t.text.len() <= 3;
            return whole.then(|| (t.text.clone(), 1));
        }
        if lang.is(&t.key, lang.zero) {
            digits.push('0');
            n += 1;
        } else if let Some((v, m)) = lang.in_words(&s[n..]).filter(|x| x.0 < 100.0) {
            digits += &format!("{v}");
            n += m;
            if v >= 10.0 {
                break;
            }
        } else if lang.is(&t.key, lang.one) && t.key != "a" {
            digits.push('1');
            n += 1;
        } else {
            break;
        }
    }
    (!digits.is_empty()).then_some((digits, n))
}
/// A number of several parts, and by how much the word in it multiplies: "2,5 milhões", "2.500".
fn written(value: f64, by: Option<(&str, f64)>, lang: &Lang) -> (String, f64) {
    if let Some((word, size)) = by.filter(|b| b.1 >= 1e6) {
        let some = format!("{:.2}", value / size);
        if some.parse::<f64>().is_ok_and(|s| (s * size - value).abs() < 1.0) {
            let some = some.trim_end_matches('0').trim_end_matches('.');
            // "Un millón y medio" is "1,5 millones".
            let word = if lang.code == "es" && word.ends_with("llón") {
                "millones"
            } else {
                word
            };
            return (format!("{} {word}", some.replace('.', lang.comma())), size);
        }
    }
    (plain(value, lang.decimal_comma), 1.0)
}

/// A word that is only a number: "3.12.1", "10h30", "a3f9" and "99999-0142" are the names of things.
fn number<'a>(text: &'a str, lang: &Lang) -> Option<Figure<'a>> {
    // In many countries "10,000" is ten thousand, though decimals have a comma too.
    let from = text.find(|c: char| c.is_ascii_digit())?;
    let grouped = |t: &str| {
        let t = t.trim_end_matches(|c: char| !c.is_ascii_digit());
        let mut parts = t.split(',');
        let first = parts.next().unwrap_or("");
        let three = |p: &str| p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit());
        t.contains(',') && (1..=3).contains(&first.len()) && !first.starts_with('0') && parts.all(three)
    };
    let comma = lang.decimal_comma && !(lang.code == "es" && grouped(&text[from..]));
    let f = Figure::of(text, comma)?;
    // "1.234,50", but not "3.12.1"
    let whole = f
        .digits
        .rsplit_once(if comma { ',' } else { '.' })
        .map_or(f.digits, |x| x.0);
    let threes = whole.split(['.', ',']).skip(1).all(|p| p.len() == 3);
    let odd = f.digits.split(['.', ',']).count() > 2 && !threes || f.digits.len() > 12 || !f.unit.is_empty();
    // "007" and "0142" are not amounts.
    let code = f.digits.len() > 1 && f.digits.starts_with('0') && !f.digits.contains(['.', ',']);
    (!odd && !code && f.value.is_finite()).then_some(f)
}

// ------------------------------------------------------------------------------- what somebody else writes

/// Whether every number written in `shown` was said, in figures or in words: all of it, and of the same thing.
/// In a language that is not known only the figures count.
pub fn numbers_were_said(shown: &str, said: &str, lang: &str) -> bool {
    let (shown, said) = (figures_alone(shown), figures_alone(said));
    // "½", "①"
    if shown
        .chars()
        .any(|c| c.is_numeric() && !c.is_ascii_digit() && !"²³".contains(c))
    {
        return false;
    }
    let same = |a: f64, b: f64| (a - b).abs() <= a.max(b) * 1e-9;
    let Some(lang) = super::lexicon::of(lang) else {
        let comma = !lang.starts_with("en");
        let said = figures(&said, comma);
        let mut shown = figures(&shown, comma).into_iter();
        return shown.all(|n| n == 1.0 || said.iter().any(|s| same(*s, n)));
    };
    // "O dobro" is a number too.
    const MULTIPLES: &str =
        "dobro|triplo|metade|dobrou|triplicou|double|doubled|triple|tripled|twice|half|halved|doble|duplicó|\
         triplicó|mitad";
    let keys = |text: &str| -> Vec<String> { text.split_whitespace().map(|w| Tok::written(w).key).collect() };
    let heard = keys(&said);
    if keys(&shown)
        .iter()
        .any(|k| lang.is(k, MULTIPLES) && !heard.contains(k))
    {
        return false;
    }
    let any = |list: &str| heard.iter().any(|k| lang.is(k, list));
    let sign = |told: &Told| match told.sign {
        '+' => said.contains('+') || any(lang.rises) || any(lang.added),
        '-' => said.contains(['-', '−']) || any(lang.falls) || any(lang.added) || any(lang.minus),
        _ => true,
    };
    let mut all = told(&said, lang);
    all.extend(prices(&said, lang));
    let known = |x: &Told| {
        let is = |s: &Told| match (x.value, s.value) {
            (Some(a), Some(b)) if same(a, b) => x.agrees(s, lang),
            _ => !x.name.is_empty() && x.name == s.name,
        };
        sign(x) && all.iter().any(is)
    };
    told(&shown, lang).iter().filter(|x| !x.in_passing).all(known)
}
/// "３８" is "38", and "10→90%", "80/20" and "10-15" are two numbers each.
fn figures_alone(text: &str) -> String {
    let chars: Vec<char> = text
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            '％' => '%',
            c => c,
        })
        .collect();
    let digit = |i: Option<usize>| i.and_then(|i| chars.get(i)).is_some_and(char::is_ascii_digit);
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let between =
            matches!(c, '-' | '–' | '/' | ':' | '×' | '·') && digit(i.checked_sub(1)) && digit(Some(i + 1));
        if between || "→>=<|()[]~≈⇒➜".contains(*c) {
            out.push(' ');
        } else {
            out.push(*c);
        }
    }
    out
}
/// The numbers in figures, each with the word that multiplies it: "23 mil".
fn figures(text: &str, decimal_comma: bool) -> Vec<f64> {
    let mut v = vec![];
    let mut rest = text;
    while let Some(from) = rest.find(|c: char| c.is_ascii_digit()) {
        rest = &rest[from..];
        // More digits than any amount has.
        let Some(f) = Figure::of(rest, decimal_comma) else {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || ".,".contains(c));
            v.push(f64::NAN);
            continue;
        };
        let next = if f.after.is_empty() { f.unit } else { f.after };
        let next = next.split_whitespace().next().unwrap_or("");
        let by = power(next.trim_matches(|c: char| !c.is_alphanumeric())).unwrap_or(1.0);
        v.push(f.value * by);
        rest = &rest[f.digits.len()..];
    }
    v
}

/// A number of a text.
struct Told {
    /// `None` when it is the name of something that is not an amount: "3.12.1".
    value: Option<f64>,
    kind: Kind,
    unit: String,
    /// How it is written, when somebody could take it for the name of something.
    name: String,
    sign: char,
    /// "Um", which is as often an article, and "segundo".
    in_passing: bool,
}
impl Told {
    /// Whether both may be of the same thing: "30%" is not "30 dias".
    fn agrees(&self, said: &Self, lang: &Lang) -> bool {
        use Kind::{Bare, Percent, Thing, Time};
        if said.in_passing && !matches!(self.kind, Bare | Thing) && self.kind != said.kind {
            return false;
        }
        match (self.kind, said.kind) {
            // "Meses" and "mês" begin alike once nobody looks at the accents.
            (Time, Time) => {
                let same = |a: &str, b: &str| a == b || seconds(a).is_some() && seconds(a) == seconds(b);
                same(&self.unit, &said.unit)
            }
            (Bare, _) | (_, Bare) => true,
            // "38 pontos percentuais"
            (Percent, Thing) | (Thing, Percent) => lang.is(&self.unit, "pontos|points|puntos"),
            (a, b) => a == b,
        }
    }
}
fn told(text: &str, lang: &Lang) -> Vec<Told> {
    let mut words: Vec<Tok> = vec![];
    for line in text.lines() {
        words.extend(line.split_whitespace().map(Tok::written));
        if let Some(last) = words.last_mut().filter(|t| t.stop == Stop::None) {
            last.stop = Stop::Comma;
        }
    }
    let w: Vec<&Tok> = words.iter().collect();
    let sign = |t: &Tok| {
        t.text
            .chars()
            .next()
            .map_or(' ', |c| if c == '−' { '-' } else { c })
    };
    let of = |value: Option<f64>, kind: Kind, unit: &str| Told {
        value: value.map(f64::abs),
        kind,
        unit: unit.split(' ').next().unwrap_or("").to_lowercase(),
        name: String::new(),
        sign: ' ',
        in_passing: false,
    };
    let mut v = vec![];
    let mut i = 0;
    while i < w.len() {
        match read(&w, i, false, lang) {
            Read::Quantity(q) => {
                v.push(Told {
                    sign: q.before.chars().next().unwrap_or(' '),
                    ..of(Some(q.value), q.kind, q.unit())
                });
                i = q.words.end;
            }
            // Each of them by itself, as it is written.
            Read::Name(n) | Read::Year(n) => {
                let all = amount(&w[i..], lang).and_then(Result::ok);
                if let Some(a) = all.filter(|a| a.n > 1 || !a.digits) {
                    v.push(of(Some(a.value), Kind::Bare, ""));
                }
                for t in w[i..i + n].iter().filter(|t| t.is_number()) {
                    let f = number(&t.text, lang);
                    let kind = match f.as_ref().map_or("", |f| f.after) {
                        "%" => Kind::Percent,
                        "x" | "X" => Kind::Times,
                        _ => Kind::Bare,
                    };
                    v.push(Told {
                        name: t.key.clone(),
                        sign: sign(t),
                        ..of(f.map(|f| f.value), kind, "")
                    });
                }
                i += n;
            }
            Read::Word => {
                if let Some(Ok(a)) = amount(&w[i..], lang) {
                    v.push(of(Some(a.value), Kind::Bare, ""));
                    i += a.n.max(1);
                    continue;
                }
                let next = w
                    .get(i + 1)
                    .filter(|_| w[i].stop.is_none())
                    .map_or("", |t| t.key.as_str());
                let kind = if lang.is(next, "por|per|percent|porcento") {
                    Kind::Percent
                } else if lang.is(next, lang.money) {
                    Kind::Money
                } else if lang.is(next, "vez|time") {
                    Kind::Times
                } else if lang.is(next, lang.time) {
                    Kind::Time
                } else {
                    Kind::Thing
                };
                let nth = lang.ordinals.iter().position(|o| lang.is(&w[i].key, o));
                let value = if lang.is(&w[i].key, lang.one) {
                    Some(0)
                } else {
                    nth
                };
                if let Some(n) = value {
                    v.push(Told {
                        in_passing: true,
                        ..of(Some(n as f64 + 1.0), kind, next)
                    });
                }
                i += 1;
            }
        }
    }
    v
}
/// "2 e 35" is 2,35 when it is a price, and here nobody has to know that it is one.
fn prices(text: &str, lang: &Lang) -> Vec<Told> {
    let words: Vec<Tok> = text.split_whitespace().map(Tok::written).collect();
    let price = |w: &[Tok]| {
        let two = w[2].key.len() == 2 && lang.is(&w[1].key, lang.and);
        let cents = w[2].key.parse::<u8>().ok().filter(|_| two)?;
        Some(Told {
            value: Some(w[0].key.parse::<u32>().ok()? as f64 + cents as f64 / 100.0),
            kind: Kind::Money,
            unit: String::new(),
            name: String::new(),
            sign: ' ',
            in_passing: false,
        })
    };
    words.windows(3).filter_map(price).collect()
}
