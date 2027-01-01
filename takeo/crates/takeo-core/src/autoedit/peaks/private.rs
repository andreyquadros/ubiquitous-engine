//! What nobody wants in big letters: a password, the code that has just arrived, the number of a card or of a
//! document. Whoever records may not even notice that they said it, and a highlight would hold it in front of
//! everybody. Here a doubt is enough to leave it out: in the captions it goes by, and they can be corrected.
//!
//! Nobody can list what people choose for a password, but what is said *of* one is said with few words. So it
//! goes the other way around: beside the name of a password, whatever is not among those words (`known`) is
//! taken for it. And a number is of somebody, or opens something, when it counts nothing.

mod beside;
mod cues;
mod known;
mod lists;
mod numbers;
mod written;

use super::words::{Sentence, Stop, Tok};
use crate::time::TimeRange;
use known::{describes, is, is_known, is_small, is_verb, FIELDS};
use lists::*;
use numbers::is_a_coupon;
use std::ops::Range;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// As many digits as a phone, a card or a document has. A year and an hour have fewer.
const LONG: usize = 8;

/// Whether a text tells one of these, in one of its lines or in all of them together. In any language that the
/// finder knows.
pub fn tells_a_secret(text: &str) -> bool {
    let mut all = vec![text.to_owned()];
    for line in text.lines() {
        all.push(String::new());
        for w in line.split_whitespace() {
            // "Qual é a senha? Girassol."
            if all.last().is_some_and(|s| s.ends_with(['.', '?', '!', '…'])) {
                all.push(String::new());
            }
            if let Some(s) = all.last_mut() {
                *s += if s.is_empty() { "" } else { " " };
                *s += w;
            }
        }
    }
    all.retain(|s| !s.is_empty());
    let parts = all.get(1..).unwrap_or_default();
    all.first()
        .is_some_and(|s| tell_secrets(std::slice::from_ref(s))[0])
        || tell_secrets(parts).contains(&true)
}
/// Which of the sentences of a video tell one of these: one may ask for it, and the next one answer.
pub fn tell_secrets(all: &[String]) -> Vec<bool> {
    let words: Vec<Vec<Tok>> = all
        .iter()
        .map(|s| s.split_whitespace().map(Tok::written).collect())
        .collect();
    let asks = |w: &Vec<Tok>| w.last().is_some_and(|t| t.stop == Stop::Question);
    or_all(all.len(), || {
        hidden(words.iter().map(|w| (w.iter().collect(), asks(w))).collect())
    })
}
/// What `f` hides, or everything if it fails: what nobody thought of is not shown.
fn or_all(n: usize, f: impl FnOnce() -> Vec<bool>) -> Vec<bool> {
    let made = catch_unwind(AssertUnwindSafe(f));
    debug_assert!(made.is_ok(), "nobody can tell whether a secret is said");
    made.unwrap_or_else(|_| vec![true; n])
}
/// When something that must not be shown is said in the video.
pub fn secrets(all: &[Sentence]) -> Vec<TimeRange> {
    let mut hide = hidden(all.iter().map(|s| (s.words.clone(), s.asked)).collect());
    // "La tarjeta termina en 4821 | y vence en agosto del 29"
    let half = |i: usize| i > 0 && all[i].halves.0;
    for i in 1..all.len() {
        hide[i] |= half(i) && hide[i - 1];
    }
    for i in (1..all.len()).rev() {
        hide[i - 1] |= half(i) && hide[i];
    }
    let time = |s: &Sentence| {
        Some(TimeRange::new(
            s.words.first()?.out.start,
            s.words.last()?.out.end,
        ))
    };
    all.iter()
        .zip(hide)
        .filter(|x| x.1)
        .filter_map(|x| time(x.0))
        .collect()
}

/// What a sentence, or the ones around it, speak of: something that opens, so that a number may be what opens
/// it, and so may be words that nobody expects.
#[derive(Clone, Copy, Default)]
struct Near {
    digits: bool,
    words: bool,
}
impl Near {
    fn or(self, o: Near) -> Near {
        Near {
            digits: self.digits || o.digits,
            words: self.words || o.words,
        }
    }
}

/// What a number says.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    /// Nothing is counted by it: "4482".
    Nothing,
    /// It says itself that it is how much there is of something: "R$ 50", "90%", "2 mil".
    Amount,
    /// "4482 pessoas", "8 caracteres"
    Things,
    /// "312 mendes", "4482 certinho"
    Unknown,
}
/// A number as it was said, in figures or in words.
struct Number {
    at: Range<usize>,
    /// As somebody would type it.
    digits: String,
    of: Of,
    /// It may be a row of digits that was written like an amount: "12.345.678".
    grouped: bool,
    /// Nothing but digits and what parts them: "4,482", "48-21", "14:03".
    plain: bool,
}
impl Number {
    fn value(&self) -> u64 {
        self.digits.parse().unwrap_or(u64::MAX)
    }
    fn is_year(&self) -> bool {
        self.digits.len() == 4 && (self.digits.starts_with("19") || self.digits.starts_with("20"))
    }
}

/// The words of a sentence, and the numbers in them.
struct Said<'a> {
    w: Vec<&'a Tok>,
    numbers: Vec<Number>,
    /// Which of the words are said of passwords.
    known: Vec<bool>,
    english: bool,
    /// It is a question, also with a "né?" at the end.
    asked: bool,
    /// What comes next says that it is for who buys: "use the code SAVE20 | at checkout".
    bought: bool,
    /// Here or beside it something is said of what opens something.
    opens: bool,
}
impl<'a> Said<'a> {
    fn new((w, asked): (Vec<&'a Tok>, bool)) -> Self {
        const ENGLISH: &str = "the|its|is|and|with|to|it|you|my|of|this|that|are|was|we|i|your|thats|dont";
        const SAID: [&str; 6] = [IS, BECOMES, TURNED, PUTS, TYPES, ENTERS];
        let known = |t: &&Tok| is_known(&t.key) || is(&t.key, FIELDS) || SAID.iter().any(|l| is(&t.key, l));
        let mut s = Self {
            known: w.iter().map(known).collect(),
            w,
            numbers: vec![],
            english: false,
            asked,
            bought: false,
            opens: false,
        };
        s.numbers = s.find_numbers();
        s.english = s.any(ENGLISH);
        s
    }
    fn len(&self) -> usize {
        self.w.len()
    }
    fn key(&self, i: usize) -> &str {
        self.w.get(i).map_or("", |t| t.key.as_str())
    }
    fn is(&self, i: usize, list: &str) -> bool {
        self.w.get(i).is_some_and(|t| is(&t.key, list))
    }
    /// The word `n` words before word `i`.
    fn before(&self, i: usize, n: usize, list: &str) -> bool {
        i >= n && self.is(i - n, list)
    }
    fn has(&self, r: Range<usize>, list: &str) -> bool {
        r.into_iter().any(|i| self.is(i, list))
    }
    fn any(&self, list: &str) -> bool {
        self.has(0..self.len(), list)
    }
    /// Whether something else begins after word `i`: a comma, a full stop or a silence.
    fn stops(&self, i: usize) -> bool {
        let next = self.w.get(i + 1);
        self.w
            .get(i)
            .is_none_or(|t| t.stop != Stop::None || next.is_none_or(|n| n.part != t.part))
    }
    /// The words around word `i` where nothing else begins.
    fn start(&self, i: usize) -> usize {
        (0..i.min(self.len()))
            .rev()
            .find(|j| self.stops(*j))
            .map_or(0, |j| j + 1)
    }
    fn end(&self, i: usize) -> usize {
        (i..self.len())
            .find(|j| self.stops(*j))
            .map_or(self.len(), |j| j + 1)
    }
    fn pieces(&self) -> Vec<Range<usize>> {
        let mut v = vec![];
        let mut i = 0;
        while i < self.len() {
            v.push(i..self.end(i));
            i = self.end(i);
        }
        v
    }
    fn number(&self, i: usize) -> Option<&Number> {
        self.numbers.iter().find(|n| n.at.contains(&i))
    }
    /// Numbers of two digits or more that count nothing.
    fn bare(&self, r: Range<usize>) -> impl Iterator<Item = &Number> {
        let inside = move |n: &&Number| r.start <= n.at.start && n.at.end <= r.end;
        self.numbers
            .iter()
            .filter(inside)
            .filter(|n| n.of == Of::Nothing && n.digits.len() > 1 || self.is_a_row(n))
    }
    /// "1.234", "12/05/1990": written like an amount or a date, and it counts nothing.
    fn is_a_row(&self, n: &Number) -> bool {
        let long = n.grouped || n.plain && n.digits.len() > 3;
        long && n.of == Of::Amount && self.counted(&self.numbers, n.at.end) == Of::Nothing
    }
    /// A word that nobody says of a password, nor praises: "jabuticaba", "tiger".
    fn is_odd(&self, i: usize) -> bool {
        self.strange(i) && !is_abstract(self.key(i))
    }
    /// Whether word `i` is of what nobody says of a password.
    fn strange(&self, i: usize) -> bool {
        self.known.get(i).is_some_and(|known| !known) && self.number(i).is_none()
    }
    fn is_an_act(&self, i: usize) -> bool {
        is_an_act(self.key(i), self.english)
    }
    /// A name. The first word of a sentence is one when it stands by itself: "Notion é…", but not "Luna llena
    /// es…".
    fn capital(&self, i: usize) -> bool {
        let lower = |i: usize| self.w[i].text.starts_with(char::is_lowercase);
        if i >= self.len() {
            return false;
        }
        let first = i == 0 || self.w[i - 1].stop.ends();
        let goes_on = first
            && !self.stops(i)
            && lower(i + 1)
            && (self.strange(i + 1) || describes(self.key(i + 1)) && !is_small(self.key(i + 1)));
        self.w[i].text.starts_with(char::is_uppercase) && !goes_on
    }

    /// Whether a secret is told, or may be. `around`: what the sentences around it speak of.
    fn tells(&self, around: Near) -> bool {
        let near = self.near().or(around);
        self.has_a_code(near)
            || self.is_written(near)
            || self.is_personal()
            || self.logs_in(near.words)
            || self.has_a_number_beside(near.words)
            || self.types(near.words)
            || (0..self.len()).any(|i| self.is_said_after(i) || self.is_said_before(i) || self.is_put(i))
            || self.is_told_as_it()
            || self.is_the_same_one()
            || self.is_said_where_it_opens()
            || self.is_the_answer()
            || self.is_for_everything()
            || self.is_made_up()
            || self.is_above_or_below()
            || self.says_the_words()
            || self.lists_them()
    }
    fn near(&self) -> Near {
        let words = self.has_a_password();
        let words = words || self.enters() || self.any("campos|fields") && self.any(TYPES);
        Near {
            digits: words || self.has_a_key() && !self.is_offered(),
            words,
        }
    }
    fn has_a_password(&self) -> bool {
        (0..self.len()).any(|i| self.is(i, PASSWORD) || self.is(i, LOCKS) || self.is_open(i))
    }
    fn has_a_key(&self) -> bool {
        (0..self.len()).any(|i| (self.is(i, CODES) || self.is(i, KEYS)) && !self.is_other(i))
    }
    /// "Usa o código BLACK50 no carrinho": who says it wants everybody to know it. But not "o código do portão é
    /// X7K2, e a compra chega amanhã".
    fn is_offered(&self) -> bool {
        let of = |p: &Range<usize>| self.has(p.clone(), CODES) || self.has(p.clone(), OFFERED);
        let bought = |p: Range<usize>| of(&p) && self.has(p, OFFERS);
        // "With the code ANNA15, you get 15% off", "… 20 dollars off"
        let less = |n: &Number| {
            let unit = usize::from(self.is(n.at.end, "dollars|bucks|percent"));
            (unit > 0 || n.of == Of::Amount) && self.is(n.at.end + unit, "off")
        };
        let offered = || self.any(OFFERED) || self.numbers.iter().any(less);
        let bought = || self.pieces().into_iter().any(bought) || self.is_for_the_shop();
        !self.any(PASSWORD) && (offered() || bought())
    }
    /// "Use the code SAVE20, at checkout": what is said apart from the code is only of it when it looks like the
    /// code of a shop and nothing is there that it could open.
    fn is_for_the_shop(&self) -> bool {
        let coupon = || {
            let mut codes = (0..self.len()).filter(|i| self.is_a_word(*i)).peekable();
            codes.peek().is_some() && codes.all(|i| is_a_coupon(self.key(i)))
        };
        let opens = || [DEVICES, LOCKS, PLACES].iter().any(|l| self.any(l));
        let bought = self.any(CODES) && (self.bought || self.is_where_one_pays(0..self.len()));
        bought && !opens() && coupon()
    }
    /// "No carrinho", "at checkout", "na sua primeira compra", but not "take off your shoes", "checkout is at
    /// noon" nor "la compra llega mañana".
    fn is_where_one_pays(&self, r: Range<usize>) -> bool {
        const AT: &str = "at|on|in|for|no|na|em|en|para|pra|por";
        const YOUR: &str = "el|la|the|a|sua|tu|su|your|my|primeira|primera|first|próxima|next|hora|da|de";
        let at = |i: usize| (0..i).rev().find(|k| !self.is(*k, YOUR));
        r.into_iter().any(|i| {
            self.is(i, "carrinho|carrito|cart|frete|shipping|envío")
                || self.is(i, "checkout|compra|purchase") && at(i).is_some_and(|k| self.is(k, AT))
        })
    }
}

/// Which of the sentences tell a secret, each one with what is said around it.
fn hidden(all: Vec<(Vec<&Tok>, bool)>) -> Vec<bool> {
    let mut all: Vec<Said> = all.into_iter().map(Said::new).collect();
    for i in 1..all.len() {
        all[i - 1].bought =
            all[i].is(0, "at|in|on|no|na|nos|nas|en|para|pra|for") && all[i].is_where_one_pays(1..4);
    }
    let near: Vec<Near> = all.iter().map(Said::near).collect();
    let opens: Vec<bool> = all.iter().map(|s| s.has_a_password() || s.has_a_key()).collect();
    for i in 0..all.len() {
        if opens[i.saturating_sub(2)..opens.len().min(i + 2)].contains(&true) {
            all[i].opens = true;
            all[i].numbers = all[i].find_numbers();
        }
    }
    let few = |i: usize, most: usize| all[i].len() <= most;
    let mut hide = vec![false; all.len()];
    let mut only = vec![false; all.len()];
    for (i, s) in all.iter().enumerate() {
        let mut around = Near::default();
        // "Qual é a senha? Peraí. Girassol." And "coloca maria. Depois, tapioca 22. Por fim, clica em
        // entrar."
        for k in 1..=2 {
            if i >= k && (k == 1 || few(i - 1, 9)) {
                around = around.or(near[i - k]);
            }
        }
        let clicks = |j: usize| all.get(j).is_some_and(|s| s.enters() && s.any(CLICKS));
        around.words |= (i + 1..i + 4).any(clicks);
        around.digits |= around.words || i > 0 && hide[i - 1] && all[i - 1].is_written(Near::default());
        let asked = i > 0 && all[i - 1].asks() || i > 1 && all[i - 2].asks() && few(i - 1, 4) && few(i, 8);
        let first = s.end(0);
        let loose = around.words || asked;
        // "What's the wifi password? Paper tiger." But "at least 12" and "fast enough for Netflix, and it costs
        // 60 dollars" are no passwords.
        let what = (1..3).any(|n| i >= n && all[i - n].asks_what_it_is());
        let whole = around.words && what && first == s.len() && !s.is_a_limit();
        let alone = loose
            && s.pieces().into_iter().take(3).any(|p| {
                let answers = asked && p.end == first;
                s.is_loose(p.clone(), answers) || answers && whole && s.is_loose(p, false)
            });
        // "O CPF dela é esse. 342. 159. 78."
        let named = |s: &Said| [DOCUMENTS, CALLS, NAMES].iter().any(|l| s.any(l));
        let noted = |s: &Said| s.len() < 6 && s.any(KEEP);
        only[i] = i > 0
            && s.is_only_numbers()
            && (around.digits || only[i - 1] || named(&all[i - 1]) || noted(&all[i - 1]) && s.len() > 1);
        let kept = i > 0
            && few(i - 1, 5)
            && all[i - 1].any(KEEP)
            && s.bare(0..first).next().is_some()
            && s.strange(0);
        hide[i] = s.tells(around) || alone || only[i] || kept;
        if i > 0 {
            let told = all[i - 1].asks() || few(i - 1, 9) && all[i - 1].any(KEEP);
            hide[i - 1] |= only[i] || alone && told;
            // Who asks what only one person knows is told it next.
            let asked = all[i - 1].questions() || all[i - 1].any(ASKED) || i > 1 && all[i - 2].any(ASKED);
            hide[i] |= asked && all[i - 1].any(OWN) && all[i - 1].any(CALLED) && first < 8;
        }
    }
    // "Girassol 42. Olha, essa é a senha", "tapioca com queijo. Tudo junto."
    for i in 1..all.len() {
        let how = few(i, 6) && all[i].is_written(Near::default());
        // "Practicar todos los días. Esa es la clave."
        let clave = !all[i].any(PASSWORD) && all[i].any(CLAVE);
        let advice = clave && (all[i - 1].is_a_virtue(0) || all[i - 1].is(0, ARTICLES));
        if how || all[i].points_back() && !advice {
            hide[i] |= few(i - 1, 8);
            hide[i - 1] |= few(i - 1, 8);
            // "Lua cheia. 22. Essa é a senha"
            if i > 1 && few(i - 1, 2) {
                hide[i - 2] |= few(i - 2, 5);
            }
            if how && i + 1 < all.len() {
                hide[i + 1] |= few(i + 1, 5);
            }
        }
    }
    hide
}
impl Said<'_> {
    fn is_only_numbers(&self) -> bool {
        // "4F22 9C31 7B", but "A54" is the name of a phone.
        let mixed = (0..self.len()).filter(|i| self.number(*i).is_none() && self.is_a_word(*i));
        let mixed = mixed.count();
        let mixed = if mixed + self.numbers.len() > 1 { mixed } else { 0 };
        let n = mixed + self.numbers.iter().map(|n| n.at.len()).sum::<usize>();
        n > 0 && self.len() <= n + usize::from(self.any(AND))
    }
    /// "At least 12", "no mínimo 12", "hasta 32"
    fn is_a_limit(&self) -> bool {
        const LIMITS: &str = "least|most|mínimo|máximo|hasta|até|up|menos|mais|more|less|más|around|about|\
                              cerca|entre|between|uns|unos|umas|unas|some|only|só|solo|sólo";
        self.has(0..3, LIMITS) && !self.numbers.is_empty()
    }
    /// "Essa é a senha", "that's the code for the gate": what was said before is it.
    fn points_back(&self) -> bool {
        const THAT: &str = "essa|esse|esta|este|isso|that|this|it|esa|ese|eso|aí";
        let is_it = |i: usize| self.is(i, "é|es") && self.is(i + 1, ARTICLES);
        let from = (0..self.len())
            .take_while(|i| self.is(*i, ASIDE) && !self.is(*i, THAT) && !is_it(*i))
            .count();
        let n = match () {
            _ if self.is(from, THAT) && self.is(from + 1, IS) => 2,
            _ if self.is(from, "thats|its") || is_it(from) => 1,
            _ => return false,
        };
        let near = from + n..(from + n + 4).min(self.len());
        let named = near
            .clone()
            .find(|i| self.is(*i, PASSWORD) || self.is(*i, CLAVE) || self.is_open(*i));
        named.is_some_and(|i| i > near.start)
    }
    /// But "o hotel tem wifi, né?" asks nothing.
    fn questions(&self) -> bool {
        const WHICH: &str = "qual|quais|cuál|cuáles|what|whats|which|wheres|whos|hows";
        const WHO: &str =
            "que|quê|qué|quem|quién|onde|dónde|como|cómo|quando|cuándo|who|where|how|when|quanto";
        let marked = self.w.last().is_some_and(|t| t.stop == Stop::Question);
        marked || self.asked && (self.any(WHICH) || self.has(0..3, WHO) || self.is_a_name())
    }
    /// "E o código, né?", "a senha do cofre, hein?"
    fn is_a_name(&self) -> bool {
        let does = |i: usize| (is_verb(self.key(i)) || self.is(i, IS)) && !self.is(i, "de|da|do|das|dos");
        let at = usize::from(self.is(0, AND));
        let short = at > 0 || self.len() < 6 && self.numbers.is_empty();
        short && (self.is(at, ARTICLES) || self.is(at, WHOSE)) && !(at + 1..self.len()).any(does)
    }
    /// "What's the wifi password?", but not "how strong is your password?" nor "precisa de login?".
    fn asks_what_it_is(&self) -> bool {
        const WHICH: &str = "qual|cuál|what|whats|esqueci|forgot|olvidé|era|was";
        const HOW: &str = "how|como|cómo";
        self.any(PASSWORD) && (self.is_a_name() || self.any(WHICH) && !self.is(0, HOW))
    }
    fn asks(&self) -> bool {
        const WHAT: &str = "o|que|qué|qual|cuál|what|which|how|como|cómo|com|con";
        let short = self.len() < 8;
        // "O que eu digito aqui?", "¿con qué entro?"
        let typed =
            || self.has(0..2, WHAT) && (self.any(TYPES) || self.any(ENTERS) || self.any("pongo|ponho"));
        // "What was it again?", "¿te acuerdas cuál era?"
        let again = || {
            self.any("what|cuál|qual")
                && self.any("was|era")
                && (self.any("again|mesmo|acuerdas|lembra") || self.len() < 5)
        };
        // "Qual é o código?"
        let code = || (0..self.len()).any(|i| self.is(i, CODES) && self.stops(i) && !self.is_other(i));
        self.questions()
            && (self.near().words
                // "What's our Netflix?"
                || short && self.any(DEVICES) && self.any("our|nosso|nossa|nuestro|nuestra|my|meu|minha")
                || short && (self.any(CLAVE) || self.changes_it() || typed() || again() || code())
                || self.is_the_pass())
    }
    fn is_the_pass(&self) -> bool {
        (0..self.len()).any(|i| self.is_short_for_it(i))
    }
}
