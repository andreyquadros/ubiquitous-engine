//! What is said around a number and changes it: whether anybody only wished for it, whom it is for, what it
//! depends on, and where what is said of it ends.

use super::lexicon::{takes, Lang};
use super::quantity::{Kind, Quantity};
use super::rest::{narrows, CLOSES, PLACES, READY};
use super::words::{describes, has_content, means, without_leads, Sentence, OPEN};
use std::ops::Range;

const THE: &str = "o|a|os|as|um|uma|the|an|el|la|los|las|un|una";

/// Whether the number `q` is only wished for or planned, or is so on paper: "eu queria juntar 50 mil", "in
/// theory it takes 10 minutes".
pub fn only_meant(s: &Sentence, q: &Quantity, lang: &Lang) -> bool {
    const WISHED: &str =
        "queria|queriam|quis|quiseram|quero|pedi|pediu|pediram|esperava|esperavam|sonhava|pretendo|\
         pretendia|planejava / era|eram pra|para / ia|iam ser|custar|dar|ficar|pagar|cobrar|vender|ganhar|\
         render / wanted|wants|wanna|hoped|hoping|planned / asked for / supposed|meant to / was|were \
         going|gonna to? / quería|querían|quise|quiso|quiero|pedí|pidió|pidieron / iba|iban a / eran para / \
         se suponía";
    /// "Queria te contar que vendi 300 cursos"
    const TOLD: &str = "que|that|how|why|como|cómo";
    const PAPER: &str =
        "em|na teoria / em|num um? mundo ideal|perfeito / no papel / no melhor|pior dos casos|cenários / na \
         melhor|pior das hipóteses / idealmente / a princípio / in theory / on paper / in an|the ideal|\
         perfect world / in the best|worst case / at best|worst / ideally / en teoría / en el papel / en un \
         mundo ideal|perfecto / en el mejor|peor de los casos / en principio";
    let k = s.keys();
    let at = q.words.start;
    let own = s.clause(at).start;
    let wished = |i: usize| {
        let wish = takes(WISHED, &k[i..at]);
        wish.is_some_and(|n| !k[i + n..at].iter().any(|w| lang.is(w, TOLD)))
    };
    // "You want 3 cups" is what somebody is told to do.
    let want = |i: usize| i > 0 && k[i] == "want" && !lang.is(k[i - 1], "you|if|when");
    let paper = |c: Range<usize>| takes(PAPER, &k[without_leads(&s.words, c, lang)]).is_some();
    let before = own.checked_sub(1).map(|i| s.clause(i));
    (own..at).any(|i| wished(i) || want(i)) || paper(own..at) || before.is_some_and(paper)
}
/// Whether the words `k` begin with what has to be so first: "se você atrasar", "even if you pay".
pub fn depends_on(k: &[&str], lang: &Lang) -> bool {
    const IF: &str =
        "se|caso|if|unless / nem|mesmo|ainda|desde|contanto|sempre que / mesmo se / even if|though / as long \
         as / aunque / ni aunque|si / siempre que";
    if takes(READY, k).is_some() {
        return false;
    }
    // "Se hizo la campaña" is not a condition.
    match lang.code {
        "es" => k.first().is_some_and(|w| *w != "se") && takes(IF, k).is_some() || k.first() == Some(&"si"),
        _ => takes(IF, k).is_some(),
    }
}
/// Whether the words `k` say for whom, or from how many on: "a partir de 50 peças", "for students".
fn limits(k: &[&str], lang: &Lang) -> bool {
    const FROM: &str =
        "a partir de|del / acima|abaixo|mais|menos de / com|con mais|menos|más de / over|under|above|below # \
         / from|starting at? # / with? more|less than / más de / por encima|debajo de / até|hasta #";
    const FOR: &str = "pra|para|pras|pros|pro|for";
    /// "The rent, not counting power, costs 900 dollars"
    const WITHOUT: &str = "excluding / not|without counting|including";
    takes(FROM, k).is_some()
        || takes(WITHOUT, k).is_some()
        || lang.is(k[0], FOR) && k.len() > 1 && !aside(k, lang)
}
/// What begins like that and changes nothing: "pra mim", "for example", "para ser sincero".
pub fn aside(k: &[&str], lang: &Lang) -> bool {
    const NOTHING: &str =
        "pra|para mim|gente|nós|variar|falar|constar|completar|piorar|melhorar|valer / pra|para a gente|\
         galera / pra|para você|vocês|te|vc ter|terem|dar uma? ideia|noção / pra|para ser|sermos sincero|\
         sincera|honesto|honesta|justo|justa|exato|exata / for example|instance|real|sure|now|me|us|starters|\
         once|reference|context|fun / for the record / para mí|nosotros|variar / para que te|se|os hagas|\
         hagan|hagáis una idea / para ser sincero|sincera|honesto|honesta|exacto|exactos / por exemplo|\
         ejemplo";
    let closes = k.len() > 1 && lang.is(k[0], "pra|para|to|for") && lang.is(k[1], CLOSES);
    // What somebody does not want limits nothing: "pra não ficar só na cobrança". But "para no socios" does.
    let ends = ["ar", "er", "ir", "or", "se"];
    let avoids = k.len() > 2
        && lang.is(k[0], "pra|para")
        && lang.is(k[1], "não|no")
        && ends.iter().any(|e| k[2].ends_with(e));
    closes || avoids || takes(NOTHING, k).is_some()
}
/// Where what the number `q` is only true with begins, in the clause right before its own: "pra quem já é
/// aluno, o curso sai por 90 reais", "for students, however, it costs 90 dollars".
pub fn given(s: &Sentence, q: &Quantity, lang: &Lang) -> Option<usize> {
    let mut own = s.clause(q.words.start).start;
    let k = s.keys();
    loop {
        let c = without_leads(&s.words, s.clause(own.checked_sub(1)?), lang);
        if !c.is_empty() {
            let k = &k[c.clone()];
            return (depends_on(k, lang) || limits(k, lang)).then_some(c.start);
        }
        own = s.clause(own - 1).start;
    }
}
/// Whether something has to be so for the number `q`, and it was said long before it: "si inviertes 500 euros
/// al mes, durante 30 años, al 7%, acabas con unos 600.000".
fn given_before(s: &Sentence, q: &Quantity, lang: &Lang) -> bool {
    let k = s.keys();
    let mut at = s.clause(q.words.start).start;
    let mut first = true;
    while at > 0 {
        let c = without_leads(&s.words, s.clause(at - 1), lang);
        at = s.clause(at - 1).start;
        if c.is_empty() {
            continue;
        }
        if depends_on(&k[c.clone()], lang) {
            return !first;
        }
        if !narrows(&k[c], lang) {
            return false;
        }
        first = false;
    }
    false
}
/// Whether the number `q` is of what somebody has to know that is not shown with it: "before that it's 3
/// dollars", "uma pessoa que ganha 3 mil reais | deveria…", "en 10 minutos | el pegamento está seco", "aos 40
/// do segundo tempo", "the 14th".
pub fn lost(s: &Sentence, q: &Quantity, lang: &Lang) -> bool {
    const THAN_THAT: &str =
        "antes|depois|fora|acima|abaixo|além disso|disto|daquilo|dali|daí / menos|mais do? que isso / \
         before|after|under|over|above|below|besides that|this|then|it|its / less|more than that|this / \
         antes|después|aparte de? eso|esto / menos|más de|que eso / antes|después son|es|era|eran|cuesta";
    /// "Aos 40 do segundo tempo", "at age 20"
    const AGE: &str = "aos|às|à|age|aged|edad / a los";
    /// "El 14", "dia 20"
    const DAY: &str = "o|a|el|la|the|dia|día|day|nº|número|number";
    /// "A 30 quadros", which is how it does something.
    const RATE: &str = "a|at|al";
    const LEMME: &str = "lembro|lembrava|remember|recuerdo|acuerdo";
    let k = s.keys();
    let at = q.words.start;
    let c = without_leads(&s.words, s.clause(at), lang);
    let c = c.start.min(at)..c.end;
    let content = |r: Range<usize>| has_content(&s.words[r], lang);
    let after = content(q.words.end..c.end);
    // "Es gratis | después de las 8 | antes son 3 dólares la hora"
    let that = [c.start, s.part(at).start.clamp(c.start, at)];
    let that = that
        .iter()
        .any(|i| takes(THAN_THAT, &k[*i..at]).is_some_and(|n| !content(i + n..at)));
    let last = |n: usize, list: &str| at >= c.start + n && takes(list, &k[at - n..at]) == Some(n);
    let bare = q.kind == Kind::Bare;
    let day = bare && last(1, DAY) && c.start + 1 == at && !after;
    let aged = bare && (last(1, AGE) || last(2, AGE));
    // Whether something else is said after its clause.
    let goes_on = c.end < k.len() || s.halves.1;
    let priced = q.kind == Kind::Percent || q.kind == Kind::Money && lang.is(k[c.start], "por|for|pelos");
    // "No mínimo 3 centímetros, e testa antes", "pra economizar 500 reais por mês, eu troquei de plano"
    let must = [lang.limits, lang.bounds]
        .iter()
        .any(|l| takes(l, &k[c.start..at]).is_some());
    let to_do = lang.code != "en" && lang.is(k[c.start], "pra|para") && {
        let verb = k[c.start + 1];
        verb.chars().count() > 3 && ["ar", "er", "ir"].iter().any(|e| verb.ends_with(e))
    };
    // Not "com esse código a página carrega 3 vezes mais rápido".
    let near = at <= c.start + 3;
    let limit = near && !priced && !must && !to_do && narrows(&k[c.clone()], lang) && goes_on;
    let how = c.start + 1 == at && last(1, RATE) && (goes_on || c.start > 0) && q.kind != Kind::Percent;
    // "Uma pessoa que ganha 3 mil reais | deveria guardar 300"
    let which = goes_on && at >= c.start + 3 && describes(&s.words, at - 2) && means(s.words[at - 1], lang);
    let remembers = k[c.start..at].iter().any(|w| lang.is(w, LEMME));
    that || day || aged || limit || how || which || remembers || given_before(s, q, lang)
}
/// Whether the words before a number say that it is of all the others, or of what is no more: "the rest are
/// 20 dollars", "the old price was 80", "it used to be 80 cents".
pub fn of_others(s: &Sentence, r: &Range<usize>, lang: &Lang) -> bool {
    const REST: &str =
        "no|na|nos|nas|com|de|in|en|on|for|para|pra? o|os|as|the|el|la|los|las|lo rest|resto|outros|outras|\
         demais|others|demás|otros|otras / no|nos|nas|dos|das|aos|pros|pras resto|outros|outras|demais / \
         everybody|everyone|anybody|everything else / todos? los demás";
    const OLD: &str =
        "old|former|previous|antigo|antiga|antigos|antigas|anterior|anteriores|antiguo|antigua|antiguos|\
         antiguas|viejo|vieja|velho|velha";
    const WAS: &str = "was|were|era|eram|eran|custava|costaba|cost";
    let k = &s.keys()[r.clone()];
    let has = |list: &str| k.iter().any(|w| lang.is(w, list));
    let rest =
        takes(REST, k).is_some_and(|n| !k.get(n).is_some_and(|w| lang.is(w, "of|de|do|da|dos|das|del")));
    rest || has(OLD) && has(WAS) || takes("it used to be|cost", k).is_some()
}
/// The words `r` before a number, from where they tell of it: not "no posto da esquina | no centro tá 6,20",
/// which are two places, nor "el precio es | el precio subió a 90 euros", which was begun twice.
pub fn told_last(s: &Sentence, mut r: Range<usize>, lang: &Lang) -> Range<usize> {
    const WHEN: &str =
        "entre semana / los|las fines|sábados|domingos / weekends|weekdays / on? sundays|saturdays";
    /// "The problem is | well there are two problems"
    const AGAIN: &str = "well|okay|ok|look|listen|wait|bueno|mira|oye|bom|olha|peraí|pera|espera";
    let k = s.keys();
    if r.is_empty() {
        return r;
    }
    let place = |k: &[&str]| lang.is(k[0], PLACES) || takes(WHEN, k).is_some();
    let part = s.part(r.end - 1).start.max(r.start);
    if part > r.start && lang.is(k[part], AGAIN) {
        return without_leads(&s.words, part + 1..r.end, lang);
    }
    if part > r.start
        && place(&k[r.start..part])
        && narrows(&k[r.start..part], lang)
        && place(&k[part..r.end])
    {
        r.start = part;
    }
    // But "a casa nova e a moto nova custaram 30 mil" is of two things.
    let again = |j: usize| {
        let joins = |i: usize| i > r.start && [lang.and, lang.or].iter().any(|l| lang.is(k[i - 1], l));
        let Some(first) = k[r.start..j].iter().position(|w| *w == k[j]) else {
            return false;
        };
        let says = |i: &usize| means(s.words[*i], lang);
        // From where it is named: "moto nova".
        let i = j - (r.start..j).rev().take_while(says).count();
        let the = i > r.start && lang.is(k[i - 1], THE) && joins(i - 1);
        let first = r.start + first;
        let which = says(&(first + 1)) || lang.is(k[first + 1], "de|da|do|das|dos|of|del");
        let named = s.words[first].stop.is_none() && which;
        let another = the && (named || k[i..j].iter().any(|w| !k[r.start..i].contains(w)));
        says(&j) && !joins(j) && !another
    };
    if let Some(j) = (r.start + 1..r.end).rev().find(|j| again(*j)) {
        r.start = j - usize::from(lang.is(k[j - 1], THE));
    }
    r
}
/// The words `r` after a number, up to where something else is said after a silence: "50 reais de tecido |
/// hoje são 200 bolsas". `None` when that is what is said of the number: "um desconto de 50% | eu não dou nem
/// pra minha mãe".
pub fn told_first(s: &Sentence, r: Range<usize>, lang: &Lang) -> Option<Range<usize>> {
    let (w, k) = (&s.words[..], s.keys());
    // "38% em | três meses" is all one.
    let silent = |i: &usize| *i > 0 && w[i - 1].part != w[*i].part && !lang.is(&w[i - 1].key, OPEN);
    let Some(at) = r.clone().find(silent) else {
        return Some(r);
    };
    let rest = &k[at..r.end];
    let who = takes(lang.subjects, rest).is_some();
    if who && rest.iter().any(|w| lang.is(w, lang.not)) {
        return None;
    }
    let counts = w[at..r.end].iter().any(|t| t.is_number() || lang.counts(&t.key));
    // "1.200 ingressos | nas primeiras 48 horas", "uma dívida de 5 mil | se converte em 20 mil em dois anos"
    let changes = [lang.becomes, lang.changes, lang.rises, lang.falls];
    let becomes = rest.iter().take(2).any(|w| changes.iter().any(|l| lang.is(w, l)));
    let of_it = narrows(rest, lang) || becomes && !who;
    let other = who || counts && !of_it || [lang.now, lang.and].iter().any(|l| lang.is(rest[0], l));
    Some(if other { r.start..at } else { r })
}
/// Whether the last word before `end` asks for more: "but not on", "except".
pub fn cut_short(s: &Sentence, end: usize, lang: &Lang) -> bool {
    const BUT: &str = "except|exceto|excepto|menos|salvo|tirando|unless|but|mas|pero";
    end > 0 && [OPEN, BUT].iter().any(|l| lang.is(&s.words[end - 1].key, l))
}
