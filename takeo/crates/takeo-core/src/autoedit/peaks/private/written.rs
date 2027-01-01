//! What nobody says but to be written down: letters and digits together, words spelt letter by letter, signs.

use super::known::{describes, is, is_small, is_verb, UNITS};
use super::lists::*;
use super::{Near, Of, Said};
use crate::autoedit::peaks::lexicon::takes;
use std::ops::Range;

impl Said<'_> {
    /// "X7K2", "RAB4C56", "G-482190", "X K 4 P", "tudo junto", "com J maiúsculo".
    pub(super) fn is_written(&self, near: Near) -> bool {
        if self.any(SPELLS) {
            return true;
        }
        let offered = self.is_offered();
        let mixed = (0..self.len()).any(|i| self.is_mixed(i, near));
        // "Com J maiúsculo", "with a capital T"
        let letter = |i: usize| {
            self.is(i, LETTER) && self.is(i + 1, CAPITAL)
                || self.is(i, "capital|lowercase|uppercase") && self.is(i + 1, LETTER)
        };
        let how = |r: Range<usize>| {
            let lead = r
                .clone()
                .take_while(|i| self.is(*i, ASIDE) || self.is(*i, "escrito|escrita|written"));
            let k: Vec<&str> = (r.start + lead.count()..r.end).map(|i| self.key(i)).collect();
            let more = |n: usize| {
                k.get(n)
                    .is_some_and(|x| is(x, "e|y|and|como|like|tá|com|con|with|al|no|at"))
            };
            takes(SPELT, &k).is_some_and(|n| n == k.len() || more(n))
        };
        let one =
            (0..self.len()).any(|i| self.key(i).chars().count() == 1 && !is(self.key(i), "a|e|o|y|é|à|u|i"));
        let said = self.numbers.iter().any(|n| n.of == Of::Nothing) || one || near.words;
        let symbols = self.any(SYMBOLS) && said || near.words && self.any(SIGNS) && self.numbers.len() > 1;
        mixed && !offered
            || self.is_read_out()
            || self.is_spelt()
            || symbols
            || (0..self.len()).any(letter)
            || self.pieces().into_iter().any(how)
    }
    /// Letters and digits that take turns, but not "1h30m", "10x15cm" nor "h1n1".
    fn is_mixed(&self, i: usize, near: Near) -> bool {
        let (key, text) = (self.key(i), &self.w[i].text);
        let c: Vec<char> = key.chars().collect();
        let digits = c.iter().filter(|c| c.is_ascii_digit()).count();
        let letters = c.len() - digits;
        // "P@ssw0rd", but not "@takeo" nor "maria@example.com".
        if text.find('@').is_some_and(|at| at > 0) && !text.contains('.') {
            return true;
        }
        if digits == 0 || letters == 0 || text.contains(['%', '$', '€', '£', '.', ',', '/', ':']) {
            return false;
        }
        let turns = c
            .windows(2)
            .filter(|p| p[0].is_ascii_digit() != p[1].is_ascii_digit())
            .count();
        let unit = key.trim_start_matches(|c: char| c.is_ascii_digit());
        let measure = c.iter().all(|c| c.is_ascii_digit() || "hmsxcin".contains(*c))
            || unit.len() < key.len()
                && (is(unit, UNITS) || is(unit, "min|kg|cm|mm|ml|fps|hz|mhz|ghz|tb|mp"));
        let named = i > 0
            && [IS, KEYS, LOCKS, CODES, DOCUMENTS, WITH]
                .iter()
                .any(|l| self.is(i - 1, l));
        let shouted = !text.chars().any(char::is_lowercase) && c.len() > 3;
        let told =
            digits > 1 && letters > 1 && (named || near.digits) || near.digits && (digits > 2 || shouted);
        // "TigerLily55", "admin123", but not "Windows11".
        let stem = key.trim_end_matches(|c: char| c.is_ascii_digit());
        let named_so = turns == 1
            && digits > 1
            && stem.len() < key.len()
            && letters > 3
            && !is(stem, MODELS)
            && !is(stem, NUMBERED);
        !measure && (turns > 2 && c.len() > 3 || digits > 5 || told || named_so)
    }
    /// Letters read one by one, and digits with them: "a b quatro quatro, traço, k nove dois".
    fn is_read_out(&self) -> bool {
        let single =
            |i: usize| self.key(i).chars().count() == 1 && self.key(i).chars().all(char::is_alphabetic);
        // "Ene, ge, o, dos cuatro"
        let called = |i: usize| {
            !self.capital(i)
                && (self.is(i, LETTERS)
                    || self.is(i, LETTERS_TOO) && (self.stops(i) || self.is(i + 1, "larga|corta")))
        };
        let letter = |i: usize| single(i) || called(i);
        let digit = |i: usize| {
            self.number(i)
                .is_some_and(|n| n.digits.len() < 3 && n.of != Of::Amount)
        };
        let hard = |i: usize| letter(i) && !is(self.key(i), "a|e|o|y|é|à|u|i");
        let mut i = 0;
        while i < self.len() {
            let from = i;
            while i < self.len() && (letter(i) || digit(i) || self.is(i, JOINS)) {
                i += 1;
                if self.w[i - 1].stop.ends() {
                    break;
                }
            }
            let letters = (from..i).filter(|j| hard(*j)).count();
            let digits = (from..i).filter(|j| digit(*j)).count();
            let few = letters > 0 && digits > 1 && self.has(0..from, CODES);
            if letters > 2 || letters > 1 && letters + digits > 2 || letters > 0 && digits > 2 || few {
                return true;
            }
            i = i.max(from + 1);
        }
        false
    }

    /// How somebody says that it is written: "tiger with a Y", "con la ele mayúscula", "trocar o a por 4".
    fn is_spelt(&self) -> bool {
        const ONE: &str = "a|an|um|uma|un|una|o|el|la|the|dois|dos|two";
        let all = || 0..self.len();
        let letter =
            |i: usize| self.key(i).chars().count() == 1 && self.key(i).chars().all(char::is_alphabetic);
        let named = |i: usize| self.is(i, LETTERS) && !self.capital(i);
        let called = |i: usize| named(i) || self.is(i, LETTERS_TOO) || letter(i);
        let digit = |i: usize| {
            self.is(i, "zero|cero|one|uno")
                || self
                    .number(i)
                    .is_some_and(|n| n.digits.len() == 1 && n.of == Of::Nothing)
        };
        let ends = |j: usize| {
            j < self.len()
                && (self.stops(j)
                    || self.is(j + 1, "instead|at|no|al|en|in|em|and|e|y|on|from|desde|cedilha"))
        };
        let odd = |r: Range<usize>| r.into_iter().any(|i| self.is_odd(i));
        // "Tiger with a Y", "dragonfly with a zero", "com cê cedilha", "con dos eses"
        let with = |i: &usize| {
            let j = i + 1 + usize::from(self.is(i + 1, ONE));
            let beside = odd(self.start(*i)..*i);
            let hard = letter(j) && (j > i + 1 || !self.is(j, "a|e|o|y"));
            self.is(*i, WITH)
                && ends(j)
                && (named(j)
                    || self.is(j, "cê") && self.is(j + 1, "cedilha")
                    || beside && (hard || digit(j))
                    || self.is(j - 1, "dois|dos|two") && self.is(j, LETTERS_TOO))
        };
        // "It's the letter O"
        let the_letter = |i: &usize| {
            self.is(*i, "letra|letter") && letter(i + 1) && (self.start(*i)..*i).any(|k| self.is(k, IS))
        };
        // "Cambiar la o por un cero"
        let swapped = |i: &usize| {
            let j = i + 2 + usize::from(self.is(i + 2, ONE));
            letter(*i) && self.is(i + 1, "por|for|with|com|con|to|into|pra|para") && digit(j)
        };
        // "Dibujas una ele"
        let drawn = |i: &usize| {
            self.is(*i, DRAWS)
                && (i + 2..(i + 7).min(self.len()))
                    .any(|j| self.is(j - 1, "um|uma|un|una|an|a") && called(j) && ends(j))
        };
        let capital = |i: &usize| self.is(*i, LETTERS_TOO) && self.is(i + 1, CAPITAL);
        let doubled = |i: &usize| {
            self.is(*i, DOUBLES)
                && self
                    .numbers
                    .iter()
                    .any(|n| n.at.start == i + 1 && n.digits.len() == 1)
        };
        // "Bravo Alpha seven seven Delta"
        let radio = |i: &usize| {
            let n = (*i..self.len()).take_while(|k| self.is(*k, RADIO)).count();
            n > 2 || n > 1 && self.number(i + n).is_some()
        };
        // "Tiger lily all lowercase, no spaces"
        let so = |p: Range<usize>| {
            let k: Vec<&str> = p.clone().map(|i| self.key(i)).collect();
            (1..k.len()).any(|n| {
                let ends = "e|y|and|al|no|at|all|one|lowercase|junto|junta|sem|sin";
                // "Tapioca com queijo junto", but not "isso é tirado devagar e com o médico junto"
                let whole = |x: usize| (n + x == k.len() || is(k[n + x], ends)) && (x > 1 || n < 5);
                odd(p.start..p.start + n) && takes(SPELT, &k[n..]).is_some_and(whole)
            })
        };
        // "The capital letter, Tiger lily"
        let is_said = |i: usize| self.is(i, "capital|capitals|uppercase|maiúscula|mayúscula|minúscula");
        let beside = all().any(is_said)
            && self
                .pieces()
                .into_iter()
                .any(|p| !p.clone().any(is_said) && odd(p.clone()) && self.is_loose(p, false));
        all().filter(|i| named(*i)).count() > 1
            || all()
                .any(|i| with(&i) || the_letter(&i) || drawn(&i) || capital(&i) || doubled(&i) || radio(&i))
            || self.any(SWAPS) && all().any(|i| swapped(&i))
            || self.pieces().into_iter().any(so)
            || beside
            || self.has_a_sign_beside()
    }
    /// "Tiger underscore lily", "maria ponto silva", "the underscore between tiger and lily".
    fn has_a_sign_beside(&self) -> bool {
        let odd = |i: usize| self.is_odd(i) && !self.capital(i);
        let after = |i: usize| i + 1 + usize::from(self.is(i, "at") && self.is(i + 1, "sign"));
        let sign =
            |i: usize| self.is(i, "underline|underscore|arroba|asterisco|asterisk") || after(i) > i + 1;
        let dot = |i: usize| {
            let next = self.key(i + 1);
            self.is(i, "ponto|punto|dot")
                && !self.stops(i)
                && i > 0
                && odd(i - 1)
                && !(is_small(next) || is_verb(next) || describes(next))
        };
        (0..self.len()).any(|i| {
            let beside = i > 0 && !self.stops(i - 1) && odd(i - 1) || !self.stops(i) && odd(after(i));
            sign(i) && (beside || self.any("between|entre") && (0..self.len()).any(odd)) || dot(i)
        })
    }
}
