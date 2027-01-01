//! Sentences that say something by themselves: what is announced as important, "it is not this, it is that",
//! and what is said with force.

use super::breath::COMES;
use super::given::depends_on;
use super::lexicon::{takes, Cue, Lang, Takes};
use super::lists::{announces, EASY};
use super::numbers::compared;
use super::quantity::quantities;
use super::rest::{narrows, shown_there};
use super::words::{
    acts, beginning, depends, describes, excerpt, has_content, keys, letters, means, one_sentence,
    only_opens, say, say_marking, say_on, splits, waits_for_more, whole, without_joints, without_leads,
    Sentence, Stop, Tok, OPEN,
};
use super::{phrase, Draft};
use crate::autoedit::speech::key_of;
use crate::model::{Highlight, HighlightLook};
use std::ops::Range;

const IS: &str = "é|são|is|are|es|son";
/// "Não tem jeito" says nothing of what there is.
const NO_WAY: &str = "conversa|jeito|erro|problema|choro|papo|como|way|problem|manera|remedio|pierde";

/// "O mais importante é…", "nunca…", "isso se chama…"
pub fn announced(s: &Sentence, next: Option<&Sentence>, lang: &Lang, out: &mut Vec<Draft>) {
    // Said and left there, it is a question or the end of something.
    if s.question {
        return;
    }
    let straight = aside(s, lang).map(|r| s.without(r));
    for c in lang.cues {
        out.extend(match c.takes {
            Takes::All => stated(c, s, lang),
            Takes::Name => named(c, s, lang),
            Takes::Rest | Takes::Next => labelled(c, straight.as_ref().unwrap_or(s), next, lang),
        });
    }
}
/// What is said between a name and its verb: "o segredo, | e aí é que tá a pegadinha, | é não fazer nada".
fn aside(s: &Sentence, lang: &Lang) -> Option<Range<usize>> {
    const OPENS: &str = "que|e|mas|se|ou|which|and|but|if|or|who|y|pero|si|o";
    let k = s.keys();
    let from = s.clause(0).end;
    let label = from <= 8 && !k[..from.min(k.len())].iter().any(|w| lang.is(w, IS));
    if !label || from >= k.len() || !lang.is(k[from], OPENS) {
        return None;
    }
    let mut at = s.clause(from).end;
    for _ in 0..3 {
        if at < k.len() && lang.is(k[at], IS) {
            return Some(from..at);
        }
        at = s.clause(at.min(k.len() - 1)).end;
    }
    None
}
/// Where the expression of a cue is said, and how many words it takes. Only where something begins: "ele
/// disse que o problema é" tells of somebody else, and "o pedido que atrasa" is not about "atrasa". But "uma
/// fase que a gente chama de" gives its name.
fn begins(c: &Cue, s: &Sentence, lang: &Lang) -> Option<(usize, usize)> {
    let k = s.keys();
    let after = |i: usize| lang.is(k[i], lang.leads) && (c.takes == Takes::Name || !describes(&s.words, i));
    // "5, que é bastante, é mais do que vocês imaginam"
    let starts = |i: &usize| {
        let begins = *i == 0 || s.words[i - 1].stop.is_some() || after(i - 1);
        begins && !(is_number(s.words[*i], lang) && s.words[*i].stop.is_some())
    };
    let mut all = (0..k.len()).filter(starts);
    all.find_map(|i| Some((i, takes(c.said, &k[i..])?)))
}
fn is_number(t: &Tok, lang: &Lang) -> bool {
    t.is_number() || lang.counts(&t.key)
}
const QUOTES: &str = "fala|falou|diz|disse|pergunta|perguntou|says|said|goes|asks|dice|dijo|pregunta";
/// Whether what begins at word `i` is told as what somebody else says or believes: "muita gente fala que",
/// "segundo esse guru, …".
pub fn hearsay(s: &Sentence, i: usize, lang: &Lang) -> bool {
    let k = s.keys();
    let c = s.clause(i).start;
    // "Eu falei pra ele que", but not "minha sogra falou que".
    let mine = |j: usize| {
        let before = &k[j.saturating_sub(3)..j];
        before.iter().any(|w| lang.is(w, "eu|i|yo|we|nós|nosotros")) || before.ends_with(&["a", "gente"])
    };
    let tells = |j: &usize| takes(lang.tells, &k[*j..i]) == Some(i - j) && !mine(*j);
    let before = c
        .checked_sub(1)
        .map(|e| without_leads(&s.words, s.clause(e), lang));
    // "O cliente chega e fala, o frete é grátis"
    let quoted = c > 0 && lang.is(k[c - 1], QUOTES) && !mine(c - 1);
    quoted
        || (c..i).any(|j| takes(lang.lies, &k[j..i]).is_some())
        || (c..i).any(|j| tells(&j))
        || before.is_some_and(|r| takes(lang.others, &k[r]).is_some())
        || takes(lang.others, &k[without_leads(&s.words, c..i, lang)]).is_some()
}
/// "O frete é grátis", "entregar tarde é pior do que não entregar": all of it or nothing. And "nunca misture
/// os dois".
fn stated(c: &Cue, s: &Sentence, lang: &Lang) -> Option<Draft> {
    const MOST: usize = 15;
    const THE: &str = "o|a|os|as|um|uma|meu|minha|seu|sua|the|my|your|an|el|la|los|las|un|una|mi|tu|su";
    const THAT: &str = "que|that|mas|but|pero|porque|because|pois|pues|então|entonces|so|porém";
    const MANY: &str = "são|saem|ficam|valem|are|son|salen|valen";
    const LATER: &str = "e|and|y depois|then|luego|después";
    /// After these a "se" begins what is not known.
    const ASKS: &str =
        "é|era|foi|saber|sabe|sabem|sei|ver|vê|perguntar|pergunta|perguntam|perguntou|perguntaram|dúvida|\
         dizer|descobrir|conferir|confere|mesmo|só|até|exceto|menos|e|ou|mas";
    const GUESS: &str = "acho|imagino|suponho que / talvez / i think|guess|suppose|believe|assume / maybe|\
                         perhaps|probably / creo|supongo que / quizás|quizá / tal vez / queria|gostaria|\
                         tomara|espero|sonho|sonhava|prometeu|promete|wish|hope|hoped|dream|promise|promised|\
                         ojalá|quisiera|quería|sueño|prometió";
    const NONE: &str = "nada|nenhum|nenhuma|nothing|none|ningún|ninguno|ninguna";
    let k = s.keys();
    let w = &s.words[..];
    let bare_at = |x: usize| {
        let mut all = c.said.split(" / ").filter_map(|e| e.strip_prefix(".. "));
        all.find_map(|e| takes(e, &k[x..]))
    };
    let bare = |x: &usize| bare_at(*x).is_some();
    // "O tanto de peça que a pessoa esquece de ir buscar | caiu pela metade", and nothing more.
    let far = |x: usize| {
        let (n, c) = (bare_at(x)?, s.clause(x));
        (x - c.start <= MOST && x + n == c.end).then_some((c.start, x + n - c.start))
    };
    let (i, n) = begins(c, s, lang).or_else(|| (0..k.len()).find_map(far))?;
    let Some(x) = (i..i + n).find(bare) else {
        // "Que é o que todo mundo faz, não é…" is said in passing, and "ninguém me pediu, nunca, foi a
        // padaria" too.
        let first = k[s.clause(i).start];
        let and = i <= s.clause(i).start + 1 && (lang.is(first, lang.and) || lang.is(first, "mas|but|pero"));
        let passing =
            lang.is(first, lang.joints) && !(and && !k[i..i + n].iter().any(|w| lang.is(w, lang.which)));
        let cried = n == 1 && w[i].stop.is_some();
        let e = excerpt(w, i..k.len(), 13, lang).filter(|_| !passing && !cried)?;
        let says = i + n == k.len() || e.end > i + n && has_content(&w[i + n..e.end], lang);
        return (e.len() >= 3 && says).then(|| phrase(c.score, s, e, "", c.icon, lang));
    };
    // What it is about: "o corte e a barba saem por 75 | e o café é de graça". An order is not.
    let nth = |t: &Tok| lang.ordinals.iter().any(|o| lang.is(&t.key, o));
    let own = |r: Range<usize>| {
        w[r].iter()
            .any(|t| means(t, lang) && !is_number(t, lang) && !nth(t))
    };
    let clause = s.clause(x).start;
    let new = |j: &usize| {
        let and = lang.is(k[*j], lang.and) && lang.is(k[j + 1], THE) && !lang.is(k[x], MANY);
        (and || lang.is(k[*j], THAT) && !describes(w, *j)) && own(j + 1..x)
    };
    let first = |c: usize| k[without_leads(w, s.clause(c), lang).start.min(k.len() - 1)];
    let framed = |c: usize| lang.is(first(c), FRAMES);
    let half = (clause + 1..x.saturating_sub(1))
        .rev()
        .find(new)
        .filter(|_| !framed(clause));
    let mut from = half.map_or(clause, |j| j + 1);
    // "O prazo é dia 30" says of what.
    let named = lang.is(k[x], "prazo|plazo|deadline");
    if !own(from..x) && !named {
        from = from.min(s.clause(i).start);
    }
    // "Nas compras acima de 100 reais, a entrega é grátis"
    while from > 0 && w[from - 1].stop.is_some() && framed(from - 1) {
        from = s.clause(from - 1).start;
    }
    let mut end = s.clause(i + n - 1).end;
    // "The trial is free for 7 days | and then it's 97 a month"
    end = (i + n..end)
        .find(|j| takes(LATER, &k[*j..]).is_some())
        .unwrap_or(end);
    // "O frete é grátis, só na primeira compra". But ", depois é 5 reais a hora" is another thing.
    let when = |j: usize| {
        let next = |list: &str| k.get(j + 1).is_some_and(|w| lang.is(w, list));
        lang.is(k[j], FRAMES)
            && match k[j] {
                "segundo" => false,
                "por" => !next("isso|exemplo|que|eso|ejemplo|favor"),
                "depois" | "antes" | "después" | "after" | "before" => {
                    next("de|da|do|das|dos|del|que|the|your|you")
                }
                _ => true,
            }
    };
    // "…, mas atenção, só até sexta"
    let opens = |end: usize| {
        let last = s.clause(end - 1);
        takes(lang.limited, &k[last.clone()]) == Some(last.len())
    };
    let more = |end: usize| {
        let limits = || narrows(&k[end..s.clause(end).end], lang);
        let when = when(end) || opens(end) || limits();
        when || depends(w, end, lang) || splits(w, x.max(from), end, k.len(), lang)
    };
    while end < k.len() && more(end) {
        end = s.clause(end).end;
    }
    // "O teste é grátis, mas pede cartão"
    if c.icon == "gift" && takes("mas|porém|but|pero / só|solo|sólo que", &k[end..]).is_some() {
        return None;
    }
    let e = without_leads(w, from..end, lang);
    // "O tanto de peça que a pessoa esquece de ir buscar | caiu pela metade"
    let above = e.start..x;
    let apart = i + n == e.end && fits_above(w, &above, lang) && !waits_for_more(w, e.clone(), lang);
    let one = whole(w, e.clone(), MOST, lang);
    let above = (one.is_none() && apart).then_some(above);
    let e = one.or(above.is_some().then_some(e))?;
    let says = i + n >= e.end || has_content(&w[i + n..e.end], lang);
    // "A pergunta que mais chega é se o frete é grátis"
    let whether = |j: usize| {
        let first = j == e.start;
        match lang.code {
            // And not "o cliente que se sente em casa".
            "pt" => k[j] == "se" && (first || w[j - 1].stop.is_none() && lang.is(k[j - 1], ASKS)),
            "es" => k[j] == "si" && (first || w[j - 1].stop.is_none()),
            _ => lang.is(k[j], "if|whether") && (first || w[j - 1].stop.is_none()),
        }
    };
    let asked = (e.start..x).any(whether);
    let asked = asked && !(framed(e.start) && w[e.start..x].iter().any(|t| t.stop.is_some()));
    // "No Molda, que é de graça, …" goes on, and "é bastante, é mais do que vocês imaginam" is about
    // something else.
    let of = |i: usize| i > 0 && lang.is(k[i], "que|which|who");
    let part = of(clause) && from <= clause || of(from) || lang.is(k[from], IS);
    let fine = e.len() >= 3 && says && !asked && !part;
    // "Na teoria, o frete é grátis", "me disseram que o frete é grátis"
    let told = |list: &str, r: Range<usize>| r.clone().any(|j| takes(list, &k[j..r.end]).is_some());
    let doubted =
        told(lang.lies, e.start..x) || takes(lang.others, &k[e.start..]).is_some() || told(GUESS, clause..x);
    // "O frete não é grátis", "nada é de graça"
    let costs = |j: usize| lang.is(k[j], lang.not) || lang.is(k[j], NONE);
    let doubted = doubted || c.icon == "gift" && (clause..x).any(costs);
    // "Ele anuncia que a primeira aula é de graça e depois cobra"
    let doubted = doubted || (e.start..=x.max(e.start)).any(|j| hearsay(s, j, lang));
    // "As vendas dobraram em um mês", but not "ela dobrou a toalha", "o carro dobrou à direita" or "the
    // company doubled down on video". Nor when they did not.
    const SINCE: &str =
        "em|de|desde|nesse|neste|esse|este|depois|quando|só|com|por|porque|in|this|last|since|after|when|\
         within|every|because|en|este|cuando|después|con";
    const AT: &str = "no|na|nos|nas|nessa|nesta|essa|esta";
    let grows = |j: usize| {
        let end = s.clause(j - 1).end;
        let time = || k[j..end].iter().any(|w| lang.is(w, lang.time));
        j >= end || lang.is(k[j], SINCE) || lang.is(k[j], AT) && time()
    };
    let folds = c.icon == "trending-up" && (!grows(i + n) || (clause..x).any(costs));
    // "O simples ganha do complicado", and not "o vaso que você ganha de aniversário".
    const GIFT: &str = "aniversário|natal|presente|brinde|graça|cortesia|herança|volta|novo";
    let gets = lang.is(k[x], "ganha") && k.get(i + n).is_some_and(|w| lang.is(w, GIFT));
    let fine = fine && (named || own(e.start..x.max(e.start))) && !doubted && !folds && !gets;
    fine.then(|| match above {
        Some(r) => phrase(c.score, s, r.end..e.end, &say(&w[r]), c.icon, lang),
        None => phrase(c.score, s, e, "", c.icon, lang),
    })
}
/// Whether the words `r` can be the small line over what is said of them.
fn fits_above(w: &[&Tok], r: &Range<usize>, lang: &Lang) -> bool {
    const LETTERS: usize = 60;
    if r.len() <= 3 {
        return false;
    }
    let r = &w[r.clone()];
    letters(r) <= LETTERS && r.iter().all(|t| t.stop.is_none()) && has_content(r, lang)
}
/// How a clause begins without which the one beside it is not true: when, where, for whom.
const FRAMES: &str =
    "se|quando|caso|na|no|nas|nos|em|num|numa|pra|pras|pros|pro|para|acima|abaixo|até|fora|tirando|sem|com|\
     só|nesse|nessa|neste|nesta|naquele|naquela|depois|antes|durante|enquanto|por|segundo|conforme|\
     dependendo|menos|exceto|if|when|in|on|at|for|over|under|above|below|until|without|with|except|unless|\
     after|before|during|by|inside|outside|according|depending|from|only|si|cuando|en|los|las|con|sin|según|\
     aparte|salvo|hasta|después|desde|dentro|fuera|dependiendo";
/// "Isso se chama storytelling", "uma fase que a gente chama de luto"
fn named(c: &Cue, s: &Sentence, lang: &Lang) -> Option<Draft> {
    let k = s.keys();
    let (i, n) = begins(c, s, lang)?;
    let mut at = i + n;
    // "Isso se chama, em inglês, storytelling"
    while at < k.len() && lang.is(k[at], "em|in|en") && s.clause(at).end < k.len() {
        at = s.clause(at).end;
    }
    if at >= k.len() {
        return None;
    }
    let name = at..s.clause(at).end;
    let asks = takes(lang.asks, &k[name.clone()]).is_some();
    let fine = name.len() <= 4 && !asks && has_content(&s.words[name.clone()], lang);
    fine.then(|| phrase(c.score, s, name, c.kicker, c.icon, lang).named(s, &(i..i + n)))
}
/// "O mais importante é…": what comes after the expression, under the name of what it is.
fn labelled(c: &Cue, s: &Sentence, next: Option<&Sentence>, lang: &Lang) -> Option<Draft> {
    const MOST: usize = 13;
    const PLACES: &str =
        "under|underneath|beneath|behind|beside|inside|above|next|at|debajo|detrás|encima|dentro";
    const THAT: &str = "its|is that / it is that / é que / es que";
    const WITH: &str = "com|con|with|of";
    const ONLY: &str = "é|es|its só|solo|sólo|just|only? / basta|just";
    const SINGLE: &str = "um|uma|uno|una só|solo|sola / só|solo|just um|uma|uno|una|one / one thing|word / \
                          um|uma|una só? coisa|palavra|cosa|palabra só|solo|sola?";
    /// "The most important part is well, I'll show you in a minute"
    const PROMISES: &str = "eu|i|yo|ill|im|ive|vou|voy|let|deixa|déjame|déjenme";
    /// What takes the attention to something, which is not always what comes next.
    const POINTS: &str =
        "isso|isto|essa|esse|esta|este|esto|eso|esa|ese|ésta|éste|ésa|ése|this|that|assim|así";
    /// "…, faz essa", "…, lembra disso": that is said after it.
    const THAT_ONE: &str = "essa|esse|isso|isto|esta|este|dessa|desse|disso|desta|deste|disto|nessa|nesse|\
                            nisso|this|that|esa|ese|eso|esto|ésta|éste|ésa|ése";
    /// After "o mais importante" what comes is not what it is, if this was before.
    const EXCEPT: &str = "depois|além|aparte|además|después de|do|da|dos|das|del / fora|tirando|quitando / \
                          apart|aside from / after|besides|except";
    let w = &s.words[..];
    let k = s.keys();
    let (i, n) = begins(c, s, lang)?;
    let cue = i..i + n;
    let mut at = i + n;
    let clause = s.clause(i).start;
    let before = clause.checked_sub(1).map(|e| without_leads(w, s.clause(e), lang));
    let except = c.icon == "star" && before.is_some_and(|r| takes(EXCEPT, &k[r]).is_some());
    if except || hearsay(s, i, lang) {
        return None;
    }
    // "Resumindo bem resumido, é digitar uma vez só"
    const BRIEF: &str = "bem|muito|super|mega? resumido|resumida|resumidinho|resumidinha|rápido|rapidinho / \
                         really|very quickly|briefly|short / muy? resumido|breve|rápido";
    if c.icon == "quote" {
        at += takes(BRIEF, &k[at..]).filter(|n| at + n < k.len()).unwrap_or(0);
    }
    let last = k[at - 1];
    if begun_again(s, at, lang) {
        return None;
    }
    // In "what nobody tells you is that shipping costs extra" it points at nothing.
    let joins = last == "that" && n > 2 && lang.is(k[at - 2], IS);
    let stops = |at: usize| at > 0 && w[at - 1].stop.is_some();
    // "Se esquecer tudo que eu falei, …"
    if c.takes == Takes::Next && at < k.len() && !stops(at) {
        let end = s.clause(at).end;
        at = if end < k.len() { end } else { at };
    }
    // "Guarda isso na geladeira". But "guarda essa frase, …"
    if c.icon == "megaphone" && lang.is(last, POINTS) && !joins && at < k.len() && !stops(at) {
        let few = s.clause(at);
        let named = few.end - at <= 2 && few.end < k.len();
        if !named && !lang.is(k[at], "que|that|because|porque") {
            return None;
        }
        at = if named { few.end } else { at };
    }
    // "Guarda isso, porque a gente vai usar daqui a pouco": that is not what has to be kept.
    let why = at
        + usize::from(
            k.get(at)
                .is_some_and(|w| lang.is(w, "que|that|because|porque|pois|pues")),
        );
    let soon = |w: &str| lang.is(w, PROMISES) || lang.is(w, "depois|daqui|later|we|well|luego|después|vamos");
    let later = |at: usize| soon(k[at]) || k[at..].starts_with(&["a", "gente"]);
    let pointed = !joins && k[i..i + n].iter().any(|w| lang.is(w, POINTS));
    if c.icon == "megaphone" && pointed && why > at && why < k.len() && later(why) {
        return None;
    }
    // "Uma coisa só, de hoje, é a ordem": what it is comes after that. So it does after "guarda isso".
    let sent = |r: &Range<usize>| {
        let turns = |i: usize| lang.is(k[i], lang.turns);
        lang.is(k[r.end - 1], THAT_ONE) && !r.clone().any(turns)
    };
    while at < k.len() {
        let few = at..s.clause(at).end;
        let kept = takes(lang.keep, &k[few.clone()]).is_some_and(|n| n + 1 >= few.len());
        // "É essa, …", "a dica é a seguinte, …", "…, which is fine, …"
        let points = k[few.clone()].iter().all(|w| lang.is(w, lang.this)) || lang.is(k[at], "which");
        // "Se for guardar uma coisa só desse vídeo guarda essa", and what it is comes in the next sentence.
        let points = points
            || c.takes == Takes::Next
                && (few.len() <= 3 && !has_content(&w[few.clone()], lang) || few.len() <= 4 && sent(&few));
        // "O segredo é, e isso pouca gente sabe, tirar a panela do fogo antes"
        // And "resumindo, eu perdi o voo, a mala e a paciência" is what comes to an end.
        let aside = stops(at) && lang.is(k[at], ASIDES) && !(c.icon == "quote" && lang.is(k[at], PROMISES));
        let how =
            at + usize::from(few.len() == 2 && lang.is(k[at], "muito|bem|super|very|really|pretty|muy"));
        let easy = how + 1 == few.end && lang.is(k[how], EASY) && !lang.is(k[how], POINTS);
        // "O segredo é muito simples, é só não abrir o forno"
        if easy {
            if let Some(n) = takes(ONLY, &k[few.end..]) {
                at = few.end + n;
                break;
            }
            if few.end >= k.len() {
                let n = next.filter(|n| !n.question && !n.words.is_empty())?;
                let from = takes(ONLY, &keys(&n.words)).filter(|from| *from < n.words.len())?;
                let e = without_joints(&n.words, from..n.words.len(), lang);
                let e = beginning(&n.words, e, MOST, lang).filter(|e| e.len() >= 2)?;
                let mut d = phrase(c.score, n, e, c.kicker, c.icon, lang).named(s, &cue);
                d.score += 0.5 * s.force - s.doubt(&(i..k.len()));
                return Some(d);
            }
        }
        // "O segredo é um só, não parar"
        let single = takes(SINGLE, &k[few.clone()]) == Some(few.len());
        if few.end >= k.len() && (easy || aside) {
            return None;
        }
        if few.end >= k.len() || !(kept || points || aside || easy || single) {
            break;
        }
        // "A regra é simples, mas ninguém segue": which is not said. But "o segredo é simples, dormir cedo".
        let rule = acts(k[few.end], lang)
            || lang.is(k[few.end], RULES)
                && !k.get(few.end + 1).is_some_and(|w| lang.is(w, "tem|há|hay|tiene"));
        if easy && !(rule || w[few.end - 1].colon) {
            return None;
        }
        at = few.end;
    }
    // "The secret is to, to, to keep it cold"
    let twice = |at: usize| k[at..].iter().filter(|w| **w == k[at]).count() == 2;
    while at + 1 < k.len() && w[at].stop.is_some() && k[at] == k[at + 1] && (lang.is_weak(k[at]) || twice(at))
    {
        at += 1;
    }
    // "Just one thing, and yes, I get the irony, it's that memory is not a recording"
    if c.takes == Takes::Next {
        let that = |i: &usize| stops(*i) || lang.is(k[i - 1], lang.and);
        let mut that = (at.max(1)..k.len()).filter(that);
        at = that.find_map(|i| Some(i + takes(THAT, &k[i..])?)).unwrap_or(at);
    }
    at += usize::from(k.get(at).is_some_and(|w| lang.is(w, IS)));
    // "O segredo é você dormir cedo"
    if at < k.len() && lang.is(k[at - 1], IS) {
        let who = takes(lang.subjects, &k[at..]).unwrap_or(0);
        at += k.get(at + who).filter(|w| acts(w, lang)).map_or(0, |_| who);
    }
    // "The trick is to not stir it"
    at -= usize::from(k[..at].ends_with(&["to"]) && k[at..].starts_with(&["not"]));
    // "Presta atenção no que eu vou falar, a água vem antes do cimento"
    if let Some(n) = takes(COMES, &k[at..]).filter(|n| at + n < k.len()) {
        let ends = stops(at + n) || w[at + n].part != w[at + n - 1].part;
        at += if ends { n } else { 0 };
    }
    // "…é essa:" and then it. But after "o segredo é esse. Um beijo" comes something else.
    let left = at.min(k.len() - 1)..k.len();
    let later = c.takes == Takes::Next && s.clause(left.start).end == k.len() && sent(&left);
    if later || (at..k.len()).all(|i| lang.is(k[i], lang.this)) {
        let told = w[k.len() - 1].colon || k[i..].iter().any(|w| lang.is(w, "seguinte|following|siguiente"));
        let comes = told || c.takes == Takes::Next || at >= k.len() && !lang.is(last, POINTS);
        let n = next.filter(|n| comes && !n.question && !n.words.is_empty())?;
        // "Lembra disso. Agora eu vou mostrar a tela"
        const NOW: &str = "agora|now|okay|ok|alright|anyway|ahora|vale";
        const SOON: &str =
            "eu|a? gente? vou|vamos|vai / bora / deixa eu / lets / let me / i|we will|gonna / \
                            ill|well / im|were going|gonna / voy|vamos a / déjame|déjenme / aqui|ali|depois|\
                            daqui|here|next|then|aquí|ahí|allí|luego|después / o|a|no|na|the|el|la|en|on \
                            próximo|próxima|next|siguiente / on the left|right / a gente abre|abrimos|clica|\
                            vê|volta";
        const BACK: &str = "that|eso|esa|ese|ésa|ése";
        let nk = keys(&n.words);
        let begins = without_leads(&n.words, 0..nk.len(), lang).start;
        let goes_on = nk[..begins].iter().any(|w| lang.is(w, NOW))
            || takes(SOON, &nk[begins..]).is_some()
            || c.takes == Takes::Next && lang.is(k[k.len() - 1], BACK);
        let goodbye = takes(lang.cries, &nk).is_some() || !told && goes_on;
        let e = excerpt(&n.words, 0..n.words.len(), MOST, lang).filter(|_| !goodbye)?;
        if nobody_knows(&nk[e.clone()]) {
            return None;
        }
        if n.halves.1 && e.end == nk.len() && only_opens(&n.words, e.start, e.end, lang) {
            return None;
        }
        let mut d = phrase(c.score, n, e, c.kicker, c.icon, lang).named(s, &cue);
        d.score += 0.5 * s.force - s.doubt(&(i..k.len()));
        return Some(d);
    }
    // "The key is under the mat"
    let door = c.icon == "key-round" && lang.is(k[at], PLACES);
    // "Cuidado com o cliente é tudo", "careful planning saves you a lot"
    let careful =
        c.icon == "triangle-alert" && lang.is(k[i], "cuidado|careful|be|beware|mucho|tengan|ten|tome|toma");
    let end = s.clause(at).end;
    let verb = |j: &usize| lang.is(k[*j], DOES) && !(at..*j).any(|j| lang.is(k[j], WHO));
    // And "cuidado com a pressa e com a preguiça" is not "a pressa e com a preguiça".
    let again = |j: usize| lang.is(k[j], WITH) && lang.is(k[j - 1], lang.and);
    let whole = careful && lang.is(last, WITH) && (at + 1..end).any(|j| verb(&j) || again(j));
    let other = careful && k[i..i + n].contains(&"careful") && !lang.is(last, WITH) && !stops(at);
    let other = other && !lang.is(k[at], "when|if|not|about|because|here|there");
    let told = without_joints(w, at..end, lang).start;
    if door || whole || other || lang.is(last, VERBS) && !tells_what(s, told, lang) {
        return None;
    }
    // "Energia é potência vezes tempo, acabou, é uma multiplicação"
    let mut end = end;
    while end < k.len() && !s.closes(&s.clause(end)) {
        end = s.clause(end).end;
    }
    // "O mais importante é a foto, Marina"
    let called = end > at + 2 && stops(end - 1) && w[end - 1].text.starts_with(char::is_uppercase);
    end -= usize::from(called && !lang.is_weak(k[end - 1]) && !w[at..end - 1].iter().any(|t| is_name(t)));
    let says = |e: &Range<usize>| {
        // "Be careful, she said, and I dropped it"
        let told = |t: &&Tok| {
            means(t, lang) && !lang.is(&t.key, lang.this) && !(e.len() == 2 && lang.is(&t.key, QUOTES))
        };
        e.len() >= 2 && w[e.clone()].iter().any(told)
    };
    // "O mais importante é | que você seja sincero", but "o problema é que | o cliente não lê"
    const MAY: &str = "seja|sejam|tenha|tenham|saia|saiam|saiba|saibam|faça|façam|possa|possam|esteja|\
                       estejam|fique|fiquem|entenda|entendam|consiga|consigam|volte|voltem|queira|queiram|\
                       venha|venham|sea|sean|tenga|tengan|salga|salgan|sepa|sepan|haga|hagan|pueda|puedan|\
                       esté|estén|quede|queden|entienda|entiendan|vuelva|vuelvan|quiera|quieran|venga|\
                       vengan";
    let that = told > 0 && w[told - 1].stop.is_none() && lang.is(k[told - 1], "que|that") && {
        let few = told..end.min(told + 5);
        k[few.clone()].iter().any(|w| lang.is(w, MAY))
            || few.skip(1).any(|i| k[i] == "be" && lang.is(k[i - 1], lang.he))
    };
    let from = without_joints(w, at..end, lang).start - usize::from(that);
    let e = beginning(w, one_sentence(w, from..end, lang), MOST, lang).filter(says)?;
    // "Resumindo, conta separada, um valor fixo pra você todo mês, | olho no limite, …": two of six parts.
    let parts = c.icon == "quote" && w[e.start..e.end - 1].iter().any(|t| t.stop.is_some());
    if parts && e.end < k.len() && w[e.end - 1].stop == Stop::Comma {
        return None;
    }
    if e.start != told - usize::from(that) && lang.is(last, VERBS) && lang.is(k[e.start], PROMISES) {
        return None;
    }
    // "Cuidado, porque o erro que eu mais vejo, | é botar o pacote inteiro" is cut before it says which. And in
    // "que o ano passado, lembra, | eram 9" what they were was said before.
    const THE: &str = "o|a|os|as|the|el|la|los|las";
    const WERE: &str = "é|era|eram|foi|foram|is|was|were|es|era|eran|fue|fueron";
    let to_come = k.get(e.end).is_some_and(|w| lang.is(w, WERE));
    let which = (e.start + 1..e.end.min(e.start + 5)).find(|i| lang.is(k[*i], "que|that"));
    let named = lang.is(k[e.start], THE) && which.is_some_and(|i| !(e.start..i).any(|i| stops(i + 1)));
    if named && to_come || e.len() <= 3 && lang.is(k[e.start], WERE) {
        return None;
    }
    // "A dica é a seguinte: | na hora de lixar | sempre no sentido da madeira"
    if s.halves.1 && e.end == k.len() && only_opens(w, e.start, e.end, lang) {
        return None;
    }
    if says_little(s, &cue, &e, next, lang) {
        return None;
    }
    // "Isso aqui é o coração da aula" only says that it comes.
    let points = lang.is(k[e.start], lang.this) && lang.is_weak(k[e.start + 1]);
    let score = c.score - if points { 1.5 } else { 0.0 };
    Some(phrase(score, s, e, c.kicker, c.icon, lang).named(s, &cue))
}
/// Whether the words `k` only say that it is shown now: "lo más importante es | te lo muestro".
fn shows_it(k: &[&str]) -> bool {
    const SHOWS: &str =
        "mejor? te|les|os|se lo|la|los|las? voy|vamos|muestro|enseño|explico|cuento / mejor? lo|la|los|las \
         vemos / mejor vamos|voy / a ver / melhor eu|a gente? mostrar|mostro|vou|ver / melhor? vamos|vou \
         ver|olhar|mostrar / a gente vê na|no|aqui|isso|já|depois";
    takes(SHOWS, k).is_some()
}
/// Whether somebody stops to think after "the secret is", and begins again: "the problem is | well there are
/// two problems", "lo más importante es | me oyen bien | la temperatura".
fn begun_again(s: &Sentence, at: usize, lang: &Lang) -> bool {
    const AGAIN: &str =
        "well|okay|ok|look|listen|hold|wait|bueno|mira|miren|oye|bom|olha|olhem|peraí|pera|espera|calma / a \
         ver / let me / deixa|deixe eu / déjame|déjenme / and this|that|i / e isso|eu / y esto|eso|yo / me \
         oyen|escuchan bien|bem? / me ouvem|escutam|ouviram|escutaram bem? / can you hear / cómo|como \
         é? que? se dice|llama|diz|fala|chama / how do you say / whats the word";
    let (w, k) = (&s.words[..], s.keys());
    let silent = at > 0 && at < k.len() && w[at - 1].part != w[at].part && w[at - 1].stop != Stop::Comma;
    silent && lang.is(k[at - 1], VERBS) && takes(AGAIN, &k[at..]).is_some()
}
fn nobody_knows(k: &[&str]) -> bool {
    const SO: &str =
        "sei|sabe lá / não sei / vai saber / i dont know / dunno / who|god knows / whatever / no sé / quién|\
         vete sabe|saber / lo que sea / yo qué sé";
    takes(SO, k) == Some(k.len())
}
/// Whether the words `e` after the expression `cue` do not say what it is: "the secret is not talent | it's
/// showing up", "no fim das contas | sei lá", "at the end of the day, my feet hurt", "recuerda que el horno |
/// sigue encendido".
fn says_little(
    s: &Sentence,
    cue: &Range<usize>,
    e: &Range<usize>,
    next: Option<&Sentence>,
    lang: &Lang,
) -> bool {
    const INSTEAD: &str = "its|is|it / é|são|era|foi / es|son|era|fue / mas|but|sino|pero";
    const DAY: &str = "day|dia|día";
    const WHO: &str = "i|we|my|our|yo|mi|mis|nosotros|eu|meu|minha|meus|minhas / a gente";
    /// Words that end like what somebody does and are no verbs.
    const NAMES: &str =
        "todo|solo|sólo|lo|no|esto|eso|como|cuando|pero|cuánto|cómo|mucho|poco|tanto|uno|o|ou";
    const THE: &str = "o|a|os|as|el|la|los|las|the|um|uma|un|una";
    const OF: &str =
        "de|do|da|dos|das|del|of|for|with|com|con|em|no|na|en|in|on|este|esta|estos|estas|esse|essa|esses|\
         essas|these|those|this|that|meu|minha|mi|my|your|tu|seu|sua";
    let (w, k) = (&s.words[..], s.keys());
    let said = &k[e.clone()];
    let not = lang.is(said[0], lang.not) || said[0] == "no" && lang.code != "pt";
    if not && said.len() > 1 && !acts(said[1], lang) && said[1] != "to" {
        let more = w.get(e.end..).filter(|m| !m.is_empty()).map(keys);
        let more = more.or_else(|| next.map(|n| keys(&n.words)));
        if more.is_some_and(|m| takes(INSTEAD, &m).is_some()) {
            return true;
        }
    }
    if nobody_knows(said) || lang.is(said[said.len() - 1], "tipo|like") {
        return true;
    }
    // Then it is the evening that comes.
    let does = lang.code != "en"
        && (said[0].ends_with('o') || said[0].ends_with("oy"))
        && !lang.is(said[0], NAMES)
        && !lang.is_weak(said[0]);
    if lang.is(k[cue.end - 1], DAY) && (does || takes(WHO, said).is_some()) {
        return true;
    }
    // What the horno does was not joined to it.
    let that = lang.is(k[e.start - 1], "que|that") && s.halves.1 && e.end == k.len();
    let named = |i: usize| !means(w[i], lang) || lang.is(k[i - 1], THE) || lang.is(k[i - 1], OF);
    that && lang.is(said[0], THE) && e.clone().all(named)
}
fn is_name(t: &Tok) -> bool {
    t.text.starts_with(char::is_uppercase)
}
const VERBS: &str = "é|são|está|tá|era|foi|is|are|was|be|es|son|fue|en";
const WHO: &str = "que|quem|onde|quando|se|which|who|that|what|when|if|quien|donde|cuando|si";
/// After "cuidado com" something, these say what it does.
const DOES: &str =
    "é|são|faz|fazem|começa|começam|exige|salva|evita|is|are|makes|starts|saves|es|son|hace|empieza|ahorra";
/// How what is said in passing begins, between "o segredo é," and what it is.
const ASIDES: &str =
    "e|como|vou|eu|isso|deixa|pouca|acredite|pasmem|and|how|i|ill|im|let|believe|y|cómo|voy|yo|déjame|poca|\
     aunque";
/// How a rule begins: "a regra é simples, se não testou, não publica".
const RULES: &str =
    "nunca|sempre|se|quando|não|primeiro|never|always|if|when|dont|first|siempre|si|cuando|no|primero";
/// Whether what comes after the verb of "o segredo é" says what it is: not whose it is, or for whom, or how,
/// or that it is told later.
fn tells_what(s: &Sentence, at: usize, lang: &Lang) -> bool {
    const NOT: &str =
        "da|do|das|dos|de|del|pra|para|pro|for|from|eu|i|yo|ill|im|ive|vou|voy|let|deixa|déjame|déjenme";
    const SAME: &str = "a|o|the|la|el|lo? mesma|mesmo|same|misma|mismo / na verdade / en realidad / actually";
    /// "O segredo é como um bom casamento, você tem que ouvir"
    const LIKE: &str = "como|tipo|like|as|igual a|o|um|uma|the|an|un|una|el|la|my|meu|minha|mi";
    /// Said alone it is how it is.
    const HOW: &str = "boa|bom|ótima|ótimo|ruim|velha|velho|antiga|antigo|good|great|bad|old|buena|bueno|\
                       mala|malo|vieja|viejo|grave|sério|séria|serious|serio|seria|óbvia|óbvio|obvious|\
                       obvia|obvio|esse|essa";
    /// "The problem is sent to our team", "the key is never shown again"
    const DONE: &str =
        "sent|shown|given|made|known|taken|kept|seen|told|done|found|lost|built|written|hidden|stored|held|\
         brought|bought|sold|left|read";
    let k = s.keys();
    let apart = |i: usize| s.words[i].stop.is_some();
    let skip = usize::from(lang.is(k[at], "never|always|not|also|now|often|usually|only"));
    let done = |w: &str| lang.is(w, DONE) || w.len() > 4 && w.ends_with("ed") && !w.ends_with("eed");
    let passive = lang.code == "en" && k.get(at + skip).is_some_and(|w| done(w));
    // "A regra é simples: quem chega primeiro senta na frente"
    let whose = lang.is(k[at], "quem|who") && !apart(at - 1);
    !(lang.is(k[at], NOT)
        || whose
        || takes(SAME, &k[at..]).is_some()
        || takes(LIKE, &k[at..]).is_some()
        || lang.is(k[at], HOW) && (apart(at) || at + 1 == k.len()) && !s.words[at - 1].colon
        || lang.is(k[at], "gente|people") && apart(at)
        || shows_it(&k[at..])
        || passive)
}

/// "Tem uma coisa que a gente só foi entender aqui": that says that something comes, and not what. And "o
/// cliente, dois, paciência com o resultado" is the middle of a count.
pub fn teases(h: &Highlight, lang: &Lang) -> bool {
    const SOMETHING: &str = "tem|há|existe|teve só? uma|1|um coisa|coisinha|detalhe|ponto que / theres|\
                             there is|was? one|1|a|another thing / theres|there is|was? something i|you|we|\
                             that|nobody|no|to|people / hay una|1|otra cosa que / hay algo que";
    let words: Vec<String> = h.text.split_whitespace().map(key_of).collect();
    let k: Vec<&str> = words.iter().map(String::as_str).collect();
    let begins = takes(
        SOMETHING,
        &k[k.iter().take_while(|w| lang.is(w, lang.leads)).count()..],
    );
    let something = h.kicker.is_empty() && !h.text.contains(',') && begins.is_some();
    // But "two, three thousand people came" is one of the two, and "um, dois, três" is no such thing.
    let first = |c: &str| c.split_whitespace().next().map(key_of).unwrap_or_default();
    let is = |w: &str| lang.counts(w) || w.starts_with(|c: char| c.is_ascii_digit());
    let parts: Vec<&str> = h.text.split(',').map(str::trim).collect();
    let lone = |i: usize| lang.counts(&key_of(parts[i]));
    let one = |i: usize| lang.is(&key_of(parts[i]), "um|uma|one|uno|una|1");
    let guess = |i: usize| parts.get(i + 1).is_some_and(|n| is(&first(n))) && !(i > 0 && one(i - 1));
    // But "a regra é: dois, nunca três, por casa" says how many.
    let number = |c: &&str| c.split_whitespace().any(|w| is(&key_of(w)));
    let said = |i: usize| !h.kicker.is_empty() && (i == 0 || parts.get(i + 1).is_some_and(number));
    let counts = (0..parts.len()).any(|i| lone(i) && !guess(i) && !said(i));
    // "Três o prazo é curto", "three you record", but not "três a cinco dias", nor "dois a cada três".
    const THE: &str = "o|os|as|um|uma|você|eu|the|you|we|i|el|la|los|las|un|una|tú|yo|nosotros";
    let which = matches!(k[..], [n, the, _, ..] if lang.counts(n) && lang.is(the, THE)) && !lone(0);
    h.look == HighlightLook::Phrase && (something || counts || which)
}
/// "Não é adubo, é corretivo", "não custa 3 e 42, custa 5,65"
pub fn contrast(s: &Sentence, next: Option<&Sentence>, lang: &Lang, out: &mut Vec<Draft>) {
    let k = s.keys();
    if s.question {
        return;
    }
    for i in 0..k.len() {
        // "O problema, que não é pequeno, é a umidade"
        if i == s.clause(i).start + 1 && lang.is(k[i - 1], "que|which|who|quien") {
            continue;
        }
        // What is denied begins after the verb, and the same verb says what it really is.
        let listed = lang
            .contrasts
            .iter()
            .find_map(|(not, but)| Some((i + takes(not, &k[i..])?, *but)));
        let verb = || {
            let at = i + 1 + usize::from(k.get(i + 1).is_some_and(|w| lang.is(w, lang.me)));
            let v = k
                .get(at)
                .filter(|v| lang.is(k[i], lang.not) && !lang.is_weak(v))?;
            Some((at + 1, *v))
        };
        let is = listed.map(|x| (x, true));
        for ((a, but), is) in is.into_iter().chain(verb().map(|x| (x, false))) {
            // "Fiado não tem, acabou, tem até a plaquinha": what there is not was said before.
            if a >= k.len() || s.words[a - 1].stop.is_some() || !opposed(s, next, i, (a, but, is), lang, out)
            {
                continue;
            }
            return;
        }
    }
}
/// Whether what is denied at word `i`, from word `a` on, is followed by what it really is. `is`: only that it
/// is.
fn opposed(
    s: &Sentence,
    next: Option<&Sentence>,
    i: usize,
    (a, but, is): (usize, &str, bool),
    lang: &Lang,
    out: &mut Vec<Draft>,
) -> bool {
    let k = s.keys();
    let w = &s.words[..];
    {
        // "Não é que ele não sabia", "não tô dizendo que é fácil"
        if lang.is(k[a], "que|that") || lang.is(k[a], lang.says) || lang.is(k[a - 1], lang.says) {
            return false;
        }
        let a = a..s.clause(a).end;
        // "Não tem conversa, tem…"
        if a.len() == 1 && lang.is(k[a.start - 1], "tem|hay|theres|no") && lang.is(k[a.start], NO_WAY) {
            return false;
        }
        let who = without_leads(w, s.clause(i).start..i, lang);
        // "That is not a cost": in English no verb goes without somebody.
        let that = lang.code == "en" && who.is_empty() && i > s.clause(i).start;
        let who = match that && lang.is(k[i - 1], "that|this|it|there") {
            true => i - 1..i,
            false => who,
        };
        // "O médico disse que não é grave, é só uma virose"
        if hearsay(s, i, lang) || k[who.clone()].iter().any(|w| lang.is(w, lang.says)) {
            return false;
        }
        // The other half: in one of the next two clauses, or in the next sentence.
        let mut halves: Vec<(&Sentence, Range<usize>)> = vec![];
        let mut at = a.end;
        while at < w.len() && halves.len() < 2 {
            let c = s.clause(at);
            at = c.end;
            // "Não foi o vendedor, que às vezes é vizinho, é primo": from there on it is about somebody else.
            if halves.is_empty() && lang.is(k[c.start], "que|who|which|quien") {
                break;
            }
            halves.push((s, c));
        }
        if let Some(n) = next.filter(|n| halves.len() < 2 && !n.words.is_empty()) {
            halves.push((n, n.clause(0)));
        }
        for (of, c) in halves {
            let ck = keys(&of.words[c.clone()]);
            // The verb comes first, or after who it is about.
            let subject = (1..=who.len())
                .filter(|n| ck.starts_with(&k[who.end - n..who.end]))
                .max()
                .or_else(|| ck.first().filter(|w| lang.is(w, lang.he)).map(|_| 1));
            let after = |skip: usize| Some((skip, takes(but, ck.get(skip..)?)?));
            let lead = usize::from(ck.first().is_some_and(|w| lang.is(w, lang.leads)));
            let found = after(0).or_else(|| after(subject?)).or_else(|| after(lead));
            let Some((skip, m)) = found else {
                // "Não custa 100, não custa 80, custa 49": it is the last one of them that is held against
                // it.
                let counts = w[a.clone()].iter().any(|t| t.is_number());
                if counts && ck.first().is_some_and(|w| lang.is(w, lang.not)) {
                    return false;
                }
                continue;
            };
            // "É uma câmera, é uma agenda, é um computador de bolso", "é na quarta, aliás, na quinta"
            let rest = keys(&of.words[c.end..]);
            let same = |c: usize| {
                of.words
                    .get(c)
                    .filter(|t| t.key == ck[skip])
                    .map(|_| of.clause(c).end)
            };
            let more = skip == 0 && same(c.end).and_then(same).is_some();
            let more = more || takes(lang.corrects, &rest).is_some();
            // "Não é fácil, é o que eu digo", but "não é o que você ganha, é o que você guarda".
            let what = |k: &[&str]| takes("o que / lo que / what", k).is_some();
            if more || what(&ck[skip + m..]) && !what(&k[a.clone()]) {
                return true;
            }
            // "Não é caro, mas é demorado": that is not what it is instead.
            let yields = is && skip == 1 && lang.is(ck[0], "mas|pero|porém");
            let past = |w: &str| lang.is(w, lang.past);
            let half = Halves {
                turns: past(k[a.start - 1]) != past(ck[skip]),
                who,
                not: i..a.start,
                a,
                of,
                // "You feed the soil", "she is the owner", but "é o solo".
                then: c.start
                    + if is && !yields && lang.code != "en" {
                        skip
                    } else {
                        0
                    }..c.end,
                b: c.start + skip + m..c.end,
                yields,
            };
            out.extend(half.draft(s, lang));
            return true;
        }
    }
    false
}
struct Halves<'a, 'b> {
    /// From the past to the present, or the other way round: "não foi escondido, isso é coisa de filme".
    turns: bool,
    who: Range<usize>,
    /// "não é"
    not: Range<usize>,
    a: Range<usize>,
    /// The sentence of the other half, which begins with its verb.
    of: &'b Sentence<'a>,
    then: Range<usize>,
    b: Range<usize>,
    /// Both halves are true: "não é caro, mas é demorado".
    yields: bool,
}
impl Halves<'_, '_> {
    fn draft(self, s: &Sentence, lang: &Lang) -> Option<Draft> {
        let (w, x) = (&s.words[..], &self.of.words[..]);
        // "Não é ninguém que estragou não"
        let mut a = self.a.clone();
        while a.len() > 1 && lang.is(&w[a.end - 1].key, lang.not) {
            a.end -= 1;
        }
        // "A vantagem é que não tem mensalidade | tem anuidade": that is not what is good of it.
        const GOOD: &str =
            "vantagem|vantagens|benefício|benefícios|advantage|advantages|benefit|benefits|perk|upside|\
             ventaja|ventajas|beneficio|beneficios";
        if w[self.who.clone()].iter().any(|t| lang.is(&t.key, GOOD)) {
            return None;
        }
        // "I don't know what that is in, like, real life terms, but it's a lot"
        if lang.is(&w[a.end - 1].key, OPEN) && a.len() > 1 {
            return None;
        }
        // "Não é barato, é verdade, mas…"
        let empty = |t: &&Tok| lang.is(&t.key, lang.granted) || !means(t, lang);
        let points = |t: &[&Tok]| t.iter().all(empty) || t.iter().all(|t| lang.is(&t.key, lang.this));
        if self.b.is_empty() || points(&w[a.clone()]) || points(&x[self.b.clone()]) || a.len() > 9 {
            return None;
        }
        // "É só não sumir", "é aquela varetinha ali", "tem que praticar": that is not what it really is.
        if x[self.b.clone()].iter().any(|t| lang.is(&t.key, lang.not))
            || lang.is(&x[self.b.start].key, lang.which)
            || lang.is(&x[self.b.start].key, "que")
        {
            return None;
        }
        // "É R$ 1.500 de aluguel, aí tem 420 de condomínio": the rest of the sum would be missing.
        const ADDS: &str = "aí|mais|e|tem|com|depois|plus|and|then|más|y|luego|ahí";
        const OF: &str = "de|do|da|dos|das|of|for|del";
        let rest = self.b.end..self.of.words.len().min(self.b.end + 6);
        let adds = rest.len() > 1
            && lang.is(&x[rest.start].key, ADDS)
            && (rest.start..rest.end - 1).any(|i| x[i].is_number() && lang.is(&x[i + 1].key, OF));
        if adds && x[self.b.clone()].iter().any(|t| t.is_number()) {
            return None;
        }
        // "Não é ideia minha, é do Jonas": whose something is matters to nobody who watches.
        const MINE: &str = "meu|minha|meus|minhas|nosso|nossa|my|mine|our|ours|mi|mío|mía|nuestro|nuestra";
        let mine = w[a.clone()].iter().any(|t| lang.is(&t.key, MINE));
        let whose = |t: &&Tok| t.text.ends_with("'s") || t.text.ends_with("’s");
        if mine
            && (lang.is(&x[self.b.start].key, "de|do|da|dos|das|del") || x[self.b.clone()].iter().any(whose))
        {
            return None;
        }
        // "O banco ele não financia": who it is was already said.
        let mut who = self.who.clone();
        // And in "the problem is, there's not one average" the verb goes with nothing.
        let extra = |t: &Tok| lang.is(&t.key, lang.he) || lang.is(&t.key, IS);
        while who.len() > 1 && extra(w[who.end - 1]) && means(w[who.end - 2], lang) {
            who.end -= 1;
        }
        // "Tem dor que não é pra ficar vendo vídeo"
        if who.len() > 1 && lang.is(&w[who.end - 1].key, "que|that|which|who|quien") {
            who.end -= 1;
        }
        let about = !who.is_empty() && who.len() <= 4 && has_content(&w[who.clone()], lang);
        // "O banco financia", when it is the same verb that says what it really is.
        let title = || {
            let who = if about { &w[who.clone()] } else { &[] };
            let verb = (self.not.start + 1..self.a.start).filter(|i| !lang.is_weak(&w[*i].key));
            say(&who.iter().copied().chain(verb.map(|i| w[i])).collect::<Vec<_>>())
        };
        // "Isso não é regra minha": of what?
        let score = if about { 4.4 } else { 3.7 } - if self.turns || self.yields { 1.2 } else { 0.0 };
        let same = std::ptr::eq(s, self.of);
        let doubt = if same { 0.0 } else { self.of.doubt(&self.b) };
        let from = if self.who.is_empty() {
            self.not.start
        } else {
            self.who.start
        };
        let beats = vec![w[a.start].at.start, x[self.b.start].at.start];
        let compare = |kicker: String, old: String, new: String| {
            let what = Highlight {
                look: HighlightLook::Compare,
                kicker,
                text: format!("{old}\n{new}"),
                ..Highlight::default()
            };
            let mut d = Draft::denying(score - doubt, s, from..a.end, what, beats.clone());
            d.said.end = x[self.b.end - 1].out.end;
            // The "não" is only drawn.
            let not = self.not.clone().filter(|i| lang.is(&w[*i].key, lang.turns));
            not.fold(d, |d, i| d.made_of(s, &(i..i + 1)))
        };
        // "Não custa 3 e 42, custa 5,65"
        let (olds, news) = (
            quantities(&w[a.clone()], lang).0,
            quantities(&x[self.b.clone()], lang).0,
        );
        if let ([p], [q]) = (&olds[..], &news[..]) {
            // "Não ganha 5 mil por mês, ganha 5 mil por semana": there the number is not what is another.
            if p.words.start <= 1 && q.words.start <= 1 && !self.yields && p.value != q.value {
                let (old, new, unit) = compared(p, q, lang)?;
                // "São 13 dias pra você pedir a devolução", "80 reais se vier de segunda a quinta": all of
                // it.
                let more = &x[self.b.start + q.words.end..self.b.end];
                if more.len() > 8 || depends(x, self.b.end, lang) {
                    return None;
                }
                let mut d = compare(title(), old, new);
                d.what.detail = format!("{unit} {}", say_on(more)).trim().to_string();
                return Some(d);
            }
        }
        if depends(x, self.b.end, lang) {
            return None;
        }
        let short = |t: &[&Tok]| t.len() <= 4 && letters(t) <= 26;
        // "Não é só o preço, é também o prazo", "não é te vender nada, é te mostrar": what is struck out
        // would say another thing. And "não é chegar rápido, é chegar" says little.
        const ONLY: &str =
            "só|somente|apenas|only|just|solo|sólo|também|also|too|también|nada|ninguém|nenhum|nenhuma|\
             nothing|nobody|anything|nadie|ninguno|ninguna";
        let (old, new) = (keys(&w[a.clone()]), keys(&x[self.b.clone()]));
        if new.iter().all(|n| old.contains(n)) {
            return None;
        }
        let both = old.iter().chain(&new).any(|w| lang.is(w, ONLY));
        if !both && about && !self.yields && short(&w[a.clone()]) && short(&x[self.b.clone()]) {
            return Some(compare(title(), say(&w[a.clone()]), say(&x[self.b.clone()])));
        }
        // All of it, with the colour on what it comes down to.
        let mut all: Vec<&Tok> = w[from..a.end].to_vec();
        let first = all.len();
        // "Não é sorte. É treino."
        let begins = x[self.then.start];
        let mut lower = begins.clone();
        // "I'm not a chef. I'm a mom with three kids."
        if !(lang.code == "en" && lang.is(&lower.key, "i|im|ill|ive|id")) {
            lower.text = lower.text.to_lowercase();
        }
        all.extend(&x[self.then.clone()]);
        if !same && (lang.is_weak(&begins.key) || self.b.start == self.then.start + 1) {
            all[first] = &lower;
        }
        if all.len() <= 14 && letters(&all) <= 78 {
            let mut d = phrase(score - doubt, s, from..a.end, "", "", lang);
            let b = all.len() - self.b.len();
            d.what.text = say_marking(&all, b.max(all.len().saturating_sub(5))..all.len());
            // Only a stop between the halves, whatever was said between them.
            if all[first - 1].stop.is_some() || same {
                d.beats = all.iter().map(|t| t.at.start).collect();
            }
            d.said.end = x[self.b.end - 1].out.end;
            return Some(d);
        }
        None
    }
}

/// "Assistir não é aprender": a whole sentence that only says what something is not.
pub fn denied(s: &Sentence, lang: &Lang, out: &mut Vec<Draft>) {
    const MOST: usize = 7;
    let k = s.keys();
    let all = without_leads(&s.words, 0..k.len(), lang);
    let stops = all
        .clone()
        .take(all.len().saturating_sub(1))
        .any(|i| s.words[i].stop.is_some());
    // "Except that's not true" is told of what was said before it.
    let answers = takes(lang.denies, &k[all.clone()]) == Some(all.len());
    if s.question || stops || answers || !(4..=MOST).contains(&all.len()) {
        return;
    }
    let found = all.clone().find_map(|i| {
        let n = lang.contrasts.iter().find_map(|(not, _)| takes(not, &k[i..]))?;
        Some((all.start..i, i + n..all.end))
    });
    let Some((who, what)) = found else { return };
    let named = |r: &Range<usize>| has_content(&s.words[r.clone()], lang);
    let points = |i: usize| lang.is(k[i], lang.this) && k[i].chars().count() > 1 || lang.is(k[i], lang.he);
    if named(&who) && named(&what) && !points(who.start) {
        out.push(phrase(3.7, s, all, "", "", lang));
    }
}

/// A short sentence said in such a way that nobody misses it.
pub fn forceful(s: &Sentence, lang: &Lang, out: &mut Vec<Draft>) {
    if s.halves == (false, false) {
        let d = stands(s, lang).map(|(e, score)| phrase(score, s, e, "", "", lang));
        out.extend(
            d.or_else(|| waited_for(s, lang))
                .map(|d| Draft { stressed: true, ..d }),
        );
    }
}
/// What was waited for in silence: "uma coisa que eu quero que vocês gravem | alergia não é observação". What
/// says of what it is, is over it: "o que ela faz é | ensinar o corpo a se defender sozinho".
fn waited_for(s: &Sentence, lang: &Lang) -> Option<Draft> {
    const WAS: &str = "foi|foram|era|eram|was|were|fue|fueron";
    let (w, k) = (&s.words[..], s.keys());
    let silence = w
        .iter()
        .rposition(|t| t.part != w[w.len() - 1].part)
        .map(|i| i + 1);
    let heeds = |at: &usize| {
        let from = s.clause(at - 1).start;
        let ends = Some(*at) == silence || w[at - 1].stop.is_some();
        ends && (from..*at).any(|i| takes(COMES, &k[i..*at]) == Some(at - i)) && !hearsay(s, at - 1, lang)
    };
    if let Some(at) = (1..k.len()).rfind(heeds) {
        let (e, score) = stands(&s.only(at..w.len()), lang)?;
        return Some(phrase(score, s, at + e.start..at + e.end, "", "", lang));
    }
    let at = silence?;
    let clause = s.clause(at - 1);
    let is = [IS, WAS].iter().any(|l| lang.is(k[at - 1], l)) && w[at - 1].stop.is_none();
    if !is || begun_again(s, at, lang) || shows_it(&k[at..]) {
        return None;
    }
    // "Se você esquecer, o jeito é | começar de novo"
    let before = clause
        .start
        .checked_sub(1)
        .map(|i| without_leads(w, s.clause(i), lang));
    if before.is_some_and(|c| depends_on(&k[c], lang)) {
        return None;
    }
    // "O que acontece é | que a massa não cresce"
    let at = at + usize::from(at + 1 < k.len() && lang.is(k[at], "que|that"));
    let lead = without_leads(w, clause.start..at, lang);
    let (e, score) = stands(&s.only(at..w.len()), lang)?;
    let e = at + e.start..at + e.end;
    // "Perder o prazo, que é | 30 de maio"
    let which = clause.start + 2 == at && lang.is(k[clause.start], "que|which");
    let which = which && w[e.clone()].iter().any(|t| t.is_number());
    if which {
        return Some(phrase(score, s, e, "", "", lang));
    }
    let kicker = Some(&lead)
        .filter(|r| fits_above(w, r, lang))
        .map(|r| say(&w[r.clone()]))?;
    Some(phrase(score, s, e, &kicker, "", lang).named(s, &lead))
}
/// The words of a short sentence that says something alone, and what they are worth for the way they are
/// said.
fn stands(s: &Sentence, lang: &Lang) -> Option<(Range<usize>, f32)> {
    let w = &s.words[..];
    let all = without_leads(w, 0..w.len(), lang);
    if s.question || s.echo || !(2..=11).contains(&all.len()) {
        return None;
    }
    let k = s.keys();
    // "Que coisa linda!", "deu erro", "Thor, para!", and "não é verdade", which is told of what was said
    // before.
    let cries = (0..k.len()).any(|i| takes(lang.cries, &k[i..]).is_some());
    let answers = takes(lang.denies, &k[all.clone()]) == Some(all.len());
    if cries || answers || calls(&w[all.clone()], lang) {
        return None;
    }
    // "Written by Samuel L. Jackson" was taken for two sentences.
    if let [.., name, w] = &w[all.clone()] {
        let capital = |t: &Tok| t.text.starts_with(char::is_uppercase);
        if w.text.chars().count() == 1 && capital(name) && capital(w) {
            return None;
        }
    }
    // "45, a Camila tá falando aqui que foi 45", "três, grava, quatro, publica"
    if is_number(w[all.start], lang) && w[all.start].stop.is_some() {
        return None;
    }
    // "Se for lembrar só de uma coisa, lembra disso": of what?
    if all
        .clone()
        .any(|i| takes(lang.keep, &k[i..]) == Some(k.len() - i))
    {
        return None;
    }
    // "Aquelas 18 mil linhas viraram isso aqui"
    if (all.start + 1..all.end).any(|i| shown_there(&k[i..all.end])) {
        return None;
    }
    // "Aqui é onde todo mundo erra": where? "No meio da floresta": what? But "só 5 fazem isso" says it all.
    let first = all.start + usize::from(lang.is(k[all.start], "só|solo|sólo"));
    if lang.is(k[first], lang.this) || lang.is(k[first], lang.inside) {
        return None;
    }
    if waits_for_the_rest(s, &all, lang) {
        return None;
    }
    let content = all.clone().filter(|i| means(w[*i], lang)).count();
    let e = excerpt(w, all.clone(), 11, lang).filter(|e| *e == all && content >= 2)?;
    // "Não, espera, são quatro"
    const WAIT: &str = "não|no? espera|peraí|pera|espérate|wait|hold|hang aí|on?";
    let waits = |i: &usize| {
        let c = s.clause(*i);
        takes(WAIT, &k[c.clone()]) == Some(c.len())
    };
    // "São três coisas, preço, prazo", and where is the other one? "De cada dez pessoas que eu atendo", how
    // many?
    const THERE: &str = "são|tem|temos|há|are|is|there|theres|its|son|hay";
    let few = |(said, n): (Range<usize>, usize)| {
        let next = s.clause(said.end - 1).end;
        let joins = |i: &usize| w[*i].stop.is_some() || lang.is(k[*i], lang.and) || lang.is(k[*i], lang.or);
        let counts = |i: usize| is_number(w[i], lang) || lang.is(k[i], lang.one);
        let there = k[all.start.min(said.start)..said.start]
            .iter()
            .all(|w| lang.is(w, THERE));
        let more = 1 + (next..k.len().max(next + 1) - 1).filter(joins).count();
        there && next < k.len() && more < n && !(next..k.len()).any(counts)
    };
    // "Tudo isso, e isso eu fiz questão, funciona sem internet"
    const PASSING: &str = "isso|eu|olha|olhem|vou|acredite|this|that|i|trust|believe|eso|yo|miren|ojo";
    let passing = |i: &usize| {
        let and = lang.is(k[*i], lang.and) && w[*i].stop.is_none();
        let begins = *i > all.start && w[i - 1].stop.is_some() && and;
        begins && s.clause(*i).end < k.len() && k.get(i + 1).is_some_and(|w| lang.is(w, PASSING))
    };
    if all.clone().any(|i| passing(&i)) {
        return None;
    }
    let part = takes(lang.out_of, &k[all.start..]).is_some_and(|n| {
        let told = (all.start + n + 1..k.len()).any(|i| is_number(w[i], lang));
        !told && s.clause(all.start).end == k.len()
    });
    if (0..k.len()).any(|i| waits(&i)) || part || announces(s, lang).is_some_and(few) {
        return None;
    }
    // Numbers have their own way, and "delta igual a 1" is only said slowly because it is being written.
    let counts = w.iter().any(|t| t.is_number());
    let score = 0.9 + if e.len() <= 6 { 0.4 } else { 0.0 } + 0.8 * s.force - if counts { 1.2 } else { 0.0 };
    Some((e, score))
}
/// Whether the words `r` of a sentence only begin something: "if I did this full time", "siempre que puedas",
/// "my three favorite cities are Lisbon", "trabalhar em casa é tipo".
fn waits_for_the_rest(s: &Sentence, r: &Range<usize>, lang: &Lang) -> bool {
    const WHEN: &str =
        "quando|cuando|enquanto|mientras / sempre|siempre|toda|cada vez? que / every|each time / as soon as \
         / assim que / en cuanto";
    const THE: &str = "the|my|our|os|as|meus|minhas|nossos|nossas|los|las|mis|nuestros|nuestras";
    let k = s.keys();
    let one = s.clause(r.start).end == k.len();
    // "Se" is "if" in one language and "oneself" in another.
    let if_ = match lang.code {
        "pt" => "se",
        "es" => "si",
        _ => "if|when|whenever|unless|while",
    };
    let begins = lang.is(k[r.start], if_) || takes(WHEN, &k[r.clone()]).is_some();
    let more = |i: usize| takes(lang.subjects, &k[i..]).is_some() || lang.is(k[i], "já|ya");
    // "Se der errado eu assumo", "cuando se enciende la luz ya es tarde" are all of it.
    if one && begins && !(r.start + 3..r.end).any(more) {
        return true;
    }
    let are = (r.start + 2..r.end).find(|i| lang.is(k[*i], "são|are|son"));
    let few = are.is_some_and(|are| {
        let count = lang.in_words(&s.words[r.start + 1..are]).map(|n| n.0);
        let count = count.or_else(|| k[r.start + 1].parse::<f64>().ok());
        let stops = |i: &usize| s.words[*i].stop.is_some() || lang.is(k[*i], lang.and);
        let told = 1 + (are + 1..r.end - 1).filter(stops).count();
        lang.is(k[r.start], THE) && count.is_some_and(|n| n > told as f64)
    });
    few || lang.is(k[r.end - 1], "tipo")
}
/// "Salvar não é enviar, gente, salvar não é enviar": what is said twice in a row is what matters.
pub fn repeated(s: &Sentence, lang: &Lang, out: &mut Vec<Draft>) {
    let k = s.keys();
    let mut clauses = vec![];
    let mut at = 0;
    while at < k.len() {
        let c = s.clause(at);
        at = c.end;
        clauses.push(without_leads(&s.words, c, lang));
    }
    for (a, b) in clauses.iter().zip(clauses.iter().skip(1)) {
        let same = a.len() >= 3 && (k[a.clone()] == k[b.clone()] || k[b.clone()].starts_with(&k[a.clone()]));
        if !same || s.question || b.len() > 10 || lang.is(k[b.start], lang.this) {
            continue;
        }
        if let Some(e) = excerpt(&s.words, b.clone(), 10, lang).filter(|e| e == b) {
            out.push(phrase(3.4, s, e, "", "", lang));
            return;
        }
    }
}
/// Whether somebody is called by their name: alone between two stops, and not a part of a list.
fn calls(w: &[&Tok], lang: &Lang) -> bool {
    // "Pode cortar, Marquinho"
    let last = |i: usize| i > 0 && i + 1 == w.len();
    let alone = |i: usize| (i == 0 || w[i - 1].stop.is_some()) && (w[i].stop == Stop::Comma || last(i));
    let name =
        |i: usize| w[i].text.starts_with(char::is_uppercase) && !w[i].is_number() && !lang.is_weak(&w[i].key);
    w.len() > 1 && (0..w.len()).any(|i| alone(i) && name(i))
}
