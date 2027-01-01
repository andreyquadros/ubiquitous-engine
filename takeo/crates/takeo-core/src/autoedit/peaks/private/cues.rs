//! The other ways of telling a secret, without naming what it opens: "entra com maria e 1234", "é igual em
//! tudo".

use super::known::{is_known, is_of_amounts, is_small, is_verb};
use super::lists::*;
use super::numbers::{is_a_cell, is_mixed};
use super::{Number, Of, Said};
use crate::autoedit::peaks::lexicon::takes;
use std::ops::Range;

impl Said<'_> {
    /// "Entra com maria e jabuticaba", "log in with marina and tiger lily", "de fábrica viene con admin y
    /// 1234".
    pub(super) fn logs_in(&self, near: bool) -> bool {
        // Nobody says it of anything else, but of who may do what: "viewer, editor and admin".
        const ROLES: &str =
            "editor|editors|editores|viewer|leitor|lector|owner|member|membro|miembro|role|roles|perfis|\
             perfiles|permissões|permisos|permissions";
        let admin = |i: usize| {
            self.key(i) == "admin"
                && !self.any(ROLES)
                && !(i > self.start(i) && self.before(i, 1, "o|el|the|um|un|an|do|del|de|of|no|en|a"))
        };
        let pair = |i: usize| {
            let from = self.start(i);
            let to = self.end(i);
            // "Entras con | tortuga verde"
            let (first, to) = if to == i + 1 && to < self.len() {
                (to, self.end(to))
            } else {
                (i + 1, to)
            };
            let enters = self.has(i.saturating_sub(5).max(from)..i, ENTERS)
                && !self.has(from..i, "em|contato|contacto|touch");
            let and = (first + 1..(first + 6).min(to)).find(|j| self.is(*j, AND));
            let both = and.is_some_and(|j| self.strange(first) && (self.strange(j + 1) || to - j == 2));
            // "Entramos con mi DNI y pan con tomate"
            let mine = and.is_some_and(|j| self.has(first..j, DOCUMENTS) && self.strange(j + 1));
            let same = and.is_some_and(|j| self.key(j + 1) == self.key(j - 1) && self.strange(first));
            // "Ainda entra com mudar 123"
            let bare = self
                .bare(first..to)
                .any(|n| n.at.start > first && n.at.start - first < 4);
            let alone = self.strange(first) && !self.capital(first) && self.is_loose(first..to, false);
            same || (enters || near) && (both || bare || mine) || enters && alone
        };
        // "Luna llena, con eso entras"
        let with_that = |i: usize| {
            i > 0
                && self.is(i, WITH)
                && self.is(i + 1, "eso|esa|ese|esto|isso|essa|that|this")
                && self.has(i + 2..self.end(i), ENTERS)
                && self.is_loose(self.start(i - 1)..i, false)
        };
        (0..self.len()).any(with_that)
            || (0..self.len()).any(admin)
            || (0..self.len()).any(|i| (self.is(i, WITH) || self.is(i, "demo")) && pair(i))
    }
    /// "Usei girassol 22", "it was Buster 87", "anota aí: lua cheia 42": a word that nobody expects and a
    /// number that counts nothing.
    pub(super) fn has_a_number_beside(&self, near: bool) -> bool {
        const CUES: [&str; 6] = [
            IS,
            PUTS,
            KEEP,
            TYPES,
            WITH,
            "deixar|deixou|dejar|dejó|leave|left|tipo|like",
        ];
        // "Subiu 22", "reached 22"
        const DID: [&str; 10] = ["ou", "ei", "iu", "eu", "am", "ava", "ed", "ing", "ron", "ó"];
        let cue = |i: usize| CUES.iter().any(|l| self.is(i, l));
        self.numbers.iter().any(|n| {
            let (at, from) = (n.at.start, self.start(n.at.start));
            if n.digits.len() > 4 || n.of != Of::Nothing || at == 0 {
                return false;
            }
            if n.digits.len() == 1 {
                // "Tiger lily 7", "tapioca 5, tapioca 6"
                let verb = |i: usize| {
                    is_of_amounts(self.key(i))
                        || DID
                            .iter()
                            .chain(&["em", "en", "an"])
                            .any(|e| self.key(i).ends_with(e))
                };
                let odd = |i: usize| {
                    let named = self.is(i, MODELS) || self.is(i, NUMBERED);
                    self.is_odd(i) && !self.capital(i) && !named && !verb(i)
                };
                let again = |m: &Number| {
                    m.at.start != at && m.at.start > 0 && self.key(m.at.start - 1) == self.key(at - 1)
                };
                let several = at > from + 1 && self.is_odd(at - 2) || self.numbers.iter().any(again);
                return at > from && odd(at - 1) && several && self.stops(n.at.end - 1);
            }
            // "Passarinho com dois esses e 22 no final"
            let last = self.is(n.at.end, "no|al|at|in")
                && self.has(n.at.end..(n.at.end + 3).min(self.len()), "final|fim|end")
                || self.is(at - 1, "final|fim|end") && self.before(at, 2, "no|al|the")
                || self.has(at.saturating_sub(5)..at, "end")
                    && self.has(at.saturating_sub(3)..at, "theres|a");
            if last {
                return true;
            }
            // "Girassol e 22", "takeo at 2024"
            let year = n.is_year();
            let at_it = year && self.is(at - 1, "at|arroba");
            let link = at > from + 1 && (self.is(at - 1, AND) || at_it);
            if at <= from {
                return false;
            }
            let word = at - 1 - usize::from(link);
            let key = self.key(word);
            let named = self.is(word, NUMBERED) || self.is(word, MODELS) || self.is(word, COSTS);
            if named || is_small(key) || self.number(word).is_some() {
                return false;
            }
            let said = (from..word).rev().find(|i| cue(*i));
            // "Anota aí: | girassol 22", "o que funcionou foi | pipoca 22"
            let kept = said.is_none()
                && from > 0
                && (self.has(self.start(from - 1)..from, KEEP) || cue(from - 1) || self.w[from - 1].colon);
            // "Dois preços: 40 pra aluno e 90 pra empresa", "são 20 gotas de manhã e 10 à noite"
            let more = link
                && self
                    .numbers
                    .iter()
                    .any(|m| (said.unwrap_or(from)..word).contains(&m.at.start));
            let cued = (said.is_some() || kept) && !more || at_it;
            if self.capital(word) {
                // "Coloquei Isabela 2015", "é Buster 87"
                let first = (from..=word)
                    .rev()
                    .take_while(|i| self.capital(*i) && !cue(*i))
                    .last()
                    .unwrap_or(word);
                let direct = first > from && cue(first - 1) && !(year && self.is(first - 1, IS));
                let alone = first == from && self.stops(n.at.end - 1) && !year;
                return self.is_odd(word) && (direct || alone || near);
            }
            let did = is_verb(key)
                || is_of_amounts(key)
                || DID.iter().any(|e| key.ends_with(e))
                || self.before(
                    word,
                    1,
                    "eu|você|ele|ela|gente|nós|i|you|we|he|she|they|yo|tú|él|ella|que",
                );
            // "Flamengo 81" by itself
            let alone = at - from < 4 && self.stops(n.at.end - 1) && !year;
            !did && (near && cued || self.is_odd(word) && (near || cued || alone))
        })
    }

    /// Whether somebody types what nobody expects where something opens: "digita tapioca com queijo e
    /// conecta".
    pub(super) fn types(&self, near: bool) -> bool {
        const BY_HAND: &str =
            "digita|digite|digitar|digitei|digito|digitando|teclea|tecleas|tecleo|typed|typing";
        const CONNECTS: &str =
            "conecta|conectan|conectas|conecte|conecten|loga|logar|logo|desbloqueia|desbloquea|unlock";
        let enters = near || self.any(ENTERS) && self.any(TYPES) || self.any(CONNECTS);
        (0..self.len()).any(|i| {
            // "I type marina here", but not "this type of" nor "I type fast".
            let type_it = self.is(i, "type|types") && self.before(i, 1, "i|you|we|to|just|then|and|now");
            let types = enters && (self.is(i, TYPES) || self.is(i, PUTS)) || self.is(i, BY_HAND) || type_it;
            if !types || i > 0 && self.is(i - 1, NOT) || self.stops(i) {
                return false;
            }
            let j = i + 1 + usize::from(self.is(i + 1, "aí|ahí|lá|in|só|solo|just|le|que|that"));
            // "Digita 3 porquinhos e aperta enter"
            let things = self
                .number(j)
                .is_some_and(|n| n.of == Of::Things && n.digits.len() < 3 && !is_known(self.key(n.at.end)));
            // "Clica em B2, depois digita B3", "digita =SOMA(A1:A10)", but not "swipe up, type B12".
            let cell = |i: usize| is_a_cell(self.key(i));
            let sheet = self.any(SHEET) || (0..self.len()).any(|i| cell(i) && self.key(i) != self.key(j));
            let sum = || self.w.get(j).is_some_and(|t| t.text.contains(['=', '(']));
            let sheet = !(self.opens || self.any(CODES)) && (sheet && j < self.len() && cell(j) || sum());
            // "Digitar unity7": here it is not the name of a program.
            let typed = self.is(i, TYPES) || self.is(i, BY_HAND) || type_it;
            let named = typed
                && j < self.len()
                && is_mixed(self.key(j))
                && self.key(j).starts_with(char::is_alphabetic);
            ((self.strange(j) || named) && !sheet || things && self.is(i, TYPES)) && !self.stops(j - 1)
        })
    }
    /// What only one person knows, and is asked for it: the first pet, the name of the mother. And how long a
    /// card is good for.
    pub(super) fn is_personal(&self) -> bool {
        let is_at = |i: usize| self.is(i, IS) || self.is(i, "chama|chamava|llama|llamaba|called|named");
        let called =
            |i: usize| self.has(0..i, CALLED) || self.is(i, "chama|chamava|llama|llamaba|called|named");
        let told = |i: usize| is_at(i) && called(i) && self.has(0..self.len(), OWN);
        // "My mother's maiden name is Kowalski"
        let answers = (0..self.len()).any(|i| told(i) && (i + 1..self.len()).any(|j| self.strange(j)));
        // "O nome do cliente mais 2024", "el nombre de la tienda y el año"
        let made = (0..self.len()).filter(|i| self.is(*i, PERSONAL)).any(|i| {
            let plus = (i + 1..self.len()).find(|j| self.is(*j, "mais|plus|más|e|and|y|com|con|with"));
            let year = |j: usize| self.is(j, "ano|year|año") && !self.is(j + 1, "passado|pasado|que|em|de");
            plus.is_some_and(|p| (p + 1..(p + 4).min(self.len())).any(|j| year(j) || self.is_bare_at(j)))
        });
        let asked = self.any("pergunta|pregunta|question|questions|preguntas|perguntas")
            && self.any("segurança|seguridad|security|secreta|secreto|secret");
        // "Vence em agosto de 29", "good thru 08/29"
        let ends = |i: usize| {
            let short = |n: &Number| n.digits.len() == 2 && n.of == Of::Nothing;
            let month = self.is(i, MONTHS) && self.numbers.iter().any(|n| short(n) && n.at.start == i + 2);
            let text = &self.w[i].text;
            let slash = text.split_once('/').is_some_and(|(a, b)| {
                let b = b.trim_end_matches(|c: char| !c.is_ascii_digit());
                a.len() < 3 && b.len() == 2 && b.parse::<u8>().is_ok_and(|y| y > 23)
            });
            month || slash
        };
        let card = {
            let good =
                (0..self.len()).find(|i| self.is(*i, "vence|expira|expires|válido|valid|vale|good|caduca"));
            good.is_some_and(|i| {
                let named = self.any("cartão|tarjeta|card")
                    && self.has(i..self.len(), DATES)
                    && self.numbers.iter().any(|n| n.at.start > i && n.of == Of::Nothing);
                named || (i + 1..(i + 6).min(self.len())).any(ends)
            })
        };
        answers || made || asked && (0..self.len()).any(|i| self.strange(i)) || card
    }
    /// "Nunca lembro que é tapioca com queijo", "no la compartan, es luna llena", "para invitados es tortuga
    /// verde": nobody says what it is, and it is told.
    pub(super) fn is_told_as_it(&self) -> bool {
        const KNOWS: &str =
            "descobrir|descobri|descubrir|descubrí|discover|discovered|lembrar|lembro|lembrei|lembra|\
             recordar|recuerdo|recordé|remember|remembered|sabe|sabem|saben|know|knows|knew|imagina|imaginam|\
             imaginan|guess|guesses|guessed|adivinha|adivinhou|adivina|adivinó|vazou|filtró|leaked|olvides|\
             olviden|olvido|esqueça|esquece|esqueço|forget";
        const HUSH: &str =
            "ninguém|nadie|nobody|anyone|anybody|ouviram|oyeron|heard|vieron|saw|salga|conte|contem|\
             compartan|comparte|share|pasen|decirlo";
        let ends_it = |k: &usize| self.is(*k, IS) || self.key(*k) == "toca";
        (0..self.len()).filter(ends_it).any(|k| {
            let (from, to) = (self.start(k), self.end(k));
            let first = (k + 1..to).find(|j| !self.is(*j, STILL));
            let told = first.is_some_and(|j| {
                self.is_odd(j) && !self.capital(j) && !self.is_an_act(j) && self.is_loose(j..to, false)
            });
            if !told {
                return false;
            }
            let several = first.is_some_and(|j| to - j > 1);
            let knows = several && (k.saturating_sub(4).max(from)..k).any(|j| self.is(j, KNOWS));
            let not = self.has(from..k + 1, NOT);
            let alone = (from..k).all(|j| {
                self.is(j, ASIDE) || self.is(j, STILL) || is_small(self.key(j)) || self.is(j, "toca")
            });
            let enters = (from..k).any(|j| {
                self.is(j, "entrar|logar|acessar|acceder|enter|conectar") && self.before(j, 1, "pra|para|to")
            });
            let opened = from > 0 && self.has(0..from, "internet|wifi|rede|red|network");
            // "What you have to type is tiger lily"
            let typed = (from..k).any(|j| self.is(j, TYPES) || self.is(j, "poner|colocar|pôr|botar|put"));
            // "For Netflix it's popcorn time"
            let site = |j: usize| self.is(j, DOORS) || self.is(j, DEVICES);
            let there =
                (from..k).any(|j| self.is(j, "for|pra|para|pro|no|na|en") && (j + 1..k).take(2).any(site));
            knows
                || enters
                || several && !not && (typed || there)
                || alone && !not && (self.any(HUSH) || self.changes_it() || opened)
                || self.has(from..k, GUESTS)
        })
    }
    /// "Todos los lunes la cambian", "I just reset it"
    pub(super) fn changes_it(&self) -> bool {
        (0..self.len()).any(|i| {
            self.key(i) == "la" && self.key(i + 1).starts_with("cambi")
                || self.is(i, "change|changed|changing|reset|resetting") && self.key(i + 1) == "it"
                || self.is(i, "troquei|trocaram|trocam|trocamos|mudei|mudaram|mudam")
                    && self.key(i + 1) == "ela"
        })
    }
    /// "Siempre es la misma, luna llena", "mais uma vez, tapioca com queijo", "gato preto, gato preto na
    /// janela".
    pub(super) fn is_the_same_one(&self) -> bool {
        const ONE: &str = "a|la|o mesma|misma|mesmo / the same one? / a|la de sempre|siempre / the usual \
                           one? / the|a new one / la nueva / a nova / mais uma vez / uma|una vez mais|más / \
                           otra vez / de novo|nuevo / confirmo / repito / repeat it? / it twice / duas vezes \
                           / dos veces";
        let odd = |r: Range<usize>| r.into_iter().any(|i| self.is_odd(i) && !self.capital(i));
        let pieces = self.pieces();
        let again =
            (0..self.len()).any(|i| self.is(i, "repito|confirmo") && !self.stops(i) && odd(i + 1..i + 2));
        let same = pieces.windows(2).any(|p| {
            let k: Vec<&str> = p[0].clone().map(|i| self.key(i)).collect();
            // "Again, tiger lily", but not "things I'd never do again: rent without a contract"
            let lead = k.len() < 2 || k.len() < 3 && self.is(p[0].start, "so|and|once|ok|okay|yeah|then");
            let again = k.last() == Some(&"again") && lead;
            // But not "na terceira hidratação de novo, na quarta reconstrução".
            let more = |n: usize| {
                let at = p[0].start + n;
                self.is(at, "de|mais|otra|uma|una|dos|duas") && (p[0].start..at).any(|i| self.strange(i))
            };
            let ends = |n: usize| takes(ONE, &k[n..]).is_some_and(|x| n + x == k.len());
            let one = again || (0..k.len()).any(|n| ends(n) && !more(n));
            let guests =
                self.has(p[0].clone(), GUESTS) && self.has(p[0].clone(), "para|for|pra|hay|tem|tenemos");
            let again = self.has(p[0].clone(), "confirmar|repetir");
            // "I always use the same one, Buster 1987"
            let named = odd(p[1].clone())
                || p[1].clone().any(|i| self.is_odd(i)) && self.bare(p[1].clone()).next().is_some();
            (one || guests || again) && named && self.is_loose(p[1].clone(), false)
        });
        let keys = |r: &Range<usize>| r.clone().map(|i| self.key(i)).collect::<Vec<_>>();
        let twice = (0..pieces.len()).any(|i| {
            pieces[i].len() > 1
                && odd(pieces[i].clone())
                && self.is_loose(pieces[i].clone(), false)
                && pieces[i + 1..]
                    .iter()
                    .any(|p| keys(p).starts_with(&keys(&pieces[i])))
        });
        // "Reset it to tiger lily", "I changed it back to tiger lily"
        let reset = (0..self.len()).any(|i| {
            let to = i + 2 + usize::from(self.is(i + 2, "back|from"));
            self.is(i, "reset|changed|change") && self.key(i + 1) == "it" && {
                let j = to + usize::from(self.is(to, "to"));
                j > i + 2 && self.is_odd(j) && !self.capital(j)
            }
        });

        same || twice || reset || again
    }
    /// "Let me log in real quick | marina | tiger lily 55", "rede visitantes, tapioca com queijo"
    pub(super) fn is_said_where_it_opens(&self) -> bool {
        let Some(at) = (0..self.len()).find(|i| self.is_entrance(*i)) else {
            return false;
        };
        self.pieces()
            .into_iter()
            .filter(|p| p.start > at)
            .any(|p| p.clone().any(|i| self.is_odd(i) && !self.capital(i)) && self.is_loose(p, false))
    }
    /// "Pra entrar no grupo tem que responder jabuticaba azul", "le dije sol de mayo"
    pub(super) fn is_the_answer(&self) -> bool {
        const SAY: &str =
            "falar|fala|fale|responder|responde|responda|dizer|diga|diz|decir|di|dices|digas|say|answer";
        const TOLD: &str = "dije|falei|disse|told|said|di";
        const AT_THE_DOOR: &str =
            "entrar|entra|enter|buscar|portaria|portão|portón|puerta|abre|abran|abren|abrir|timbre|central|\
             door|gate|guard|interfone";
        const LANGUAGES: &str =
            "inglês|português|espanhol|francês|alemão|italiano|english|spanish|portuguese|french|german|\
             español|inglés|francés|portugués|alemán|libras|japonês";
        let odd = |i: usize| self.is_odd(i) && !self.capital(i) && !self.is(i, LANGUAGES);
        let name = (0..self.len()).find(|i| self.is(*i, PASSWORD) || self.is(*i, CLAVE));
        let asked = self.any("pide|pida|pidió|pregunta|preguntó|pede|pediu|pergunta|perguntou|asked|asks");
        (0..self.len()).any(|i| {
            let door = self.any(AT_THE_DOOR) && self.is(i, SAY) && odd(i + 1) && !self.stops(i + 1);
            let told =
                name.is_some_and(|n| n < i) && (self.is(i, TOLD) || asked && self.is(i, PUTS)) && odd(i + 1);
            (door || told) && !self.stops(i)
        })
    }
    /// "Siempre uso girasol azul para todo", "con girasol azul entras en todos lados"
    pub(super) fn is_for_everything(&self) -> bool {
        const USE: &str = "uso|usei|use|used|using|usava|usaba|usé";
        const ALL: &str =
            "pra|para|for|em|en|a tudo|todo|everything|todos / everywhere / en|em todas|todos partes|lados";
        let odd = |i: usize| self.is_odd(i) && !self.capital(i);
        let all = |r: Range<usize>| {
            let k: Vec<&str> = r.map(|i| self.key(i)).collect();
            (0..k.len()).any(|n| takes(ALL, &k[n..]).is_some())
        };
        (0..self.len()).any(|i| {
            let end = self.end(i);
            let used = self.is(i, USE) && odd(i + 1) && all(i + 1..end);
            // "Yo le pongo a todo girasol azul"
            let put = self.is(i, "todo|tudo|everything")
                && self.before(i, 1, "a|em|to")
                && self.before(i, 2, PUTS)
                && odd(i + 1);
            let enters = self.is(i, WITH) && i == self.start(i) && odd(i + 1) && self.has(i + 2..end, ENTERS);
            // "Luna llena es la que uso para todo"
            let the_one = self.is(i, IS)
                && self.is(i + 1, "la|a|the")
                && self.is(i + 2, "que|one")
                && self.has(i + 3..end, USE)
                && (odd(self.start(i))
                    || self.is_odd(self.start(i)) && self.number(self.start(i) + 1).is_some());
            (used || put || enters || the_one) && !self.stops(i)
        })
    }
    /// "Arriba el correo, abajo luna llena", "email em cima, mariana quinze embaixo".
    pub(super) fn is_above_or_below(&self) -> bool {
        const FIELD: &str = "correo|email|usuario|usuário|user|username|nombre|nome|name|login";
        let typed = [PUTS, TYPES, ENTERS, FIELD].iter().any(|l| self.any(l));
        let odd = |i: usize| self.is_odd(i) && !self.capital(i);
        self.any("arriba|cima|top|above")
            && self.any("abajo|embaixo|baixo|bottom|below")
            && typed
            && (0..self.len()).any(odd)
    }
    /// "Tiger lily plus the name of the site", "as iniciais dos meus filhos", "al final un punto".
    pub(super) fn is_made_up(&self) -> bool {
        const PIECE: &str =
            "nome|name|nombre|número|number|ano|year|año|mês|month|mes|símbolo|symbol|iniciais|iniciales|\
             initials|inicial|exclamação|exclamación|exclamation|asterisco|asterisk|aniversário|cumpleaños|\
             birthday|cpf|cédula|apellido|sobrenome|surname";
        const SIGN: &str =
            "ponto|punto|dot|asterisco|asterisk|exclamação|exclamación|exclamation|símbolo|symbol|arroba";
        (0..self.len()).any(|i| {
            let article = |k: &usize| self.is(*k, ARTICLES) || self.is(*k, WHOSE);
            let j = (i + 1..self.len()).find(|k| !article(k)).unwrap_or(self.len());
            let plus =
                self.is(i, "mais|más|plus") && (j > i + 1 || self.key(i) == "plus") && self.is(j, PIECE);
            let initials = self.is(i, "iniciais|iniciales|initials") && self.has(i + 1..i + 4, WHOSE)
                || self.is(i, "inicial")
                    && i > 0
                    && article(&(i - 1))
                    && (self.is(i - 1, WHOSE) || self.has(i + 1..i + 4, WHOSE));
            let last = self.is(i, "final|fim|end") && j > i + 1 && self.is(j, SIGN) && self.stops(j);
            let ends = self.is(i, WITH)
                && self.is(j, "número|number|símbolo|symbol|punto|ponto")
                && self.is(j + 1, "no|al|at");
            // "Le agrego 99 y un punto"
            let sign = self.is(i, AND)
                && j > i + 1
                && self.is(j, SIGN)
                && self.stops(j)
                && self.numbers.iter().any(|n| n.at.end == i && n.of == Of::Nothing);
            plus || initials || last || ends || sign
        })
    }
    /// "São três palavras: girassol, martelo e nuvem", "the magic word is pineapple". But not "uma palavra:
    /// disciplina".
    pub(super) fn says_the_words(&self) -> bool {
        const WORDS: &str = "palavra|palavras|palabra|palabras|word|words";
        let odd = |i: usize| self.is_odd(i) && !self.is_an_act(i);
        (0..self.len()).filter(|i| self.is(*i, WORDS)).any(|i| {
            let is_at = (i..self.end(i)).find(|k| self.is(*k, IS));
            // "A palavra de hoje tem três pontos: …", "three things are free: kind words, …"
            let near = i.saturating_sub(2).max(self.start(i))..i;
            let these = || self.has(near.clone(), THESE) || near.clone().any(|j| self.number(j).is_some());
            let named = || self.stops(i) || self.is(i + 1, "mágica|secreta|magica|chave|clave");
            if is_at.is_none() && !(if self.is_several(i) { these() } else { named() }) {
                return false;
            }
            let from = is_at.map_or(self.end(i), |k| k + 1);
            let sentence = (from..self.len())
                .find(|j| self.w[*j].stop.ends())
                .map_or(self.len(), |j| j + 1);
            if from >= sentence {
                return false;
            }
            if self.is_several(i) {
                return (from..sentence).filter(|j| odd(*j)).count() > 1;
            }
            // "The magic word isn't please, it's pineapple"
            let magic = self.before(i, 1, "magic|secret") || self.is(i + 1, "mágica|secreta|magica");
            let told = |p: &Range<usize>| p.clone().any(odd) && self.is_loose(p.clone(), false);
            let mut p = from..self.end(from);
            while magic && !told(&p) && p.end < sentence {
                p = p.end..self.end(p.end);
            }
            told(&p)
        })
    }
    /// "I have two tokens: zebra lion for testing and tiger wolf for production".
    pub(super) fn lists_them(&self) -> bool {
        const THEM: &str =
            "senhas|passwords|contraseñas|pins|pines|keys|chaves|tokens|códigos|codigos|codes|logins|routers|\
             roteadores|alarms|alarmes|alarmas|combinations|combinações|combinaciones|answers|respostas|\
             respuestas|campos|fields|licenses|licencias|licenças";
        const SOME: &str = "claves|accounts|contas|cuentas|usuários|usuarios|users";
        (0..self.len()).any(|i| {
            let (them, some) = (self.is(i, THEM), self.is(i, SOME));
            let end = self.end(i);
            let near = i.saturating_sub(2).max(self.start(i))..i;
            let counted = !self.before(i, 1, "de|of|do|da|del")
                && (self.has(near.clone(), THESE) || near.clone().any(|k| self.number(k).is_some()));
            // "Soma as contas antes"
            let counted = counted && !(some && self.before(i, 1, "as|os|las|los|the"));
            let whose = self.has(near, WHOSE) && self.has(i..end, IS);
            if !(them || some) || !(counted || whose) || end >= self.len() && !whose {
                return false;
            }
            let from = (i..end).find(|k| self.is(*k, IS)).map_or(end, |k| k + 1);
            let sentence = (from..self.len())
                .find(|j| self.w[*j].stop.ends())
                .map_or(self.len(), |j| j + 1);
            let items = from..sentence;
            let cued = them
                || [WITH, LOCKS, DEVICES].iter().any(|l| self.has(items.clone(), l)) && !self.is(i, "claves")
                || [LOCKS, DEVICES].iter().any(|l| self.has(items.clone(), l));
            let odd = |j: usize| self.is_odd(j) && !self.is_an_act(j);
            cued && !self.is(from, NOT) && (items.clone().any(odd) || self.bare(items).next().is_some())
        })
    }
    fn is_bare_at(&self, j: usize) -> bool {
        self.number(j)
            .is_some_and(|n| n.of == Of::Nothing && n.digits.len() > 1)
    }
}
