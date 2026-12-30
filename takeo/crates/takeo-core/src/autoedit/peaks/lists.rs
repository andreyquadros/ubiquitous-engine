//! What is said part by part: "três coisas", "a ordem é essa", "resumindo", "primeiro… segundo…".

use super::find::hearsay;
use super::lexicon::{takes, Lang};
use super::words::{
    acts, depends, excerpt, has_content, keys, letters, say, turns, without_joints, without_leads, Sentence,
    Tok,
};
use super::{phrase, Draft};
use crate::model::{Highlight, HighlightLook};
use crate::time::{Us, SEC};
use std::collections::BTreeSet;
use std::ops::Range;

/// The most letters and words of a title, which is read in one look.
const TITLE: usize = 60;
const TITLE_WORDS: usize = 11;
/// The same when what is before the number goes with it: "a garantia exclui três coisas".
const WHOLE: usize = 44;
const WHOLE_WORDS: usize = 8;
/// What nobody ticks off.
const WRONG: &str = "erros|problemas|cuidados|mistakes|problems|errores";
/// What says no and is there all the same.
const KEPT: &str = "não podem|pode|deve|devem faltar / não abro|abre|abrimos mão / não vivo|vive|fico sem / \
                    cant|dont live|do|go without / no pueden|puede|deben faltar / no vivo sin";
const IS: &str = "é|são|is|are|es|son";
/// What says of the parts that they are bad, gone or not wanted. Under "três coisas" alone the list would say
/// the opposite.
const AGAINST: &str = "livre|livres|exclui|excluem|proibiu|proíbe|proibiram|odeio|odeia|odeiam|detesto|\
                       detesta|faltou|faltam|faltaram|tirei|tirou|parei|parou|deixei|perdi|perdeu|promete|\
                       prometem|evito|evitei|cortei|joga|jogue|free|excludes|exclude|banned|forbids|hate|\
                       hates|missing|stopped|lost|promises|excluye|excluyen|prohibió|odio|odia|faltan|\
                       faltaron|dejé|perdí|prometen|evité|quité|tira|tiren|libre|libres";
/// "Uma pela frente e a outra pelos fundos": which of them it is, when there are two or more of the same.
const MARKS: &str = "o|a|the|el|la? um|uma|one|un|una|uno|outro|outra|other|another|otro|otra one?";
const WHEN: &str = "se|quando|if|when|si|cuando";
const WHICH: &str = "que|quem|who|that|which|quien|quienes";
const OTHER: &str = "o|a|the|el|la? outro|outra|other|another|otro|otra one?";
/// How something that is said right after is announced: "a regra é simples".
pub const EASY: &str =
    "simples|fácil|clara|claro|curta|curto|simple|easy|clear|short|sencilla|sencillo|fácil|corta|corto|essa|esse|\
     esta|este|this|ésta|éste|ésa|ése|assim|así";

/// Words before the name of where, when, how or whose. "No" is one of them in Portuguese and says no in the
/// other two.
fn with(lang: &Lang) -> &'static str {
    match lang.code {
        "pt" => "com|sem|de|do|da|dos|das|em|no|na|nos|nas|pra|pro|para|por|pelo|pela|pelos|pelas|até|às",
        "es" => "con|sin|de|del|al|en|para|por|desde|hasta",
        _ => "with|without|for|in|on|at|from|by|of|about",
    }
}
/// Articles, and what is between two names.
fn links(lang: &Lang) -> &'static str {
    match lang.code {
        "pt" => "o|a|os|as|um|uma|uns|umas|de|do|da|dos|das",
        "es" => "el|la|los|las|un|una|unos|unas|de|del",
        _ => "a|an|the|of",
    }
}
/// The parts of a list, in one sentence.
pub fn lists(s: &Sentence, next: Option<&Sentence>, lang: &Lang, out: &mut Vec<Draft>) {
    let k = s.keys();
    if s.question {
        return;
    }
    let find = |list: &str| (0..k.len()).find_map(|i| Some(i..i + takes(list, &k[i..])?));
    let order = find(lang.order).map(|x| (x, None));
    let summed = find(lang.summary).filter(|x| s.clause(x.start).start == x.start || x.start < 3);
    let mut ways = vec![
        summed.map(|x| (x, None)),
        counted(s, lang).map(|(x, n)| (x, Some(n))),
    ];
    // "Pra fechar, três recados: …": how many they are says more than that it ends.
    if let [Some((end, _)), Some((count, _))] = &ways[..] {
        if count.start >= end.end {
            ways.reverse();
        }
    }
    let mut all = std::iter::once(order).chain(ways).flatten();
    if let Some(d) = all.find_map(|(said, n)| announced(s, next, said, n, lang)) {
        out.push(d);
        return;
    }
    // "Primeiro lava a mão, segundo seca bem e terceiro põe a luva"
    if let Some(v) = ordered(s, 0..k.len(), None, lang).filter(|v| v.len() >= 3) {
        let at = v[0].start..v[v.len() - 1].end;
        out.push(told(4.4, s, &v, at, String::new(), "list-checks", lang));
    }
}
/// A number, and how many words it takes.
fn number(s: &Sentence, i: usize, lang: &Lang) -> Option<(f64, usize)> {
    let digits = || Some((s.words.get(i)?.key.parse::<f64>().ok()?, 1));
    lang.in_words(s.words.get(i..)?).or_else(digits)
}
/// "Três coisas", "duas chaves, ": the first words that say how many there are, whatever comes after them.
pub fn announces(s: &Sentence, lang: &Lang) -> Option<(Range<usize>, usize)> {
    let k = s.keys();
    (0..k.len()).find_map(|i| {
        let (n, taken) = number(s, i, lang)?;
        let after = i + taken;
        let listed = |i: &usize| lang.is(k[*i], lang.listed) || *i == after && s.words[*i].stop.is_some();
        let noun = (after..k.len().min(after + 2)).find(listed)?;
        (n >= 2.0).then_some((i..noun + 1, n as usize))
    })
}
/// "Três coisas", "três grandes coisas", "quatro telas:": the words that say of how many parts, and how many
/// they are.
fn counted(s: &Sentence, lang: &Lang) -> Option<(Range<usize>, usize)> {
    const OF_THEM: &str =
        "das|dos|dessas|desses|destas|destes / de las|los|estas|estos|esas|esos / of the|these|those|my";
    const INSTEAD: &str = "em|ao|en vez|invés de / instead of";
    const BEFORE: &str = "antes|antigamente|used|before";
    const NOW: &str = "agora|hoje|now|today|ahora|hoy";
    /// What may be said before the number when what comes next is just that.
    const THERE: &str = "são|son|are|is|theres|there|its";
    /// "Comprei dois modelos, gostei de um e devolvi o outro"
    const REFERS: &str = "um|uma|outro|outra|dois|duas|deles|delas|eles|elas|one|other|both|them|uno|otro|\
                          otra|dos|ellos|ellas";
    /// More words than this are not the name of a part.
    const MOST: usize = 5;
    let k = s.keys();
    for i in 0..k.len() {
        let Some((n, taken)) = number(s, i, lang).filter(|(_, taken)| i + taken < k.len()) else {
            continue;
        };
        let after = i + taken;
        // "Três coisas", "três grandes coisas"
        let noun = k[after..s.clause(after).end]
            .iter()
            .take(3)
            .position(|w| lang.is(w, lang.listed));
        // "São quatro telas, dados pessoais, endereço, dependentes e documentos"
        let other = || {
            let units = [lang.time, lang.money, lang.times];
            let unit = units.iter().any(|u| lang.is(k[after], u)) || lang.is_weak(k[after]);
            // "Dos cuentas separadas, …"
            let end = s.clause(after).end - 1;
            let fits = end - after <= 1 && !lang.is_weak(k[end]);
            (!unit && fits).then_some(end - after)
        };
        let strict = noun.is_none();
        let Some(noun) = noun.or_else(other) else {
            continue;
        };
        let instead = |j: usize| takes(INSTEAD, &k[j..i]) == Some(i - j);
        if !(2.0..=8.0).contains(&n) || n.fract() != 0.0 || (i.saturating_sub(4)..i).any(instead) {
            continue;
        }
        let said = i..after + noun + 1;
        let next = s.clause(said.end - 1).end;
        let follows = |c: usize| {
            let first = without_leads(&s.words, c..s.clause(c).end, lang);
            !first.is_empty() && number(s, first.start, lang).is_some()
        };
        // "Se você tiver duas dessas três coisas", "das três opções, duas são ruins"
        let some = takes(OF_THEM, &k[after..]).is_some();
        let of_them = i > 0 && lang.is(k[i - 1], "das|dos|las|los|the") && next < k.len() && follows(next);
        // "Antes a gente tinha três planos, bronze, prata e ouro, agora é um só"
        let before = |j: usize| lang.is(k[j], BEFORE) && !lang.is(k[j + 1], "de|que|del|you|i|we");
        let was = (0..i).any(before) && k[said.end..].iter().any(|w| lang.is(w, NOW));
        // "São três passos, quer dizer, quatro", but not "três regras: não correr, …"
        let instead = |n: usize| next + n == s.clause(next).end || number(s, next + n, lang).is_some();
        let wrong = next < k.len() && takes(lang.corrects, &k[next..]).is_some_and(instead);
        // "Duas coisas boas e uma ruim"
        let more = (said.end..next.saturating_sub(1)).any(|j| {
            lang.is(k[j], lang.and)
                && (lang.is(k[j + 1], lang.one) || lang.counts(k[j + 1]) || s.words[j + 1].is_number())
        });
        if some || of_them || was || wrong || more || hearsay(s, i, lang) {
            return None;
        }
        let whole = n as usize;
        if strict {
            let colon = s.words[next - 1].colon;
            // "Uma foto, duas fontes, três informações" is a list of what is counted, not of fonts.
            let before = s.clause(i).start.checked_sub(1).map(|e| s.clause(e).start);
            let mut beside = [Some(next).filter(|c| *c < k.len()), before]
                .into_iter()
                .flatten();
            if !colon && beside.any(follows) {
                continue;
            }
            // Only when what follows is just that: in "a casa tem três quartos, sala e cozinha" those are not
            // the rooms.
            let lead = without_leads(&s.words, 0..i, lang);
            let last = s.clause(i).start.max(lead.start)..i;
            let alone = match last.is_empty() {
                // "Quatro telas, dados pessoais, endereço, …", but not "dois ovos, uma xícara de farinha e uma
                // pitada de sal"
                true => {
                    lead.is_empty()
                        && whole > 2
                        && !(next..k.len()).any(|i| lang.is(k[i], lang.one) || s.words[i].is_number())
                }
                false => k[without_leads(&s.words, last, lang)]
                    .iter()
                    .all(|w| lang.is(w, THERE)),
            };
            // "Tengo dos cuentas, una personal y otra profesional"
            let marked = || {
                let parts = divided(s, &parts(s, next..k.len(), Some(whole), lang), Some(whole), lang)?;
                marks(s, &parts, lang).map(|_| ())
            };
            if !colon && !alone && marked().is_none() {
                continue;
            }
            let named = || {
                let parts = items(s, next..k.len(), Some(whole), lang)?;
                // "Os dependentes e os documentos". But "um de 6 e uma de 9" are only two.
                let last = parts[whole - 1].start;
                let since = if whole > 2 {
                    parts[whole - 2].end
                } else {
                    last.saturating_sub(1)
                };
                let and = (since..last).any(|i| lang.is(k[i], lang.and) || lang.is(k[i], lang.or));
                (colon || and && parts.iter().all(|p| p.len() <= MOST)).then_some(())
            };
            if named().is_none() && ordered(s, next..k.len(), Some(whole), lang).is_none() {
                continue;
            }
        } else if next < k.len() && !s.words[next - 1..].iter().any(|t| t.colon) {
            let refers = |p: &Range<usize>| p.len() > 1 && lang.is(k[p.end - 1], REFERS);
            let named = ordered(s, next..k.len(), Some(whole), lang).is_some();
            if !named && items(s, next..k.len(), Some(whole), lang).is_some_and(|v| v.iter().any(refers)) {
                return None;
            }
        }
        return Some((said, whole));
    }
    None
}
/// The list that is announced with the words `said`, of `n` parts when it was said how many.
fn announced(
    s: &Sentence,
    next: Option<&Sentence>,
    said: Range<usize>,
    n: Option<usize>,
    lang: &Lang,
) -> Option<Draft> {
    /// Further than this a colon is of something else.
    const FAR: usize = 14;
    const OPENS: &str =
        "só? tem|temos|há|existem|existe|são só? / there are|is / theres|its really? just|only? / solo? hay|\
         son solo?";
    let k = s.keys();
    let end = s.clause(said.end - 1).end;
    // "Três tipos de pessoas"
    let goes_on = n.is_some()
        && said.end < end
        && end - said.end <= 4
        && lang.is(k[said.end], "de|da|do|of|para|pra|for|to");
    let mut title = said.start..if goes_on { end } else { said.end };
    // "Três coisas que eu parei de fazer", and "a garantia exclui três coisas" with what is before them.
    let fits = |r: &Range<usize>, most: usize, words: usize| {
        r.len() <= words && letters(&s.words[r.clone()]) <= most
    };
    let first = without_leads(&s.words, s.clause(said.start).start..said.start, lang).start;
    let first = first + takes(OPENS, &k[first..end]).unwrap_or(0);
    let first = first.min(said.start);
    let about = n.is_some() && has_content(&s.words[first..said.start], lang);
    if about && fits(&(first..title.end), WHOLE, WHOLE_WORDS) {
        title.start = first;
    }
    // "When you escalate there are | three things they need"
    let whose = n.is_some() && said.end < end && lang.is(k[said.end], "que|that|you|we|they|i|he|she|people");
    if about && whose && !fits(&(title.start..end), WHOLE, TITLE_WORDS) {
        title.start = said.start;
    }
    let most = if title.start < said.start { WHOLE } else { TITLE };
    if n.is_some() && fits(&(title.start..end), most, TITLE_WORDS) {
        title.end = end;
    }
    // Without all of it the list says the opposite.
    if title != (first..end) && k[first..end].iter().any(|w| lang.is(w, AGAINST)) {
        return None;
    }
    // Where the parts begin, what is over them, and how far that goes. After a colon, whatever is said before
    // it: "três passos, anota aí: baixa, instala e configura".
    let mut ways: Vec<(usize, Range<usize>, usize)> = vec![];
    let colon = (said.end - 1..k.len().min(said.end + FAR)).find(|i| s.words[*i].colon);
    if let Some(at) = colon.map(|i| i + 1) {
        // "Tem quatro cores, mas a amarela acabou: azul, verde, amarela e preta"
        if (end..at).any(|i| s.words[i - 1].stop.is_some() && lang.is(k[i], "mas|but|pero|porém")) {
            return None;
        }
        ways.push((at, title.clone(), end));
    }
    // "Os três erros mais comuns são | não medir, não anotar e não revisar"
    let are = (said.end..end.min(said.end + 4)).find(|i| lang.is(k[*i], "são|are|son"));
    if let Some(i) = are.filter(|_| n.is_some() && colon.is_none()) {
        ways.push((i + 1, title.start..i, i));
    }
    // "A sequência é | agachamento, afundo e descanso"
    let verb = n.is_none() && said.end < end && lang.is(k[said.end - 1], "é|fica|is|goes|es|queda");
    if verb && !lang.is(k[said.end], EASY) && !lang.is(k[said.end], "que|that") {
        ways.push((said.end, title.clone(), said.end));
    }
    ways.push((end, title, end));
    // "As duas coisas" were told before.
    let known = said.start > 0
        && lang.is(k[said.start - 1], lang.known)
        && !k.get(said.end).is_some_and(|w| lang.is(w, "que|that|you|i"));
    let parts =
        |of: &Sentence, r: Range<usize>| ordered(of, r.clone(), n, lang).or_else(|| items(of, r, n, lang));
    // They come after that: in this sentence, or they are the next one.
    let (of, items, mut title, reach) = ways.into_iter().find_map(|(from, title, reach)| {
        if let Some(v) = parts(s, from..k.len()) {
            return Some((s, v, title, reach));
        }
        let x = next.filter(|_| from == k.len() && !known)?;
        Some((x, parts(x, 0..x.words.len())?, title, reach))
    })?;
    // "Resumindo, três coisas: …", when nobody could tell which.
    if n.is_none()
        && number(of, items[0].start, lang).is_some_and(|(_, taken)| {
            let more = keys(&of.words[items[0].clone()]);
            more.iter().skip(taken).any(|w| lang.is(w, lang.listed)) || of.words[items[0].end - 1].colon
        })
    {
        return None;
    }
    title = without_leads(&s.words, title, lang);
    // "Nunca misture estas três coisas", "corte três alimentos": without all of it the list says the opposite.
    let clause = s.clause(said.start).start..reach;
    let denies = |w: &&str| lang.is(w, lang.turns) || lang.is(w, lang.drops);
    let never = k[clause.clone()].iter().any(denies);
    let kept = clause.clone().any(|i| takes(KEPT, &k[i..clause.end]).is_some());
    if never {
        title = first..reach;
        if !fits(&title, TITLE, TITLE_WORDS) {
            return None;
        }
    }
    let wrong = k[said.clone()].iter().any(|w| lang.is(w, WRONG));
    // "A ordem é essa" is what the numbers of the lines already say, and "então é isso" says nothing.
    let empty = !never && takes(lang.order, &k[said.start..]).is_some()
        || !has_content(&s.words[title.clone()], lang);
    let kicker = if empty {
        String::new()
    } else {
        say(&s.words[title])
    };
    let icon = match (never && !kept, wrong) {
        (true, _) => "circle-x",
        (_, true) => "triangle-alert",
        _ => "list-checks",
    };
    let at = items[0].start..items[items.len() - 1].end;
    let score = if n.is_some() { 4.4 } else { 4.8 };
    Some(told(score, of, &items, at, kicker, icon, lang))
}
/// The parts `v` of a sentence, each one in its line when it is said, and when that is.
fn lines(s: &Sentence, v: &[Range<usize>], kicker: String, icon: &str) -> (Highlight, Vec<Us>) {
    let lines: Vec<String> = v.iter().map(|i| say(&s.words[i.clone()])).collect();
    let what = Highlight {
        look: HighlightLook::List,
        kicker,
        text: lines.join("\n"),
        icon: icon.into(),
        ..Highlight::default()
    };
    (what, v.iter().map(|i| s.words[i.start].at.start).collect())
}
/// `at`: all that is said of them.
fn list(score: f32, s: &Sentence, v: &[Range<usize>], at: Range<usize>, lang: &Lang) -> Draft {
    let (what, beats) = lines(s, v, String::new(), "list-checks");
    Draft::new(score, s, at, what, beats, lang)
}
/// The same, when what is left out between them is only said in passing: "o preço, porque sem preço ninguém
/// compra, o prazo".
fn told(
    score: f32,
    s: &Sentence,
    v: &[Range<usize>],
    at: Range<usize>,
    kicker: String,
    icon: &str,
    lang: &Lang,
) -> Draft {
    let (what, beats) = lines(s, v, kicker, icon);
    let whole = |i: &Range<usize>| s.clause(i.start).start..s.clause(i.end - 1).end;
    let said: BTreeSet<usize> = v.iter().flat_map(whole).collect();
    let turned = said
        .iter()
        .filter(|i| lang.is(&s.words[**i].key, lang.turns))
        .count();
    let shown = turns(&what.text, lang);
    if turned > shown || depends(&s.words, at.end, lang) {
        return Draft::new(score - 20.0, s, at, what, beats, lang);
    }
    Draft::denying(score, s, at, what, beats)
}
/// "Clica aqui, clica aqui, clica nesse outro": who only reads it learns nothing.
fn distinct(s: &Sentence, v: &[Range<usize>]) -> bool {
    let k = s.keys();
    (1..v.len()).all(|i| v[..i].iter().all(|p| k[p.clone()] != k[v[i].clone()]))
}
/// Where what is told begins, after the "primeiro" before word `at`: "primeiro | de tudo", "a primeira | coisa
/// que eu faço é", "a terceira, | que muita gente pula, é".
fn after_name(s: &Sentence, mut at: usize, lang: &Lang) -> usize {
    const TOP: &str = "de tudo|todos|todas|todo / mais? nada / of all / off / que nada|todo";
    let k = s.keys();
    let is = |i: usize, list: &str| k.get(i).is_some_and(|w| lang.is(w, list));
    let joined = |i: usize| i > 0 && s.words[i - 1].stop.is_none();
    at += takes(TOP, &k[at.min(k.len())..]).unwrap_or(0);
    let noun = joined(at) && is(at, lang.step);
    at += usize::from(noun);
    // "A primeira coisa que eu faço é"
    if noun && joined(at) && is(at, "que|that|you|i|we") {
        let end = s.clause(at).end;
        at = (at..end).find(|i| is(*i, "é|is|es")).unwrap_or(at);
    }
    if !joined(at) && is(at, "que|which|that|who") {
        let end = s.clause(at).end;
        at = if is(end, "é|is|es") { end } else { at };
    }
    at + usize::from(is(at, "é|is|es"))
}
/// Without who does it: "você manda o currículo", "you want to back everything up". When it is not always the
/// same who does it, that is part of it: "eu gravo, ele edita".
fn done(s: &Sentence, v: &mut [Range<usize>], lang: &Lang) {
    const WANT: &str =
        "you|we|i want|need|have|got to / you|we|i wanna|gotta|should|can / você|vocês|tu|cê|a gente? tem|\
         precisa que|de?";
    const WHO: &str = "ele|ela|eles|elas|he|she|they|it|its|él|ella|ellos|ellas";
    let k = s.keys();
    let who = |i: &Range<usize>| takes(lang.subjects, &k[i.clone()]).map(|n| &k[i.start..i.start + n]);
    let mut all = v.iter().filter_map(who);
    let first = all.next();
    let you = first.is_some_and(|w| lang.is(w[0], "você|vocês|cê|tu|you|tú|usted|ustedes"));
    let same = first.is_none_or(|first| all.all(|x| x == first));
    if !same || !you && v.iter().any(|i| lang.is(k[i.start], WHO)) {
        return;
    }
    for i in v {
        let k = &k[i.clone()];
        let who = takes(WANT, k).max(takes(lang.subjects, k)).unwrap_or(0);
        i.start += if who < i.len() { who } else { 0 };
    }
}
/// "Primeiro, arruma um problema de verdade, segundo, um pouquinho todo dia, e terceiro, mostra o que você fez"
fn ordered(s: &Sentence, r: Range<usize>, n: Option<usize>, lang: &Lang) -> Option<Vec<Range<usize>>> {
    const WORDS: usize = 9;
    /// "Primeira semana a gente planeja": that is when, not which one of them.
    const PERIODS: &str =
        "mês|semana|dia|aula|vez|ano|parcela|hora|encontro|módulo|fase|month|week|day|lesson|time|year|hour|\
         class|mes|día|clase|año";
    const COUNTS: [&str; 5] = [
        "um|uma|one|uno|una",
        "dois|duas|two|dos",
        "três|three|tres",
        "quatro|four|cuatro",
        "cinco|five",
    ];
    const THE: &str = "na|no|nas|nos|o|a|as|os|the|el|la|lo / in the / en el|la|lo";
    let k = s.keys();
    // Where each one begins, where what it says does, and whether that is what it "is".
    let mut starts: Vec<(usize, usize, bool)> = vec![];
    let mut at = r.start;
    while at < r.end {
        let clause = at..s.clause(at).end.min(r.end);
        at = clause.end;
        // "A segunda é o prazo e a terceira é a garantia"
        let ands = (clause.start + 1..clause.end).filter(|i| lang.is(k[*i], lang.and));
        for start in std::iter::once(clause.start).chain(ands) {
            let from = without_leads(&s.words, start..clause.end, lang).start;
            let from = from + takes(THE, &k[from.min(k.len())..]).unwrap_or(0);
            // "Number one, mute your mic"
            let from = from + takes("number|número", &k[from.min(k.len())..]).unwrap_or(0);
            if from >= clause.end {
                continue;
            }
            let i = starts.len();
            let nth = lang.ordinals.get(i).is_some_and(|o| lang.is(k[from], o));
            // "Na última conversa com o gestor", "uma, não deixa pra última hora, e duas, …"
            let last = n.is_some_and(|n| i > 0 && i + 1 == n) && lang.is(k[from], "último|última|last");
            let count = COUNTS.get(i).is_some_and(|c| lang.is(k[from], c)) && s.words[from].stop.is_some();
            if nth || last || count {
                if s.words[from].stop.is_none() && k.get(from + 1).is_some_and(|w| lang.is(w, PERIODS)) {
                    return None;
                }
                let at = after_name(s, from + 1, lang);
                starts.push((start, at, lang.is(k[at - 1], "é|is|es")));
            }
        }
    }
    let ends = starts.iter().skip(1).map(|x| x.0).chain([r.end]);
    let part = |(x, end): (&(usize, usize, bool), usize)| {
        let r = x.1..end.max(x.1 + 1).min(k.len());
        // "Turn your camera on"
        let whole = without_leads(&s.words, r.start..s.clause(r.start).end.min(r.end), lang);
        let whole =
            Some(whole).filter(|r| (2..=WORDS).contains(&r.len()) && has_content(&s.words[r.clone()], lang));
        whole
            .or_else(|| excerpt(&s.words, r, WORDS, lang))
            .filter(|e| e.end <= end)
    };
    let mut v: Vec<_> = starts.iter().zip(ends).map(part).collect::<Option<_>>()?;
    done(s, &mut v, lang);
    // "O primeiro é caro, o segundo é ruim": of what?
    let bare = v.iter().zip(&starts).all(|(p, x)| p.len() == 1 && x.2);
    (v.len() >= 2 && n.is_none_or(|n| n == v.len()) && !bare && distinct(s, &v)).then_some(v)
}
/// "Quem eu sou, o que aconteceu, o que eu quero e em que tom": the parts of one question.
pub fn asked(s: &Sentence, lang: &Lang, out: &mut Vec<Draft>) {
    const WORDS: usize = 6;
    const TURNS: &str = "porque|pois|mas|porém|agora|because|cause|but|now|pues|pero|ahora";
    let k = s.keys();
    if s.question {
        return;
    }
    // Where each one begins: after a comma, or after the "and" of the last one.
    let begins = |i: usize| takes(lang.asks, &k[i..]).is_some_and(|n| i + n < k.len() + 1);
    let mut v: Vec<Range<usize>> = vec![];
    let mut at = 0;
    while at < k.len() {
        let clause = at..s.clause(at).end;
        at = clause.end;
        let and = (clause.start + 1..clause.end.saturating_sub(1))
            .find(|i| lang.is(k[*i], lang.and) && begins(i + 1));
        let parts = match and {
            Some(i) => vec![clause.start..i, i + 1..clause.end],
            None => vec![clause],
        };
        for p in parts {
            let from = without_leads(&s.words, p.clone(), lang).start.min(p.end - 1);
            let from = if begins(p.start) { p.start } else { from };
            // "…, porque quanto vendeu todo mundo sabe" is not one more of them.
            if k[p.start..from].iter().any(|w| lang.is(w, TURNS)) {
                v.clear();
                continue;
            }
            // The first one comes after the verb: "eu sempre falo quem eu sou".
            let first = || (p.start..p.end).find(|i| begins(*i)).filter(|_| v.is_empty());
            match Some(from).filter(|i| begins(*i)).or_else(first) {
                Some(i) if p.end - i <= WORDS => v.push(i..p.end),
                _ if v.len() >= 3 => at = k.len(),
                _ => v.clear(),
            }
        }
    }
    let fine = |p: &Range<usize>| p.len() >= 2;
    if !(3..=6).contains(&v.len()) || v.iter().filter(|p| fine(p)).count() + 1 < v.len() {
        return;
    }
    let at = v[0].start..v[v.len() - 1].end;
    out.push(list(4.0, s, &v, at, lang));
}
/// "Primeiro separa os dados, depois calcula, aí pergunta quantas respostas tem"
pub fn sequence(s: &Sentence, lang: &Lang, out: &mut Vec<Draft>) {
    const LETTERS: usize = 56;
    const PERIODS: &str = "mês|semana|dia|aula|vez|ano|month|week|day|lesson|time|year|mes|día|clase|año";
    let k = s.keys();
    let w = &s.words[..];
    if s.question {
        return;
    }
    let starts: Vec<usize> = (0..k.len())
        .filter(|i| *i == 0 || w[i - 1].stop.is_some())
        .collect();
    let begins = |i: usize, with: &str| {
        let after = |i: usize| takes(with, k.get(i..)?).map(|n| i + n);
        after(i).or_else(|| after(without_leads(w, i..k.len(), lang).start))
    };
    let Some((first, from)) = starts.iter().find_map(|i| Some((*i, begins(*i, lang.first)?))) else {
        return;
    };
    // "Primeiro mês você paga 50, depois você paga 100": that is when.
    if w[from - 1].stop.is_none() && k.get(from).is_some_and(|w| lang.is(w, PERIODS)) {
        return;
    }
    // "Primeiro é o gerente que assina, depois é o cliente": all of them say so.
    let being = k.get(from).is_some_and(|w| lang.is(w, IS));
    let from = Some(after_name(s, from, lang))
        .filter(|x| !being || *x != from + 1)
        .unwrap_or(from);
    let mut parts: Vec<Range<usize>> = std::iter::once(from..from).collect();
    for i in starts.iter().filter(|i| **i > first) {
        if let Some(from) = begins(*i, lang.next) {
            // "E só depois, | só depois mesmo, …"
            if from < k.len() && w[from - 1].stop.is_some() && begins(from, lang.next).is_some() {
                continue;
            }
            // "Primeiro, calma, depois a gente olha o extrato", without that "calma"
            if parts.len() == 1 && parts[0].start >= *i {
                return;
            }
            // "E só depois, só depois mesmo, você pensa no anúncio"
            let from = from + usize::from(k.get(from).is_some_and(|w| lang.is(w, "mesmo|mismo")));
            if parts.last().is_some_and(|p| p.is_empty() && parts.len() > 1) {
                parts.pop();
            }
            parts.push(from..from);
        }
        // "…, and while that's going, melt the butter"
        let meanwhile = without_leads(w, *i..k.len(), lang).start;
        if k.get(meanwhile)
            .is_some_and(|w| lang.is(w, "while|enquanto|mientras"))
        {
            continue;
        }
        // What is said between two of them belongs to the first one, as far as it can be read.
        if let Some(p) = parts.last_mut() {
            let end = s.clause((*i).max(p.start).min(k.len() - 1)).end;
            if p.start == p.end || letters(&w[p.start.min(end)..end]) <= LETTERS {
                p.end = end.max(p.start);
            }
        }
    }
    if parts[0].is_empty() {
        parts[0].end = s.clause(from.min(k.len() - 1)).end.max(from);
    }
    for p in &mut parts {
        *p = p.start.min(k.len())..p.end.min(k.len());
        // "Primeiro que eu não gosto, depois que é caro"
        p.start += usize::from(p.len() > 2 && lang.is(k[p.start], "que"));
    }
    if parts.iter().all(|p| !p.is_empty()) {
        done(s, &mut parts, lang);
    }
    let fine = |p: &Range<usize>| {
        p.len() >= 2 && letters(&w[p.clone()]) <= LETTERS && has_content(&w[p.clone()], lang)
    };
    if !(3..=6).contains(&parts.len()) || !parts.iter().all(fine) || !distinct(s, &parts) {
        return;
    }
    let at = first..parts[parts.len() - 1].end;
    out.push(list(4.2, s, &parts, at, lang));
}
/// The parts of an enumeration, `n` of them when it was said how many.
fn items(s: &Sentence, r: Range<usize>, n: Option<usize>, lang: &Lang) -> Option<Vec<Range<usize>>> {
    /// Longer than this it is a sentence, not a part.
    const WORDS: usize = 10;
    const LETTERS: usize = 60;
    /// With no more words than this it is the name of something.
    const SHORT: usize = 3;
    /// Said of all of them it says nothing: "é barato, é rápido".
    const BEING: &str = "é|são|is|are|its|es|son";
    const THERE: &str = "tem|há|hay|theres / there is|are";
    /// "Um curso só" is not any course, and "a regra é simples" is a sentence.
    const ONLY: &str =
        "só|somente|apenas|único|única|only|single|solo|sola|sólo|é|são|tá|está|is|are|es|son|não|not|no";
    /// With these the first word says something.
    const FIXED: &str = "de graça|manhã|tarde|noite|madrugada|qualidade|fácil|perto|longe / a seco|vapor|\
                         mão|pé|vista|prazo|jato|laser / a few|little|lot|bit|couple / um|uma|un|una pouco|\
                         litro|quilo|metro|par|poco|kilo|punhado|pitada / o|a|os|as|el|la|los|las de|do|da|\
                         dos|das|del|tuya|tuyo|mía|mío|sua|seu|minha|meu";
    /// Words that go before what they are about, and with which leads something else is said: "cara de verdade".
    const OWN: &str =
        "cara|pessoal|gente|bem|bom|like|well|right|just|só|bueno|bien|solo|sólo|agora|now|ahora|olha|olhem|\
         olhe|mira|miren";
    let w = &s.words[..];
    let k = s.keys();
    let link = |w: &str| lang.is(w, links(lang));
    let clauses = parts(s, r, n, lang);
    // "Tem o governo provisório, que vai de 30 a 34, tem o constitucional, de 34 a 37, e tem o Estado Novo"
    let there = |c: &Range<usize>| takes(THERE, &k[without_leads(w, c.clone(), lang)]).is_some();
    let each = clauses.iter().filter(|c| there(&c.0)).count();
    let mut v: Vec<Range<usize>> = if each >= 2 && n.unwrap_or(each.max(3)) == each {
        clauses.into_iter().map(|c| c.0).filter(there).collect()
    } else {
        divided(s, &clauses, n, lang)?
    };
    let asks = |i: &Range<usize>| takes(lang.asks, &k[i.clone()]).is_some();
    // "Quem controla o estoque, controla o caixa" is a sentence.
    let who = |i: &&Range<usize>| {
        let first = without_joints(w, (*i).clone(), lang).start;
        lang.is(k[first], "quem|quien|who|whoever|se|if|si|quando|when|cuando")
    };
    let many = v.iter().filter(who).count();
    if n.is_none() && many > 0 && many < v.len() && !v.iter().all(asks) {
        return None;
    }
    // "Resumindo, a gente trabalha com pix, cartão e boleto": those are not three things that are said.
    if n.is_none() {
        let first = |i: &Range<usize>| without_joints(w, i.clone(), lang).start;
        let who = |i: &Range<usize>| {
            takes(lang.subjects, &k[first(i)..i.end]).is_some()
                || lang.is(k[first(i)], lang.he) && !link(k[first(i)])
        };
        let named = |i: &Range<usize>| link(k[first(i)]) && !lang.is(k[first(i)], with(lang)) && !who(i);
        let (one, rest) = v.split_first()?;
        if who(one) && (rest.iter().any(named) || rest.iter().all(|i| i.end - first(i) <= 2)) {
            return None;
        }
    }
    // "Uma é aprovar a fase, e a outra é contratar uma pessoa"
    const EACH: &str =
        "o|a|the|el|la? um|uma|outro|outra|terceiro|terceira|último|última|one|other|another|third|last|uno|\
         una|otro|otra|tercero|tercera coisa|parte|opção|thing|part|option|cosa|opción? é|is|es to?";
    // "Uma pela frente e a outra pelos fundos"
    let marks = marks(s, &v, lang);
    if let Some(n) = &marks {
        for (i, n) in v.iter_mut().zip(n) {
            i.start = without_joints(w, i.clone(), lang).start + n;
        }
    }
    // "Não é o preço, não é o prazo, é o atendimento"
    let denied = v
        .iter()
        .any(|i| lang.is(k[without_joints(w, i.clone(), lang).start], lang.not));
    // "That awful screen", but not "that the price is high".
    let that = |i: &usize| k[*i] == "that" && !k.get(i + 1).is_none_or(|w| lang.is(w, lang.he) || link(w));
    for i in &mut v {
        let from = without_joints(w, i.clone(), lang).start;
        i.start = (i.start..from).find(that).unwrap_or(from);
        let leads = |i: usize| {
            lang.is(k[i], lang.leads)
                && !lang.is(k[i], OWN)
                && !that(&i)
                && !(denied && lang.is(k[i], "é|es|is|its"))
        };
        // "E aí sim cobra"
        i.start += takes("aí|ahí|então|entonces sim|sí", &k[i.clone()])
            .filter(|n| *n < i.len())
            .unwrap_or(0);
        while i.len() > 1 && leads(i.start) {
            i.start += 1;
        }
        i.start += takes(EACH, &k[i.clone()]).filter(|n| *n < i.len()).unwrap_or(0);
    }
    // "A gente falou de margem, de giro e de fluxo de caixa", but not "a falta de tempo e de dinheiro".
    let second = k[v.get(1)?.start];
    let alone = marks.is_none() && !lang.is(k[v[0].start], with(lang));
    if alone && lang.is(second, with(lang)) && v[1..].iter().all(|i| k[i.start] == second) {
        let first = v[0]
            .clone()
            .find(|i| k[*i] == second)
            .filter(|i| i + 1 < v[0].end)?;
        if takes(lang.subjects, &k[v[0].clone()]).is_none()
            || k[v[0].start..first].iter().any(|w| lang.is(w, lang.turns))
        {
            return None;
        }
        v[0].start = first;
    }
    // "O que aconteceu", "what happened": the question is what it is.
    for i in v.iter_mut().filter(|i| !asks(i)) {
        let now = usize::from(i.len() > 1 && lang.is(k[i.start], "agora|now|ahora"));
        i.start += takes(THERE, &k[i.start + now..i.end])
            .filter(|n| now + n < i.len())
            .map_or(0, |n| now + n);
    }
    // "A de ingredientes, a de receitas e a de preço": what they all begin with says nothing. But "sem açúcar,
    // sem glúten e sem lactose" is not a list of sugar, gluten and lactose, nor is "se tem multa, se tem
    // fidelidade" of fines.
    let says = |t: &Tok| {
        lang.is(&t.key, lang.turns) || lang.is(&t.key, lang.added) || lang.is(&t.key, "se|if|whether|si")
    };
    // And "o pão sai da mesa, o arroz vira integral" are whole sentences.
    let whole = v.iter().all(|i| i.len() > SHORT);
    let alike = |v: &[Range<usize>], n: usize| {
        v.iter()
            .all(|i| i.len() > n && k[i.start + n] == k[v[0].start + n])
    };
    let fixed = v.iter().any(|i| takes(FIXED, &k[i.clone()]).is_some()) && !(alike(&v, 0) && alike(&v, 1));
    // "Das oito às dez e das duas às quatro", "é importada, é de couro e é feita à mão": there it says
    // something. So do "no melhor a gente empata, no pior perde tudo" and "sem multa, sem fidelidade".
    let next = |list: &str| v.iter().any(|i| i.len() > 1 && lang.is(k[i.start + 1], list));
    let counts = v
        .iter()
        .any(|i| i.len() > 1 && (w[i.start + 1].is_number() || lang.counts(k[i.start + 1])));
    let being = v.iter().all(|i| lang.is(k[i.start], BEING)) && !next(with(lang)) && !next(lang.turns);
    let fixed = fixed || counts || !being && !v.iter().all(|i| link(k[i.start]));
    // "As que fazem, as que olham e as que perguntam"
    let which = next(WHICH);
    // "We sold the truck, we got a roommate, and we stopped eating out"
    if v.iter().all(|i| takes(lang.subjects, &k[i.clone()]).is_some()) {
        done(s, &mut v, lang);
    }
    let empty = |t: &Tok| !says(t) && (link(&t.key) && !whole || lang.is(&t.key, BEING));
    while !fixed
        && !which
        && v.first()
            .is_some_and(|f| !f.is_empty() && !asks(f) && empty(w[f.start]))
        && v.iter().all(|i| i.len() > 1)
        && alike(&v, 0)
    {
        v.iter_mut().for_each(|i| i.start += 1);
    }
    // "…, and that's your hours, your services and your calendar"
    if let Some(f) = v.first_mut().filter(|f| f.len() > 1 && !denied) {
        f.start += usize::from(lang.is(k[f.start], "thats|its|theyre|são|son|is|are"));
    }
    // "Um RG, um comprovante de endereço" are said better without the articles, and "o açúcar vai diminuindo
    // aos poucos" with them: all of them or none.
    let before = |i: &Range<usize>| {
        let n = k[i.clone()].iter().take_while(|w| link(w)).count();
        n.min(i.len().saturating_sub(1))
    };
    let told = |i: &Range<usize>| {
        let counts = w[i.start].is_number()
            || lang.counts(k[i.start])
            || lang.is(k[i.start], "outro|outra|other|another|otro|otra");
        // "O texto ninguém revisou" is a sentence, "a mão de obra" is not.
        let more = &k[i.start + before(i)..i.end];
        let says = more.len() == SHORT && !more.iter().any(|w| lang.is(w, with(lang)));
        counts || more.len() > SHORT || says || k[i.clone()].iter().any(|w| lang.is(w, ONLY))
    };
    let told = fixed || which || v.iter().any(told);
    if !even(s, &v, lang) {
        return None;
    }
    for i in v.iter_mut().filter(|i| !told && !asks(i)) {
        i.start += before(i);
    }
    // "It works, or it doesn't"
    let sentences = v.iter().all(|i| i.len() > 1 && lang.is(k[i.start], lang.he));
    // "Um com foto e outro sem foto"
    let wheres = v.iter().all(|i| lang.is(k[i.start], with(lang)));
    // "Quando dá, na rua"
    let when = |x: &[&Tok]| lang.is(&x[0].key, WHEN) && x[..x.len() - 1].iter().any(|t| t.stop.is_some());
    let fine = |i: &Range<usize>| {
        let x = &w[i.clone()];
        (1..=WORDS).contains(&x.len())
            && letters(x) <= LETTERS
            && (which || x.iter().any(|t| !lang.is_weak(&t.key)) || x.len() > 1 && lang.is(&x[0].key, lang.not))
            && (!lang.is(&x[0].key, lang.joints) || says(x[0]) || wheres || when(x) || that(&i.start))
            && (!lang.is(&x[0].key, lang.he) || link(&x[0].key)
                || lang.is(&x[0].key, "gente|those")
                || sentences
                || that(&i.start))
            // "Preço, prazo e a terceira eu esqueci"
            && !lang.is(&x[x.len() - 1].key, "esqueci|forgot|olvidó|olvidé")
    };
    let many = v.len() == n.unwrap_or(v.len().clamp(3, 8));
    (v.len() >= 2 && many && v.iter().all(fine) && distinct(s, &v)).then_some(v)
}
/// Whether each part says by itself what it says after the first one: not "não pode correr, gritar e
/// empurrar", nor "respeitar o horário e o colega".
fn even(s: &Sentence, v: &[Range<usize>], lang: &Lang) -> bool {
    const THE: &str = "o|a|os|as|um|uma|the|an|el|la|los|las|un|una|meu|minha|seu|sua|my|your|mi|tu|su";
    /// None of what comes after it, one by one.
    const NO: &str = "sem|zero|without|sin|cero / nada de";
    let k = s.keys();
    // "Alugar sem contrato" is the first one alone.
    let denies = |w: &&str| lang.is(w, lang.turns) && !lang.is(w, "sem|without|sin");
    let (first, rest) = match v {
        [first, rest @ ..] if !rest.is_empty() => (first, rest),
        _ => return true,
    };
    let begins = |i: &Range<usize>| i.start + usize::from(i.len() > 1 && lang.is(k[i.start], lang.not));
    let acts = |i: &Range<usize>| acts(k[begins(i)], lang);
    // "Não medir, comprar errado e pintar por cima da umidade"
    if acts(first) && rest.iter().all(acts) {
        return true;
    }
    if acts(first) && first.len() > 1 && !rest.iter().any(acts) {
        return false;
    }
    // "Sem glúten, lactose e açúcar", "no contracts, setup fees or hidden costs"
    let no = |i: &Range<usize>| {
        takes(NO, &k[i.clone()]).is_some() || lang.code == "en" && lang.is(k[i.start], "no")
    };
    let each = rest.iter().any(|i| no(i) || k[i.clone()].iter().any(denies));
    if each || !no(first) && !k[first.clone()].iter().any(denies) {
        return true;
    }
    // "Não funciona com iPhone, iPad e Mac", but "não compra nada no primeiro mês e anota absolutamente tudo".
    let few = |i: &Range<usize>| i.len() - usize::from(i.len() > 1 && lang.is(k[i.start], THE)) < 3;
    !no(first) && !rest.iter().any(few)
}
/// How many words say which of them each one is, when they all begin so: "uma pela frente, a outra pelos fundos".
fn marks(s: &Sentence, v: &[Range<usize>], lang: &Lang) -> Option<Vec<usize>> {
    /// "Um litro, um quilo e outra coisa"
    const MEASURES: &str =
        "pouco|litro|quilo|metro|par|poco|kilo|punhado|pitada|dia|hora|semana|mês|ano|más|mais|more";
    let k = s.keys();
    let first = |i: &Range<usize>| without_joints(&s.words, i.clone(), lang).start;
    let n: Vec<usize> = v
        .iter()
        .map(|i| takes(MARKS, &k[first(i)..i.end]).filter(|n| first(i) + n < i.end))
        .collect::<Option<_>>()?;
    let after = |(i, n): (&Range<usize>, &usize)| k[first(i) + n];
    let last = v.last()?;
    let other = takes(OTHER, &k[first(last)..last.end]).is_some();
    let with = v.iter().zip(&n).all(|x| lang.is(after(x), with(lang)));
    let measures = v
        .iter()
        .zip(&n)
        .any(|x| lang.is(after(x), MEASURES) || lang.is(after(x), IS));
    let measures = measures
        || v.iter()
            .zip(&n)
            .any(|x| lang.is(after(x), "coisa|parte|opção|thing|part|option|cosa|opción"));
    (v.len() >= 2 && (other || with) && !measures).then_some(n)
}
/// The clauses, or where the last two parts are in one of them: "preço, prazo | e atendimento".
fn divided(
    s: &Sentence,
    clauses: &[(Range<usize>, bool)],
    n: Option<usize>,
    lang: &Lang,
) -> Option<Vec<Range<usize>>> {
    let w = &s.words[..];
    let k = s.keys();
    let inside = |c: &Range<usize>| -> Vec<usize> {
        // "Uma e meia", "trinta e cinco"
        let half = |i: usize| {
            // "An hour and a half"
            if lang.code == "en" && k[i + 1..].starts_with(&["a", "half"]) {
                return true;
            }
            let one = w[i - 1].is_number() || lang.counts(k[i - 1]) || lang.is(k[i - 1], lang.one);
            lang.is(k[i + 1], lang.half) && (one || i + 2 == c.end)
                || lang.counts(k[i - 1]) && lang.counts(k[i + 1]) && w[i - 1].stop.is_none()
        };
        let about = |i: usize| lang.is(k[i - 1], "mais|más|more") && lang.is(k[i + 1], "menos|less");
        let joins =
            |i: &usize| (lang.is(k[*i], lang.and) || lang.is(k[*i], lang.or)) && !half(*i) && !about(*i);
        (c.start + 1..c.end.saturating_sub(1)).filter(joins).collect()
    };
    let halves = |c: &Range<usize>, at: usize| [c.start..at, at + 1..c.end];
    let whole = |c: &[(Range<usize>, bool)]| c.iter().map(|c| c.0.clone()).collect::<Vec<_>>();
    let m = clauses.len();
    let Some(n) = n else {
        let (last, before) = clauses.split_last()?;
        let mut v = whole(before);
        let short = |at: &usize| {
            let (a, b) = (at - last.0.start, last.0.end - at);
            a <= 5 && b <= 7 || a <= 3 && b <= 11
        };
        match inside(&last.0).last().filter(|at| short(at)) {
            Some(at) => v.extend(halves(&last.0, *at)),
            None => v.push(last.0.clone()),
        }
        return Some(v);
    };
    // Which "e" is between the last two.
    let split = |c: &Range<usize>| {
        let all = inside(c);
        let ors: Vec<usize> = all.iter().copied().filter(|i| lang.is(k[*i], lang.or)).collect();
        let first = without_joints(w, c.clone(), lang).start;
        let other = all
            .iter()
            .copied()
            .find(|i| takes(OTHER, &k[*i + 1..c.end]).is_some());
        // "A boa, a barata e a boa e barata"
        let other = other.or_else(|| {
            all.iter()
                .copied()
                .rfind(|i| lang.is_weak(k[first]) && k[*i + 1] == k[first])
        });
        match (&all[..], &ors[..]) {
            ([one], _) | (_, [one]) => Some(*one),
            // "Mac and cheese and fish and chips": nobody knows.
            ([.., last], _) => other.or((n > 2).then_some(*last)),
            _ => None,
        }
    };
    let two = n.checked_sub(2).filter(|i| *i < m)?;
    let at = split(&clauses[two].0);
    // "O que pergunta o preço e some, | e o que pergunta o preço e compra". But "pix, cartão ou boleto, e o
    // desconto é só no pix", "a grande e a pequena, e a pequena é da caixa de correio", "de noite eu durmo, ou
    // tento".
    let closed = m >= n && clauses[n - 1].1;
    let more = |at: usize| {
        let last = &clauses[n - 1].0;
        let from = without_joints(w, last.clone(), lang).start;
        let first = without_joints(w, clauses[0].0.clone(), lang).start;
        let same = from + 1 < last.end && k[from..from + 2] == k[first..(first + 2).min(k.len())];
        let told = |i: &usize| k[clauses[0].0.start..clauses[two].0.end].contains(&k[*i]);
        let again = (from..last.end).any(|i| !lang.is_weak(k[i]) && told(&i));
        let [a, b] = halves(&clauses[two].0, at);
        let short = a.len() <= 4 && b.len() <= 4;
        let or = lang.is(k[last.start], lang.or) && !lang.is(k[at], lang.or);
        let each = lang.is(
            k[from],
            "cada|ambos|ambas|todos|todas|each|both|all|você|you|eu|i|usted|tú|yo",
        );
        !same && (or || again || each || short && last.len() >= a.len().max(b.len()) + 2)
    };
    let early = at.filter(|at| m < n || !closed || lang.is(k[*at], lang.or) || more(*at));
    match early {
        Some(at) => {
            let mut v = whole(&clauses[..two]);
            v.extend(halves(&clauses[two].0, at));
            Some(v)
        }
        // "Lava, seca, guarda", but not "um celular, qualquer um serve, um tripé e uma luz".
        None if closed || m == n && inside(&clauses[n - 1].0).is_empty() => Some(whole(&clauses[..n])),
        None => None,
    }
}
/// The clauses of `r` that may be the parts of an enumeration, `n` of them when it was said how many, and
/// whether each one begins as the last one does: "e o prazo", "a outra".
fn parts(s: &Sentence, r: Range<usize>, n: Option<usize>, lang: &Lang) -> Vec<(Range<usize>, bool)> {
    /// Nothing of what comes after "o resto" is one of them.
    const REST: &str = "e|and|y? o|the|el resto|restante|rest / and? everything else / y? lo demás";
    /// Nor is what comes out of them, unless one is missing: "e aí sim você tem um preço".
    const THEN: &str = "e|y? aí|ahí|então|entonces sim|sí";
    const ABOUT: &str = "que|which|who|whose|quien";
    /// Why, or what it is like.
    const WHY: &str = "porque|pois|because|since|sendo|tipo|like|pues|ya";
    /// What is said in passing before them.
    const BEFORE: &str = "anota|anotem|anote aí|isso? / olha só? / presta|prestem atenção / não tem segredo|\
                          mistério|erro|jeito / no secret / write this|it down / no tiene misterio|secreto|\
                          ciencia / e? é? nessa|nesta ordem / and? in that|this order / y? en este|ese orden \
                          / por incrível que pareça / sinceramente / na minha opinião / honestly";
    /// Or after one of them.
    const ASIDES: &str =
        "é? lógico|claro|óbvio / principalmente / sobretudo / no fundo / o|a pior|melhor de todos|todas|tudo \
         / o que eu mais? recomendo|prefiro|uso / minha|meu favorita|favorito|preferida|preferido / qualquer \
         um|uma serve|resolve / believe it or not / believe|trust me / last but not least / por último mas \
         não menos importante / of course / obviously / especially / most of all / my favorite / the worst|\
         best of all / what i recommend / any one? works|will do? / mi favorita|favorito|preferida|preferido \
         / así de simple|fácil|sencillo / sobre todo / obvio / lo|el|la peor|mejor de todos|todas|todo / lo \
         que yo? recomiendo / cualquiera sirve";
    /// How the last one begins, besides "e": "a outra", "depois".
    const LAST: &str = "o|a|the|el|la? outro|outra|other|otro|otra|último|última|last / depois|então|then|\
                        finally|luego|después / por último|fim|fin";
    let k = s.keys();
    let joins = |i: usize| lang.is(k[i], lang.and) || lang.is(k[i], lang.or);
    let mut v: Vec<(Range<usize>, bool)> = vec![];
    let (mut at, mut but, mut open, mut named) = (r.start, false, false, false);
    let mut when: Option<usize> = None;
    while at < r.end {
        let mut c = at..s.clause(at).end.min(r.end);
        at = c.end;
        // "No quarto, no estúdio e, quando dá, na rua": that is one of them. "Se tem multa, se tem fidelidade"
        // are two.
        let from = without_joints(&s.words, c.clone(), lang).start;
        let next = |i: usize| without_joints(&s.words, i..r.end, lang).start;
        if when.is_none() && at < r.end && lang.is(k[from], WHEN) && k[next(at)] != k[from] {
            let already = v.first().is_some_and(|f| k[next(f.0.start)] == k[from]);
            if !already {
                when = Some(from);
                open |= joins(c.start);
                continue;
            }
        }
        let begins = |with: &str| takes(with, &k[c.clone()]).is_some();
        let is = |c: &Range<usize>, list: &str| lang.is(k[c.start], list);
        let all = n.is_none_or(|n| v.len() >= n);
        let closed = (c.end < r.end || n.is_some() && all) && s.closes(&c);
        if !v.is_empty() && (closed || begins(REST) || all && begins(THEN)) {
            break;
        }
        let turns = is(&c, "mas|but|pero|porém") && !s.words[c.start].stop.is_some();
        if turns && v.is_empty() {
            // "Three tabs, but you'll only ever use two, orders and customers"
            return v;
        }
        if turns && n.is_none() {
            break;
        }
        // "O RG, que é o documento, …": that is about the one before. So is "te lo lees, pero en casa, no allí
        // de pie, …".
        but = turns || but && is(&c, lang.not);
        let about = v.first().is_some_and(|f| !is(&f.0, ABOUT)) && (is(&c, ABOUT) || but);
        let why = !v.is_empty() && is(&c, WHY) && c.len() > 1;
        let aside = |list: &str| takes(list, &k[c.clone()]) == Some(c.len());
        // "Resumindo, anota, confere e manda": there it is the first of them.
        let before = aside(BEFORE) && !(n.is_none() && aside("anota|anote / write this|it down / anótalo"));
        if about || why || before || !v.is_empty() && aside(ASIDES) {
            // "A dona Célia, que sempre atrasa, às duas"
            let cut = about && at < r.end && lang.is(k[at], with(lang)) && n == Some(v.len());
            if cut {
                return vec![];
            }
            continue;
        }
        // "The other one, which is worse, | is the delivery"
        let name = c.start + usize::from(joins(c.start) && c.len() > 1)..c.end;
        let verb = || (at..r.end).any(|i| s.words[i - 1].stop.is_some() && lang.is(k[i], "é|is|es"));
        if takes(OTHER, &k[name.clone()]) == Some(name.len()) && verb() {
            (open, named) = (true, true);
            continue;
        }
        if std::mem::take(&mut named) && c.len() > 1 && is(&c, "é|is|es") {
            c.start += 1;
        }
        if let Some(from) = when.take() {
            c.start = from;
        }
        // "Comprar tinta barata e, o pior de todos, pintar por cima da umidade"
        let more = at < r.end && !lang.is(k[at], ABOUT);
        if open && more && !v.is_empty() && n.is_none_or(|n| v.len() + 1 >= n || !joins(c.start)) {
            continue;
        }
        let last = open || joins(c.start) || takes(LAST, &k[c.clone()]).is_some();
        open = c.len() > 1 && joins(c.end - 1);
        c.end -= usize::from(open);
        // "Menos planilha e muito, muito mais conversa"
        if c.len() > 3 && at < r.end && joins(c.end - 2) && k[c.end - 1] == k[at] {
            c.end -= 2;
            open = true;
        }
        // "A cor mudou e o texto, bom, o texto ninguém revisou"
        let again = |c: &Range<usize>| {
            let name = (c.start + 1..c.end)
                .rev()
                .find(|i| joins(*i))
                .map(|i| i + 1..c.end)?;
            let more = at < r.end && name.len() <= 3 && k[at..r.end].starts_with(&k[name.clone()]);
            more.then_some(name.start - 1)
        };
        if let Some(end) = again(&c) {
            c.end = end;
            open = true;
        }
        v.push((c, last));
    }
    // "A regra é simples, anota, confere e manda": what comes first only says that they come.
    let title = |c: &Range<usize>| {
        let last = &k[c.end.saturating_sub(2).max(c.start)..c.end];
        c.len() <= 6 && last.len() == 2 && lang.is(last[0], IS) && lang.is(last[1], EASY)
    };
    if v.len() > 2 && title(&v[0].0) {
        v.remove(0);
    }
    // "Quem quer começar hoje, é um curso só, …": who it is for is not a part.
    let verb = |c: &Range<usize>| c.len() > 1 && lang.is(k[c.start], IS);
    if v.len() > 1 && verb(&v[1].0) && takes(lang.asks, &k[v[0].0.clone()]).is_some() {
        v.remove(0);
        v[0].0.start += 1;
    }
    v
}

/// "Primeiro, …", and some sentences later "segundo, …": each one is announced when it comes.
pub fn steps(all: &[Sentence], lang: &Lang, out: &mut Vec<Draft>) {
    /// Somebody who takes longer than this from one to the next is telling something else.
    const FAR: Us = 90 * SEC;
    const RATES: &str = "é|foi|era o|a|os|as pior|melhor|principal|mais / é|foi|era o|a que mais / is|was \
                         the worst|best|biggest|main|most|hardest / es|fue|era el|la|lo peor|mejor|\
                         principal|más / es|fue|era el|la|lo que más";
    // Which one it is, and what it says.
    let step = |s: &Sentence, n: usize| -> Option<(Range<usize>, Range<usize>)> {
        let k = s.keys();
        let from = without_leads(&s.words, 0..k.len(), lang).start;
        let skip = usize::from(k.get(from).is_some_and(|w| lang.is(w, "o|a|the|el|la|lo")));
        let at = from + skip;
        let one = lang.is(k.get(at)?, lang.ordinals.get(n)?);
        let noun = usize::from(k.get(at + 1).is_some_and(|w| lang.is(w, lang.step)));
        // "Passo 1"
        let counted = lang.is(k[at], lang.step) && k.get(at + 1).is_some_and(|w| *w == (n + 1).to_string());
        let end = if counted { at + 2 } else { at + 1 + noun };
        // "Segundo o professor" is not the second of anything.
        let set_apart = s.words.get(end - 1)?.stop.is_some() || noun > 0 || counted;
        let is = usize::from(k.get(end).is_some_and(|w| lang.is(w, "é|is|es")));
        ((one || counted) && set_apart && !s.question && end + is < k.len())
            .then_some((at..end, end + is..k.len()))
    };
    let mut from = 0;
    while let Some(first) = (from..all.len()).find(|i| step(&all[*i], 0).is_some()) {
        let mut found = vec![first];
        for n in 1..lang.ordinals.len() {
            let last = found[found.len() - 1];
            let since = all[last].words[0].at.start;
            let near = |i: &usize| all[*i].words.first().is_some_and(|w| w.at.start - since < FAR);
            match (last + 1..all.len())
                .take_while(near)
                .find(|i| step(&all[*i], n).is_some())
            {
                Some(i) => found.push(i),
                None => break,
            }
        }
        from = first + 1;
        if found.len() < 2 {
            continue;
        }
        from = found[found.len() - 1] + 1;
        for (n, i) in found.into_iter().enumerate() {
            let s = &all[i];
            let Some((name, mut rest)) = step(s, n) else {
                continue;
            };
            // "Primeira, a primeira é o verbo haver"
            let k = s.keys();
            let again = without_leads(&s.words, rest.clone(), lang).start;
            let again = again + usize::from(k.get(again).is_some_and(|w| lang.is(w, "o|a|the|el|la|lo")));
            if k.get(again).is_some_and(|w| lang.is(w, lang.ordinals[n])) {
                let is = usize::from(k.get(again + 1).is_some_and(|w| lang.is(w, "é|is|es")));
                rest.start = (again + 1 + is).min(rest.end - 1);
            }
            // "Terceira, e essa é a que mais derruba gente, é o verbo com o se", "erro 3, que pra mim foi o
            // pior, …"
            let mut passed = 0;
            loop {
                let first = s.clause(rest.start).end;
                let from = without_leads(&s.words, rest.clone(), lang).start;
                let points =
                    k.get(from).is_some_and(|w| lang.is(w, lang.which)) && (passed == 0 || k[from] != "it");
                let rates = lang.is(k[rest.start], "que|which|that")
                    && (rest.start..first).any(|i| takes(RATES, &k[i..first]).is_some());
                if first >= rest.end || !(points || rates) {
                    break;
                }
                rest.start = first + usize::from(lang.is(k[first], "é|is|es"));
                passed += 1;
            }
            let Some(at) = excerpt(&s.words, rest, 12, lang) else {
                continue;
            };
            out.push(phrase(3.9, s, at, &say(&s.words[name]), "list-checks", lang));
        }
    }
}
